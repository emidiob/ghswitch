//! Percorsi della configurazione di ghswitch.

use std::path::PathBuf;

/// Cartella di configurazione.
///
/// Se `GHSWITCH_CONFIG_DIR` è impostata (variabile pensata per i test) vince su tutto.
/// Altrimenti: `dirs::config_dir()/ghswitch` su Windows, `~/.config/ghswitch` altrove (macOS incluso).
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("GHSWITCH_CONFIG_DIR") {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ghswitch")
    } else {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("ghswitch")
    }
}

pub fn accounts_file() -> PathBuf {
    config_dir().join("accounts.toml")
}

/// File di identità git per account (`includeIf`).
pub fn identity_dir() -> PathBuf {
    config_dir().join("git")
}

/// Script di passaggio per `core.hooksPath`.
pub fn hooks_dir() -> PathBuf {
    config_dir().join("hooks")
}

/// Il `core.hooksPath` globale che c'era prima di `setup` (non di ghswitch), da rimettere con `uninstall`.
pub fn previous_hooks_path_file() -> PathBuf {
    config_dir().join("core-hookspath-precedente")
}

/// La lingua scelta nelle impostazioni (assente: quella del computer).
pub fn language_file() -> PathBuf {
    config_dir().join("language")
}

/// C'è se dai commit nuovi vanno tolte le firme degli assistenti AI.
pub fn no_ai_signatures_file() -> PathBuf {
    config_dir().join("no-ai-signatures")
}

/// File con il percorso dell'eseguibile dell'app grafica (lo scrive l'app quando si apre).
pub fn app_path_file() -> PathBuf {
    config_dir().join("app-path")
}

/// L'eseguibile dell'app grafica, se è installata e c'è ancora.
pub fn app_exe() -> Option<PathBuf> {
    let text = std::fs::read_to_string(app_path_file()).ok()?;
    let path = PathBuf::from(text.trim_end_matches(['\n', '\r']));
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// Cosa consigliare all'utente: con l'app installata il comando `ghswitch` può non essere nel terminale.
pub fn advice(app: impl Into<String>, terminal: impl Into<String>) -> String {
    if app_exe().is_some() {
        app.into()
    } else {
        terminal.into()
    }
}

/// Backup di `~/.gitconfig`.
pub fn backup_dir() -> PathBuf {
    config_dir().join("backup")
}

/// Aiuti per i test che modificano variabili d'ambiente (condivise tra thread).
#[cfg(test)]
pub(crate) mod test_env {
    use std::ffi::OsStr;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Da tenere in vita per tutto il test: serializza i test che toccano l'ambiente.
    pub fn lock() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(key: &str, value: impl AsRef<OsStr>) {
        // SAFETY: l'accesso all'ambiente nei test è serializzato da ENV_LOCK.
        unsafe { std::env::set_var(key, value) }
    }

    pub fn unset(key: &str) {
        // SAFETY: vedi `set`.
        unsafe { std::env::remove_var(key) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_wins() {
        let _g = test_env::lock();
        let d = tempfile::tempdir().unwrap();
        test_env::set("GHSWITCH_CONFIG_DIR", d.path());
        assert_eq!(config_dir(), d.path());
        assert_eq!(accounts_file(), d.path().join("accounts.toml"));
        assert_eq!(identity_dir(), d.path().join("git"));
        assert_eq!(hooks_dir(), d.path().join("hooks"));
        assert_eq!(backup_dir(), d.path().join("backup"));
        test_env::unset("GHSWITCH_CONFIG_DIR");
    }

    #[cfg(not(windows))]
    #[test]
    fn default_is_dot_config_ghswitch() {
        let _g = test_env::lock();
        test_env::unset("GHSWITCH_CONFIG_DIR");
        assert!(config_dir().ends_with(std::path::Path::new(".config").join("ghswitch")));
    }
}
