//! The pin list carries a lifetime id and immutable image data, never an HWND.
use super::*;

pub fn pinned_windows() -> Vec<PinnedWindow> {
    PIN.with(|s| {
        s.borrow()
            .pins
            .iter()
            .filter_map(|p| p.row.clone())
            .collect()
    })
}

/// The shell polls external title/opacity changes only while the list is visible.
pub fn refresh_list() -> bool {
    let targets: Vec<_> = PIN.with(|s| s.borrow().pins.iter().map(|pin| pin.hwnd).collect());
    let mut changed = false;
    for target in targets {
        changed |= refresh_row(target);
    }
    changed
}

pub(super) fn refresh_row(hwnd: HWND) -> bool {
    // Cache even a missing icon. Fetching it may send window messages, so
    // never hold a borrow of the pin or shell state across the query.
    let Some((token, cached)) = with_pin(hwnd, |pin| {
        (pin.token, pin.row.as_ref().map(|row| row.icon.clone()))
    }) else {
        return false;
    };
    if !matches_token(hwnd, token) {
        return false;
    }
    let icon = cached.unwrap_or_else(|| icon::window_icon(hwnd));
    let row = PinnedWindow {
        id: PinId(token as u64),
        title: title(hwnd).split_whitespace().collect::<Vec<_>>().join(" "),
        opacity: current_opacity(hwnd).ok(),
        icon,
    };
    matches_token(hwnd, token)
        && with_pin_mut(hwnd, |pin| {
            if pin.token != token || pin.row.as_ref() == Some(&row) {
                return false;
            }
            pin.row = Some(row);
            true
        })
        .unwrap_or(false)
}

pub fn act(action: PinAction) -> io::Result<()> {
    TOP.with(|top| top.act(&mut Desktop::current(), action))
}

pub(super) fn resolve(pin: PinId) -> Option<HWND> {
    let hwnd = PIN.with(|s| {
        s.borrow()
            .pins
            .iter()
            .find(|p| p.token as u64 == pin.0)
            .map(|p| p.hwnd)
    })?;
    matches_token(hwnd, pin.0 as usize).then_some(hwnd)
}

pub(super) fn show(hwnd: HWND) -> io::Result<()> {
    let Some(token) = with_pin(hwnd, |pin| pin.token) else {
        return Ok(());
    };
    if !matches_token(hwnd, token) {
        return Ok(());
    }
    // SAFETY: the UI thread borrows a validated target. Post the restore to
    // its owner without waiting for a foreign window procedure. A maximized
    // window already on screen must keep its placement.
    unsafe {
        let requested = if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE) != 0
        } else if IsWindowVisible(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOW) != 0
        } else {
            true
        };
        if matches_token(hwnd, token)
            && (!requested || SetForegroundWindow(hwnd) == 0 && GetForegroundWindow() != hwnd)
        {
            return Err(io::Error::other(crate::ui_strings().pin_show_failed));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::top::tests::{Window, desktop};

    #[test]
    fn list_tracks_the_selected_pin_title_opacity_and_original_topmost_setting() {
        let _desktop = desktop();
        let first = Window::new(0);
        let second = Window::new(WS_EX_TOPMOST);
        let _guard = PinGuard::default();
        pin_window(first.0, null_mut()).unwrap();
        pin_window(second.0, null_mut()).unwrap();
        let original = pinned_windows();
        let target = original[1].id;
        assert_eq!(resolve(target), Some(second.0));
        assert!(!refresh_list());
        let text = crate::wide("Updated   title");
        // SAFETY: the hidden static window belongs to this thread. Its
        // caption is copied from a live NUL-terminated buffer before return.
        assert_ne!(unsafe { SetWindowTextW(second.0, text.as_ptr()) }, 0);
        assert!(refresh_list());
        act(PinAction::DecreaseOpacity(target)).unwrap();
        let rows = pinned_windows();
        assert_eq!(rows[0], original[0]);
        assert_eq!(rows[1].title, "Updated title");
        assert_eq!(rows[1].opacity, Some(90));
        assert_eq!(current_opacity(second.0).unwrap(), 90);
        act(PinAction::Unpin(target)).unwrap();
        assert_eq!(pinned_windows(), original[..1]);
        assert!(is_topmost(second.0) && !is_layered(second.0));
        pin_window(second.0, null_mut()).unwrap();
        let new = pinned_windows();
        assert_ne!(new[1].id, target);
        act(PinAction::Unpin(target)).unwrap();
        act(PinAction::DecreaseOpacity(target)).unwrap();
        assert_eq!(new, pinned_windows());
        assert!(!is_layered(second.0));
        act(PinAction::UnpinAll).unwrap();
        assert!(pinned_windows().is_empty() && !is_topmost(first.0) && is_topmost(second.0));
    }

    #[test]
    fn unreadable_opacity_does_not_hide_a_pin_or_prevent_its_removal() {
        let _desktop = desktop();
        let window = Window::new(WS_EX_LAYERED);
        pin_window(window.0, null_mut()).unwrap();
        let row = &pinned_windows()[0];
        assert_eq!(row.opacity, None);
        act(PinAction::Unpin(row.id)).unwrap();
        assert!(pinned_windows().is_empty());
        assert!(!is_topmost(window.0) && is_layered(window.0));
    }
}
