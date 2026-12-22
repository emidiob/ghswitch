//! Impostazioni dell'app (`<config>/app.json`): le cartelle in cui cercare i progetti.

use anyhow::{Context, Result, bail};
use ghswitch::lang::tr;
use ghswitch::paths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Vuoto = la cartella dell'utente.
    pub roots: Vec<PathBuf>,
}

fn file() -> PathBuf {
    paths::config_dir().join("app.json")
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> Result<()> {
        std::fs::create_dir_all(paths::config_dir())?;
        std::fs::write(file(), serde_json::to_vec_pretty(self)?)
            .with_context(|| tr!("Non riesco a salvare le impostazioni"))
    }

    /// Le cartelle in cui cercare davvero.
    pub fn effective_roots(&self) -> Vec<PathBuf> {
        if self.roots.is_empty() {
            dirs::home_dir().into_iter().collect()
        } else {
            self.roots.clone()
        }
    }

    pub fn add_root(&mut self, dir: &Path) -> Result<()> {
        if !dir.is_dir() {
            bail!("{}", tr!("Non trovo la cartella {}.", dir.display()));
        }
        if !self.roots.iter().any(|r| r == dir) {
            self.roots.push(dir.to_path_buf());
        }
        self.save()
    }

    /// Aggiunge `dir` alle cartelle in cui cercare, se non sta già sotto una di quelle.
    pub fn include(&mut self, dir: &Path) -> Result<()> {
        let roots = self.effective_roots();
        if roots.iter().any(|r| dir.starts_with(r)) {
            return Ok(());
        }
        self.roots = roots; // senza cartelle scelte valeva la home: resta
        self.add_root(dir)
    }

    /// Una cartella in cui si cerca ha cambiato nome.
    pub fn moved(&mut self, from: &Path, to: &Path) -> Result<()> {
        if !self.roots.iter().any(|r| r == from) {
            return Ok(());
        }
        for r in self.roots.iter_mut().filter(|r| *r == from) {
            *r = to.to_path_buf();
        }
        self.save()
    }

    pub fn remove_root(&mut self, dir: &Path) -> Result<()> {
        self.roots.retain(|r| r != dir);
        self.save()
    }
}
