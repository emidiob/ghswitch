//! Archivio dei token GitHub: Portachiavi del sistema (uso normale) o file JSON (solo test).

use crate::lang::tr;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

/// Nome del servizio nel Portachiavi.
const SERVICE: &str = "ghswitch";

/// Archivio dei token per account. I valori dei token non compaiono mai nei messaggi d'errore.
pub trait TokenStore {
    /// `Ok(None)` se per l'account non c'è nessun token.
    fn get(&self, account: &str) -> Result<Option<String>>;
    fn set(&self, account: &str, token: &str) -> Result<()>;
    /// Idempotente: cancellare un token assente non è un errore.
    fn delete(&self, account: &str) -> Result<()>;
}

/// Token già letti da questo processo: ogni lettura del Portachiavi può far comparire la richiesta
/// della password, e l'app resta aperta a lungo.
struct Cache(Mutex<BTreeMap<String, String>>);

static CACHE: Cache = Cache::new();

impl Cache {
    const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Il blocco resta preso durante `read`: due letture insieme non fanno due richieste.
    fn get_or(
        &self,
        account: &str,
        read: impl FnOnce() -> Result<Option<String>>,
    ) -> Result<Option<String>> {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = map.get(account) {
            return Ok(Some(t.clone()));
        }
        let token = read()?;
        if let Some(t) = &token {
            map.insert(account.to_string(), t.clone());
        }
        Ok(token)
    }

    fn forget(&self, account: &str) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.remove(account);
    }
}

/// Dimentica il token letto: la prossima lettura torna al Portachiavi. Serve se GitHub lo rifiuta,
/// perché può essere stato sostituito da un altro processo.
pub fn forget(account: &str) {
    CACHE.forget(account);
}

/// Portachiavi del sistema (macOS Keychain, Windows Credential Manager).
pub struct KeyringStore;

impl KeyringStore {
    fn entry(account: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, account)
            .with_context(|| tr!("impossibile aprire il Portachiavi"))
    }
}

impl TokenStore for KeyringStore {
    fn get(&self, account: &str) -> Result<Option<String>> {
        CACHE.get_or(account, || match Self::entry(account)?.get_password() {
            Ok(t) => Ok(Some(t)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e).with_context(|| tr!("lettura dal Portachiavi non riuscita")),
        })
    }

    fn set(&self, account: &str, token: &str) -> Result<()> {
        forget(account);
        Self::entry(account)?
            .set_password(token)
            .with_context(|| tr!("scrittura nel Portachiavi non riuscita"))
    }

    fn delete(&self, account: &str) -> Result<()> {
        forget(account);
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e).with_context(|| tr!("cancellazione dal Portachiavi non riuscita")),
        }
    }
}

/// Archivio su file JSON `{account: token}`. SOLO PER I TEST: i token sono in chiaro.
pub struct FileStore {
    path: PathBuf,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn load(&self) -> Result<BTreeMap<String, String>> {
        match std::fs::read_to_string(&self.path) {
            Ok(s) if s.trim().is_empty() => Ok(BTreeMap::new()),
            Ok(s) => serde_json::from_str(&s)
                .with_context(|| tr!("file token non valido: {}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => {
                Err(e).with_context(|| tr!("lettura di {} non riuscita", self.path.display()))
            }
        }
    }

    fn save(&self, map: &BTreeMap<String, String>) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| tr!("creazione di {} non riuscita", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(map)?;
        std::fs::write(&self.path, json)
            .with_context(|| tr!("scrittura di {} non riuscita", self.path.display()))
    }
}

impl TokenStore for FileStore {
    fn get(&self, account: &str) -> Result<Option<String>> {
        Ok(self.load()?.remove(account))
    }

    fn set(&self, account: &str, token: &str) -> Result<()> {
        let mut map = self.load()?;
        map.insert(account.to_string(), token.to_string());
        self.save(&map)
    }

    fn delete(&self, account: &str) -> Result<()> {
        let mut map = self.load()?;
        if map.remove(account).is_some() {
            self.save(&map)?;
        }
        Ok(())
    }
}

/// `FileStore` se `GHSWITCH_TOKEN_FILE` è impostata (solo test), altrimenti `KeyringStore`.
pub fn token_store() -> Box<dyn TokenStore> {
    match std::env::var_os("GHSWITCH_TOKEN_FILE") {
        Some(p) if !p.is_empty() => Box::new(FileStore::new(PathBuf::from(p))),
        _ => Box::new(KeyringStore),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::test_env;

    fn store() -> (tempfile::TempDir, FileStore) {
        let d = tempfile::tempdir().unwrap();
        let s = FileStore::new(d.path().join("tokens.json"));
        (d, s)
    }

    #[test]
    fn get_assente_senza_file() {
        let (_d, s) = store();
        assert_eq!(s.get("lavoro").unwrap(), None);
    }

    #[test]
    fn set_poi_get() {
        let (_d, s) = store();
        s.set("lavoro", "ghp_abc").unwrap();
        assert_eq!(s.get("lavoro").unwrap().as_deref(), Some("ghp_abc"));
        assert_eq!(s.get("altro").unwrap(), None);
    }

    #[test]
    fn set_sovrascrive_e_conserva_gli_altri() {
        let (_d, s) = store();
        s.set("a", "1").unwrap();
        s.set("b", "2").unwrap();
        s.set("a", "3").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("3"));
        assert_eq!(s.get("b").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn delete_rimuove_ed_e_idempotente() {
        let (_d, s) = store();
        s.set("a", "1").unwrap();
        s.set("b", "2").unwrap();
        s.delete("a").unwrap();
        assert_eq!(s.get("a").unwrap(), None);
        assert_eq!(s.get("b").unwrap().as_deref(), Some("2"));
        s.delete("a").unwrap();
        s.delete("mai-esistito").unwrap();
    }

    #[test]
    fn delete_senza_file_non_crea_nulla() {
        let (d, s) = store();
        s.delete("a").unwrap();
        assert!(!d.path().join("tokens.json").exists());
    }

    #[test]
    fn file_corrotto_da_errore_senza_rivelare_il_contenuto() {
        let (d, s) = store();
        std::fs::write(d.path().join("tokens.json"), "ghp_segreto non json").unwrap();
        let err = format!("{:#}", s.get("a").unwrap_err());
        assert!(!err.contains("ghp_segreto"), "{err}");
    }

    #[test]
    fn crea_le_cartelle_mancanti() {
        let d = tempfile::tempdir().unwrap();
        let s = FileStore::new(d.path().join("x/y/tokens.json"));
        s.set("a", "1").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("1"));
    }

    #[test]
    fn token_store_usa_il_file_se_la_variabile_e_impostata() {
        let _g = test_env::lock();
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("t.json");
        test_env::set("GHSWITCH_TOKEN_FILE", &file);
        let s = token_store();
        s.set("a", "tok").unwrap();
        assert_eq!(s.get("a").unwrap().as_deref(), Some("tok"));
        assert!(file.exists());
        test_env::unset("GHSWITCH_TOKEN_FILE");
    }

    #[test]
    fn a_token_is_read_once_until_forgotten() {
        let c = Cache::new();
        let reads = std::cell::Cell::new(0);
        let read = |t: Option<&str>| {
            reads.set(reads.get() + 1);
            Ok(t.map(String::from))
        };
        assert_eq!(c.get_or("a", || read(None)).unwrap(), None);
        assert!(c.get_or("a", || anyhow::bail!("negato")).is_err());
        for _ in 0..3 {
            let got = c.get_or("a", || read(Some("t"))).unwrap();
            assert_eq!(got.as_deref(), Some("t"));
        }
        assert_eq!(reads.get(), 2);
        c.forget("a");
        let got = c.get_or("a", || read(Some("nuovo"))).unwrap();
        assert_eq!(got.as_deref(), Some("nuovo"));
    }

    /// Manuale: tocca il Portachiavi reale (può chiedere l'accesso).
    /// `cargo test tokens -- --ignored`
    #[test]
    #[ignore = "usa il Portachiavi reale"]
    fn keyring_set_get_delete() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let account = format!("ghswitch-test-{}-{nanos}", std::process::id());
        let s = KeyringStore;
        assert_eq!(s.get(&account).unwrap(), None);
        s.set(&account, "valore-di-prova").unwrap();
        assert_eq!(s.get(&account).unwrap().as_deref(), Some("valore-di-prova"));
        s.delete(&account).unwrap();
        assert_eq!(s.get(&account).unwrap(), None);
        s.delete(&account).unwrap();
    }
}
