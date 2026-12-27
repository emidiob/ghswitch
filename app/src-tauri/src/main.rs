//! ghswitch con le finestre.
//!
//! Un solo eseguibile per tutto: con argomenti è il comando `ghswitch` (lo lanciano git e gli hook),
//! con `--ask` mostra una sola domanda, senza argomenti apre l'app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod ask;
mod gui;
mod install;
mod tray;

fn main() {
    let first = std::env::args_os().nth(1);
    match first.as_deref().and_then(|a| a.to_str()) {
        None if first.is_none() => gui::run(true),
        Some(gui::HIDDEN_FLAG) => gui::run(false),
        Some(ghswitch::prompt::ASK_FLAG) => ask::run(),
        Some("mcp") => {
            install::extend_path(); // Claude e simili lo avviano con un PATH minimo
            ghswitch::cli::main()
        }
        _ => ghswitch::cli::main(),
    }
}

/// Configurazione e risorse di Tauri: la macro si può espandere una volta sola.
fn context() -> tauri::Context {
    tauri::generate_context!()
}
