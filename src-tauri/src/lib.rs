mod capture;
mod commands;
mod detect;
mod icon;
mod models;
mod playback;
mod recordings;
mod settings;

use std::sync::Arc;

use capture::engine::{self, Engine};
use commands::{
    close_playback, get_settings, get_status, list_recordings, open_path, open_playback,
    open_save_folder, playback_audio, playback_frames, save_clip, save_settings,
};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let loaded = settings::load();
    let _ = settings::ensure_save_folder(std::path::Path::new(&loaded.save_folder));
    let engine = Engine::new(loaded);

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Arc::clone(&engine))
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_settings,
            save_settings,
            list_recordings,
            save_clip,
            open_path,
            open_save_folder,
            open_playback,
            playback_frames,
            playback_audio,
            close_playback,
        ])
        .setup(move |app| {
            engine::spawn(app.handle().clone(), Arc::clone(&engine));

            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::{Builder, Code, Modifiers, ShortcutState};

                let handle = app.handle().clone();
                let engine_hotkeys = Arc::clone(&engine);
                app.handle().plugin(
                    Builder::new()
                        .with_shortcuts(["F8", "F9", "F10"])?
                        .with_handler(move |_, shortcut, event| {
                            if event.state != ShortcutState::Pressed {
                                return;
                            }
                            let seconds = if shortcut.matches(Modifiers::empty(), Code::F8) {
                                15
                            } else if shortcut.matches(Modifiers::empty(), Code::F9) {
                                30
                            } else if shortcut.matches(Modifiers::empty(), Code::F10) {
                                60
                            } else {
                                return;
                            };
                            let app = handle.clone();
                            let engine = Arc::clone(&engine_hotkeys);
                            let _ = engine::save_and_emit(&app, &engine, seconds, "hotkey");
                        })
                        .build(),
                )?;
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Game Capture");
}
