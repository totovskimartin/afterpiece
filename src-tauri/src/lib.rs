mod capture;
mod commands;
mod detect;
mod hotkeys;
mod icon;
mod models;
#[cfg(windows)]
mod overlay;
mod playback;
mod recordings;
#[cfg(desktop)]
mod session;
mod settings;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use capture::engine::{self, Engine};
use tauri::Manager;
use commands::{
    close_playback, delete_recordings, desktop_preview, get_settings, get_status, list_capture_sources,
    list_recordings, open_path,
    clip_frames, open_playback, open_save_folder, playback_audio, playback_frames, preview_frames, save_clip, show_in_folder,
    trim_clip,
    save_settings,
    select_capture_source, start_recording, stop_recording,
};
use models::Hotkeys;

/// Lets the clip player load files from the save folder. The config only
/// allows the usual user folders on the system drive, so a save folder
/// elsewhere (another drive, say) must be allowed when it is set.
pub(crate) fn allow_clip_folder(app: &tauri::AppHandle, folder: &str) {
    if folder.trim().is_empty() {
        return;
    }
    if let Err(err) = app.asset_protocol_scope().allow_directory(folder, true) {
        eprintln!("clip folder {folder} not allowed for playback: {err}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut loaded = settings::load();
    let normalized = hotkeys::canonicalize(&loaded.hotkeys).unwrap_or_default();
    if normalized != loaded.hotkeys {
        loaded.hotkeys = normalized;
        let _ = settings::save(&loaded);
    } else {
        loaded.hotkeys = normalized;
    }
    let _ = settings::ensure_save_folder(std::path::Path::new(&loaded.save_folder));
    let engine = Engine::new(loaded);

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--tray"]),
        ));
    }

    builder
        .manage(Arc::clone(&engine))
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_settings,
            save_settings,
            list_recordings,
            delete_recordings,
            desktop_preview, list_capture_sources,
            select_capture_source,
            start_recording,
            stop_recording,
            save_clip,
            clip_frames,
            trim_clip,
            open_path,
            show_in_folder,
            open_save_folder,
            open_playback,
            playback_frames,
            playback_audio,
            preview_frames,
            close_playback,
        ])
        .setup(move |app| {
            allow_clip_folder(app.handle(), &engine.snapshot_settings().save_folder);
            #[cfg(desktop)]
            session::install(app, Arc::clone(&engine))?;
            #[cfg(windows)]
            overlay::install(app)?;
            engine::spawn(app.handle().clone(), Arc::clone(&engine));

            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::{Builder, ShortcutState};

                let handle = app.handle().clone();
                let engine_hotkeys = Arc::clone(&engine);
                let hotkey_held = Arc::new(AtomicBool::new(false));
                let current = engine_hotkeys.snapshot_settings().hotkeys;
                let mut builder = Builder::new().with_shortcuts([current.save.as_str(), current.save_again.as_str()]);
                if builder.is_err() {
                    builder = Builder::new().with_shortcuts([current.save.as_str()]);
                }
                if builder.is_err() {
                    let mut fallback = engine_hotkeys.snapshot_settings();
                    fallback.hotkeys = Hotkeys::default();
                    let _ = engine_hotkeys.update_settings(fallback);
                    builder = Builder::new().with_shortcuts(["F8"]);
                }
                app.handle().plugin(
                    builder?
                        .with_handler(move |_, shortcut, event| {
                            if event.state == ShortcutState::Released {
                                hotkey_held.store(false, Ordering::SeqCst);
                                return;
                            }
                            if event.state != ShortcutState::Pressed {
                                return;
                            }
                            let Some(seconds) = hotkeys::seconds_for(
                                shortcut,
                                &engine_hotkeys.snapshot_settings().hotkeys,
                            ) else {
                                return;
                            };
                            // Windows repeats the hotkey while it is held. One hold saves one clip.
                            if hotkey_held.swap(true, Ordering::SeqCst) {
                                eprintln!("hotkey {shortcut:?}: ignored, still held from the last press");
                                return;
                            };
                            let app = handle.clone();
                            let engine = Arc::clone(&engine_hotkeys);
                            // In game nobody sees a dialog; leave the reason where the app shows it.
                            match engine::save_and_emit(&app, &engine, seconds, "hotkey") {
                                Ok(rec) => eprintln!("hotkey: saved {}", rec.path),
                                Err(err) => {
                                    eprintln!("hotkey: not saved: {err:#}");
                                    engine.report_error(format!("{err:#}"));
                                }
                            }
                        })
                        .build(),
                )?;
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Afterpiece")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                let close_to_tray = app
                    .try_state::<Arc<Engine>>()
                    .map(|engine| engine.snapshot_settings().close_to_tray)
                    .unwrap_or(true);
                if code.is_none() && close_to_tray {
                    api.prevent_exit();
                }
            }
        });
}
