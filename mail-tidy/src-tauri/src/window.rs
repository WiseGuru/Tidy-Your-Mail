//! Closing and opening the window while the app goes on receiving mail, its icon in the menu
//! bar or system tray, and notifications.

use crate::{app_update, background, contacts, store};
use mail_tidy_core::arrivals::Background;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, RunEvent, Window, WindowEvent};
use tauri_plugin_notification::NotificationExt;

const ICON: &str = "main";
/// Where the icon is, as people call it.
const PLACE: &str = if cfg!(target_os = "macos") { "menu bar" } else { "system tray" };

pub fn main_window_is_shown(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

/// `title` and `text` are shown as plain text. A notification has no buttons or links.
pub fn notify(app: &AppHandle, title: &str, text: &str) {
    // Someone may have turned them off for this app in the system's settings.
    let _ = app.notification().builder().title(title).body(text).show();
}

pub fn show(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show().and_then(|()| window.unminimize()).and_then(|()| window.set_focus());
        let _ = app.emit("window-shown", ());
    }
}

/// The icon has to be there before the window can be closed, or there would be no way back.
pub fn add_icon(app: &AppHandle) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::with_items(app, &[&item("open", "Open Mail Tidy")?, &item("check", "Check mail again")?, &item("quit", "Quit Mail Tidy")?])?;
    let mut icon = TrayIconBuilder::with_id(ICON).menu(&menu).tooltip("Mail Tidy").on_menu_event(|app, event| match event.id().as_ref() {
        "open" => show(app),
        "check" => {
            show(app);
            let _ = app.emit("check-mail", ());
        }
        "quit" => app.exit(0),
        _ => {}
    });
    if let Some(image) = app.default_window_icon() {
        icon = icon.icon(image.clone());
    }
    icon.build(app)?;
    show_icon(app, store(app).and_then(|s| s.background()).unwrap_or_default().keeps_running);
    Ok(())
}

fn show_icon(app: &AppHandle, shown: bool) {
    if let Some(icon) = app.tray_by_id(ICON) {
        let _ = icon.set_visible(shown);
    }
}

/// Whether closing the window should leave the app running.
fn keeps_running(app: &AppHandle) -> Result<Option<Background>, String> {
    let store = store(app)?;
    let choices = store.background()?;
    Ok((choices.keeps_running && !store.list()?.is_empty()).then_some(choices))
}

pub fn on_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    let app = window.app_handle();
    // If the choice can't be read, the window closes as any other does.
    let Ok(Some(choices)) = keeps_running(app) else { return };
    if window.hide().is_err() {
        return;
    }
    api.prevent_close();
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    // Secrets found in contacts stay in memory only while the window is open.
    let app = app.clone();
    std::thread::spawn(move || {
        app.state::<contacts::Found>().lock().clear();
        let _ = app.emit("contacts-forgotten", ());
        if !choices.told {
            notify(&app, "Mail Tidy is still running", &format!("It goes on receiving mail. To quit, click its icon in the {PLACE}."));
            let _ = store(&app).and_then(|s| s.change_background(|b| b.told = true));
        }
    });
}

pub fn on_run(app: &AppHandle, event: RunEvent) {
    if let RunEvent::Exit = event {
        app_update::on_quit(app);
    }
    #[cfg(target_os = "macos")]
    if let RunEvent::Reopen { has_visible_windows: false, .. } = event {
        show(app);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, event);
}

#[tauri::command]
pub async fn background_choices(app: AppHandle) -> Result<Background, String> {
    background(move || store(&app)?.background()).await
}

#[tauri::command]
pub async fn save_background_choices(app: AppHandle, keeps_running: bool, notifies: bool) -> Result<(), String> {
    background(move || {
        store(&app)?.change_background(|b| (b.keeps_running, b.notifies) = (keeps_running, notifies))?;
        show_icon(&app, keeps_running);
        Ok(())
    })
    .await
}
