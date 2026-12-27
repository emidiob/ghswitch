//! Protocollo credential helper di git (`ghswitch credential get|store|erase`).
//!
//! Risponde solo per `https://github.com`. Ogni fallimento di `get` stampa su stderr un messaggio
//! chiaro e su stdout `quit=1` (git si ferma invece di chiedere un nome utente). Il valore del token
//! compare solo nella riga `password=` dello stdout.

use crate::accounts::AccountStore;
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::paths::advice;
use crate::prompt::Prompter;
use crate::remote::parse_credential_path;
use crate::resolve::{Reason, ask_account, repo_facts, resolve, set_repo_account};
use crate::tokens::token_store;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;

/// Legge le righe `chiave=valore` fino alla riga vuota (o alla fine dell'input).
pub fn parse_request(input: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in input.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.insert(k.to_string(), v.to_string());
        }
    }
    map
}

fn is_github_https(req: &BTreeMap<String, String>) -> bool {
    let is = |key: &str, want: &str| {
        req.get(key)
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(want))
    };
    is("protocol", "https") && is("host", "github.com")
}

/// Proprietario dal campo `path`. Con percorsi più lunghi di `owner/repo` (es. Git LFS:
/// `owner/repo.git/info/lfs`) contano i primi due segmenti. `None` se `path` manca o non ha la forma giusta.
fn owner_from_path(req: &BTreeMap<String, String>) -> Option<String> {
    let path = req.get("path")?.trim().trim_start_matches('/');
    let first_two: Vec<&str> = path.splitn(3, '/').take(2).collect();
    parse_credential_path(&first_two.join("/")).map(|(owner, _repo)| owner)
}

/// Stampa `msg` su stderr e restituisce lo stdout che ferma git.
fn quit(msg: &str) -> String {
    eprintln!("{msg}");
    "quit=1\n".to_string()
}

fn new_token(account: &str) -> String {
    advice(
        ts!("apri ghswitch, vai in Account e premi «Sostituisci token»"),
        tr!("inseriscine uno con `ghswitch add {account}`"),
    )
}

/// Risposta a `credential get` (testo per stdout). `cwd` è la cartella da cui git ha lanciato l'helper.
pub fn handle_get(
    req: &BTreeMap<String, String>,
    cwd: &Path,
    prompter: &dyn Prompter,
) -> Result<String> {
    if !is_github_https(req) {
        return Ok(String::new());
    }
    let store = AccountStore::load()?;
    let git = Git::new(cwd);
    let facts = repo_facts(&git);
    let resolution = resolve(&store, &facts, owner_from_path(req).as_deref());

    let account = match (resolution.account, resolution.reason) {
        (Some(a), _) => a,
        (None, Reason::UnknownOwner(owner)) => {
            let no_one = tr!(
                "Nessun account per {owner}: {}",
                advice(
                    ts!("apri ghswitch e assegnalo da Progetti"),
                    ts!("lancia `ghswitch use` in questo progetto")
                )
            );
            if store.accounts.is_empty() {
                return Ok(quit(&advice(
                    ts!("Nessun account configurato: apri ghswitch e aggiungine uno"),
                    ts!("Nessun account configurato: aggiungine uno con `ghswitch add`"),
                )));
            }
            match ask_account(&store, &owner, prompter)? {
                Some(a) => {
                    // Fuori da un repo (es. `git clone`) si risponde senza ricordare la scelta.
                    if git.is_repo() {
                        set_repo_account(&git, &a)?;
                    }
                    a
                }
                None => return Ok(quit(&no_one)),
            }
        }
        (None, _) => {
            return Ok(quit(&advice(
                ts!(
                    "Nessun account predefinito e nessun remote GitHub: apri ghswitch e scegli l'account da Progetti"
                ),
                ts!(
                    "Nessun account predefinito e nessun remote GitHub: lancia `ghswitch use` in questo progetto"
                ),
            )));
        }
    };

    let token = match token_store().get(&account.name) {
        Ok(t) => t.filter(|t| !t.is_empty()),
        Err(e) => {
            return Ok(quit(&tr!(
                "Impossibile leggere il token dell'account {}: {e:#}",
                account.name
            )));
        }
    };
    let Some(token) = token else {
        return Ok(quit(&tr!(
            "L'account {} non ha un token: {}",
            account.name,
            new_token(&account.name)
        )));
    };
    if token.contains(['\n', '\r']) {
        return Ok(quit(&tr!(
            "Il token dell'account {} non è valido: {}",
            account.name,
            new_token(&account.name)
        )));
    }
    Ok(format!("username={}\npassword={}\n", account.login, token))
}

/// `credential erase`: GitHub ha rifiutato il token. Avvisa su stderr; non chiede nulla e non scrive su stdout.
pub fn handle_erase(req: &BTreeMap<String, String>, cwd: &Path) -> Result<()> {
    if !is_github_https(req) {
        return Ok(());
    }
    let store = AccountStore::load()?;
    let facts = repo_facts(&Git::new(cwd));
    if let Some(a) = resolve(&store, &facts, owner_from_path(req).as_deref()).account {
        eprintln!(
            "{}",
            tr!(
                "Il token dell'account {} è stato rifiutato da GitHub: {}",
                a.name,
                new_token(&a.name)
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parse_request_reads_pairs_until_blank_line() {
        let m = parse_request("protocol=https\nhost=github.com\npath=a/b.git\n\nignored=1\n");
        assert_eq!(
            m,
            req(&[
                ("protocol", "https"),
                ("host", "github.com"),
                ("path", "a/b.git")
            ])
        );
    }

    #[test]
    fn parse_request_handles_crlf_eof_without_blank_and_equals_in_value() {
        let m = parse_request("host=github.com\r\npassword=a=b\r\nnoequals\r\n");
        assert_eq!(m, req(&[("host", "github.com"), ("password", "a=b")]));
    }

    #[test]
    fn github_https_is_case_insensitive_and_strict() {
        assert!(is_github_https(&req(&[
            ("protocol", "HTTPS"),
            ("host", "GitHub.com")
        ])));
        assert!(!is_github_https(&req(&[
            ("protocol", "http"),
            ("host", "github.com")
        ])));
        assert!(!is_github_https(&req(&[
            ("protocol", "https"),
            ("host", "gitlab.com")
        ])));
        assert!(!is_github_https(&req(&[("host", "github.com")])));
    }

    #[test]
    fn owner_from_path_forms() {
        let o = |p: &str| owner_from_path(&req(&[("path", p)]));
        assert_eq!(o("DevStudio/x.git").as_deref(), Some("DevStudio"));
        assert_eq!(o("dev/x").as_deref(), Some("dev"));
        assert_eq!(o("dev/x.git/info/lfs").as_deref(), Some("dev"));
        assert_eq!(o("dev"), None);
        assert_eq!(o(""), None);
        assert_eq!(owner_from_path(&req(&[])), None);
    }
}
