//! Le decisioni dell'utente sui risultati della scansione, al commit, al push e con `ghswitch scan`:
//! pubblica comunque, togli da git (resta sul disco), annulla, ricontrolla.
//!
//! Cosa tocca: l'indice (`git rm --cached`, `git add`), `.gitignore` nella radice del working tree, i
//! «sì» dell'utente (`policy`) e, solo al push e solo dopo una risposta esplicita, i commit locali non ancora
//! caricati. Un commit raggiungibile da un ref remoto non viene mai riscritto.
//!
//! I percorsi arrivano sempre dall'output `-z` di git (via `source`), e verso git vanno con
//! `--literal-pathspecs`: un nome con `*`, `?`, `[` o `:` indica quel file e nessun altro.

use super::source::{self, PushRef, Target, commit_exists, is_zero};
use super::{Finding, Kind, history};
use super::{describe, escape, render};
use crate::activity::Entry;
use crate::actor;
use crate::git::Git;
use crate::lang::{tr, ts};
use crate::policy::Policy;
use crate::prompt::Prompter;
use anyhow::{Context, Result};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// La risposta per un file (o per tutti i file di una cartella).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Publish,
    Untrack,
    Cancel,
    Recheck,
}

/// Le voci della domanda, in quest'ordine. Per i file da controllare (`ReviewFile`) in testa c'è
/// anche `Apri`.
fn decisions() -> [(Decision, &'static str); 4] {
    [
        (Decision::Publish, ts!("Pubblica comunque")),
        (Decision::Untrack, ts!("No: togli da git (resta sul disco)")),
        (Decision::Cancel, ts!("Annulla, lo correggo io")),
        (Decision::Recheck, ts!("Ricontrolla")),
    ]
}
fn open_label() -> &'static str {
    ts!("Apri")
}

/// Dove avviene il controllo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// `pre-commit`: l'indice.
    Commit,
    /// `pre-push`: i commit da caricare (righe dello stdin dell'hook).
    Push(Vec<PushRef>),
    /// `ghswitch scan`.
    Manual,
}

/// Come prosegue l'operazione.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    /// Fermare l'operazione con questo messaggio.
    Abort(String),
    /// Fermare l'operazione: l'utente deve rilanciarla (oggi non serve: al commit git usa l'indice
    /// aggiornato dall'hook).
    Rerun(String),
}

/// `GHSWITCH_SKIP_SCAN=1`: salta il controllo al commit e al push, per una volta.
pub const SKIP_VAR: &str = "GHSWITCH_SKIP_SCAN";
pub(crate) fn cancelled() -> &'static str {
    ts!("Operazione annullata: correggi il file e riprova.")
}
fn nothing_left() -> &'static str {
    ts!("Non resta niente da committare: i file segnalati sono stati tolti da git.")
}

/// Il controllo con le domande, sul bersaglio naturale di `stage`: l'indice al commit, i commit da
/// caricare al push, indice e commit non caricati per `ghswitch scan`.
pub fn review(git: &Git, stage: Stage, prompter: &dyn Prompter) -> Result<Outcome> {
    let targets = match &stage {
        Stage::Commit => vec![Target::Staged],
        Stage::Push(refs) => vec![Target::Push(refs.clone())],
        Stage::Manual => vec![Target::Staged, Target::Unpushed],
    };
    review_targets(git, &stage, &targets, prompter)
}

/// Come `review`, con bersagli scelti da chi chiama (`ghswitch scan --all`).
pub fn review_targets(
    git: &Git,
    stage: &Stage,
    targets: &[Target],
    prompter: &dyn Prompter,
) -> Result<Outcome> {
    if stage != &Stage::Manual && std::env::var(SKIP_VAR).is_ok_and(|v| v.trim() == "1") {
        let text = match actor::agent() {
            None => {
                tr!("ghswitch: {SKIP_VAR}=1, controllo di segreti e file saltato per questa volta.")
            }
            Some(_) => {
                tr!("ghswitch: {SKIP_VAR} non vale per un'AI, il controllo si fa lo stesso.")
            }
        };
        eprintln!("{text}");
        // Saltare il controllo è una scelta di una persona.
        if actor::agent().is_none() {
            return Ok(Outcome::Continue);
        }
    }
    // I percorsi della scansione sono relativi alla radice: anche git lavora da lì. Un repo senza
    // working tree (bare, es. un mirror) non ha dove tenere `.gitignore`.
    if stage != &Stage::Manual && git.run(&["rev-parse", "--is-bare-repository"])?.trim() == "true"
    {
        eprintln!(
            "{}",
            tr!("ghswitch: repo senza working tree, controllo dei segreti saltato.")
        );
        return Ok(Outcome::Continue);
    }
    let top = git.toplevel()?;
    let mut git = git.clone();
    git.dir = top.clone();
    Review {
        git: &git,
        top: &top,
        stage,
        prompter,
        open: &open_in_default_app,
        published: Cell::new(false),
    }
    .run(targets)
}

/// I risultati di un file.
struct FileFindings {
    path: String,
    findings: Vec<Finding>,
}

impl FileFindings {
    fn has_review(&self) -> bool {
        self.findings
            .iter()
            .any(|f| matches!(f.kind, Kind::ReviewFile | Kind::RuleAsk))
    }

    /// Le regole dell'utente dicono di no: pubblicarlo non è tra le risposte.
    fn is_banned(&self) -> bool {
        self.findings.iter().any(|f| f.kind == Kind::RuleNever)
    }

    /// Può contenere un segreto: va deciso a parte da documenti e file per le AI.
    fn is_secret(&self) -> bool {
        self.findings
            .iter()
            .any(|f| matches!(f.kind, Kind::Secret(_) | Kind::SuspiciousFile))
    }

    /// Solo "contenuto non controllato" (icone, font, file enormi…): non c'è niente su cui decidere,
    /// quindi non si chiede.
    fn only_skipped(&self) -> bool {
        self.findings
            .iter()
            .all(|f| matches!(f.kind, Kind::SkippedBinary | Kind::SkippedLarge))
    }
}

fn group_by_file(findings: &[Finding]) -> Vec<FileFindings> {
    let mut map: BTreeMap<&str, Vec<Finding>> = BTreeMap::new();
    for f in findings {
        map.entry(f.path.as_str()).or_default().push(f.clone());
    }
    map.into_iter()
        .map(|(path, mut findings)| {
            findings.sort_by_key(|f| f.line);
            FileFindings {
                path: path.to_string(),
                findings,
            }
        })
        .collect()
}

/// Oltre questo numero la domanda per tutti elenca solo i primi file.
const LISTED: usize = 30;

/// Le voci della domanda per più file insieme.
fn together() -> [(Option<Decision>, &'static str); 4] {
    [
        (Some(Decision::Publish), ts!("Pubblica tutti")),
        (
            Some(Decision::Untrack),
            ts!("No: togli tutti da git (restano sul disco)"),
        ),
        (None, ts!("Decido uno per uno")),
        (Some(Decision::Cancel), ts!("Annulla")),
    ]
}

struct Review<'a> {
    git: &'a Git,
    top: &'a Path,
    stage: &'a Stage,
    prompter: &'a dyn Prompter,
    open: &'a dyn Fn(&Path) -> Result<()>,
    /// Dei «sì» già salvati in questa esecuzione (per dire il vero quando ci si ferma).
    published: Cell<bool>,
}

impl Review<'_> {
    fn run(&self, targets: &[Target]) -> Result<Outcome> {
        // File con risposta "no": al push restano nei commit fino alla riscrittura, quindi
        // una nuova scansione li troverebbe ancora.
        let mut untracked: BTreeSet<String> = BTreeSet::new();
        let mut first = true;
        loop {
            let findings: Vec<Finding> = source::scan_targets(self.git, targets)?
                .into_iter()
                .filter(|f| !untracked.contains(&f.path))
                .collect();
            if findings.is_empty() {
                if first && self.stage == &Stage::Manual {
                    println!("{}", tr!("Nessun problema trovato."));
                }
                break;
            }
            first = false;
            if self.stage == &Stage::Manual {
                print!("{}", render(&findings));
            }
            let mut files = group_by_file(&findings);
            files.retain(|f| !f.only_skipped());
            if files.is_empty() {
                break;
            }
            let Some(decisions) = self.ask_all(&files)? else {
                self.note("no_answer", files.iter().map(|f| f.path.clone()).collect());
                return Ok(Outcome::Abort(self.no_answer(&findings)));
            };
            // Annulla: niente di questo giro viene applicato.
            if decisions.iter().any(|(_, d)| *d == Decision::Cancel) {
                self.note("refused", files.iter().map(|f| f.path.clone()).collect());
                return Ok(Outcome::Abort(cancelled().to_string()));
            }
            let with = |wanted: Decision| -> Vec<String> {
                decisions
                    .iter()
                    .filter(|(_, d)| *d == wanted)
                    .map(|(p, _)| p.clone())
                    .collect()
            };
            self.publish(&files, &with(Decision::Publish))?;
            self.note("ok", with(Decision::Publish));
            let to_untrack = with(Decision::Untrack);
            self.note("removed", to_untrack.clone());
            if !to_untrack.is_empty() && !matches!(self.stage, Stage::Push(_)) {
                self.untrack_in_index(&to_untrack)?;
            }
            untracked.extend(to_untrack);
            let recheck = with(Decision::Recheck);
            if recheck.is_empty() {
                break;
            }
            // Al push i commit sono già fissati: si riscansiona lo stesso bersaglio.
            if !matches!(self.stage, Stage::Push(_)) {
                match self.confirm_readd(&recheck)? {
                    None => return Ok(Outcome::Abort(self.no_answer(&findings))),
                    Some(true) => self.readd(&recheck)?,
                    Some(false) => {}
                }
            }
        }
        if untracked.is_empty() {
            return Ok(Outcome::Continue);
        }
        match self.stage {
            Stage::Push(refs) => self.rewrite_push(refs, &untracked),
            // Un commit senza più nulla dentro non serve (e git lo farebbe vuoto, es. con `--amend`).
            Stage::Commit if self.git.run(&["diff", "--cached", "--quiet"]).is_ok() => {
                Ok(Outcome::Abort(nothing_left().to_string()))
            }
            _ => Ok(Outcome::Continue),
        }
    }

    // ------------------------------------------------------------ domande

    fn header(&self) -> &'static str {
        match self.stage {
            Stage::Commit => ts!("ghswitch · controllo prima del commit"),
            Stage::Push(_) => ts!("ghswitch · controllo prima del push"),
            Stage::Manual => "ghswitch scan",
        }
    }

    fn file_block(f: &FileFindings) -> String {
        let mut out = escape(&f.path);
        for finding in &f.findings {
            out.push_str("\n  ");
            out.push_str(&describe(finding));
        }
        out
    }

    /// Nel registro: cosa ha risposto l'utente.
    fn note(&self, outcome: &str, files: Vec<String>) {
        let about = match self.stage {
            Stage::Commit => "commit",
            Stage::Push(_) => "push",
            Stage::Manual => return,
        };
        if !files.is_empty() {
            Entry::new(self.git, "answer", outcome)
                .about(about)
                .files(&files)
                .save();
        }
    }

    /// Una risposta per file; `None` se una domanda resta senza risposta. Si ferma al primo "annulla".
    /// Al massimo tre domande (i file vietati dalle regole, i possibili segreti, gli altri), a meno
    /// che l'utente non voglia decidere uno per uno.
    fn ask_all(&self, files: &[FileFindings]) -> Result<Option<Vec<(String, Decision)>>> {
        let (banned, rest): (Vec<&FileFindings>, Vec<&FileFindings>) =
            files.iter().partition(|f| f.is_banned());
        let (secrets, others): (Vec<&FileFindings>, Vec<&FileFindings>) =
            rest.into_iter().partition(|f| f.is_secret());
        let mut out = Vec::new();
        for (group, what, banned) in [
            (
                banned,
                ts!("file che per le tue regole non vanno pubblicati"),
                true,
            ),
            (secrets, ts!("file con possibili segreti"), false),
            (others, ts!("file che forse non vuoi pubblicare"), false),
        ] {
            let skip = usize::from(banned); // «Pubblica» è la prima voce
            let question = match (banned, group.len() >= 2) {
                (true, _) => ts!("Cosa ne faccio?"),
                (false, true) => ts!("Pubblicarli comunque?"),
                (false, false) => ts!("Pubblicare comunque?"),
            };
            if group.len() >= 2 {
                let mut blocks: Vec<String> = group
                    .iter()
                    .take(LISTED)
                    .map(|f| Self::file_block(f))
                    .collect();
                if group.len() > LISTED {
                    blocks.push(tr!("e altri {}", group.len() - LISTED));
                }
                let title = tr!(
                    "{}\n{} {what}\n{}\n\n{question}",
                    self.header(),
                    group.len(),
                    blocks.join("\n")
                );
                let items: Vec<String> = together()[skip..]
                    .iter()
                    .map(|(_, label)| label.to_string())
                    .collect();
                let Some(i) = self.prompter.choose(&title, &items)? else {
                    return Ok(None);
                };
                if let Some(d) = together()[i + skip].0 {
                    out.extend(group.iter().map(|f| (f.path.clone(), d)));
                    if d == Decision::Cancel {
                        return Ok(Some(out));
                    }
                    continue;
                }
            }
            for f in group {
                let title = format!("{}\n{}\n\n{question}", self.header(), Self::file_block(f));
                let target = self.top.join(&f.path);
                let open = (banned || f.has_review()).then_some(target.as_path());
                let Some(d) = self.ask(&title, open, skip)? else {
                    return Ok(None);
                };
                out.push((f.path.clone(), d));
                if d == Decision::Cancel {
                    return Ok(Some(out));
                }
            }
        }
        Ok(Some(out))
    }

    /// `skip`: quante voci togliere dalla testa di `decisions`.
    fn ask(
        &self,
        title: &str,
        open_target: Option<&Path>,
        skip: usize,
    ) -> Result<Option<Decision>> {
        let open = open_target.map(|target| {
            move || {
                if let Err(e) = (self.open)(target) {
                    eprintln!(
                        "{}",
                        tr!(
                            "ghswitch: non riesco ad aprire {}: {e:#}",
                            escape(&target.to_string_lossy())
                        )
                    );
                }
            }
        });
        let open = open.as_ref().map(|f| f as &dyn Fn());
        ask_decision(self.prompter, title, open, &decisions()[skip..])
    }

    fn confirm_readd(&self, paths: &[String]) -> Result<Option<bool>> {
        let list: Vec<String> = paths.iter().map(|p| format!("  {}", escape(p))).collect();
        let question = tr!(
            "Rimetto nell'indice la versione attuale sul disco prima di ricontrollare?\n{}",
            list.join("\n")
        );
        self.prompter.confirm(&question, true)
    }

    /// Il messaggio quando una domanda resta senza risposta (nessun modo di chiedere, o finestra chiusa).
    fn no_answer(&self, findings: &[Finding]) -> String {
        let op = match self.stage {
            Stage::Commit => "commit",
            Stage::Push(_) => "push",
            Stage::Manual => return ts!("Nessuna risposta: mi fermo qui.").to_string(),
        };
        let how = crate::paths::advice(
            tr!("Per decidere file per file rifai il {op} e rispondi alle domande."),
            ts!(
                "Per decidere file per file: `ghswitch scan` nella cartella del progetto, da un terminale."
            ),
        );
        tr!(
            "ghswitch: possibili segreti o file da controllare, e nessuna risposta su cosa farne:\n\n{}\n\
             {how}\n\
             Per passare comunque, una volta sola: GHSWITCH_SKIP_SCAN=1 git {op} …",
            render(findings).trim_end()
        )
    }

    // ------------------------------------------------------------ azioni

    /// Pubblica: segreti ricordati per impronta, gli altri file per percorso e versione.
    fn publish(&self, files: &[FileFindings], paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        Policy::change(|all| {
            let project = all.of_mut(self.git)?;
            for f in files.iter().filter(|f| paths.contains(&f.path)) {
                for finding in &f.findings {
                    match (&finding.fingerprint, &finding.version) {
                        (Some(secret), _) => project.approve_secret(secret),
                        (None, Some(version)) => project.approve_file(&finding.path, version),
                        (None, None) => {}
                    }
                }
            }
            Ok(())
        })?;
        self.published.set(true);
        eprintln!(
            "{}",
            tr!("ghswitch: approvati. Te li richiederò solo se cambiano.")
        );
        Ok(())
    }

    /// Togli da git al commit e con `ghswitch scan`: fuori dall'indice, dentro `.gitignore`.
    fn untrack_in_index(&self, paths: &[String]) -> Result<()> {
        self.index_update(&["rm", "--cached", "-q", "--ignore-unmatch"], paths)?;
        let not_saved = add_to_gitignore(self.top, paths)?;
        let list: Vec<String> = paths.iter().map(|p| escape(p)).collect();
        eprintln!(
            "{}",
            tr!(
                "ghswitch: tolti da git (restano sul disco): {}",
                list.join(", ")
            )
        );
        let when = match self.stage {
            Stage::Commit => ts!("non fa parte di questo commit, aggiungilo al prossimo"),
            _ => ts!("aggiungilo al prossimo commit, che toglierà anche i file dal repo"),
        };
        eprintln!(
            "{}",
            tr!("ghswitch: .gitignore aggiornato solo sul disco: {when}.")
        );
        // Un ref remoto raggiunge un commit che tocca il file: una sua versione è già su GitHub.
        for p in paths {
            let published = self
                .git
                .run(&[
                    "--literal-pathspecs",
                    "rev-list",
                    "-1",
                    "--remotes",
                    "--",
                    p,
                ])
                .is_ok_and(|out| !out.trim().is_empty());
            if published {
                eprintln!("ghswitch: {}", earlier_version_published(p));
            }
        }
        if self.stage == &Stage::Manual {
            eprintln!(
                "{}",
                tr!(
                    "ghswitch: se un file è già in un commit non ancora caricato, al push ti chiederò di nuovo \
                 e potrò rifare quei commit senza il file."
                )
            );
        }
        for p in not_saved {
            eprintln!(
                "{}",
                tr!("ghswitch: il nome {p} non si può scrivere in .gitignore: aggiungilo a mano.")
            );
        }
        Ok(())
    }

    /// Ricontrolla: rimette nell'indice i file che esistono sul disco (un file cancellato resta com'è
    /// nell'indice e viene richiesto).
    fn readd(&self, paths: &[String]) -> Result<()> {
        let present: Vec<String> = paths
            .iter()
            .filter(|p| self.top.join(p).exists())
            .cloned()
            .collect();
        if present.is_empty() {
            return Ok(());
        }
        self.index_update(&["add"], &present)
    }

    /// `git --literal-pathspecs <cmd> -- <paths>` sull'indice in uso. Con `git commit <percorsi>`
    /// l'hook vede un indice temporaneo: la stessa modifica va anche all'indice vero, altrimenti il
    /// file rientra al commit successivo.
    fn index_update(&self, cmd: &[&str], paths: &[String]) -> Result<()> {
        let mut args = vec!["--literal-pathspecs"];
        args.extend_from_slice(cmd);
        args.push("--");
        args.extend(paths.iter().map(String::as_str));
        self.git.run(&args)?;
        if let Some(real) = real_index_during_commit_with_paths(self.git)? {
            self.git
                .clone()
                .with_env("GIT_INDEX_FILE", real)
                .run(&args)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ riscrittura al push

    fn rewrite_push(&self, refs: &[PushRef], paths: &BTreeSet<String>) -> Result<Outcome> {
        let paths: Vec<String> = paths.iter().cloned().collect();
        let list: Vec<String> = paths.iter().map(|p| format!("  {}", escape(p))).collect();
        let list = list.join("\n");
        let unchanged = if self.published.get() {
            ts!(
                "Non ho toccato commit, indice né .gitignore (ho solo ricordato i file che hai approvato)."
            )
        } else {
            ts!("Non ho cambiato niente.")
        };
        let manual = |why: &str| {
            Outcome::Abort(tr!(
                "{why}\n{unchanged} Per togliere a mano questi file dai commit non ancora caricati:\n{list}\n\
                 1. git rm --cached -- <file>, e aggiungi il file a .gitignore;\n\
                 2. rifai i commit locali senza il file (es. git rebase -i sul commit già pubblicato);\n\
                 3. rilancia il push."
            ))
        };
        let head = self
            .git
            .run(&["rev-parse", "--verify", "HEAD"])?
            .trim()
            .to_string();
        if refs.len() != 1 || refs[0].local_sha != head {
            return Ok(manual(ts!(
                "Il push non riguarda solo il commit attuale (HEAD), quindi non posso rifarlo da solo."
            )));
        }
        let git_dir = PathBuf::from(
            self.git
                .run(&["rev-parse", "--absolute-git-dir"])?
                .trim_end_matches(['\n', '\r']),
        );
        let busy = [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
        ];
        if busy.iter().any(|name| git_dir.join(name).exists()) {
            return Ok(manual(ts!(
                "C'è un merge, un rebase o un cherry-pick in corso: finiscilo o annullalo prima."
            )));
        }
        if self.git.run(&["diff", "--cached", "--quiet"]).is_err() {
            return Ok(manual(ts!(
                "Ci sono modifiche preparate per il commit (git add): fanne il commit o mettile da parte \
                 (git stash) e rilancia il push."
            )));
        }

        // Solo i commit che nessun ref remoto raggiunge.
        let remote = &refs[0].remote_sha;
        let mut range = vec!["HEAD", "--not", "--remotes"];
        if !is_zero(remote) && commit_exists(self.git, remote) {
            range.push(remote);
        }
        range.push("--");
        let commits = lines(&self.git.run(&[&["rev-list"][..], &range].concat())?);
        if commits.is_empty() {
            return Ok(manual(ts!(
                "Questi file sono in commit già pubblicati: quelli non li riscrivo."
            )));
        }
        // Una fila semplice sopra un commit già pubblicato si riunisce in uno solo; con unioni in mezzo,
        // o se manca un punto di partenza, i commit si rifanno uno per uno.
        let merges = lines(
            &self
                .git
                .run(&[&["rev-list", "--merges"][..], &range].concat())?,
        );
        let oldest = commits.last().expect("non vuoto");
        let base = self
            .git
            .run(&["rev-parse", "--verify", "--quiet", &format!("{oldest}^")])
            .ok()
            .map(|b| b.trim().to_string())
            .filter(|_| merges.is_empty());
        let base = match base {
            Some(b) => {
                let n = self
                    .git
                    .run(&["rev-list", "--count", &format!("{b}..HEAD")])?;
                (n.trim().parse() == Ok(commits.len())).then_some(b)
            }
            None => None,
        };

        // Ogni commit del push che tocca questi file deve essere tra quelli riscrivibili: se il file è
        // entrato con un commit che un altro ref remoto già raggiunge, è già su GitHub.
        let mut pushed_range = vec![
            "--literal-pathspecs",
            "rev-list",
            "--full-history",
            "HEAD",
            "--not",
        ];
        if !is_zero(remote) && commit_exists(self.git, remote) {
            pushed_range.push(remote);
        } else {
            pushed_range.push("--remotes");
        }
        pushed_range.push("--");
        pushed_range.extend(paths.iter().map(String::as_str));
        let rewritable: HashSet<&str> = commits.iter().map(String::as_str).collect();
        let touching = lines(&self.git.run(&pushed_range)?);
        let published = touching.iter().any(|c| !rewritable.contains(c.as_str()));
        let unchanged_here = match &base {
            Some(base) => {
                let mut diff = vec![
                    "--literal-pathspecs",
                    "diff",
                    "--quiet",
                    base.as_str(),
                    "HEAD",
                    "--",
                ];
                diff.extend(paths.iter().map(String::as_str));
                self.git.run(&diff).is_ok()
            }
            None => touching.is_empty(),
        };
        if published || unchanged_here {
            return Ok(Outcome::Abort(tr!(
                "ghswitch: questi file sono già pubblicati su un altro branch su GitHub (sono in commit che un \
                 ref remoto raggiunge già):\n{list}\n\
                 Toglierli da qui non serve e quei commit non li riscrivo. Se è un segreto, revocalo o \
                 cambialo subito; poi, se vuoi, toglilo dal repo con un nuovo commit (git rm --cached e .gitignore).\n\
                 {unchanged}"
            )));
        }
        // `.gitignore` nell'indice: si tiene il suo modo; un link simbolico non si riscrive.
        let mode = match self.git.run_bytes(
            &[
                "--literal-pathspecs",
                "ls-files",
                "-s",
                "-z",
                "--",
                ".gitignore",
            ],
            b"",
        )? {
            out if out.is_empty() => "100644".to_string(),
            out => String::from_utf8_lossy(&out)
                .split(' ')
                .next()
                .unwrap_or("100644")
                .to_string(),
        };
        if mode == "120000" {
            return Ok(manual(ts!(
                ".gitignore nel repo è un link simbolico: non lo riscrivo da solo."
            )));
        }

        let Some(base) = base else {
            return self.filter_push(&head, &commits, &paths, &list, &mode, &git_dir);
        };
        let n = commits.len();
        if n > 1 {
            let question = tr!("Riunisco {n} commit locali in uno solo, va bene?");
            if self.prompter.confirm(&question, false)? != Some(true) {
                return Ok(manual(ts!("Commit locali lasciati come sono.")));
            }
        }
        // Messaggi dal più vecchio al più nuovo (con un solo commit: `-C`, che tiene anche autore e data).
        let message = if n > 1 {
            let mut parts = Vec::new();
            for c in commits.iter().rev() {
                parts.push(
                    self.git
                        .run(&["log", "-1", "--format=%B", c])?
                        .trim_end()
                        .to_string(),
                );
            }
            Some(parts.join("\n\n") + "\n")
        } else {
            None
        };

        let done = self.rewrite(&head, &base, &paths, message.as_deref(), &mode, &git_dir);
        let committed = match done {
            Ok(c) => c,
            Err(e) => {
                // Indice e HEAD com'erano (l'indice era uguale a HEAD: controllato sopra).
                let restored = self.git.run(&["reset", "-q", &head]).is_ok();
                return Err(e.context(restore_failure(restored, &head)));
            }
        };
        let what = if committed {
            ts!("Commit rifatto senza i file tolti: rilancia il push.")
        } else {
            ts!(
                "I commit locali contenevano solo i file tolti: ora non c'è niente di nuovo da caricare."
            )
        };
        Ok(self.rewritten(what, &head, &paths, &list, &[base]))
    }

    /// Cosa è successo e come tornare indietro. `starts`: i commit già pubblicati da cui si riparte.
    fn rewritten(
        &self,
        what: &str,
        head: &str,
        paths: &[String],
        list: &str,
        starts: &[String],
    ) -> Outcome {
        // Il file c'era già in un commit pubblicato: quella versione resta su GitHub.
        let mut earlier = String::new();
        for p in paths {
            if starts.iter().any(|base| {
                self.git
                    .run(&["cat-file", "-e", &format!("{base}:{p}")])
                    .is_ok()
            }) {
                earlier.push_str(&format!("\n{}", earlier_version_published(p)));
            }
        }
        Outcome::Abort(tr!(
            "ghswitch: {what}\nFile tolti da git (restano sul disco):\n{list}\n\
             Vecchio commit: {head}, recuperabile con git reset --hard {head}{earlier}"
        ))
    }

    /// Rifà i commit locali uno per uno senza i file (vedi `history`), poi sposta il ramo.
    fn filter_push(
        &self,
        head: &str,
        commits: &[String],
        paths: &[String],
        list: &str,
        mode: &str,
        git_dir: &Path,
    ) -> Result<Outcome> {
        let args = ["rev-list", "--topo-order", "--reverse", "--parents", head];
        let wanted: HashSet<&str> = commits.iter().map(String::as_str).collect();
        let mut ordered = Vec::new();
        let mut starts = BTreeSet::new();
        for line in lines(&self.git.run(&args)?) {
            let mut ids = line.split(' ');
            let Some(id) = ids.next().filter(|id| wanted.contains(id)) else {
                continue;
            };
            ordered.push(id.to_string());
            starts.extend(ids.filter(|p| !wanted.contains(p)).map(str::to_string));
        }
        let add_ignored = |now: &[u8]| {
            let (suffix, _, _) = gitignore_suffix(now, paths);
            (!suffix.is_empty()).then(|| [now, suffix.as_bytes()].concat())
        };
        let done = history::without(self.git, git_dir, &ordered, paths, mode, &add_ignored)?;

        // Fin qui non è cambiato niente: ora il ramo, l'indice e `.gitignore`.
        let reason = ts!("ghswitch: file tolti dai commit non caricati");
        self.git
            .run(&["update-ref", "-m", reason, "HEAD", &done.tip, head])?;
        let moved = self
            .git
            .run(&["read-tree", "--reset", &done.tip])
            .and_then(|_| add_to_gitignore(self.top, paths));
        if let Err(e) = moved {
            let restored = self.git.run(&["reset", "-q", head]).is_ok();
            return Err(e.context(restore_failure(restored, head)));
        }
        self.move_other_branches(&done.renamed, reason);
        Ok(self.rewritten(
            ts!("Commit rifatti senza i file tolti: rilancia il push."),
            head,
            paths,
            list,
            &Vec::from_iter(starts),
        ))
    }

    /// Anche gli altri rami fermi su un commit rifatto passano a quello nuovo, altrimenti alla
    /// prossima unione i file tolti tornerebbero. Non quelli aperti in un'altra cartella.
    fn move_other_branches(&self, renamed: &HashMap<String, String>, reason: &str) {
        let format = "--format=%(objectname) %(refname) %(worktreepath)";
        let refs = self
            .git
            .run(&["for-each-ref", format, "refs/heads"])
            .unwrap_or_default();
        for line in refs.lines() {
            let mut parts = line.splitn(3, ' ');
            if let (Some(old), Some(name), Some("")) = (parts.next(), parts.next(), parts.next())
                && let Some(new) = renamed.get(old)
            {
                let _ = self.git.run(&["update-ref", "-m", reason, name, new, old]);
            }
        }
    }

    /// `reset --soft` sulla base, file fuori dall'indice, `.gitignore` preparato, nuovo commit; il
    /// `.gitignore` del working tree si aggiorna solo a lavoro riuscito. `false` se non è rimasto
    /// niente da committare.
    fn rewrite(
        &self,
        head: &str,
        base: &str,
        paths: &[String],
        message: Option<&str>,
        gitignore_mode: &str,
        git_dir: &Path,
    ) -> Result<bool> {
        self.git.run(&["reset", "-q", "--soft", base])?;
        let mut rm = vec![
            "--literal-pathspecs",
            "rm",
            "--cached",
            "-q",
            "--ignore-unmatch",
            "--",
        ];
        rm.extend(paths.iter().map(String::as_str));
        self.git.run(&rm)?;

        // Nel commit va la versione dell'indice più le sole righe nuove, non altre modifiche non
        // preparate del working tree.
        let staged = self
            .git
            .run_bytes(&["cat-file", "blob", ":.gitignore"], b"")
            .unwrap_or_default();
        let (suffix, _, _) = gitignore_suffix(&staged, paths);
        if !suffix.is_empty() {
            let mut content = staged;
            content.extend_from_slice(suffix.as_bytes());
            let sha = self
                .git
                .run_stdin(&["hash-object", "-w", "--stdin"], &content)?;
            let info = format!("{gitignore_mode},{},.gitignore", sha.trim());
            self.git
                .run(&["update-index", "--add", "--cacheinfo", &info])?;
        }

        let committed = if self.git.run(&["diff", "--cached", "--quiet", base]).is_ok() {
            false
        } else {
            // Nessun hook (né del repo né di ghswitch) per questo commit interno: una cartella vuota.
            let no_hooks = NoHooksDir::new(git_dir)?;
            let hooks = format!("core.hooksPath={}", no_hooks.0.display());
            match message {
                None => self
                    .git
                    .run(&["-c", &hooks, "commit", "-q", "--no-verify", "-C", head])?,
                Some(m) => self.git.run_stdin(
                    &[
                        "-c",
                        &hooks,
                        "commit",
                        "-q",
                        "--no-verify",
                        "--cleanup=whitespace",
                        "-F",
                        "-",
                    ],
                    m.as_bytes(),
                )?,
            };
            true
        };
        add_to_gitignore(self.top, paths)?;
        Ok(committed)
    }
}

/// Cartella vuota usata come `core.hooksPath` per il commit interno; si cancella da sola.
struct NoHooksDir(PathBuf);

impl NoHooksDir {
    fn new(git_dir: &Path) -> Result<Self> {
        let dir = git_dir.join(format!("ghswitch-no-hooks-{}", std::process::id()));
        std::fs::create_dir_all(&dir).with_context(|| tr!("creazione di {}", dir.display()))?;
        Ok(Self(dir))
    }
}

impl Drop for NoHooksDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn restore_failure(restored: bool, head: &str) -> String {
    let state = if restored {
        tr!("commit e indice ripristinati com'erano ({head}); .gitignore non è cambiato")
    } else {
        tr!("NON ripristinato: torna indietro con git reset {head}")
    };
    tr!("riscrittura dei commit locali non riuscita: {state}")
}

/// Avviso per un file tolto da git di cui una versione precedente è già pubblicata.
fn earlier_version_published(path: &str) -> String {
    tr!(
        "una versione precedente di {} è già su GitHub: se conteneva il segreto, revocalo o cambialo.",
        escape(path)
    )
}

fn lines(out: &str) -> Vec<String> {
    out.lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Fa la domanda; `Apri` (se c'è `open`) apre il file e ripete la domanda: non è mai una risposta.
fn ask_decision(
    prompter: &dyn Prompter,
    title: &str,
    open: Option<&dyn Fn()>,
    decisions: &[(Decision, &'static str)],
) -> Result<Option<Decision>> {
    let mut items: Vec<String> = Vec::new();
    if open.is_some() {
        items.push(open_label().to_string());
    }
    items.extend(decisions.iter().map(|(_, label)| label.to_string()));
    loop {
        let Some(i) = prompter.choose(title, &items)? else {
            return Ok(None);
        };
        let i = match open {
            Some(open) if i == 0 => {
                open();
                continue;
            }
            Some(_) => i - 1,
            None => i,
        };
        return Ok(decisions.get(i).map(|(d, _)| *d));
    }
}

/// Apre il file (o la cartella) con l'app predefinita del sistema.
fn open_in_default_app(path: &Path) -> Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/c", "start", ""]);
        c
    } else {
        Command::new("xdg-open")
    };
    let status = cmd
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .with_context(|| tr!("impossibile lanciare il programma che apre i file"))?;
    anyhow::ensure!(
        status.success(),
        ts!("il programma che apre i file è uscito con errore")
    );
    Ok(())
}

// ---------------------------------------------------------------- indice e .gitignore

/// Con `git commit <percorsi>` git dà all'hook un indice temporaneo (`next-index-*.lock`) e tiene
/// bloccato l'indice vero: la sua versione nuova è in `index.lock`, che git rinomina in `index` a
/// commit fatto. Scrivere su `index` fallirebbe (lock già preso), quindi la modifica va su
/// `index.lock`. `None` negli altri casi.
fn real_index_during_commit_with_paths(git: &Git) -> Result<Option<PathBuf>> {
    let Some(current) = std::env::var_os("GIT_INDEX_FILE") else {
        return Ok(None);
    };
    let is_temporary = Path::new(&current)
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with("next-index-"));
    if !is_temporary {
        return Ok(None);
    }
    let git_dir = PathBuf::from(
        git.run(&["rev-parse", "--absolute-git-dir"])?
            .trim_end_matches(['\n', '\r']),
    );
    let lock = git_dir.join("index.lock");
    Ok(Some(if lock.exists() {
        lock
    } else {
        git_dir.join("index")
    }))
}

/// La riga di `.gitignore` che indica esattamente `path` (dalla radice): `/` davanti, `\` davanti a
/// `*`, `?`, `[`, `\`, a `#`/`!` iniziali e agli spazi finali. `None` per un nome con a-capo.
pub fn gitignore_entry(path: &str) -> Option<String> {
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    let mut out = String::from("/");
    for (i, c) in path.chars().enumerate() {
        if matches!(c, '*' | '?' | '[' | '\\') || (i == 0 && matches!(c, '#' | '!')) {
            out.push('\\');
        }
        out.push(c);
    }
    let trimmed = out.trim_end_matches(' ').len();
    let spaces = out.len() - trimmed;
    out.truncate(trimmed);
    out.push_str(&"\\ ".repeat(spaces));
    Some(out)
}

/// Il testo da aggiungere in coda a un `.gitignore` che contiene `existing` per avere una riga per
/// ogni percorso: `(testo, righe aggiunte, percorsi non scrivibili)`. Niente doppioni; un a-capo
/// prima, se il file non finisce con uno.
fn gitignore_suffix(existing: &[u8], paths: &[String]) -> (String, Vec<String>, Vec<String>) {
    let text = String::from_utf8_lossy(existing);
    let mut present: HashSet<String> = text
        .lines()
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    let mut added = Vec::new();
    let mut not_saved = Vec::new();
    for p in paths {
        match gitignore_entry(p) {
            Some(entry) => {
                if present.insert(entry.clone()) {
                    added.push(entry);
                }
            }
            None => not_saved.push(escape(p)),
        }
    }
    let mut suffix = String::new();
    if !added.is_empty() {
        if existing.last().is_some_and(|&b| b != b'\n') {
            suffix.push('\n');
        }
        for e in &added {
            suffix.push_str(e);
            suffix.push('\n');
        }
    }
    (suffix, added, not_saved)
}

/// Aggiunge i percorsi a `<top>/.gitignore` (lo crea se manca), in coda: il contenuto esistente non
/// si tocca. Restituisce i percorsi che non si possono scrivere (con a-capo), già pronti da mostrare.
fn add_to_gitignore(top: &Path, paths: &[String]) -> Result<Vec<String>> {
    let file = top.join(".gitignore");
    let existing = match std::fs::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e).with_context(|| tr!("lettura di {}", file.display())),
    };
    let (suffix, _, not_saved) = gitignore_suffix(&existing, paths);
    if !suffix.is_empty() {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .and_then(|mut f| f.write_all(suffix.as_bytes()))
            .with_context(|| tr!("scrittura di {}", file.display()))?;
    }
    Ok(not_saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::ScriptedPrompter;
    use std::cell::Cell;

    #[test]
    fn open_repeats_the_question_and_never_answers() {
        let opened = Cell::new(0);
        let open = || opened.set(opened.get() + 1);
        let p = ScriptedPrompter::new("0;0;2");
        assert_eq!(
            ask_decision(&p, "t", Some(&open), &decisions()).unwrap(),
            Some(Decision::Untrack)
        );
        assert_eq!(opened.get(), 2);
        // Senza Apri gli indici partono da Pubblica.
        let p = ScriptedPrompter::new("0;1;2;3");
        let got: Vec<_> = (0..4)
            .map(|_| ask_decision(&p, "t", None, &decisions()).unwrap().unwrap())
            .collect();
        assert_eq!(
            got,
            vec![
                Decision::Publish,
                Decision::Untrack,
                Decision::Cancel,
                Decision::Recheck
            ]
        );
        // Finite le risposte (o non si può chiedere): None, anche dopo un Apri.
        let p = ScriptedPrompter::new("0");
        assert_eq!(
            ask_decision(&p, "t", Some(&open), &decisions()).unwrap(),
            None
        );
    }

    #[test]
    fn gitignore_entry_escapes_patterns() {
        assert_eq!(gitignore_entry(".env").unwrap(), "/.env");
        assert_eq!(gitignore_entry("note é.env").unwrap(), "/note é.env");
        assert_eq!(gitignore_entry("#a").unwrap(), "/\\#a");
        assert_eq!(gitignore_entry("!a").unwrap(), "/\\!a");
        assert_eq!(gitignore_entry("x/#a!").unwrap(), "/x/#a!");
        assert_eq!(
            gitignore_entry("a*b?[c]\\d").unwrap(),
            "/a\\*b\\?\\[c]\\\\d"
        );
        assert_eq!(gitignore_entry("fine  ").unwrap(), "/fine\\ \\ ");
        assert_eq!(gitignore_entry("a\nb"), None);
        assert_eq!(gitignore_entry(""), None);
    }

    #[test]
    fn gitignore_suffix_keeps_content_and_skips_duplicates() {
        let paths = vec![".env".to_string(), "b.pem".to_string(), "a\nb".to_string()];
        let (s, added, bad) = gitignore_suffix(b"node_modules/\n/.env\r\n", &paths);
        assert_eq!(s, "/b.pem\n");
        assert_eq!(added, vec!["/b.pem".to_string()]);
        assert_eq!(bad, vec!["a\\nb".to_string()]);
        // Senza a-capo finale: uno prima delle righe nuove.
        let (s, _, _) = gitignore_suffix(b"x", &paths[..1]);
        assert_eq!(s, "\n/.env\n");
        // File vuoto o mancante.
        let (s, _, _) = gitignore_suffix(b"", &paths[..1]);
        assert_eq!(s, "/.env\n");
        // Niente di nuovo: niente da scrivere.
        let (s, added, _) = gitignore_suffix(b"/.env", &paths[..1]);
        assert!(s.is_empty() && added.is_empty());
    }

    #[test]
    fn add_to_gitignore_appends_once() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "target").unwrap();
        let paths = vec!["a b.env".to_string()];
        add_to_gitignore(dir.path(), &paths).unwrap();
        add_to_gitignore(dir.path(), &paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".gitignore")).unwrap(),
            "target\n/a b.env\n"
        );
    }

    #[test]
    fn icons_and_huge_files_are_not_worth_a_question() {
        let ff = |kinds: &[Kind]| FileFindings {
            path: "x".into(),
            findings: kinds.iter().map(|k| Finding::for_path("x", *k)).collect(),
        };
        assert!(ff(&[Kind::SkippedBinary]).only_skipped());
        assert!(!ff(&[Kind::ReviewFile, Kind::SkippedBinary]).only_skipped());
        assert!(!ff(&[Kind::SuspiciousFile, Kind::SkippedBinary]).only_skipped());
        assert!(ff(&[Kind::SuspiciousFile, Kind::ReviewFile]).is_secret());
        assert!(!ff(&[Kind::AiFile]).is_secret());
    }
}
