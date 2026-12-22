//! `ghswitch repos [--account nome] [--no-local]`: i repo GitHub di ogni account, con la copia locale se c'è.
use crate::accounts::{Account, AccountStore};
use crate::commands::owner::client_for;
use crate::discover::{DEFAULT_DEPTH, find_repos};
use crate::git::Git;
use crate::github::RepoInfo;
use crate::lang::tr;
use crate::remote::parse_github_url;
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// I repo di ogni account dato, più recenti per primi. Un errore su un account (token mancante o
/// rifiutato, SSO, rete) non ferma gli altri: resta nel risultato di quell'account.
pub(crate) fn list_repos<'a>(
    accounts: &[&'a Account],
) -> Vec<(&'a Account, Result<Vec<RepoInfo>>)> {
    accounts
        .iter()
        .map(|&account| {
            let repos = client_for(account)
                .and_then(|gh| gh.repos())
                .map(|mut repos| {
                    repos.sort_by(|a, b| {
                        b.updated_at
                            .cmp(&a.updated_at)
                            .then_with(|| a.full_name.cmp(&b.full_name))
                    });
                    repos
                });
            (account, repos)
        })
        .collect()
}

/// La data (`AAAA-MM-GG`) di un `updated_at` ISO 8601.
pub(crate) fn short_date(updated_at: &str) -> &str {
    updated_at.get(..10).unwrap_or(if updated_at.is_empty() {
        "sconosciuto"
    } else {
        updated_at
    })
}

pub(crate) fn visibility(private: bool) -> &'static str {
    if private { "privato" } else { "pubblico" }
}

/// Chiave per confrontare un repo senza distinguere maiuscole e minuscole.
fn key(owner: &str, repo: &str) -> String {
    format!(
        "{}/{}",
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase()
    )
}

/// Le copie locali sotto la home, per `owner/repo` in minuscolo: i repo trovati da `find_repos` con un
/// remote GitHub (qualunque) che punta a quel repo.
fn local_copies() -> BTreeMap<String, Vec<PathBuf>> {
    let mut map: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let Some(home) = dirs::home_dir() else {
        return map;
    };
    for path in find_repos(&home, DEFAULT_DEPTH) {
        for (_, url) in Git::new(&path).remotes() {
            if let Some(r) = parse_github_url(&url) {
                let paths = map.entry(key(&r.owner, &r.repo)).or_default();
                if !paths.contains(&path) {
                    paths.push(path.clone());
                }
            }
        }
    }
    map
}

pub fn run(account: Option<String>, no_local: bool) -> Result<()> {
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        bail!(
            "{}",
            tr!("Nessun account configurato. Aggiungine uno con `ghswitch add`.")
        );
    }
    let chosen: Vec<&Account> = match account.as_deref() {
        Some(name) => match store.get(name) {
            Some(a) => vec![a],
            None => {
                let names: Vec<&str> = store.accounts.iter().map(|a| a.name.as_str()).collect();
                bail!(
                    "{}",
                    tr!(
                        "Non esiste nessun account \"{name}\". Account disponibili: {}.",
                        names.join(", ")
                    )
                );
            }
        },
        None => store.accounts.iter().collect(),
    };
    let local = if no_local {
        BTreeMap::new()
    } else {
        local_copies()
    };

    let mut failed = 0;
    for (account, repos) in list_repos(&chosen) {
        println!("{} ({})", account.name, account.login);
        match repos {
            Err(e) => {
                failed += 1;
                eprintln!(
                    "{}",
                    tr!(
                        "  Non riesco a leggere i repo dell'account \"{}\": {e:#}",
                        account.name
                    )
                );
            }
            Ok(repos) if repos.is_empty() => println!("{}", tr!("  Nessun repo.")),
            Ok(repos) => {
                let width = repos
                    .iter()
                    .map(|r| r.full_name.chars().count())
                    .max()
                    .unwrap_or(0);
                for r in &repos {
                    let mut line = tr!(
                        "  {:<width$}  {:<8}  aggiornato {}",
                        r.full_name,
                        visibility(r.private),
                        short_date(&r.updated_at)
                    );
                    let copies = r
                        .full_name
                        .split_once('/')
                        .and_then(|(o, n)| local.get(&key(o, n)));
                    if let Some(paths) = copies {
                        let paths: Vec<String> =
                            paths.iter().map(|p| p.display().to_string()).collect();
                        line.push_str(&tr!("  locale: {}", paths.join(", ")));
                    }
                    println!("{line}");
                }
            }
        }
    }
    if failed > 0 {
        bail!(
            "{}",
            tr!("Non sono riuscito a leggere i repo di {failed} account (vedi sopra).")
        );
    }
    Ok(())
}
