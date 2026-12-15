//! Bounded worker-thread HTTP reads for package discovery and icons.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::{
    Foundation::Uri,
    Web::Http::HttpClient,
    core::{HSTRING, Interface},
};

pub(super) fn download(
    url: &str,
    max_bytes: usize,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<u8>> {
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
    {
        return None;
    }
    // WinRT HttpClient on a worker thread; poll instead of blocking the apartment.
    let client = HttpClient::new().ok()?;
    // Some image hosts reject requests without a product token.
    if let Ok(headers) = client.DefaultRequestHeaders()
        && let Ok(agents) = headers.UserAgent()
    {
        let _ = agents.TryParseAdd(&HSTRING::from("PowerKit"));
    }
    let uri = Uri::CreateUri(&HSTRING::from(url)).ok()?;
    let op = client.GetBufferAsync(&uri).ok()?;
    let started = Instant::now();
    let buffer = loop {
        match op.Status() {
            Ok(windows_future::AsyncStatus::Started) => {
                if started.elapsed() > timeout
                    || cancel.is_some_and(|flag| flag.load(Ordering::Acquire))
                {
                    if let Ok(info) = op.cast::<windows_future::IAsyncInfo>() {
                        let _ = info.Cancel();
                    }
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Ok(windows_future::AsyncStatus::Completed) => break op.GetResults().ok()?,
            _ => return None,
        }
    };
    let length = buffer.Length().ok()? as usize;
    if length == 0 || length > max_bytes {
        return None;
    }
    let reader = windows::Storage::Streams::DataReader::FromBuffer(&buffer).ok()?;
    let mut bytes = vec![0u8; length];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}
