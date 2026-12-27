//! L'app vera e propria: finestra principale e icona nella barra.

use crate::{actions, install, tray};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

/// Avvio al login: solo l'icona nella barra, senza aprire la finestra.
pub const HIDDEN_FLAG: &str = "--nascosta";

const MAIN: &str = "main";

fn set_in_dock(app: &AppHandle, visible: bool) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(if visible {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    });
    #[cfg(not(target_os = "macos"))]
    let _ = (app, visible);
}

pub fn show(app: &AppHandle) {
    set_in_dock(app, true);
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn run(visible: bool) {
    ghswitch::actor::forget_agent();
    install::extend_path();
    if let Err(e) = install::register() {
        eprintln!("{e:#}");
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_FLAG]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(tray::Recent::default())
        .manage(actions::BackupStop::default())
        .invoke_handler(tauri::generate_handler![
            actions::language,
            actions::set_language,
            actions::overview,
            actions::check_token,
            actions::add_account,
            actions::owner_choices,
            actions::rename_repo,
            actions::rename_folder,
            actions::update_account,
            actions::commit,
            actions::push,
            actions::pull,
            actions::conflicts,
            actions::resolve,
            actions::end_merge,
            actions::look,
            actions::discard,
            actions::history,
            actions::undo_commit,
            actions::revert_commit,
            actions::repo_details,
            actions::edit_repo,
            actions::invite,
            actions::remove_person,
            actions::cancel_invite,
            actions::delete_repo,
            actions::new_version,
            actions::branches,
            actions::create_branch,
            actions::switch_branch,
            actions::merge_branch,
            actions::delete_branch,
            actions::init_project,
            actions::replace_token,
            actions::token_status,
            actions::set_default,
            actions::remove_account,
            actions::assign_owner,
            actions::projects,
            actions::hide_project,
            actions::hide_repo,
            actions::connect_agent,
            actions::project,
            actions::set_project_account,
            actions::fix_identity,
            actions::use_https,
            actions::old_emails,
            actions::fix_old_emails,
            actions::install_hooks,
            actions::change_owner,
            actions::create_repo,
            actions::new_repo,
            actions::noreply_email,
            actions::github_repos,
            actions::can_push,
            actions::make_mine,
            actions::clone_repo,
            actions::settings,
            actions::rules,
            actions::save_rules,
            actions::forget_approvals,
            actions::activity,
            actions::backups,
            actions::choose_backup,
            actions::backup_secrets,
            actions::backup_plan,
            actions::backup_include,
            actions::back_up,
            actions::stop_backup,
            actions::show_backup,
            actions::add_root,
            actions::remove_root,
            actions::set_autostart,
            actions::set_no_ai,
            actions::set_active,
            actions::repair,
            actions::choose_folder,
            actions::open_github,
            actions::open_download,
            actions::reveal,
        ])
        .setup(move |app| {
            let window = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()));
            // I pulsanti della finestra stanno sulla barra laterale, senza una barra del titolo.
            #[cfg(target_os = "macos")]
            let window = window
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                .hidden_title(true)
                .traffic_light_position(tauri::LogicalPosition::new(20.0, 26.0));
            window
                .title("ghswitch")
                .inner_size(980.0, 680.0)
                .min_inner_size(720.0, 480.0)
                .visible(visible)
                .build()?;
            set_in_dock(app.handle(), visible);
            tray::create(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // La X nasconde: l'app resta nella barra. Si esce da «Esci».
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                set_in_dock(window.app_handle(), false);
            }
        })
        .build(crate::context())
        .expect("l'app non si avvia");
    app.run(|app, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            show(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
