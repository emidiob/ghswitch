//! Quali repo di GitHub ci sono già su questo computer, anche se la cartella ha un altro nome o è
//! collegata a un altro indirizzo.

use crate::accounts::AccountStore;
use crate::api::{self, ProjectView, RemoteRepo, RepoList};
use crate::commands::owner::client_for;
use crate::discover::{DEFAULT_DEPTH, walk_folders};
use crate::git::Git;
use crate::lang::tr;
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct LocalCopy {
    pub path: String,
    pub name: String,
    /// `linked`: collegata a questo repo. `same_history`: stesso progetto (ha commit in comune), ma
    /// collegata altrove o a niente. `same_name`: solo il nome è uguale.
    pub how: &'static str,
    /// La cartella ha già l'ultimo commit del repo. `None` se non si è controllato.
    pub has_everything: Option<bool>,
    /// Il repo GitHub a cui è collegata la cartella.
    pub linked_to: Option<String>,
    /// La cartella è un progetto git.
    pub git: bool,
    /// Quello che c'è solo qui: file cambiati o nuovi, e commit non caricati.
    pub changed_files: usize,
    pub commits_to_push: usize,
}

fn copy(p: &ProjectView, how: &'static str, has_everything: Option<bool>) -> LocalCopy {
    LocalCopy {
        path: p.path.clone(),
        name: p.name.clone(),
        how,
        has_everything,
        linked_to: p.repo.clone(),
        git: true,
        changed_files: p.work.as_ref().map_or(0, |w| w.changes.len()),
        commits_to_push: p.work.as_ref().map_or(0, |w| w.ahead),
    }
}

/// L'elenco di GitHub, con accanto a ogni repo la sua cartella su questo computer.
pub fn repos(roots: &[PathBuf]) -> Result<RepoList> {
    let mut list = api::github_repos()?;
    // Anche i progetti tolti dall'elenco: la cartella c'è comunque.
    let projects = api::projects(roots, &[])?;
    for r in &mut list.repos {
        let key = r.full_name.to_lowercase();
        r.local = projects
            .iter()
            .find(|p| p.repo.as_ref().is_some_and(|x| x.to_lowercase() == key))
            .or_else(|| projects.iter().find(|p| p.repos.contains(&key)))
            .map(|p| copy(p, "linked", None));
    }
    by_history(&mut list.repos, &projects);
    by_name(&mut list.repos, &projects, roots);
    Ok(list)
}

/// Gli ultimi commit di un repo, dal più recente. Si richiedono solo se il repo è cambiato.
/// `None` se GitHub non risponde.
fn recent_commits(store: &AccountStore, r: &RemoteRepo) -> Option<Vec<String>> {
    static KNOWN: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);
    let key = format!("{} {}", r.full_name, r.updated_at);
    let known = |k: &str| {
        let all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        all.as_ref().and_then(|m| m.get(k).cloned())
    };
    if let Some(found) = known(&key) {
        return Some(found);
    }
    let account = store.accounts.iter().find(|a| r.accounts.contains(&a.name));
    let found = account
        .zip(r.full_name.split_once('/'))
        .and_then(|(a, (owner, repo))| client_for(a).ok()?.recent_commits(owner, repo).ok())?;
    let mut all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_default().insert(key, found.clone());
    Some(found)
}

fn by_history(repos: &mut [RemoteRepo], projects: &[ProjectView]) {
    let Ok(store) = AccountStore::load() else {
        return;
    };
    let wanted: Vec<(usize, Vec<String>)> = std::thread::scope(|s| {
        let store = &store;
        let (tx, rx) = std::sync::mpsc::channel();
        let missing: Vec<(usize, &RemoteRepo)> = repos
            .iter()
            .enumerate()
            .filter(|(_, r)| r.local.is_none())
            .collect();
        for part in missing.chunks(missing.len().div_ceil(6).max(1)) {
            let (tx, part) = (tx.clone(), part.to_vec());
            s.spawn(move || {
                for (i, r) in part {
                    let _ = tx.send((i, recent_commits(store, r).unwrap_or_default()));
                }
            });
        }
        drop(tx);
        rx.into_iter().filter(|(_, c)| !c.is_empty()).collect()
    });
    if wanted.is_empty() {
        return;
    }
    let all: Vec<&str> = wanted
        .iter()
        .flat_map(|(_, c)| c)
        .map(String::as_str)
        .collect();
    let mut best: HashMap<usize, (bool, LocalCopy)> = HashMap::new();
    for p in projects {
        let here = commits_here(Path::new(&p.path), &all);
        for (i, commits) in &wanted {
            if !commits.iter().any(|c| here.contains(c)) {
                continue;
            }
            let everything = here.contains(&commits[0]);
            // Meglio la cartella che ha tutto; a parità, la più recente (l'ordine di `projects`).
            if best.get(i).is_none_or(|(had, _)| everything && !had) {
                best.insert(*i, (everything, copy(p, "same_history", Some(everything))));
            }
        }
    }
    for (i, (_, found)) in best {
        repos[i].local = Some(found);
    }
}

/// Se il progetto si può collegare a `full` e poi fare push e pull: il repo è vuoto, o è lo stesso progetto.
pub fn fits(project: &Path, full: &str) -> Result<bool> {
    let list = api::github_repos()?.repos;
    let r = list
        .iter()
        .find(|r| r.full_name.eq_ignore_ascii_case(full))
        .with_context(|| tr!("I tuoi account non vedono {full} su GitHub."))?;
    let commits = recent_commits(&AccountStore::load()?, r)
        .with_context(|| tr!("Non riesco a leggere i commit di {full}."))?;
    let all: Vec<&str> = commits.iter().map(String::as_str).collect();
    Ok(all.is_empty() || !commits_here(project, &all).is_empty())
}

/// Quali di questi commit ci sono nel progetto.
fn commits_here(project: &Path, commits: &[&str]) -> HashSet<String> {
    let input: String = commits.iter().map(|c| format!("{c}\n")).collect();
    // Un clone parziale non deve andare a cercarli in rete.
    let git = Git::new(project).with_env("GIT_NO_LAZY_FETCH", "1");
    let out = git.run_stdin(&["cat-file", "--batch-check"], input.as_bytes());
    out.unwrap_or_default()
        .lines()
        .filter_map(|l| Some(l.split_once(" commit ")?.0.to_string()))
        .collect()
}

/// `_MIO-SITO ` e `miosito` sono lo stesso nome.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn by_name(repos: &mut [RemoteRepo], projects: &[ProjectView], roots: &[PathBuf]) {
    let name_of = |r: &RemoteRepo| plain(r.full_name.rsplit('/').next().unwrap_or_default());
    let wanted: HashSet<String> = repos
        .iter()
        .filter(|r| r.local.is_none())
        .map(name_of)
        .filter(|n| !n.is_empty())
        .collect();
    if wanted.is_empty() {
        return;
    }
    let mut found: HashMap<String, LocalCopy> = HashMap::new();
    for p in projects {
        let name = plain(&p.name);
        if wanted.contains(&name) {
            found
                .entry(name)
                .or_insert_with(|| copy(p, "same_name", None));
        }
    }
    // Anche cartelle che non sono ancora progetti git.
    for root in roots {
        walk_folders(root, DEFAULT_DEPTH, &mut |dir, is_repo| {
            let name = plain(&dir.file_name().unwrap_or_default().to_string_lossy());
            if is_repo || !wanted.contains(&name) || found.contains_key(&name) {
                return;
            }
            let empty = std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none());
            if !empty {
                let folder = LocalCopy {
                    path: dir.display().to_string(),
                    name: dir.file_name().unwrap_or_default().to_string_lossy().into(),
                    how: "same_name",
                    has_everything: None,
                    linked_to: None,
                    git: false,
                    changed_files: 0,
                    commits_to_push: 0,
                };
                found.insert(name, folder);
            }
        });
    }
    for r in repos.iter_mut().filter(|r| r.local.is_none()) {
        r.local = found.get(&name_of(r)).cloned();
    }
}
