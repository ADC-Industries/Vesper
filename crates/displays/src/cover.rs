//! Plain black windows over the places where a display program that crashed had its own, so the
//! room doesn't see the desktop until it is back (Windows). A program of its own, started for
//! it ([`FLAG`]) and ended when the new windows are there: no GPU, no monitors to look up,
//! nothing that could keep it from coming up at once.

use std::process::ExitCode;

/// `vesper --black-cover x,y,width,height …`: this program is that.
pub const FLAG: &str = "--black-cover";

/// A window's place on the desktop, in physical pixels: x, y, width, height.
pub type Place = [i32; 4];

/// Who hears where this process has pictures over the desktop.
type Hears = Box<dyn Fn(Vec<Place>) + Send + Sync>;

static HEARS: std::sync::OnceLock<Hears> = std::sync::OnceLock::new();
static SHOWN: std::sync::Mutex<Vec<Place>> = std::sync::Mutex::new(Vec::new());

/// From now on `f` is told of each change in where this process has pictures.
pub fn told_to(f: Hears) {
    let _ = HEARS.set(f);
}

/// A window has its first picture (`on`), or goes.
pub(crate) fn picture(p: Place, on: bool) {
    let Some(f) = HEARS.get() else { return };
    let mut shown = super::lock(&SHOWN);
    match on {
        true => shown.push(p),
        false => {
            if let Some(i) = shown.iter().position(|q| *q == p) {
                shown.remove(i);
            }
        }
    }
    f(shown.clone());
}

/// The argument for one window.
pub fn argument(p: &Place) -> String {
    p.map(|n| n.to_string()).join(",")
}

fn place(arg: &str) -> Option<Place> {
    let n: Vec<i32> = arg
        .split(',')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    n.try_into().ok().filter(|p: &Place| p[2] > 0 && p[3] > 0)
}

/// Runs as the cover if the arguments say so, until it is ended.
pub fn run_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(FLAG) {
        return None;
    }
    let places: Option<Vec<Place>> = args.map(|a| place(&a)).collect();
    Some(match places {
        Some(p) if !p.is_empty() && show(&p) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    })
}

#[cfg(not(windows))]
fn show(_: &[Place]) -> bool {
    false
}

#[cfg(windows)]
fn show(places: &[Place]) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
        SW_SHOWNOACTIVATE, ShowWindow, WM_SETCURSOR, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };

    /// (No mouse pointer over it.)
    unsafe extern "system" fn window(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_SETCURSOR {
            // SAFETY: a null cursor hides it.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetCursor(std::ptr::null_mut()) };
            return 1;
        }
        // SAFETY: the arguments are the ones Windows gave.
        unsafe { DefWindowProcW(h, m, w, l) }
    }

    let name: Vec<u16> = "VesperBlackCover\0".encode_utf16().collect();
    // SAFETY: plain calls of one thread. `name` ends with a zero and lives to the end; the class
    // and the windows are this process's own; null stands for "none" wherever it is given.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut class: WNDCLASSW = std::mem::zeroed();
        class.lpfnWndProc = Some(window);
        class.lpszClassName = name.as_ptr();
        class.hbrBackground = GetStockObject(BLACK_BRUSH);
        if RegisterClassW(&raw const class) == 0 {
            return false;
        }
        let mut any = false;
        for [x, y, w, h] in places {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                name.as_ptr(),
                name.as_ptr(),
                WS_POPUP,
                *x,
                *y,
                *w,
                *h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                any = true;
            }
        }
        let mut m: MSG = std::mem::zeroed();
        while any && GetMessageW(&raw mut m, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const m);
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_read_as_they_are_written() {
        let p = [-1920, 0, 1920, 1080];
        assert_eq!(place(&argument(&p)), Some(p));
        for bad in ["", "1,2,3", "1,2,3,4,5", "0,0,0,10", "0,0,10,x"] {
            assert_eq!(place(bad), None, "{bad}");
        }
    }
}
