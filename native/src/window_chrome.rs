use eframe::CreationContext;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindowRect, HTCAPTION, HTCLIENT, SC_MAXIMIZE, WM_NCDESTROY, WM_NCHITTEST,
            WM_NCLBUTTONDBLCLK, WM_SYSCOMMAND,
        },
    },
};

thread_local! {
    // The desktop's UI and native window callback run on the same thread.
    static DRAG_AREA: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

pub fn set_drag_area(right: f32, bottom: f32, pixels_per_point: f32) {
    DRAG_AREA.set((
        (right * pixels_per_point).floor() as i32,
        (bottom * pixels_per_point).floor() as i32,
    ));
}

fn blocks_maximize(message: u32, param: WPARAM) -> bool {
    (message == WM_NCLBUTTONDBLCLK && param == HTCAPTION as WPARAM)
        || (message == WM_SYSCOMMAND && (param & 0xfff0) == SC_MAXIMIZE as WPARAM)
}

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
    if blocks_maximize(message, wparam) {
        return 0;
    }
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
    let (right, bottom) = DRAG_AREA.get();
    let title_row = (0..bottom).contains(&y) && x < right;
    let height = rect.bottom - rect.top;
    let grip_width = 90 * dpi / 96;
    let bottom_grip =
        y >= height - 18 * dpi / 96 && y < height && (x - width / 2).abs() < grip_width;
    if x >= 0 && x < width && (top_strip || title_row || bottom_grip) {
        return HTCAPTION as LRESULT;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_caption_double_click_and_maximize_only() {
        assert!(blocks_maximize(WM_NCLBUTTONDBLCLK, HTCAPTION as WPARAM));
        assert!(blocks_maximize(WM_SYSCOMMAND, SC_MAXIMIZE as WPARAM | 2));
        assert!(!blocks_maximize(WM_NCHITTEST, 0));
        assert!(!blocks_maximize(WM_SYSCOMMAND, 0xf020)); // minimize
    }
}
