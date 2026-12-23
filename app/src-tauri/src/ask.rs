//! `--ask`: una sola domanda in una finestrella. Richiesta JSON su stdin, risposta JSON su stdout.
//! Esce con un codice diverso da 0 se non riesce a mostrarla: chi chiede passa alle finestre di sistema.

use ghswitch::prompt::{AskReply, AskRequest};
use ghswitch::waiting;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

const BAD_REQUEST: i32 = 2;
const NOT_SHOWN: i32 = 3;
/// Oltre questo tempo la finestra non si è caricata: meglio la finestra di sistema che un push appeso.
const LOAD_TIMEOUT: Duration = Duration::from_secs(8);

struct Pending {
    request: AskRequest,
    shown: AtomicBool,
}

fn finish(reply: &AskReply) -> ! {
    let body = serde_json::to_vec(reply).unwrap_or_default();
    let mut out = std::io::stdout();
    let ok = out.write_all(&body).and_then(|()| out.flush()).is_ok();
    std::process::exit(if ok { 0 } else { NOT_SHOWN })
}

#[tauri::command]
fn ask_request(app: tauri::AppHandle, state: tauri::State<'_, Pending>) -> AskRequest {
    state.shown.store(true, Ordering::SeqCst);
    if let Some(w) = app.get_webview_window("ask") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    state.request.clone()
}

#[tauri::command]
fn ask_reply(reply: AskReply) {
    finish(&reply)
}

#[tauri::command]
fn ask_origin() -> waiting::Origin {
    waiting::origin()
}

/// Rimette davanti la finestra quando qualcuno tocca il suo file (`waiting::bring_to_front`).
fn follow_mark(app: tauri::AppHandle) {
    let Some(file) = std::env::var_os(waiting::MARK_VAR) else {
        return;
    };
    let changed = move || std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    std::thread::spawn(move || {
        let mut seen = changed();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = changed();
            if now.is_some() && now != seen {
                seen = now;
                if let Some(w) = app.get_webview_window("ask") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
        }
    });
}

/// Altezza adatta al testo, per non aprire una finestra mezza vuota o con lo scorrimento.
fn height(req: &AskRequest) -> f64 {
    let (title, rows) = match req {
        AskRequest::Choose { title, items } | AskRequest::ChooseMany { title, items, .. } => {
            (title, items.len())
        }
        AskRequest::Confirm { title, .. } => (title, 1),
        AskRequest::Input { title } => (title, 1),
    };
    let lines: usize = title.lines().map(|l| l.chars().count() / 58 + 1).sum();
    (145.0 + lines as f64 * 22.0 + rows as f64 * 40.0).clamp(200.0, 680.0)
}

pub fn run() {
    let mut body = Vec::new();
    let request = std::io::stdin()
        .read_to_end(&mut body)
        .ok()
        .and_then(|_| serde_json::from_slice::<AskRequest>(&body).ok());
    let Some(request) = request else {
        std::process::exit(BAD_REQUEST)
    };
    let height = height(&request);
    let result = tauri::Builder::default()
        .manage(Pending {
            request,
            shown: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            crate::actions::language,
            ask_request,
            ask_reply,
            ask_origin
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let window = WebviewWindowBuilder::new(app, "ask", WebviewUrl::App("ask.html".into()));
            #[cfg(target_os = "macos")]
            let window = window
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true);
            window
                .title("ghswitch")
                .inner_size(500.0, height)
                .min_inner_size(420.0, 200.0)
                .center()
                .always_on_top(true)
                // Anche se si sta lavorando in un'altra scrivania.
                .visible_on_all_workspaces(true)
                .minimizable(false)
                .maximizable(false)
                .visible(false)
                .build()?;
            follow_mark(app.handle().clone());
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(LOAD_TIMEOUT);
                if !handle.state::<Pending>().shown.load(Ordering::SeqCst) {
                    std::process::exit(NOT_SHOWN);
                }
            });
            Ok(())
        })
        .on_window_event(|_, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                finish(&AskReply::Cancelled);
            }
        })
        .build(crate::context());
    match result {
        // Cmd+Q o qualunque altra uscita senza risposta: annullato.
        Ok(app) => app.run(|_, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                finish(&AskReply::Cancelled);
            }
        }),
        Err(_) => std::process::exit(NOT_SHOWN),
    }
}
