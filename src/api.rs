//! Dati e azioni per l'app grafica: valori strutturati invece di testo sul terminale.
//!
//! Stesse regole dei comandi (`resolve`, `doctor`, `add`): qui non si decide niente di nuovo.

use crate::accounts::{Account, AccountStore, check_name};
use crate::commands::doctor::{Severity, global_findings, inspect_repo};
use crate::commands::{self, add, owner::client_for, repos::list_repos};
use crate::discover::{DEFAULT_DEPTH, find_repos};
use crate::git::Git;
use crate::github::GitHub;
use crate::lang::{tr, ts};
use crate::remote::{Transport, parse_github_url};
use crate::resolve::{
    Reason, clear_repo_account, repo_facts, resolve, set_repo_account, set_repo_identity,
};
use crate::tokens::{forget, token_store};
use crate::{authors, gitconfig, hooks, work};
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

// ------------------------------------------------------------- account

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AccountView {
    pub name: String,
    pub login: String,
    pub commit_name: String,
    pub commit_email: String,
    pub owners: Vec<String>,
    pub is_default: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Overview {
    pub accounts: Vec<AccountView>,
    /// Il blocco ghswitch è nella config globale (`setup` fatto).
    pub active: bool,
    /// Cosa non va nella config globale (solo se attivo).
    pub repairs: Vec<String>,
}

pub fn overview() -> Result<Overview> {
    let store = AccountStore::load()?;
    let active = commands::setup_done()?;
    let repairs = if active {
        global_findings(&store)?
            .into_iter()
            .map(|f| f.app_text)
            .collect()
    } else {
        Vec::new()
    };
    let accounts = store
        .accounts
        .iter()
        .map(|a| AccountView {
            name: a.name.clone(),
            login: a.login.clone(),
            commit_name: a.commit_name.clone(),
            commit_email: a.commit_email.clone(),
            owners: a.owners.clone(),
            is_default: store.default.as_deref() == Some(a.name.as_str()),
        })
        .collect();
    Ok(Overview {
        accounts,
        active,
        repairs,
    })
}

/// Esito della verifica di un token su GitHub.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct TokenCheck {
    pub login: String,
    /// Permessi mancanti e autorizzazioni SSO da dare.
    pub warnings: Vec<String>,
    /// Il login e le organizzazioni: i proprietari proponibili.
    pub owners: Vec<OwnerChoice>,
    /// L'email privata di GitHub, da proporre per i commit.
    pub email: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct OwnerChoice {
    pub name: String,
    /// Account che lo gestisce già.
    pub taken_by: Option<String>,
}

fn sso_warning(gh: &GitHub) -> Option<String> {
    gh.sso_hides_results().ok().filter(|hidden| *hidden).map(|_| {
        ts!("Un'organizzazione richiede l'accesso SSO: nella pagina dei token su GitHub apri «Configure SSO» accanto a questo token e scegli «Authorize».").to_string()
    })
}

pub fn check_token(token: &str) -> Result<TokenCheck> {
    let token = token.trim();
    if token.is_empty() {
        bail!("{}", tr!("Incolla il token."));
    }
    let store = AccountStore::load()?;
    let gh = GitHub::new(token);
    let (login, scopes) = gh.user()?;
    let mut warnings = add::scope_warnings(&scopes);
    warnings.extend(sso_warning(&gh));
    let orgs = gh.orgs().unwrap_or_else(|e| {
        warnings.push(tr!("Non riesco a leggere le organizzazioni: {e:#}"));
        Vec::new()
    });
    let owners = add::owner_candidates(&login, orgs)
        .into_iter()
        .map(|name| OwnerChoice {
            taken_by: store.owner_of(&name).map(|a| a.name.clone()),
            name,
        })
        .collect();
    Ok(TokenCheck {
        login,
        warnings,
        owners,
        email: gh.noreply_email().ok().flatten(),
    })
}

/// Aggiunge un account. Il login si rilegge da GitHub: non ci si fida di quello passato dall'interfaccia.
pub fn add_account(
    name: &str,
    commit_name: &str,
    commit_email: &str,
    owners: Vec<String>,
    token: &str,
) -> Result<()> {
    let token = token.trim();
    check_name(name)?;
    let (commit_name, commit_email) = check_signature(commit_name, commit_email)?;
    let (login, _) = GitHub::new(token).user()?;
    // Letto dopo la rete: nel frattempo gli account possono essere cambiati.
    let mut store = AccountStore::load()?;
    let account = Account {
        name: name.to_string(),
        login,
        commit_name,
        commit_email,
        owners,
    };
    add::store_new(&mut store, account, token)?;
    commands::sync_after_change(&store)
}

pub fn replace_token(name: &str, token: &str) -> Result<()> {
    let store = AccountStore::load()?;
    let account = find(&store, name)?;
    let token = token.trim();
    let (login, _) = GitHub::new(token).user()?;
    if !login.eq_ignore_ascii_case(&account.login) {
        bail!(
            "{}",
            tr!(
                "Questo token è di «{login}», ma l'account «{name}» è di «{}». Non ho cambiato niente.",
                account.login
            )
        );
    }
    token_store().set(name, token)
}

/// Verifica il token salvato di un account: gli avvisi, o un errore se non funziona.
pub fn token_status(name: &str) -> Result<Vec<String>> {
    let store = AccountStore::load()?;
    let account = find(&store, name)?;
    let Some(token) = token_store().get(&account.name)? else {
        bail!("{}", tr!("Manca il token"));
    };
    let gh = GitHub::new(&token);
    let (_, scopes) = gh.user().inspect_err(|_| forget(name))?;
    let mut warnings = add::scope_warnings(&scopes);
    warnings.extend(sso_warning(&gh));
    Ok(warnings)
}

/// L'email privata di GitHub di un account già salvato.
pub fn noreply_email(name: &str) -> Result<Option<String>> {
    let store = AccountStore::load()?;
    client_for(find(&store, name)?)?.noreply_email()
}

/// Crea su GitHub un repo nuovo e vuoto: restituisce `proprietario/nome` come lo scrive GitHub.
pub fn new_repo(owner: &str, repo: &str, private: bool) -> Result<String> {
    let (owner, repo) = (owner.trim(), repo.trim());
    if !commands::owner::valid_owner(owner) || !commands::owner::valid_repo(repo) {
        bail!(
            "{}",
            tr!("«{repo}» non va bene come nome: usa solo lettere, numeri, «-», «_» e «.».")
        );
    }
    let store = AccountStore::load()?;
    let Some(account) = store.owner_of(owner) else {
        bail!("{}", tr!("Nessun account gestisce {owner}."));
    };
    let gh = client_for(account)?;
    if let Some(full) = gh.repo_full_name(owner, repo)? {
        bail!("{}", tr!("Su GitHub c'è già {full}: scegli un altro nome."));
    }
    let (login, _) = gh.user()?;
    let created = gh.create_repo(owner, repo, private, login.eq_ignore_ascii_case(owner))?;
    Ok(created.full_name)
}

/// Cambia nome a un repo su GitHub e aggiorna il collegamento dei progetti di questo computer (sotto
/// `roots`). Restituisce `proprietario/nome` come lo scrive GitHub.
pub fn rename_repo(full: &str, new: &str, roots: &[PathBuf]) -> Result<String> {
    let (owner, repo) = full
        .split_once('/')
        .with_context(|| tr!("Nome del progetto non valido"))?;
    let new = new.trim();
    if !commands::owner::valid_repo(new) || new.to_ascii_lowercase().ends_with(".git") {
        bail!(
            "{}",
            tr!("«{new}» non va bene come nome: usa solo lettere, numeri, «-», «_» e «.».")
        );
    }
    if new == repo {
        bail!("{}", tr!("Il repo si chiama già così."));
    }
    let store = AccountStore::load()?;
    let Some(account) = store.owner_of(owner) else {
        bail!("{}", tr!("Nessun account gestisce {owner}."));
    };
    let gh = client_for(account)?;
    // Un nome usato in passato rimanda al repo di adesso: quello è libero.
    let wanted = format!("{owner}/{new}");
    if !new.eq_ignore_ascii_case(repo)
        && let Some(taken) = gh.repo_full_name(owner, new)?
        && taken.eq_ignore_ascii_case(&wanted)
    {
        bail!(
            "{}",
            tr!("Su GitHub c'è già {taken}: scegli un altro nome.")
        );
    }
    let done = gh.rename_repo(owner, repo, new)?.full_name;
    // Il nome vecchio continua a funzionare: un progetto che non si riesce ad aggiornare non è un errore.
    let name = done.split_once('/').map_or(new, |(_, n)| n);
    let mut seen = HashSet::new();
    for path in roots.iter().flat_map(|r| find_repos(r, DEFAULT_DEPTH)) {
        if seen.insert(path.clone()) {
            let _ = follow_rename(&Git::new(&path), owner, repo, name);
        }
    }
    Ok(done)
}

/// I collegamenti a `owner/repo` puntano al nome nuovo; il resto dell'indirizzo non cambia.
fn follow_rename(git: &Git, owner: &str, repo: &str, new: &str) -> Result<()> {
    for (name, _) in git.remotes() {
        for (key, flag) in [("url", None), ("pushurl", Some("--push"))] {
            let key = format!("remote.{name}.{key}");
            let Ok(stored) = git.run(&["config", "--local", "--get", &key]) else {
                continue;
            };
            let Some(url) = renamed_url(stored.trim(), owner, repo, new) else {
                continue;
            };
            let mut args = vec!["remote", "set-url"];
            args.extend(flag);
            args.extend([name.as_str(), url.as_str()]);
            git.run(&args)?;
        }
    }
    Ok(())
}

fn renamed_url(url: &str, owner: &str, repo: &str, new: &str) -> Option<String> {
    let r = parse_github_url(url)?;
    if !r.owner.eq_ignore_ascii_case(owner) || !r.repo.eq_ignore_ascii_case(repo) {
        return None;
    }
    let (start, last) = url.trim_end_matches('/').rsplit_once('/')?;
    let end = if last.to_ascii_lowercase().ends_with(".git") {
        ".git"
    } else {
        ""
    };
    Some(format!("{start}/{new}{end}"))
}

/// Cambia nome alla cartella di un progetto, nello stesso posto. Restituisce il percorso nuovo.
pub fn rename_folder(path: &Path, new: &str) -> Result<PathBuf> {
    let git = work::ready(path)?;
    let new = new.trim();
    let parent = path
        .parent()
        .filter(|_| commands::owner::valid_repo(new))
        .with_context(|| tr!("Nome del progetto non valido"))?;
    let to = parent.join(new);
    if to == path {
        return Ok(to);
    }
    // Sul Mac «Prova» e «prova» sono la stessa cartella: cambiare solo le maiuscole si può.
    if to.symlink_metadata().is_ok() && !hooks::same_path(&to, path) {
        bail!(
            "{}",
            tr!("C'è già una cartella «{new}» nello stesso posto.")
        );
    }
    let shared = git.run(&["worktree", "list", "--porcelain"])?;
    if shared
        .lines()
        .filter(|l| l.starts_with("worktree "))
        .count()
        > 1
    {
        bail!(
            "{}",
            tr!(
                "Il progetto è aperto in più cartelle collegate (worktree): spostandolo si romperebbero."
            )
        );
    }
    let before = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    std::fs::rename(path, &to)
        .with_context(|| tr!("Non riesco a rinominare la cartella {}", path.display()))?;
    crate::activity::moved(&before, &to);
    crate::backup::moved(path, &to);
    Ok(to)
}

/// I proprietari proponibili per un account esistente: i suoi, il login e le sue organizzazioni.
pub fn owner_choices(name: &str) -> Result<Vec<OwnerChoice>> {
    let store = AccountStore::load()?;
    let account = find(&store, name)?;
    // Senza rete o token si propone almeno ciò che si sa già.
    let orgs = client_for(account)
        .and_then(|gh| gh.orgs())
        .unwrap_or_default();
    let known = account.owners.iter().cloned().chain(orgs).collect();
    Ok(add::owner_candidates(&account.login, known)
        .into_iter()
        .map(|owner| OwnerChoice {
            taken_by: store
                .owner_of(&owner)
                .filter(|a| a.name != name)
                .map(|a| a.name.clone()),
            name: owner,
        })
        .collect())
}

/// Dati modificabili di un account. L'utente GitHub no: quello lo decide il token.
#[derive(serde::Deserialize, Debug, Clone)]
pub struct AccountEdit {
    pub name: String,
    pub commit_name: String,
    pub commit_email: String,
    pub owners: Vec<String>,
}

#[derive(Serialize, Debug, Default)]
pub struct EditOutcome {
    /// Progetti aggiornati.
    pub updated: usize,
    pub problems: Vec<String>,
}

/// Modifica un account e aggiorna i progetti sotto `roots` che avevano già scritti il suo nome o la
/// sua firma. Un errore significa che l'account non è cambiato; dopo il salvataggio ciò che non riesce
/// finisce in `problems`.
pub fn update_account(name: &str, edit: AccountEdit, roots: &[PathBuf]) -> Result<EditOutcome> {
    let (commit_name, commit_email) = check_signature(&edit.commit_name, &edit.commit_email)?;
    for owner in &edit.owners {
        if !commands::owner::valid_owner(owner.trim()) {
            bail!("{}", tr!("«{owner}» non è un proprietario GitHub valido."));
        }
    }
    let mut store = AccountStore::load()?;
    let new = Account {
        name: edit.name.trim().to_string(),
        login: find(&store, name)?.login.clone(),
        commit_name,
        commit_email,
        owners: edit.owners,
    };
    let before = store.clone();
    let old = store.replace(name, new.clone())?;
    let renamed = old.name != new.name;
    let tokens = token_store();
    if renamed && let Some(token) = tokens.get(&old.name)? {
        tokens.set(&new.name, &token)?;
    }
    if let Err(e) = store.save() {
        if renamed {
            let _ = tokens.delete(&new.name);
        }
        return Err(e);
    }
    if renamed {
        // Una copia rimasta sotto il vecchio nome non serve più a nessuno, ma non è un motivo per fallire.
        let _ = tokens.delete(&old.name);
    }
    let mut out = EditOutcome::default();
    if let Err(e) = commands::sync_after_change(&store) {
        out.problems.push(tr!("Premi «Ripara»: {e:#}"));
    }
    if !renamed && old.commit_name == new.commit_name && old.commit_email == new.commit_email {
        return Ok(out);
    }
    for path in repos_under(roots) {
        let git = Git::new(&path);
        let facts = repo_facts(&git);
        let signature = |key: &str| git.config_get_local(key).unwrap_or_default();
        let done = if facts.explicit.as_deref() == Some(old.name.as_str()) {
            set_repo_account(&git, &new)
        } else if facts.explicit.is_none()
            && signature("user.email") == old.commit_email
            && signature("user.name") == old.commit_name
            // Due account possono avere la stessa firma: conta solo quello che usa il progetto.
            && resolve(&before, &facts, None)
                .account
                .is_some_and(|a| a.name == old.name)
        {
            set_repo_identity(&git, &new)
        } else {
            continue;
        };
        match done {
            Ok(()) => out.updated += 1,
            Err(e) => out.problems.push(tr!(
                "In {} scegli di nuovo l'account: {e:#}",
                path.display()
            )),
        }
    }
    Ok(out)
}

/// Nome ed email dei commit, ripuliti e controllati.
fn check_signature(name: &str, email: &str) -> Result<(String, String)> {
    let (name, email) = (name.trim(), email.trim());
    if name.is_empty() {
        bail!("{}", tr!("Scrivi il nome per i commit."));
    }
    if !email.contains('@') || email.contains(char::is_whitespace) {
        bail!("{}", tr!("«{email}» non sembra un'email."));
    }
    Ok((name.to_string(), email.to_string()))
}

pub fn set_default(name: &str) -> Result<()> {
    commands::default::run(name)
}

pub fn remove_account(name: &str) -> Result<()> {
    match commands::remove::remove(name)? {
        None => Ok(()),
        Some(e) => bail!(
            "{}",
            tr!(
                "L'account è stato rimosso, ma il suo token è rimasto nel Portachiavi (voce «ghswitch», account «{name}»): {e:#}"
            )
        ),
    }
}

/// Associa un proprietario GitHub a un account: tutti i suoi progetti useranno quell'account.
pub fn assign_owner(account: &str, owner: &str) -> Result<()> {
    let owner = owner.trim();
    if !commands::owner::valid_owner(owner) {
        bail!("{}", tr!("«{owner}» non è un proprietario GitHub valido."));
    }
    let mut store = AccountStore::load()?;
    find(&store, account)?;
    if let Some(other) = store.owner_of(owner) {
        if other.name == account {
            return Ok(());
        }
        bail!(
            "{}",
            tr!(
                "I progetti di {owner} sono già dell'account «{}».",
                other.name
            )
        );
    }
    for a in store.accounts.iter_mut().filter(|a| a.name == account) {
        a.owners.push(owner.to_string());
    }
    store.save()?;
    commands::sync_after_change(&store)
}

fn find<'a>(store: &'a AccountStore, name: &str) -> Result<&'a Account> {
    store
        .get(name)
        .with_context(|| tr!("L'account «{name}» non c'è più."))
}

/// Sistema la config globale (blocco, ordine, script): solo se ghswitch è già attivo.
pub fn repair() -> Result<()> {
    if !commands::setup_done()? {
        bail!("{}", tr!("ghswitch non è attivo."));
    }
    gitconfig::sync_global(&AccountStore::load()?)?;
    hooks::install_shims()
}

/// Senza ghswitch attivo git userebbe firma e accesso di prima: meglio non fare niente.
pub fn ensure_active() -> Result<()> {
    if !overview()?.active {
        bail!(
            "{}",
            tr!("Prima attiva ghswitch: altrimenti git userebbe l'account sbagliato.")
        );
    }
    Ok(())
}

// ------------------------------------------------------------- progetti

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct FindingView {
    /// `problem`, `warning` o `info`.
    pub severity: &'static str,
    /// Tipo di problema: decide quale correzione propone l'app.
    pub code: &'static str,
    pub text: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ProjectView {
    pub path: String,
    pub name: String,
    pub account: Option<String>,
    /// `explicit`, `owner`, `default`, `no_default`, `unknown_owner` o `unreadable`.
    pub reason: &'static str,
    /// `owner/repo` di `origin` (o del primo remote GitHub).
    pub repo: Option<String>,
    /// Tutti gli `owner/repo` GitHub dei remote, in minuscolo.
    pub repos: Vec<String>,
    /// C'è un remote, ma nessuno è su GitHub.
    pub elsewhere: bool,
    /// Sta su GitHub, ma il proprietario non è di nessun account: forse è di altri (vedi `can_push`).
    pub foreign: bool,
    pub findings: Vec<FindingView>,
    /// Modifiche da salvare e commit da caricare; `None` se il progetto non è leggibile.
    pub work: Option<work::Work>,
    /// Ultima attività git, in secondi dal 1970 (0 = non si sa).
    pub last_used: u64,
}

/// L'attività git più recente: ogni commit, checkout, add o pull tocca uno di questi file.
pub fn last_used(repo: &Path) -> u64 {
    ["index", "logs/HEAD", "HEAD"]
        .iter()
        .filter_map(|f| {
            let t = std::fs::metadata(repo.join(".git").join(f))
                .ok()?
                .modified()
                .ok()?;
            Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
        })
        .max()
        .unwrap_or(0)
}

fn project_view(store: &AccountStore, path: &Path) -> ProjectView {
    let mut view = ProjectView {
        path: path.display().to_string(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        account: None,
        reason: "unreadable",
        repo: None,
        repos: Vec::new(),
        elsewhere: false,
        foreign: false,
        findings: Vec::new(),
        work: None,
        last_used: last_used(path),
    };
    let findings = match inspect_repo(store, path) {
        Err(f) => vec![*f],
        Ok((facts, resolution, findings)) => {
            view.account = resolution.account.map(|a| a.name);
            view.reason = match resolution.reason {
                Reason::Explicit => "explicit",
                Reason::Owner(_) => "owner",
                Reason::Default => "default",
                Reason::NoDefault => "no_default",
                Reason::UnknownOwner(_) => "unknown_owner",
            };
            let mut remotes = facts.remotes;
            remotes.sort_by_key(|(name, _)| name != "origin");
            let slugs: Vec<String> = remotes
                .iter()
                .filter_map(|(_, url)| parse_github_url(url))
                .map(|r| format!("{}/{}", r.owner, r.repo))
                .collect();
            view.elsewhere = !remotes.is_empty() && slugs.is_empty();
            view.repo = slugs.first().cloned();
            view.foreign = slugs
                .first()
                .and_then(|s| s.split_once('/'))
                .is_some_and(|(owner, _)| store.owner_of(owner).is_none());
            view.repos = slugs.iter().map(|s| s.to_ascii_lowercase()).collect();
            view.repos.dedup();
            view.work = work::status(&Git::new(path)).ok();
            findings
        }
    };
    view.findings = findings
        .into_iter()
        .filter(|f| f.severity != Severity::Info)
        .map(|f| FindingView {
            severity: match f.severity {
                Severity::Problem => "problem",
                Severity::Warning => "warning",
                Severity::Info => "info",
            },
            code: f.code,
            text: f.app_text,
        })
        .collect();
    view
}

fn repos_under(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = roots
        .iter()
        .flat_map(|r| find_repos(r, DEFAULT_DEPTH))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

/// I progetti sotto le cartelle date tranne `hidden`, dal più recente. Più repo alla volta: ognuno lancia diversi `git`.
pub fn projects(roots: &[PathBuf], hidden: &[PathBuf]) -> Result<Vec<ProjectView>> {
    let store = AccountStore::load()?;
    let mut paths = repos_under(roots);
    paths.retain(|p| !hidden.contains(p));
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(paths.len()));
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let view = project_view(&store, path);
                    out.lock().unwrap_or_else(|e| e.into_inner()).push(view);
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap_or_else(|e| e.into_inner());
    out.sort_by(|a, b| {
        b.last_used
            .cmp(&a.last_used)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(out)
}

pub fn project(path: &Path) -> Result<ProjectView> {
    Ok(project_view(&AccountStore::load()?, path))
}

fn repo_at(path: &Path) -> Result<Git> {
    let git = Git::new(path);
    if !git.is_repo() {
        bail!("{}", tr!("{} non è più un progetto git.", path.display()));
    }
    Ok(git)
}

/// Assegna un account al progetto; `None` torna alla scelta automatica.
pub fn set_project_account(path: &Path, account: Option<&str>) -> Result<()> {
    let git = repo_at(path)?;
    let store = AccountStore::load()?;
    match account {
        Some(name) => set_repo_account(&git, find(&store, name)?),
        None => clear_repo_account(&git),
    }
}

/// Scrive nel progetto l'identità dell'account che già gli spetta (senza fissarlo).
/// L'account che firma i commit di un progetto.
fn signer(path: &Path, store: &AccountStore) -> Result<Account> {
    let git = repo_at(path)?;
    let resolution = resolve(store, &repo_facts(&git), None);
    hooks::enforced_account(&git, &resolution)
        .cloned()
        .with_context(|| tr!("Questo progetto non ha un account da cui prendere l'email."))
}

/// Le email diverse da quella dell'account, nei commit già fatti.
pub fn old_emails(path: &Path, online: bool) -> Result<authors::OldEmails> {
    let store = AccountStore::load()?;
    let account = signer(path, &store)?;
    authors::list(path, &store, &account, online)
}

/// Corregge le email scelte e, con `signatures`, toglie le firme degli assistenti AI.
pub fn fix_old_emails(
    path: &Path,
    emails: &[String],
    signatures: bool,
    online: bool,
) -> Result<authors::Fixed> {
    let change = authors::Change { emails, signatures };
    let store = AccountStore::load()?;
    let account = signer(path, &store)?;
    if online {
        authors::fix_online(path, &store, &account, change)
    } else {
        authors::fix(path, &store, &account, change)
    }
}

pub fn fix_identity(path: &Path) -> Result<()> {
    let git = repo_at(path)?;
    let store = AccountStore::load()?;
    let resolution = resolve(&store, &repo_facts(&git), None);
    match hooks::enforced_account(&git, &resolution) {
        Some(a) => set_repo_identity(&git, a),
        None => bail!(
            "{}",
            tr!("Questo progetto non ha un account da cui prendere l'email.")
        ),
    }
}

/// Converte in HTTPS i collegamenti SSH a GitHub.
pub fn use_https(path: &Path) -> Result<()> {
    let git = repo_at(path)?;
    for (name, _) in git.remotes() {
        for (key, flag) in [("url", None), ("pushurl", Some("--push"))] {
            let Ok(stored) = git.run(&[
                "config",
                "--local",
                "--get",
                &format!("remote.{name}.{key}"),
            ]) else {
                continue;
            };
            let Some(r) = parse_github_url(stored.trim()) else {
                continue;
            };
            if r.transport != Transport::Ssh {
                continue;
            }
            let url = format!("https://github.com/{}/{}.git", r.owner, r.repo);
            let mut args = vec!["remote", "set-url"];
            args.extend(flag);
            args.extend([name.as_str(), url.as_str()]);
            git.run(&args)?;
        }
    }
    // `git remote -v` applica le riscritture `insteadOf`: possono rimettere SSH qualunque cosa ci sia scritto.
    let still_ssh = git
        .remotes()
        .iter()
        .any(|(_, url)| parse_github_url(url).is_some_and(|r| r.transport == Transport::Ssh));
    if still_ssh {
        bail!(
            "{}",
            tr!(
                "Una regola «insteadOf» nella tua configurazione di git trasforma gli indirizzi HTTPS di GitHub in SSH: \
             va tolta da ~/.gitconfig perché ghswitch possa scegliere l'account."
            )
        );
    }
    Ok(())
}

// ------------------------------------------------------------- GitHub

/// Almeno uno degli account può caricare in `full` (`proprietario/nome`)?
pub fn can_push(full: &str) -> Result<bool> {
    let (owner, repo) = full
        .split_once('/')
        .with_context(|| tr!("Nome del progetto non valido"))?;
    let store = AccountStore::load()?;
    let mut failed = None;
    for account in &store.accounts {
        match client_for(account).and_then(|gh| gh.can_push(owner, repo)) {
            Ok(Some(true)) => return Ok(true),
            Ok(_) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(false), Err)
}

/// Un progetto collegato al repo di altri passa a un repo nuovo di un tuo account. Il collegamento di
/// prima resta con il nome `upstream`; il commit e il caricamento si fanno poi come sempre.
pub fn make_mine(path: &Path, owner: &str, repo: &str, private: bool) -> Result<String> {
    let git = work::ready(path)?;
    let remotes = git.remotes();
    // Scaricato senza tutta la storia: GitHub non accetterebbe di riceverlo così.
    if git.run(&["rev-parse", "--is-shallow-repository"])?.trim() == "true" {
        let from = work::main_remote(&git).unwrap_or_default();
        git.run(&["fetch", "-q", "--unshallow", "--", &from])
            .map_err(|e| work::explain(&e))?;
    }
    let full = new_repo(owner, repo, private)?;
    let linked = || -> Result<()> {
        if remotes.iter().any(|(n, _)| n == "origin") {
            let old = std::iter::once("upstream".to_string())
                .chain((2..).map(|i| format!("upstream-{i}")))
                .find(|name| remotes.iter().all(|(n, _)| n != name))
                .expect("i nomi non finiscono");
            git.run(&["remote", "rename", "origin", &old])?;
        }
        let url = format!("https://github.com/{full}.git");
        git.run(&["remote", "add", "origin", &url])?;
        // Il ramo attuale si collegherà al repo nuovo con il primo caricamento.
        let _ = git.run(&["branch", "--unset-upstream"]);
        let store = AccountStore::load()?;
        let account = store
            .owner_of(owner)
            .with_context(|| tr!("account sparito"))?;
        clear_repo_account(&git)?;
        set_repo_identity(&git, account)
    };
    linked().with_context(|| {
        tr!("Il repo {full} è stato creato, ma non sono riuscito a collegarci il progetto")
    })?;
    Ok(full)
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct RemoteRepo {
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
    pub updated_at: String,
    /// Account che lo vedono.
    pub accounts: Vec<String>,
    /// La cartella su questo computer; la cerca `local::repos`.
    pub local: Option<crate::local::LocalCopy>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct RepoList {
    pub repos: Vec<RemoteRepo>,
    /// `(account, errore)` per gli account di cui non si è potuto leggere l'elenco.
    pub errors: Vec<(String, String)>,
}

pub fn github_repos() -> Result<RepoList> {
    let store = AccountStore::load()?;
    let accounts: Vec<&Account> = store.accounts.iter().collect();
    let mut repos: Vec<RemoteRepo> = Vec::new();
    let mut index = std::collections::HashMap::new();
    let mut errors = Vec::new();
    for (account, result) in list_repos(&accounts) {
        match result {
            Err(e) => errors.push((account.name.clone(), format!("{e:#}"))),
            Ok(list) => {
                for r in list {
                    let i = *index
                        .entry(r.full_name.to_ascii_lowercase())
                        .or_insert_with(|| {
                            repos.push(RemoteRepo {
                                full_name: r.full_name.clone(),
                                private: r.private,
                                archived: r.archived,
                                updated_at: r.updated_at.clone(),
                                accounts: Vec::new(),
                                local: None,
                            });
                            repos.len() - 1
                        });
                    repos[i].accounts.push(account.name.clone());
                }
            }
        }
    }
    repos.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.full_name.cmp(&b.full_name))
    });
    Ok(RepoList { repos, errors })
}
