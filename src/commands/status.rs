//! `ghswitch status`: quale account userà il repo corrente e se l'identità dei commit coincide.
use crate::accounts::AccountStore;
use crate::git::Git;
use crate::hooks::{enforced_account, identity_left_alone};
use crate::lang::{tr, ts};
use crate::resolve::{Reason, identity_for, repo_facts, resolve};
use anyhow::{Result, bail};

/// Email dentro `<…>` dell'output di `git var GIT_AUTHOR_IDENT` («Nome <email> 1700000000 +0100»).
fn ident_email(ident: &str) -> Option<&str> {
    let end = ident.rfind('>')?;
    let start = ident[..end].rfind('<')?;
    Some(&ident[start + 1..end])
}

/// `origin` se c'è, altrimenti il primo remote.
fn shown_remote(remotes: &[(String, String)]) -> Option<&str> {
    remotes
        .iter()
        .find(|(n, _)| n == "origin")
        .or_else(|| remotes.first())
        .map(|(_, url)| url.as_str())
}

pub fn run() -> Result<()> {
    let git = Git::new(".");
    if !git.is_repo() {
        bail!(
            "{}",
            tr!("Non sei in un progetto git. Entra nella cartella del progetto e riprova.")
        );
    }
    let store = AccountStore::load()?;
    let facts = repo_facts(&git);
    let resolution = resolve(&store, &facts, None);

    if let Some(pinned) = &facts.explicit
        && store.get(pinned).is_none()
    {
        println!(
            "{}",
            tr!("⚠ ghswitch.account={pinned} non esiste più: ghswitch use <account>")
        );
    }

    let left_alone = identity_left_alone(&git, &resolution);
    match (&resolution.account, &resolution.reason) {
        // Stessa regola del pre-commit: repo senza remote GitHub con un'identità locale sua.
        _ if left_alone => {
            let name = git.config_get_local("user.name").unwrap_or_default();
            let email = git.config_get_local("user.email").unwrap_or_default();
            println!(
                "{}",
                tr!(
                    "Questo progetto → identità locale lasciata com'è (nessun remote GitHub) · {name} <{email}>"
                )
            );
        }
        (Some(account), reason) => {
            let why = match reason {
                Reason::Explicit => ts!("scelto da te").to_string(),
                Reason::Owner(owner) => tr!("proprietario {owner}"),
                _ => "predefinito".to_string(),
            };
            let (name, email) = identity_for(account);
            println!(
                "{}",
                tr!(
                    "Questo progetto → {} ({why}) · {name} <{email}>",
                    account.name
                )
            );
        }
        (None, Reason::UnknownOwner(owner)) => {
            println!(
                "{}",
                tr!("Questo progetto → nessun account per il proprietario \"{owner}\".")
            );
            println!(
                "{}",
                tr!(
                    "Scegli l'account con `ghswitch use <nome>`; se serve un account nuovo, aggiungilo con `ghswitch add`."
                )
            );
        }
        (None, _) => {
            println!(
                "{}",
                tr!(
                    "Questo progetto → nessun account: non c'è un remote GitHub e manca l'account predefinito."
                )
            );
            println!(
                "{}",
                tr!(
                    "Imposta il predefinito con `ghswitch default <nome>` o scegli con `ghswitch use <nome>`."
                )
            );
        }
    }

    match shown_remote(&facts.remotes) {
        Some(url) => println!("{}", tr!("Remote: {url}")),
        None => println!("{}", tr!("Remote: nessuno")),
    }

    if let Some(account) = enforced_account(&git, &resolution) {
        match git.run(&["var", "GIT_AUTHOR_IDENT"]) {
            Ok(ident) => {
                let effective = ident_email(&ident).unwrap_or("").trim();
                if !effective.eq_ignore_ascii_case(account.commit_email.trim()) {
                    println!("{}", tr!("⚠ i commit userebbero {effective}"));
                }
            }
            Err(_) => println!(
                "{}",
                tr!(
                    "⚠ non c'è un'identità git configurata: i commit falliranno. Lancia `ghswitch setup` o `ghswitch use <nome>`."
                )
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_is_taken_from_the_angle_brackets() {
        assert_eq!(
            ident_email("Mario Rossi <mario@x.it> 1700000000 +0100\n"),
            Some("mario@x.it")
        );
        assert_eq!(ident_email("A <b> <c@d.it> 1 +0000"), Some("c@d.it"));
        assert_eq!(ident_email("senza email"), None);
    }

    #[test]
    fn origin_is_preferred_for_display() {
        let r = vec![
            ("up".to_string(), "u".to_string()),
            ("origin".to_string(), "o".to_string()),
        ];
        assert_eq!(shown_remote(&r), Some("o"));
        assert_eq!(shown_remote(&r[..1]), Some("u"));
        assert_eq!(shown_remote(&[]), None);
    }
}
