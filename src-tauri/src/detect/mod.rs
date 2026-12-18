#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod games;

#[cfg(windows)]
mod windows_detect;
#[cfg(windows)]
mod windows_games;

use crate::icon::{color_hex, identicon_png, official_icon_png, png_to_base64};
use crate::models::GameInfo;

pub fn detect_foreground_game() -> Option<GameInfo> {
    #[cfg(windows)]
    {
        return windows_detect::detect();
    }
    #[cfg(not(windows))]
    {
        Some(synthetic_game())
    }
}

pub fn list_capture_sources() -> Vec<crate::models::CaptureSource> {
    #[cfg(windows)]
    {
        return windows_detect::capture_sources();
    }
    #[cfg(not(windows))]
    {
        vec![crate::models::CaptureSource {
            id: "desktop:0,0".into(),
            kind: "desktop".into(),
            name: "Desktop".into(),
            detail: "Primary".into(),
            hwnd: 0,
            origin_x: 0,
            origin_y: 0,
            icon_png_base64: None,
        }]
    }
}

pub fn desktop_preview_jpeg(origin_x: i32, origin_y: i32) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        return windows_detect::desktop_preview_jpeg(origin_x, origin_y);
    }
    #[cfg(not(windows))]
    {
        let _ = (origin_x, origin_y);
        Err("Desktop preview is only available on Windows".into())
    }
}

pub fn wgc_available() -> bool {
    #[cfg(windows)]
    {
        crate::capture::dxgi::wgc_available()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(not(windows))]
pub fn synthetic_game() -> GameInfo {
    decorate(GameInfo {
        name: "Counter-Strike 2".into(),
        process: "cs2.exe".into(),
        exe_path: r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe".into(),
        pid: 0,
        hwnd: 0,
        source: "steam".into(),
        color: "#f3a11a".into(),
        icon_png_base64: None,
        is_game: true,
        steam_app_id: Some(730),
    })
}

pub fn decorate(mut game: GameInfo) -> GameInfo {
    if let Some(known) = games::resolve(&game.name, &game.process) {
        if game.color.is_empty() {
            game.color = known.color.into();
        }
        if game.steam_app_id.is_none() {
            game.steam_app_id = known.steam_app_id;
        }
    }
    if game.color.is_empty() {
        game.color = color_hex(&game.name);
    }
    if let Some(png) = official_icon_png(&game.name, &game.process) {
        game.icon_png_base64 = Some(png_to_base64(&png));
    } else if game.icon_png_base64.is_none() {
        let png = identicon_png(&game.name);
        game.icon_png_base64 = Some(png_to_base64(&png));
    }
    game
}

/// Whether this window is the one in front.
pub fn is_foreground(hwnd: u64) -> bool {
    #[cfg(windows)]
    {
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        hwnd != 0 && front.0 as usize as u64 == hwnd
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn still_alive(game: &GameInfo) -> bool {
    #[cfg(windows)]
    {
        windows_detect::pid_alive(game.pid)
    }
    #[cfg(not(windows))]
    {
        let _ = game;
        true
    }
}
