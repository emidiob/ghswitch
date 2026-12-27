//! Motore di scansione. Qui e in `rules` è puro (percorsi e contenuti); `source` legge da
//! git cosa scansionare, `actions` applica le decisioni dell'utente. In fondo, il rapporto (`render`).

pub mod actions;
mod history;
pub mod rules;
pub mod source;

pub use rules::classify_path;

use crate::lang::{tr, ts};
use std::collections::{BTreeSet, HashSet};

/// Oltre questa dimensione un file non viene letto: si segnala solo per nome.
pub const MAX_SCAN_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Segreto riconosciuto da una regola (id della regola).
    Secret(&'static str),
    /// File sospetto per nome (`.env`, `*.pem`, `id_rsa`…).
    SuspiciousFile,
    /// File di istruzioni/note per assistenti AI.
    AiFile,
    /// Documento o media da far vedere all'utente.
    ReviewFile,
    /// Contenuto binario (byte NUL): non scansionato.
    SkippedBinary,
    /// Contenuto più grande di 1 MiB: non scansionato.
    SkippedLarge,
    /// Una regola dell'utente (`policy`) dice di non pubblicarlo mai.
    RuleNever,
    /// Una regola dell'utente dice di chiedere ogni volta che cambia.
    RuleAsk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    /// Riga (da 1), solo per i segreti.
    pub line: Option<usize>,
    pub kind: Kind,
    /// Valore mascherato; solo per `Kind::Secret`.
    pub masked: Option<String>,
    /// SHA-256 esadecimale del valore; solo per `Kind::Secret`.
    pub fingerprint: Option<String>,
    /// L'impronta git della versione trovata: un «sì» vale per quella.
    pub version: Option<String>,
}

impl Finding {
    /// Risultato legato solo al percorso (nessuna riga, nessun valore).
    pub fn for_path(path: &str, kind: Kind) -> Finding {
        Finding {
            path: path.to_string(),
            line: None,
            kind,
            masked: None,
            fingerprint: None,
            version: None,
        }
    }
}

/// Scansiona il contenuto di un file. Un byte NUL → `SkippedBinary`; più di 1 MiB →
/// `SkippedLarge`; altrimenti si applicano le regole riga per riga. Al massimo un
/// risultato per (regola, riga, valore).
pub fn scan_content(path: &str, bytes: &[u8]) -> Vec<Finding> {
    if bytes.contains(&0) {
        return vec![Finding::for_path(path, Kind::SkippedBinary)];
    }
    if bytes.len() > MAX_SCAN_BYTES {
        return vec![Finding::for_path(path, Kind::SkippedLarge)];
    }
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut seen: HashSet<(&'static str, usize, String)> = HashSet::new();
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let line_no = idx + 1;
        // Valori trovati su questa riga dalle regole specifiche: la regola generica
        // non deve segnalare di nuovo lo stesso valore.
        let mut specific: Vec<String> = Vec::new();
        for rule in rules::RULES.iter() {
            for value in rule.matches(line) {
                if rule.id == rules::GENERIC_ID {
                    if specific.iter().any(|s| value.contains(s.as_str())) {
                        continue;
                    }
                } else {
                    specific.push(value.clone());
                }
                if !seen.insert((rule.id, line_no, value.clone())) {
                    continue;
                }
                // Una chiave privata occupa più righe: l'impronta copre intestazione e
                // corpo, così approvarne una non approva le altre; il valore mostrato è
                // solo il tipo di chiave.
                let (masked, fingerprint) = if rule.id == rules::PRIVATE_KEY_ID {
                    (
                        rules::private_key_label(&value),
                        rules::fingerprint(&rules::private_key_material(&lines[idx..])),
                    )
                } else {
                    (rules::mask(&value), rules::fingerprint(&value))
                };
                out.push(Finding {
                    path: path.to_string(),
                    line: Some(line_no),
                    kind: Kind::Secret(rule.id),
                    masked: Some(masked),
                    fingerprint: Some(fingerprint),
                    version: None,
                });
            }
        }
    }
    out
}

// ------------------------------------------------------------------ rapporto

/// Nome leggibile della regola che ha trovato un segreto.
fn rule_label(id: &str) -> &str {
    match id {
        "github" => ts!("token GitHub"),
        "aws" => ts!("chiave AWS"),
        "anthropic" => ts!("chiave Anthropic"),
        "openai" => ts!("chiave OpenAI"),
        "google" => ts!("chiave Google"),
        "stripe" => ts!("chiave Stripe"),
        "slack" => ts!("token Slack"),
        "private-key" => ts!("chiave privata"),
        "url-password" => ts!("password in un URL"),
        "generic" => ts!("segreto generico"),
        other => other,
    }
}

/// Il testo come si può mostrare su una riga: `\n` e gli altri caratteri di controllo (un nome di
/// file può contenerli) diventano sequenze visibili, così non falsano il rapporto.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn describe(f: &Finding) -> String {
    match f.kind {
        Kind::Secret(id) => {
            let line = f.line.map(|n| tr!("riga {n}")).unwrap_or_default();
            format!(
                "{line} · {} · {}",
                rule_label(id),
                escape(f.masked.as_deref().unwrap_or(""))
            )
        }
        Kind::SuspiciousFile => ts!("file sospetto per nome").to_string(),
        Kind::AiFile => ts!("file per le AI · da rivedere prima di pubblicare").to_string(),
        Kind::ReviewFile => ts!("file da controllare").to_string(),
        Kind::SkippedBinary => ts!("file binario · contenuto non controllato").to_string(),
        Kind::SkippedLarge => ts!("file molto grande · contenuto non controllato").to_string(),
        Kind::RuleNever => ts!("per le tue regole non va mai pubblicato").to_string(),
        Kind::RuleAsk => ts!("per le tue regole va chiesto").to_string(),
    }
}

/// Il rapporto: risultati raggruppati per file (ordine di percorso, poi di riga), poi i percorsi
/// dei file per le AI da mettere in `.gitignore` e il conteggio finale.
pub fn render(findings: &[Finding]) -> String {
    let mut sorted: Vec<&Finding> = findings.iter().collect();
    sorted.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));

    let mut out = String::new();
    let mut current: Option<&str> = None;
    let mut files = BTreeSet::new();
    for f in &sorted {
        if current != Some(f.path.as_str()) {
            out.push_str(&escape(&f.path));
            out.push('\n');
            current = Some(f.path.as_str());
        }
        files.insert(f.path.as_str());
        out.push_str("  ");
        out.push_str(&describe(f));
        out.push('\n');
    }

    let ai: BTreeSet<&str> = sorted
        .iter()
        .filter(|f| f.kind == Kind::AiFile)
        .map(|f| f.path.as_str())
        .collect();
    if !ai.is_empty() {
        out.push_str(ts!(
            "\nPer tenere i file per le AI solo in locale, aggiungi a .gitignore:\n"
        ));
        for path in ai {
            out.push_str(&format!("  {}\n", escape(path)));
        }
    }

    let n = sorted.len();
    let (problems, found) = if n == 1 {
        (ts!("problema"), ts!("Trovato"))
    } else {
        (ts!("problemi"), ts!("Trovati"))
    };
    let m = files.len();
    out.push_str(&tr!("\n{found} {n} {problems} in {m} file.\n"));
    out
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn render_groups_by_file_and_counts() {
        let findings = vec![
            Finding::for_path("b/CLAUDE.md", Kind::AiFile),
            Finding {
                path: "a b.json".into(),
                line: Some(3),
                kind: Kind::Secret("github"),
                masked: Some("ghp_…wxyz".into()),
                fingerprint: Some("x".into()),
                version: None,
            },
            Finding {
                path: "a b.json".into(),
                line: Some(1),
                kind: Kind::Secret("aws"),
                masked: Some("AKIA…4567".into()),
                fingerprint: Some("y".into()),
                version: None,
            },
        ];
        let text = render(&findings);
        let expected = "a b.json\n  riga 1 · chiave AWS · AKIA…4567\n  riga 3 · token GitHub · ghp_…wxyz\n\
b/CLAUDE.md\n  file per le AI · da rivedere prima di pubblicare\n\
\nPer tenere i file per le AI solo in locale, aggiungi a .gitignore:\n  b/CLAUDE.md\n\
\nTrovati 3 problemi in 2 file.\n";
        assert_eq!(text, expected);
    }

    #[test]
    fn render_escapes_control_characters_in_paths() {
        let text = render(&[Finding::for_path("a\nb\t\u{1b}[31m.txt", Kind::AiFile)]);
        assert!(
            text.starts_with("a\\nb\\x09\\x1B[31m.txt\n  file per le AI"),
            "{text}"
        );
        assert_eq!(text.lines().filter(|l| l.starts_with("a\\n")).count(), 1);
    }

    #[test]
    fn render_singular() {
        let text = render(&[Finding::for_path("x.pdf", Kind::ReviewFile)]);
        assert!(text.ends_with("\nTrovato 1 problema in 1 file.\n"));
    }
}
