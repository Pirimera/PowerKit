//! AlwaysOn adapter: gives the `powerkit_app` controller its Windows ports
//! (the thread's power request, a window timer, process handles, the clocks)
//! and carries out what the controller decides.
//! Everything here runs on the app window's UI thread; the power request is
//! made and released there and nowhere else.
use super::{clock, foreground, power};
use powerkit_app::controller::always_on::{Controller, Error, Notice, Refresh, Update};
use powerkit_app::ports::{Clock, KeepAwake, PowerStatus, Processes, WakeTimer, WatchedProcess};
use powerkit_app::view::AlwaysOnView;
use powerkit_core::always_on::{LocalExpiry, Mode, PowerSource, Request, Session};
use powerkit_core::primitives::UtcTicks;
use powerkit_core::settings::Preferences;
use std::{cell::RefCell, io};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0},
    System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK,
        WTS_SESSIONSTATE_UNLOCK, WTSDisconnected, WTSFreeMemory, WTSINFOEXW,
        WTSQuerySessionInformationW, WTSSessionInfoEx,
    },
    System::{SystemInformation::GetTickCount64, Threading::*},
    UI::WindowsAndMessaging::{GetWindowThreadProcessId, KillTimer, SetTimer},
};

pub const TIMER: usize = 1;

/// A process handle kept open so its exit can be observed without a pid race.
struct Watched {
    handle: HANDLE,
    name: String,
}
impl Watched {
    fn open(pid: u32) -> Option<Self> {
        // SAFETY: plain query; a null result means no access or no such process.
        let handle = unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return None;
        }
        let watched = Self {
            handle,
            name: image_name(handle).unwrap_or_else(|| format!("PID {pid}")),
        };
        (!watched.exited()).then_some(watched)
    }
    fn exited(&self) -> bool {
        // SAFETY: handle is owned by self and opened with SYNCHRONIZE.
        unsafe { WaitForSingleObject(self.handle, 0) == WAIT_OBJECT_0 }
    }
}
impl WatchedProcess for Watched {
    fn exited(&self) -> bool {
        Watched::exited(self)
    }
    fn name(&self) -> &str {
        &self.name
    }
}
impl Drop for Watched {
    fn drop(&mut self) {
        // SAFETY: self owns the handle returned by OpenProcess.
        unsafe { CloseHandle(self.handle) };
    }
}
fn image_name(process: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buffer and length describe the same live local array.
    let ok = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    std::path::Path::new(&path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
}

/// The controller's ports on the app window's thread. `HWND` keeps it `!Send`,
/// so the power request cannot be touched from another thread.
struct Host {
    hwnd: HWND,
}
impl Clock for Host {
    fn uptime_ms(&self) -> u64 {
        uptime_ms()
    }
    fn now_utc(&self) -> UtcTicks {
        clock::now_utc()
    }
    fn local_expiry(&self, target: UtcTicks) -> Option<LocalExpiry> {
        clock::local_expiry(target)
    }
    fn expiry_utc(&self, local: LocalExpiry) -> Option<UtcTicks> {
        clock::expiry_utc(local, clock::now_utc())
    }
}
impl KeepAwake for Host {
    fn keep_awake(&mut self, mode: Mode, display: bool) -> io::Result<()> {
        power::power(mode, display)
    }
}
impl PowerStatus for Host {
    fn power_source(&self) -> PowerSource {
        power::source()
    }
}
impl Processes for Host {
    fn current_pid(&self) -> u32 {
        std::process::id()
    }
    fn watch(&mut self, pid: u32) -> Option<Box<dyn WatchedProcess>> {
        Watched::open(pid).map(|watched| Box::new(watched) as Box<dyn WatchedProcess>)
    }
}
impl WakeTimer for Host {
    fn wake_after(&mut self, delay_ms: Option<u64>) -> io::Result<()> {
        match delay_ms {
            Some(delay) => {
                let delay = u32::try_from(delay).unwrap_or(u32::MAX);
                // SAFETY: hwnd is the live app window; re-setting an id replaces its period.
                if unsafe { SetTimer(self.hwnd, TIMER, delay, None) } == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            // SAFETY: killing a timer that is not set is harmless.
            None => unsafe {
                KillTimer(self.hwnd, TIMER);
            },
        }
        Ok(())
    }
}

#[derive(Default)]
struct Awake {
    controller: Controller,
}
thread_local! {
    static AWAKE: RefCell<Awake> = RefCell::new(Awake::default());
}
fn with<R>(f: impl FnOnce(&mut Awake) -> R) -> R {
    AWAKE.with(|awake| f(&mut awake.borrow_mut()))
}
fn strings() -> &'static powerkit_core::locale::Strings {
    super::ui_strings()
}
pub fn uptime_ms() -> u64 {
    // SAFETY: reads the tick count, which includes time spent asleep.
    unsafe { GetTickCount64() }
}

/// Runs one controller call, then refreshes the view and shows notices. The
/// view reads this module's state, so that happens after the borrow ends.
fn drive(
    hwnd: HWND,
    call: impl FnOnce(&mut Controller, &mut Host) -> Result<Update, Error>,
) -> io::Result<()> {
    let update = with(|a| call(&mut a.controller, &mut Host { hwnd })).map_err(worded)?;
    carry_out(hwnd, update);
    Ok(())
}
fn carry_out(hwnd: HWND, update: Update) {
    match update.refresh {
        Refresh::None => {}
        Refresh::IfChanged => super::update_view(hwnd, false),
        Refresh::Forced => super::update_view(hwnd, true),
    }
    for notice in update.notices {
        let (body, kind) = match notice {
            Notice::Ending(token) => {
                let (lead, extension) =
                    with(|a| (a.controller.warn_minutes(), a.controller.extend_minutes()));
                (
                    strings().warn_message(lead, extension),
                    super::Balloon::AlwaysOnEnding(token),
                )
            }
            Notice::BatteryStopped => (strings().battery_stopped.to_owned(), super::Balloon::Info),
        };
        super::tray_balloon(hwnd, "PowerKit", &body, kind);
    }
}
/// The controller's refusal in the user's language; OS errors keep their text.
fn worded(error: Error) -> io::Error {
    let t = strings();
    match error {
        Error::Power => io::Error::other(t.err_power),
        Error::BatteryBlocked => io::Error::other(t.battery_blocked),
        Error::NoProcess => io::Error::other(t.bind_none),
        Error::ProcessUnavailable => io::Error::other(t.bind_failed),
        Error::Timer(error) => error,
        Error::InvalidExpiry => io::Error::other(t.expiry_past),
        Error::Rollback(_) => super::fault::Fault::AlwaysOnRollback.into(),
    }
}

pub fn session() -> Session {
    with(|a| a.controller.session())
}
pub fn view(prefs: &Preferences, tray_available: bool) -> AlwaysOnView {
    let now = uptime_ms();
    let utc = clock::now_utc();
    let source = power::source();
    with(|a| {
        let c = &a.controller;
        let session = c.session();
        let end_time = session.deadline().map(|end| {
            let target = match session {
                Session::Expiry { target, .. } => target,
                _ => utc.plus_ms(end.saturating_sub(now)),
            };
            clock::label(target, utc)
        });
        AlwaysOnView {
            session,
            remaining_minutes: session.remaining_minutes(now),
            end_time,
            bound_app: c.bound_app().map(str::to_owned),
            source,
            locked: c.locked(),
            display_active: c.display_active(),
            stop_reason: c.stop_reason(),
            presets: prefs.always_on_presets,
            warn_minutes: prefs.always_on_warn_minutes,
            extend_minutes: prefs.always_on_extend_minutes,
            notifications_available: tray_available && prefs.show_tray,
        }
    })
}

/// Hands the preferences to the controller.
pub fn apply_prefs(hwnd: HWND, prefs: &Preferences) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.configure(host, prefs))
}
/// Releases the power request, timer and process handle.
pub fn shutdown(hwnd: HWND) -> io::Result<()> {
    with(|a| a.controller.shutdown(&mut Host { hwnd })).map_err(worded)
}

/// Starts a session the user asked for.
pub fn start(hwnd: HWND, session: Session) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.start(host, session))
}
/// Re-applies the current session with a different display preference.
pub fn set_display(hwnd: HWND, display: bool) -> io::Result<()> {
    drive(hwnd, |controller, host| {
        controller.set_display(host, display)
    })
}
/// Ends a passed deadline and re-projects expiry targets after resume or a clock change.
pub fn reconcile(hwnd: HWND) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.reconcile(host))
}
pub fn toggle(hwnd: HWND) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.toggle(host))
}
pub fn extend(hwnd: HWND, minutes: u32) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.extend_by(host, minutes))
}
pub fn extend_notice(hwnd: HWND, token: u64) -> io::Result<()> {
    drive(hwnd, |controller, host| {
        controller.extend_notice(host, token)
    })
}
pub fn current_notice(token: u64) -> bool {
    with(|a| {
        let session = a.controller.session();
        a.controller.generation() == token
            && session.deadline().is_some_and(|end| end > uptime_ms())
    })
}
/// Binds to the process that owns the last eligible foreground window.
pub fn bind_last(hwnd: HWND) -> io::Result<()> {
    let target = foreground::remembered(hwnd);
    let mut pid = 0;
    if !target.is_null() {
        // SAFETY: target is a live top-level window; pid is a live local.
        unsafe { GetWindowThreadProcessId(target, &mut pid) };
    }
    if pid == 0 {
        return Err(io::Error::other(strings().bind_none));
    }
    bind(hwnd, pid)
}
pub fn bind(hwnd: HWND, pid: u32) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.bind(host, pid))
}
pub fn request(hwnd: HWND, request: Request) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.request(host, request))
}
/// The session timer fired.
pub fn on_timer(hwnd: HWND) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.on_wake(host))
}
/// Stops an active session when the battery policy no longer allows it.
pub fn enforce_policy(hwnd: HWND) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.enforce_policy(host))
}
pub fn resume(hwnd: HWND) -> io::Result<()> {
    power::close_named();
    sync_lock(hwnd)?;
    reconcile(hwnd)
}

/// WTS notifications describe transitions only. Read the current state on a
/// locked launch, reconnect and resume. A failed query preserves the last state.
pub fn sync_lock(hwnd: HWND) -> io::Result<()> {
    if let Some(locked) = session_locked() {
        set_locked(hwnd, locked)?;
    }
    Ok(())
}
pub fn set_locked(hwnd: HWND, locked: bool) -> io::Result<()> {
    drive(hwnd, |controller, host| controller.set_locked(host, locked))
}
fn session_locked() -> Option<bool> {
    let mut buffer = std::ptr::null_mut();
    let mut bytes = 0;
    // SAFETY: the synchronous WTS query fills two live locals. On success
    // the returned buffer belongs to this caller until WTSFreeMemory below.
    if unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
    } == 0
        || buffer.is_null()
    {
        return None;
    }
    let locked = if bytes as usize >= std::mem::size_of::<WTSINFOEXW>() {
        // SAFETY: the byte count covers WTSINFOEXW. Only read the level-1
        // union member after verifying its tag, on this UI thread.
        let info = unsafe { buffer.cast::<WTSINFOEXW>().read_unaligned() };
        (info.Level == 1)
            .then(|| {
                // SAFETY: the level check above selects this member.
                let state = unsafe { info.Data.WTSInfoExLevel1 };
                match state.SessionFlags as u32 {
                    _ if state.SessionState == WTSDisconnected => Some(true),
                    WTS_SESSIONSTATE_LOCK => Some(true),
                    WTS_SESSIONSTATE_UNLOCK => Some(false),
                    _ => None,
                }
            })
            .flatten()
    } else {
        None
    };
    // SAFETY: free the one WTS allocation after copying the fields, on its caller thread.
    unsafe { WTSFreeMemory(buffer.cast()) };
    locked
}
