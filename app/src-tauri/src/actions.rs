//! Le azioni che l'interfaccia può chiedere. Ognuna restituisce i dati o un messaggio d'errore da mostrare.

use crate::{gui, install, tray};
use anyhow::{Context, Result};
use ghswitch::activity::{self, Entry};
use ghswitch::api::{
    self, AccountEdit, EditOutcome, Overview, OwnerChoice, ProjectView, RepoList, TokenCheck,
    ensure_active,
};
use ghswitch::authors::{Fixed, OldEmails};
use ghswitch::backup;
use ghswitch::branches::{self, Branches};
use ghswitch::changes::{self, Commit, Diff};
use ghswitch::conflicts::{self, Answer, Conflicted};
use ghswitch::git::Git;
use ghswitch::lang::{self, tr, ts};
use ghswitch::manage::{self, NewVersion, RepoDetails, RepoEdit};
use ghswitch::policy::{Policy, Rules};
use ghswitch::settings::Settings;
use ghswitch::work::{self, Conflict};
use ghswitch::{agents, commands, signatures};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Reply<T> = std::result::Result<T, String>;

/// Lavoro lento (git, rete, Portachiavi) fuori dal thread delle finestre.
async fn background<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| tr!("Operazione interrotta: {e}"))?
        .map_err(|e| format!("{e:#}"))
}

/// Come `background`, poi aggiorna il menu nella barra e avvisa la finestra che qualcosa è cambiato.
async fn change<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Reply<T> {
    let out = background(move || {
        install::ensure_stable()?;
        f()
    })
    .await;
    tray::refresh(app);
    out
}

fn cli(dir: &Path, args: &[&str]) -> Result<bool> {
    commands::launch(&install::exe()?, dir, args)
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

// ------------------------------------------------------------- account

/// La lingua delle finestre: codice, parole tradotte, scelta fatta e lingue disponibili.
#[derive(serde::Serialize)]
pub struct Language {
    code: &'static str,
    words: std::collections::HashMap<String, String>,
    chosen: Option<String>,
    available: Vec<(&'static str, String)>,
}

#[tauri::command]
pub fn language() -> Language {
    Language {
        code: lang::code(),
        words: lang::catalog(),
        chosen: lang::chosen(),
        available: lang::available(),
    }
}

#[tauri::command]
pub fn set_language(app: AppHandle, code: Option<String>) -> Reply<Language> {
    lang::choose(code.as_deref()).map_err(|e| format!("{e:#}"))?;
    crate::tray::redraw(&app);
    Ok(language())
}

#[tauri::command]
pub async fn overview() -> Reply<Overview> {
    background(|| {
        let mut o = api::overview()?;
        if install::ensure_stable().is_err() {
            o.repairs.clear(); // da un'immagine disco non si ripara niente: prima va installata
        }
        Ok(o)
    })
    .await
}

#[tauri::command]
pub async fn check_token(token: String) -> Reply<TokenCheck> {
    background(move || api::check_token(&token)).await
}

#[tauri::command]
pub async fn add_account(
    app: AppHandle,
    name: String,
    commit_name: String,
    commit_email: String,
    owners: Vec<String>,
    token: String,
) -> Reply<()> {
    change(&app, move || {
        api::add_account(&name, &commit_name, &commit_email, owners, &token)
    })
    .await
}

#[tauri::command]
pub async fn noreply_email(name: String) -> Reply<Option<String>> {
    background(move || api::noreply_email(&name)).await
}

#[tauri::command]
pub async fn new_repo(owner: String, name: String, private: bool) -> Reply<String> {
    background(move || api::new_repo(&owner, &name, private)).await
}

/// `repo` = `proprietario/nome`. Restituisce il nome completo nuovo.
#[tauri::command]
pub async fn rename_repo(app: AppHandle, repo: String, name: String) -> Reply<String> {
    change(&app, move || {
        api::rename_repo(&repo, &name, &Settings::load().effective_roots())
    })
    .await
}

#[tauri::command]
pub async fn rename_folder(app: AppHandle, path: PathBuf, name: String) -> Reply<PathBuf> {
    change(&app, move || {
        let to = api::rename_folder(&path, &name)?;
        Settings::load().moved(&path, &to)?;
        Ok(to)
    })
    .await
}

#[tauri::command]
pub async fn owner_choices(name: String) -> Reply<Vec<OwnerChoice>> {
    background(move || api::owner_choices(&name)).await
}

#[tauri::command]
pub async fn update_account(app: AppHandle, name: String, edit: AccountEdit) -> Reply<EditOutcome> {
    change(&app, move || {
        api::update_account(&name, edit, &Settings::load().effective_roots())
    })
    .await
}

#[tauri::command]
pub async fn replace_token(name: String, token: String) -> Reply<()> {
    background(move || api::replace_token(&name, &token)).await
}

#[tauri::command]
pub async fn token_status(name: String) -> Reply<Vec<String>> {
    background(move || api::token_status(&name)).await
}

#[tauri::command]
pub async fn set_default(app: AppHandle, name: String) -> Reply<()> {
    change(&app, move || api::set_default(&name)).await
}

#[tauri::command]
pub async fn remove_account(app: AppHandle, name: String) -> Reply<()> {
    change(&app, move || api::remove_account(&name)).await
}

#[tauri::command]
pub async fn assign_owner(app: AppHandle, account: String, owner: String) -> Reply<()> {
    change(&app, move || api::assign_owner(&account, &owner)).await
}

// ------------------------------------------------------------- progetti

#[tauri::command]
pub async fn projects(app: AppHandle) -> Reply<Vec<ProjectView>> {
    let list = background(|| Settings::load().projects()).await?;
    app.state::<tray::Recent>().replace(&list);
    tray::refresh(&app);
    Ok(list)
}

#[tauri::command]
pub async fn project(path: PathBuf) -> Reply<ProjectView> {
    background(move || api::project(&path)).await
}

#[tauri::command]
pub async fn set_project_account(
    app: AppHandle,
    path: PathBuf,
    account: Option<String>,
) -> Reply<()> {
    change(&app, move || {
        api::set_project_account(&path, account.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn fix_identity(path: PathBuf) -> Reply<()> {
    background(move || api::fix_identity(&path)).await
}

#[tauri::command]
pub async fn old_emails(path: PathBuf, online: bool) -> Reply<OldEmails> {
    background(move || api::old_emails(&path, online)).await
}

#[tauri::command]
pub async fn fix_old_emails(
    path: PathBuf,
    emails: Vec<String>,
    signatures: bool,
    online: bool,
) -> Reply<Fixed> {
    background(move || {
        if online {
            ensure_active()?;
        }
        api::fix_old_emails(&path, &emails, signatures, online)
    })
    .await
}

#[tauri::command]
pub async fn use_https(path: PathBuf) -> Reply<()> {
    background(move || api::use_https(&path)).await
}

#[tauri::command]
pub async fn install_hooks(path: PathBuf) -> Reply<bool> {
    background(move || cli(&path, &["hooks", "install"])).await
}

/// `target` = `proprietario/repo`. `false` se l'utente ha annullato.
#[tauri::command]
pub async fn change_owner(app: AppHandle, path: PathBuf, target: String) -> Reply<bool> {
    change(&app, move || cli(&path, &["owner", "--", &target])).await
}

/// Crea il repo `target` e ci collega il progetto. `false` se l'utente ha annullato.
#[tauri::command]
pub async fn create_repo(
    app: AppHandle,
    path: PathBuf,
    target: String,
    private: bool,
) -> Reply<bool> {
    change(&app, move || {
        let mut args = vec!["owner", "--create"];
        if !private {
            args.push("--public");
        }
        args.extend(["--", &target]);
        cli(&path, &args)
    })
    .await
}

// ------------------------------------------------------------- commit e caricamento

#[tauri::command]
pub async fn commit(
    app: AppHandle,
    path: PathBuf,
    message: String,
    files: Vec<String>,
) -> Reply<()> {
    change(&app, move || {
        ensure_active()?;
        work::commit(&path, &message, &files)
    })
    .await
}

#[tauri::command]
pub async fn push(app: AppHandle, path: PathBuf) -> Reply<Option<String>> {
    change(&app, move || {
        ensure_active()?;
        work::push(&path)
    })
    .await
}

/// Com'è andata un'unione. Con un conflitto non è un errore: l'interfaccia chiede cosa tenere.
#[derive(Serialize)]
pub struct Joined {
    commits: usize,
    /// Perché serve una scelta, e su quanti file.
    conflict: Option<(String, usize)>,
}

fn joined(result: Result<usize>) -> Result<Joined> {
    match result {
        Ok(commits) => Ok(Joined {
            commits,
            conflict: None,
        }),
        Err(e) => match e.downcast::<Conflict>() {
            Ok(c) => Ok(Joined {
                commits: 0,
                conflict: Some((c.text, c.files)),
            }),
            Err(e) => Err(e),
        },
    }
}

/// `keep`: se c'è un conflitto lascia l'unione aperta, per scegliere cosa tenere.
#[tauri::command]
pub async fn pull(app: AppHandle, path: PathBuf, keep: bool) -> Reply<Joined> {
    change(&app, move || {
        ensure_active()?;
        joined(work::pull(&path, keep))
    })
    .await
}

#[tauri::command]
pub async fn conflicts(path: PathBuf) -> Reply<Vec<Conflicted>> {
    background(move || conflicts::list(&path)).await
}

#[tauri::command]
pub async fn resolve(path: PathBuf, file: String, answer: Answer) -> Reply<()> {
    background(move || conflicts::resolve(&path, &file, &answer)).await
}

/// Completa l'unione o, con `cancel`, torna a prima.
#[tauri::command]
pub async fn end_merge(app: AppHandle, path: PathBuf, cancel: bool) -> Reply<()> {
    change(&app, move || {
        if cancel {
            return conflicts::abort(&path);
        }
        ensure_active()?;
        conflicts::finish(&path)
    })
    .await
}

/// Le modifiche di un file o, se `commit`, quelle del commit con quel codice.
#[tauri::command]
pub async fn look(path: PathBuf, what: String, commit: bool) -> Reply<Diff> {
    background(move || match commit {
        true => changes::look_commit(&path, &what),
        false => changes::look(&path, &what),
    })
    .await
}

#[tauri::command]
pub async fn discard(app: AppHandle, path: PathBuf, files: Vec<String>) -> Reply<()> {
    change(&app, move || changes::discard(&path, &files, to_trash)).await
}

fn to_trash(path: &Path) -> Result<()> {
    #[allow(unused_mut)]
    let mut trash = trash::TrashContext::default();
    // Senza passare dal Finder: il Mac chiederebbe il permesso di comandarlo.
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        trash.set_delete_method(DeleteMethod::NsFileManager);
    }
    trash.delete(path).map_err(|e| {
        anyhow::anyhow!(
            "{}",
            tr!(
                "Non riesco a mettere nel Cestino {}, quindi non l'ho toccato: {e}",
                path.display()
            )
        )
    })
}

#[tauri::command]
pub async fn history(path: PathBuf) -> Reply<Vec<Commit>> {
    background(move || changes::history(&path)).await
}

/// Toglie l'ultimo commit e ne restituisce il messaggio.
#[tauri::command]
pub async fn undo_commit(app: AppHandle, path: PathBuf, id: String) -> Reply<String> {
    change(&app, move || changes::undo_last(&path, &id)).await
}

#[tauri::command]
pub async fn revert_commit(app: AppHandle, path: PathBuf, id: String) -> Reply<()> {
    change(&app, move || {
        ensure_active()?;
        changes::revert(&path, &id)
    })
    .await
}

#[tauri::command]
pub async fn repo_details(repo: String) -> Reply<RepoDetails> {
    background(move || manage::details(&repo)).await
}

#[tauri::command]
pub async fn edit_repo(repo: String, edit: RepoEdit) -> Reply<()> {
    background(move || manage::update(&repo, &edit)).await
}

#[tauri::command]
pub async fn invite(repo: String, login: String, write: bool) -> Reply<bool> {
    background(move || manage::invite(&repo, &login, write)).await
}

#[tauri::command]
pub async fn remove_person(repo: String, login: String) -> Reply<()> {
    background(move || manage::remove_person(&repo, &login)).await
}

#[tauri::command]
pub async fn cancel_invite(repo: String, id: u64) -> Reply<()> {
    background(move || manage::cancel_invite(&repo, id)).await
}

#[tauri::command]
pub async fn delete_repo(repo: String, typed: String) -> Reply<()> {
    background(move || manage::delete(&repo, &typed)).await
}

/// Una versione più nuova di questa, se `pacchetto.sh` ha potuto dire all'app dove cercarla.
#[tauri::command]
pub async fn new_version() -> Reply<Option<NewVersion>> {
    background(|| match option_env!("GHSWITCH_REPO_ID") {
        Some(id) if !id.is_empty() => manage::newer(id, env!("CARGO_PKG_VERSION")),
        _ => Ok(None),
    })
    .await
}

#[tauri::command]
pub async fn branches(path: PathBuf) -> Reply<Branches> {
    background(move || branches::list(&path)).await
}

#[tauri::command]
pub async fn create_branch(app: AppHandle, path: PathBuf, name: String) -> Reply<()> {
    change(&app, move || branches::create(&path, &name)).await
}

#[tauri::command]
pub async fn switch_branch(app: AppHandle, path: PathBuf, name: String) -> Reply<()> {
    change(&app, move || branches::switch(&path, &name)).await
}

/// Unisce `name` nel ramo attuale o, con `into`, il ramo attuale in `name`. `keep` come in `pull`.
#[tauri::command]
pub async fn merge_branch(
    app: AppHandle,
    path: PathBuf,
    name: String,
    into: bool,
    keep: bool,
) -> Reply<Joined> {
    change(&app, move || {
        ensure_active()?;
        joined(if into {
            branches::merge_into(&path, &name, keep)
        } else {
            branches::merge(&path, &name, keep)
        })
    })
    .await
}

#[tauri::command]
pub async fn delete_branch(
    app: AppHandle,
    path: PathBuf,
    name: String,
    online: bool,
    force: bool,
) -> Reply<()> {
    change(&app, move || {
        if online {
            ensure_active()?;
        }
        branches::delete(&path, &name, online, force)
    })
    .await
}

/// Fa di una cartella un progetto git e la tiene tra quelle in cui si cerca.
#[tauri::command]
pub async fn init_project(app: AppHandle, path: PathBuf) -> Reply<()> {
    change(&app, move || {
        work::init(&path)?;
        Settings::load().include(&path)
    })
    .await
}

// ------------------------------------------------------------- GitHub

#[tauri::command]
pub async fn can_push(repo: String) -> Reply<bool> {
    background(move || api::can_push(&repo)).await
}

#[tauri::command]
pub async fn make_mine(
    app: AppHandle,
    path: PathBuf,
    owner: String,
    name: String,
    private: bool,
) -> Reply<String> {
    change(&app, move || api::make_mine(&path, &owner, &name, private)).await
}

#[tauri::command]
pub async fn github_repos() -> Reply<RepoList> {
    background(|| ghswitch::local::repos(&Settings::load().effective_roots())).await
}

/// Scarica `full_name` in una nuova cartella dentro `parent`: il percorso, o `None` se l'utente ha annullato.
#[tauri::command]
pub async fn clone_repo(
    app: AppHandle,
    full_name: String,
    parent: PathBuf,
) -> Reply<Option<PathBuf>> {
    change(&app, move || {
        let name = full_name
            .split_once('/')
            .map(|(_, r)| r)
            .with_context(|| tr!("Nome del progetto non valido"))?;
        let dest = parent.join(name);
        let dest_text = dest
            .to_str()
            .with_context(|| tr!("Il percorso della cartella contiene caratteri non validi"))?;
        let done = cli(&home(), &["clone", "--", &full_name, dest_text])?;
        if done {
            Settings::load().unhide(&dest)?;
        }
        Ok(done.then_some(dest))
    })
    .await
}

// ------------------------------------------------------------- regole e attività

/// Le regole di un progetto, o quelle per tutti.
#[derive(Serialize)]
pub struct RulesView {
    #[serde(flatten)]
    rules: Rules,
    /// Repo su cui le AI caricano già senza chiedere.
    open_repos: Vec<String>,
    /// File e segreti approvati.
    approvals: usize,
}

#[tauri::command]
pub async fn rules(path: Option<PathBuf>) -> Reply<RulesView> {
    background(move || {
        let all = Policy::load()?;
        Ok(match path {
            None => RulesView {
                rules: all.everywhere,
                open_repos: Vec::new(),
                approvals: 0,
            },
            Some(path) => {
                let project = all.of(&Git::new(path));
                RulesView {
                    approvals: project.approvals(),
                    open_repos: project.open_repos.into_iter().collect(),
                    rules: project.rules,
                }
            }
        })
    })
    .await
}

#[tauri::command]
pub async fn save_rules(path: Option<PathBuf>, rules: Rules) -> Reply<()> {
    background(move || {
        let rules = rules.tidy()?;
        Policy::change(|all| {
            match path {
                None => all.everywhere = rules,
                Some(path) => all.of_mut(&Git::new(path))?.rules = rules,
            }
            Ok(())
        })
    })
    .await
}

#[tauri::command]
pub async fn forget_approvals(path: PathBuf) -> Reply<()> {
    background(move || {
        Policy::change(|all| {
            all.of_mut(&Git::new(path))?.forget_approvals();
            Ok(())
        })
    })
    .await
}

#[tauri::command]
pub async fn activity() -> Reply<Vec<Entry>> {
    background(|| Ok(activity::list(None, 400))).await
}

// ------------------------------------------------------------- backup

#[derive(Default, Clone)]
pub struct BackupStop(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[derive(Serialize)]
pub struct Backups {
    place: backup::Place,
    done: std::collections::BTreeMap<PathBuf, backup::Done>,
}

#[tauri::command]
pub async fn backups() -> Reply<Backups> {
    background(|| {
        Ok(Backups {
            place: backup::place(),
            done: backup::Settings::load().done,
        })
    })
    .await
}

#[tauri::command]
pub async fn choose_backup(path: PathBuf) -> Reply<()> {
    background(move || backup::choose(&path)).await
}

#[tauri::command]
pub async fn backup_secrets(on: bool) -> Reply<()> {
    background(move || backup::set_secrets(on)).await
}

#[tauri::command]
pub async fn backup_plan(path: PathBuf, sizes: bool) -> Reply<backup::Plan> {
    background(move || backup::plan(&path, sizes)).await
}

#[tauri::command]
pub async fn backup_include(path: PathBuf, folder: String, on: bool) -> Reply<()> {
    background(move || backup::include(&path, &folder, on)).await
}

#[tauri::command]
pub async fn back_up(
    app: AppHandle,
    stop: tauri::State<'_, BackupStop>,
    path: PathBuf,
) -> Reply<backup::Report> {
    use std::time::{Duration, Instant};
    let stop = stop.0.clone();
    stop.store(false, std::sync::atomic::Ordering::Relaxed);
    background(move || {
        let last = std::cell::Cell::new(None::<Instant>);
        backup::run(&path, &stop, &|at, total| {
            if last
                .get()
                .is_none_or(|t| t.elapsed() > Duration::from_millis(150))
            {
                last.set(Some(Instant::now()));
                let _ = app.emit("backup", (&path, at, total));
            }
        })
    })
    .await
}

#[tauri::command]
pub fn stop_backup(stop: tauri::State<'_, BackupStop>) {
    stop.0.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Apre la cartella dei backup, o quella di un progetto.
#[tauri::command]
pub fn show_backup(app: AppHandle, path: Option<PathBuf>) -> Reply<()> {
    let folder = match path {
        Some(p) => backup::folder(&p),
        None => backup::place().dest.map(|d| d.join(backup::FOLDER)),
    };
    let folder = folder
        .filter(|f| f.is_dir())
        .ok_or_else(|| tr!("Non trovo la cartella dei backup."))?;
    app.opener()
        .reveal_item_in_dir(folder)
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------- impostazioni

#[derive(Serialize)]
pub struct SettingsView {
    roots: Vec<PathBuf>,
    /// Tolti dall'elenco: progetti e repo di GitHub.
    hidden: Vec<PathBuf>,
    hidden_repos: Vec<String>,
    /// Gli agenti AI trovati su questo computer.
    agents: Vec<agents::AgentView>,
    /// Cosa scrivere nella configurazione degli altri.
    agent_config: String,
    home: PathBuf,
    autostart: bool,
    /// Dai commit nuovi si tolgono le firme degli assistenti AI.
    no_ai: bool,
    /// L'app gira da un'immagine disco o da una copia temporanea: va spostata prima di attivarla.
    movable: bool,
    version: &'static str,
}

#[tauri::command]
pub async fn settings(app: AppHandle) -> Reply<SettingsView> {
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    background(move || {
        let saved = Settings::load();
        let exe = install::exe()?;
        Ok(SettingsView {
            roots: saved.roots,
            hidden: saved.hidden,
            hidden_repos: saved.hidden_repos,
            agents: agents::list(&home(), &exe),
            agent_config: agents::example(&exe),
            home: home(),
            autostart,
            no_ai: signatures::removing(),
            movable: install::ensure_stable().is_err(),
            version: env!("CARGO_PKG_VERSION"),
        })
    })
    .await
}

#[tauri::command]
pub async fn set_no_ai(on: bool) -> Reply<()> {
    background(move || {
        if on {
            install::ensure_stable()?;
        }
        signatures::set_removing(on)
    })
    .await
}

/// Toglie un progetto dall'elenco o, con `hidden` falso, ce lo rimette. Sul disco non cambia niente.
#[tauri::command]
pub async fn hide_project(app: AppHandle, path: PathBuf, hidden: bool) -> Reply<()> {
    let project = path.clone();
    background(move || match hidden {
        true => Settings::load().hide(&path),
        false => Settings::load().unhide(&path),
    })
    .await?;
    if hidden {
        app.state::<tray::Recent>().forget(&project);
        tray::refresh(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn hide_repo(repo: String, hidden: bool) -> Reply<()> {
    background(move || match hidden {
        true => Settings::load().hide_repo(&repo),
        false => Settings::load().unhide_repo(&repo),
    })
    .await
}

/// Collega ghswitch a un agente AI, o lo scollega.
#[tauri::command]
pub async fn connect_agent(id: String, on: bool) -> Reply<()> {
    background(move || {
        if on {
            install::ensure_stable()?;
        }
        agents::connect(&home(), &id, on.then_some(&install::exe()?))
    })
    .await
}

#[tauri::command]
pub async fn add_root(path: PathBuf) -> Reply<()> {
    background(move || Settings::load().add_root(&path)).await
}

#[tauri::command]
pub async fn remove_root(path: PathBuf) -> Reply<()> {
    background(move || Settings::load().remove_root(&path)).await
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, on: bool) -> Reply<()> {
    let launch = app.autolaunch();
    if on {
        launch.enable()
    } else {
        launch.disable()
    }
    .map_err(|e| tr!("Non riesco a cambiare l'apertura al login: {e}"))
}

/// Accende (`setup`, che chiede conferma) o spegne (`uninstall`) ghswitch. Restituisce lo stato nuovo.
#[tauri::command]
pub async fn set_active(app: AppHandle, on: bool) -> Reply<bool> {
    change(&app, move || {
        if on {
            cli(&home(), &["setup"])?;
        } else {
            cli(&home(), &["uninstall"])?;
        }
        Ok(api::overview()?.active)
    })
    .await
}

#[tauri::command]
pub async fn repair(app: AppHandle) -> Reply<()> {
    change(&app, api::repair).await
}

// ------------------------------------------------------------- sistema

#[tauri::command]
pub async fn choose_folder(app: AppHandle, title: String) -> Reply<Option<PathBuf>> {
    background(move || {
        Ok(app
            .dialog()
            .file()
            .set_title(title)
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok()))
    })
    .await
}

const TOKEN_URL: &str =
    "https://github.com/settings/tokens/new?scopes=repo,read:org&description=ghswitch";

/// Pagine di GitHub che l'app può aprire nel browser: solo queste, mai un indirizzo dall'interfaccia.
#[tauri::command]
pub fn open_github(app: AppHandle, page: String) -> Reply<()> {
    let url = match page.as_str() {
        "new-token" => TOKEN_URL.to_string(),
        "tokens" => "https://github.com/settings/tokens".to_string(),
        // `proprietario/nome/settings`: le impostazioni del repo.
        page if page.strip_suffix("/settings").is_some_and(is_repo_name) => {
            format!("https://github.com/{page}")
        }
        repo if is_repo_name(repo) => format!("https://github.com/{repo}"),
        _ => return Err(ts!("Pagina non valida.").into()),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| tr!("Non riesco ad aprire il browser: {e}"))
}

/// La pagina di una versione nuova, com'è arrivata da `new_version`.
#[tauri::command]
pub fn open_download(app: AppHandle, page: String) -> Reply<()> {
    match page.strip_prefix("https://github.com/") {
        Some(repo) => open_github(app, repo.to_string()),
        None => Err(ts!("Pagina non valida.").into()),
    }
}

fn is_repo_name(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    s.split_once('/').is_some_and(|(o, r)| ok(o) && ok(r))
}

#[tauri::command]
pub fn reveal(app: AppHandle, path: PathBuf) -> Reply<()> {
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| tr!("Non riesco ad aprire la cartella: {e}"))
}

/// Mostra la finestra su una schermata (`projects`, `github`, `accounts`, `settings`).
pub fn show_page(app: &AppHandle, page: &str) {
    gui::show(app);
    let _ = app.emit("page", page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_repo_names_become_github_addresses() {
        assert!(is_repo_name("devstudio/vetrina.it"));
        for bad in [
            "",
            "a",
            "a/",
            "a/b/c",
            "a/..",
            "a/b?x",
            "@evil.com/x",
            "a/b#c",
        ] {
            assert!(!is_repo_name(bad), "{bad}");
        }
    }
}
