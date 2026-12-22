//! `ghswitch owner [owner | owner/repo]`: corregge il proprietario GitHub del remote `origin`
//! (e, se serve, crea il repo su GitHub). Non fa mai push e non tocca la storia.
use crate::accounts::{Account, AccountStore};
use crate::git::Git;
use crate::github::GitHub;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use crate::remote::{Transport, parse_github_url};
use crate::resolve::{identity_for, set_repo_account, set_repo_identity};
use crate::tokens::token_store;
use anyhow::{Result, bail};

const KEY_ACCOUNT: &str = "ghswitch.account";

fn create_label() -> &'static str {
    ts!("Crealo su GitHub (privato)")
}
fn save_anyway() -> &'static str {
    ts!("Salva lo stesso l'indirizzo")
}
fn cancel() -> &'static str {
    ts!("Annulla")
}

fn ensure_repo(git: &Git) -> Result<()> {
    if !git.is_repo() {
        bail!(
            "{}",
            tr!("Non sei in un progetto git. Entra nella cartella del progetto e riprova.")
        );
    }
    Ok(())
}

pub(crate) fn valid_owner(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(crate) fn valid_repo(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// `owner` o `owner/repo` (il suffisso `.git` si ignora).
fn parse_target(arg: &str) -> Result<(String, Option<String>)> {
    let bad = || {
        anyhow::anyhow!(
            "{}",
            tr!(
                "\"{arg}\" non è valido: scrivi `owner` oppure `owner/repo` (solo lettere, cifre, «-», «_» e «.»)."
            )
        )
    };
    let arg = arg.trim();
    match arg.split_once('/') {
        None if valid_owner(arg) => Ok((arg.to_string(), None)),
        Some((owner, repo)) => {
            let repo = repo.strip_suffix(".git").unwrap_or(repo);
            if valid_owner(owner) && valid_repo(repo) {
                Ok((owner.to_string(), Some(repo.to_string())))
            } else {
                Err(bad())
            }
        }
        None => Err(bad()),
    }
}

/// Nome del repo quando non è dato: quello dell'URL di `origin`, altrimenti il nome della cartella.
fn default_repo_name(git: &Git, origin: Option<&str>) -> Result<String> {
    if let Some(r) = origin.and_then(parse_github_url) {
        return Ok(r.repo);
    }
    let top = git.toplevel()?;
    let name = top
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = name.strip_suffix(".git").unwrap_or(&name).to_string();
    if !valid_repo(&name) {
        bail!(
            "{}",
            tr!(
                "Non riesco a ricavare il nome del repo (la cartella si chiama \"{name}\"): scrivilo per esteso, `ghswitch owner <owner>/<repo>`."
            )
        );
    }
    Ok(name)
}

/// Senza argomento: tutti i proprietari di tutti gli account, da scegliere.
fn pick_owner(store: &AccountStore, prompter: &dyn Prompter) -> Result<String> {
    let entries: Vec<(&str, &str)> = store
        .accounts
        .iter()
        .flat_map(|a| a.owners.iter().map(move |o| (o.as_str(), a.name.as_str())))
        .collect();
    if entries.is_empty() {
        bail!(
            "{}",
            tr!("Nessun proprietario configurato. Aggiungi un account con `ghswitch add`.")
        );
    }
    let items: Vec<String> = entries
        .iter()
        .map(|(o, a)| tr!("{o} (account {a})"))
        .collect();
    match prompter.choose(
        ts!("Quale proprietario deve avere questo progetto?"),
        &items,
    )? {
        Some(i) => Ok(entries[i].0.to_string()),
        None => bail!(
            "{}",
            tr!(
                "Non posso chiedertelo da qui: passa il proprietario, ad esempio `ghswitch owner <owner>` o `ghswitch owner <owner>/<repo>`."
            )
        ),
    }
}

/// Cosa fare del repo dopo la verifica su GitHub (le domande sono già state fatte; il POST no).
enum Plan {
    /// Esiste già: `owner`/`repo` come li scrive GitHub.
    Existing(String, String),
    /// Da creare dopo l'ultima domanda.
    Create(String, String),
    /// Salva l'indirizzo com'è stato scritto, senza crearlo.
    SaveAnyway(String, String),
    Cancel,
}

/// Il token dell'account, o un errore che dice come rimetterlo.
pub(crate) fn client_for(account: &Account) -> Result<GitHub> {
    let token = token_store().get(&account.name)?.ok_or_else(|| {
        anyhow::anyhow!(
            "{}",
            tr!(
                "Manca il token dell'account \"{0}\": rilancia `ghswitch add {0}` per inserirlo.",
                account.name
            )
        )
    })?;
    Ok(GitHub::new(&token))
}

fn split_full(full: &str, owner: &str, repo: &str) -> (String, String) {
    full.split_once('/')
        .map(|(o, r)| (o.to_string(), r.to_string()))
        .unwrap_or((owner.to_string(), repo.to_string()))
}

/// Verifica su GitHub e domande sul repo (nessuna scrittura, nessun POST).
fn plan_target(
    gh: &GitHub,
    account: &Account,
    owner: &str,
    repo: &str,
    create: bool,
    prompter: &dyn Prompter,
) -> Result<Plan> {
    if let Some(full) = gh.repo_full_name(owner, repo)? {
        let (o, r) = split_full(&full, owner, repo);
        // Chi voleva un repo nuovo non deve ritrovarsi collegato a quello di un altro progetto.
        if create {
            let q = tr!(
                "Su GitHub c'è già {o}/{r}\nSe è di un altro progetto rispondi No e scegli un altro nome.\nCollego questo progetto a quel repo?"
            );
            match prompter.confirm(&q, false)? {
                Some(true) => {}
                Some(false) => return Ok(Plan::Cancel),
                None => bail!(
                    "{}",
                    tr!(
                        "Su GitHub c'è già {o}/{r}: scegli un altro nome, oppure collegalo con `ghswitch owner {o}/{r}`."
                    )
                ),
            }
        }
        return Ok(Plan::Existing(o, r));
    }
    if create {
        return Ok(Plan::Create(owner.to_string(), repo.to_string()));
    }
    let items = [create_label(), save_anyway(), cancel()].map(String::from);
    let title = tr!(
        "Il repo {owner}/{repo} non esiste su GitHub (o l'account \"{}\" non lo vede). Cosa faccio?",
        account.name
    );
    match prompter.choose(&title, &items)? {
        None => bail!(
            "{}",
            tr!(
                "Non posso chiedertelo da qui: il repo {owner}/{repo} non esiste su GitHub. Crealo tu, oppure riprova da un terminale."
            )
        ),
        Some(0) => {
            match prompter.confirm(&tr!("Creo il repo privato {owner}/{repo} su GitHub?"), true)? {
                Some(true) => Ok(Plan::Create(owner.to_string(), repo.to_string())),
                Some(false) => Ok(Plan::Cancel),
                None => {
                    bail!(
                        "{}",
                        tr!(
                            "Non posso chiedertelo da qui: non creo {owner}/{repo} senza una conferma."
                        )
                    )
                }
            }
        }
        Some(1) => Ok(Plan::SaveAnyway(owner.to_string(), repo.to_string())),
        Some(_) => Ok(Plan::Cancel),
    }
}

/// L'URL da scrivere, nella stessa forma (HTTPS o SSH) di quello attuale. HTTPS è sempre senza utente.
fn new_url(current: Option<&str>, owner: &str, repo: &str) -> (String, Transport) {
    match current.and_then(parse_github_url).map(|r| r.transport) {
        Some(Transport::Ssh) => (format!("git@github.com:{owner}/{repo}.git"), Transport::Ssh),
        _ => (
            format!("https://github.com/{owner}/{repo}.git"),
            Transport::Https,
        ),
    }
}

/// Valore memorizzato di una chiave di `remote.origin` (non la forma riscritta da `insteadOf`).
fn stored_origin(git: &Git, key: &str) -> Option<String> {
    git.run(&["config", "--get", &format!("remote.origin.{key}")])
        .ok()
        .map(|v| v.trim_end_matches(['\n', '\r']).to_string())
        .filter(|v| !v.is_empty())
}

/// L'indirizzo senza `utente:password@`: può contenere un token e finisce in un messaggio.
fn without_userinfo(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            format!("{scheme}://{host}{path}")
        }
        None => url.to_string(),
    }
}

/// Un remote che esiste ma non è GitHub non si sostituisce: errore prima di qualsiasi domanda o chiamata.
fn ensure_github(url: Option<&str>, what: &str) -> Result<()> {
    if let Some(url) = url
        && parse_github_url(url).is_none()
    {
        let url = without_userinfo(url);
        bail!(
            "{}",
            tr!(
                "Il {what} è {url}: non è un remote GitHub e ghswitch non lo sostituisce. \
             Cambialo tu con `git remote set-url origin <indirizzo>`, oppure aggiungi GitHub come remote a parte \
             con `git remote add github https://github.com/<owner>/<repo>.git`."
            )
        );
    }
    Ok(())
}

/// `create`: crea il repo senza chiedere (`Some(true)` privato, `Some(false)` pubblico).
pub fn run(target: Option<String>, create: Option<bool>, prompter: &dyn Prompter) -> Result<()> {
    let git = Git::new(".");
    ensure_repo(&git)?;
    let store = AccountStore::load()?;
    let current = stored_origin(&git, "url");
    let current_push = stored_origin(&git, "pushurl");
    ensure_github(current.as_deref(), "remote origin")?;
    ensure_github(current_push.as_deref(), ts!("pushurl di origin"))?;

    let (owner, repo) = match target {
        Some(t) => parse_target(&t)?,
        None => (pick_owner(&store, prompter)?, None),
    };
    let Some(account) = store.owner_of(&owner) else {
        bail!(
            "{}",
            tr!(
                "Nessun account gestisce il proprietario \"{owner}\". Aggiungine uno con `ghswitch add` \
             (indicando \"{owner}\" tra i proprietari)."
            )
        );
    };
    let repo = match repo {
        Some(r) => r,
        None => default_repo_name(&git, current.as_deref())?,
    };

    // Prima di scrivere o creare qualsiasi cosa: verifica su GitHub e tutte le domande.
    let gh = client_for(account)?;
    let plan = plan_target(&gh, account, &owner, &repo, create.is_some(), prompter)?;
    if matches!(plan, Plan::Cancel) {
        println!("{}", tr!("Annullato. Nessuna modifica."));
        return Ok(());
    }
    let explicit = git.config_get_local(KEY_ACCOUNT).filter(|n| !n.is_empty());
    let other = explicit
        .as_deref()
        .and_then(|n| store.get(n))
        .filter(|a| a.name != account.name);
    let pin = match other {
        Some(other) => {
            let q = tr!(
                "Questo progetto usa l'account \"{}\". Passo anche all'account \"{}\"?",
                other.name,
                account.name
            );
            match prompter.confirm(&q, true)? {
                Some(answer) => answer,
                None => bail!(
                    "{}",
                    tr!(
                        "Non posso chiedertelo da qui: il progetto è fissato sull'account \"{}\". Lancia `ghswitch use {}` e riprova.",
                        other.name,
                        account.name
                    )
                ),
            }
        }
        None => false,
    };

    // Da qui in poi niente più domande.
    let (owner, repo) = match plan {
        Plan::Existing(o, r) | Plan::SaveAnyway(o, r) => (o, r),
        Plan::Create(o, r) => {
            let (login, _) = gh.user()?;
            let created = gh.create_repo(
                &o,
                &r,
                create.unwrap_or(true),
                login.eq_ignore_ascii_case(&o),
            )?;
            let kind = if created.private {
                ts!("privato")
            } else {
                ts!("pubblico")
            };
            println!(
                "{}",
                tr!("Creato {} su GitHub ({kind}).", created.full_name)
            );
            split_full(&created.full_name, &o, &r)
        }
        Plan::Cancel => unreachable!("gestito sopra"),
    };

    let (url, transport) = new_url(current.as_deref(), &owner, &repo);
    if current.is_some() {
        git.run(&["remote", "set-url", "origin", &url])?;
    } else {
        git.run(&["remote", "add", "origin", &url])?;
    }
    let push = current_push
        .as_deref()
        .map(|p| new_url(Some(p), &owner, &repo));
    if let Some((push_url, _)) = &push {
        git.run(&["remote", "set-url", "--push", "origin", push_url])?;
    }
    if pin {
        set_repo_account(&git, account)?;
    } else if other.is_none()
        && git
            .config_get_local("user.email")
            .is_some_and(|e| !e.trim().is_empty())
    {
        // Ora il proprietario porta all'account nuovo: un'identità locale rimasta del vecchio
        // fermerebbe il prossimo commit. Si aggiorna solo l'identità, senza fissare l'account.
        set_repo_identity(&git, account)?;
    }

    let effective = if pin {
        account
    } else {
        other.unwrap_or(account)
    };
    let (commit_name, email) = identity_for(effective);
    println!(
        "{}",
        tr!(
            "Prima: {}",
            current.as_deref().unwrap_or(ts!("nessun remote"))
        )
    );
    println!("{}", tr!("Ora: {url}"));
    if let (Some(before), Some((after, _))) = (current_push.as_deref(), &push) {
        println!("{}", tr!("Prima (push): {before}"));
        println!("{}", tr!("Ora (push): {after}"));
    }
    println!(
        "{}",
        tr!("Account: {} · {commit_name} <{email}>", effective.name)
    );
    if transport == Transport::Ssh || push.as_ref().is_some_and(|(_, t)| *t == Transport::Ssh) {
        println!(
            "{}",
            tr!(
                "Nota: il remote è SSH e il credential helper di ghswitch serve solo HTTPS: l'accesso resta alle tue chiavi SSH."
            )
        );
    }
    if other.is_some() && !pin {
        println!(
            "{}",
            tr!(
                "Nota: il progetto resta sull'account \"{}\". Per cambiarlo: `ghswitch use {}`.",
                effective.name,
                account.name
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_forms() {
        assert_eq!(
            parse_target("devstudio").unwrap(),
            ("devstudio".into(), None)
        );
        assert_eq!(
            parse_target("Dev-H/My_repo.v2.git").unwrap(),
            ("Dev-H".into(), Some("My_repo.v2".into()))
        );
        for bad in ["", "a/", "/b", "a/b/c", "a b", "a/b c", "a_b", "a/.."] {
            assert!(parse_target(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn url_keeps_the_transport_and_drops_the_user() {
        assert_eq!(
            new_url(Some("https://u@github.com/a/b.git"), "x", "y").0,
            "https://github.com/x/y.git"
        );
        assert_eq!(
            new_url(Some("ssh://git@github.com/a/b"), "x", "y"),
            ("git@github.com:x/y.git".into(), Transport::Ssh)
        );
        assert_eq!(new_url(None, "x", "y").1, Transport::Https);
    }

    #[test]
    fn only_github_remotes_are_accepted_for_replacement() {
        assert!(ensure_github(None, "remote origin").is_ok());
        assert!(ensure_github(Some("https://elenab@github.com/a/b.git"), "remote origin").is_ok());
        let e = ensure_github(Some("https://gitlab.com/a/b"), "remote origin")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("https://gitlab.com/a/b") && e.contains("git remote add github"),
            "{e}"
        );
    }
}
