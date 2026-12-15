//! Isolated native message-loop acceptance checks; never accesses user settings.
use super::command::{CUSTOM, DISPLAY, EXTEND, FOREVER, OFF};
use super::*;
use powerkit_core::always_on::{IntervalOrigin, MINUTE_MS};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

fn flags() -> u32 {
    // SAFETY: re-asserting the flags returns the previous ones for this thread.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) }
}

pub(super) fn run(hwnd: HWND) -> io::Result<()> {
    // SAFETY: hwnd is our live isolated window, invoked only on its owning UI thread.
    // Exercise real command handlers and resume reconciliation without user preferences.
    unsafe {
        SendMessageW(hwnd, WM_COMMAND, FOREVER, 0);
        if awake::session() != Session::Indefinite {
            return Err(io::Error::other("Süresiz komutu başarısız"));
        }
        awake::set_display(hwnd, true)?;
        let required = ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
        if flags() & required != required {
            return Err(io::Error::other("Güç bayrakları eksik"));
        }
        SendMessageW(hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK as usize, 0);
        // Read the previous flags while reasserting just the desired system request.
        if SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) & required
            != ES_SYSTEM_REQUIRED
        {
            return Err(io::Error::other("Kilit ekranında güç bayrakları hatalı"));
        }
        SendMessageW(hwnd, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize, 0);
        if flags() & required != required {
            return Err(io::Error::other(
                "Kilit açılınca ekran tercihi geri yüklenmedi",
            ));
        }
        awake::set_display(hwnd, false)?;
        SendMessageW(hwnd, WM_COMMAND, CUSTOM, 0);
        let Session::Interval {
            origin: IntervalOrigin::Custom,
            end,
            ..
        } = awake::session()
        else {
            return Err(io::Error::other("Özel süre komutu başarısız"));
        };
        // Toggling the display keeps the running deadline and asserts the display flag.
        SendMessageW(hwnd, WM_COMMAND, DISPLAY, 0);
        if awake::session().deadline() != Some(end) || !with_state(|s| s.app.prefs.display) {
            return Err(io::Error::other("Ekran tercihi süreli oturumu değiştirdi"));
        }
        if flags() & required != required {
            return Err(io::Error::other("Ekran bayrağı süreli oturumda eksik"));
        }
        SendMessageW(hwnd, WM_COMMAND, DISPLAY, 0);
        if with_state(|s| s.app.prefs.display) || flags() & ES_DISPLAY_REQUIRED != 0 {
            return Err(io::Error::other("Ekran tercihi kapatılamadı"));
        }
        SendMessageW(hwnd, WM_COMMAND, EXTEND, 0);
        if awake::session().deadline() != Some(end + 30 * powerkit_core::always_on::MINUTE_MS) {
            return Err(io::Error::other("Uzatma komutu başarısız"));
        }
        SendMessageW(hwnd, WM_COMMAND, OFF, 0);
        if awake::session() != Session::Off {
            return Err(io::Error::other("Durdurma komutu başarısız"));
        }
        top::smoke(hwnd)?;
        let now = GetTickCount64();
        awake::start(
            hwnd,
            Session::Interval {
                end: now.saturating_sub(1),
                minutes: 0,
                origin: IntervalOrigin::Preset,
            },
        )?;
        SendMessageW(hwnd, WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, 0);
        if awake::session() != Session::Off {
            return Err(io::Error::other("Uyku dönüşü süresi geçmiş oturum durmadı"));
        }
        // A clock change ends an expiry whose wall-clock target already passed.
        let utc = clock::now_utc();
        awake::start(
            hwnd,
            Session::Expiry {
                end: now.saturating_add(3_600_000),
                target: powerkit_core::primitives::UtcTicks(utc.0 - 1),
            },
        )?;
        SendMessageW(hwnd, WM_TIMECHANGE, 0, 0);
        if awake::session() != Session::Off {
            return Err(io::Error::other(
                "Saat değişikliği geçmiş bitişi durdurmadı",
            ));
        }
        // Binding to this process is refused; a running session is left alone.
        if awake::bind(hwnd, std::process::id()).is_ok() || awake::session() != Session::Off {
            return Err(io::Error::other("PowerKit kendi sürecine bağlandı"));
        }
        // A command-line request arriving at the running instance starts a session.
        let (kind, value) = instance::always_on_message(Request::Minutes(5));
        SendMessageW(hwnd, instance::ALWAYS_ON, kind, value);
        if !matches!(awake::session(), Session::Interval { minutes: 5, .. }) {
            return Err(io::Error::other("Komut satırı isteği uygulanmadı"));
        }
        for _ in 0..2 {
            on_intent(hwnd, Intent::Shortcut(Slot::AlwaysOn));
        }
        if !matches!(
            awake::session(),
            Session::Interval {
                minutes: 5,
                origin: IntervalOrigin::CommandLine,
                ..
            }
        ) {
            return Err(io::Error::other("Kısayol komut satırı süresini değiştirdi"));
        }
        with_state_mut(|s| {
            s.balloons
                .push("PowerKit", "test", Balloon::AlwaysOnEnding(0));
            let _ = s.balloons.begin();
        });
        apply_request(hwnd, Request::Minutes(90))?;
        let before = awake::session();
        SendMessageW(hwnd, CALLBACK, 1, NIN_BALLOONUSERCLICK as isize);
        if awake::session() != before {
            return Err(io::Error::other("Eski bildirim yeni oturumu uzattı"));
        }
        on_intent(hwnd, Intent::AlwaysOnExtend(15));
        if awake::session().deadline() != before.deadline().map(|end| end + 15 * MINUTE_MS) {
            return Err(io::Error::other("Hızlı uzatma uygulanmadı"));
        }
        // Smoke runs use the in-memory settings store and no global shortcuts.
        on_intent(hwnd, Intent::AlwaysOnPreset(0, 45));
        on_intent(hwnd, Intent::AlwaysOnExtendMinutes(10));
        SendMessageW(hwnd, WM_COMMAND, command::PRESET_ONE, 0);
        let preset = awake::session();
        SendMessageW(hwnd, WM_COMMAND, EXTEND, 0);
        if !matches!(
            preset,
            Session::Interval {
                minutes: 45,
                origin: IntervalOrigin::Preset,
                ..
            }
        ) || awake::session().deadline() != preset.deadline().map(|end| end + 10 * MINUTE_MS)
        {
            return Err(io::Error::other(
                "Hazır süre veya uzatma tercihi uygulanmadı",
            ));
        }
        on_intent(hwnd, Intent::Command(Command::ToggleModuleAlwaysOn));
        let handoff = instance::Request::AlwaysOn(Request::Indefinite);
        if apply_request(hwnd, Request::Indefinite).is_ok()
            || instance::forward_to(hwnd, &handoff).is_ok()
            || awake::session() != Session::Off
        {
            return Err(io::Error::other(
                "Kapalı AlwaysOn komut satırı isteğini kabul etti",
            ));
        }
        apply_request(hwnd, Request::Off)?;
        on_intent(hwnd, Intent::Command(Command::ToggleModuleAlwaysOn));
        SendMessageW(hwnd, WM_COMMAND, OFF, 0);
        // There is deliberately no shell icon for this test HWND. A failed update must
        // clear the tray flag, so X cannot hide an inaccessible window.
        with_state_mut(|s| s.tray_available = true);
        update_view(hwnd, true);
        if with_state(|s| s.tray_available) {
            return Err(io::Error::other("Eksik bildirim simgesi algılanmadı"));
        }
        // A simulated Explorer restart must leave the power session unchanged.
        let taskbar = with_state(|s| s.taskbar_message);
        if taskbar == 0 {
            return Err(io::Error::other("TaskbarCreated kaydı başarısız"));
        }
        SendMessageW(hwnd, taskbar, 0, 0);
        if awake::session() != Session::Off {
            return Err(io::Error::other(
                "Explorer bildirimi güç durumunu değiştirdi",
            ));
        }
        awake::start(
            hwnd,
            Session::Interval {
                end: GetTickCount64().saturating_add(1000),
                minutes: 0,
                origin: IntervalOrigin::Preset,
            },
        )?;
    }
    Ok(())
}
