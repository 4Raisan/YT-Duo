use eframe::CreationContext;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{GetWindowRect, HTCAPTION, HTCLIENT, WM_NCDESTROY, WM_NCHITTEST},
    },
};

pub fn enable_caption_drag(context: &CreationContext<'_>) {
    let Ok(handle) = context.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(window) = handle.as_raw() {
        // The subclass belongs to this HWND and is removed during destruction.
        unsafe { SetWindowSubclass(window.hwnd.get() as HWND, Some(hit_test), 1, 0) };
    }
}

unsafe extern "system" fn hit_test(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(window, Some(hit_test), subclass) };
    }
    let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    if message != WM_NCHITTEST || result != HTCLIENT as LRESULT {
        return result;
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return result;
    }
    // Hit-test coordinates are signed virtual-desktop pixels, including negative monitors.
    let x = (lparam as u16 as i16) as i32 - rect.left;
    let y = ((lparam >> 16) as u16 as i16) as i32 - rect.top;
    let dpi = unsafe { GetDpiForWindow(window) }.max(96) as i32;
    let width = rect.right - rect.left;
    let top_strip = (0..(11 * dpi / 96)).contains(&y);
    // The title, icon, and blank header area drag; right-side buttons stay clickable.
    let title_row = (0..(48 * dpi / 96)).contains(&y) && x < width - 285 * dpi / 96;
    let height = rect.bottom - rect.top;
    let grip_width = 90 * dpi / 96;
    let bottom_grip =
        y >= height - 18 * dpi / 96 && y < height && (x - width / 2).abs() < grip_width;
    if x >= 0 && x < width && (top_strip || title_row || bottom_grip) {
        return HTCAPTION as LRESULT;
    }
    result
}
