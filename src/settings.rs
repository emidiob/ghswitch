//! Impostazioni (`<config>/app.json`): dove cercare i progetti e cosa non mostrare nell'elenco.

use crate::api::{self, ProjectView};
use crate::lang::tr;
use crate::paths;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Vuoto = la cartella dell'utente.
    pub roots: Vec<PathBuf>,
    /// Progetti tolti dall'elenco: restano sul disco e ghswitch continua a dargli l'account giusto.
    pub hidden: Vec<PathBuf>,
    /// Repo tolti dall'elenco di GitHub (`proprietario/nome`).
    pub hidden_repos: Vec<String>,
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

    /// I progetti da mostrare, dal più recente.
    pub fn projects(&self) -> Result<Vec<ProjectView>> {
        api::projects(&self.effective_roots(), &self.hidden)
    }

    pub fn hide(&mut self, project: &Path) -> Result<()> {
        if !self.hidden.iter().any(|p| p == project) {
            self.hidden.push(project.to_path_buf());
        }
        self.save()
    }

    pub fn unhide(&mut self, project: &Path) -> Result<()> {
        if !self.hidden.iter().any(|p| p == project) {
            return Ok(());
        }
        self.hidden.retain(|p| p != project);
        self.save()
    }

    pub fn hide_repo(&mut self, full: &str) -> Result<()> {
        self.hidden_repos.retain(|r| !r.eq_ignore_ascii_case(full));
        self.hidden_repos.push(full.to_string());
        self.save()
    }

    pub fn unhide_repo(&mut self, full: &str) -> Result<()> {
        self.hidden_repos.retain(|r| !r.eq_ignore_ascii_case(full));
        self.save()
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

    /// Fa comparire `dir` nell'elenco: la aggiunge alle cartelle in cui cercare, se non sta già sotto una di quelle.
    pub fn include(&mut self, dir: &Path) -> Result<()> {
        self.unhide(dir)?;
        let roots = self.effective_roots();
        if roots.iter().any(|r| dir.starts_with(r)) {
            return Ok(());
        }
        self.roots = roots; // senza cartelle scelte valeva la home: resta
        self.add_root(dir)
    }

    /// Una cartella in cui si cerca ha cambiato nome.
    pub fn moved(&mut self, from: &Path, to: &Path) -> Result<()> {
        let mut both: Vec<&mut PathBuf> = self.roots.iter_mut().chain(&mut self.hidden).collect();
        if !both.iter().any(|r| **r == from) {
            return Ok(());
        }
        for r in both.iter_mut().filter(|r| ***r == from) {
            **r = to.to_path_buf();
        }
        self.save()
    }

    pub fn remove_root(&mut self, dir: &Path) -> Result<()> {
        self.roots.retain(|r| r != dir);
        self.save()
    }
}
