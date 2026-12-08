//! The tray (plan P2.1): Open office, Pause / resume all, Quit app, Quit service. It stays
//! when the window is closed (ADR-0020).

use std::time::Duration;

use office_protocol::ClientCommand;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Wry};

use crate::wire::Wire;
use crate::{Shell, notify, show_main};

const CLIENT: &str = concat!("desktop-tray/", env!("CARGO_PKG_VERSION"));
const TRAY_ID: &str = "office";

/// The menu item whose label follows the office's run state.
pub struct TrayItems {
    run: MenuItem<Wry>,
}

pub fn build(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open office", true, None::<&str>)?;
    let run = MenuItem::with_id(app, "run", "Pause all", true, None::<&str>)?;
    let quit_app = MenuItem::with_id(app, "quit-app", "Quit app", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "quit-service", "Quit service", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &PredefinedMenuItem::separator(app)?,
            &run,
            &PredefinedMenuItem::separator(app)?,
            &quit_app,
            &stop,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("AI Office")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "run" => toggle_run(app),
            "quit-app" => app.exit(0),
            "quit-service" => stop_service(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(TrayItems { run });
    Ok(())
}

/// Shows "Pause all" while the office runs and "Resume all" while it is paused.
pub fn set_running(app: &AppHandle, running: bool) {
    if let Some(shell) = app.try_state::<Shell>() {
        shell.set_running(running);
    }
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items
            .run
            .set_text(if running { "Pause all" } else { "Resume all" });
    }
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(if running {
            "AI Office"
        } else {
            "AI Office · paused"
        }));
    }
}

/// Pauses a running office or resumes a paused one, asking the daemon for the current state.
fn toggle_run(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let outcome = (|| -> Result<bool, String> {
            let shell = app.state::<Shell>();
            let endpoint = shell
                .service
                .probe()
                .ok_or_else(|| "The office service is not running.".to_owned())?;
            let mut wire = Wire::connect(&endpoint, CLIENT)?;
            let running = wire.snapshot(Duration::from_secs(5))?.running;
            let command = if running {
                ClientCommand::PauseAll { project_id: None }
            } else {
                ClientCommand::ResumeAll { project_id: None }
            };
            wire.command(command, Duration::from_secs(5))?;
            wire.close();
            Ok(!running)
        })();
        match outcome {
            Ok(running) => set_running(&app, running),
            Err(e) => notify(&app, "Could not pause or resume the office", &e),
        }
    });
}

fn stop_service(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = app.state::<Shell>().service.shutdown() {
            notify(&app, "The office service is still running", &e);
        }
    });
}
