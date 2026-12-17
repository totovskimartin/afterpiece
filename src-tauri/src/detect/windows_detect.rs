#![cfg(windows)]

use std::path::Path;

use image::ImageEncoder;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, MAX_PATH};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::K32GetModuleFileNameExW;
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_VM_READ, STILL_ACTIVE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use super::games::{
    is_excluded, lookup_known, steam_folder_name, store_source, GAME_WINDOW_CLASSES,
};
use super::decorate;
use crate::models::GameInfo;

pub fn detect() -> Option<GameInfo> {
    let hwnd = unsafe { GetForegroundWindow() };
    if let Some(info) = inspect_window(hwnd) {
        if info.is_game || !is_excluded(stem(&info.process).as_str()) {
            return Some(decorate(info));
        }
    }
    best_visible_game().map(decorate)
}

pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok();
    let Some(handle) = handle else {
        return false;
    };
    let mut code = 0u32;
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok();
    let _ = unsafe { CloseHandle(handle) };
    ok && code == STILL_ACTIVE.0 as u32
}

fn inspect_window(hwnd: HWND) -> Option<GameInfo> {
    if hwnd.0.is_null() {
        return None;
    }
    if !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return None;
    }
    let title = window_text(hwnd);
    let class = window_class(hwnd);
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    let exe_path = process_path(pid).unwrap_or_default();
    let process = Path::new(&exe_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("pid-{pid}"));
    let stem_name = stem(&process);
    if is_excluded(&stem_name) && title.eq_ignore_ascii_case("Game Capture") {
        return None;
    }

    let mut source = "foreground".to_string();
    let mut is_game = false;
    let mut name = if title.is_empty() {
        stem_name.clone()
    } else {
        title.clone()
    };
    let mut color = String::new();

    if let Some(known) = lookup_known(&stem_name) {
        name = known.name.to_string();
        color = known.color.to_string();
        source = "known".into();
        is_game = true;
    }
    if let Some(folder) = steam_folder_name(&exe_path) {
        if !is_game {
            name = folder;
        }
        source = "steam".into();
        is_game = true;
    } else if let Some(store) = store_source(&exe_path) {
        source = store.into();
        is_game = true;
    }
    if GAME_WINDOW_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c)) {
        is_game = true;
        if source == "foreground" {
            source = "class".into();
        }
    }
    if parent_is_steam(pid) {
        is_game = true;
        if source == "foreground" {
            source = "steam".into();
        }
    }
    if is_excluded(&stem_name) && !is_game {
        return None;
    }

    let icon_png_base64 = exe_icon_png(&exe_path).map(|p| crate::icon::png_to_base64(&p));

    Some(GameInfo {
        name,
        process,
        exe_path,
        pid,
        hwnd: hwnd.0 as usize as u64,
        source,
        color,
        icon_png_base64,
        is_game,
        steam_app_id: None,
    })
}

fn best_visible_game() -> Option<GameInfo> {
    // Foreground was not a game; do not scan every window (expensive). Stick to none.
    None
}

fn window_text(hwnd: HWND) -> String {
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = vec![0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

fn stem(process: &str) -> String {
    Path::new(process)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn process_path(pid: u32) -> Option<String> {
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
            false,
            pid,
        )
    }
    .ok()?;
    let mut buf = vec![0u16; MAX_PATH as usize];
    let len = unsafe { K32GetModuleFileNameExW(handle, None, &mut buf) } as usize;
    let _ = unsafe { CloseHandle(handle) };
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn parent_is_steam(pid: u32) -> bool {
    let parent = parent_pid(pid);
    let Some(ppid) = parent else {
        return false;
    };
    process_path(ppid)
        .map(|p| {
            Path::new(&p)
                .file_stem()
                .map(|s| s.to_string_lossy().eq_ignore_ascii_case("steam"))
                .unwrap_or(false)
        })
        .unwrap_or(false)
}

fn parent_pid(pid: u32) -> Option<u32> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    unsafe {
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if entry.th32ProcessID == pid {
                    found = Some(entry.th32ParentProcessID);
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(HANDLE(snap.0));
    }
    found
}

fn exe_icon_png(path: &str) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HDC,
    };
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    if path.is_empty() {
        return None;
    }
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if result == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let mut icon_info = ICONINFO::default();
    let ok = unsafe { GetIconInfo(info.hIcon, &mut icon_info) }.is_ok();
    if !ok {
        let _ = unsafe { DestroyIcon(info.hIcon) };
        return None;
    }
    let hdc = unsafe { GetDC(HWND::default()) };
    let mut header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: 32,
        biHeight: -32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0 as u32,
        ..Default::default()
    };
    let mut bmi = BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    };
    let mut bits = vec![0u8; 32 * 32 * 4];
    let copied = unsafe {
        GetDIBits(
            hdc,
            icon_info.hbmColor,
            0,
            32,
            Some(bits.as_mut_ptr() as *mut _),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        ReleaseDC(HWND::default(), hdc);
        if !icon_info.hbmColor.is_invalid() {
            let _ = DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.is_invalid() {
            let _ = DeleteObject(icon_info.hbmMask);
        }
        let _ = DestroyIcon(info.hIcon);
    }
    let _ = header;
    if copied == 0 {
        return None;
    }
    // GetDIBits is BGRA; PNG encoder wants RGBA.
    for px in bits.chunks_mut(4) {
        px.swap(0, 2);
    }
    let mut png = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png);
    encoder
        .write_image(&bits, 32, 32, image::ExtendedColorType::Rgba8)
        .ok()?;
    Some(png)
}
