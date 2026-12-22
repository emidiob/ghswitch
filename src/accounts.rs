//! Archivio degli account (`accounts.toml`). Non contiene mai token.

use crate::lang::tr;
use crate::paths;
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Account {
    pub name: String,
    pub login: String,
    pub commit_name: String,
    pub commit_email: String,
    #[serde(default)]
    pub owners: Vec<String>,
}

#[derive(Default, Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct AccountStore {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default)]
    pub accounts: Vec<Account>,
}

/// Il nome diventa nome di file e chiave della config git: `^[a-z0-9][a-z0-9_-]*$`.
fn is_slug(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Errore chiaro se `name` non è un nome account valido (vedi `is_slug`).
pub fn check_name(name: &str) -> Result<()> {
    if is_slug(name) {
        return Ok(());
    }
    bail!(
        "{}",
        tr!(
            "Il nome account \"{name}\" non è valido: usa solo lettere minuscole, cifre, «-» e «_», e inizia con una lettera o una cifra."
        )
    )
}

impl AccountStore {
    /// File assente → archivio vuoto.
    pub fn load() -> Result<Self> {
        let path = paths::accounts_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text)
                .with_context(|| tr!("File degli account non valido: {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| tr!("Impossibile leggere {}", path.display())),
        }
    }

    /// Scrittura atomica: file temporaneo nella stessa cartella, poi rename.
    pub fn save(&self) -> Result<()> {
        let path = paths::accounts_file();
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)
            .with_context(|| tr!("Impossibile creare {}", dir.display()))?;
        let text = toml::to_string_pretty(self)
            .with_context(|| tr!("Impossibile serializzare gli account"))?;
        let tmp = dir.join(format!(".accounts.toml.{}.tmp", std::process::id()));
        let result = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(e) = result {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| tr!("Impossibile scrivere {}", path.display()));
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.name == name)
    }

    /// L'account che possiede `owner` (senza distinguere maiuscole/minuscole).
    pub fn owner_of(&self, owner: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|a| a.owners.iter().any(|o| o.eq_ignore_ascii_case(owner)))
    }

    /// Aggiunge un account. I proprietari vengono ripuliti dagli spazi ai bordi; uno vuoto è un errore.
    pub fn add(&mut self, mut a: Account) -> Result<()> {
        check_name(&a.name)?;
        for owner in &mut a.owners {
            *owner = owner.trim().to_string();
            if owner.is_empty() {
                bail!("{}", tr!("Un proprietario non può essere vuoto."));
            }
        }
        if self.get(&a.name).is_some() {
            bail!("{}", tr!("Esiste già un account chiamato \"{}\".", a.name));
        }
        for (i, owner) in a.owners.iter().enumerate() {
            let lower = owner.to_ascii_lowercase();
            if a.owners[..i].iter().any(|o| o.eq_ignore_ascii_case(owner)) {
                bail!("{}", tr!("Il proprietario \"{lower}\" è ripetuto."));
            }
            if let Some(other) = self.owner_of(owner) {
                bail!(
                    "{}",
                    tr!(
                        "Il proprietario \"{lower}\" è già assegnato all'account \"{}\". \
                     Per cambiarlo usa `ghswitch use` oppure rimuovilo prima da quell'account.",
                        other.name
                    )
                );
            }
        }
        self.accounts.push(a);
        Ok(())
    }

    /// Sostituisce l'account `name` con `new` (stesso posto, predefinito compreso). Se `new` non è
    /// valido non cambia niente.
    pub fn replace(&mut self, name: &str, new: Account) -> Result<Account> {
        let mut next = self.clone();
        let i = next
            .accounts
            .iter()
            .position(|a| a.name == name)
            .ok_or_else(|| anyhow!("{}", tr!("Nessun account chiamato \"{name}\".")))?;
        let old = next.accounts.remove(i);
        let new_name = new.name.clone();
        next.add(new)?;
        let added = next.accounts.pop().expect("appena aggiunto");
        next.accounts.insert(i, added);
        if next.default.as_deref() == Some(name) {
            next.default = Some(new_name);
        }
        *self = next;
        Ok(old)
    }

    pub fn remove(&mut self, name: &str) -> Result<Account> {
        let i = self
            .accounts
            .iter()
            .position(|a| a.name == name)
            .ok_or_else(|| anyhow!("{}", tr!("Nessun account chiamato \"{name}\".")))?;
        if self.default.as_deref() == Some(name) {
            self.default = None;
        }
        Ok(self.accounts.remove(i))
    }

    pub fn set_default(&mut self, name: &str) -> Result<()> {
        if self.get(name).is_none() {
            bail!("{}", tr!("Nessun account chiamato \"{name}\"."));
        }
        self.default = Some(name.to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;

    fn acc(name: &str, owners: &[&str]) -> Account {
        Account {
            name: name.into(),
            login: format!("{name}-login"),
            commit_name: "Nome Cognome".into(),
            commit_email: format!("{name}@example.com"),
            owners: owners.iter().map(|o| o.to_string()).collect(),
        }
    }

    #[test]
    fn add_rejects_duplicate_owner_case_insensitive() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &["devstudio"])).unwrap();
        let e = s.add(acc("fm", &["DevStudio"])).unwrap_err();
        assert!(e.to_string().contains("devstudio"));
        assert!(e.to_string().contains("ghswitch use"));
    }

    #[test]
    fn add_rejects_empty_or_blank_owners() {
        for bad in ["", "   ", "\t"] {
            let mut s = AccountStore::default();
            assert!(s.add(acc("dev", &["ok", bad])).is_err(), "{bad:?}");
            assert!(s.accounts.is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn add_trims_owners_and_detects_duplicates_after_trimming() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &["  devstudio "])).unwrap();
        assert_eq!(s.get("dev").unwrap().owners, vec!["devstudio"]);
        assert!(s.add(acc("fm", &["DevStudio  "])).is_err());
        assert!(AccountStore::default().add(acc("x", &["a", " A"])).is_err());
    }

    #[test]
    fn add_rejects_duplicate_name() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &[])).unwrap();
        assert!(s.add(acc("dev", &[])).is_err());
    }

    #[test]
    fn same_login_two_profiles_allowed() {
        let mut s = AccountStore::default();
        let mut a = acc("p1", &["x"]);
        let mut b = acc("p2", &["y"]);
        a.login = "elenab".into();
        b.login = "elenab".into();
        s.add(a).unwrap();
        s.add(b).unwrap();
    }

    #[test]
    fn owner_of_case_insensitive() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &["devstudio"])).unwrap();
        assert_eq!(s.owner_of("DEVSTUDIO").unwrap().name, "dev");
        assert!(s.owner_of("altro").is_none());
    }

    #[test]
    fn roundtrip_file() {
        let _g = paths::test_env::lock();
        let d = tempfile::tempdir().unwrap();
        paths::test_env::set("GHSWITCH_CONFIG_DIR", d.path());
        let mut s = AccountStore::default();
        s.add(acc("dev", &["devstudio"])).unwrap();
        s.set_default("dev").unwrap();
        s.save().unwrap();
        assert_eq!(AccountStore::load().unwrap(), s);
        assert!(
            !std::fs::read_to_string(paths::accounts_file())
                .unwrap()
                .contains("token")
        );
        paths::test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[test]
    fn roundtrip_empty_store_without_default() {
        let _g = paths::test_env::lock();
        let d = tempfile::tempdir().unwrap();
        paths::test_env::set("GHSWITCH_CONFIG_DIR", d.path());
        let s = AccountStore::default();
        s.save().unwrap();
        assert_eq!(AccountStore::load().unwrap(), s);
        paths::test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[test]
    fn load_missing_file_is_empty() {
        let _g = paths::test_env::lock();
        let d = tempfile::tempdir().unwrap();
        paths::test_env::set("GHSWITCH_CONFIG_DIR", d.path().join("non-esiste"));
        assert_eq!(AccountStore::load().unwrap(), AccountStore::default());
        paths::test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temp_files() {
        let _g = paths::test_env::lock();
        let d = tempfile::tempdir().unwrap();
        paths::test_env::set("GHSWITCH_CONFIG_DIR", d.path().join("nuova/cartella"));
        let mut s = AccountStore::default();
        s.add(acc("dev", &[])).unwrap();
        s.save().unwrap();
        s.save().unwrap();
        let names: Vec<_> = std::fs::read_dir(paths::config_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["accounts.toml"]);
        paths::test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[test]
    fn load_invalid_toml_is_error() {
        let _g = paths::test_env::lock();
        let d = tempfile::tempdir().unwrap();
        paths::test_env::set("GHSWITCH_CONFIG_DIR", d.path());
        std::fs::write(paths::accounts_file(), "questo non è toml [[").unwrap();
        assert!(AccountStore::load().is_err());
        paths::test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[test]
    fn remove_default_clears_default() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &[])).unwrap();
        s.set_default("dev").unwrap();
        let removed = s.remove("dev").unwrap();
        assert_eq!(removed.name, "dev");
        assert_eq!(s.default, None);
        assert!(s.accounts.is_empty());
    }

    #[test]
    fn remove_other_keeps_default_and_unknown_is_error() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &[])).unwrap();
        s.add(acc("fm", &[])).unwrap();
        s.set_default("dev").unwrap();
        s.remove("fm").unwrap();
        assert_eq!(s.default.as_deref(), Some("dev"));
        assert!(s.remove("fm").is_err());
    }

    #[test]
    fn set_default_unknown_is_error() {
        let mut s = AccountStore::default();
        assert!(s.set_default("nessuno").is_err());
        assert_eq!(s.default, None);
    }

    #[test]
    fn name_must_be_slug() {
        assert!(AccountStore::default().add(acc("Dev Studio", &[])).is_err());
        for bad in ["", "-dev", "_dev", "Dev", "dev studio", "dév", "a/b", "a.b"] {
            assert!(
                AccountStore::default().add(acc(bad, &[])).is_err(),
                "{bad:?}"
            );
        }
        for good in ["dev", "d", "0dev", "dev-studio", "dev_studio2"] {
            assert!(
                AccountStore::default().add(acc(good, &[])).is_ok(),
                "{good:?}"
            );
        }
    }

    #[test]
    fn get_by_name() {
        let mut s = AccountStore::default();
        s.add(acc("dev", &[])).unwrap();
        assert_eq!(s.get("dev").unwrap().name, "dev");
        assert!(s.get("fm").is_none());
    }
}
