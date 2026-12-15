//! Best-effort window icons for the pin list. Never send a native handle to WinUI.
use crate::icon_png::PngEncoder;
use std::sync::Arc;
use windows::{
    Win32::{System::Com::COINIT_APARTMENTTHREADED, UI::WindowsAndMessaging::HICON},
    core::Owned,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        CopyImage, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        SMTO_ABORTIFHUNG, SMTO_BLOCK, SMTO_ERRORONEXIT, SendMessageTimeoutW, WM_GETICON,
    },
};

/// 24 DIP at 200% scaling. CopyImage bounds the work passed to WIC.
const PIXELS: i32 = 48;

/// Called once per pin, with no borrow of the pin state across window messages.
pub(super) fn window_icon(hwnd: HWND) -> Option<Arc<[u8]>> {
    let icon = copy_window_icon(hwnd)?;
    PngEncoder::new(COINIT_APARTMENTTHREADED)?
        .encode_hicon(&icon)
        .map(Arc::from)
}

fn copy_window_icon(hwnd: HWND) -> Option<Owned<HICON>> {
    if hwnd.is_null() {
        return None;
    }
    for size in [ICON_BIG, ICON_SMALL] {
        let mut raw = 0;
        // SAFETY: WM_GETICON passes integers only. Its result slot lives through
        // this call. Stop querying this foreign thread after the first timeout.
        if unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                size as usize,
                0,
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                25,
                &mut raw,
            )
        } == 0
        {
            break;
        }
        if let Some(icon) = copy_icon(raw) {
            return Some(icon);
        }
    }
    [GCLP_HICON, GCLP_HICONSM].into_iter().find_map(|index| {
        // SAFETY: Windows returns a class-owned icon or zero for a stale handle.
        copy_icon(unsafe { GetClassLongPtrW(hwnd, index) })
    })
}

fn copy_icon(raw: usize) -> Option<Owned<HICON>> {
    if raw == 0 {
        return None;
    }
    // SAFETY: Windows validates the borrowed icon handle. Without LR_COPYRETURNORG
    // the returned copy is private. Owned destroys just that copy on this thread.
    unsafe {
        let copy = CopyImage(raw as _, IMAGE_ICON, PIXELS, PIXELS, 0);
        (!copy.is_null()).then(|| Owned::new(HICON(copy)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::top::tests::{Window, desktop};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDI_INFORMATION, LoadIconW, SendMessageW, WM_SETICON,
    };

    #[test]
    fn window_icon_survives_its_window_as_png_bytes() {
        let _desktop = desktop();
        let mut window = Window::new(0);
        // SAFETY: the hidden test window belongs to this thread and the
        // shared information icon is valid for the entire window lifetime.
        unsafe {
            let icon = LoadIconW(std::ptr::null_mut(), IDI_INFORMATION);
            assert!(!icon.is_null());
            SendMessageW(window.0, WM_SETICON, ICON_BIG as usize, icon as isize);
        }
        let png = window_icon(window.0).expect("test window icon");
        let hwnd = window.0;
        window.close();
        assert!(window_icon(hwnd).is_none());
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(png[16..20], PIXELS.to_be_bytes());
        assert_eq!(png[20..24], PIXELS.to_be_bytes());
    }
}
