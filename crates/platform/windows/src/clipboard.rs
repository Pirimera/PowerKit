//! Plain-text clipboard writes for ScreenRuler measurements and PowerStore ids.
//! Each write opens and closes the clipboard on the same UI thread.
use std::{io, thread, time::Duration};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_WINDOW_HANDLE, GlobalFree, HWND},
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    },
};

/// `CF_UNICODETEXT` (13). `windows-sys` keeps it behind the `Win32_System_Ole`
/// feature, which nothing else here needs.
const CF_UNICODETEXT: u32 = 13;
/// Another app can hold the clipboard briefly (clipboard managers, RDP); retry for
/// up to about 100 ms before giving up.
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY: Duration = Duration::from_millis(10);

/// Closes the clipboard when the write ends, on every path.
struct Opened;
impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: only created after OpenClipboard succeeded on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

/// PowerStore's bounded synchronous write.
pub fn set_text(owner: HWND, text: &str) -> io::Result<()> {
    write(owner, text, OPEN_ATTEMPTS)
}

/// ScreenRuler schedules its own retries on the toolbar timer.
pub(crate) fn try_set_text(owner: HWND, text: &str) -> io::Result<()> {
    write(owner, text, 1)
}

fn write(owner: HWND, text: &str, attempts: u32) -> io::Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    // EmptyClipboard would assign no owner and SetClipboardData would fail.
    if owner.is_null() {
        return Err(io::Error::from_raw_os_error(
            ERROR_INVALID_WINDOW_HANDLE as i32,
        ));
    }
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let _opened = open(owner, attempts)?;
    // SAFETY: the clipboard is open on this thread until `_opened` drops. The
    // global block is sized for `wide` including its NUL, written only while
    // locked, and freed here unless SetClipboardData took ownership of it.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, wide.len() * size_of::<u16>());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let locked = GlobalLock(handle).cast::<u16>();
        if locked.is_null() {
            let error = io::Error::last_os_error();
            GlobalFree(handle);
            return Err(error);
        }
        locked.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        GlobalUnlock(handle);
        // Keep the old contents intact if allocation or locking failed.
        if EmptyClipboard() == 0 || SetClipboardData(CF_UNICODETEXT, handle).is_null() {
            let error = io::Error::last_os_error();
            GlobalFree(handle);
            return Err(error);
        }
    }
    Ok(())
}

fn open(owner: HWND, attempts: u32) -> io::Result<Opened> {
    for attempt in 1..=attempts {
        // SAFETY: the UI thread supplies its listener HWND, validated by Windows.
        if unsafe { OpenClipboard(owner) } != 0 {
            return Ok(Opened);
        }
        if attempt < attempts {
            thread::sleep(OPEN_RETRY);
        }
    }
    Err(io::Error::last_os_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    #[test]
    fn no_owner_or_empty_text_never_starts_a_write() {
        assert!(try_set_text(null_mut(), "").is_ok());
        assert_eq!(
            try_set_text(null_mut(), "16 × 32")
                .unwrap_err()
                .raw_os_error(),
            Some(ERROR_INVALID_WINDOW_HANDLE as i32)
        );
    }
}
