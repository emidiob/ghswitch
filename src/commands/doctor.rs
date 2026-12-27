//! `ghswitch doctor [cartella] [--fix]`: controllo di salute dei repo locali e della config globale.
//!
//! Per ogni repo trovato mostra l'account risolto e i problemi. Con `--fix` corregge solo ciò che si può
//! correggere senza chiedere (identità locale, blocco e script globali, con le stesse funzioni di
//! `setup`/`add`); la storia dei commit non si tocca mai.

use crate::accounts::{Account, AccountStore};
use crate::authors;
use crate::discover::{DEFAULT_DEPTH, find_repos};
use crate::git::Git;
use crate::lang::{self, tr, ts};
use crate::remote::{Transport, parse_github_url};
use crate::resolve::{Reason, RepoFacts, Resolution, repo_facts, resolve, set_repo_identity};
use crate::{commands, gitconfig, hooks, paths};
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Quanti commit recenti si controllano.
const RECENT_COMMITS: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Severity {
    /// Va sistemato: fa uscire `doctor` con 1.
    Problem,
    /// Da sapere, ma non si può sistemare (es. commit già fatti): non cambia l'esito.
    Warning,
    /// Solo informativo.
    Info,
}

/// Cosa sa correggere `--fix` per un problema.
#[derive(Clone, Debug)]
enum Action {
    /// Identità locale del repo (stessa regola del `pre-commit`: non fissa l'account).
    Identity(Account),
    /// Rigenera blocco e `[user]` nella config globale (`gitconfig::sync_global`).
    SyncGlobal,
    /// Riscrive gli script degli hook (`hooks::install_shims`).
    InstallShims,
}

#[derive(Clone, Debug)]
pub(crate) struct Finding {
    pub(crate) severity: Severity,
    text: String,
    /// Tipo di problema e testo per l'app grafica (niente comandi da terminale).
    pub(crate) code: &'static str,
    pub(crate) app_text: String,
    action: Option<Action>,
    /// Cosa dire quando `--fix` l'ha corretto.
    fixed: String,
}

impl Finding {
    fn new(severity: Severity, text: impl Into<String>) -> Self {
        Self {
            severity,
            text: text.into(),
            code: "",
            app_text: String::new(),
            action: None,
            fixed: String::new(),
        }
    }

    fn problem(text: impl Into<String>) -> Self {
        Self::new(Severity::Problem, text)
    }

    fn app(mut self, code: &'static str, text: impl Into<String>) -> Self {
        self.code = code;
        self.app_text = text.into();
        self
    }

    fn fixable(mut self, action: Action, fixed: impl Into<String>) -> Self {
        self.action = Some(action);
        self.fixed = fixed.into();
        self
    }
}

/// Esito del controllo di un gruppo (un repo, o la config globale) dopo l'eventuale `--fix`.
struct Report {
    remaining: Vec<Finding>,
    fixed: Vec<String>,
}

impl Report {
    fn problems(&self) -> usize {
        self.remaining
            .iter()
            .filter(|f| f.severity == Severity::Problem)
            .count()
    }

    fn mark(&self) -> &'static str {
        if self.problems() > 0 {
            "✗"
        } else if self
            .remaining
            .iter()
            .any(|f| f.severity == Severity::Warning)
        {
            "!"
        } else {
            "✓"
        }
    }

    fn print_details(&self) {
        for text in &self.fixed {
            println!("{}", tr!("    ✓ corretto: {text}"));
        }
        for f in &self.remaining {
            let bullet = match f.severity {
                Severity::Problem => "-",
                Severity::Warning => "!",
                Severity::Info => "·",
            };
            println!("    {bullet} {}", f.text);
        }
    }
}

/// `ghswitch doctor`: restituisce il codice d'uscita (0 nessun problema, 1 se ne resta qualcuno).
pub fn run(dir: Option<PathBuf>, fix: bool) -> Result<i32> {
    let root = match dir {
        Some(d) => std::fs::canonicalize(&d)
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| anyhow::anyhow!("{}", tr!("Non trovo la cartella {}.", d.display())))?,
        None => dirs::home_dir()
            .ok_or_else(|| anyhow::anyhow!("{}", tr!("Non trovo la cartella home.")))?,
    };
    let store = AccountStore::load()?;
    if store.accounts.is_empty() {
        println!(
            "{}",
            tr!(
                "✗ Nessun account configurato: aggiungine uno con `ghswitch add`, poi lancia `ghswitch setup`."
            )
        );
        return Ok(1);
    }

    let mut problems = 0;
    let global = check_global(&store, fix)?;
    problems += global.problems();
    if global.remaining.is_empty() && global.fixed.is_empty() {
        println!(
            "{}",
            tr!("✓ Config globale: blocco, ordine di [user] e script degli hook a posto")
        );
    } else {
        println!("{}", tr!("{} Config globale", global.mark()));
        global.print_details();
    }

    println!("{}", tr!("Cerco i progetti in {}…", root.display()));
    let repos = find_repos(&root, DEFAULT_DEPTH);
    if repos.is_empty() {
        println!("{}", tr!("Nessun repo git trovato."));
    }
    let (mut healthy, mut unhealthy) = (0, 0);
    for path in &repos {
        let (label, report) = check_repo(&store, path, fix);
        println!("{} {} → {}", report.mark(), path.display(), label);
        report.print_details();
        problems += report.problems();
        if report.mark() == "✓" {
            healthy += 1
        } else {
            unhealthy += 1
        }
    }
    if !repos.is_empty() {
        println!(
            "{}",
            tr!(
                "{} repo: {healthy} a posto, {unhealthy} da guardare.",
                repos.len()
            )
        );
    }
    if problems == 0 {
        println!("{}", tr!("Nessun problema."));
        Ok(0)
    } else {
        println!("{}", tr!("{problems} problemi da sistemare."));
        Ok(1)
    }
}

// ---------------------------------------------------------------- repo

/// «account (perché)» di un repo.
fn resolution_label(res: &Resolution) -> String {
    match (&res.account, &res.reason) {
        (Some(a), Reason::Explicit) => tr!("{} (scelto da te)", a.name),
        (Some(a), Reason::Owner(o)) => tr!("{} (proprietario {o})", a.name),
        (Some(a), _) => tr!("{} (predefinito)", a.name),
        (None, Reason::UnknownOwner(o)) => tr!("nessun account (proprietario {o})"),
        (None, _) => ts!("nessun account").to_string(),
    }
}

fn check_repo(store: &AccountStore, path: &Path, fix: bool) -> (String, Report) {
    match inspect_repo(store, path) {
        Err(f) => (
            ts!("repo non leggibile").to_string(),
            Report {
                remaining: vec![*f],
                fixed: Vec::new(),
            },
        ),
        Ok((_, resolution, findings)) => (
            resolution_label(&resolution),
            apply_fixes(findings, fix, &Git::new(path)),
        ),
    }
}

/// Fatti, account risolto e problemi di un repo, senza cambiare niente.
pub(crate) fn inspect_repo(
    store: &AccountStore,
    path: &Path,
) -> Result<(RepoFacts, Resolution, Vec<Finding>), Box<Finding>> {
    let git = Git::new(path);
    if !git.is_repo() {
        return Err(Box::new(
            Finding::problem(ts!("git non riesce a leggere questo repo")).app(
                "unreadable",
                ts!("Git non riesce a leggere questo progetto"),
            ),
        ));
    }
    let facts = repo_facts(&git);
    let resolution = resolve(store, &facts, None);
    let mut findings = Vec::new();
    if let Some(pinned) = &facts.explicit
        && store.get(pinned).is_none()
    {
        findings.push(
            Finding::problem(tr!(
                "ghswitch.account={pinned} non esiste più: ghswitch use <account>"
            ))
            .app(
                "pin_missing",
                tr!("Era assegnato all'account «{pinned}», che non c'è più"),
            ),
        );
    }
    findings.extend(repo_findings(
        store,
        &git,
        path,
        &facts.remotes,
        &resolution,
    ));
    Ok((facts, resolution, findings))
}

fn repo_findings(
    store: &AccountStore,
    git: &Git,
    path: &Path,
    remotes: &[(String, String)],
    resolution: &Resolution,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let enforced = hooks::enforced_account(git, resolution);

    // Identità effettiva: stessa regola del pre-commit (solo l'email, solo dove la si fa rispettare).
    if let Some(a) = enforced {
        let effective = hooks::config_author_email(git);
        if !effective
            .as_deref()
            .is_some_and(|e| hooks::same_email(e, &a.commit_email))
        {
            let shown = effective
                .filter(|e| !e.trim().is_empty())
                .unwrap_or_else(|| ts!("nessuna").to_string());
            out.push(
                Finding::problem(tr!("identità: {shown}, atteso {}", a.commit_email))
                    .app(
                        "identity",
                        tr!(
                            "I commit uscirebbero con {shown} invece di {}",
                            a.commit_email
                        ),
                    )
                    .fixable(
                        Action::Identity(a.clone()),
                        tr!("identità locale impostata su {}", a.commit_email),
                    ),
            );
        }
    }

    match &resolution.reason {
        Reason::UnknownOwner(owner) => out.push(Finding::problem(tr!(
            "proprietario \"{owner}\" non associato a nessun account: scegli con ghswitch use <nome> o aggiungi l'account con ghswitch add"
        ))
        .app("unknown_owner", tr!("Nessun account gestisce i progetti di {owner}"))),
        Reason::NoDefault if enforced.is_none() && !hooks::identity_left_alone(git, resolution) => {
            out.push(Finding::problem(
                ts!("nessun remote GitHub e nessun account predefinito: ghswitch default <nome> (o ghswitch use in questo progetto)"),
            )
            .app("no_default", ts!("Non è su GitHub e manca un account predefinito")));
        }
        _ => {}
    }

    for (name, url) in remotes {
        if let Some(r) = parse_github_url(url)
            && r.transport == Transport::Ssh
        {
            out.push(Finding::problem(tr!(
                "il remote {name} usa SSH: converti con git remote set-url {name} https://github.com/{}/{}.git",
                r.owner, r.repo
            ))
            .app("ssh", tr!("Il collegamento {name} usa SSH: l'account giusto si sceglie solo con HTTPS")));
        }
    }

    out.extend(local_hooks_path_finding(git, path));

    if hooks::attributes_use_lfs(git) && !hooks::git_lfs_available(git) {
        out.push(Finding::problem(
            ts!("usa Git LFS ma git-lfs non è installato: il push fallirà (installalo, es. brew install git-lfs)"),
        )
        .app("lfs", ts!("Usa Git LFS ma git-lfs non è installato: la pubblicazione fallirà")));
    }

    if let Some(a) = enforced {
        out.extend(history_findings(store, git, a));
    }
    out
}

/// Un `core.hooksPath` locale (es. husky) salta gli hook globali: va bene solo se i suoi script chiamano ghswitch.
fn local_hooks_path_finding(git: &Git, path: &Path) -> Option<Finding> {
    let local = git
        .config_get_local("core.hooksPath")
        .filter(|v| !v.trim().is_empty())?;
    let top = git.toplevel().unwrap_or_else(|_| path.to_path_buf());
    let dir = top.join(&local);
    if hooks::same_path(&dir, &paths::hooks_dir()) {
        return None;
    }
    let missing: Vec<&str> = hooks::GHSWITCH_HOOKS
        .iter()
        .copied()
        .filter(|name| {
            !std::fs::read_to_string(dir.join(name))
                .is_ok_and(|text| commands::hooks::calls_ghswitch(&text, name))
        })
        .collect();
    (!missing.is_empty()).then(|| {
        Finding::problem(tr!(
            "core.hooksPath locale ({local}): hook ghswitch saltati ({}): ghswitch hooks install",
            missing.join(", ")
        ))
        .app(
            "hooks_path",
            ts!("Ha dei controlli suoi (come husky) che saltano quelli di ghswitch"),
        )
    })
}

/// Email degli ultimi commit diverse da quella dell'account atteso, raggruppate. Solo avvisi: la storia non si riscrive.
fn history_findings(store: &AccountStore, git: &Git, expected: &Account) -> Vec<Finding> {
    let n = RECENT_COMMITS.to_string();
    // Senza commit `git log` fallisce: nessun avviso.
    let others = authors::others_history(git, store);
    let mut args = vec!["log", "-n", &n, "--format=%ae", "HEAD", "--not"];
    args.extend(others.iter().map(String::as_str));
    let Ok(log) = git.run(&args) else {
        return Vec::new();
    };
    // chiave minuscola → (email com'è scritta la prima volta, quanti commit)
    let mut groups: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for email in log.lines() {
        if hooks::same_email(email, &expected.commit_email) {
            continue;
        }
        groups
            .entry(email.trim().to_ascii_lowercase())
            .or_insert_with(|| (email.trim().to_string(), 0))
            .1 += 1;
    }
    let mut groups: Vec<(String, usize)> = groups.into_values().collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out: Vec<Finding> = groups
        .into_iter()
        .map(|(email, count)| {
            let who = match store.accounts.iter().find(|a| hooks::same_email(&a.commit_email, &email)) {
                Some(a) => tr!("account {}", a.name),
                None => ts!("email sconosciuta").to_string(),
            };
            let shown = if email.is_empty() { ts!("(vuota)").to_string() } else { format!("<{email}>") };
            Finding::new(
                Severity::Warning,
                tr!("negli ultimi {RECENT_COMMITS} commit: {count} con {shown} ({who}), atteso <{}>", expected.commit_email),
            )
            .app("history", tr!("{count} degli ultimi {RECENT_COMMITS} commit hanno {shown} ({who})"))
        })
        .collect();
    if !out.is_empty() {
        out.push(Finding::new(
            Severity::Info,
            ts!("i commit già fatti non si riscrivono: i nuovi useranno l'email giusta"),
        ));
    }
    out
}

/// Con `fix` applica le correzioni del repo; ciò che non riesce resta tra i problemi.
fn apply_fixes(findings: Vec<Finding>, fix: bool, git: &Git) -> Report {
    let mut report = Report {
        remaining: Vec::new(),
        fixed: Vec::new(),
    };
    for mut f in findings {
        let identity = match &f.action {
            Some(Action::Identity(account)) if fix => Some(account.clone()),
            _ => None,
        };
        match identity.map(|account| set_repo_identity(git, &account)) {
            Some(Ok(())) => report.fixed.push(f.fixed),
            Some(Err(e)) => {
                f.text = tr!("{} (correzione non riuscita: {e:#})", f.text);
                report.remaining.push(f);
            }
            None => report.remaining.push(f),
        }
    }
    report
}

// ---------------------------------------------------------------- globale

fn check_global(store: &AccountStore, fix: bool) -> Result<Report> {
    let before = global_findings(store)?;
    if !fix || before.iter().all(|f| f.action.is_none()) {
        return Ok(Report {
            remaining: before,
            fixed: Vec::new(),
        });
    }
    // Una sola riscrittura: `sync_global` rifà già gli script, `install_shims` serve solo da solo
    // (così la config globale non si tocca se è a posto).
    let sync = before
        .iter()
        .any(|f| matches!(f.action, Some(Action::SyncGlobal)));
    let result = if sync {
        gitconfig::sync_global(store)
    } else {
        hooks::install_shims()
    };
    let after = global_findings(store)?;
    let mut report = Report {
        remaining: after.clone(),
        fixed: Vec::new(),
    };
    for f in before.iter().filter(|f| f.action.is_some()) {
        if !after.iter().any(|a| a.text == f.text) {
            report.fixed.push(f.fixed.clone());
        }
    }
    if let Err(e) = result {
        report.remaining.push(Finding::problem(tr!(
            "correzione della config globale non riuscita: {e:#}"
        )));
    }
    Ok(report)
}

pub(crate) fn global_findings(store: &AccountStore) -> Result<Vec<Finding>> {
    let text = gitconfig::read_global()?.unwrap_or_default();
    if !gitconfig::has_block(&text) {
        return Ok(vec![Finding::problem(
            ts!("ghswitch setup non è stato fatto: senza, git non usa gli account (lancia `ghswitch setup`)"),
        )
        .app("not_active", ts!("ghswitch non è attivo"))]);
    }
    let global = gitconfig::global_path();
    let mut out = Vec::new();

    let render = || gitconfig::render_block(store, &gitconfig::bin_path());
    let expected =
        lang::matching(render, |b| gitconfig::own_blocks(&text, b) == b).unwrap_or_else(render);
    let foreign = gitconfig::foreign_keys(&text, &expected);
    if !foreign.is_empty() {
        out.push(
            Finding::problem(tr!(
                "dentro il blocco ghswitch di {} ci sono impostazioni tue ({}), finite lì con `git config --global`: \
                 con doctor --fix le porto fuori dal blocco, dove sono, con lo stesso valore",
                global.display(),
                foreign.join(", ")
            ))
            .app("foreign_keys", tr!("Alcune tue impostazioni di git sono finite tra quelle di ghswitch: {}", foreign.join(", ")))
            .fixable(Action::SyncGlobal, ts!("impostazioni portate fuori dal blocco ghswitch")),
        );
    }
    if gitconfig::own_blocks(&text, &expected) != expected {
        out.push(
            Finding::problem(tr!(
                "il blocco ghswitch in {} non è quello attuale (account, percorso del binario o doppioni): rilancia ghswitch setup",
                global.display()
            ))
            .app("stale_block", ts!("Le impostazioni di git non corrispondono ai tuoi account o a dove si trova l'app"))
            .fixable(Action::SyncGlobal, ts!("blocco ghswitch rigenerato")),
        );
    }
    if gitconfig::user_below_block(&text) {
        out.push(
            Finding::problem(tr!(
                "[user] sta sotto il blocco ghswitch in {} e sovrascrive l'identità per account: rilancia ghswitch setup",
                global.display()
            ))
            .app("user_order", ts!("Un'identità globale scavalca quella dei tuoi account"))
            .fixable(Action::SyncGlobal, ts!("[user] rimesso sopra il blocco")),
        );
    }
    let stale = hooks::stale_shims();
    if !stale.is_empty() {
        let shown: Vec<&str> = stale.iter().copied().take(5).collect();
        let more = if stale.len() > shown.len() {
            ", …"
        } else {
            ""
        };
        out.push(
            Finding::problem(tr!(
                "{} script in {} non sono quelli di ghswitch ({}{more}): rilancia ghswitch setup \
                 (caso tipico: git lfs install li ha sovrascritti)",
                stale.len(),
                paths::hooks_dir().display(),
                shown.join(", ")
            ))
            .app(
                "stale_shims",
                ts!("I controlli su commit e push vanno aggiornati"),
            )
            .fixable(Action::InstallShims, ts!("script degli hook ripristinati")),
        );
    }
    Ok(out)
}
