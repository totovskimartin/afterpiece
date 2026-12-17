use std::sync::Arc;

use anyhow::{anyhow, Result};
use tauri::menu::{Menu, MenuEvent, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

use crate::capture::engine::Engine;

const TRAY_ARG: &str = "--tray";

pub fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let launch = app.autolaunch();
    let current = launch.is_enabled().unwrap_or(false);
    if enabled == current {
        return Ok(());
    }
    if enabled {
        launch.enable().map_err(|e| e.to_string())
    } else {
        launch.disable().map_err(|e| e.to_string())
    }
}

pub fn install(app: &tauri::App, engine: Arc<Engine>) -> Result<()> {
    if let Err(err) = apply_autostart(app.handle(), engine.snapshot_settings().start_with_windows) {
        eprintln!("autostart: {err}");
    }

    let show = MenuItem::with_id(app, "show", "Open Afterpiece", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Afterpiece", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| anyhow!("window icon missing"))?;

    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("Afterpiece")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match menu_id(&event) {
            "show" => reveal(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if left_click(&event) {
                reveal(tray.app_handle());
            }
        })
        .build(app)?;

    let window = app
        .get_webview_window("main")
        .ok_or_else(|| anyhow!("main window missing"))?;
    let app_handle = app.handle().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            if engine.snapshot_settings().close_to_tray {
                api.prevent_close();
                hide_main(&app_handle);
            } else if let Some(overlay) = app_handle.get_webview_window("overlay") {
                let _ = overlay.destroy();
            }
        }
    });

    if std::env::args().any(|arg| arg == TRAY_ARG) {
        let _ = window.hide();
    }
    #[cfg(windows)]
    hide_from_capture(&window);

    Ok(())
}

#[cfg(windows)]
fn hide_from_capture(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};

    let Ok(raw) = window.hwnd() else {
        return;
    };
    let bits: isize = unsafe { std::mem::transmute_copy(&raw) };
    let hwnd = HWND(bits as *mut std::ffi::c_void);
    unsafe {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    }
}

fn menu_id(event: &MenuEvent) -> &str {
    event.id().as_ref()
}

fn left_click(event: &TrayIconEvent) -> bool {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => true,
        _ => false,
    }
}

fn hide_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

fn reveal(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
