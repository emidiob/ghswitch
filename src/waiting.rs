//! Le finestre aperte che aspettano una risposta: un file per ognuna in `<config>/asking`, scritto da
//! chi fa la domanda. Così il server MCP può dire all'agente che si aspetta l'utente, e rimettere la
//! finestra davanti.

use crate::hooks::same_path;
use crate::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// Nella finestra: il suo file. Quando cambia, la finestra torna davanti.
pub const MARK_VAR: &str = "GHSWITCH_ASK_MARK";
/// L'agente per cui si lavora, da mostrare nella domanda.
pub const AGENT_VAR: &str = "GHSWITCH_AGENT";

#[derive(Serialize, Deserialize)]
struct Note {
    /// La cartella da cui parte la domanda: quella del progetto.
    dir: PathBuf,
}

/// Una domanda in corso. Il file sparisce quando la domanda finisce.
pub struct Mark(PathBuf);

impl Mark {
    /// `None` se non si riesce a scrivere: la domanda si fa lo stesso.
    pub fn new() -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = paths::config_dir().join("asking");
        std::fs::create_dir_all(&folder).ok()?;
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let file = folder.join(format!("{}-{n}.json", std::process::id()));
        let note = Note {
            dir: std::env::current_dir().ok()?,
        };
        std::fs::write(&file, serde_json::to_vec(&note).ok()?).ok()?;
        Some(Self(file))
    }

    pub fn file(&self) -> &Path {
        &self.0
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// La finestra aperta per `project` dopo `since`. I file più vecchi sono di altri, o rimasti da un
/// processo interrotto.
pub fn open_window(project: &Path, since: SystemTime) -> Option<PathBuf> {
    let since = since - Duration::from_secs(2); // l'ora dei file può essere meno precisa
    std::fs::read_dir(paths::config_dir().join("asking"))
        .ok()?
        .flatten()
        .filter(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since)
        })
        .map(|e| e.path())
        .find(|file| {
            std::fs::read(file)
                .ok()
                .and_then(|b| serde_json::from_slice::<Note>(&b).ok())
                .is_some_and(|n| same_path(&n.dir, project))
        })
}

/// Rimette davanti una finestra già aperta.
pub fn bring_to_front(file: &Path) {
    // Solo se c'è ancora: una risposta appena arrivata lo ha tolto.
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(file) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// Da dove viene la domanda di questo processo: il nome del progetto e l'agente, se ce n'è uno.
#[derive(Serialize, Default)]
pub struct Origin {
    pub project: Option<String>,
    pub agent: Option<String>,
}

pub fn origin() -> Origin {
    let project = std::env::current_dir()
        .ok()
        .filter(|d| d.join(".git").exists())
        .and_then(|d| Some(d.file_name()?.to_string_lossy().trim().to_string()));
    Origin {
        project,
        agent: std::env::var(AGENT_VAR).ok().filter(|a| !a.is_empty()),
    }
}
