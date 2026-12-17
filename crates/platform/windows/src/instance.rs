//! Hands a launch's request to the PowerKit that is already running.
//!
//! The request is `powerkit_app::instance::Request`; this module is its
//! Windows transport. The second process sends one `WM_COPYDATA` to the
//! running app window and exits. The receiver only decodes inside that call
//! and posts itself a message, so nothing slow or modal runs while the sender
//! is blocked in `SendMessageW`.
use super::{clock, fault::Fault, wide};
pub use powerkit_app::instance::Request;
use powerkit_core::always_on;
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        FILETIME, HANDLE, HANDLE_FLAG_INHERIT, HWND, INVALID_HANDLE_VALUE, LPARAM,
        SetHandleInformation, WAIT_TIMEOUT,
    },
    System::{
        DataExchange::COPYDATASTRUCT,
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{
            GetCurrentProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{FindWindowW, SendMessageW, WM_APP, WM_COPYDATA},
};

/// An AlwaysOn request for the app window: wParam and lParam are the pair
/// from [`always_on_message`].
pub const ALWAYS_ON: u32 = WM_APP + 15;
/// A specific WM_COPYDATA refusal, distinguishable from a failed delivery.
pub const DISABLED: isize = -1;
/// Marks a `WM_COPYDATA` as a PowerKit request ("PKR1").
const COPY_ID: usize = 0x504B_5231;
const OPEN: u8 = 0;
const AWAKE: u8 = 1;
// Tag 2 belonged to a retired command. Keep the existing wire format.
const RENAME: u8 = 3;
const UNTIL: usize = 4;

/// Resolve caller-relative options before a slow startup or a handoff.
/// The running instance must never substitute its own parent or roll a
/// missed time-only deadline forward by a day.
pub fn resolve_launch(request: Request) -> io::Result<Request> {
    match request {
        Request::AlwaysOn(always_on::Request::Parent) => {
            let parent = parent_pid().ok_or(Fault::AlwaysOnParent)?;
            Ok(Request::AlwaysOn(always_on::Request::Process(parent)))
        }
        Request::AlwaysOn(always_on::Request::Until(local)) => {
            let dated = dated_expiry(local, clock::now_utc()).ok_or(Fault::AlwaysOnExpiry)?;
            Ok(Request::AlwaysOn(always_on::Request::Until(dated)))
        }
        other => Ok(other),
    }
}

fn dated_expiry(
    local: always_on::LocalExpiry,
    now: powerkit_core::primitives::UtcTicks,
) -> Option<always_on::LocalExpiry> {
    let target = clock::expiry_utc(local, now)?;
    clock::local_expiry(target)
}

fn parent_pid() -> Option<u32> {
    // SAFETY: the snapshot is private to this launch. No pointers are supplied
    // and the non-error handle transfers once to OwnedHandle for all exits.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return None;
    }
    // SAFETY: the validated snapshot is owned and closed once on this thread.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the sized output and borrowed snapshot are live throughout iteration.
    let mut found = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while found && entry.th32ProcessID != std::process::id() {
        // SAFETY: same snapshot and writable entry, used on this launch thread.
        found = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    let pid = entry.th32ParentProcessID;
    if !found || pid == 0 || pid == std::process::id() {
        return None;
    }
    // If the parent exited, the PID could already belong to a new process.
    // SAFETY: the query takes no pointers, and the successful handle becomes ours.
    let parent = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if parent.is_null() {
        return None;
    }
    // SAFETY: this is an owned process handle, released on every exit from here.
    let parent = unsafe { OwnedHandle::from_raw_handle(parent) };
    // SAFETY: the current-process pseudo handle is borrowed and must not be closed.
    let this = unsafe { GetCurrentProcess() };
    let older = created(parent.as_raw_handle())? <= created(this)?;
    // SAFETY: the borrowed handle has SYNCHRONIZE access. A zero wait never blocks.
    (older && unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } == WAIT_TIMEOUT)
        .then_some(pid)
}

fn created(process: HANDLE) -> Option<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: process is the launcher's or its parent's live query handle.
    // Four distinct output locals remain valid for the synchronous call.
    (unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) } != 0)
        .then(|| u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
}

/// The window-message form of an AlwaysOn request: (kind, value).
pub fn always_on_message(request: always_on::Request) -> (usize, isize) {
    match request {
        always_on::Request::Off => (0, 0),
        always_on::Request::Indefinite => (1, 0),
        always_on::Request::Minutes(minutes) => (2, minutes as isize),
        always_on::Request::Process(pid) => (3, pid as isize),
        // A 64-bit window message holds four 16-bit local calendar fields
        // on both supported Windows architectures. No pointer crosses it.
        always_on::Request::Until(local) => {
            let packed = u64::from(local.year)
                | u64::from(local.month) << 16
                | u64::from(local.day) << 32
                | u64::from(local.minute_of_day) << 48;
            (UNTIL, packed as isize)
        }
        // Unresolved parents cannot be sent. The decoder rejects this kind.
        always_on::Request::Parent => (usize::from(u8::MAX), 0),
    }
}
/// `None` for a pair that is not a request; minutes are clamped to the
/// valid interval.
pub fn always_on_from_message(kind: usize, value: isize) -> Option<always_on::Request> {
    if kind == UNTIL {
        let packed = u64::try_from(value).ok()?;
        let local = always_on::LocalExpiry {
            year: packed as u16,
            month: (packed >> 16) as u16,
            day: (packed >> 32) as u16,
            minute_of_day: (packed >> 48) as u16,
        };
        return local.valid().then_some(always_on::Request::Until(local));
    }
    let value = u32::try_from(value).ok();
    match kind {
        0 if value == Some(0) => Some(always_on::Request::Off),
        1 if value == Some(0) => Some(always_on::Request::Indefinite),
        2 => value.filter(|minutes| *minutes > 0).map(|minutes| {
            always_on::Request::Minutes(always_on::clamp_interval(i64::from(minutes)))
        }),
        3 => value
            .filter(|pid| *pid != 0)
            .map(always_on::Request::Process),
        _ => None,
    }
}
/// One tag byte, then the body: nothing for Open, a kind byte and a
/// little-endian `u32` for AlwaysOn (`u64` for Until only), NUL-terminated
/// UTF-16LE paths otherwise. Existing request payloads retain their sizes.
pub fn encode(request: &Request) -> Vec<u8> {
    match request {
        Request::Open => vec![OPEN],
        Request::AlwaysOn(request) => {
            let (kind, value) = always_on_message(*request);
            let mut bytes = vec![AWAKE, kind as u8];
            if kind == UNTIL {
                bytes.extend((value as u64).to_le_bytes());
            } else {
                bytes.extend((value as u32).to_le_bytes());
            }
            bytes
        }
        Request::Rename(files) => {
            let mut bytes = vec![RENAME];
            for path in files {
                for unit in path.as_os_str().encode_wide().chain(Some(0)) {
                    bytes.extend(unit.to_le_bytes());
                }
            }
            bytes
        }
    }
}
/// Return `None` for malformed requests and unknown or retired tags.
pub fn decode(bytes: &[u8]) -> Option<Request> {
    let (&tag, body) = bytes.split_first()?;
    match tag {
        OPEN if body.is_empty() => Some(Request::Open),
        AWAKE => {
            let (&kind, value) = body.split_first()?;
            let value = if usize::from(kind) == UNTIL {
                u64::from_le_bytes(value.try_into().ok()?)
            } else {
                u64::from(u32::from_le_bytes(value.try_into().ok()?))
            };
            always_on_from_message(usize::from(kind), isize::try_from(value).ok()?)
                .map(Request::AlwaysOn)
        }
        RENAME => {
            let (units, rest) = body.as_chunks::<2>();
            if !rest.is_empty() || (!body.is_empty() && !body.ends_with(&[0, 0])) {
                return None;
            }
            let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
            Some(Request::Rename(
                units
                    .split(|unit| *unit == 0)
                    .filter(|path| !path.is_empty())
                    .take(powerkit_core::media_renamer::MAX_BATCH)
                    .map(|path| PathBuf::from(OsString::from_wide(path)))
                    .collect(),
            ))
        }
        _ => None,
    }
}
/// Waits for the running instance to queue the request. Acknowledgement
/// does not imply that a later operation (e.g. binding a process) succeeded.
pub fn forward(request: &Request) -> io::Result<()> {
    forward_to(find_main(), request)
}

/// Deliver directly to a PowerKit app window. The isolated smoke test supplies
/// its own HWND so it can exercise the receiver without contacting a user session.
pub fn forward_to(hwnd: HWND, request: &Request) -> io::Result<()> {
    if hwnd.is_null() {
        return Err(Fault::NoRunningInstance.into());
    }
    let mut bytes = encode(request);
    let mut copy = COPYDATASTRUCT {
        dwData: COPY_ID,
        cbData: bytes.len() as u32,
        lpData: bytes.as_mut_ptr().cast(),
    };
    // SAFETY: `bytes` and `copy` stay alive until SendMessageW returns, and
    // the receiver copies the buffer before it answers.
    let accepted = unsafe {
        SendMessageW(
            hwnd,
            WM_COPYDATA,
            0,
            (&mut copy as *mut COPYDATASTRUCT) as LPARAM,
        )
    };
    delivery_result(accepted).map_err(Into::into)
}
fn delivery_result(reply: isize) -> Result<(), Fault> {
    match reply {
        1 => Ok(()),
        DISABLED => Err(Fault::AlwaysOnDisabled),
        _ => Err(Fault::ForwardFailed),
    }
}
/// The request in a `WM_COPYDATA` lParam, or `None` when another program sent
/// the message or the payload is malformed.
///
/// # Safety
/// `l` must be the lParam of a `WM_COPYDATA` being handled: Windows keeps the
/// sender's `COPYDATASTRUCT` and its buffer valid until the handler returns.
pub unsafe fn accept(l: LPARAM) -> Option<Request> {
    if l == 0 {
        return None;
    }
    // SAFETY: see the function contract.
    let data = unsafe { &*(l as *const COPYDATASTRUCT) };
    if data.dwData != COPY_ID || data.lpData.is_null() || data.cbData == 0 {
        return None;
    }
    // SAFETY: lpData points at cbData readable bytes for the same duration.
    let bytes =
        unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
    decode(bytes)
}
/// The running instance's app window. A PowerKit that is still starting has
/// the singleton but no window yet, so this waits briefly for it.
fn find_main() -> HWND {
    let class = wide("PowerKit.Window");
    for _ in 0..30 {
        // SAFETY: the class name is a live NUL-terminated buffer.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), null()) };
        if !hwnd.is_null() {
            return hwnd;
        }
        thread::sleep(Duration::from_millis(50));
    }
    null_mut()
}
/// A named list always belongs to the caller. Explorer instead supplies `-`
/// and a file opened delete-on-close, inherited as the child's standard input.
/// No path from a command line is ever used for cleanup.
pub fn read_path_list(path: &Path, limit: usize) -> io::Result<Vec<PathBuf>> {
    let file = if path == Path::new("-") {
        let input = io::stdin();
        // SAFETY: borrow the process's standard input during startup. Never
        // transfer its handle on to a child of the long-lived PowerKit process.
        if unsafe { SetHandleInformation(input.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        File::from(input.as_handle().try_clone_to_owned()?)
    } else {
        File::open(path)?
    };
    if !file.metadata()?.is_file() {
        return Err(Fault::InvalidFileList.into());
    }
    decode_path_list(file, limit)
}

/// Bounded UTF-16LE with a BOM and one path per line.
fn decode_path_list(reader: impl Read, limit: usize) -> io::Result<Vec<PathBuf>> {
    let cap = limit.saturating_mul(1_024).max(1_048_576);
    let mut bytes = Vec::new();
    reader
        .take(cap.saturating_add(1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > cap || !bytes.starts_with(&[0xFF, 0xFE]) || !bytes.len().is_multiple_of(2) {
        return Err(Fault::InvalidFileList.into());
    }
    let (chunks, _) = bytes[2..].as_chunks::<2>();
    let units: Vec<u16> = chunks
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect();
    let mut files = Vec::new();
    for line in units
        .split(|unit| *unit == u16::from(b'\n') || *unit == u16::from(b'\r'))
        .filter(|line| !line.is_empty())
        .take(limit)
    {
        if line.contains(&0) || line.len() > 32_767 {
            return Err(Fault::InvalidFileList.into());
        }
        files.push(PathBuf::from(OsString::from_wide(line)));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_or_refused_delivery_is_not_an_acknowledgement() {
        let request = Request::AlwaysOn(always_on::Request::Off);
        let error = forward_to(null_mut(), &request).unwrap_err();
        assert_eq!(
            error.get_ref().and_then(|e| e.downcast_ref::<Fault>()),
            Some(&Fault::NoRunningInstance)
        );
        assert_eq!(delivery_result(1), Ok(()));
        assert_eq!(delivery_result(0), Err(Fault::ForwardFailed));
        assert_eq!(delivery_result(DISABLED), Err(Fault::AlwaysOnDisabled));
        assert_eq!(delivery_result(2), Err(Fault::ForwardFailed));
    }

    #[test]
    fn every_request_survives_the_wire() {
        for request in [
            Request::Open,
            Request::AlwaysOn(always_on::Request::Off),
            Request::AlwaysOn(always_on::Request::Indefinite),
            Request::AlwaysOn(always_on::Request::Minutes(45)),
            Request::AlwaysOn(always_on::Request::Process(4242)),
            Request::AlwaysOn(always_on::Request::Until(always_on::LocalExpiry {
                year: 2028,
                month: 2,
                day: 29,
                minute_of_day: 1439,
            })),
            Request::AlwaysOn(always_on::Request::Until(always_on::LocalExpiry {
                year: 0,
                month: 0,
                day: 0,
                minute_of_day: 0,
            })),
            Request::Rename(vec![
                PathBuf::from(r"C:\medya\şömine.mov"),
                PathBuf::from(r"D:\x"),
            ]),
        ] {
            assert_eq!(decode(&encode(&request)), Some(request));
        }
    }

    #[test]
    fn parent_belongs_to_the_launcher_and_cannot_be_resolved_by_the_receiver() {
        let unresolved = Request::AlwaysOn(always_on::Request::Parent);
        assert_eq!(decode(&encode(&unresolved)), None);
        // Native test: the test runner launched this process and waits for it.
        let request = resolve_launch(unresolved).unwrap();
        assert!(
            matches!(request, Request::AlwaysOn(always_on::Request::Process(pid))
            if pid != 0 && pid != std::process::id())
        );
        assert_eq!(decode(&encode(&request)), Some(request));
    }

    #[test]
    fn a_handoff_that_misses_the_requested_minute_cannot_roll_to_tomorrow() {
        let before = clock::local_stamp_utc("2026-06-15 12:29").unwrap();
        let after = clock::local_stamp_utc("2026-06-15 12:31").unwrap();
        let time = always_on::LocalExpiry {
            year: 0,
            month: 0,
            day: 0,
            minute_of_day: 750,
        };
        let dated = dated_expiry(time, before).unwrap();
        assert_eq!((dated.year, dated.month, dated.day), (2026, 6, 15));
        assert_eq!(clock::expiry_utc(dated, after), None);
        assert_eq!(dated_expiry(dated, after), None);
        assert_eq!(dated_expiry(time, after).unwrap().day, 16);
    }

    #[test]
    fn always_on_requests_survive_the_window_message() {
        for request in [
            always_on::Request::Off,
            always_on::Request::Indefinite,
            always_on::Request::Minutes(45),
            always_on::Request::Process(7),
        ] {
            let (kind, value) = always_on_message(request);
            assert_eq!(always_on_from_message(kind, value), Some(request));
        }
        assert_eq!(always_on_from_message(2, 0), None);
        assert_eq!(always_on_from_message(3, -1), None);
        assert_eq!(always_on_from_message(UNTIL, -1), None);
        assert_eq!(always_on_from_message(UNTIL, 2026), None);
        assert_eq!(always_on_from_message(UNTIL, 1440 << 48), None);
        assert_eq!(always_on_from_message(9, 1), None);
    }

    #[test]
    fn malformed_payloads_are_not_requests() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[9]), None);
        // Open carries nothing.
        assert_eq!(decode(&[OPEN, 1]), None);
        // AlwaysOn needs its kind and four value bytes, and a valid pair.
        assert_eq!(decode(&[AWAKE]), None);
        assert_eq!(decode(&[AWAKE, 2, 5, 0]), None);
        assert_eq!(decode(&[AWAKE, 2, 0, 0, 0, 0]), None);
        assert_eq!(decode(&[AWAKE, 7, 1, 0, 0, 0]), None);
        assert_eq!(decode(&[AWAKE, UNTIL as u8, 0, 0, 0, 0]), None);
        assert_eq!(decode(&[AWAKE, 2, 1, 0, 0, 0, 0, 0, 0, 0]), None);
        // Half a UTF-16 unit.
        assert_eq!(decode(&[RENAME, b'a']), None);
        // A retired command must never become a rename request.
        assert_eq!(decode(&[2, b'a', 0, 0, 0]), None);
    }

    #[test]
    fn a_caller_owned_list_is_read_as_utf16_and_never_deleted() {
        use std::io::Write;
        let path =
            std::env::temp_dir().join(format!("powerkit-list-test-{}.txt", std::process::id()));
        let mut bytes = vec![0xFF, 0xFE];
        for line in [
            "C:\\photos\\a.jpg",
            "",
            "C:\\photos\\b.png",
            "C:\\c d\\e.mov",
        ] {
            for unit in line.encode_utf16().chain(Some(u16::from(b'\n'))) {
                bytes.extend(unit.to_le_bytes());
            }
        }
        File::create_new(&path).unwrap().write_all(&bytes).unwrap();
        assert_eq!(
            read_path_list(&path, 2).unwrap(),
            [
                PathBuf::from(r"C:\photos\a.jpg"),
                PathBuf::from(r"C:\photos\b.png")
            ]
        );
        assert_eq!(read_path_list(&path, 10).unwrap().len(), 3);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::write(&path, b"not a list").unwrap();
        assert!(read_path_list(&path, 10).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"not a list");
        std::fs::remove_file(path).unwrap();
        assert!(read_path_list(Path::new("missing-powerkit-list.txt"), 10).is_err());
    }

    #[test]
    fn malformed_or_oversized_lists_stop_before_unbounded_reads() {
        for bytes in [&[0xff, 0xfe, 1][..], &[0xff, 0xfe, 0, 0]] {
            assert!(decode_path_list(bytes, 5).is_err());
        }
        let mut bytes = io::repeat(0).take(2_000_000);
        assert!(decode_path_list(&mut bytes, 5).is_err());
        assert_eq!(bytes.limit(), 2_000_000 - 1_048_577);
    }
}
