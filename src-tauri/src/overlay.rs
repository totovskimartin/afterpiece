use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint,
    MonitorFromWindow, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush,
    GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDeleteStringFormat,
    GdipDisposeImage, GdipDrawPath, GdipDrawString, GdipFillEllipseI, GdipFillPath, GdipFlush, GdipGetImageGraphicsContext,
    GdipSetPenLineJoin, GdipSetSmoothingMode, GdipSetStringFormatFlags, GdipSetStringFormatTrimming,
    GdipSetTextRenderingHint, GdiplusStartup, FillModeAlternate, FlushIntentionFlush, FontStyleBold, FontStyleRegular,
    GpBitmap, GpBrush, GpGraphics, GpImage, GpPath, GdiplusStartupInput, LineJoinRound, RectF, SmoothingModeAntiAlias,
    StringFormatFlagsNoWrap,
    StringTrimmingEllipsisCharacter, TextRenderingHintAntiAliasGridFit, UnitPixel,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, PeekMessageW, PostThreadMessageW,
    RegisterClassExW, SetTimer, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, TranslateMessage, UpdateLayeredWindow,
    HMENU, HWND_TOPMOST, MSG, PM_NOREMOVE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_NCHITTEST, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, HTTRANSPARENT,
};

const HOLD: Duration = Duration::from_millis(3_400);
const TICK_MS: u32 = 32;
const PIXEL_FORMAT_PARGB: i32 = 0xE200B;

static THREAD_ID: AtomicU32 = AtomicU32::new(0);

struct Notice {
    anchor_hwnd: u64,
    fallback_x: i32,
    fallback_y: i32,
    headline: String,
    detail: String,
}

struct Surface {
    width: i32,
    height: i32,
    mem: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    previous: HGDIOBJ,
    bitmap: *mut GpBitmap,
}

struct Host {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    until: Instant,
    alpha: u8,
    protected: bool,
    headline: String,
    detail: String,
    surface: Option<Surface>,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

pub fn install(_app: &tauri::App) -> tauri::Result<()> {
    let _ = worker_id();
    Ok(())
}

pub fn present(anchor_hwnd: u64, fallback_x: i32, fallback_y: i32, seconds: u32, game: &str) {
    // 3 means a game owns the display in exclusive fullscreen, where no other
    // window can be drawn on top of it.
    if let Ok(state) = unsafe { windows::Win32::UI::Shell::SHQueryUserNotificationState() } {
        eprintln!("overlay: shown; screen state {}", state.0);
    }
    let id = worker_id();
    if id == 0 {
        return;
    }
    let detail = if game.trim().is_empty() {
        length_label(seconds)
    } else {
        format!("{} · {}", length_label(seconds), game.trim())
    };
    let notice = Box::new(Notice {
        anchor_hwnd,
        fallback_x,
        fallback_y,
        headline: "Clip saved".into(),
        detail,
    });
    let raw = Box::into_raw(notice);
    let posted = unsafe { PostThreadMessageW(id, WM_APP, WPARAM(0), LPARAM(raw as isize)) };
    if posted.is_err() {
        unsafe { drop(Box::from_raw(raw)) };
    }
}

fn length_label(seconds: u32) -> String {
    if seconds == 60 {
        "1 min".into()
    } else if seconds > 60 && seconds % 60 == 0 {
        format!("{} min", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

fn worker_id() -> u32 {
    static START: Once = Once::new();
    START.call_once(|| {
        let _ = thread::Builder::new().name("afterpiece-overlay".into()).spawn(worker);
    });
    for _ in 0..200 {
        let id = THREAD_ID.load(Ordering::Acquire);
        if id != 0 {
            return id;
        }
        thread::sleep(Duration::from_millis(5));
    }
    0
}

fn worker() {
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0usize;
        let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        register_class();
        THREAD_ID.store(GetCurrentThreadId(), Ordering::Release);
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            if msg.message == WM_APP && msg.lParam.0 != 0 {
                let notice = Box::from_raw(msg.lParam.0 as *mut Notice);
                show(*notice);
            } else {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn register_class() {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: windows::Win32::Foundation::HINSTANCE(module.0),
            lpszClassName: w!("AfterpieceNotice"),
            ..Default::default()
        };
        RegisterClassExW(&class);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCHITTEST {
        return LRESULT(HTTRANSPARENT as isize);
    }
    if msg == WM_TIMER {
        on_timer();
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn show(notice: Notice) {
    let place = place_for(notice.anchor_hwnd, notice.fallback_x, notice.fallback_y);
    let mut painted: Option<(HWND, i32, i32)> = None;
    HOST.with(|cell| {
        let mut slot = cell.borrow_mut();
        let host = slot.get_or_insert_with(Host::new);
        host.headline = notice.headline;
        host.detail = notice.detail;
        host.x = place.0;
        host.y = place.1;
        host.w = place.2;
        host.h = place.3;
        host.until = Instant::now() + HOLD;
        host.alpha = 255;
        if host.hwnd.is_invalid() {
            host.hwnd = create_window(host.x, host.y, host.w, host.h);
        }
        if host.hwnd.is_invalid() {
            return;
        }
        if !host.protected {
            host.protected = unsafe { SetWindowDisplayAffinity(host.hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok() };
        }
        if !ensure_surface(host) || !paint(host) {
            return;
        }
        painted = Some((host.hwnd, host.x, host.y));
        if let Some(surface) = host.surface.as_ref() {
            push_pixels(host.hwnd, surface, host.x, host.y, 255);
        }
    });
    let Some((hwnd, x, y)) = painted else {
        return;
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            x,
            y,
            place.2,
            place.3,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetTimer(hwnd, 1, TICK_MS, None);
    }
}

fn on_timer() {
    let action = HOST.with(|cell| {
        let host = cell.borrow();
        let host = host.as_ref()?;
        if host.hwnd.is_invalid() {
            return None;
        }
        let alpha = opacity(host.until, Instant::now());
        Some((host.hwnd, host.x, host.y, host.w, host.h, alpha, alpha != host.alpha))
    });
    let Some((hwnd, x, y, w, h, alpha, fade)) = action else {
        return;
    };
    if alpha == 0 {
        unsafe {
            let _ = KillTimer(hwnd, 1);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return;
    }
    if fade {
        HOST.with(|cell| {
            let mut slot = cell.borrow_mut();
            let Some(host) = slot.as_mut() else {
                return;
            };
            host.alpha = alpha;
            if let Some(surface) = host.surface.as_ref() {
                push_pixels(hwnd, surface, x, y, alpha);
            }
        });
    }
    unsafe {
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

fn opacity(until: Instant, now: Instant) -> u8 {
    if now >= until {
        return 0;
    }
    let left = until.saturating_duration_since(now).as_millis() as f32;
    let fade = (left / 420.0).min(1.0);
    (255.0 * fade).round() as u8
}

fn place_for(anchor_hwnd: u64, fallback_x: i32, fallback_y: i32) -> (i32, i32, i32, i32) {
    let monitor = unsafe {
        if anchor_hwnd != 0 {
            MonitorFromWindow(HWND(anchor_hwnd as *mut std::ffi::c_void), MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromPoint(POINT { x: fallback_x, y: fallback_y }, MONITOR_DEFAULTTOPRIMARY)
        }
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let bounds = unsafe {
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor
        } else {
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 }
        }
    };
    let mut dpi = 96u32;
    let mut dpi_y = 96u32;
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) };
    let scale = (dpi.max(96) as f32) / 96.0;
    let width = (380.0 * scale).round().max(1.0) as i32;
    let height = (84.0 * scale).round().max(1.0) as i32;
    let margin_x = (28.0 * scale).round() as i32;
    let margin_y = (36.0 * scale).round() as i32;
    let x = bounds.right - width - margin_x;
    let y = bounds.top + margin_y;
    (x, y, width, height)
}

fn create_window(x: i32, y: i32, w: i32, h: i32) -> HWND {
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            w!("AfterpieceNotice"),
            w!("Afterpiece"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            HWND::default(),
            HMENU::default(),
            windows::Win32::Foundation::HINSTANCE(module.0),
            None,
        )
        .unwrap_or_default()
    }
}

fn ensure_surface(host: &mut Host) -> bool {
    if let Some(surface) = host.surface.as_ref() {
        if surface.width == host.w && surface.height == host.h {
            return true;
        }
    }
    let Some(surface) = Surface::new(host.w, host.h) else {
        return false;
    };
    if let Some(previous) = host.surface.replace(surface) {
        previous.dispose();
    }
    true
}

fn paint(host: &mut Host) -> bool {
    let Some(surface) = host.surface.as_ref() else {
        return false;
    };
    let bytes = (surface.width as usize) * (surface.height as usize) * 4;
    unsafe { std::ptr::write_bytes(surface.bits, 0, bytes) };
    draw_card(surface.bitmap, surface.width, surface.height, &host.headline, &host.detail)
}

fn draw_card(bitmap: *mut GpBitmap, width: i32, height: i32, headline: &str, detail: &str) -> bool {
    unsafe {
        let mut graphics = std::ptr::null_mut();
        if GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics).0 != 0 {
            return false;
        }
        let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        let _ = GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAliasGridFit);
        let scale = height as f32 / 84.0;
        let radius = 14.0 * scale;
        let inset = 1.0 + scale;
        rounded_fill(graphics, inset, inset, width as f32 - inset * 2.0, height as f32 - inset * 2.0, radius, 0xF00C_100C);
        rounded_stroke(
            graphics,
            inset,
            inset,
            width as f32 - inset * 2.0,
            height as f32 - inset * 2.0,
            radius,
            (1.4 * scale).max(1.0),
            0x8CB8_FF3B,
        );
        let dot = (10.0 * scale).round().max(6.0) as i32;
        let dot_x = (16.0 * scale).round() as i32;
        let dot_y = (height - dot) / 2;
        fill_dot(graphics, dot_x, dot_y, dot, 0xFFB8_FF3B);
        let text_x = (dot_x + dot) as f32 + 12.0 * scale;
        let text_w = (width as f32 - text_x - 16.0 * scale).max(20.0);
        let title_h = 18.0 * scale;
        let sub_h = 16.0 * scale;
        let block = title_h + 2.0 * scale + sub_h;
        let text_y = (height as f32 - block) / 2.0;
        draw_line(graphics, headline, text_x, text_y, text_w, title_h, 14.0 * scale, true, 0xFFE8_EDF4);
        draw_line(graphics, detail, text_x, text_y + title_h + 2.0 * scale, text_w, sub_h, 12.0 * scale, false, 0xFFB7_C0CE);
        let _ = GdipFlush(graphics, FlushIntentionFlush);
        let _ = GdipDeleteGraphics(graphics);
        true
    }
}

fn rounded_fill(graphics: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
    unsafe {
        let Some(path) = rounded_path(x, y, w, h, radius) else {
            return;
        };
        let mut fill = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut fill).0 == 0 {
            let _ = GdipFillPath(graphics, fill as *mut GpBrush, path);
            let _ = GdipDeleteBrush(fill as *mut GpBrush);
        }
        let _ = GdipDeletePath(path);
    }
}

fn rounded_stroke(graphics: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, radius: f32, width: f32, color: u32) {
    unsafe {
        let Some(path) = rounded_path(x, y, w, h, radius) else {
            return;
        };
        let mut pen = std::ptr::null_mut();
        if GdipCreatePen1(color, width, UnitPixel, &mut pen).0 == 0 {
            let _ = GdipSetPenLineJoin(pen, LineJoinRound);
            let _ = GdipDrawPath(graphics, pen, path);
            let _ = GdipDeletePen(pen);
        }
        let _ = GdipDeletePath(path);
    }
}

fn rounded_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<*mut GpPath> {
    unsafe {
        let mut path = std::ptr::null_mut();
        if GdipCreatePath(FillModeAlternate, &mut path).0 != 0 {
            return None;
        }
        let d = (radius * 2.0).min(w.min(h));
        let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipClosePathFigure(path);
        Some(path)
    }
}

fn fill_dot(graphics: *mut GpGraphics, x: i32, y: i32, size: i32, color: u32) {
    unsafe {
        let mut fill = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut fill).0 == 0 {
            let _ = GdipFillEllipseI(graphics, fill as *mut GpBrush, x, y, size, size);
            let _ = GdipDeleteBrush(fill as *mut GpBrush);
        }
    }
}

fn draw_line(graphics: *mut GpGraphics, text: &str, x: f32, y: f32, w: f32, h: f32, size: f32, bold: bool, color: u32) {
    unsafe {
        let mut family = std::ptr::null_mut();
        if GdipCreateFontFamilyFromName(w!("Segoe UI"), std::ptr::null_mut(), &mut family).0 != 0 {
            return;
        }
        let mut font = std::ptr::null_mut();
        let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
        if GdipCreateFont(family, size, style, UnitPixel, &mut font).0 != 0 {
            let _ = GdipDeleteFontFamily(family);
            return;
        }
        let mut format = std::ptr::null_mut();
        if GdipCreateStringFormat(0, 0, &mut format).0 != 0 {
            let _ = GdipDeleteFont(font);
            let _ = GdipDeleteFontFamily(family);
            return;
        }
        let _ = GdipSetStringFormatFlags(format, StringFormatFlagsNoWrap.0);
        let _ = GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
        let mut fill = std::ptr::null_mut();
        if GdipCreateSolidFill(color, &mut fill).0 == 0 {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let rect = RectF { X: x, Y: y, Width: w, Height: h };
            let _ = GdipDrawString(
                graphics,
                PCWSTR(wide.as_ptr()),
                -1,
                font,
                &rect,
                format,
                fill as *mut GpBrush,
            );
            let _ = GdipDeleteBrush(fill as *mut GpBrush);
        }
        let _ = GdipDeleteStringFormat(format);
        let _ = GdipDeleteFont(font);
        let _ = GdipDeleteFontFamily(family);
    }
}

impl Host {
    fn new() -> Self {
        Self {
            hwnd: HWND::default(),
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            until: Instant::now(),
            alpha: 0,
            protected: false,
            headline: String::new(),
            detail: String::new(),
            surface: None,
        }
    }
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Self> {
        unsafe {
            let screen = GetDC(HWND::default());
            let mem = CreateCompatibleDC(screen);
            ReleaseDC(HWND::default(), screen);
            if mem.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0 as u32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(mem, &info, DIB_RGB_COLORS, &mut bits, HANDLE::default(), 0).ok()?;
            if bits.is_null() {
                let _ = DeleteObject(dib);
                let _ = DeleteDC(mem);
                return None;
            }
            let previous = SelectObject(mem, dib);
            let mut bitmap = std::ptr::null_mut();
            let status = GdipCreateBitmapFromScan0(width, height, width * 4, PIXEL_FORMAT_PARGB, Some(bits as *const u8), &mut bitmap);
            if status.0 != 0 || bitmap.is_null() {
                SelectObject(mem, previous);
                let _ = DeleteObject(dib);
                let _ = DeleteDC(mem);
                return None;
            }
            Some(Self {
                width,
                height,
                mem,
                dib,
                bits: bits as *mut u8,
                previous,
                bitmap,
            })
        }
    }

    fn dispose(self) {
        unsafe {
            if !self.bitmap.is_null() {
                let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
            }
            if !self.previous.is_invalid() {
                SelectObject(self.mem, self.previous);
            }
            if !self.dib.is_invalid() {
                let _ = DeleteObject(self.dib);
            }
            if !self.mem.is_invalid() {
                let _ = DeleteDC(self.mem);
            }
        }
    }
}

fn push_pixels(hwnd: HWND, surface: &Surface, x: i32, y: i32, alpha: u8) {
    unsafe {
        let screen = GetDC(HWND::default());
        let dst = POINT { x, y };
        let src = POINT { x: 0, y: 0 };
        let size = SIZE { cx: surface.width, cy: surface.height };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(hwnd, screen, Some(&dst), Some(&size), surface.mem, Some(&src), COLORREF(0), Some(&blend), ULW_ALPHA);
        ReleaseDC(HWND::default(), screen);
    }
}
