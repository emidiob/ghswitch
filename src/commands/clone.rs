//! `ghswitch clone [owner/repo] [cartella]`: scarica un repo già configurato con l'account giusto.
use crate::accounts::{Account, AccountStore};
use crate::commands::owner::{client_for, valid_owner, valid_repo};
use crate::commands::repos::{list_repos, short_date, visibility};
use crate::commands::setup_done;
use crate::git::Git;
use crate::gitconfig;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use crate::resolve::{RepoFacts, identity_for, resolve, set_repo_account, set_repo_identity};
use anyhow::{Context, Result, bail};
use dialoguer::FuzzySelect;
use dialoguer::console::Term;
use dialoguer::theme::ColorfulTheme;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

const KEY_ACCOUNT: &str = "ghswitch.account";

/// Un repo da clonare e gli account (indici in `accounts`) che lo vedono.
struct Candidate {
    full_name: String,
    private: bool,
    updated_at: String,
    clone_url: String,
    accounts: Vec<usize>,
}

/// `owner/repo` (il suffisso `.git` si ignora).
fn parse_target(arg: &str) -> Result<(String, String)> {
    let arg = arg.trim();
    if let Some((owner, repo)) = arg.split_once('/') {
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        if valid_owner(owner) && valid_repo(repo) {
            return Ok((owner.to_string(), repo.to_string()));
        }
    }
    bail!(
        "{}",
        tr!(
            "\"{arg}\" non è valido: scrivi `owner/repo` (ad esempio `ghswitch clone devstudio/vetrina`)."
        )
    )
}

/// Il nome del repo da `full_name`, solo se può fare da nome di cartella.
fn repo_name(full_name: &str) -> Result<&str> {
    match full_name.split_once('/') {
        Some((owner, repo)) if valid_owner(owner) && valid_repo(repo) => Ok(repo),
        _ => bail!(
            "{}",
            tr!("GitHub ha indicato un nome di repo insolito (\"{full_name}\"): non lo clono.")
        ),
    }
}

/// `true` se la cartella va creata da questo comando, `false` se esiste già vuota. Altrimenti errore.
fn check_dest(dest: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e).with_context(|| tr!("Non riesco a controllare {}", dest.display())),
        Ok(m) if m.is_dir() && std::fs::read_dir(dest).is_ok_and(|mut d| d.next().is_none()) => {
            Ok(false)
        }
        Ok(_) => bail!(
            "{}",
            tr!(
                "La destinazione {} esiste già e non è una cartella vuota: scegline un'altra, ad esempio `ghswitch clone <owner/repo> <cartella>`.",
                dest.display()
            )
        ),
    }
}

/// I repo di tutti gli account, uno per `owner/repo` (senza distinguere maiuscole), più recenti per primi.
/// Gli account che non rispondono sono segnalati su stderr e saltati.
fn collect(accounts: &[&Account]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for (i, (account, repos)) in list_repos(accounts).into_iter().enumerate() {
        match repos {
            Err(e) => eprintln!(
                "{}",
                tr!(
                    "Non riesco a leggere i repo dell'account \"{}\": {e:#}",
                    account.name
                )
            ),
            Ok(repos) => {
                for r in repos {
                    match out
                        .iter_mut()
                        .find(|c| c.full_name.eq_ignore_ascii_case(&r.full_name))
                    {
                        Some(c) => c.accounts.push(i),
                        None => out.push(Candidate {
                            full_name: r.full_name,
                            private: r.private,
                            updated_at: r.updated_at,
                            clone_url: r.clone_url,
                            accounts: vec![i],
                        }),
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.full_name.cmp(&b.full_name))
    });
    out
}

/// Un repo che non è nell'elenco (ad esempio pubblico di altri): lo cerca direttamente con ogni account.
fn probe(accounts: &[&Account], owner: &str, repo: &str) -> Option<Candidate> {
    let mut found: Option<Candidate> = None;
    for (i, account) in accounts.iter().enumerate() {
        let Ok(gh) = client_for(account) else {
            continue;
        };
        let Ok(Some(full)) = gh.repo_full_name(owner, repo) else {
            continue;
        };
        match found.as_mut() {
            Some(c) => c.accounts.push(i),
            None => {
                found = Some(Candidate {
                    clone_url: format!("https://github.com/{full}.git"),
                    full_name: full,
                    private: false,
                    updated_at: String::new(),
                    accounts: vec![i],
                });
            }
        }
    }
    found
}

/// Messaggio quando l'utente annulla una scelta (Esc, `q`, finestra chiusa).
fn cancelled() -> &'static str {
    ts!("Annullato: non ho clonato niente.")
}

/// Ricerca con digitazione sul terminale; altrimenti (nessun terminale, o risposte di test) `choose`.
/// `None` solo se non si può chiedere; se l'utente annulla è un errore («Annullato»).
fn pick(title: &str, items: &[String], prompter: &dyn Prompter) -> Result<Option<usize>> {
    let interactive = std::env::var_os("GHSWITCH_TEST_ANSWERS").is_none()
        && std::io::stdin().is_terminal()
        && std::io::stderr().is_terminal();
    if interactive {
        return match FuzzySelect::with_theme(&ColorfulTheme::default())
            .with_prompt(tr!("{title} (scrivi per cercare)"))
            .items(items)
            .default(0)
            .interact_on_opt(&Term::stderr())?
        {
            Some(i) => Ok(Some(i)),
            None => bail!(cancelled()),
        };
    }
    choose_or_cancel(title, items, prompter)
}

/// `prompter.choose`, ma un annullamento dell'utente è un errore («Annullato»): `None` resta solo per
/// "non si può chiedere".
fn choose_or_cancel(
    title: &str,
    items: &[String],
    prompter: &dyn Prompter,
) -> Result<Option<usize>> {
    let could_ask = prompter.can_ask();
    match prompter.choose(title, items)? {
        Some(i) => Ok(Some(i)),
        None if could_ask => bail!(cancelled()),
        None => Ok(None),
    }
}

fn pick_repo(cands: &[Candidate], accounts: &[&Account], prompter: &dyn Prompter) -> Result<usize> {
    if cands.is_empty() {
        bail!(
            "{}",
            tr!(
                "Nessun account vede dei repo da clonare. Se sai quale vuoi, scrivilo: `ghswitch clone owner/repo`."
            )
        );
    }
    let items: Vec<String> = cands
        .iter()
        .map(|c| {
            let names: Vec<&str> = c
                .accounts
                .iter()
                .map(|&i| accounts[i].name.as_str())
                .collect();
            tr!(
                "{}  {}  aggiornato {}  [{}]",
                c.full_name,
                visibility(c.private),
                short_date(&c.updated_at),
                names.join(", ")
            )
        })
        .collect();
    match pick(ts!("Quale repo vuoi clonare?"), &items, prompter)? {
        Some(i) => Ok(i),
        None => bail!(
            "{}",
            tr!(
                "Non posso chiedertelo da qui: scrivi quale repo clonare, ad esempio `ghswitch clone owner/repo`."
            )
        ),
    }
}

/// L'account con cui clonare: l'unico che vede il repo, altrimenti si chiede. Se l'utente annulla è
/// un errore («Annullato»); solo se non si può chiedere si usa l'account del proprietario, se è tra
/// quelli che lo vedono.
fn pick_account<'a>(
    cand: &Candidate,
    accounts: &[&'a Account],
    store: &AccountStore,
    prompter: &dyn Prompter,
) -> Result<&'a Account> {
    if let [only] = cand.accounts[..] {
        return Ok(accounts[only]);
    }
    let items: Vec<String> = cand
        .accounts
        .iter()
        .map(|&i| {
            let (name, email) = identity_for(accounts[i]);
            format!("{} · {name} <{email}>", accounts[i].name)
        })
        .collect();
    let title = tr!("{} è visibile da più account. Quale usare?", cand.full_name);
    if let Some(i) = choose_or_cancel(&title, &items, prompter)? {
        return Ok(accounts[cand.accounts[i]]);
    }
    let owner = cand.full_name.split_once('/').map_or("", |(o, _)| o);
    match store.owner_of(owner).and_then(|o| {
        cand.accounts
            .iter()
            .map(|&i| accounts[i])
            .find(|a| a.name == o.name)
    }) {
        Some(a) => Ok(a),
        None => {
            let names: Vec<&str> = cand
                .accounts
                .iter()
                .map(|&i| accounts[i].name.as_str())
                .collect();
            bail!(
                "{}",
                tr!(
                    "Non posso chiedertelo da qui: {} è visibile da più account ({}) e nessuno è quello del proprietario.",
                    cand.full_name,
                    names.join(", ")
                )
            )
        }
    }
}

/// Indirizzo da clonare: sempre `https://github.com/<repo>.git`. Con `GHSWITCH_API_URL` (solo test)
/// quello che indica il server finto, così i test non escono dalla macchina.
fn url_for(cand: &Candidate) -> String {
    if std::env::var("GHSWITCH_API_URL").is_ok_and(|v| !v.trim().is_empty()) {
        return cand.clone_url.clone();
    }
    format!("https://github.com/{}.git", cand.full_name)
}

/// Opzioni di `git` per passare l'helper di ghswitch una volta sola (senza scriverlo nella config),
/// quando `setup` non è stato fatto. Il token non compare mai: lo dà l'helper quando git lo chiede.
fn credential_flags(bin: &Path) -> Vec<String> {
    let key = "credential.https://github.com";
    vec![
        "-c".into(),
        format!("{key}.helper="),
        "-c".into(),
        format!("{key}.helper={}", gitconfig::helper_command(bin)),
        "-c".into(),
        format!("{key}.useHttpPath=true"),
    ]
}

/// Fissare `ghswitch.account` serve solo se da solo l'indirizzo non porta all'account scelto
/// (proprietario sconosciuto, o scelto un altro account che vede lo stesso repo).
fn needs_pin(store: &AccountStore, full_name: &str, chosen: &Account) -> bool {
    let facts = RepoFacts {
        explicit: None,
        remotes: vec![(
            "origin".into(),
            format!("https://github.com/{full_name}.git"),
        )],
    };
    resolve(store, &facts, None)
        .account
        .is_none_or(|a| a.name != chosen.name)
}

pub fn run(target: Option<String>, dest: Option<PathBuf>, prompter: &dyn Prompter) -> Result<()> {
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        bail!(
            "{}",
            tr!("Nessun account configurato. Aggiungine uno con `ghswitch add`.")
        );
    }
    let wanted = target.as_deref().map(parse_target).transpose()?;
    // Cartella esplicita: controllata prima di qualsiasi chiamata a GitHub.
    let mut created = match &dest {
        Some(d) => Some(check_dest(d)?),
        None => None,
    };
    let accounts: Vec<&Account> = store.accounts.iter().collect();

    let mut cands = collect(&accounts);
    let cand = match &wanted {
        Some((owner, repo)) => {
            match cands.iter().position(|c| c.full_name.eq_ignore_ascii_case(&format!("{owner}/{repo}"))) {
                Some(i) => cands.swap_remove(i),
                None => probe(&accounts, owner, repo).ok_or_else(|| {
                    anyhow::anyhow!("{}", tr!("Nessun account vede il repo {owner}/{repo}: controlla il nome, oppure aggiungi l'account che lo vede con `ghswitch add`."))
                })?,
            }
        }
        None => {
            let i = pick_repo(&cands, &accounts, prompter)?;
            cands.swap_remove(i)
        }
    };

    let name = repo_name(&cand.full_name)?;
    let dest = dest.unwrap_or_else(|| PathBuf::from(name));
    if created.is_none() {
        created = Some(check_dest(&dest)?);
    }
    let created = created.unwrap_or(true);
    let dest_str = dest
        .to_str()
        .with_context(|| tr!("Il percorso di destinazione non è UTF-8"))?;

    let account = pick_account(&cand, &accounts, &store, prompter)?;
    println!(
        "{}",
        tr!(
            "Clono {} in {} con l'account \"{}\"…",
            cand.full_name,
            dest.display(),
            account.name
        )
    );

    // `ghswitch.account` va scritto nella config del nuovo repo subito (`clone -c`): l'helper lo legge
    // per usare il token dell'account scelto anche quando il proprietario non è il suo.
    let mut args: Vec<String> = Vec::new();
    if !setup_done()? {
        args.extend(credential_flags(&gitconfig::bin_path()));
    }
    args.extend([
        "clone".into(),
        "-c".into(),
        format!("{KEY_ACCOUNT}={}", account.name),
        "--".into(),
        url_for(&cand),
        dest_str.into(),
    ]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = Git::new(".")
        .with_env("GIT_TERMINAL_PROMPT", "0")
        .run(&args);
    if let Err(e) = result {
        // Git toglie da sé ciò che ha creato; qui solo la cartella creata da questo comando, se è rimasta.
        if created && dest.exists() {
            let _ = std::fs::remove_dir_all(&dest);
        }
        return Err(e).context(tr!("Clone di {} non riuscito", cand.full_name));
    }

    let repo = Git::new(&dest);
    let pin = needs_pin(&store, &cand.full_name, account);
    if pin {
        set_repo_account(&repo, account)?;
    } else {
        repo.config_unset_local(KEY_ACCOUNT)?;
        set_repo_identity(&repo, account)?;
    }
    let (commit_name, email) = identity_for(account);
    println!("{}", tr!("Clonato in {}.", dest.display()));
    println!(
        "{}",
        tr!("Account: {} · {commit_name} <{email}>", account.name)
    );
    if pin {
        println!(
            "{}",
            tr!("Il progetto è fissato su questo account (`ghswitch use --auto` per toglierlo).")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(name: &str, owners: &[&str]) -> Account {
        Account {
            name: name.into(),
            login: format!("{name}-login"),
            commit_name: format!("{name} Nome"),
            commit_email: format!("{name}@example.com"),
            owners: owners.iter().map(|o| o.to_string()).collect(),
        }
    }

    fn store() -> AccountStore {
        let mut s = AccountStore::default();
        s.add(acc("dev", &["DevStudio"])).unwrap();
        s.add(acc("personale", &["elenab"])).unwrap();
        s
    }

    #[test]
    fn target_needs_owner_and_repo() {
        assert_eq!(
            parse_target("Dev-H/My_repo.v2.git").unwrap(),
            ("Dev-H".into(), "My_repo.v2".into())
        );
        for bad in [
            "",
            "solo",
            "a/",
            "/b",
            "a/b/c",
            "a b/c",
            "a/..",
            "--upload-pack=x/y",
        ] {
            assert!(parse_target(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn repo_name_must_be_a_safe_folder_name() {
        assert_eq!(repo_name("o/vetrina").unwrap(), "vetrina");
        for bad in ["o/..", "o/a/b", "vetrina", "o/x y"] {
            assert!(repo_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn one_shot_helper_uses_the_gitconfig_form_and_never_a_token() {
        let flags = credential_flags(Path::new("/opt/my tools/ghswitch"));
        assert_eq!(
            flags,
            [
                "-c",
                "credential.https://github.com.helper=",
                "-c",
                &format!(
                    "credential.https://github.com.helper={}",
                    gitconfig::helper_command(Path::new("/opt/my tools/ghswitch"))
                ),
                "-c",
                "credential.https://github.com.useHttpPath=true",
            ]
        );
    }

    #[test]
    fn pin_only_when_the_address_alone_does_not_lead_to_the_chosen_account() {
        let s = store();
        let dev = s.get("dev").unwrap();
        let pers = s.get("personale").unwrap();
        assert!(
            !needs_pin(&s, "devstudio/vetrina", dev),
            "il proprietario porta già a dev"
        );
        assert!(
            needs_pin(&s, "devstudio/vetrina", pers),
            "scelto un altro account che vede il repo"
        );
        assert!(
            needs_pin(&s, "sconosciuto/x", dev),
            "proprietario sconosciuto"
        );
    }

    #[test]
    fn dest_check() {
        let d = tempfile::tempdir().unwrap();
        assert!(
            check_dest(&d.path().join("new")).unwrap(),
            "nuova: la crea il comando"
        );
        assert!(!check_dest(d.path()).unwrap(), "vuota già esistente");
        std::fs::write(d.path().join("f"), "x").unwrap();
        assert!(check_dest(d.path()).is_err(), "non vuota");
        assert!(check_dest(&d.path().join("f")).is_err(), "file");
    }
}
