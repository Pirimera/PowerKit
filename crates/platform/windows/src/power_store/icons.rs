//! Package logos from local `DisplayIcon` paths and optional HTTP(S) icon URLs.
//!
//! Extraction/download/encoding run only on worker threads through [`prefetch_local`]
//! and [`prefetch_remote`]; the UI thread reads finished bytes with [`cached`] and never
//! touches files, COM or the network. Downloaded logos are scaled down and kept in
//! `%LOCALAPPDATA%\PowerKit\icons` so later starts need no network.
use super::super::wide;
use crate::icon_png::{MAX_PNG_BYTES, PngEncoder};
use powerkit_core::power_store::PackageSummary;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::{System::Com::COINIT_MULTITHREADED, UI::WindowsAndMessaging::HICON};
use windows::core::Owned;
use windows_sys::Win32::UI::WindowsAndMessaging::PrivateExtractIconsW;

/// Pixel size of the extracted icon; the table shows it at 24 DIP, so this stays sharp to 200%.
const ICON_PIXELS: i32 = 48;
/// Downloaded logos are scaled down to this longest side before they are cached.
const REMOTE_ICON_PIXELS: u32 = 96;
const MAX_ICON_DOWNLOAD_BYTES: usize = 2 * 1024 * 1024;
const ICON_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(20);
/// Larger bodies (the icon database) get more time.
const BULK_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// A failed lookup is not repeated for this long (UniGetUI retries on a similar interval).
const FAILED_RETRY: Duration = Duration::from_secs(10 * 60);
const DOWNLOAD_WORKERS: usize = 6;

enum Entry {
    Ready(Arc<[u8]>),
    /// Claimed by a worker; other workers skip it.
    Loading,
    Failed(Instant),
}

type Cache = Mutex<HashMap<String, Entry>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Finished PNG bytes for an icon location, if a prefetch already produced them.
pub fn cached(location: &str) -> Option<Arc<[u8]>> {
    match cache().lock().ok()?.get(location) {
        Some(Entry::Ready(bytes)) => Some(Arc::clone(bytes)),
        _ => None,
    }
}

/// Marks every location that still needs work as `Loading` and returns those.
fn claim<'a>(locations: impl Iterator<Item = &'a str>) -> Vec<String> {
    let Ok(mut cache) = cache().lock() else {
        return Vec::new();
    };
    let mut claimed = Vec::new();
    for location in locations.filter(|location| !location.is_empty()) {
        let needs_work = match cache.get(location) {
            None => true,
            Some(Entry::Failed(at)) => at.elapsed() >= FAILED_RETRY,
            Some(Entry::Ready(_) | Entry::Loading) => false,
        };
        if needs_work {
            cache.insert(location.to_string(), Entry::Loading);
            claimed.push(location.to_string());
        }
    }
    claimed
}

fn finish(location: &str, png: Option<Vec<u8>>) {
    if let Ok(mut cache) = cache().lock() {
        let entry = match png {
            Some(bytes) => Entry::Ready(Arc::from(bytes)),
            None => Entry::Failed(Instant::now()),
        };
        cache.insert(location.to_string(), entry);
    }
}

/// Extracts every not-yet-cached local `DisplayIcon` (never the network). Worker thread only.
pub fn prefetch_local(packages: &[PackageSummary]) {
    let pending = claim(
        packages
            .iter()
            .filter_map(|package| package.icon.as_deref())
            .filter(|location| !is_http_url(location)),
    );
    if pending.is_empty() {
        return;
    }
    let encoder = PngEncoder::new(COINIT_MULTITHREADED);
    for location in pending {
        let png = encoder
            .as_ref()
            .and_then(|encoder| resolve_local(encoder, &location));
        finish(&location, png);
    }
}

/// Downloads every not-yet-cached HTTP(S) icon with a few parallel workers and calls
/// `on_ready` after each logo becomes available. Worker thread only; returns when done.
pub fn prefetch_remote(locations: &[String], cancelled: &AtomicBool, on_ready: &(dyn Fn() + Sync)) {
    if locations.is_empty() || cancelled.load(Ordering::Acquire) {
        return;
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..DOWNLOAD_WORKERS.min(locations.len()) {
            scope.spawn(|| {
                // Each worker owns its COM apartment and WIC factory.
                let encoder = PngEncoder::new(COINIT_MULTITHREADED);
                while let Some(location) = locations.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // Claim only when ready to fetch. Otherwise a superseded batch
                    // could leave every remaining URL marked Loading indefinitely.
                    if cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    if !is_http_url(location)
                        || claim(std::iter::once(location.as_str())).is_empty()
                    {
                        continue;
                    }
                    let png = encoder
                        .as_ref()
                        .and_then(|encoder| resolve_remote(encoder, location));
                    let ready = png.is_some();
                    finish(location, png);
                    if ready {
                        on_ready();
                    }
                }
            });
        }
    });
}

/// Downloads an HTTPS body for the icon database refresh. Worker thread only.
pub fn download_url(url: &str, max_bytes: usize) -> Option<Vec<u8>> {
    super::http::download(url, max_bytes, BULK_DOWNLOAD_TIMEOUT, None)
}

fn resolve_local(encoder: &PngEncoder, location: &str) -> Option<Vec<u8>> {
    parse_location(location)
        .and_then(|(path, index)| extract_icon(&path, index))
        .and_then(|icon| encoder.encode_hicon(&icon))
}

/// Disk cache first, then the network; fresh downloads are stored for the next start.
fn resolve_remote(encoder: &PngEncoder, url: &str) -> Option<Vec<u8>> {
    let path = disk_cache_path(url);
    if let Some(png) = path.as_ref().and_then(|path| read_disk_icon(path)) {
        return Some(png);
    }
    let bytes = super::http::download(url, MAX_ICON_DOWNLOAD_BYTES, ICON_DOWNLOAD_TIMEOUT, None)?;
    let png = encoder.encode_image_bytes(&bytes, REMOTE_ICON_PIXELS)?;
    if let Some(path) = path {
        write_disk_icon(&path, &png);
    }
    Some(png)
}

pub(super) fn is_http_url(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

/// `%LOCALAPPDATA%\PowerKit\icons\<hash of url>.png`; a changed URL is a new file.
fn disk_cache_path(url: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("PowerKit")
            .join("icons")
            .join(format!("{:016x}.png", fnv1a(url.as_bytes()))),
    )
}

/// Stable 64-bit FNV-1a; the std hasher may change between Rust versions.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn read_disk_icon(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    (bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() as u64 <= MAX_PNG_BYTES)
        .then_some(bytes)
}

fn write_disk_icon(path: &Path, png: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Write beside the target first so a crash never leaves a truncated logo behind.
    let temp = path.with_extension("tmp");
    if std::fs::write(&temp, png).is_ok() && std::fs::rename(&temp, path).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

/// Splits a `DisplayIcon` value into an existing file path and icon index.
fn parse_location(raw: &str) -> Option<(String, i32)> {
    let trimmed = raw.trim().trim_matches('"').trim();
    let (path, index) = match trimmed.rsplit_once(',') {
        Some((path, index)) => match index.trim().parse::<i32>() {
            Ok(index) => (path, index),
            Err(_) => (trimmed, 0),
        },
        None => (trimmed, 0),
    };
    let path = path.trim().trim_matches('"').trim();
    (!path.is_empty() && Path::new(path).is_file()).then(|| (path.to_string(), index))
}

fn extract_icon(path: &str, index: i32) -> Option<Owned<HICON>> {
    let path = wide(path);
    let mut icon = std::ptr::null_mut();
    let mut id = 0u32;
    // SAFETY: `path` is NUL-terminated UTF-16; one handle slot and one id slot are provided.
    let count = unsafe {
        PrivateExtractIconsW(
            path.as_ptr(),
            index,
            ICON_PIXELS,
            ICON_PIXELS,
            &mut icon,
            &mut id,
            1,
            0,
        )
    };
    // SAFETY: a successful extraction transfers one private HICON to the
    // worker thread. Owned releases it once when encoding has finished.
    (count != 0 && count != u32::MAX && !icon.is_null()).then(|| unsafe { Owned::new(HICON(icon)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_icon_locations_parse_quotes_and_indices() {
        let exe = std::env::current_exe().unwrap();
        let exe = exe.to_string_lossy();
        assert_eq!(parse_location(&exe), Some((exe.to_string(), 0)));
        assert_eq!(
            parse_location(&format!("\"{exe}\",-101")),
            Some((exe.to_string(), -101))
        );
        assert_eq!(
            parse_location(&format!("{exe}, 2")),
            Some((exe.to_string(), 2))
        );
        assert_eq!(parse_location("C:\\missing\\nothing.exe,0"), None);
        assert_eq!(parse_location(""), None);
    }

    #[test]
    fn system_icon_is_encoded_as_png_and_cached() {
        use powerkit_core::power_store::{ManagerKind, PackageKey};
        let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let location = format!("{windows}\\System32\\shell32.dll,3");
        let package = PackageSummary {
            key: PackageKey::new(ManagerKind::WinGet, "local", "Synthetic.Icon"),
            name: "Synthetic".into(),
            version: Some("1.0".into()),
            available_version: None,
            update_available: false,
            scope: None,
            install_date: None,
            updated_at: None,
            icon: Some(location.clone()),
        };
        prefetch_local(std::slice::from_ref(&package));
        let png = cached(&location).expect("shell32 icon should encode");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(cached("C:\\missing\\nothing.exe,0").is_none());
    }

    #[test]
    fn fnv_hash_is_stable_across_builds() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn claim_skips_loading_ready_and_recently_failed_locations() {
        let ready = "https://example.test/claim-ready.png";
        let failed = "https://example.test/claim-failed.png";
        let fresh = "https://example.test/claim-fresh.png";
        finish(ready, Some(vec![1]));
        finish(failed, None);
        let claimed = claim([ready, failed, fresh, fresh, ""].into_iter());
        assert_eq!(claimed, [fresh]);
        assert!(cached(ready).is_some());
        assert!(cached(fresh).is_none());
    }
}
