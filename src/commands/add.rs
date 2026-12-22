//! `ghswitch add [nome]`: aggiunge un account (o ruota il token di uno esistente).
use crate::accounts::{Account, AccountStore, check_name};
use crate::github::GitHub;
use crate::lang::{tr, ts};
use crate::prompt::Prompter;
use crate::tokens::token_store;
use anyhow::{Result, bail};

fn no_ask() -> &'static str {
    ts!("Non posso fare domande da qui: lancia `ghswitch add` in un terminale.")
}
fn no_ask_token() -> &'static str {
    ts!(
        "Il token si inserisce a mano e non si legge da argomenti né da variabili d'ambiente: \
     lancia `ghswitch add` in un terminale."
    )
}

/// Testo non vuoto (senza spazi ai bordi) chiesto all'utente.
fn ask(prompter: &dyn Prompter, label: &str) -> Result<String> {
    match prompter.input(label, false)? {
        None => bail!(no_ask()),
        Some(v) if v.trim().is_empty() => {
            bail!("{}", tr!("{label}: la risposta non può essere vuota."))
        }
        Some(v) => Ok(v.trim().to_string()),
    }
}

fn ask_token(prompter: &dyn Prompter) -> Result<String> {
    match prompter.input(
        ts!("Token GitHub (classic, con scope `repo` e `read:org`; non si vede mentre lo scrivi)"),
        true,
    )? {
        None => bail!(no_ask_token()),
        Some(v) if v.trim().is_empty() => bail!("{}", tr!("Il token non può essere vuoto.")),
        Some(v) => Ok(v.trim().to_string()),
    }
}

/// Avvisi sugli scope del token. Senza header `X-OAuth-Scopes` (token fine-grained) non si può sapere.
pub fn scope_warnings(scopes: &[String]) -> Vec<String> {
    if scopes.is_empty() {
        return vec![
            ts!("Attenzione: GitHub non mi dice gli scope di questo token (forse è fine-grained). \
             Consiglio un token classic con `repo` e `read:org`: un token fine-grained vale per un solo proprietario.")
                .to_string(),
        ];
    }
    let has = |names: &[&str]| scopes.iter().any(|s| names.contains(&s.as_str()));
    let mut out = Vec::new();
    if !has(&["repo"]) {
        out.push(ts!("Attenzione: al token manca lo scope `repo`: senza non potrà leggere né scrivere i repo privati.").to_string());
    }
    if !has(&["read:org", "write:org", "admin:org"]) {
        out.push(
            ts!("Attenzione: al token manca lo scope `read:org`: senza non vedo le tue organizzazioni e non posso proporle come proprietari.")
                .to_string(),
        );
    }
    out
}

/// Il login per primo, poi le organizzazioni, senza doppioni (maiuscole ignorate).
pub(crate) fn owner_candidates(login: &str, orgs: Vec<String>) -> Vec<String> {
    let mut out = vec![login.to_string()];
    for org in orgs {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&org)) {
            out.push(org);
        }
    }
    out
}

pub fn run(name: Option<String>, prompter: &dyn Prompter) -> Result<()> {
    let mut store = AccountStore::load()?;
    let name = match name {
        Some(n) => n,
        None => ask(
            prompter,
            ts!("Nome breve dell'account (es. personale, dev)"),
        )?,
    };
    check_name(&name)?;
    match store.get(&name).cloned() {
        Some(existing) => update_token(&existing, prompter),
        None => add_new(&mut store, name, prompter),
    }
}

/// Account già presente: si cambia solo il token, dopo aver controllato che sia dello stesso utente.
fn update_token(existing: &Account, prompter: &dyn Prompter) -> Result<()> {
    println!(
        "{}",
        tr!(
            "L'account \"{}\" esiste già: aggiorno solo il token.",
            existing.name
        )
    );
    let token = ask_token(prompter)?;
    let (login, scopes) = GitHub::new(&token).user()?;
    if !login.eq_ignore_ascii_case(&existing.login) {
        bail!(
            "{}",
            tr!(
                "Il token appartiene a \"{login}\", ma l'account \"{}\" è di \"{}\". Non ho cambiato niente.",
                existing.name,
                existing.login
            )
        );
    }
    token_store().set(&existing.name, &token)?;
    for w in scope_warnings(&scopes) {
        println!("{w}");
    }
    println!(
        "{}",
        tr!("Token dell'account \"{}\" aggiornato.", existing.name)
    );
    Ok(())
}

/// Salva un account nuovo e il suo token (insieme o niente). Il primo diventa il predefinito:
/// restituisce `true` in quel caso.
pub(crate) fn store_new(store: &mut AccountStore, account: Account, token: &str) -> Result<bool> {
    let name = account.name.clone();
    let first = store.default.is_none();
    store.add(account)?;
    if first {
        store.set_default(&name)?;
    }
    let tokens = token_store();
    tokens.set(&name, token)?;
    if let Err(e) = store.save() {
        let _ = tokens.delete(&name); // niente token orfano se l'account non è stato salvato
        return Err(e);
    }
    Ok(first)
}

fn add_new(store: &mut AccountStore, name: String, prompter: &dyn Prompter) -> Result<()> {
    let commit_name = ask(prompter, ts!("Nome per i commit (es. Mario Rossi)"))?;
    let commit_email = ask(prompter, ts!("Email per i commit"))?;
    if !commit_email.contains('@') {
        bail!("{}", tr!("\"{commit_email}\" non sembra un'email."));
    }
    let token = ask_token(prompter)?;

    let github = GitHub::new(&token);
    let (login, scopes) = github.user()?;
    println!("{}", tr!("Token valido: sei \"{login}\" su GitHub."));
    for w in scope_warnings(&scopes) {
        println!("{w}");
    }

    let orgs = match github.orgs() {
        Ok(o) => o,
        Err(e) => {
            println!(
                "{}",
                tr!(
                    "Non riesco a leggere le tue organizzazioni ({e:#}): propongo solo \"{login}\"."
                )
            );
            Vec::new()
        }
    };
    let candidates = owner_candidates(&login, orgs);
    let preselected: Vec<bool> = (0..candidates.len()).map(|i| i == 0).collect();
    let Some(picked) = prompter.choose_many(
        ts!("Quali proprietari GitHub gestisce questo account? (i repo di questi proprietari useranno questo account)"),
        &candidates,
        &preselected,
    )?
    else {
        bail!("{}", tr!("Annullato: non ho salvato niente."));
    };
    let owners: Vec<String> = picked.into_iter().map(|i| candidates[i].clone()).collect();

    let account = Account {
        name: name.clone(),
        login: login.clone(),
        commit_name,
        commit_email,
        owners: owners.clone(),
    };
    let first = store_new(store, account, &token)?;
    if owners.is_empty() {
        println!(
            "{}",
            tr!(
                "Account \"{name}\" aggiunto (login {login}), senza proprietari: nessun repo lo userà in automatico."
            )
        );
    } else {
        println!(
            "{}",
            tr!(
                "Account \"{name}\" aggiunto (login {login}); proprietari: {}.",
                owners.join(", ")
            )
        );
    }
    if first {
        println!(
            "{}",
            tr!("Account predefinito: {name} (cambialo con `ghswitch default <nome>`).")
        );
    }
    super::sync_after_change(store)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn warns_about_each_missing_scope() {
        assert!(scope_warnings(&s(&["repo", "read:org"])).is_empty());
        assert!(scope_warnings(&s(&["repo", "admin:org"])).is_empty());
        let w = scope_warnings(&s(&["repo"]));
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("read:org"));
        let w = scope_warnings(&s(&["gist"]));
        assert_eq!(w.len(), 2);
        assert!(w[0].contains("`repo`") && w[1].contains("read:org"));
    }

    #[test]
    fn empty_scopes_mean_unknown_not_missing() {
        let w = scope_warnings(&[]);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("fine-grained"));
    }

    #[test]
    fn candidates_put_login_first_and_dedupe_ignoring_case() {
        assert_eq!(
            owner_candidates("Dev", s(&["org", "dev", "ORG", "altra"])),
            s(&["Dev", "org", "altra"])
        );
    }
}
