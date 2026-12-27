//! Il registro di cosa è stato fatto, da chi e perché: una riga JSON per fatto in
//! `<config>/activity.jsonl`. Ci scrivono gli hook (commit, caricamenti, risposte) e il server MCP.

use crate::git::Git;
use crate::policy::home_of;
use crate::{actor, paths, scan};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILES: usize = 40;
const MOST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Entry {
    /// Secondi dal 1970.
    pub when: u64,
    /// Vuoto: una persona.
    pub agent: Option<String>,
    pub project: PathBuf,
    /// `commit`, `push`, `answer` (la risposta dell'utente a una domanda), `skipped_push` o il nome di
    /// uno strumento del server MCP.
    pub what: String,
    /// `ok`, `refused`, `no_answer`, `failed`; per un caricamento `unconfirmed` se non risulta online; per un commit `unchecked` se ha saltato i controlli.
    pub outcome: String,
    /// Il messaggio del commit, il repo, l'errore…
    pub about: String,
    pub why: Option<String>,
    pub files: Vec<String>,
    /// I file oltre quelli elencati.
    pub more: usize,
    pub commit: Option<String>,
}

fn file() -> PathBuf {
    paths::config_dir().join("activity.jsonl")
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Un testo può contenere un segreto: nel registro non ci va.
fn safe(text: &str) -> String {
    let text: String = text.chars().take(600).collect();
    let found = scan::scan_content("testo", text.as_bytes());
    if found
        .iter()
        .any(|f| matches!(f.kind, scan::Kind::Secret(_)))
    {
        return "•••".into();
    }
    text
}

impl Entry {
    pub fn new(git: &Git, what: &str, outcome: &str) -> Self {
        Self {
            when: now(),
            agent: actor::agent(),
            project: home_of(git),
            what: what.into(),
            outcome: outcome.into(),
            why: actor::why().map(|w| safe(&w)),
            ..Self::default()
        }
    }

    pub fn about(mut self, text: &str) -> Self {
        self.about = safe(text.trim());
        self
    }

    pub fn files(mut self, all: &[String]) -> Self {
        self.files = all.iter().take(FILES).cloned().collect();
        self.more = all.len().saturating_sub(FILES);
        self
    }

    pub fn commit(mut self, id: &str) -> Self {
        self.commit = Some(id.trim().to_string());
        self
    }

    /// Il registro non ferma mai il lavoro: se non si scrive, lo si dice e basta.
    pub fn save(self) {
        if let Err(e) = append(&self) {
            eprintln!("ghswitch: activity.jsonl: {e:#}");
        }
    }
}

fn append(entry: &Entry) -> Result<()> {
    std::fs::create_dir_all(paths::config_dir())?;
    let lock = std::fs::File::create(file().with_extension("lock"))?;
    lock.lock()?;
    if std::fs::metadata(file()).is_ok_and(|m| m.len() > MOST_BYTES) {
        // Resta la metà più recente.
        let text = std::fs::read_to_string(file())?;
        let lines: Vec<&str> = text.lines().collect();
        let kept = lines[lines.len() / 2..].join("\n") + "\n";
        let tmp = file().with_extension("tmp");
        std::fs::write(&tmp, kept)?;
        std::fs::rename(&tmp, file())?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file())?;
    f.write_all((serde_json::to_string(entry)? + "\n").as_bytes())?;
    Ok(())
}

/// Una cartella ha cambiato nome: quello che è successo resta suo. `from`: il percorso reale di prima.
pub fn moved(from: &Path, to: &Path) {
    let to = to.canonicalize().unwrap_or_else(|_| to.to_path_buf());
    let rename = || -> Result<()> {
        let lock = std::fs::File::create(file().with_extension("lock"))?;
        lock.lock()?;
        let mut text = String::new();
        for mut e in read() {
            if e.project == from {
                e.project = to.clone();
            }
            text.push_str(&serde_json::to_string(&e)?);
            text.push('\n');
        }
        let tmp = file().with_extension("tmp");
        std::fs::write(&tmp, text)?;
        Ok(std::fs::rename(&tmp, file())?)
    };
    if file().exists() {
        let _ = rename();
    }
}

fn read() -> Vec<Entry> {
    let text = std::fs::read(file()).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// I fatti più recenti prima, con i caricamenti che non sono passati da ghswitch. `project`: solo quello.
pub fn list(project: Option<&Path>, most: usize) -> Vec<Entry> {
    let mut all = read();
    let homes: HashSet<PathBuf> = match project {
        Some(p) => HashSet::from([home_of(&Git::new(p))]),
        None => all.iter().map(|e| e.project.clone()).collect(),
    };
    all.retain(|e| homes.contains(&e.project));
    let mut missed = Vec::new();
    for home in &homes {
        missed.extend(unseen_pushes(home, &all));
    }
    all.extend(missed);
    all.sort_by_key(|e| std::cmp::Reverse(e.when));
    all.truncate(most);
    check_pushes(&mut all);
    all
}

/// `git push --no-verify` salta gli hook, ma git annota comunque di aver aggiornato il ramo remoto.
fn unseen_pushes(home: &Path, known: &[Entry]) -> Vec<Entry> {
    let ours: Vec<&Entry> = known.iter().filter(|e| e.project == home).collect();
    // Prima del registro non si sa niente.
    let Some(start) = ours.iter().map(|e| e.when).min() else {
        return Vec::new();
    };
    let seen: HashSet<&str> = ours
        .iter()
        .filter(|e| e.what == "push")
        .filter_map(|e| e.commit.as_deref())
        .collect();
    let mut out = Vec::new();
    let logs = home.join(".git/logs/refs/remotes");
    let mut folders = vec![logs.clone()];
    while let Some(dir) = folders.pop() {
        for item in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text =
                String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()).into_owned();
            let branch = path.strip_prefix(&logs).unwrap_or(&path);
            for line in text.lines().filter(|l| l.ends_with("\tupdate by push")) {
                let Some((id, when)) = pushed(line) else {
                    continue;
                };
                if when > start && !seen.contains(id) {
                    out.push(Entry {
                        when,
                        project: home.to_path_buf(),
                        what: "skipped_push".into(),
                        outcome: "unchecked".into(),
                        about: branch.to_string_lossy().replace('\\', "/"),
                        commit: Some(id.to_string()),
                        ..Entry::default()
                    });
                }
            }
        }
    }
    out
}

/// `<prima> <dopo> Nome <email> <secondi> <fuso>\t<cosa>` → dopo, secondi.
fn pushed(line: &str) -> Option<(&str, u64)> {
    let (head, _) = line.split_once('\t')?;
    let id = head.split(' ').nth(1)?;
    let when = head.rsplit(' ').nth(1)?.parse().ok()?;
    Some((id, when))
}

/// Il registro nota un caricamento prima che parta: se il commit non è su nessun ramo remoto, forse
/// non è arrivato, o il ramo non c'è più. Solo per i più recenti: ognuno costa un `git`.
fn check_pushes(all: &mut [Entry]) {
    let mut asked: HashMap<(PathBuf, String), bool> = HashMap::new();
    let recent = all
        .iter_mut()
        .filter(|e| e.what == "push" && e.outcome == "ok");
    for e in recent.take(60) {
        let Some(id) = e.commit.clone() else { continue };
        let arrived = *asked
            .entry((e.project.clone(), id.clone()))
            .or_insert_with(|| {
                Git::new(&e.project)
                    .run(&[
                        "for-each-ref",
                        "--count=1",
                        "--contains",
                        &id,
                        "refs/remotes",
                    ])
                    // Un commit riscritto e buttato, o la cartella sparita: non si sa.
                    .map_or(true, |o| !o.trim().is_empty())
            });
        if !arrived {
            e.outcome = "unconfirmed".into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_git_notes_about_a_push() {
        let line = "aaa bbb Elena B <elena@example.com> 1700000000 +0100\tupdate by push";
        assert_eq!(pushed(line), Some(("bbb", 1_700_000_000)));
    }

    #[test]
    fn secrets_stay_out_of_the_log() {
        let key = format!("ghp_{}", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5");
        assert_eq!(safe(&format!("uso {key}")), "•••");
        assert_eq!(safe("correggo il titolo"), "correggo il titolo");
    }
}
