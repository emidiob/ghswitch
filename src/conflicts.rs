//! Un'unione in cui le due parti hanno cambiato le stesse righe: si sceglie cosa tenere, pezzo per
//! pezzo, e poi si completa. Finché non è completa si può sempre annullare.
//!
//! Lo stato sta tutto in git (`MERGE_HEAD` e i file non uniti): vale anche se l'app si chiude a metà o
//! se l'unione è cominciata altrove.

use crate::git::Git;
use crate::lang::tr;
use crate::work;
use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Lunghezza dei segni tra i pezzi: quelli normali (7) possono essere anche nel testo.
const MARK: usize = 61;
const TEXT_LIMIT: usize = 5 * 1024 * 1024;

/// Un pezzo del file: uguale per tutti, o da scegliere.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Same(String),
    Choice { mine: String, theirs: String },
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Conflicted {
    pub path: String,
    /// La mia versione / quella in arrivo non c'è più: il file è stato eliminato.
    pub mine_gone: bool,
    pub theirs_gone: bool,
    /// `None` se si può solo scegliere una versione intera (immagini, file eliminati).
    pub parts: Option<Vec<Part>>,
    /// Il file sul disco non ha più i segni del conflitto: è stato sistemato in un editor.
    pub edited: bool,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Pick {
    Mine,
    Theirs,
    Both,
}

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Mine,
    Theirs,
    /// Il file com'è adesso sul disco.
    Disk,
    /// Una scelta per ogni pezzo, nell'ordine.
    Parts(Vec<Pick>),
}

/// Le versioni di un file non unito: `(modo, blob)` della base, mia e in arrivo.
type Sides = [Option<(String, String)>; 3];

fn merging(path: &Path) -> Result<Git> {
    let git = work::at_top(path)?;
    if !work::status(&git)?.merging {
        bail!("{}", tr!("L'unione è già finita o annullata."));
    }
    Ok(git)
}

fn unmerged(git: &Git) -> Result<BTreeMap<String, Sides>> {
    let out = git.run(&["ls-files", "-u", "-z"])?;
    let mut files: BTreeMap<String, Sides> = BTreeMap::new();
    for entry in out.split('\0') {
        let Some((info, path)) = entry.split_once('\t') else {
            continue;
        };
        let mut f = info.split(' ');
        if let (Some(mode), Some(blob), Some(stage)) = (f.next(), f.next(), f.next())
            && let Ok(stage @ 1..=3) = stage.parse::<usize>()
        {
            files.entry(path.to_string()).or_default()[stage - 1] =
                Some((mode.to_string(), blob.to_string()));
        }
    }
    Ok(files)
}

fn blob(git: &Git, id: &str) -> Result<Vec<u8>> {
    git.run_bytes(&["cat-file", "blob", id], b"")
}

enum Piece {
    Same(Vec<u8>),
    Choice(Vec<u8>, Vec<u8>),
}

/// I pezzi del file, o `None` se non è un testo che hanno cambiato tutti e due.
fn pieces(git: &Git, sides: &Sides) -> Result<Option<Vec<Piece>>> {
    let [base, Some(mine), Some(theirs)] = sides else {
        return Ok(None);
    };
    // Collegamenti e progetti collegati non hanno righe.
    if !mine.0.starts_with("100") || !theirs.0.starts_with("100") {
        return Ok(None);
    }
    let texts = [
        blob(git, &mine.1)?,
        match base {
            Some((mode, id)) if mode.starts_with("100") => blob(git, id)?,
            _ => Vec::new(),
        },
        blob(git, &theirs.1)?,
    ];
    if texts.iter().any(|t| t.len() > TEXT_LIMIT || t.contains(&0)) {
        return Ok(None);
    }
    let dir = std::env::temp_dir().join(format!(
        "ghswitch-unione-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&dir)?;
    let merged = (|| -> Result<Vec<u8>> {
        let names = ["mia", "base", "arrivo"].map(|n| dir.join(n));
        for (name, text) in names.iter().zip(&texts) {
            std::fs::write(name, text)?;
        }
        let size = format!("--marker-size={MARK}");
        let [a, b, c] = names.map(|n| n.to_string_lossy().into_owned());
        // Esce con il numero dei conflitti: il risultato si legge dal file, non dall'esito.
        let _ = git.run(&[
            "merge-file",
            "-q",
            "--no-diff3",
            &size,
            "-L",
            "x",
            "-L",
            "x",
            "-L",
            "x",
            &a,
            &b,
            &c,
        ]);
        Ok(std::fs::read(&a)?)
    })();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(split(&merged?))
}

fn split(text: &[u8]) -> Option<Vec<Piece>> {
    let mark = |line: &[u8], c: u8| {
        line.len() > MARK && line[..MARK].iter().all(|b| *b == c) && {
            let rest = &line[MARK..];
            rest.starts_with(b" x") || rest == b"\n" || rest == b"\r\n"
        }
    };
    let mut out = Vec::new();
    let mut same = Vec::new();
    // 0 = fuori, 1 = nella mia parte, 2 = in quella in arrivo.
    let mut place = 0;
    let (mut mine, mut theirs) = (Vec::new(), Vec::new());
    for line in text.split_inclusive(|b| *b == b'\n') {
        match place {
            0 if mark(line, b'<') => {
                if !same.is_empty() {
                    out.push(Piece::Same(std::mem::take(&mut same)));
                }
                place = 1;
            }
            1 if mark(line, b'=') => place = 2,
            2 if mark(line, b'>') => {
                out.push(Piece::Choice(
                    std::mem::take(&mut mine),
                    std::mem::take(&mut theirs),
                ));
                place = 0;
            }
            0 => same.extend(line),
            1 => mine.extend(line),
            _ => theirs.extend(line),
        }
    }
    if !same.is_empty() {
        out.push(Piece::Same(same));
    }
    (place == 0).then_some(out)
}

/// I file su cui serve una scelta.
pub fn list(path: &Path) -> Result<Vec<Conflicted>> {
    let git = merging(path)?;
    let top = git.toplevel()?;
    let show = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    unmerged(&git)?
        .into_iter()
        .map(|(path, sides)| {
            let parts = pieces(&git, &sides)?.map(|all| {
                all.iter()
                    .map(|p| match p {
                        Piece::Same(t) => Part::Same(show(t)),
                        Piece::Choice(m, t) => Part::Choice {
                            mine: show(m),
                            theirs: show(t),
                        },
                    })
                    .collect()
            });
            let edited = parts.is_some()
                && std::fs::read(top.join(&path)).is_ok_and(|text| {
                    !text
                        .split(|b| *b == b'\n')
                        .any(|l| l.starts_with(b"<<<<<<< ") || l.starts_with(b">>>>>>> "))
                });
            Ok(Conflicted {
                path,
                mine_gone: sides[1].is_none(),
                theirs_gone: sides[2].is_none(),
                parts,
                edited,
            })
        })
        .collect()
}

/// Sistema un file come si è scelto.
pub fn resolve(path: &Path, file: &str, answer: &Answer) -> Result<()> {
    let git = merging(path)?;
    let files = unmerged(&git)?;
    let Some(sides) = files.get(file) else {
        bail!("{}", tr!("«{file}» è già sistemato."));
    };
    let run = |args: &[&str]| {
        let mut full = vec!["--literal-pathspecs"];
        full.extend(args);
        git.run(&full)
            .map(|_| ())
            .map_err(|e| anyhow!("{}", work::said(&e)))
    };
    let chosen = match answer {
        Answer::Disk => return run(&["add", "-A", "-f", "--", file]),
        Answer::Mine => sides[1].clone(),
        Answer::Theirs => sides[2].clone(),
        Answer::Parts(picks) => {
            let all = pieces(&git, sides)?.unwrap_or_default();
            let choices = all
                .iter()
                .filter(|p| matches!(p, Piece::Choice(..)))
                .count();
            if all.is_empty() || choices != picks.len() {
                bail!("{}", tr!("Scegli cosa tenere in ogni punto."));
            }
            let mut picks = picks.iter();
            let mut text = Vec::new();
            for piece in &all {
                match piece {
                    Piece::Same(t) => text.extend(t),
                    Piece::Choice(mine, theirs) => {
                        let pick = picks.next().unwrap_or(&Pick::Both);
                        if *pick != Pick::Theirs {
                            text.extend(mine);
                        }
                        if *pick != Pick::Mine {
                            // La mia può finire senza andare a capo: le due non devono fondersi.
                            if *pick == Pick::Both
                                && !mine.is_empty()
                                && !mine.ends_with(b"\n")
                                && !theirs.is_empty()
                            {
                                text.push(b'\n');
                            }
                            text.extend(theirs);
                        }
                    }
                }
            }
            let id = git.run_stdin(&["hash-object", "-w", "--stdin"], &text)?;
            let mode = sides[1].as_ref().map_or("100644", |(m, _)| m);
            Some((mode.to_string(), id.trim().to_string()))
        }
    };
    let Some((mode, id)) = chosen else {
        // La versione scelta è «eliminato».
        return run(&["rm", "-q", "-f", "--", file]);
    };
    // Prima la voce nell'indice, poi il file: così git gli dà gli a capo e i permessi giusti.
    let info = format!("{mode} {id}\t{file}\0");
    git.run_stdin(
        &["update-index", "--add", "-z", "--index-info"],
        info.as_bytes(),
    )
    .map_err(|e| anyhow!("{}", work::said(&e)))?;
    git.run_stdin(
        &["checkout-index", "-q", "-f", "-u", "-z", "--stdin"],
        format!("{file}\0").as_bytes(),
    )
    .map(|_| ())
    .map_err(|e| anyhow!("{}", work::said(&e)))
}

/// Fa il commit dell'unione, quando non resta niente da scegliere.
pub fn finish(path: &Path) -> Result<()> {
    let git = merging(path)?;
    if !unmerged(&git)?.is_empty() {
        bail!("{}", tr!("Restano file su cui scegliere cosa tenere."));
    }
    // `strip`: git elenca i file in conflitto nel messaggio, come commento.
    work::commit_with(&git, &["commit", "-q", "--no-edit", "--cleanup=strip"], "")
}

/// Torna a prima dell'unione.
pub fn abort(path: &Path) -> Result<()> {
    let git = merging(path)?;
    git.run(&["merge", "--abort"])
        .map(|_| ())
        .map_err(|e| anyhow!("{}", work::said(&e)))
}
