//! L'icona nella barra: ultimo progetto usato con il suo account, account, apri, esci.

use crate::{actions, gui};
use ghswitch::api::{self, ProjectView};
use ghswitch::lang::{tr, ts};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, Wry};

const ID: &str = "ghswitch";
const EVERY: Duration = Duration::from_secs(15);

/// I progetti dell'ultima ricerca: per sapere qual è stato usato per ultimo senza rileggere il disco.
#[derive(Default)]
pub struct Recent {
    paths: Mutex<Vec<PathBuf>>,
    shown: Mutex<Option<State>>,
}

impl Recent {
    pub fn replace(&self, list: &[ProjectView]) {
        *lock(&self.paths) = list.iter().map(|p| PathBuf::from(&p.path)).collect();
    }

    pub fn forget(&self, project: &Path) {
        lock(&self.paths).retain(|p| p != project);
    }

    fn latest(&self) -> Option<PathBuf> {
        lock(&self.paths)
            .iter()
            .max_by_key(|p| api::last_used(p))
            .cloned()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(PartialEq, Clone)]
struct State {
    accounts: Vec<(String, String)>,
    active: bool,
    /// Percorso, nome, account, scelto a mano.
    project: Option<(PathBuf, String, Option<String>, bool)>,
}

fn read(recent: Option<PathBuf>) -> State {
    let overview = api::overview().ok();
    let project = recent.and_then(|p| api::project(&p).ok()).map(|p| {
        (
            PathBuf::from(p.path),
            p.name,
            p.account,
            p.reason == "explicit",
        )
    });
    State {
        active: overview.as_ref().is_some_and(|o| o.active),
        accounts: overview
            .map(|o| {
                o.accounts
                    .into_iter()
                    .map(|a| (a.name, a.commit_email))
                    .collect()
            })
            .unwrap_or_default(),
        project,
    }
}

fn menu(app: &AppHandle, s: &State) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, on: bool| MenuItem::with_id(app, id, text, on, None::<&str>);
    let menu = Menu::new(app)?;
    if s.accounts.is_empty() {
        menu.append(&item("page:accounts", ts!("Aggiungi un account…"), true)?)?;
    } else {
        if let Some((_, name, account, explicit)) = &s.project {
            let who = account.as_deref().unwrap_or(ts!("nessun account"));
            menu.append(&item("latest", &tr!("{name} usa {who}"), false)?)?;
            let mut choices: Vec<CheckMenuItem<Wry>> = Vec::new();
            for (a, _) in &s.accounts {
                let on = account.as_ref() == Some(a);
                choices.push(CheckMenuItem::with_id(
                    app,
                    format!("use:{a}"),
                    a,
                    true,
                    on,
                    None::<&str>,
                )?);
            }
            let auto = item("auto", ts!("Scegli in automatico"), *explicit)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let mut refs: Vec<&dyn IsMenuItem<Wry>> =
                choices.iter().map(|c| c as &dyn IsMenuItem<Wry>).collect();
            refs.push(&sep);
            refs.push(&auto);
            menu.append(&Submenu::with_items(
                app,
                ts!("Cambia account"),
                true,
                &refs,
            )?)?;
            menu.append(&PredefinedMenuItem::separator(app)?)?;
        }
        if !s.active {
            menu.append(&item(
                "page:settings",
                ts!("ghswitch non è attivo: attivalo…"),
                true,
            )?)?;
        }
        for (name, email) in &s.accounts {
            menu.append(&item(
                &format!("account:{name}"),
                &format!("{name} ({email})"),
                true,
            )?)?;
        }
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&item("open", ts!("Apri ghswitch"), true)?)?;
    menu.append(&item("quit", ts!("Esci"), true)?)?;
    Ok(menu)
}

fn update(app: &AppHandle) {
    let recent = app.state::<Recent>();
    let state = read(recent.latest());
    if lock(&recent.shown).as_ref() == Some(&state) {
        return; // non si tocca un menu che potrebbe essere aperto
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(tray) = handle.tray_by_id(ID) else {
            return;
        };
        if let Ok(m) = menu(&handle, &state)
            && tray.set_menu(Some(m)).is_ok()
        {
            *lock(&handle.state::<Recent>().shown) = Some(state);
        }
    });
}

/// Aggiorna il menu in un altro thread.
pub fn refresh(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || update(&app));
}

/// Rifà il menu anche se account e progetto sono gli stessi: è cambiata la lingua.
pub fn redraw(app: &AppHandle) {
    *lock(&app.state::<Recent>().shown) = None;
    refresh(app);
}

fn change_latest(app: &AppHandle, account: Option<String>) {
    // Il progetto mostrato nel menu, non quello più recente adesso.
    let path = lock(&app.state::<Recent>().shown)
        .as_ref()
        .and_then(|s| s.project.as_ref().map(|p| p.0.clone()));
    let Some(path) = path else { return };
    let app = app.clone();
    std::thread::spawn(move || {
        let result = crate::install::ensure_stable()
            .and_then(|()| api::set_project_account(Path::new(&path), account.as_deref()));
        // Il segno di spunta è già cambiato da solo: il menu va rifatto comunque.
        *lock(&app.state::<Recent>().shown) = None;
        update(&app);
        match result {
            Ok(()) => {
                let _ = app.emit("changed", ());
            }
            Err(e) => {
                gui::show(&app);
                let _ = app.emit("problem", format!("{e:#}"));
            }
        }
    });
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let empty = State {
        accounts: Vec::new(),
        active: false,
        project: None,
    };
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id(ID)
        .icon_templated(icon)
        .tooltip("ghswitch")
        .menu(&menu(app, &empty)?)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open" => gui::show(app),
                "quit" => app.exit(0),
                "auto" => change_latest(app, None),
                _ => {
                    if let Some(name) = id.strip_prefix("use:") {
                        change_latest(app, Some(name.to_string()));
                    } else if let Some(page) = id.strip_prefix("page:") {
                        actions::show_page(app, page);
                    } else if id.starts_with("account:") {
                        actions::show_page(app, "accounts");
                    }
                }
            }
        })
        .build(app)?;
    let app = app.clone();
    std::thread::spawn(move || {
        // Prima ricerca dei progetti: solo con degli account (senza, l'app non deve ancora leggere niente).
        let has_accounts = || api::overview().is_ok_and(|o| !o.accounts.is_empty());
        if has_accounts() {
            if let Ok(list) = ghswitch::settings::Settings::load().projects() {
                app.state::<Recent>().replace(&list);
            }
        }
        loop {
            update(&app);
            std::thread::sleep(EVERY);
        }
    });
    Ok(())
}
