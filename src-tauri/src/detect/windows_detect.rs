#![cfg(windows)]

use std::path::Path;

use image::ImageEncoder;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, MAX_PATH, RECT, STILL_ACTIVE, TRUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::K32GetModuleFileNameExW;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, MONITORINFOF_PRIMARY,
    WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

use super::games::{
    is_excluded, lookup_known, steam_folder_name, store_source, GAME_WINDOW_CLASSES,
};
use super::decorate;
use crate::models::{CaptureSource, GameInfo};

/// The game to capture: the window in front when it is a game, otherwise a
/// game running elsewhere on screen. Other apps (a browser, Discord) are never
/// returned, so capture stays on the game while you look at something else.
pub fn detect() -> Option<GameInfo> {
    let hwnd = unsafe { GetForegroundWindow() };
    if let Some(info) = inspect_window(hwnd) {
        if info.is_game {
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
    if is_excluded(&stem_name) && title.eq_ignore_ascii_case("Afterpiece") {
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
    // Games from any store or launcher that Windows' Game Bar recognised.
    if !is_game && super::windows_games::is_windows_game(&stem_name) {
        is_game = true;
        source = "windows".into();
    }
    // Launchers, browsers and chat apps are never the game, even when Steam
    // started them (the Steam client's own windows have Steam as parent).
    if is_excluded(&stem_name) && lookup_known(&stem_name).is_none() {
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

/// Looks through the open windows for a running game. One process snapshot
/// serves the whole scan, and scans are at most every few seconds.
fn best_visible_game() -> Option<GameInfo> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static LAST_SCAN: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST_SCAN.lock().unwrap_or_else(|err| err.into_inner());
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(3)) {
            return None;
        }
        *last = Some(Instant::now());
    }

    let processes = process_table();
    let mut hwnds = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(window_enum), LPARAM(&mut hwnds as *mut Vec<isize> as isize));
    }
    let mine = unsafe { GetCurrentProcessId() };
    let mut best: Option<(i64, HWND)> = None;
    for raw in hwnds {
        let hwnd = HWND(raw as *mut _);
        let Some(area) = game_window_area(hwnd, mine, &processes) else {
            continue;
        };
        if best.is_none_or(|(top, _)| area > top) {
            best = Some((area, hwnd));
        }
    }
    let (_, hwnd) = best?;
    inspect_window(hwnd).filter(|info| info.is_game)
}

/// A process id's parent and lower-case exe stem, for every running process.
fn process_table() -> std::collections::HashMap<u32, (u32, String)> {
    let mut table = std::collections::HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return table;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe {
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
                table.insert(entry.th32ProcessID, (entry.th32ParentProcessID, stem(&exe)));
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(HANDLE(snap.0));
    }
    table
}

/// The window's area when it looks like a running game, from cheap signals
/// only: a game engine's window class, a known game exe, or Steam as parent.
fn game_window_area(
    hwnd: HWND,
    mine: u32,
    processes: &std::collections::HashMap<u32, (u32, String)>,
) -> Option<i64> {
    if hwnd.0.is_null() || !unsafe { IsWindowVisible(hwnd).as_bool() } || cloaked(hwnd) {
        return None;
    }
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == mine {
        return None;
    }
    let class = window_class(hwnd);
    let (parent, exe) = processes.get(&pid).cloned().unwrap_or_default();
    let parent_steam = processes
        .get(&parent)
        .is_some_and(|(_, parent_exe)| parent_exe == "steam");
    let known = lookup_known(&exe).is_some();
    let engine_class = GAME_WINDOW_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c));
    let windows_game = super::windows_games::is_windows_game(&exe);
    if !(known || engine_class || parent_steam || windows_game) || (is_excluded(&exe) && !known) {
        return None;
    }
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    let width = (rect.right - rect.left) as i64;
    let height = (rect.bottom - rect.top) as i64;
    if width < 320 || height < 240 {
        return None;
    }
    Some(width * height)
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
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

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
    if result != 0 && !info.hIcon.is_invalid() {
        if let Some(png) = raster_icon(info.hIcon) {
            return Some(png);
        }
    }
    let (large, small) = extract_exe_icons(&wide);
    if let Some(png) = raster_icon(large) {
        if !small.is_invalid() {
            let _ = unsafe { DestroyIcon(small) };
        }
        return Some(png);
    }
    if small.is_invalid() {
        None
    } else {
        raster_icon(small)
    }
}

fn raster_icon(icon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::HANDLE;
    if icon.is_invalid() {
        return None;
    }
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL};

    let screen = unsafe { GetDC(HWND::default()) };
    let mem = unsafe { CreateCompatibleDC(screen) };
    if mem.is_invalid() {
        unsafe {
            ReleaseDC(HWND::default(), screen);
            let _ = DestroyIcon(icon);
        }
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 32,
            biHeight: -32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0 as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits_ptr = std::ptr::null_mut();
    let dib = unsafe { CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &mut bits_ptr, HANDLE::default(), 0) };
    let Ok(dib) = dib else {
        unsafe {
            let _ = DeleteDC(mem);
            ReleaseDC(HWND::default(), screen);
            let _ = DestroyIcon(icon);
        }
        return None;
    };
    let previous = unsafe { SelectObject(mem, dib) };
    let drawn = unsafe { DrawIconEx(mem, 0, 0, icon, 32, 32, 0, None, DI_NORMAL) }.is_ok();
    let mut bits = vec![0u8; 32 * 32 * 4];
    if !bits_ptr.is_null() {
        unsafe {
            std::ptr::copy_nonoverlapping(bits_ptr as *const u8, bits.as_mut_ptr(), bits.len());
        }
    }
    unsafe {
        if !previous.is_invalid() {
            SelectObject(mem, previous);
        }
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        let _ = DestroyIcon(icon);
    }
    if !drawn || bits.iter().all(|byte| *byte == 0) {
        return None;
    }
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

fn extract_exe_icons(
    wide: &[u16],
) -> (
    windows::Win32::UI::WindowsAndMessaging::HICON,
    windows::Win32::UI::WindowsAndMessaging::HICON,
) {
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::HICON;

    let mut large = HICON::default();
    let mut small = HICON::default();
    let count = unsafe {
        ExtractIconExW(
            PCWSTR(wide.as_ptr()),
            0,
            Some(&mut large),
            Some(&mut small),
            1,
        )
    };
    if count == 0 {
        (HICON::default(), HICON::default())
    } else {
        (large, small)
    }
}

struct ListedMonitor {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    primary: bool,
}

pub fn capture_sources() -> Vec<CaptureSource> {
    let mut sources = desktop_sources();
    sources.extend(window_sources());
    sources
}

fn listed_monitors() -> Vec<ListedMonitor> {
    let mut monitors: Vec<ListedMonitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(monitor_enum),
            LPARAM(&mut monitors as *mut Vec<ListedMonitor> as isize),
        );
    }
    monitors.sort_by(|a, b| b.primary.cmp(&a.primary).then(a.x.cmp(&b.x)).then(a.y.cmp(&b.y)));
    monitors
}

pub fn desktop_preview_jpeg(origin_x: i32, origin_y: i32) -> Result<Vec<u8>, String> {
    let monitors = listed_monitors();
    let mon = monitors
        .iter()
        .find(|mon| mon.x == origin_x && mon.y == origin_y)
        .or_else(|| monitors.iter().find(|mon| mon.primary))
        .or_else(|| monitors.first())
        .ok_or("No desktop")?;
    capture_monitor(mon.x, mon.y, mon.w, mon.h)
}

fn capture_monitor(x: i32, y: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
        SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE,
        SRCCOPY,
    };

    if width < 2 || height < 2 {
        return Err("Desktop is empty".into());
    }
    let out_w = 720u32.min(width as u32).max(2) & !1;
    let out_h = ((out_w as u64 * height as u64) / width as u64).max(2) as u32 & !1;
    let bgra = unsafe {
        let screen = GetDC(HWND::default());
        let mem = CreateCompatibleDC(screen);
        if mem.is_invalid() {
            ReleaseDC(HWND::default(), screen);
            return Err("Could not read the desktop".into());
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: out_w as i32,
                biHeight: -(out_h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr = std::ptr::null_mut();
        let dib = CreateDIBSection(mem, &info, DIB_RGB_COLORS, &mut bits_ptr, HANDLE::default(), 0);
        let Ok(dib) = dib else {
            let _ = DeleteDC(mem);
            ReleaseDC(HWND::default(), screen);
            return Err("Could not read the desktop".into());
        };
        let previous = SelectObject(mem, dib);
        let _ = SetStretchBltMode(mem, HALFTONE);
        let copied = StretchBlt(
            mem,
            0,
            0,
            out_w as i32,
            out_h as i32,
            screen,
            x,
            y,
            width,
            height,
            SRCCOPY,
        );
        let mut bits = vec![0u8; out_w as usize * out_h as usize * 4];
        if copied.as_bool() && !bits_ptr.is_null() {
            std::ptr::copy_nonoverlapping(bits_ptr as *const u8, bits.as_mut_ptr(), bits.len());
        }
        if !previous.is_invalid() {
            SelectObject(mem, previous);
        }
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        if !copied.as_bool() {
            return Err("Could not read the desktop".into());
        }
        bits
    };
    crate::capture::encoder::thumbnail_bgra(&bgra, out_w, out_h, out_w, out_h).map_err(|err| err.to_string())
}

fn desktop_sources() -> Vec<CaptureSource> {
    let monitors = listed_monitors();
    let many = monitors.len() > 1;
    monitors
        .into_iter()
        .enumerate()
        .map(|(index, mon)| {
            let name = if many {
                format!("Desktop {}", index + 1)
            } else {
                "Desktop".into()
            };
            let primary = if mon.primary { " · Primary" } else { "" };
            CaptureSource {
                id: format!("desktop:{},{}", mon.x, mon.y),
                kind: "desktop".into(),
                name,
                detail: format!("{}×{}{}", mon.w, mon.h, primary),
                hwnd: 0,
                origin_x: mon.x,
                origin_y: mon.y,
                icon_png_base64: None,
            }
        })
        .collect()
}

unsafe extern "system" fn monitor_enum(
    hmon: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let list = &mut *(data.0 as *mut Vec<ListedMonitor>);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    if GetMonitorInfoW(hmon, &mut info).as_bool() {
        let rect = info.rcMonitor;
        list.push(ListedMonitor {
            x: rect.left,
            y: rect.top,
            w: rect.right - rect.left,
            h: rect.bottom - rect.top,
            primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    TRUE
}

fn window_sources() -> Vec<CaptureSource> {
    let mut hwnds = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(window_enum), LPARAM(&mut hwnds as *mut Vec<isize> as isize));
    }
    let mine = unsafe { GetCurrentProcessId() };
    let mut windows: Vec<CaptureSource> = hwnds
        .into_iter()
        .filter_map(|raw| window_source(HWND(raw as *mut _), mine))
        .collect();
    windows.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    windows
}

unsafe extern "system" fn window_enum(hwnd: HWND, data: LPARAM) -> windows::Win32::Foundation::BOOL {
    let list = &mut *(data.0 as *mut Vec<isize>);
    list.push(hwnd.0 as isize);
    TRUE
}

fn window_source(hwnd: HWND, mine: u32) -> Option<CaptureSource> {
    if hwnd.0.is_null() || !unsafe { IsWindowVisible(hwnd).as_bool() } {
        return None;
    }
    if unsafe { IsIconic(hwnd).as_bool() } || cloaked(hwnd) {
        return None;
    }
    let title = window_text(hwnd).trim().to_string();
    if title.is_empty() || title.eq_ignore_ascii_case("Afterpiece") || title.eq_ignore_ascii_case("Program Manager") {
        return None;
    }
    let class = window_class(hwnd);
    if matches!(
        class.as_str(),
        "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "WorkerW" | "DV2ControlHost"
    ) {
        return None;
    }
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
        return None;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width < 160 || height < 120 {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == mine {
        return None;
    }
    let exe_path = process_path(pid).unwrap_or_default();
    let process = std::path::Path::new(&exe_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Window".into());
    let name: String = title.chars().take(120).collect();
    Some(CaptureSource {
        id: format!("window:{}", hwnd.0 as isize),
        kind: "window".into(),
        name,
        detail: process,
        hwnd: hwnd.0 as usize as u64,
        origin_x: rect.left,
        origin_y: rect.top,
        icon_png_base64: cached_exe_icon(&exe_path),
    })
}

fn cached_exe_icon(path: &str) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::Mutex;

    if path.is_empty() {
        return None;
    }
    static CACHE: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);
    {
        let mut guard = CACHE.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(hit) = guard.get_or_insert_with(HashMap::new).get(path) {
            return hit.clone();
        }
    }
    let icon = exe_icon_png(path).map(|png| crate::icon::png_to_base64(&png));
    if let Ok(mut guard) = CACHE.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(path.to_string(), icon.clone());
    }
    icon
}

fn cloaked(hwnd: HWND) -> bool {
    let mut value = 0u32;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut value as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && value != 0
}
