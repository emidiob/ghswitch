//! Commit, caricamento e scaricamento dall'app grafica.
//!
//! Sono comandi git normali: partono gli hook (identità, controllo dei segreti) e le loro domande si
//! aprono in una finestra. Qui non si riscrive mai la storia (vedi `authors`) e non si forza mai un push.

use crate::discover::{DEFAULT_DEPTH, find_repos};
use crate::git::{Git, GitError};
use crate::hooks::identity_fixed;
use crate::lang::tr;
use crate::remote::parse_github_url;
use anyhow::{Result, anyhow, bail};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Change {
    pub path: String,
    /// `new`, `changed`, `deleted`, `conflict`, `removed` (tolto da git ma ancora sul disco),
    /// `folder` (al posto del file c'è una cartella), `submodule`, o `nested` (cartella che è un altro progetto git: non entra nel commit).
    pub kind: &'static str,
    /// Ha modifiche già preparate con `git add` / non ancora preparate.
    #[serde(skip)]
    staged: bool,
    #[serde(skip)]
    unstaged: bool,
}

#[derive(Serialize, Debug, Clone, Default, PartialEq)]
pub struct Work {
    /// `None` se non si è su un ramo.
    pub branch: Option<String>,
    /// Il ramo è già su GitHub (o su un altro server).
    pub published: bool,
    /// C'è un remote a cui caricare.
    pub remote: bool,
    /// C'è un'unione da finire: restano file in conflitto o manca solo il commit.
    pub merging: bool,
    /// Commit non ancora caricati, e commit del server (all'ultimo controllo) non ancora scaricati.
    pub ahead: usize,
    pub behind: usize,
    pub changes: Vec<Change>,
}

fn quiet(git: &Git) -> Git {
    // Messaggi in inglese: servono a riconoscere gli errori. Mai domande sul terminale.
    git.clone()
        .with_env("LANGUAGE", "C")
        .with_env("LC_MESSAGES", "C")
        .with_env("GIT_TERMINAL_PROMPT", "0")
        .with_env("GIT_EDITOR", "true")
}

/// Legge `git status --porcelain=v2 --branch -z --no-renames`.
fn parse_status(out: &str) -> (Work, bool) {
    let mut w = Work::default();
    let mut has_commits = true;
    let mut gone = HashSet::new();
    for entry in out.split('\0').filter(|e| !e.is_empty()) {
        let (tag, rest) = entry.split_once(' ').unwrap_or((entry, ""));
        match tag {
            "#" => match rest.split_once(' ') {
                Some(("branch.oid", v)) => has_commits = v != "(initial)",
                Some(("branch.head", v)) if v != "(detached)" => w.branch = Some(v.to_string()),
                // Senza `ab` il ramo sul server non c'è (più): va pubblicato.
                Some(("branch.ab", v)) => {
                    w.published = true;
                    for n in v.split(' ') {
                        if let Some(n) = n.strip_prefix('+') {
                            w.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = n.strip_prefix('-') {
                            w.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            },
            // Un file tolto da git ma rimasto sul disco compare due volte: vale la prima, la rimozione.
            "?" if gone.contains(rest) => {}
            "?" => w.changes.push(Change {
                path: rest.to_string(),
                kind: "new",
                staged: false,
                unstaged: true,
            }),
            "1" | "u" => {
                // Campi prima del percorso: 7 per `1`, 9 per `u`.
                let skip = if tag == "1" { 7 } else { 9 };
                let Some(path) = rest.splitn(skip + 1, ' ').nth(skip) else {
                    continue;
                };
                let xy = rest.as_bytes();
                let (x, y) = (xy[0], xy[1]);
                if (x, y) == (b'D', b'.') {
                    gone.insert(path);
                }
                w.changes.push(Change {
                    path: path.to_string(),
                    kind: if tag == "u" {
                        "conflict"
                    } else if y == b'D' || (x == b'D' && y == b'.') {
                        "deleted"
                    } else if rest
                        .split(' ')
                        .nth(1)
                        .is_some_and(|sub| sub.starts_with('S'))
                    {
                        "submodule"
                    } else if x == b'A' || y == b'A' {
                        "new"
                    } else {
                        "changed"
                    },
                    staged: x != b'.',
                    unstaged: y != b'.',
                });
            }
            _ => {}
        }
    }
    (w, has_commits)
}

pub fn status(git: &Git) -> Result<Work> {
    let out = git.run(&[
        "--no-optional-locks",
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--no-renames",
    ])?;
    let (mut w, has_commits) = parse_status(&out);
    w.remote = !git.remotes().is_empty();
    w.merging = in_progress(git, "MERGE_HEAD")?;
    let special = |c: &Change| c.path.ends_with('/') || c.kind == "deleted";
    if w.changes.iter().any(special) {
        let top = git.toplevel()?;
        for c in w.changes.iter_mut() {
            let on_disk = top.join(&c.path);
            if c.path.ends_with('/') && on_disk.join(".git").exists() {
                c.kind = "nested";
            } else if c.staged && c.kind == "deleted" && on_disk.symlink_metadata().is_ok() {
                c.kind = "removed";
            } else if c.kind == "deleted" && on_disk.is_dir() {
                // git non elenca a parte i file della cartella nuova: entrano insieme.
                c.kind = "folder";
            }
        }
    }
    if !w.published && has_commits {
        w.ahead = git
            .run(&["rev-list", "--count", "HEAD", "--not", "--remotes"])?
            .trim()
            .parse()
            .unwrap_or(0);
    }
    Ok(w)
}

fn in_progress(git: &Git, name: &str) -> Result<bool> {
    let p = git.run(&["rev-parse", "--path-format=absolute", "--git-path", name])?;
    Ok(PathBuf::from(p.trim_end_matches(['\n', '\r'])).exists())
}

/// Il repo dalla sua radice: i percorsi di `status` partono da lì.
pub(crate) fn at_top(path: &Path) -> Result<Git> {
    let git = Git::new(path);
    Ok(quiet(&Git::new(git.toplevel()?)))
}

/// Come `at_top`, ma solo se il repo non è a metà di un'operazione.
pub(crate) fn ready(path: &Path) -> Result<Git> {
    let git = at_top(path)?;
    if in_progress(&git, "MERGE_HEAD")? {
        bail!(
            "{}",
            tr!(
                "Nel progetto c'è un'unione da finire: aprilo in Progetti e completala o annullala."
            )
        );
    }
    for name in [
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-merge",
        "rebase-apply",
    ] {
        if in_progress(&git, name)? {
            bail!(
                "{}",
                tr!(
                    "Nel progetto c'è un'unione di modifiche lasciata a metà: finiscila nel programma con cui l'hai iniziata, poi riprova."
                )
            );
        }
    }
    Ok(git)
}

/// Il messaggio di git senza il comando che l'ha prodotto.
pub(crate) fn said(e: &anyhow::Error) -> String {
    match e.downcast_ref::<GitError>() {
        Some(git) if !git.said.is_empty() => git.said.clone(),
        _ => format!("{e:#}"),
    }
}

/// L'indice com'era prima di preparare un commit.
struct SavedIndex {
    path: PathBuf,
    content: Option<Vec<u8>>,
    head: Option<String>,
}

pub(crate) fn head(git: &Git) -> Option<String> {
    git.run(&["rev-parse", "-q", "--verify", "HEAD"]).ok()
}

impl SavedIndex {
    fn new(git: &Git) -> Result<Self> {
        let p = git.run(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
        let path = PathBuf::from(p.trim_end_matches(['\n', '\r']));
        let content = match std::fs::read(&path) {
            Ok(c) => Some(c),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let head = head(git);
        Ok(Self {
            path,
            content,
            head,
        })
    }

    /// Rimette l'indice com'era, a meno che il commit non ci sia comunque stato.
    fn restore(&self, git: &Git) -> Result<()> {
        if head(git) != self.head {
            return Ok(());
        }
        match &self.content {
            Some(c) => {
                let tmp = self.path.with_extension("ghswitch");
                std::fs::write(&tmp, c)?;
                std::fs::rename(&tmp, &self.path)?;
            }
            None if self.path.exists() => std::fs::remove_file(&self.path)?,
            None => {}
        }
        Ok(())
    }
}

fn joined<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<u8> {
    paths.flat_map(|p| p.bytes().chain([0])).collect()
}

/// Un percorso di `a` è una cartella che contiene un percorso di `b` (o il contrario): git non
/// saprebbe prendere uno e lasciare l'altro.
fn overlap(a: &[&Change], b: &[&Change]) -> bool {
    let inside = |a: &[&Change], b: &[&Change]| {
        let set: HashSet<&Path> = a
            .iter()
            .map(|c| Path::new(c.path.trim_end_matches('/')))
            .collect();
        b.iter().any(|c| {
            Path::new(c.path.trim_end_matches('/'))
                .ancestors()
                .any(|p| set.contains(p))
        })
    };
    inside(a, b) || inside(b, a)
}

/// Commit di ciò che è già nell'indice.
pub(crate) fn commit_prepared(git: &Git, message: &str) -> Result<()> {
    commit_with(git, &["commit", "-q", "-F", "-"], message)
}

pub(crate) fn commit_with(git: &Git, args: &[&str], message: &str) -> Result<()> {
    let run = || git.run_stdin(args, message.as_bytes());
    // Il primo tentativo può servire solo a correggere l'email (hook `pre-commit`).
    run()
        .or_else(|e| match format!("{e:#}").contains(identity_fixed()) {
            true => run(),
            false => Err(e),
        })
        .map(|_| ())
        .map_err(|e| anyhow!("{}", tr!("Commit non fatto. {}", said(&e))))
}

/// Commit dei soli `files` (percorsi di `status`). Gli altri restano com'erano, anche quelli già
/// preparati con `git add`. Se il commit non riesce, tutto torna com'era.
pub fn commit(path: &Path, message: &str, files: &[String]) -> Result<()> {
    let message = message.trim();
    if message.is_empty() {
        bail!("{}", tr!("Scrivi due parole su cosa hai cambiato."));
    }
    let git = ready(path)?;
    let now = status(&git)?;
    if now.branch.is_none() {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo e il commit andrebbe perso: premi «Rami…» per crearne o sceglierne uno."
            )
        );
    }
    if now.changes.iter().any(|c| c.kind == "conflict") {
        bail!(
            "{}",
            tr!("Ci sono file in conflitto: sistemali nel tuo editor, poi riprova.")
        );
    }
    let wanted: HashSet<&str> = files.iter().map(String::as_str).collect();
    let (chosen, others): (Vec<&Change>, Vec<&Change>) = now
        .changes
        .iter()
        .partition(|c| wanted.contains(c.path.as_str()));
    if wanted.is_empty() {
        bail!("{}", tr!("Scegli almeno un file."));
    }
    if chosen.len() != wanted.len() {
        bail!(
            "{}",
            tr!("Nel frattempo i file sono cambiati: controlla l'elenco aggiornato e riprova.")
        );
    }
    if let Some(c) = chosen.iter().find(|c| c.kind == "nested") {
        return Err(nested(&c.path));
    }
    if overlap(&chosen, &others) {
        bail!(
            "{}",
            tr!(
                "Un file è diventato una cartella (o il contrario): scegli insieme quello vecchio e quelli nuovi."
            )
        );
    }

    let staged: Vec<&str> = others
        .iter()
        .filter(|c| c.staged)
        .map(|c| c.path.as_str())
        .collect();
    let entries = git.run(&["ls-files", "-s", "-z"])?;
    let saved = SavedIndex::new(&git)?;
    let done = prepare(&git, &chosen, &staged).and_then(|()| commit_prepared(&git, message));
    if let Err(e) = done {
        saved.restore(&git)?;
        return Err(e);
    }
    restage(&git, &entries, &staged).map_err(|e| {
        anyhow!("{}", tr!(
            "Il commit è fatto, ma alcuni file già preparati con «git add» vanno preparati di nuovo. {}",
            said(&e)
        ))
    })
}

fn nested(path: &str) -> anyhow::Error {
    anyhow!(
        "{}",
        tr!(
            "«{}» è un altro progetto, con la sua storia: qui entrerebbe vuoto. Togli la spunta e fai il commit da quel progetto.",
            path.trim_end_matches('/')
        )
    )
}

/// Mette nell'indice esattamente i file scelti.
fn prepare(git: &Git, chosen: &[&Change], staged: &[&str]) -> Result<()> {
    // Percorsi dallo stdin, letterali: niente limiti di lunghezza e niente caratteri speciali.
    let with_paths = |args: &[&str], input: Vec<u8>| -> Result<()> {
        if input.is_empty() {
            return Ok(());
        }
        let mut full = vec!["--literal-pathspecs"];
        full.extend(args);
        full.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
        git.run_stdin(&full, &input)
            .map(|_| ())
            .map_err(|e| anyhow!("{}", said(&e)))
    };
    with_paths(&["reset", "-q"], joined(staged.iter().copied()))?;
    // Una rimozione già preparata è già nell'indice: `add` rimetterebbe il file rimasto sul disco.
    let to_add = chosen
        .iter()
        .filter(|c| !(c.staged && matches!(c.kind, "deleted" | "removed")) || c.unstaged)
        .map(|c| c.path.as_str());
    with_paths(&["add", "-A"], joined(to_add))?;
    // Un progetto dentro una cartella nuova diventerebbe un collegamento vuoto.
    let raw = git.run(&["diff", "--cached", "--raw", "-z", "--no-renames"])?;
    let mut fields = raw.split('\0');
    while let (Some(info), Some(path)) = (fields.next(), fields.next()) {
        let mut modes = info.trim_start_matches(':').split(' ');
        let (old, new) = (modes.next(), modes.next());
        let already = chosen.iter().any(|c| c.staged && c.path == path);
        if new == Some("160000") && old != Some("160000") && !already {
            return Err(nested(path));
        }
    }
    Ok(())
}

/// Rimette i file non scelti esattamente come erano preparati (`entries` è `ls-files -s -z`).
fn restage(git: &Git, entries: &str, staged: &[&str]) -> Result<()> {
    if staged.is_empty() {
        return Ok(());
    }
    let set: HashSet<&str> = staged.iter().copied().collect();
    let kept: Vec<(&str, &str)> = entries
        .split('\0')
        .filter_map(|e| Some((e.split_once('\t')?.1, e)))
        .filter(|(p, _)| set.contains(p))
        .collect();
    let present: HashSet<&str> = kept.iter().map(|(p, _)| *p).collect();
    let removed = joined(staged.iter().copied().filter(|p| !present.contains(p)));
    if !removed.is_empty() {
        git.run_stdin(
            &["update-index", "-z", "--force-remove", "--stdin"],
            &removed,
        )?;
    }
    if !kept.is_empty() {
        git.run_stdin(
            &["update-index", "-z", "--index-info"],
            &joined(kept.iter().map(|(_, e)| *e)),
        )?;
    }
    Ok(())
}

fn config(git: &Git, key: &str) -> Option<String> {
    let out = git.run(&["config", "--get", key]).ok()?;
    Some(out.trim_end_matches(['\n', '\r']).to_string()).filter(|v| !v.is_empty())
}

/// Il ramo attuale e il suo collegamento con il server.
struct Link {
    branch: String,
    /// `branch.<ramo>.remote`, se è un remote che esiste.
    remote: Option<String>,
    /// Il ramo sul server da cui scarica.
    upstream: Option<String>,
    /// Il remote da usare quando non ce n'è uno indicato: `origin`, o quello di GitHub.
    fallback: String,
}

/// Il server del progetto: `origin`, o quello di GitHub.
pub(crate) fn main_remote(git: &Git) -> Option<String> {
    let remotes = git.remotes();
    remotes
        .iter()
        .find(|(n, _)| n == "origin")
        .or_else(|| remotes.iter().find(|(_, u)| parse_github_url(u).is_some()))
        .or_else(|| remotes.first())
        .map(|(n, _)| n.clone())
}

fn link(git: &Git, work: &Work) -> Result<Link> {
    let Some(branch) = work.branch.clone() else {
        bail!(
            "{}",
            tr!(
                "Il progetto non è su un ramo: aprilo e premi «Rami…» per crearne o sceglierne uno."
            )
        );
    };
    let remotes = git.remotes();
    let fallback = main_remote(git).ok_or_else(|| {
        anyhow!(
            "{}",
            tr!("Il progetto non è ancora collegato a GitHub: premi «Metti su GitHub».")
        )
    })?;
    let remote = config(git, &format!("branch.{branch}.remote"))
        .filter(|r| remotes.iter().any(|(n, _)| n == r));
    let upstream = config(git, &format!("branch.{branch}.merge"))
        .and_then(|m| m.strip_prefix("refs/heads/").map(String::from));
    Ok(Link {
        branch,
        remote,
        upstream,
        fallback,
    })
}

pub(crate) fn explain(e: &anyhow::Error) -> anyhow::Error {
    // L'ultima riga di git non aggiunge niente a ciò che ha già detto l'hook.
    let text = said(e);
    let text = match text.rsplit_once("\nerror: failed to push some refs") {
        Some((said, _)) if !said.trim().is_empty() => said.trim().to_string(),
        _ => text,
    };
    let has = |s: &str| text.contains(s);
    if has("(fetch first)") || has("(non-fast-forward)") {
        anyhow!(
            "{}",
            tr!(
                "Su GitHub ci sono modifiche che qui non hai ancora: premi «Pull», poi di nuovo «Push»."
            )
        )
    } else if has("Repository not found") {
        anyhow!(
            "{}",
            tr!(
                "Il repo non esiste su GitHub, o l'account di questo progetto non lo vede. Cambia account, oppure usa «Cambia proprietario» per crearlo."
            )
        )
    } else if has("Could not resolve host") || has("Failed to connect") {
        anyhow!(
            "{}",
            tr!("Non riesco a raggiungere GitHub: controlla la connessione.")
        )
    } else {
        anyhow!("{text}")
    }
}

/// Carica i commit del ramo attuale, sul ramo dello stesso nome: un ramo nato da `origin/main` non
/// deve finire dentro `main`.
///
/// Se durante il controllo si sceglie di togliere dei file, i commit vengono rifatti e git si ferma
/// (stava caricando quelli vecchi): qui si riparte da soli con quelli nuovi, e si restituisce ciò che
/// il controllo ha da dire (file tolti, come tornare indietro).
pub fn push(path: &Path) -> Result<Option<String>> {
    let git = ready(path)?;
    let work = status(&git)?;
    let l = link(&git, &work)?;
    let remote = config(&git, &format!("branch.{}.pushRemote", l.branch))
        .or_else(|| config(&git, "remote.pushDefault"))
        .or_else(|| l.remote.clone())
        .unwrap_or_else(|| l.fallback.clone());
    let same_remote = l.remote.as_ref().is_none_or(|r| *r == remote);
    let by_choice = matches!(
        config(&git, "push.default").as_deref(),
        Some("upstream" | "tracking")
    );
    let to = match &l.upstream {
        Some(up) if by_choice && same_remote => up,
        _ => &l.branch,
    };
    let refspec = format!("refs/heads/{}:refs/heads/{to}", l.branch);
    let mut args = vec!["push", "-q"];
    // Con due server diversi il ramo continua a scaricare da quello di prima.
    if same_remote {
        args.push("-u");
    }
    args.extend(["--", &remote, &refspec]);
    let head = || git.run(&["rev-parse", "HEAD"]).unwrap_or_default();
    let before = head();
    let Err(e) = git.run(&args) else {
        return Ok(None);
    };
    let first = explain(&e);
    if head() == before {
        return Err(first);
    }
    // La prima riga dice di rilanciare il push: lo si fa subito.
    let first = first.to_string();
    let notes = first.split_once('\n').map_or("", |(_, rest)| rest).trim();
    match git.run(&args) {
        Ok(_) => Ok(Some(notes.to_string())),
        Err(e) => Err(anyhow!("{}\n\n{notes}", explain(&e))),
    }
}

/// I file che le modifiche in arrivo scriverebbero sopra un file del disco che git non segue (per
/// esempio un `.env` ignorato): git li sostituirebbe senza dirlo.
pub(crate) fn overwritten(git: &Git, incoming: &str) -> Result<Option<String>> {
    let top = git.toplevel()?;
    let tracked = git.run(&["ls-files", "-z"])?;
    let tracked: HashSet<String> = tracked.split('\0').map(str::to_lowercase).collect();
    Ok(incoming
        .split('\0')
        .filter(|p| !p.is_empty())
        .find_map(|p| {
            Path::new(p)
                .ancestors()
                .filter(|a| !a.as_os_str().is_empty())
                .find(|a| {
                    let exact = *a == Path::new(p);
                    top.join(a)
                        .symlink_metadata()
                        .is_ok_and(|m| exact || !m.is_dir())
                        && !tracked.contains(&a.to_string_lossy().to_lowercase())
                })
                .map(|a| a.to_string_lossy().into_owned())
        }))
}

/// Scarica le modifiche dal server e le unisce. Se toccano le stesse righe l'errore è un `Conflict`:
/// rimette tutto com'era o, con `keep`, lascia l'unione aperta per scegliere cosa tenere (vedi
/// `conflicts`). Restituisce quanti commit sono arrivati.
pub fn pull(path: &Path, keep: bool) -> Result<usize> {
    let git = ready(path)?;
    let l = link(&git, &status(&git)?)?;
    let remote = l.remote.as_ref().unwrap_or(&l.fallback);
    git.run(&["fetch", "-q", "--", remote])
        .map_err(|e| explain(&e))?;
    let work = status(&git)?;
    // Un progetto appena collegato non ha ancora un ramo sul server, ma il server può avere già dei file.
    let theirs = if work.published {
        "@{upstream}".to_string()
    } else {
        format!("refs/remotes/{remote}/{}", l.branch)
    };
    let Ok(theirs) = git.run(&[
        "rev-parse",
        "-q",
        "--verify",
        &format!("{theirs}^{{commit}}"),
    ]) else {
        return Ok(0);
    };
    let theirs = theirs.trim();
    if head(&git).is_none() {
        bail!(
            "{}",
            tr!("Fai prima un commit di quello che c'è qui, poi riprova.")
        );
    }
    join(&git, path, &work, theirs, From::Server, keep)
}

/// Un'unione che cambia le stesse righe da due parti: si può rifare lasciando scegliere cosa tenere.
#[derive(Debug)]
pub struct Conflict {
    pub text: String,
    pub files: usize,
}

impl std::error::Error for Conflict {}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// Da dove arrivano i commit da unire: cambiano solo le frasi.
#[derive(Clone, Copy)]
pub(crate) enum From<'a> {
    Server,
    Branch(&'a str),
}

/// Un'unione si può annullare senza perdere niente solo se non ci sono modifiche in sospeso.
pub(crate) fn saved(work: &Work) -> Result<()> {
    if work
        .changes
        .iter()
        .any(|c| c.staged || !matches!(c.kind, "new" | "nested"))
    {
        bail!(
            "{}",
            tr!("Hai modifiche non ancora salvate in un commit: fai prima il commit, poi riprova.")
        );
    }
    Ok(())
}

/// Unisce `theirs` (un commit) nel ramo attuale; `keep` come in `pull`.
/// Restituisce quanti commit sono arrivati.
pub(crate) fn join(
    git: &Git,
    path: &Path,
    work: &Work,
    theirs: &str,
    from: From,
    keep: bool,
) -> Result<usize> {
    let count = |range: String| -> Result<usize> {
        Ok(git.run(&["rev-list", "--count", &range])?.trim().parse()?)
    };
    let behind = count(format!("HEAD..{theirs}"))?;
    let ahead = count(format!("{theirs}..HEAD"))?;
    if behind == 0 {
        return Ok(0);
    }
    let related = git.run(&["merge-base", "HEAD", theirs]).is_ok();
    let incoming = if related {
        let range = format!("HEAD...{theirs}");
        git.run(&[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--diff-filter=d",
            &range,
        ])?
    } else {
        git.run(&["ls-tree", "-r", "--name-only", "-z", theirs])?
    };
    if let Some(file) = overwritten(git, &incoming)? {
        bail!(
            "{}",
            match from {
                From::Server => tr!(
                    "Da GitHub arriva «{file}», ma qui ce n'è già uno che non è nel progetto e andrebbe perso. Rinominalo o spostalo, poi riprova."
                ),
                From::Branch(name) => tr!(
                    "Nel ramo «{name}» c'è «{file}», ma qui ce n'è già uno che non è nel progetto e andrebbe perso. Rinominalo o spostalo, poi riprova."
                ),
            }
        );
    }
    // Senza autostash: con quello un conflitto passerebbe per un successo.
    let merge = |args: &[&str]| {
        let mut full = vec!["-c", "merge.autostash=false", "merge", "-q"];
        full.extend(args);
        full.push(theirs);
        // Il primo tentativo può servire solo a correggere l'email (hook `pre-merge-commit`).
        git.run(&full).or_else(|e| {
            if !format!("{e:#}").contains(identity_fixed()) {
                return Err(e);
            }
            if ready(path).is_err() {
                git.run(&["merge", "--abort"])?;
            }
            git.run(&full)
        })
    };
    if ahead == 0 {
        return match merge(&["--ff-only"]) {
            Ok(_) => Ok(behind),
            Err(e) if format!("{e:#}").contains("would be overwritten") => bail!(
                "{}",
                match from {
                    From::Server => tr!(
                        "Le modifiche su GitHub toccano file che hai cambiato anche tu: fai prima il commit dei tuoi, poi riprova."
                    ),
                    From::Branch(name) => tr!(
                        "Hai modifiche in file che nel ramo «{name}» sono diversi: fai prima il commit, poi riprova."
                    ),
                }
            ),
            Err(e) => bail!("{}", said(&e)),
        };
    }
    // Unione vera: solo senza modifiche in sospeso, così annullarla riporta esattamente a prima.
    saved(work)?;
    let title = match (from, &work.branch) {
        (From::Branch(name), Some(into)) => format!("Merge branch '{name}' into {into}"),
        _ => String::new(),
    };
    let mut args = vec!["--no-edit"];
    if !title.is_empty() {
        args.extend(["-m", &title]);
    }
    if !related {
        args.push("--allow-unrelated-histories");
    }
    if let Err(e) = merge(&args) {
        let changes = status(git)?.changes;
        let files = changes.iter().filter(|c| c.kind == "conflict").count();
        if ready(path).is_err() && !(keep && files > 0) {
            git.run(&["merge", "--abort"])?;
        }
        if files > 0 {
            let text = match from {
                From::Server => tr!(
                    "Qui e su GitHub sono cambiate le stesse righe. Per ora non è cambiato niente: scegli tu cosa tenere."
                ),
                From::Branch(name) => tr!(
                    "Il ramo attuale e «{name}» cambiano le stesse righe. Per ora non è cambiato niente: scegli tu cosa tenere."
                ),
            };
            return Err(Conflict { text, files }.into());
        }
        bail!("{}", said(&e));
    }
    Ok(behind)
}

/// Fa diventare progetto git una cartella che non lo è ancora. Non aggiunge e non carica niente.
pub fn init(path: &Path) -> Result<()> {
    if !path.is_dir() {
        bail!("{}", tr!("Non trovo la cartella {}.", path.display()));
    }
    let same = |other: Option<PathBuf>| other.is_some_and(|o| crate::hooks::same_path(&o, path));
    if path.parent().is_none() || same(dirs::home_dir()) {
        bail!(
            "{}",
            tr!("Scegli la cartella di un solo progetto, non tutto il computer.")
        );
    }
    if let Ok(top) = Git::new(path).toplevel() {
        if crate::hooks::same_path(&top, path) {
            return Ok(());
        }
        bail!(
            "{}",
            tr!(
                "Questa cartella fa già parte del progetto {}.",
                top.display()
            )
        );
    }
    let inside = find_repos(path, DEFAULT_DEPTH);
    if let Some(first) = inside.first() {
        bail!(
            "{}",
            tr!(
                "In questa cartella ci sono già altri progetti (per esempio {}). Scegli la cartella di un solo progetto.",
                first.display()
            )
        );
    }
    Git::new(path)
        .run(&["init", "-q", "-b", "main"])
        .map(|_| ())
        .map_err(|e| anyhow!("{}", said(&e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_branch_counts_and_odd_names() {
        let (w, commits) = parse_status(
            "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
             1 .M N... 100644 100644 100644 a a a con spazio.txt\0\
             1 A. N... 000000 100644 100644 a b nuovo\nstrano\0\
             1 .D N... 100644 100644 000000 a a via\0\
             u UU N... 100644 100644 100644 100644 a b c rotto qui\0? cartella/\0",
        );
        assert!(commits && w.published);
        assert_eq!((w.ahead, w.behind), (2, 1));
        assert_eq!(w.branch.as_deref(), Some("main"));
        let got: Vec<_> = w
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.kind, c.staged))
            .collect();
        assert_eq!(
            got,
            [
                ("a con spazio.txt", "changed", false),
                ("nuovo\nstrano", "new", true),
                ("via", "deleted", false),
                ("rotto qui", "conflict", true),
                ("cartella/", "new", false),
            ]
        );
        let (w, commits) = parse_status("# branch.oid (initial)\0# branch.head (detached)\0");
        assert!(!commits && !w.published && w.branch.is_none());
    }
}
