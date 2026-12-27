//! Toglie dei file dai commit non ancora caricati, uno per uno: messaggi, autori, date e unioni
//! restano. Serve quando la storia locale non è una fila semplice di commit e non si può riunire.

use crate::authors::{parents_of, read_all, split};
use crate::git::Git;
use crate::lang::{tr, ts};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Il risultato: il nuovo ultimo commit e, per ogni commit cambiato, quello che lo sostituisce.
pub(super) struct Filtered {
    pub tip: String,
    pub renamed: HashMap<String, String>,
}

/// Come aggiornare `.gitignore` nell'ultimo commit: dal contenuto attuale a quello nuovo, se cambia.
type Gitignore<'a> = &'a dyn Fn(&[u8]) -> Option<Vec<u8>>;

/// Un indice a parte, per preparare gli alberi senza toccare quello del progetto.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("lock"));
    }
}

/// Crea i commit nuovi, senza spostare nessun ramo. `commits` va dal più vecchio al più nuovo e
/// l'ultimo è quello da caricare.
pub(super) fn without(
    git: &Git,
    git_dir: &Path,
    commits: &[String],
    paths: &[String],
    mode: &str,
    gitignore: Gitignore,
) -> Result<Filtered> {
    let head = commits
        .last()
        .with_context(|| tr!("nessun commit da rifare"))?;
    let index = Scratch(git_dir.join(format!("ghswitch-index-{}", std::process::id())));
    let scratch = git.clone().with_env("GIT_INDEX_FILE", index.0.clone());
    let touched = containing(git, commits, paths)?;
    let removals: Vec<u8> = paths
        .iter()
        .flat_map(|p| p.bytes().chain(std::iter::once(0)))
        .collect();

    let mut trees: HashMap<String, String> = HashMap::new(); // commit → albero nuovo
    let mut renamed: HashMap<String, String> = HashMap::new();
    for raw in read_all(git, commits)? {
        let (headers, message) = split(&raw.body);
        let old_tree = headers
            .iter()
            .find_map(|h| h.strip_prefix(b"tree "))
            .map(|t| String::from_utf8_lossy(t).trim().to_string())
            .with_context(|| tr!("commit senza albero"))?;
        let old_parents = parents_of(&headers);
        let mut parents: Vec<String> = Vec::new();
        for p in &old_parents {
            let p = renamed.get(p).unwrap_or(p);
            if !parents.contains(p) {
                parents.push(p.clone());
            }
        }

        let last = raw.sha == *head;
        let mut tree = old_tree.clone();
        if last || touched.contains(&raw.sha) {
            scratch.run(&["read-tree", &old_tree])?;
            scratch.run_stdin(
                &["update-index", "--force-remove", "-z", "--stdin"],
                &removals,
            )?;
            if last {
                let now = scratch
                    .run_bytes(&["cat-file", "blob", ":.gitignore"], b"")
                    .unwrap_or_default();
                if let Some(new) = gitignore(&now) {
                    let sha = git.run_stdin(&["hash-object", "-w", "--stdin"], &new)?;
                    let info = format!("{mode},{},.gitignore", sha.trim());
                    scratch.run(&["update-index", "--add", "--cacheinfo", &info])?;
                }
            }
            tree = scratch.run(&["write-tree"])?.trim().to_string();
        }
        if tree == old_tree && parents == old_parents {
            continue;
        }
        // Conteneva solo i file tolti: non resta niente da raccontare.
        if tree != old_tree
            && let [only] = parents.as_slice()
            && tree_of(git, &trees, only)? == tree
        {
            renamed.insert(raw.sha, only.clone());
            continue;
        }

        let mut body = format!("tree {tree}\n").into_bytes();
        for p in &parents {
            body.extend(format!("parent {p}\n").as_bytes());
        }
        for h in headers {
            // La firma digitale vale solo per il commit di prima.
            if ![&b"tree "[..], b"parent ", b"gpgsig"]
                .iter()
                .any(|k| h.starts_with(k))
            {
                body.extend(h);
            }
        }
        body.extend(message);
        let new = git.run_stdin(&["hash-object", "-t", "commit", "-w", "--stdin"], &body)?;
        let new = new.trim().to_string();
        trees.insert(new.clone(), tree);
        renamed.insert(raw.sha, new);
    }
    Ok(Filtered {
        tip: renamed.get(head).unwrap_or(head).clone(),
        renamed,
    })
}

fn tree_of(git: &Git, known: &HashMap<String, String>, commit: &str) -> Result<String> {
    if let Some(t) = known.get(commit) {
        return Ok(t.clone());
    }
    let out = git.run(&["rev-parse", "--verify", &format!("{commit}^{{tree}}")])?;
    Ok(out.trim().to_string())
}

/// I commit che contengono almeno uno dei file, con una sola chiamata a git.
pub(super) fn containing(
    git: &Git,
    commits: &[String],
    paths: &[String],
) -> Result<HashSet<String>> {
    // Un nome con un a capo non si può chiedere riga per riga: si guardano tutti.
    if paths.iter().any(|p| p.contains('\n')) {
        return Ok(commits.iter().cloned().collect());
    }
    let mut ask = String::new();
    for c in commits {
        for p in paths {
            ask.push_str(&format!("{c}:{p}\n"));
        }
    }
    let out = git.run_bytes(&["cat-file", "--batch-check=%(objecttype)"], ask.as_bytes())?;
    let out = String::from_utf8_lossy(&out);
    let found: Vec<bool> = out.lines().map(|l| !l.ends_with(" missing")).collect();
    anyhow::ensure!(
        found.len() == commits.len() * paths.len(),
        ts!("risposta inattesa da `git cat-file --batch-check`")
    );
    Ok(commits
        .iter()
        .zip(found.chunks(paths.len().max(1)))
        .filter(|(_, f)| f.contains(&true))
        .map(|(c, _)| c.clone())
        .collect())
}
