//! Win32-specific window helpers (capture exclusion, WS_EX_NOACTIVATE).

use winit::window::Window;

pub fn apply_windows_capture_exclusion(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };

    let handle = match window.window_handle() {
        Ok(handle) => handle,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to retrieve Win32 window handle for GEHIHI_HIDE_FROM_CAPTURE"
            );
            return;
        }
    };

    let RawWindowHandle::Win32(win32_handle) = handle.as_raw() else {
        tracing::warn!("Unexpected non-Win32 raw window handle; skipping GEHIHI_HIDE_FROM_CAPTURE");
        return;
    };

    let hwnd = win32_handle.hwnd.get() as HWND;
    // SAFETY: `hwnd` is a valid Win32 window handle owned by `window` on the creating UI thread.
    let ok = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
    if ok != 0 {
        tracing::info!("Enabled Windows screen-capture exclusion (WDA_EXCLUDEFROMCAPTURE)");
    } else {
        let os_err = std::io::Error::last_os_error();
        tracing::warn!(
            error = %os_err,
            "SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE) failed (requires Windows 10 2004+ / Windows 11); window will remain visible in captures"
        );
    }
}

pub fn set_windows_no_activate(window: &Window, no_activate: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_EX_NOACTIVATE,
    };

    let handle = match window.window_handle() {
        Ok(handle) => handle,
        Err(err) => {
            tracing::warn!(
                error = %err,
                "Failed to retrieve Win32 window handle for WS_EX_NOACTIVATE"
            );
            return false;
        }
    };

    let RawWindowHandle::Win32(win32_handle) = handle.as_raw() else {
        tracing::warn!("Unexpected non-Win32 raw window handle; skipping WS_EX_NOACTIVATE");
        return false;
    };

    let hwnd = win32_handle.hwnd.get() as HWND;
    // SAFETY: `hwnd` is a valid Win32 window handle owned by `window` on the creating UI thread.
    let current_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let no_activate_bit = WS_EX_NOACTIVATE as isize;
    let new_style = if no_activate {
        current_style | no_activate_bit
    } else {
        current_style & !no_activate_bit
    };

    // SAFETY: `hwnd` is valid on the UI thread; updating `GWL_EXSTYLE` with `new_style`.
    let prev = unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style) };
    if prev == 0 {
        let os_err = std::io::Error::last_os_error();
        if os_err.raw_os_error().unwrap_or(0) != 0 {
            tracing::warn!(
                error = %os_err,
                no_activate,
                "SetWindowLongPtrW(GWL_EXSTYLE) failed"
            );
            return false;
        }
    }

    // SAFETY: `hwnd` is valid on the UI thread; null `hWndInsertAfter` is ignored with `SWP_NOZORDER`.
    let ok = unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    };
    if ok == 0 {
        let os_err = std::io::Error::last_os_error();
        tracing::warn!(
            error = %os_err,
            no_activate,
            "SetWindowPos(SWP_FRAMECHANGED) failed after updating WS_EX_NOACTIVATE"
        );
        return false;
    }

    true
}
