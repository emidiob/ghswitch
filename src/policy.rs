//! Le regole su cosa può andare online, uguali per tutte le AI, e i «sì» già dati dall'utente.
//!
//! Stanno in `<config>/rules.json`, fuori dai progetti: un agente che lavora in un progetto non se le
//! trova sotto mano. Un progetto si riconosce da un id nella sua config git, che lo segue quando la
//! cartella si sposta, e in mancanza dal percorso.

use crate::git::Git;
use crate::lang::tr;
use crate::paths;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const ID_KEY: &str = "ghswitch.id";
/// Quante versioni approvate si ricordano per file.
const VERSIONS: usize = 20;

/// Quando un'AI carica su GitHub.
#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Uploads {
    /// Repo privato: si approva il primo caricamento. Pubblico: ogni volta.
    #[default]
    Auto,
    Ask,
    Free,
    Never,
}

/// Le regole scritte dall'utente, per un progetto o per tutti.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Rules {
    pub uploads: Uploads,
    /// File da non pubblicare mai, da chiedere ogni volta, e che vanno bene.
    pub never: Vec<String>,
    pub ask: Vec<String>,
    pub fine: Vec<String>,
    /// Cosa devono sapere le AI, con parole dell'utente.
    pub note: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Project {
    /// L'ultima cartella in cui stava.
    path: PathBuf,
    #[serde(flatten)]
    pub rules: Rules,
    /// Repo privati (`proprietario/nome`) su cui le AI possono già caricare.
    pub open_repos: BTreeSet<String>,
    /// Segreti approvati: solo impronte SHA-256.
    secrets: BTreeSet<String>,
    /// File approvati: le impronte git delle versioni viste.
    files: BTreeMap<String, Vec<String>>,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Policy {
    pub everywhere: Rules,
    projects: BTreeMap<String, Project>,
}

/// Cosa dicono le regole di un file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Say {
    Never,
    Ask,
    Fine,
}

fn file() -> PathBuf {
    paths::config_dir().join("rules.json")
}

/// Il progetto di una cartella: la principale, anche da un worktree collegato.
pub fn home_of(git: &Git) -> PathBuf {
    let common = git
        .run(&["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .map(|o| PathBuf::from(o.trim_end_matches(['\n', '\r'])))
        .unwrap_or_else(|_| git.dir.clone());
    let real = common.canonicalize().unwrap_or(common);
    match real.parent() {
        Some(top) if real.file_name().is_some_and(|n| n == ".git") => top.to_path_buf(),
        _ => real,
    }
}

impl Policy {
    /// Un file illeggibile è un errore: senza regole non si pubblica niente per sbaglio.
    pub fn load() -> Result<Self> {
        match std::fs::read(file()) {
            Ok(b) => serde_json::from_slice(&b)
                .with_context(|| tr!("Il file delle regole non si legge: {}", file().display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e)
                .with_context(|| tr!("Il file delle regole non si legge: {}", file().display())),
        }
    }

    /// Legge, cambia e salva, un processo alla volta.
    pub fn change<T>(f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let failed = || tr!("Non riesco a salvare le regole");
        std::fs::create_dir_all(paths::config_dir()).with_context(failed)?;
        let lock = std::fs::File::create(file().with_extension("lock")).with_context(failed)?;
        lock.lock().with_context(failed)?;
        let mut all = Self::load()?;
        let out = f(&mut all)?;
        let tmp = file().with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?).with_context(failed)?;
        std::fs::rename(&tmp, file()).with_context(failed)?;
        Ok(out)
    }

    fn key(&self, git: &Git) -> Option<String> {
        if let Some(id) = git.config_get_local(ID_KEY)
            && self.projects.contains_key(&id)
        {
            return Some(id);
        }
        let home = home_of(git);
        let known = self.projects.iter().find(|(_, p)| p.path == home);
        known.map(|(id, _)| id.clone())
    }

    /// Le regole e i «sì» di un progetto.
    pub fn of(&self, git: &Git) -> Project {
        self.key(git)
            .and_then(|k| self.projects.get(&k).cloned())
            .unwrap_or_default()
    }

    /// Come `of`, per cambiarle: la prima volta il progetto riceve il suo id.
    pub fn of_mut(&mut self, git: &Git) -> Result<&mut Project> {
        let home = home_of(git);
        let id = self.key(git).unwrap_or_else(|| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let seed = format!("{now} {} {}", std::process::id(), home.display());
            hex::encode(Sha256::digest(seed))[..16].to_string()
        });
        if git.config_get_local(ID_KEY).as_deref() != Some(&id) {
            git.run(&["config", "--local", ID_KEY, &id])?;
        }
        let project = self.projects.entry(id).or_default();
        project.path = home;
        Ok(project)
    }
}

impl Rules {
    /// Toglie righe vuote e doppie; un modello che non si può usare è un errore.
    pub fn tidy(mut self) -> Result<Self> {
        for list in [&mut self.never, &mut self.ask, &mut self.fine] {
            let mut seen = BTreeSet::new();
            *list = std::mem::take(list)
                .into_iter()
                .map(|l| l.trim().replace('\\', "/"))
                .filter(|l| !l.is_empty() && seen.insert(l.clone()))
                .collect();
            if let Some(bad) = list.iter().find(|l| pattern(l).is_none()) {
                bail!("{}", tr!("Questa regola non è valida: {bad}"));
            }
        }
        self.note = self.note.trim().chars().take(4000).collect();
        Ok(self)
    }
}

/// Le regole che valgono in un progetto, pronte per i confronti.
pub struct Judge {
    never: Vec<regex::Regex>,
    ask: Vec<regex::Regex>,
    fine: Vec<regex::Regex>,
    project: Project,
}

impl Judge {
    pub fn new(policy: &Policy, git: &Git) -> Self {
        let project = policy.of(git);
        let both = |pick: fn(&Rules) -> &Vec<String>| {
            let all = pick(&policy.everywhere).iter().chain(pick(&project.rules));
            all.filter_map(|l| pattern(l)).collect()
        };
        Self {
            never: both(|r| &r.never),
            ask: both(|r| &r.ask),
            fine: both(|r| &r.fine),
            project,
        }
    }

    /// La regola più severa vince.
    pub fn says(&self, path: &str) -> Option<Say> {
        let any = |list: &[regex::Regex]| list.iter().any(|r| r.is_match(path));
        if any(&self.never) {
            Some(Say::Never)
        } else if any(&self.ask) {
            Some(Say::Ask)
        } else {
            any(&self.fine).then_some(Say::Fine)
        }
    }

    pub fn knows_secret(&self, fingerprint: &str) -> bool {
        self.project.secrets.contains(fingerprint)
    }

    /// Proprio questa versione del file è già stata approvata.
    pub fn knows_file(&self, path: &str, version: &str) -> bool {
        let seen = self.project.files.get(path);
        seen.is_some_and(|v| v.iter().any(|s| s == version))
    }
}

impl Project {
    pub fn approve_secret(&mut self, fingerprint: &str) {
        self.secrets.insert(fingerprint.to_string());
    }

    pub fn approve_file(&mut self, path: &str, version: &str) {
        let seen = self.files.entry(path.to_string()).or_default();
        seen.retain(|v| v != version);
        seen.push(version.to_string());
        let extra = seen.len().saturating_sub(VERSIONS);
        seen.drain(..extra);
    }

    pub fn approvals(&self) -> usize {
        self.secrets.len() + self.files.len()
    }

    /// Si torna a chiedere tutto; le regole restano.
    pub fn forget_approvals(&mut self) {
        self.open_repos.clear();
        self.secrets.clear();
        self.files.clear();
    }
}

/// Un modello alla `.gitignore`: senza `/` vale in ogni cartella, con `/` in fondo per tutta la cartella.
fn pattern(text: &str) -> Option<regex::Regex> {
    let text = text.trim();
    let bare = text.strip_suffix('/').unwrap_or(text);
    let (anchored, bare) = match bare.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (bare.contains('/'), bare),
    };
    if bare.is_empty() || bare.contains(['\n', '\r']) {
        return None;
    }
    let mut out = String::from(if anchored { "(?is)^" } else { "(?is)^(?:.*/)?" });
    let mut rest = bare;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = after;
            continue;
        }
        match c {
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            c => out.push_str(&regex::escape(&c.to_string())),
        }
        rest = &rest[c.len_utf8()..];
    }
    // Una cartella vale per tutto quello che contiene.
    out.push_str(if text.ends_with('/') {
        "/.*$"
    } else {
        "(?:/.*)?$"
    });
    regex::Regex::new(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_work_like_gitignore() {
        let hit = |rule: &str, path: &str| pattern(rule).unwrap().is_match(path);
        assert!(hit("*.psd", "a/b/Foto.PSD"));
        assert!(!hit("*.psd", "a/foto.psd.txt"));
        assert!(hit("clienti/", "clienti/rossi/x.txt"));
        assert!(hit("clienti/", "2026/clienti/x.txt"));
        assert!(!hit("clienti/", "clienti"));
        assert!(hit("clienti", "clienti/x.txt"));
        assert!(hit("/note.md", "note.md"));
        assert!(!hit("/note.md", "docs/note.md"));
        assert!(hit("docs/*.md", "docs/a.md"));
        assert!(!hit("docs/*.md", "docs/x/a.md"));
        assert!(hit("docs/**/a.md", "docs/a.md"));
        assert!(hit("docs/**", "docs/x/a.md"));
        assert!(hit("a (1)+.txt", "a (1)+.txt"));
        assert!(hit("perché/", "perché/così.txt"));
        assert!(pattern("/").is_none());
    }

    #[test]
    fn only_the_last_versions_are_kept() {
        let mut p = Project::default();
        for n in 0..30 {
            p.approve_file("a.pdf", &n.to_string());
        }
        let j = Judge {
            never: vec![],
            ask: vec![],
            fine: vec![],
            project: p,
        };
        assert!(j.knows_file("a.pdf", "29"));
        assert!(!j.knows_file("a.pdf", "5"));
        assert!(!j.knows_file("b.pdf", "29"));
    }
}
