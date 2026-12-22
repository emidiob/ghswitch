//! I rami dall'app: vederli, crearne uno, passare a un altro, unirli ed eliminarli.
//!
//! Niente si perde senza dirlo: un'unione che non riesce rimette tutto com'era, e un ramo con commit
//! che non stanno da nessun'altra parte si elimina solo con `force`.

use crate::git::Git;
use crate::lang::tr;
use crate::work::{self, From};
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Branch {
    pub name: String,
    /// È su questo computer / sul server.
    pub local: bool,
    pub online: bool,
    /// Ultimo commit (secondi).
    pub when: i64,
    /// Commit che il ramo attuale non ha.
    pub ahead: usize,
    /// Commit che non stanno in nessun altro ramo o etichetta.
    pub unique: usize,
}

#[derive(Serialize, Debug, Default)]
pub struct Branches {
    /// `None` se il progetto non è su un ramo.
    pub current: Option<String>,
    /// Il ramo principale (`main`), se è su questo computer.
    pub main: Option<String>,
    /// Il ramo attuale per primo, poi dal più recente.
    pub branches: Vec<Branch>,
    /// Rami che stanno solo sul server, meno recenti, lasciati fuori dall'elenco.
    pub more: usize,
    /// Non si è riusciti a chiedere al server: i suoi rami sono quelli dell'ultima volta.
    pub offline: bool,
}

/// Quanti rami che stanno solo sul server si mostrano.
const ONLINE_SHOWN: usize = 30;

fn exists(git: &Git, full: &str) -> bool {
    git.run(&["show-ref", "--verify", "-q", full]).is_ok()
}

fn count(git: &Git, args: &[&str]) -> Result<usize> {
    let mut full = vec!["rev-list", "--count"];
    full.extend(args);
    Ok(git.run(&full)?.trim().parse()?)
}

/// I commit di `name` che si perderebbero eliminandolo qui e, con `online`, anche sul server.
fn unique(git: &Git, name: &str, remote: Option<&str>, online: bool) -> Result<usize> {
    let from = format!("refs/heads/{name}");
    let here = format!("--exclude={name}");
    let there = remote.map(|r| format!("--exclude={r}/{name}"));
    let mut args = vec![from.as_str(), "--not", &here, "--branches"];
    if let Some(there) = there.as_deref().filter(|_| online) {
        args.push(there);
    }
    args.extend(["--remotes", "--tags"]);
    count(git, &args)
}

pub fn list(path: &Path) -> Result<Branches> {
    let git = work::ready(path)?;
    let current = work::status(&git)?.branch;
    let remote = work::main_remote(&git);
    let offline = remote
        .as_deref()
        .is_some_and(|r| git.run(&["fetch", "-q", "--prune", "--", r]).is_err());
    let has_head = work::head(&git).is_some();
    let read = |prefix: &str| -> Result<Vec<(String, i64)>> {
        let out = git.run(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname) %(committerdate:unix) %(symref)",
            prefix,
        ])?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let mut parts = l.splitn(3, ' ');
                let name = parts.next()?.strip_prefix(prefix)?.to_string();
                let when = parts.next()?.parse().unwrap_or(0);
                // `origin/HEAD` è solo un rimando al ramo principale.
                parts
                    .next()
                    .is_none_or(str::is_empty)
                    .then_some((name, when))
            })
            .collect())
    };
    let here = read("refs/heads/")?;
    let prefix = remote.as_ref().map(|r| format!("refs/remotes/{r}/"));
    let there = match &prefix {
        Some(p) => read(p)?,
        None => Vec::new(),
    };
    let ahead = |full: &str| match has_head {
        true => count(&git, &[full, "--not", "HEAD"]),
        false => Ok(0),
    };
    let mut branches = Vec::new();
    for (name, when) in &here {
        branches.push(Branch {
            local: true,
            online: there.iter().any(|(n, _)| n == name),
            when: *when,
            ahead: ahead(&format!("refs/heads/{name}"))?,
            unique: unique(&git, name, remote.as_deref(), true)?,
            name: name.clone(),
        });
    }
    let only: Vec<_> = there
        .iter()
        .filter(|(n, _)| here.iter().all(|(h, _)| h != n))
        .collect();
    for (name, when) in only.iter().take(ONLINE_SHOWN) {
        branches.push(Branch {
            local: false,
            online: true,
            when: *when,
            ahead: ahead(&format!("{}{name}", prefix.as_deref().unwrap_or_default()))?,
            unique: 0,
            name: name.clone(),
        });
    }
    branches.sort_by_key(|b| Some(&b.name) != current.as_ref());
    let main = remote
        .as_ref()
        .and_then(|r| {
            let head = format!("refs/remotes/{r}/HEAD");
            let to = git.run(&["symbolic-ref", "-q", &head]).ok()?;
            Some(to.trim().strip_prefix(prefix.as_deref()?)?.to_string())
        })
        .into_iter()
        .chain(["main".to_string(), "master".to_string()])
        .find(|m| here.iter().any(|(n, _)| n == m));
    Ok(Branches {
        current,
        main,
        branches,
        more: only.len().saturating_sub(ONLINE_SHOWN),
        offline,
    })
}

/// Crea un ramo da dove si è adesso e ci passa. Le modifiche non ancora salvate restano.
pub fn create(path: &Path, name: &str) -> Result<()> {
    let git = work::ready(path)?;
    let name = name.trim();
    if name.starts_with('-') || git.run(&["check-ref-format", "--branch", name]).is_err() {
        bail!(
            "{}",
            tr!(
                "«{name}» non va bene come nome di un ramo: usa lettere, numeri e trattini, senza spazi."
            )
        );
    }
    // Sul Mac «Prova» e «prova» sarebbero lo stesso file.
    let all = git.run(&["for-each-ref", "--format=%(refname)", "refs/heads/"])?;
    let wanted = format!("refs/heads/{name}").to_lowercase();
    if all.lines().any(|l| l.to_lowercase() == wanted) {
        bail!("{}", tr!("C'è già un ramo «{name}»: scegli un altro nome."));
    }
    git.run(&["switch", "-q", "--no-track", "-c", name])
        .map(|_| ())
        .map_err(|e| anyhow!("{}", work::said(&e)))
}

/// Passa a un altro ramo. Uno che sta solo sul server viene portato anche qui.
pub fn switch(path: &Path, name: &str) -> Result<()> {
    let git = work::ready(path)?;
    if work::status(&git)?.branch.is_none()
        && work::head(&git).is_some()
        && count(
            &git,
            &["HEAD", "--not", "--branches", "--remotes", "--tags"],
        )? > 0
    {
        bail!(
            "{}",
            tr!(
                "I commit fatti qui non sono in nessun ramo e andrebbero persi: crea prima un ramo."
            )
        );
    }
    go(&git, name)
}

fn go(git: &Git, name: &str) -> Result<()> {
    let here = format!("refs/heads/{name}");
    let remote = work::main_remote(git).unwrap_or_default();
    let there = format!("refs/remotes/{remote}/{name}");
    let local = exists(git, &here);
    if !local && !exists(git, &there) {
        bail!("{}", tr!("Il ramo «{name}» non c'è più."));
    }
    let target = if local { &here } else { &there };
    let incoming = if work::head(git).is_some() {
        git.run(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--diff-filter=d",
            "HEAD",
            target,
            "--",
        ])?
    } else {
        git.run(&["ls-tree", "-r", "--name-only", "-z", target])?
    };
    if let Some(file) = work::overwritten(git, &incoming)? {
        bail!(
            "{}",
            tr!(
                "Nel ramo «{name}» c'è «{file}», ma qui ce n'è già uno che non è nel progetto e andrebbe perso. Rinominalo o spostalo, poi riprova."
            )
        );
    }
    let track = format!("{remote}/{name}");
    let args = if local {
        vec!["switch", "-q", "--no-guess", name]
    } else {
        vec!["switch", "-q", "-c", name, "--track", &track]
    };
    git.run(&args).map(|_| ()).map_err(|e| {
        let text = work::said(&e);
        if text.contains("would be overwritten") {
            anyhow!(
                "{}",
                tr!(
                    "Hai modifiche in file che nel ramo «{name}» sono diversi: fai prima il commit, poi riprova."
                )
            )
        } else {
            anyhow!("{text}")
        }
    })
}

/// Unisce `name` nel ramo attuale; `keep` come in `work::pull`. Restituisce quanti commit sono arrivati.
pub fn merge(path: &Path, name: &str, keep: bool) -> Result<usize> {
    let git = work::ready(path)?;
    let here = format!("refs/heads/{name}");
    let full = if exists(&git, &here) {
        here
    } else {
        let remote = work::main_remote(&git).unwrap_or_default();
        format!("refs/remotes/{remote}/{name}")
    };
    let Ok(theirs) = git.run(&["rev-parse", "-q", "--verify", &format!("{full}^{{commit}}")])
    else {
        bail!("{}", tr!("Il ramo «{name}» non c'è più."));
    };
    let work = work::status(&git)?;
    if work.branch.is_none() {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo: aprilo e premi «Rami…» per crearne o sceglierne uno."
            )
        );
    }
    work::join(&git, path, &work, theirs.trim(), From::Branch(name), keep)
}

/// Unisce il ramo attuale in `target` (di solito `main`) e resta lì. Se non riesce torna al ramo di
/// prima, a meno che con `keep` l'unione resti aperta.
pub fn merge_into(path: &Path, target: &str, keep: bool) -> Result<usize> {
    let git = work::ready(path)?;
    let work = work::status(&git)?;
    let Some(current) = work.branch.clone() else {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo: aprilo e premi «Rami…» per crearne o sceglierne uno."
            )
        );
    };
    // Le modifiche in sospeso seguirebbero nell'altro ramo senza essere unite.
    work::saved(&work)?;
    go(&git, target)?;
    merge(path, &current, keep).inspect_err(|_| {
        if work::ready(path).is_ok() {
            let _ = go(&git, &current);
        }
    })
}

/// Elimina un ramo da questo computer e, con `online`, anche dal server (prima lì: se rifiuta, qui
/// non cambia niente). `force` = si è detto di sì alla perdita dei commit che stanno solo lì.
pub fn delete(path: &Path, name: &str, online: bool, force: bool) -> Result<()> {
    let git = work::ready(path)?;
    if work::status(&git)?.branch.as_deref() == Some(name) {
        bail!("{}", tr!("Sei su questo ramo: passa prima a un altro."));
    }
    let full = format!("refs/heads/{name}");
    if !exists(&git, &full) {
        bail!("{}", tr!("Il ramo «{name}» non c'è più."));
    }
    let remote = work::main_remote(&git);
    let lost = unique(&git, name, remote.as_deref(), online)?;
    if lost > 0 && !force {
        bail!(
            "{}",
            tr!(
                "Nel ramo «{name}» ci sono commit che non sono in nessun altro ramo: riapri «Rami…» e riprova."
            )
        );
    }
    if let Some(remote) = remote.filter(|_| online) {
        git.run(&["push", "-q", "--", &remote, &format!(":{full}")])
            .map_err(|e| work::explain(&e))?;
    }
    git.run(&["branch", "-q", "-D", "--", name])
        .map(|_| ())
        .map_err(|e| anyhow!("{}", work::said(&e)))
}
