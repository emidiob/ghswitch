//! `ghswitch list`: elenco degli account (mai i token).
use crate::accounts::{Account, AccountStore};
use crate::lang::{tr, ts};
use anyhow::Result;

fn owners_text(a: &Account) -> String {
    if a.owners.is_empty() {
        "-".to_string()
    } else {
        a.owners.join(", ")
    }
}

/// Righe `nome  login  email  proprietari  [predefinito]`, colonne allineate.
pub fn render(store: &AccountStore) -> Vec<String> {
    let width = |f: &dyn Fn(&Account) -> usize| store.accounts.iter().map(f).max().unwrap_or(0);
    let (w_name, w_login, w_email) = (
        width(&|a| a.name.chars().count()),
        width(&|a| a.login.chars().count()),
        width(&|a| a.commit_email.chars().count()),
    );
    store
        .accounts
        .iter()
        .map(|a| {
            let default = if store.default.as_deref() == Some(a.name.as_str()) {
                ts!("  [predefinito]")
            } else {
                ""
            };
            format!(
                "{:<w_name$}  {:<w_login$}  {:<w_email$}  {}{default}",
                a.name,
                a.login,
                a.commit_email,
                owners_text(a)
            )
        })
        .collect()
}

pub fn run() -> Result<()> {
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        println!(
            "{}",
            tr!("Nessun account configurato. Aggiungine uno con `ghswitch add`.")
        );
        return Ok(());
    }
    for line in render(&store) {
        println!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(name: &str, login: &str, owners: &[&str]) -> Account {
        Account {
            name: name.into(),
            login: login.into(),
            commit_name: "N".into(),
            commit_email: format!("{name}@x.it"),
            owners: owners.iter().map(|o| o.to_string()).collect(),
        }
    }

    #[test]
    fn columns_are_aligned_and_default_is_marked() {
        let mut s = AccountStore::default();
        s.add(acc("dev", "devstudio", &["devstudio", "studio-org"]))
            .unwrap();
        s.add(acc("personale", "elenab", &[])).unwrap();
        s.set_default("personale").unwrap();
        let lines = render(&s);
        assert_eq!(
            lines[0],
            "dev        devstudio  dev@x.it        devstudio, studio-org"
        );
        assert_eq!(
            lines[1],
            "personale  elenab     personale@x.it  -  [predefinito]"
        );
    }
}
