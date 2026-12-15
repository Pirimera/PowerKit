//! In-memory WIC encoding for pinned window icons and package logos.
//! Only the PNG bytes leave the calling thread.
use windows::Win32::{
    Foundation::HGLOBAL,
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
        GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
        WICBitmapEncoderNoCache, WICBitmapInterpolationModeFant, WICConvertBitmapSource,
        WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT, CoCreateInstance, CoInitializeEx, CoUninitialize,
        STREAM_SEEK_CUR, STREAM_SEEK_SET, StructuredStorage::CreateStreamOnHGlobal,
    },
    UI::WindowsAndMessaging::HICON,
};
use windows::core::Owned;

/// A small BGRA PNG is far below this; larger output means a broken encoder or source.
pub(crate) const MAX_PNG_BYTES: u64 = 256 * 1024;

/// Balances a successful `CoInitializeEx` on the same thread.
struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: only set after CoInitializeEx succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// WIC factory bound to the caller's COM apartment.
pub(crate) struct PngEncoder {
    // Declaration order is drop order: release the factory before CoUninitialize.
    factory: IWICImagingFactory,
    _com: ComGuard,
}

impl PngEncoder {
    pub(crate) fn new(apartment: COINIT) -> Option<Self> {
        // SAFETY: WIC supports the UI thread's STA and the catalog workers' MTA.
        // RPC_E_CHANGED_MODE leaves an existing apartment in place. Balance
        // only successful initializations, on the thread that called us.
        let com = ComGuard(unsafe { CoInitializeEx(None, apartment) }.is_ok());
        // SAFETY: the factory is used and released on this thread only.
        let factory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
                .ok()?;
        Some(Self { factory, _com: com })
    }

    pub(crate) fn encode_hicon(&self, icon: &Owned<HICON>) -> Option<Vec<u8>> {
        // SAFETY: every COM object below lives on this thread and is released before
        // returning; `icon` stays valid for the CreateBitmapFromHICON call.
        unsafe {
            let bitmap = self.factory.CreateBitmapFromHICON(**icon).ok()?;
            self.encode_source(&bitmap)
        }
    }

    /// Decodes any WIC-supported image and re-encodes it as a PNG whose longest side is at
    /// most `limit` pixels.
    pub(crate) fn encode_image_bytes(&self, bytes: &[u8], limit: u32) -> Option<Vec<u8>> {
        // SAFETY: stream, decoder and converters stay on this thread; `bytes` outlives the decode.
        unsafe {
            let stream = self.factory.CreateStream().ok()?;
            stream.InitializeFromMemory(bytes).ok()?;
            let decoder = self
                .factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            // Palette formats cannot be scaled directly; premultiplied alpha scales cleanly.
            let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).ok()?;
            let (mut width, mut height) = (0u32, 0u32);
            source.GetSize(&mut width, &mut height).ok()?;
            let longest = width.max(height);
            if longest <= limit {
                return self.encode_source(&source);
            }
            let scale = f64::from(limit) / f64::from(longest);
            let scaled_width = ((f64::from(width) * scale).round() as u32).max(1);
            let scaled_height = ((f64::from(height) * scale).round() as u32).max(1);
            let scaler = self.factory.CreateBitmapScaler().ok()?;
            scaler
                .Initialize(
                    &source,
                    scaled_width,
                    scaled_height,
                    WICBitmapInterpolationModeFant,
                )
                .ok()?;
            self.encode_source(&scaler)
        }
    }

    unsafe fn encode_source(&self, source: &IWICBitmapSource) -> Option<Vec<u8>> {
        // SAFETY: caller keeps `source` alive; all COM objects are released before return.
        unsafe {
            let (mut width, mut height) = (0u32, 0u32);
            source.GetSize(&mut width, &mut height).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
            let encoder = self
                .factory
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
                .ok()?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
            let mut frame = None;
            let mut options = None;
            encoder.CreateNewFrame(&mut frame, &mut options).ok()?;
            let frame = frame?;
            frame.Initialize(options.as_ref()).ok()?;
            frame.SetSize(width, height).ok()?;
            let mut format = GUID_WICPixelFormat32bppBGRA;
            frame.SetPixelFormat(&mut format).ok()?;
            frame.WriteSource(source, std::ptr::null()).ok()?;
            frame.Commit().ok()?;
            encoder.Commit().ok()?;

            let mut length = 0u64;
            stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length)).ok()?;
            if length == 0 || length > MAX_PNG_BYTES {
                return None;
            }
            stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
            let mut bytes = vec![0u8; length as usize];
            let mut read = 0u32;
            stream
                .Read(bytes.as_mut_ptr().cast(), length as u32, Some(&mut read))
                .ok()
                .ok()?;
            bytes.truncate(read as usize);
            (!bytes.is_empty()).then_some(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::COINIT_MULTITHREADED;

    #[test]
    fn images_are_scaled_to_the_requested_limit() {
        use windows::Win32::Graphics::Imaging::WICBitmapCacheOnDemand;
        const LIMIT: u32 = 96;
        let encoder = PngEncoder::new(COINIT_MULTITHREADED).expect("WIC factory");
        // SAFETY: the synthetic bitmap lives on this thread for the whole block.
        let (original, scaled) = unsafe {
            let bitmap = encoder
                .factory
                .CreateBitmap(
                    512,
                    256,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnDemand,
                )
                .expect("synthetic bitmap");
            let original = encoder
                .encode_source(&bitmap)
                .expect("encode synthetic PNG");
            let scaled = encoder
                .encode_image_bytes(&original, LIMIT)
                .expect("scale synthetic PNG");
            (original, scaled)
        };
        assert_eq!(png_size(&encoder, &original), (512, 256));
        assert_eq!(png_size(&encoder, &scaled), (LIMIT, LIMIT / 2));
    }

    fn png_size(encoder: &PngEncoder, bytes: &[u8]) -> (u32, u32) {
        // SAFETY: decoder objects stay on this thread; `bytes` outlives them.
        unsafe {
            let stream = encoder.factory.CreateStream().unwrap();
            stream.InitializeFromMemory(bytes).unwrap();
            let decoder = encoder
                .factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .unwrap();
            let frame = decoder.GetFrame(0).unwrap();
            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height).unwrap();
            (width, height)
        }
    }
}
