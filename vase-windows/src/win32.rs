//! Thin conversions between Win32 handles/strings and the core's plain types.

use vase_core::geometry::Rect;
use vase_core::tree::WindowId;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, GWL_STYLE};

/// A window's id is its `HWND`: unique while the window lives, reused afterwards.
pub fn id_of(hwnd: HWND) -> WindowId {
    WindowId(hwnd.0 as usize as u64)
}

pub fn hwnd_of(id: WindowId) -> HWND {
    HWND(id.0 as usize as *mut core::ffi::c_void)
}

/// A `RECT` (left/top/right/bottom) as the core's origin+size rectangle.
pub fn rect_of(r: RECT) -> Rect {
    Rect::new(r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64)
}

/// Every monitor, in no particular order.
pub fn monitors() -> Vec<HMONITOR> {
    extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
        // SAFETY: `monitors` passes a pointer to a live Vec and blocks until EnumDisplayMonitors returns.
        unsafe { &mut *(lparam.0 as *mut Vec<HMONITOR>) }.push(monitor);
        true.into()
    }
    let mut out: Vec<HMONITOR> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut out as *mut Vec<HMONITOR> as isize)) };
    out
}

/// A monitor's physical bounds, and how many physical pixels one logical unit takes on it.
fn bounds_and_scale(monitor: HMONITOR) -> Option<(Rect, f64)> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    // The X and Y DPI are always equal.
    let (mut dpi, mut dpi_y) = (0, 0);
    unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) }.ok()?;
    // 96 DPI is 100% in Display settings.
    Some((rect_of(info.rcMonitor), dpi as f64 / 96.0))
}

/// `r` scaled by `k` about the top-left of `origin`.
fn scale_about(r: Rect, origin: Rect, k: f64) -> Rect {
    let (x0, y0) = (origin.x + (r.x - origin.x) * k, origin.y + (r.y - origin.y) * k);
    let (x1, y1) = (origin.x + (r.x + r.w - origin.x) * k, origin.y + (r.y + r.h - origin.y) * k);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Squared distance from the centre of `r` to `area`, 0 when the centre lies inside.
fn distance(r: Rect, area: Rect) -> f64 {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let dx = cx - cx.clamp(area.x, area.x + area.w);
    let dy = cy - cy.clamp(area.y, area.y + area.h);
    dx * dx + dy * dy
}

/// The physical monitor bounds and scale of the monitor nearest `r`, which is in `space`.
fn nearest(r: Rect, space: impl Fn(Rect, f64) -> Rect) -> (Rect, f64) {
    let away = |(bounds, scale): &(Rect, f64)| distance(r, space(*bounds, *scale));
    monitors().into_iter().filter_map(bounds_and_scale).min_by(|a, b| away(a).total_cmp(&away(b))).unwrap_or((Rect::new(0.0, 0.0, 0.0, 0.0), 1.0))
}

/// A physical rect in the logical coordinates the core works in.
///
/// Each monitor shrinks by its own scale towards its top-left corner, which stays where Windows put
/// it. Shrunk monitors keep from overlapping, so every logical point maps back to one monitor, and
/// the core's sizes come out the same on a 100% and a 250% screen, as macOS points do.
pub fn logical(r: Rect) -> Rect {
    let (bounds, scale) = nearest(r, |bounds, _| bounds);
    scale_about(r, bounds, 1.0 / scale)
}

/// A logical rect in physical pixels, with its edges rounded so neighbours stay flush, and the scale of
/// its monitor.
pub fn physical(r: Rect) -> (Rect, f64) {
    let (bounds, scale) = nearest(r, |bounds, scale| scale_about(bounds, bounds, 1.0 / scale));
    let p = scale_about(r, bounds, scale);
    let (x0, y0, x1, y1) = (p.x.round(), p.y.round(), (p.x + p.w).round(), (p.y + p.h).round());
    (Rect::new(x0, y0, x1 - x0, y1 - y0), scale)
}

pub fn style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
}

pub fn ex_style(hwnd: HWND) -> u32 {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 }
}

/// Decode a NUL-terminated UTF-16 buffer that an API filled to `len` code units.
pub fn from_wide(buf: &[u16], len: usize) -> String {
    String::from_utf16_lossy(&buf[..len.min(buf.len())])
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
#[path = "win32_test.rs"]
mod tests;
