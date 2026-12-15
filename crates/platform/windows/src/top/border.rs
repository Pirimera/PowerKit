//! UI-thread HWND and D2D lifetime for the ring immediately behind each pinned window.
use super::*;
use crate::frame::{self, FrameDrawer};
use std::cell::Cell;

thread_local! {
    static RING_ACCENT: Cell<Option<u32>> = const { Cell::new(None) };
    static CLASS_REGISTERED: Cell<bool> = const { Cell::new(false) };
}

fn ring_accent() -> u32 {
    RING_ACCENT.with(|slot| match slot.get() {
        Some(color) => color,
        None => {
            let color = frame::accent_color();
            slot.set(Some(color));
            color
        }
    })
}

fn forget_ring_accent() {
    RING_ACCENT.with(|slot| slot.set(None));
}

struct FramePaint {
    rect: RECT,
    rgb: u32,
    alpha: f32,
    thickness: i32,
    radius: f32,
}

pub(super) fn scaled_frame_pad(thickness: i32, scale: f32) -> i32 {
    (thickness as f32 * scale).round().max(1.0) as i32
}

/// Keep the entire stroke outside the opaque target, even at a width of 1 px.
fn frame_rect(bounds: RECT, thickness: i32) -> RECT {
    let pad = thickness + frame::OUTER_INSET;
    RECT {
        left: bounds.left - pad,
        top: bounds.top - pad,
        right: bounds.right + pad,
        bottom: bounds.bottom + pad,
    }
}

/// Read the target bounds and DPI once, so size, stroke and corners agree
/// while the user drags a window between monitors.
fn frame_paint(target: HWND, style: FrameStyle) -> Option<FramePaint> {
    let mut bounds = RECT::default();
    // SAFETY: bounds is a writable RECT for this synchronous DWM query.
    if unsafe {
        DwmGetWindowAttribute(
            target,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut bounds).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    } != 0
        || bounds.left >= bounds.right
        || bounds.top >= bounds.bottom
    {
        return None;
    }
    let scale = frame::scale_factor(target);
    let thickness = scaled_frame_pad(style.thickness, scale);
    Some(FramePaint {
        rect: frame_rect(bounds, thickness),
        rgb: style.color.unwrap_or_else(ring_accent),
        alpha: style.opacity as f32 / 100.0,
        thickness,
        radius: if style.rounded {
            frame::corner_radius(target, scale)
        } else {
            0.0
        },
    })
}

pub(super) fn refresh_frames() {
    let targets: Vec<HWND> = PIN.with(|s| s.borrow().pins.iter().map(|pin| pin.hwnd).collect());
    for target in targets {
        if PIN.with(|s| s.borrow().frame.is_some()) {
            show_border(target);
        } else if let Some((border, drawer)) = with_pin_mut(target, |pin| {
            (std::mem::take(&mut pin.border), pin.drawer.take())
        }) {
            // Synchronous destruction can dispatch events. Detach first, keep
            // tracking the pin and drop the drawer outside the state borrow.
            destroy_border(border, drawer);
        }
    }
    if PIN.with(|s| s.borrow().frame.is_none()) {
        frame::release_factory();
    }
}

fn shown(target: HWND) -> bool {
    // SAFETY: handle-only queries for a target whose ownership was just checked.
    (unsafe { IsWindowVisible(target) != 0 && IsIconic(target) == 0 }) && !cloaked(target)
}

pub(super) fn border_of(target: HWND) -> HWND {
    with_pin(target, |pin| pin.border).unwrap_or(null_mut())
}

/// The shared backup timer also reaches pins whose first ring creation failed.
pub(super) fn sync_border(target: HWND) {
    if !tracked(target) {
        return;
    }
    if !owns_pin(target) {
        let _ = unpin_window(target);
        return;
    }
    if !is_topmost(target) {
        reapply_pin(target);
        if !is_topmost(target) {
            hide_border_for(target);
            return;
        }
    }
    show_border(target);
}

/// A nested event may close or re-pin the target during a Win32 or D2D call.
/// Only put a drawer back on the same pin and the very same border.
pub(super) fn show_border(target: HWND) {
    let Some(style) = PIN.with(|s| s.borrow().frame) else {
        return;
    };
    if !owns_pin(target) {
        return;
    }
    let Some((token, mut border)) = with_pin(target, |pin| (pin.token, pin.border)) else {
        return;
    };
    let Some(paint) = shown(target).then(|| frame_paint(target, style)).flatten() else {
        hide_border_for(target);
        return;
    };
    if border.is_null() {
        let Some(created) = create_border(target, token, paint.rect) else {
            return;
        };
        border = created;
    }
    let Some(mut drawer) = with_pin_mut(target, |pin| {
        if pin.token == token && pin.border == border {
            pin.drawer.take()
        } else {
            None
        }
    })
    .flatten() else {
        return;
    };
    let painted = position_and_paint(target, border, &paint, &mut drawer);
    let mut returned = Some(drawer);
    let attached = with_pin_mut(target, |pin| {
        if pin.token != token || pin.border != border || pin.drawer.is_some() {
            return false;
        }
        pin.drawer = returned.take();
        true
    });
    if attached == Some(true) && !painted {
        // Never leave a detached or incorrectly sized ring visible after a
        // failed SetWindowPos or draw. The next sync will retry both.
        hide_border_for(target);
    }
}

fn register_border_class() -> bool {
    CLASS_REGISTERED.with(|done| {
        if done.get() {
            return true;
        }
        let class = super::super::wide(BORDER_CLASS);
        // SAFETY: the module and shared system cursor outlive every border.
        // The class name is NUL-terminated and valid through registration.
        let registered = unsafe {
            let wnd = WNDCLASSW {
                lpfnWndProc: Some(border_proc),
                hInstance: GetModuleHandleW(std::ptr::null()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&wnd) != 0
        } || io::Error::last_os_error().raw_os_error()
            == Some(ERROR_CLASS_ALREADY_EXISTS as i32);
        done.set(registered);
        registered
    })
}

fn create_border(target: HWND, token: usize, rect: RECT) -> Option<HWND> {
    if !register_border_class() {
        return None;
    }
    let class = super::super::wide(BORDER_CLASS);
    // SAFETY: the class name lives through creation. This UI thread owns the
    // hidden popup until the pin takes it, or destroys it on failure below.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            std::ptr::null(),
            WS_POPUP | WS_DISABLED,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return None;
    }
    if !make_border_transparent(hwnd) {
        destroy_border(hwnd, None);
        return None;
    }
    let exclude = 1i32;
    // SAFETY: the UI thread still owns hwnd and exclude is a live BOOL.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_EXCLUDED_FROM_PEEK as u32,
            (&raw const exclude).cast(),
            std::mem::size_of_val(&exclude) as u32,
        );
    }
    // Creation can pump messages. A nested sync that won the race keeps its
    // ring. Do not overwrite its HWND or drop a COM object under a borrow.
    if live(hwnd)
        && PIN.with(|s| s.borrow().frame.is_some())
        && owns_pin(target)
        && with_pin_mut(target, |pin| {
            if pin.token != token || !pin.border.is_null() || pin.drawer.is_some() {
                return false;
            }
            pin.border = hwnd;
            pin.drawer = Some(FrameDrawer::new(hwnd));
            true
        }) == Some(true)
    {
        Some(hwnd)
    } else {
        destroy_border(hwnd, None);
        None
    }
}

fn make_border_transparent(hwnd: HWND) -> bool {
    // SAFETY: this thread owns hwnd. DWM borrows the region only for the
    // call. Delete our region once, including on a failed layered setup.
    unsafe {
        let pos = -GetSystemMetrics(SM_CXVIRTUALSCREEN) - 8;
        let region = CreateRectRgn(pos, 0, pos + 1, 1);
        if region.is_null() {
            return false;
        }
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: 1,
            hRgnBlur: region,
            fTransitionOnMaximized: 0,
        };
        let ok = DwmEnableBlurBehindWindow(hwnd, &blur) == 0
            && SetLayeredWindowAttributes(hwnd, 0, 0, LWA_COLORKEY) != 0
            && SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) != 0;
        DeleteObject(region);
        ok
    }
}

fn position_flags(visible: bool, same_rect: bool, behind: bool) -> Option<u32> {
    if visible && same_rect && behind {
        return None;
    }
    let mut flags = SWP_NOREDRAW | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if !visible {
        flags |= SWP_SHOWWINDOW;
    }
    if same_rect {
        flags |= SWP_NOMOVE | SWP_NOSIZE;
    }
    if behind {
        flags |= SWP_NOZORDER;
    }
    Some(flags)
}

fn position_and_paint(
    target: HWND,
    border: HWND,
    paint: &FramePaint,
    drawer: &mut FrameDrawer,
) -> bool {
    let rect = paint.rect;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let mut current = RECT::default();
    // SAFETY: border is this UI thread's attached popup. These handle-only
    // queries do not activate the target. current lives through GetWindowRect.
    let (visible, same_rect, behind) = unsafe {
        (
            IsWindowVisible(border) != 0,
            GetWindowRect(border, &mut current) != 0
                && current.left == rect.left
                && current.top == rect.top
                && current.right == rect.right
                && current.bottom == rect.bottom,
            GetWindow(border, GW_HWNDPREV) == target,
        )
    };
    // SAFETY: move only our ring, using the tracked window as the z-order
    // anchor. No pin state is borrowed across synchronous window messages.
    if let Some(flags) = position_flags(visible, same_rect, behind)
        && (unsafe { SetWindowPos(border, target, rect.left, rect.top, width, height, flags) } == 0
            || border_of(target) != border
            || !owns_pin(target))
    {
        return false;
    }
    if !visible {
        drawer.invalidate();
    }
    let local = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    drawer.paint(local, paint.rgb, paint.alpha, paint.thickness, paint.radius)
}

pub(super) fn hide_border_for(target: HWND) {
    let border = border_of(target);
    // SAFETY: WM_NCDESTROY detaches the ring on this UI thread. Only hide
    // this pin's own visible popup, with no live borrow of the pin state.
    if !border.is_null() && unsafe { IsWindowVisible(border) != 0 } {
        unsafe {
            ShowWindow(border, SW_HIDE);
        }
    }
}

pub(super) fn destroy_border(border: HWND, drawer: Option<FrameDrawer>) {
    drop(drawer);
    if !border.is_null() {
        // SAFETY: the pin or create_border owned the ring on this UI thread.
        unsafe {
            DestroyWindow(border);
        }
    }
}

/// If Windows closes a border independently of its target, clear the HWND
/// before it can be reused. The next sync recreates the missing ring.
fn detach_border(hwnd: HWND) {
    let drawer = PIN.with(|s| {
        let mut state = s.borrow_mut();
        let pin = state.pins.iter_mut().find(|pin| pin.border == hwnd)?;
        pin.border = null_mut();
        pin.drawer.take()
    });
    drop(drawer);
    forget_ring_accent();
}

unsafe extern "system" fn border_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCDESTROY => detach_border(hwnd),
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => forget_ring_accent(),
        WM_ERASEBKGND => return 1,
        // SAFETY: IDC_ARROW is a shared system cursor. This UI thread borrows it.
        WM_SETCURSOR => unsafe {
            let cursor = LoadCursorW(null_mut(), IDC_ARROW);
            if !cursor.is_null() {
                SetCursor(cursor);
            }
            return 1;
        },
        _ => {}
    }
    // SAFETY: pass the original arguments of this UI-thread window procedure through unchanged.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_keeps_the_full_stroke_outside_opaque_windows() {
        let bounds = RECT {
            left: -400,
            top: 100,
            right: -100,
            bottom: 500,
        };
        for thickness in [1, 4, 32] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let stroke = scaled_frame_pad(thickness, scale);
                let frame = frame_rect(bounds, stroke);
                let center = frame::convert_rect(frame, stroke);
                let half = stroke as f32 / 2.0;
                assert_eq!(center.left + half, bounds.left as f32);
                assert_eq!(center.top + half, bounds.top as f32);
                assert_eq!(center.right - half, bounds.right as f32);
                assert_eq!(center.bottom - half, bounds.bottom as f32);
                assert_eq!(bounds.left as f32 - (center.left - half), stroke as f32);
            }
        }
    }

    #[test]
    fn a_stationary_ring_still_repairs_z_order_without_activating() {
        assert_eq!(position_flags(true, true, true), None);
        let restack = position_flags(true, true, false).unwrap();
        assert_eq!(restack & SWP_NOZORDER, 0);
        assert_ne!(restack & SWP_NOACTIVATE, 0);
        assert_ne!(restack & SWP_NOMOVE, 0);
        assert_ne!(restack & SWP_NOSIZE, 0);
        let moved = position_flags(true, false, true).unwrap();
        assert_ne!(moved & SWP_NOZORDER, 0);
        assert_eq!(moved & (SWP_NOSIZE | SWP_NOMOVE), 0);
        let shown = position_flags(false, true, true).unwrap();
        assert_ne!(shown & SWP_SHOWWINDOW, 0);
        assert_ne!(shown & SWP_NOACTIVATE, 0);
    }
}
