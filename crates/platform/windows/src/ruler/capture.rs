//! Monitor discovery is independent of capture. Opening the toolbar alone
//! requires neither a screenshot nor a full-screen bitmap.
use super::surface::Dib;
use crate::fault::Fault;
use std::{
    io,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{LPARAM, RECT},
    Graphics::Gdi::{
        BitBlt, CAPTUREBLT, CreateDCW, DeleteDC, EnumDisplayMonitors, GdiFlush, GetDC,
        GetDeviceCaps, GetMonitorInfoW, HDC, HMONITOR, HORZRES, HORZSIZE, MONITORINFOEXW,
        ReleaseDC, SRCCOPY,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Display {
    pub(super) origin_x: i32,
    pub(super) origin_y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) dpi: f32,
    pub(super) px_to_mm: f32,
    pub(super) primary: bool,
}

/// An incomplete layout would allow input through to uncovered monitors.
/// Accept the enumeration only if every listed monitor can be described.
pub(super) fn displays() -> io::Result<Vec<Display>> {
    let mut handles = Vec::<HMONITOR>::new();
    // SAFETY: the synchronous callback has exclusive access to this local vec
    // for the duration of this call on the UI thread. Null DC and clip select
    // the entire virtual desktop.
    let complete = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enum_monitor),
            (&raw mut handles) as LPARAM,
        )
    };
    if complete == 0 || handles.is_empty() {
        return Err(Fault::NoDisplay.into());
    }
    handles.into_iter().map(describe).collect()
}

unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> i32 {
    // SAFETY: displays passes this stack address to EnumDisplayMonitors, which
    // serially invokes us before returning. The monitor handles are borrowed.
    let handles = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    1
}

fn describe(monitor: HMONITOR) -> io::Result<Display> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: Windows validates this borrowed monitor handle. The extended
    // structure starts with MONITORINFO and all out-parameters live through
    // these synchronous calls on the enumerating thread.
    unsafe {
        if GetMonitorInfoW(monitor, (&raw mut info).cast()) == 0
            || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) < 0
            || dpi_x == 0
        {
            return Err(Fault::NoDisplay.into());
        }
    }
    let rect = info.monitorInfo.rcMonitor;
    let (width, height) = dimensions(rect)?;
    Ok(Display {
        origin_x: rect.left,
        origin_y: rect.top,
        width,
        height,
        dpi: dpi_x as f32,
        px_to_mm: physical_scale(&info),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn dimensions(rect: RECT) -> io::Result<(i32, i32)> {
    match (
        rect.right.checked_sub(rect.left),
        rect.bottom.checked_sub(rect.top),
    ) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Ok((w, h)),
        _ => Err(Fault::NoDisplay.into()),
    }
}

/// Physical dimensions are optional. Zero requests the core's 96 DPI fallback.
fn physical_scale(info: &MONITORINFOEXW) -> f32 {
    let name = info.szDevice.as_ptr();
    // SAFETY: GetMonitorInfoW gave us a NUL-terminated display name. Supply
    // it as both driver and device so that a secondary display gets its own DC.
    // The DC is created, queried and deleted on this same thread.
    unsafe {
        let device = CreateDCW(name, name, null(), null());
        if device.is_null() {
            return 0.0;
        }
        let mm = GetDeviceCaps(device, HORZSIZE as i32);
        let px = GetDeviceCaps(device, HORZRES as i32);
        DeleteDC(device);
        if mm > 0 && px > 0 {
            mm as f32 / px as f32
        } else {
            0.0
        }
    }
}

/// Capture straight into the reusable DIB. A failed grab leaves no stale
/// frame for the next edge measurement to consume.
pub(super) fn grab(display: &Display, surface: &mut Option<Dib>) -> io::Result<()> {
    let result = Dib::ensure(surface, display.width, display.height)
        .and_then(|dib| blit(dib, display.origin_x, display.origin_y));
    if result.is_err() {
        *surface = None;
    }
    result
}

fn blit(surface: &mut Dib, x: i32, y: i32) -> io::Result<()> {
    // SAFETY: this thread exclusively borrows the destination DIB and holds
    // the screen DC until its GDI batch completes. CAPTUREBLT includes other
    // layered windows. The ruler excludes its own windows at creation.
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err(Fault::ScreenContext.into());
        }
        let copied = BitBlt(
            surface.dc,
            0,
            0,
            surface.width,
            surface.height,
            screen,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );
        let result = if copied == 0 {
            Err(io::Error::last_os_error())
        } else if GdiFlush() == 0 {
            Err(Fault::ScreenContext.into())
        } else {
            Ok(())
        };
        ReleaseDC(null_mut(), screen);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_size_accepts_negative_origins_and_rejects_invalid_extents() {
        let mut rect = RECT {
            left: -1920,
            top: -200,
            right: 0,
            bottom: 880,
        };
        assert_eq!(dimensions(rect).unwrap(), (1920, 1080));
        rect.bottom = rect.top;
        assert!(dimensions(rect).is_err());
        rect.bottom = 880;
        rect.left = i32::MIN;
        assert!(dimensions(rect).is_err());
    }

    #[test]
    fn failed_frame_allocation_discards_the_previous_measurement_source() {
        let mut surface = Some(Dib::new(2, 2).unwrap());
        let invalid = Display {
            origin_x: 0,
            origin_y: 0,
            width: 0,
            height: 2,
            dpi: 96.0,
            px_to_mm: 0.0,
            primary: true,
        };
        assert!(grab(&invalid, &mut surface).is_err());
        assert!(surface.is_none());
    }
}
