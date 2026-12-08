//! Thin desktop client shell (`docs/technical_prd.md` §8; `docs/implementation_plan.md` P2.1).
//!
//! - Finds the office service, starting `office-daemon` detached when it is not running, and
//!   hands its endpoint to the webview (`daemon_endpoint`).
//! - A tray with Open office, Pause / resume all, Quit app and Quit service.
//! - Closing the window destroys the webview and keeps the tray (ADR-0020); a relay thread
//!   then turns "needs you" alerts into notifications.
//! - Plugins: dialog, notification, opener, single-instance, window-state. The CSP and the
//!   capabilities are in `tauri.conf.json` and `capabilities/` (ADR-0027).

mod control;
mod daemon;
mod home;
mod relay;
mod tray;
mod wire;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use office_protocol::ClientCommand;
use tauri::window::Color;
use tauri::{
    AppHandle, Manager, RunEvent, Theme, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;

use daemon::{Endpoint, Service};
use home::Home;
use relay::Relay;

/// The one window (`tauri.conf.json`).
const MAIN: &str = "main";
const CLIENT: &str = concat!("desktop-shell/", env!("CARGO_PKG_VERSION"));

/// The canvas colours (tokens.css `--canvas`), painted before the webview draws anything.
const DAY_CANVAS: Color = Color(0xF4, 0xF3, 0xEF, 0xFF);
const NIGHT_CANVAS: Color = Color(0x0F, 0x11, 0x15, 0xFF);

/// What the shell keeps between windows.
pub struct Shell {
    service: Service,
    relay: Relay,
    /// "Keep working after I close the window" (Settings), as the webview last reported it.
    keep_working: AtomicBool,
    running: AtomicBool,
    /// The theme the webview last drew, for the next window's first paint.
    night: AtomicBool,
    /// Where `night` is remembered across launches.
    window_file: Option<PathBuf>,
    /// A pause sent as the window closed; exiting waits for it briefly.
    pausing: Mutex<Option<mpsc::Receiver<()>>>,
}

impl Shell {
    fn set_running(&self, running: bool) {
        self.running.store(running, Ordering::SeqCst);
    }

    fn paint(&self, window: &WebviewWindow) {
        let color = if self.night.load(Ordering::SeqCst) {
            NIGHT_CANVAS
        } else {
            DAY_CANVAS
        };
        let _ = window.set_background_color(Some(color));
    }

    fn set_night(&self, app: &AppHandle, night: bool) {
        if self.night.swap(night, Ordering::SeqCst) == night {
            return;
        }
        if let Some(window) = app.get_webview_window(MAIN) {
            self.paint(&window);
        }
        if let Some(file) = &self.window_file {
            let _ = write_window_file(file, night);
        }
    }

    /// Waits up to `limit` for a pause still on its way to the daemon.
    fn finish_pending(&self, limit: Duration) {
        let pending = self
            .pausing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(done) = pending {
            let _ = done.recv_timeout(limit);
        }
    }
}

fn read_window_file(file: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()?
        .get("night")?
        .as_bool()
}

fn write_window_file(file: &Path, night: bool) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, serde_json::json!({ "night": night }).to_string())
}

/// A system notification from the shell (the relay, tray errors).
pub fn notify(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("ai-office: notification failed: {e}");
    }
}

/// Brings the office to the front, opening the window again if it was closed.
pub fn show_main(app: &AppHandle) {
    let shell = app.state::<Shell>();
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    // The window was closed (ADR-0020): build it again; its webview takes over notifications,
    // and opening the office may start the service again after "Quit service".
    shell.relay.stop();
    shell.service.allow_start();
    let Some(config) = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .cloned()
    else {
        return;
    };
    match WebviewWindowBuilder::from_config(app, &config).and_then(|builder| builder.build()) {
        Ok(window) => {
            shell.paint(&window);
            let _ = window.set_focus();
        }
        Err(e) => eprintln!("ai-office: could not open the window: {e}"),
    }
}

/// Pauses the office when the window closes and the person did not ask it to keep working.
fn pause_on_close(app: &AppHandle) {
    let (done, wait) = mpsc::channel();
    *app.state::<Shell>()
        .pausing
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(wait);
    let app = app.clone();
    std::thread::spawn(move || {
        let outcome = (|| -> Result<(), String> {
            let endpoint = app
                .state::<Shell>()
                .service
                .probe()
                .ok_or_else(|| "the office service is not running".to_owned())?;
            let mut wire = wire::Wire::connect(&endpoint, CLIENT)?;
            wire.command(
                ClientCommand::PauseAll { project_id: None },
                Duration::from_secs(5),
            )?;
            wire.close();
            Ok(())
        })();
        match outcome {
            Ok(()) => tray::set_running(&app, false),
            Err(e) => eprintln!("ai-office: could not pause the office on close: {e}"),
        }
        let _ = done.send(());
    });
}

// ---- Commands the webview calls (see `lib/native.ts` and `data/endpoint.ts`) ------------------

/// The running daemon's endpoint, starting the daemon when nothing answers. `start` is set
/// when the person asked (Retry now), which also undoes an earlier "Quit service".
#[tauri::command]
async fn daemon_endpoint(app: AppHandle, start: Option<bool>) -> Result<Endpoint, String> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Shell>().service.ensure(start.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Asks where to save, then writes the text there. The webview never names a path itself.
#[tauri::command]
async fn save_text_file(
    app: AppHandle,
    file_name: String,
    contents: String,
    default_dir: Option<String>,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .set_title("Save file")
            .set_file_name(&file_name);
        if let Some(dir) = default_dir.filter(|d| Path::new(d).is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(choice) = dialog.blocking_save_file() else {
            return Ok(false);
        };
        let path = choice.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, contents)
            .map_err(|e| format!("Could not save {}: {e}", path.display()))?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Quit service" in Settings: stops the daemon until the person opens the office again.
#[tauri::command]
async fn quit_service(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<Shell>().service.shutdown())
        .await
        .map_err(|e| e.to_string())?
}

/// The webview keeps the shell in step: the tray's Pause / Resume label, what closing the
/// window does, and the colour of the next window's first paint.
#[tauri::command]
fn report_office_state(app: AppHandle, running: bool, keep_working: bool, night: bool) {
    let shell = app.state::<Shell>();
    shell.keep_working.store(keep_working, Ordering::SeqCst);
    tray::set_running(&app, running);
    shell.set_night(&app, night);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // First, so a second launch only brings the running one to the front.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            daemon_endpoint,
            save_text_file,
            quit_service,
            report_office_state
        ])
        .setup(|app| {
            let window_file = app
                .path()
                .app_config_dir()
                .ok()
                .map(|dir| dir.join("window.json"));
            let main = app.get_webview_window(MAIN);
            // Before the webview has drawn: the theme it drew last time, else the system's.
            let night = window_file
                .as_deref()
                .and_then(read_window_file)
                .unwrap_or_else(|| {
                    main.as_ref()
                        .and_then(|w| w.theme().ok())
                        .is_some_and(|t| t == Theme::Dark)
                });
            let shell = Shell {
                service: Service::new(Home::resolve()),
                relay: Relay::default(),
                keep_working: AtomicBool::new(true),
                running: AtomicBool::new(true),
                night: AtomicBool::new(night),
                window_file,
                pausing: Mutex::new(None),
            };
            if let Some(window) = &main {
                shell.paint(window);
            }
            app.manage(shell);
            tray::build(app)?;
            // Start the service now, while the webview loads; `daemon_endpoint` waits for it.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                if let Err(e) = handle.state::<Shell>().service.ensure(false) {
                    eprintln!("ai-office: {e}");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != MAIN || !matches!(event, WindowEvent::Destroyed) {
                return;
            }
            let app = window.app_handle();
            let shell = app.state::<Shell>();
            if !shell.keep_working.load(Ordering::SeqCst) && shell.running.load(Ordering::SeqCst) {
                pause_on_close(app);
            }
            shell.relay.start(app);
        })
        .build(tauri::generate_context!())
        .expect("error while building the AI Office client")
        .run(|app, event| match event {
            // The last window closed: keep the tray and the relay (ADR-0020).
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::Exit => app.state::<Shell>().finish_pending(Duration::from_secs(3)),
            _ => {}
        });
}
