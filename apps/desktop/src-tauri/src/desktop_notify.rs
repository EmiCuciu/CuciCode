//! System notifications from the UI. On Windows a click on one brings the main window to the front.

use tauri::AppHandle;

use cucicode_core::error::AppResult;

const MAIN_WINDOW: &str = "main";

/// Shows a system notification; on Windows a click on it shows and focuses the main window.
#[tauri::command]
#[specta::specta]
pub async fn notify_user(app: AppHandle, title: String, body: String) -> AppResult<()> {
    show(app, title, body);
    Ok(())
}

#[cfg(windows)]
fn show(app: AppHandle, title: String, body: String) {
    use tauri::Manager;
    use tauri_winrt_notification::Toast;
    std::thread::spawn(move || {
        let bring_forward = move |_: Option<String>| {
            if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
                for result in [window.unminimize(), window.show(), window.set_focus()] {
                    if let Err(error) = result {
                        log::warn!("bringing the window forward failed: {error}");
                    }
                }
            }
            Ok(())
        };
        if let Err(error) = Toast::new(Toast::POWERSHELL_APP_ID).title(&title).text1(&body).on_activated(bring_forward).show() {
            log::warn!("showing a notification failed: {error}");
        }
    });
}

#[cfg(not(windows))]
fn show(app: AppHandle, title: String, body: String) {
    use tauri_plugin_notification::NotificationExt;
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        log::warn!("showing a notification failed: {error}");
    }
}
