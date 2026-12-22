//! Guardare cosa è cambiato, scartarlo, rileggere i commit fatti e tornare indietro.
//!
//! Niente sparisce senza una copia: i file scartati passano da `keep` (l'app li mette nel Cestino) e
//! un commit già caricato non si toglie, si annulla con un commit nuovo.

use crate::git::Git;
use crate::lang::tr;
use crate::work;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::path::Path;

/// Righe e file mostrati al massimo: oltre, la finestra non servirebbe a nessuno.
const LINES_SHOWN: usize = 1500;
const FILES_SHOWN: usize = 60;
/// Un file più grande si tratta come non leggibile.
const TEXT_LIMIT: u64 = 5 * 1024 * 1024;
const COMMITS_SHOWN: usize = 60;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Line {
    /// `+` aggiunta, `-` tolta, spazio uguale, `@` salto a un altro punto del file.
    pub kind: char,
    pub text: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct FileDiff {
    pub path: String,
    pub lines: Vec<Line>,
    /// Immagini, documenti e file enormi: si sa solo che sono cambiati.
    pub binary: bool,
    /// Le righe erano troppe: qui ci sono solo le prime.
    pub cut: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Diff {
    pub files: Vec<FileDiff>,
    /// File lasciati fuori perché erano troppi.
    pub more: usize,
}

const DIFF: [&str; 7] = [
    "-c",
    "core.quotePath=false",
    "-c",
    "core.bigFileThreshold=5m",
    "-c",
    "diff.noprefix=false",
    "--literal-pathspecs",
];
const PLAIN: [&str; 5] = [
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--no-renames",
    "--submodule=short",
];

/// Il diff di git diviso per file. `names` (`--name-status -z`) è nello stesso ordine: i percorsi si
/// prendono da lì perché nelle intestazioni possono essere scritti con le virgolette.
fn parse(names: &str, patch: &str) -> Diff {
    let mut paths = Vec::new();
    let mut fields = names.split('\0');
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        paths.push(path.to_string());
        // Da file a collegamento (o il contrario): git lo mostra come tolto e poi aggiunto.
        if status.trim().starts_with('T') {
            paths.push(path.to_string());
        }
    }
    let mut diff = Diff::default();
    let mut names = paths.into_iter();
    // Quante righe vecchie e nuove mancano alla fine del blocco: dentro, «--- a» è testo.
    let (mut old, mut new) = (0usize, 0usize);
    let mut shown = true;
    for line in patch.split('\n') {
        if old == 0 && new == 0 {
            if line.starts_with("diff --") {
                let path = names.next().unwrap_or_default();
                shown = diff.files.len() < FILES_SHOWN;
                if shown {
                    diff.files.push(FileDiff {
                        path,
                        ..FileDiff::default()
                    });
                } else {
                    diff.more += 1;
                }
                continue;
            }
            let Some(file) = diff.files.last_mut().filter(|_| shown) else {
                if let Some((o, n)) = hunk(line) {
                    (old, new) = (o, n);
                }
                continue;
            };
            if line.starts_with("Binary files ") {
                file.binary = true;
            } else if let Some((o, n)) = hunk(line) {
                (old, new) = (o, n);
                if !file.lines.is_empty() {
                    push(file, '@', "");
                }
            }
            continue;
        }
        let kind = line.chars().next().unwrap_or(' ');
        match kind {
            '+' => new = new.saturating_sub(1),
            '-' => old = old.saturating_sub(1),
            '\\' => continue,
            _ => {
                old = old.saturating_sub(1);
                new = new.saturating_sub(1);
            }
        }
        if let Some(file) = diff.files.last_mut().filter(|_| shown) {
            push(file, kind, line.get(1..).unwrap_or_default());
        }
    }
    diff
}

fn push(file: &mut FileDiff, kind: char, text: &str) {
    if file.lines.len() >= LINES_SHOWN {
        file.cut = true;
        return;
    }
    // Una riga può essere un intero file minificato.
    let text = text.strip_suffix('\r').unwrap_or(text);
    let text = match text.char_indices().nth(400) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    };
    file.lines.push(Line { kind, text });
}

/// `@@ -1,3 +1,4 @@` → righe vecchie e nuove del blocco.
fn hunk(line: &str) -> Option<(usize, usize)> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let size = |s: &str| match s.split_once(',') {
        Some((_, n)) => n.parse().ok(),
        None => Some(1),
    };
    Some((
        size(parts.next()?)?,
        size(parts.next()?.strip_prefix('+')?)?,
    ))
}

fn read_diff(git: &Git, command: &[&str], tail: &[&str]) -> Result<Diff> {
    let ask = |extra: &[&str]| {
        let mut args = DIFF.to_vec();
        args.extend(command);
        args.extend(PLAIN);
        args.extend(extra);
        args.extend(tail);
        git.run(&args).map_err(|e| anyhow!("{}", work::said(&e)))
    };
    let names = ask(&["--name-status", "-z"])?;
    Ok(parse(names.trim_start_matches('\n'), &ask(&["-p"])?))
}

/// Il commit da cui partono le modifiche, o l'albero vuoto se non ce n'è ancora nessuno.
fn base(git: &Git) -> Result<String> {
    if work::head(git).is_some() {
        return Ok("HEAD".to_string());
    }
    let empty = git.run_stdin(&["hash-object", "-t", "tree", "--stdin"], b"")?;
    Ok(empty.trim().to_string())
}

/// Un file che git non segue ancora: sono tutte righe nuove.
fn fresh(top: &Path, path: &str) -> FileDiff {
    let mut file = FileDiff {
        path: path.to_string(),
        ..FileDiff::default()
    };
    let full = top.join(path);
    let bytes = match full.symlink_metadata() {
        Ok(m) if m.is_file() && m.len() <= TEXT_LIMIT => std::fs::read(&full).unwrap_or_default(),
        _ => {
            file.binary = true;
            return file;
        }
    };
    if bytes.contains(&0) {
        file.binary = true;
        return file;
    }
    for line in String::from_utf8_lossy(&bytes).lines() {
        push(&mut file, '+', line);
    }
    file
}

/// Le modifiche di `file` (un percorso di `status`) non ancora in un commit.
pub fn look(path: &Path, file: &str) -> Result<Diff> {
    let git = work::at_top(path)?;
    let top = git.toplevel()?;
    let tail = ["--", file];
    let mut args = vec!["--literal-pathspecs", "ls-files", "-o", "-z"];
    args.push("--exclude-standard");
    args.extend(tail);
    let others = git.run(&args)?;
    let others: Vec<&str> = others.split('\0').filter(|p| !p.is_empty()).collect();
    let base = base(&git)?;
    let mut diff = read_diff(&git, &["diff", &base], &tail)?;
    for other in others {
        // Tolto da git ma ancora sul disco: basta dire che è tolto.
        if diff.files.iter().any(|f| f.path == other) {
            continue;
        }
        if diff.files.len() < FILES_SHOWN {
            diff.files.push(fresh(&top, other));
        } else {
            diff.more += 1;
        }
    }
    Ok(diff)
}

/// Rimette `files` (percorsi di `status`) com'erano nell'ultimo commit. Ciò che c'è sul disco passa
/// prima da `keep`, che lo sposta al sicuro.
pub fn discard(path: &Path, files: &[String], keep: impl Fn(&Path) -> Result<()>) -> Result<()> {
    let git = work::ready(path)?;
    let top = git.toplevel()?;
    let now = work::status(&git)?;
    let mut chosen = Vec::new();
    for file in files {
        let Some(change) = now.changes.iter().find(|c| c.path == *file) else {
            bail!(
                "{}",
                tr!("Nel frattempo i file sono cambiati: controlla l'elenco aggiornato e riprova.")
            );
        };
        if matches!(change.kind, "nested" | "submodule" | "conflict") {
            bail!(
                "{}",
                tr!(
                    "«{}» non si può scartare da qui.",
                    file.trim_end_matches('/')
                )
            );
        }
        chosen.push(change);
    }
    let has_head = work::head(&git).is_some();
    let run = |args: &[&str]| {
        let mut full = vec!["--literal-pathspecs"];
        full.extend(args);
        git.run(&full)
            .map(|_| ())
            .map_err(|e| anyhow!("{}", work::said(&e)))
    };
    for change in chosen {
        let file = change.path.as_str();
        let known = has_head && run(&["cat-file", "-e", &format!("HEAD:{file}")]).is_ok();
        // Tolto solo dall'elenco di git: sul disco non è cambiato niente.
        if change.kind == "removed" {
            run(&["reset", "-q", "--", file])?;
            continue;
        }
        let on_disk = top.join(file.trim_end_matches('/'));
        if on_disk.symlink_metadata().is_ok() {
            keep(&on_disk)?;
        }
        if known {
            run(&[
                "restore",
                "-q",
                "--source=HEAD",
                "--staged",
                "--worktree",
                "--",
                file,
            ])?;
        } else {
            run(&["rm", "-r", "-q", "--cached", "--ignore-unmatch", "--", file])?;
        }
    }
    Ok(())
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Commit {
    pub id: String,
    pub title: String,
    pub author: String,
    pub when: i64,
    /// È già su un server: non si toglie più.
    pub online: bool,
    pub merge: bool,
}

/// Gli ultimi commit del ramo attuale, dal più recente.
pub fn history(path: &Path) -> Result<Vec<Commit>> {
    let git = work::at_top(path)?;
    if work::head(&git).is_none() {
        return Ok(Vec::new());
    }
    let max = format!("-{COMMITS_SHOWN}");
    let out = git.run(&[
        "log",
        &max,
        "-z",
        "--no-show-signature",
        "--format=%H%x1f%P%x1f%ct%x1f%an%x1f%s",
        "HEAD",
        "--",
    ])?;
    let here = git.run(&["rev-list", "HEAD", "--not", "--remotes", "--"])?;
    let here: std::collections::HashSet<&str> = here.lines().collect();
    Ok(out
        .split('\0')
        .filter_map(|entry| {
            let mut f = entry.splitn(5, '\u{1f}');
            let id = f.next()?.trim().to_string();
            let parents = f.next()?;
            Some(Commit {
                merge: parents.contains(' '),
                online: !here.contains(id.as_str()),
                when: f.next()?.parse().unwrap_or(0),
                author: f.next()?.to_string(),
                title: f.next()?.to_string(),
                id,
            })
        })
        .collect())
}

/// Un codice di commit completo, così com'è arrivato da `history`.
fn commit_id(git: &Git, id: &str) -> Result<String> {
    let valid = id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit());
    let inside = valid
        && git
            .run(&["merge-base", "--is-ancestor", id, "HEAD"])
            .is_ok();
    if !inside {
        bail!(
            "{}",
            tr!("Questo commit non è più nel ramo attuale: riapri la cronologia.")
        );
    }
    Ok(id.to_string())
}

/// Cosa ha cambiato un commit.
pub fn look_commit(path: &Path, id: &str) -> Result<Diff> {
    let git = work::at_top(path)?;
    let id = commit_id(&git, id)?;
    let show = ["show", "--format=", "-m", "--first-parent"];
    read_diff(&git, &show, &[&id, "--"])
}

/// Disfa l'ultimo commit, se non è ancora su un server. Le sue modifiche restano nei file; di
/// un'unione, invece, si torna a prima. Restituisce il messaggio che aveva.
pub fn undo_last(path: &Path, id: &str) -> Result<String> {
    let git = work::ready(path)?;
    let now = work::status(&git)?;
    let head = work::head(&git).unwrap_or_default().trim().to_string();
    if now.branch.is_none() || head != id {
        bail!(
            "{}",
            tr!("Questo commit non è più l'ultimo: riapri la cronologia.")
        );
    }
    let alone = |args: &[&str]| -> Result<usize> {
        let mut full = vec!["rev-list", "--count"];
        full.extend(args);
        Ok(git.run(&full)?.trim().parse()?)
    };
    if alone(&["-1", "HEAD", "--not", "--remotes"])? == 0 {
        bail!(
            "{}",
            tr!("Questo commit è già su GitHub: annullalo con un commit nuovo.")
        );
    }
    let message = git.run(&["log", "-1", "--format=%B", "HEAD"])?;
    let parents = git.run(&["log", "-1", "--format=%P", "HEAD"])?;
    let parents: Vec<&str> = parents.split_whitespace().collect();
    let run = |args: &[&str]| {
        git.run(args)
            .map(|_| ())
            .map_err(|e| anyhow!("{}", work::said(&e)))
    };
    match parents[..] {
        // Il primo commit del progetto: si torna a un ramo senza commit.
        [] => run(&["update-ref", "-d", "HEAD", &head])?,
        [before] => run(&["reset", "-q", "--soft", before])?,
        [before, ..] => {
            work::saved(&now)?;
            let branch = now.branch.unwrap_or_default();
            let exclude = format!("--exclude={branch}");
            let mut args = parents[1..].to_vec();
            args.extend(["--not", before, &exclude, "--branches"]);
            args.extend(["--remotes", "--tags"]);
            if alone(&args)? > 0 {
                bail!(
                    "{}",
                    tr!(
                        "Il ramo unito qui non c'è più e i suoi commit andrebbero persi: annullalo con un commit nuovo."
                    )
                );
            }
            run(&["reset", "-q", "--keep", before])?;
            return Ok(String::new());
        }
    }
    Ok(message.trim().to_string())
}

/// Annulla un commit con un commit nuovo che fa il contrario: va bene anche se è già su GitHub.
pub fn revert(path: &Path, id: &str) -> Result<()> {
    let git = work::ready(path)?;
    let now = work::status(&git)?;
    if now.branch.is_none() {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo: aprilo e premi «Rami…» per crearne o sceglierne uno."
            )
        );
    }
    let id = commit_id(&git, id)?;
    work::saved(&now)?;
    let title = git.run(&["log", "-1", "--format=%s", &id])?;
    let parents = git.run(&["log", "-1", "--format=%P", &id])?;
    let incoming = match parents.split_whitespace().next() {
        // Annullandolo tornano i file che aveva tolto: non devono coprirne altri.
        Some(before) => git.run(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--diff-filter=A",
            &id,
            before,
            "--",
        ])?,
        None => String::new(),
    };
    if let Some(file) = work::overwritten(&git, &incoming)? {
        bail!(
            "{}",
            tr!(
                "Tornerebbe «{file}», ma qui ce n'è già uno che non è nel progetto e andrebbe perso. Rinominalo o spostalo, poi riprova."
            )
        );
    }
    // Senza modifiche in sospeso (`saved`) si può sempre tornare esattamente a prima.
    let back = || git.run(&["reset", "-q", "--merge", "HEAD"]);
    let mut args = vec!["revert", "--no-commit"];
    if parents.contains(' ') {
        args.extend(["-m", "1"]);
    }
    args.push(&id);
    if let Err(e) = git.run(&args) {
        let conflict = work::status(&git)?
            .changes
            .iter()
            .any(|c| c.kind == "conflict");
        back()?;
        if conflict {
            bail!(
                "{}",
                tr!(
                    "I commit fatti dopo hanno cambiato le stesse righe: non si può annullare da solo. Ho rimesso tutto com'era."
                )
            );
        }
        bail!("{}", work::said(&e));
    }
    if git.run(&["diff", "--cached", "--quiet"]).is_ok() {
        back()?;
        bail!(
            "{}",
            tr!("Le modifiche di questo commit non ci sono già più: non c'è niente da annullare.")
        );
    }
    let message = format!("Revert \"{}\"\n\nThis reverts commit {id}.", title.trim());
    work::commit_prepared(&git, &message).inspect_err(|_| {
        let _ = back();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_is_split_by_file_and_text_never_looks_like_a_header() {
        let names = "M\0a b.txt\0T\0link\0M\0foto.png\0";
        let patch = "diff --git a/a b.txt b/a b.txt\n--- a/a b.txt\n+++ b/a b.txt\n@@ -1,2 +1,2 @@ fn x\n uno\n--- due\n+++ tre\n@@ -9 +9 @@\n-x\n+y\n\\ No newline at end of file\ndiff --git a/link b/link\ndeleted file mode 100644\n@@ -1 +0,0 @@\n-z\ndiff --git a/link b/link\nnew file mode 120000\n@@ -0,0 +1 @@\n+w\ndiff --git a/foto.png b/foto.png\nBinary files a/foto.png and b/foto.png differ\n";
        let d = parse(names, patch);
        let paths: Vec<_> = d.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a b.txt", "link", "link", "foto.png"]);
        let text: String = d.files[0]
            .lines
            .iter()
            .map(|l| format!("{}{}|", l.kind, l.text))
            .collect();
        assert_eq!(text, " uno|--- due|+++ tre|@|-x|+y|");
        assert!(d.files[3].binary && !d.files[0].binary);
    }
}
