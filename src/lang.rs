//! La lingua dei messaggi. Il testo di partenza è l'italiano; le altre stanno in `lang/*.json`.
//!
//! Vale, in ordine: `GHSWITCH_LANG`, la scelta fatta nelle impostazioni (un file accanto agli
//! account, così la leggono anche i controlli lanciati da git), la lingua del computer, l'inglese.

use crate::paths;
use anyhow::{Context, Result};
pub use ghswitch_macros::{tr, ts};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

const SOURCE: &str = "it";
const FALLBACK: &str = "en";
/// `(codice, traduzioni)`: l'indice di una lingua è la sua posizione qui più uno; 0 è l'italiano.
const CATALOGS: &[(&str, &str)] = ghswitch_macros::catalogs_table!();
const UNKNOWN: usize = usize::MAX;
static CURRENT: AtomicUsize = AtomicUsize::new(UNKNOWN);

/// `en`, `en-GB`, `en_US.UTF-8` → l'indice dell'inglese.
fn find(tag: &str) -> Option<usize> {
    let code = tag.trim().split(['-', '_', '.']).next()?.to_lowercase();
    if code == SOURCE {
        return Some(0);
    }
    CATALOGS.iter().position(|(c, _)| *c == code).map(|i| i + 1)
}

fn detect(chosen: Option<&str>, mut system: impl Iterator<Item = String>) -> usize {
    chosen
        .and_then(find)
        .or_else(|| system.find_map(|l| find(&l)))
        .or_else(|| find(FALLBACK))
        .unwrap_or(0)
}

/// La lingua scelta nelle impostazioni; `None` se segue il computer.
pub fn chosen() -> Option<String> {
    let text = std::fs::read_to_string(paths::language_file()).ok()?;
    let code = text.trim();
    find(code).map(|_| code.to_string())
}

thread_local! {
    static FORCED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// `make` nella prima lingua in cui `found` è vero. Serve per riconoscere i file scritti quando la
/// lingua era un'altra (gli script di passaggio, il blocco in `~/.gitconfig`): vanno bene così.
pub fn matching(make: impl Fn() -> String, found: impl Fn(&str) -> bool) -> Option<String> {
    let text = (0..=CATALOGS.len()).find_map(|i| {
        FORCED.set(Some(i));
        Some(make()).filter(|text| found(text))
    });
    FORCED.set(None);
    text
}

/// Usata dalle macro: la posizione della lingua attuale.
pub fn index() -> usize {
    if let Some(i) = FORCED.get() {
        return i;
    }
    match CURRENT.load(Ordering::Relaxed) {
        UNKNOWN => {
            let wanted = std::env::var("GHSWITCH_LANG").ok().or_else(chosen);
            let i = detect(wanted.as_deref(), sys_locale::get_locales());
            CURRENT.store(i, Ordering::Relaxed);
            i
        }
        i => i,
    }
}

/// Salva la scelta (`None`: come il computer) e la applica subito.
pub fn choose(code: Option<&str>) -> Result<()> {
    let file = paths::language_file();
    match code {
        Some(code) => {
            find(code).with_context(|| tr!("Lingua sconosciuta: {code}"))?;
            std::fs::create_dir_all(paths::config_dir())
                .and_then(|()| std::fs::write(&file, code))
                .with_context(|| tr!("Impossibile scrivere {}", file.display()))?;
        }
        None => {
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(e).with_context(|| tr!("Impossibile scrivere {}", file.display()));
            }
        }
    }
    CURRENT.store(UNKNOWN, Ordering::Relaxed);
    Ok(())
}

/// Il codice della lingua attuale (`it`, `en`…).
pub fn code() -> &'static str {
    match index() {
        0 => SOURCE,
        i => CATALOGS[i - 1].0,
    }
}

fn words(i: usize) -> Option<&'static HashMap<String, String>> {
    static ALL: OnceLock<Vec<HashMap<String, String>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        CATALOGS
            .iter()
            .map(|(_, json)| serde_json::from_str(json).unwrap_or_default())
            .collect()
    });
    all.get(i.checked_sub(1)?)
}

/// Le traduzioni per le finestre: vuote in italiano.
pub fn catalog() -> HashMap<String, String> {
    words(index()).cloned().unwrap_or_default()
}

/// `(codice, nome scritto in quella lingua)`, l'italiano per primo.
pub fn available() -> Vec<(&'static str, String)> {
    let others = CATALOGS.iter().enumerate().map(|(i, (code, _))| {
        let name = words(i + 1).and_then(|w| w.get("Italiano"));
        (*code, name.cloned().unwrap_or_else(|| code.to_string()))
    });
    std::iter::once((SOURCE, "Italiano".to_string()))
        .chain(others)
        .collect()
}

/// Traduce un testo che si conosce solo mentre il programma gira (l'aiuto della riga di comando).
pub fn text(source: &str) -> String {
    words(index())
        .and_then(|w| w.get(source))
        .cloned()
        .unwrap_or_else(|| source.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(chosen: Option<&str>, system: &[&str]) -> &'static str {
        match detect(chosen, system.iter().map(|s| s.to_string())) {
            0 => SOURCE,
            i => CATALOGS[i - 1].0,
        }
    }

    #[test]
    fn the_choice_wins_then_the_computer_then_english() {
        assert_eq!(pick(Some("it"), &["en-US"]), "it");
        assert_eq!(pick(None, &["ja-JP", "it-IT", "en-US"]), "it");
        assert_eq!(pick(None, &["en_GB.UTF-8"]), "en");
        assert_eq!(pick(None, &["ja-JP"]), "en");
        assert_eq!(pick(Some("klingon"), &["it"]), "it");
    }

    #[test]
    fn every_language_names_itself() {
        for (code, name) in available() {
            assert_ne!(code, name);
        }
    }
}
