//! Le azioni che l'interfaccia può chiedere. Ognuna restituisce i dati o un messaggio d'errore da mostrare.

use crate::{gui, install, settings::Settings, tray};
use anyhow::{Context, Result, bail};
use ghswitch::api::{
    self, AccountEdit, EditOutcome, Overview, OwnerChoice, ProjectView, RepoList, TokenCheck,
};
use ghswitch::authors::{Fixed, OldEmails};
use ghswitch::branches::{self, Branches};
use ghswitch::lang::{self, tr, ts};
use ghswitch::work;
use ghswitch::{prompt, signatures};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// Lancia un comando di ghswitch (lo stesso del terminale); le sue domande si aprono in una finestra.
/// `false` se l'utente ha risposto di no o ha chiuso una domanda.
fn cli(dir: &Path, args: &[&str]) -> Result<bool> {
    let mut cmd = Command::new(install::exe()?);
    ghswitch::git::no_console(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(dir)
        .env("GHSWITCH_ASK", "window")
        .stdin(Stdio::null())
        .output()
        .with_context(|| tr!("Non riesco ad avviare ghswitch"))?;
    if out.status.success() {
        return Ok(!cancelled(&String::from_utf8_lossy(&out.stdout)));
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim();
    let err = err.strip_prefix(ts!("Errore: ")).unwrap_or(err);
    if err == prompt::cancelled() {
        return Ok(false);
    }
    bail!("{err}")
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// `true` se l'utente ha detto no a una delle domande del comando.
fn cancelled(output: &str) -> bool {
    output.lines().any(|l| l.starts_with(prompt::cancelled()))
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
    let list = background(|| api::projects(&Settings::load().effective_roots())).await?;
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

/// Senza ghswitch attivo git userebbe firma e accesso di prima: meglio non fare niente.
fn ensure_active() -> Result<()> {
    if !api::overview()?.active {
        bail!(
            "{}",
            tr!("Prima attiva ghswitch: altrimenti git userebbe l'account sbagliato.")
        );
    }
    Ok(())
}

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

#[tauri::command]
pub async fn pull(app: AppHandle, path: PathBuf) -> Reply<usize> {
    change(&app, move || {
        ensure_active()?;
        work::pull(&path)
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

/// Unisce `name` nel ramo attuale o, con `into`, il ramo attuale in `name`.
#[tauri::command]
pub async fn merge_branch(app: AppHandle, path: PathBuf, name: String, into: bool) -> Reply<usize> {
    change(&app, move || {
        ensure_active()?;
        if into {
            branches::merge_into(&path, &name)
        } else {
            branches::merge(&path, &name)
        }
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
    background(api::github_repos).await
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
        Ok(done.then_some(dest))
    })
    .await
}

// ------------------------------------------------------------- impostazioni

#[derive(Serialize)]
pub struct SettingsView {
    roots: Vec<PathBuf>,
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
        Ok(SettingsView {
            roots: Settings::load().roots,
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
        repo if is_repo_name(repo) => format!("https://github.com/{repo}"),
        _ => return Err(ts!("Pagina non valida.").into()),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| tr!("Non riesco ad aprire il browser: {e}"))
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

    #[test]
    fn a_refused_question_is_not_a_success() {
        assert!(cancelled("Annullato. Nessuna modifica."));
        assert!(!cancelled("Prima: x\nOra: y"));
    }
}
