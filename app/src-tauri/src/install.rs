//! Dove si trova l'app, e l'ambiente dei programmi che lancia.

use anyhow::{Context, Result, bail};
use ghswitch::lang::tr;
use ghswitch::paths;
use std::path::{Path, PathBuf};

/// L'app sta in un posto che resta (non un'immagine disco, né la copia temporanea che macOS usa per le
/// app appena scaricate): solo allora git può puntare a lei.
pub fn stable_location(exe: &Path) -> bool {
    let text = exe.to_string_lossy();
    if cfg!(target_os = "macos") {
        !text.starts_with("/Volumes/") && !text.contains("/AppTranslocation/")
    } else {
        true
    }
}

pub fn exe() -> Result<PathBuf> {
    std::env::current_exe().with_context(|| tr!("Non trovo l'eseguibile dell'app"))
}

/// Da un posto temporaneo non si cambia niente: git resterebbe legato a un programma che sparisce.
pub fn ensure_stable() -> Result<()> {
    if !stable_location(&exe()?) {
        bail!(
            "{}",
            tr!("Sposta prima ghswitch nella cartella Applicazioni e riaprilo da lì.")
        );
    }
    Ok(())
}

/// Le versioni di sviluppo non si registrano (se non in un ambiente di prova).
fn can_register(exe: &Path) -> bool {
    let sandbox = std::env::var_os("GHSWITCH_CONFIG_DIR").is_some();
    stable_location(exe) && (sandbox || !cfg!(debug_assertions))
}

/// Scrive `<config>/app-path`, così anche il comando da terminale usa questo eseguibile per git e hook.
pub fn register() -> Result<()> {
    let exe = exe()?;
    if !can_register(&exe) {
        return Ok(());
    }
    let file = paths::app_path_file();
    let text = exe.to_string_lossy();
    if std::fs::read_to_string(&file).is_ok_and(|t| t == text) {
        return Ok(());
    }
    std::fs::create_dir_all(paths::config_dir())?;
    std::fs::write(&file, text.as_bytes())
        .with_context(|| tr!("Non riesco a scrivere {}", file.display()))
}

/// Le app aperte dal Finder hanno un PATH minimo: senza Homebrew non si trovano git-lfs e altri programmi.
/// Va chiamata prima di avviare altri thread.
pub fn extend_path() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&current).collect();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let extra = PathBuf::from(extra);
        if !dirs.contains(&extra) && extra.is_dir() {
            dirs.push(extra);
        }
    }
    if let Ok(joined) = std::env::join_paths(dirs) {
        // SAFETY: chiamata all'inizio di `main`, quando c'è un solo thread.
        unsafe { std::env::set_var("PATH", joined) };
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn disk_images_and_translocated_copies_are_not_stable() {
        for (path, ok) in [
            (
                "/Applications/ghswitch.app/Contents/MacOS/ghswitch-app",
                true,
            ),
            (
                "/Users/x/Applications/ghswitch.app/Contents/MacOS/ghswitch-app",
                true,
            ),
            (
                "/Volumes/ghswitch/ghswitch.app/Contents/MacOS/ghswitch-app",
                false,
            ),
            (
                "/private/var/folders/x/T/AppTranslocation/A/d/ghswitch.app/Contents/MacOS/g",
                false,
            ),
        ] {
            assert_eq!(stable_location(Path::new(path)), ok, "{path}");
        }
    }
}
