//! A top-down, 32-bit GDI surface shared by capture and overlay painting.
use crate::fault::Fault;
use std::{cell::Cell, io, ptr::null_mut, slice};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, HFONT, HGDIOBJ, SelectObject,
};

/// The private bitmap stays selected in this memory DC until drop. The handles
/// and pixel pointer keep the surface on the UI thread that created it.
pub(super) struct Dib {
    pub(super) dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    len: usize,
    pub(super) width: i32,
    pub(super) height: i32,
    /// The cached label font is owned here and restored out of the DC after use.
    pub(super) font: Cell<(HFONT, i32)>,
}

/// A DIB row has a signed byte stride and the bitmap size must fit a DWORD.
/// At 32 bits per pixel each row is already DWORD-aligned.
fn pixel_count(width: i32, height: i32) -> Option<usize> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let stride = width.checked_mul(4)? as u32;
    let bytes = stride.checked_mul(height as u32)?;
    Some(bytes as usize / size_of::<u32>())
}

impl Dib {
    pub(super) fn new(width: i32, height: i32) -> io::Result<Self> {
        let len = pixel_count(width, height).ok_or(Fault::MeasureSurface)?;
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;

        // SAFETY: a null source creates a screen-compatible DC owned by this
        // thread. The header and out-pointer live through CreateDIBSection.
        // We release partial allocations here and transfer both handles to
        // Drop only after the private bitmap has been selected successfully.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(Fault::MeasureSurface.into());
            }
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return Err(Fault::MeasureSurface.into());
            }
            let previous = SelectObject(dc, bitmap);
            if bits.is_null() || previous.is_null() {
                DeleteDC(dc);
                DeleteObject(bitmap);
                return Err(Fault::MeasureSurface.into());
            }
            // Initialize even the reserved byte before exposing safe u32 slices.
            // No drawing has been issued to this new bitmap.
            let bits = bits.cast::<u32>();
            bits.write_bytes(0, len);
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits,
                len,
                width,
                height,
                font: Cell::new((null_mut(), 0)),
            })
        }
    }

    /// Keep the existing allocation when the frame size is unchanged.
    pub(super) fn ensure(
        slot: &mut Option<Self>,
        width: i32,
        height: i32,
    ) -> io::Result<&mut Self> {
        if slot
            .as_ref()
            .is_some_and(|dib| dib.width != width || dib.height != height)
        {
            *slot = None;
        }
        match slot {
            Some(dib) => Ok(dib),
            None => Ok(slot.insert(Self::new(width, height)?)),
        }
    }

    /// Read the original BGRX pixels in place. Do not draw into this DC
    /// through GDI while a slice is live.
    pub(super) fn pixels(&self) -> &[u32] {
        // SAFETY: GdiFlush completes pending writes on the owning thread.
        // The selected DIB owns len initialized, aligned pixels for the entire
        // borrow and is never written from another thread.
        unsafe {
            GdiFlush();
            slice::from_raw_parts(self.bits, self.len)
        }
    }

    pub(super) fn pixels_mut(&mut self) -> &mut [u32] {
        // SAFETY: flush this thread's drawing before exclusive CPU access.
        // The slice borrows the live DIB and ends before drawing resumes.
        unsafe {
            GdiFlush();
            slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: this is the owning thread. Restore the borrowed stock bitmap,
        // then release our DC, bitmap and optional cached font exactly once.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
            let (font, _) = self.font.get();
            if !font.is_null() {
                DeleteObject(font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_are_checked_before_allocating_a_dib() {
        assert_eq!(pixel_count(3840, 2160), Some(8_294_400));
        for (width, height) in [(0, 1), (1, i32::MIN), (i32::MAX, 1), (65536, 65536)] {
            assert!(Dib::new(width, height).is_err());
        }
    }

    #[test]
    fn gdi_drawing_is_visible_in_top_down_row_order() {
        use windows_sys::Win32::Graphics::Gdi::SetPixelV;

        let dib = Dib::new(3, 2).unwrap();
        // SAFETY: only this test thread draws into the private memory DC.
        // No CPU slice is live until after these synthetic writes.
        unsafe {
            assert_ne!(SetPixelV(dib.dc, 2, 0, 0x0000_00ff), 0);
            assert_ne!(SetPixelV(dib.dc, 0, 1, 0x00ff_0000), 0);
        }
        let pixels = dib.pixels();
        assert_eq!(pixels[2] & 0x00ff_ffff, 0x00ff_0000);
        assert_eq!(pixels[3] & 0x00ff_ffff, 0x0000_00ff);
    }

    #[test]
    fn a_reused_dib_preserves_raw_pixels_and_resizes_on_demand() {
        let mut slot = None;
        let first = Dib::ensure(&mut slot, 3, 2).unwrap();
        let pixels = [0x00ff_00ff, 0x00ff_00fe, 0xaa12_3456, 1, 2, 3];
        first.pixels_mut().copy_from_slice(&pixels);
        let original = first.dc;
        let same = Dib::ensure(&mut slot, 3, 2).unwrap();
        assert_eq!(same.dc, original);
        assert_eq!(same.pixels(), pixels);
        let resized = Dib::ensure(&mut slot, 4, 3).unwrap();
        assert_eq!(resized.pixels().len(), 12);
    }
}
