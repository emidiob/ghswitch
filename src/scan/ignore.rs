//! `.ghswitchignore`: impronte SHA-256 di valori e percorsi di file approvati dall'utente.
//! Contiene solo impronte e percorsi, mai valori in chiaro. In un repo pubblico non va committato
//! se l'utente ha approvato valori corti o facili da indovinare (dall'impronta si possono ritrovare).
//! Stesso avviso in `header`, nel messaggio dopo «Pubblica comunque» e nel README.

use super::{Finding, Kind};
use crate::lang::{tr, ts};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::Path;

pub const FILE_NAME: &str = ".ghswitchignore";
fn header() -> &'static str {
    ts!(
        "# ghswitch: solo impronte SHA-256 e percorsi approvati, mai valori in chiaro.\n\
     # In un repo pubblico non committarlo se hai approvato valori corti o facili da indovinare."
    )
}
const FINGERPRINT_PREFIX: &str = "sha256:";
const PATH_PREFIX: &str = "path:";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Ignore {
    fingerprints: HashSet<String>,
    paths: HashSet<String>,
}

impl Ignore {
    /// Legge `<toplevel>/.ghswitchignore`. File mancante → vuoto. Le righe malformate
    /// vengono ignorate.
    pub fn load(toplevel: &Path) -> Result<Ignore> {
        let file = toplevel.join(FILE_NAME);
        let bytes = match std::fs::read(&file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Ignore::default()),
            Err(e) => return Err(e).with_context(|| tr!("lettura di {}", file.display())),
        };
        Ok(Ignore::parse(&String::from_utf8_lossy(&bytes)))
    }

    fn parse(text: &str) -> Ignore {
        let mut ig = Ignore::default();
        for raw in text.lines() {
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if let Some(hex) = line.trim().strip_prefix(FINGERPRINT_PREFIX) {
                ig.add_fingerprint(hex.trim());
            } else if let Some(path) = line.strip_prefix(PATH_PREFIX) {
                ig.add_path(path);
            }
        }
        ig
    }

    /// `true` se il risultato è già stato approvato dall'utente: un segreto per impronta
    /// del valore, ogni altro tipo di risultato per percorso del file. Un `path:` non
    /// copre i segreti trovati dentro quel file.
    pub fn allows(&self, f: &Finding) -> bool {
        match f.kind {
            Kind::Secret(_) => f
                .fingerprint
                .as_deref()
                .is_some_and(|fp| self.fingerprints.contains(fp)),
            _ => self.paths.contains(&f.path),
        }
    }

    /// Aggiunge un'impronta (64 cifre esadecimali). Altro formato → ignorata.
    pub fn add_fingerprint(&mut self, fingerprint: &str) {
        let fp = fingerprint.to_ascii_lowercase();
        if fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.fingerprints.insert(fp);
        }
    }

    /// Aggiunge un percorso (stile git, `/`). Restituisce `false` se non è
    /// memorizzabile (vuoto o con a-capo, una voce per riga) e non viene aggiunto.
    pub fn add_path(&mut self, path: &str) -> bool {
        if path.is_empty() || path.contains(['\n', '\r']) {
            return false;
        }
        self.paths.insert(path.to_string());
        true
    }

    /// Scrive `<toplevel>/.ghswitchignore`: riga di intestazione e voci ordinate.
    pub fn save(&self, toplevel: &Path) -> Result<()> {
        let mut entries: Vec<String> = self
            .fingerprints
            .iter()
            .map(|f| format!("{FINGERPRINT_PREFIX}{f}"))
            .chain(self.paths.iter().map(|p| format!("{PATH_PREFIX}{p}")))
            .collect();
        entries.sort();
        let mut out = String::from(header());
        out.push('\n');
        for e in entries {
            out.push_str(&e);
            out.push('\n');
        }
        // Scrittura atomica: file temporaneo nella stessa cartella, poi rename.
        let file = toplevel.join(FILE_NAME);
        let tmp = toplevel.join(format!("{FILE_NAME}.tmp{}", std::process::id()));
        let result = std::fs::write(&tmp, out).and_then(|()| std::fs::rename(&tmp, &file));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result.with_context(|| tr!("scrittura di {}", file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan_content;

    fn fake_secret_line() -> String {
        format!("token {}{}", "ghp_", &"A1b2C3d4E5".repeat(4)[..36])
    }

    #[test]
    fn file_mancante_e_vuoto() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Ignore::load(dir.path()).unwrap(), Ignore::default());
    }

    #[test]
    fn round_trip_senza_valori_in_chiaro() {
        let dir = tempfile::tempdir().unwrap();
        let line = fake_secret_line();
        let secret = line.strip_prefix("token ").unwrap().to_string();
        let found = scan_content("src/a.js", line.as_bytes());
        assert_eq!(found.len(), 1);

        let mut ig = Ignore::default();
        assert!(!ig.allows(&found[0]));
        ig.add_fingerprint(found[0].fingerprint.as_deref().unwrap());
        ig.add_path("docs/CLAUDE.md");
        ig.add_path("Perché così/CLAUDE.md");
        ig.save(dir.path()).unwrap();

        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(!text.contains(&secret));
        assert!(!text.contains(&secret[4..]));
        let header_lines = header().lines().count();
        assert!(text.lines().take(header_lines).all(|l| l.starts_with('#')));
        let entries: Vec<&str> = text.lines().skip(header_lines).collect();
        assert_eq!(entries.len(), 3);
        let mut sorted = entries.clone();
        sorted.sort();
        assert_eq!(entries, sorted);

        let back = Ignore::load(dir.path()).unwrap();
        assert_eq!(back, ig);
        assert!(back.allows(&found[0]));
        // un altro valore non è permesso
        let other = scan_content("src/a.js", line.replace("A1b2", "Z9y8").as_bytes());
        assert!(!back.allows(&other[0]));
        // un file per percorso
        assert!(back.allows(&Finding::for_path("docs/CLAUDE.md", Kind::AiFile)));
        assert!(back.allows(&Finding::for_path(
            "Perché così/CLAUDE.md",
            Kind::ReviewFile
        )));
        assert!(!back.allows(&Finding::for_path("other/CLAUDE.md", Kind::AiFile)));
    }

    #[test]
    fn il_percorso_non_copre_i_segreti_del_file() {
        let found = scan_content("docs/CLAUDE.md", fake_secret_line().as_bytes());
        let mut ig = Ignore::default();
        ig.add_path("docs/CLAUDE.md");
        assert!(!ig.allows(&found[0]));
    }

    #[test]
    fn righe_malformate_ignorate() {
        let dir = tempfile::tempdir().unwrap();
        let good = "a".repeat(64);
        let text = format!(
            "# commento\n\nsha256:corto\nsha256:{}\nsha256:{good}\r\nsha256:{}\npath:\npath:src/a b.txt\r\nrandom\n  # altro\nPATH:x\n",
            "z".repeat(64),
            "B".repeat(64),
        );
        std::fs::write(dir.path().join(FILE_NAME), text).unwrap();
        let ig = Ignore::load(dir.path()).unwrap();
        assert_eq!(ig.fingerprints.len(), 2); // `a…` e `b…` (normalizzata)
        assert!(ig.fingerprints.contains(&good));
        assert!(ig.fingerprints.contains(&"b".repeat(64)));
        assert_eq!(ig.paths.len(), 1);
        assert!(ig.paths.contains("src/a b.txt"));
    }

    #[test]
    fn file_non_utf8_non_manda_in_panic() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE_NAME), b"\xff\xfe\nsha256:zz\n").unwrap();
        assert_eq!(Ignore::load(dir.path()).unwrap(), Ignore::default());
    }

    #[test]
    fn percorsi_non_memorizzabili_vengono_scartati() {
        let mut ig = Ignore::default();
        assert!(!ig.add_path("a\nb"));
        assert!(!ig.add_path("a\rb"));
        assert!(!ig.add_path(""));
        assert_eq!(ig, Ignore::default());
        assert!(ig.add_path("a b/è.txt"));
        assert!(ig.add_path("a b/è.txt"));
    }

    #[test]
    fn save_e_atomico_e_sovrascrive_senza_lasciare_temporanei() {
        let dir = tempfile::tempdir().unwrap();
        let mut ig = Ignore::default();
        ig.add_path("a.pdf");
        ig.save(dir.path()).unwrap();
        ig.add_path("b.pdf");
        ig.save(dir.path()).unwrap();
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![FILE_NAME.to_string()]);
        assert_eq!(Ignore::load(dir.path()).unwrap(), ig);
        // cartella inesistente: errore, nessun panic
        assert!(ig.save(&dir.path().join("manca")).is_err());
    }

    #[test]
    fn save_vuoto_scrive_solo_l_intestazione() {
        let dir = tempfile::tempdir().unwrap();
        Ignore::default().save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(text, format!("{}\n", header()));
        assert!(text.lines().all(|l| l.starts_with('#')));
        assert!(text.contains("repo pubblico"), "{text}");
    }
}
