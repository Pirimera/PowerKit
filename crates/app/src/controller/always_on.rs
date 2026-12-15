//! AlwaysOn controller: owns the running session and decides when the system
//! is kept awake, when a session ends and what the user is told.
//!
//! The controller never persists a session and has no way to: a launch always
//! starts with [`Session::Off`]. It holds the keep-awake request only through
//! [`KeepAwake`], and every path that ends a session, including a failed
//! start, goes through [`Controller::apply`] or [`Controller::shutdown`].
//! Failed releases are reported to the owner of the request.
use crate::ports::{Clock, KeepAwake, PowerStatus, Processes, WakeTimer, WatchedProcess};
use powerkit_core::always_on::{
    BatteryPolicy, Choice, IntervalOrigin, LocalExpiry, MINUTE_MS, Request, Session,
};
use powerkit_core::settings::Preferences;
use std::{fmt, io};

/// The services AlwaysOn needs. Any type with these ports is a host.
pub trait Host: Clock + KeepAwake + PowerStatus + Processes + WakeTimer {}
impl<T: Clock + KeepAwake + PowerStatus + Processes + WakeTimer> Host for T {}

/// Why a request was refused. The platform words these for the user.
#[derive(Debug)]
pub enum Error {
    /// The keep-awake request could not be changed.
    Power,
    /// The battery policy does not allow a session right now.
    BatteryBlocked,
    /// There is no other process to bind to.
    NoProcess,
    /// The process could not be opened or has already exited.
    ProcessUnavailable,
    /// There is no matching future instant for a requested local expiry.
    InvalidExpiry,
    /// The wake-up for the session could not be scheduled.
    Timer(io::Error),
    /// A timer failed and the previous power request could not be restored.
    Rollback(io::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Power => f.write_str("the keep-awake request could not be changed"),
            Self::BatteryBlocked => f.write_str("the battery policy blocks keep-awake"),
            Self::NoProcess => f.write_str("there is no other process to bind to"),
            Self::ProcessUnavailable => f.write_str("the process could not be watched"),
            Self::InvalidExpiry => f.write_str("the requested expiry is invalid or has passed"),
            Self::Timer(error) => write!(f, "the session wake-up could not be set: {error}"),
            Self::Rollback(error) => {
                write!(f, "failed to restore power after a timer error: {error}")
            }
        }
    }
}
impl std::error::Error for Error {}

/// Something to tell the user outside the settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// The session ends within the notice lead. The token identifies this deadline.
    Ending(u64),
    /// The battery policy stopped a running session.
    BatteryStopped,
}

/// How much of the UI a change touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refresh {
    #[default]
    None,
    /// Only what depends on the time left, such as a countdown.
    IfChanged,
    /// The session itself changed.
    Forced,
}

/// What the caller must carry out after a controller call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub refresh: Refresh,
    pub notices: Vec<Notice>,
}
impl Update {
    fn forced() -> Self {
        Self {
            refresh: Refresh::Forced,
            notices: Vec::new(),
        }
    }
}

/// The most recent automatic stop, cleared by the next successful manual command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Battery,
    ProcessExited,
    Expired,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Warning {
    Pending,
    /// A new deadline is already within the warning window.
    Suppressed,
    Sent,
}

#[derive(Clone, Copy)]
enum Check {
    Timer,
    PowerSource,
    Extend {
        minutes: u32,
        from_notice: bool,
    },
    /// Lock, unlock, resume or clock change.
    Reassert {
        locked: bool,
    },
}

pub struct Controller {
    session: Session,
    /// The choice the toggle shortcut starts again; kept in memory only.
    last_start: Choice,
    display: bool,
    locked: bool,
    /// Keep the selected calendar time across changes of the active time zone.
    local_target: Option<LocalExpiry>,
    interval_minutes: u32,
    warn: bool,
    warn_minutes: u32,
    extend_minutes: u32,
    policy: BatteryPolicy,
    warning: Warning,
    /// Bumped for every new session and extension, including equal deadlines.
    generation: u64,
    process: Option<Box<dyn WatchedProcess>>,
    stop_reason: Option<StopReason>,
}
impl Default for Controller {
    fn default() -> Self {
        let prefs = Preferences::default();
        Self {
            session: Session::Off,
            last_start: Choice::Indefinite,
            display: prefs.display,
            locked: false,
            local_target: None,
            interval_minutes: prefs.interval_minutes,
            warn: prefs.always_on_warn,
            warn_minutes: prefs.always_on_warn_minutes,
            extend_minutes: prefs.always_on_extend_minutes,
            policy: prefs.always_on_battery,
            warning: Warning::Suppressed,
            generation: 0,
            process: None,
            stop_reason: None,
        }
    }
}
impl Controller {
    pub fn session(&self) -> Session {
        self.session
    }
    pub fn stop_reason(&self) -> Option<StopReason> {
        self.stop_reason
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn warn_minutes(&self) -> u32 {
        self.warn_minutes
    }
    pub fn extend_minutes(&self) -> u32 {
        self.extend_minutes
    }
    pub fn locked(&self) -> bool {
        self.locked
    }
    pub fn display_active(&self) -> bool {
        self.session.active() && self.display && !self.locked
    }
    /// Name of the process a process-bound session follows.
    pub fn bound_app(&self) -> Option<&str> {
        self.process.as_deref().map(WatchedProcess::name)
    }

    /// Takes the user's preferences and stops a session they no longer allow.
    pub fn configure(
        &mut self,
        host: &mut impl Host,
        prefs: &Preferences,
    ) -> Result<Update, Error> {
        let display_changed = self.display != prefs.display;
        if display_changed {
            self.set_display(host, prefs.display)?;
        }
        self.interval_minutes = prefs.interval_minutes;
        let lead_changed = self.warn_minutes != prefs.always_on_warn_minutes;
        let notice_changed = self.warn != prefs.always_on_warn
            || lead_changed
            || self.extend_minutes != prefs.always_on_extend_minutes;
        if notice_changed {
            // An old notification may promise a different extension.
            self.generation = self.generation.wrapping_add(1);
        }
        self.warn = prefs.always_on_warn;
        self.warn_minutes = prefs.always_on_warn_minutes;
        self.extend_minutes = prefs.always_on_extend_minutes;
        if lead_changed && self.warning == Warning::Suppressed {
            self.arm_warning(host);
        }
        let policy_changed = self.policy != prefs.always_on_battery;
        self.policy = prefs.always_on_battery;
        if policy_changed || notice_changed {
            self.enforce_policy(host)
        } else if display_changed {
            Ok(Update::forced())
        } else {
            Ok(Update::default())
        }
    }

    /// Starts a session the user asked for: checks the battery policy and
    /// remembers a restartable choice for the toggle shortcut.
    pub fn start(&mut self, host: &mut impl Host, session: Session) -> Result<Update, Error> {
        if let Session::Process { pid } = session {
            return self.bind(host, pid);
        }
        if session.active() && !self.allowed(host) {
            return Err(Error::BatteryBlocked);
        }
        let update = self.apply(host, session)?;
        self.new_deadline(host);
        let choice = Choice::of(session);
        if matches!(
            choice,
            Choice::Indefinite
                | Choice::Preset(_)
                | Choice::CustomInterval
                | Choice::CommandLine(_)
        ) {
            self.last_start = choice;
        }
        Ok(update)
    }

    fn new_deadline(&mut self, host: &impl Host) {
        self.local_target = match self.session {
            Session::Expiry { target, .. } => host.local_expiry(target),
            _ => None,
        };
        self.generation = self.generation.wrapping_add(1);
        self.arm_warning(host);
    }

    fn arm_warning(&mut self, host: &impl Host) {
        self.warning =
            if self.session.remaining_minutes(host.uptime_ms()) > u64::from(self.warn_minutes) {
                Warning::Pending
            } else {
                Warning::Suppressed
            };
    }

    /// Re-applies the current session with a different display preference.
    pub fn set_display(&mut self, host: &mut impl Host, display: bool) -> Result<Update, Error> {
        // A display-only edit cannot change the deadline or fail on a timer reset.
        if self.session.active() && !self.locked {
            host.keep_awake(self.session.mode(), display)
                .map_err(|_| Error::Power)?;
        }
        self.display = display;
        Ok(Update::forced())
    }

    /// The display preference survives lock. Only restore it on unlock if
    /// the session still qualifies, even when a timer message is waiting.
    pub fn set_locked(&mut self, host: &mut impl Host, locked: bool) -> Result<Update, Error> {
        if self.locked == locked {
            return Ok(Update::default());
        }
        let update = self.evaluate(host, Check::Reassert { locked })?;
        self.locked = locked;
        Ok(update)
    }

    /// Re-checks all stop conditions and the selected wall time after resume or a
    /// clock change. An interval keeps its original monotonic deadline.
    pub fn reconcile(&mut self, host: &mut impl Host) -> Result<Update, Error> {
        self.evaluate(
            host,
            Check::Reassert {
                locked: self.locked,
            },
        )
    }

    /// Stops a running session, or starts the last restartable choice again.
    pub fn toggle(&mut self, host: &mut impl Host) -> Result<Update, Error> {
        if self.session.active() {
            return self.start(host, Session::Off);
        }
        let next = self
            .last_start
            .start(host.uptime_ms(), self.interval_minutes)
            .unwrap_or(Session::Indefinite);
        self.start(host, next)
    }

    /// Pushes the deadline later; a session without one is left alone.
    pub fn extend(&mut self, host: &mut impl Host) -> Result<Update, Error> {
        self.extend_by(host, self.extend_minutes)
    }

    /// The caller must pass the token emitted with the original end notice.
    pub fn extend_notice(&mut self, host: &mut impl Host, token: u64) -> Result<Update, Error> {
        if token != self.generation || self.warning != Warning::Sent || !self.warn {
            return Ok(Update::default());
        }
        self.evaluate(
            host,
            Check::Extend {
                minutes: self.extend_minutes,
                from_notice: true,
            },
        )
    }

    pub fn extend_by(&mut self, host: &mut impl Host, minutes: u32) -> Result<Update, Error> {
        if self.session.deadline().is_none() || minutes == 0 {
            return Ok(Update::default());
        }
        self.evaluate(
            host,
            Check::Extend {
                minutes,
                from_notice: false,
            },
        )
    }

    /// Keeps awake while process `pid` runs. PowerKit never binds to itself.
    pub fn bind(&mut self, host: &mut impl Host, pid: u32) -> Result<Update, Error> {
        if pid == host.current_pid() {
            return Err(Error::NoProcess);
        }
        if !self.allowed(host) {
            return Err(Error::BatteryBlocked);
        }
        let watched = host.watch(pid).ok_or(Error::ProcessUnavailable)?;
        let update = self.apply(host, Session::Process { pid })?;
        self.process = Some(watched);
        self.new_deadline(host);
        Ok(update)
    }

    /// Applies a command-line request from this or a later instance.
    pub fn request(&mut self, host: &mut impl Host, request: Request) -> Result<Update, Error> {
        match request {
            Request::Off => self.start(host, Session::Off),
            Request::Indefinite => self.start(host, Session::Indefinite),
            Request::Minutes(minutes) => {
                let session =
                    Session::interval(host.uptime_ms(), minutes, IntervalOrigin::CommandLine);
                self.start(host, session)
            }
            Request::Process(pid) => self.bind(host, pid),
            // The launcher must resolve its own parent before forwarding.
            Request::Parent => Err(Error::NoProcess),
            Request::Until(local) => {
                let target = host.expiry_utc(local).ok_or(Error::InvalidExpiry)?;
                let expiry = Session::expiry(host.uptime_ms(), host.now_utc(), target)
                    .ok_or(Error::InvalidExpiry)?;
                self.start(host, expiry)
            }
        }
    }

    /// The scheduled wake-up: ends finished sessions, enforces the battery
    /// policy and fires the end notice once per deadline.
    pub fn on_wake(&mut self, host: &mut impl Host) -> Result<Update, Error> {
        self.evaluate(host, Check::Timer)
    }

    fn live_session(&self, host: &impl Host, retime: bool) -> Result<Session, StopReason> {
        let now = host.uptime_ms();
        let next = if retime || self.session.mode().expired(now) {
            match (self.session, self.local_target) {
                // Keep the UTC instant when the same wall time still maps to
                // it. A repeated fall-back hour can offer two valid instants.
                (Session::Expiry { target, .. }, Some(local))
                    if host.local_expiry(target) != Some(local) =>
                {
                    host.expiry_utc(local)
                        .and_then(|utc| Session::expiry(now, host.now_utc(), utc))
                        .ok_or(StopReason::Expired)?
                }
                _ => self.session.retimed(now, host.now_utc()),
            }
        } else {
            self.session
        };
        if !next.active() {
            return Err(StopReason::Expired);
        }
        if matches!(next, Session::Process { .. })
            && self.process.as_ref().is_none_or(|process| process.exited())
        {
            return Err(StopReason::ProcessExited);
        }
        if !self.allowed(host) {
            return Err(StopReason::Battery);
        }
        Ok(next)
    }

    /// All wake-ups check the same stop conditions before reapplying power.
    /// System and power-source events also refresh an idle settings page.
    fn evaluate(&mut self, host: &mut impl Host, check: Check) -> Result<Update, Error> {
        if !self.session.active() {
            return Ok(match check {
                Check::Timer => Update::default(),
                _ => Update::forced(),
            });
        }
        let previous = self.session;
        let retime = matches!(check, Check::Reassert { .. } | Check::Extend { .. });
        let next = match self.live_session(host, retime) {
            Ok(session) => session,
            Err(reason) => return self.stop(host, reason),
        };
        // A time-zone change can move the calendar minute to a new instant.
        // A notice click may reach us before the system change event, so only
        // extend the UTC target the notice named. Ignore uptime projection drift.
        let target_changed = matches!((previous, next),
            (Session::Expiry { target: old, .. }, Session::Expiry { target, .. }) if target != old);
        if let Check::Extend {
            minutes,
            from_notice,
        } = check
            && !(from_notice && target_changed)
        {
            let update = self.apply(host, next.extended(minutes))?;
            self.new_deadline(host);
            return Ok(update);
        }
        let mut update = if let Check::Reassert { locked } = check {
            self.apply_power(host, next, locked)?
        } else if next != previous {
            self.apply(host, next)?
        } else {
            self.schedule(host, next).map_err(Error::Timer)?;
            Update {
                refresh: match check {
                    Check::Timer => Refresh::IfChanged,
                    _ => Refresh::Forced,
                },
                notices: Vec::new(),
            }
        };
        if target_changed {
            self.generation = self.generation.wrapping_add(1);
            self.warning = Warning::Pending;
        }
        if self.warn
            && self.warning == Warning::Pending
            && self
                .session
                .warning_due(host.uptime_ms(), self.warn_minutes)
        {
            self.warning = Warning::Sent;
            update.notices.push(Notice::Ending(self.generation));
        }
        Ok(update)
    }

    /// The settings page shows the current power source even without a session.
    pub fn enforce_policy(&mut self, host: &mut impl Host) -> Result<Update, Error> {
        self.evaluate(host, Check::PowerSource)
    }

    fn stop(&mut self, host: &mut impl Host, reason: StopReason) -> Result<Update, Error> {
        let mut update = self.apply(host, Session::Off)?;
        self.new_deadline(host);
        self.stop_reason = Some(reason);
        if reason == StopReason::Battery {
            update.notices.push(Notice::BatteryStopped);
        }
        Ok(update)
    }

    /// Ends the session and releases the keep-awake request, the wake-up and
    /// the watched process. The state is cleared even when the release fails.
    pub fn shutdown(&mut self, host: &mut impl Host) -> Result<(), Error> {
        let _ = host.wake_after(None);
        self.session = Session::Off;
        self.process = None;
        self.new_deadline(host);
        host.keep_awake(Session::Off.mode(), false)
            .map_err(|_| Error::Power)
    }

    fn allowed(&self, host: &impl Host) -> bool {
        self.policy.allows(host.power_source())
    }

    /// Commit only after both OS effects succeed. In particular the old process
    /// handle remains live until a replacement timer has actually been armed.
    fn apply(&mut self, host: &mut impl Host, session: Session) -> Result<Update, Error> {
        self.apply_power(host, session, self.locked)
    }

    fn apply_power(
        &mut self,
        host: &mut impl Host,
        session: Session,
        locked: bool,
    ) -> Result<Update, Error> {
        host.keep_awake(session.mode(), self.display && !locked)
            .map_err(|_| Error::Power)?;
        if let Err(error) = self.schedule(host, session) {
            if host
                .keep_awake(self.session.mode(), self.display_active())
                .is_err()
            {
                let _ = self.shutdown(host);
                return Err(Error::Rollback(error));
            }
            return Err(Error::Timer(error));
        }
        self.session = session;
        self.stop_reason = None;
        if !matches!(session, Session::Process { .. }) {
            self.process = None;
        }
        Ok(Update::forced())
    }

    fn schedule(&self, host: &mut impl Host, session: Session) -> io::Result<()> {
        // Percentage notifications are sparse. With a configured floor an
        // indefinite session on battery also needs a backup check.
        let delay = if session == Session::Indefinite
            && self.policy.floor > 0
            && !host.power_source().on_ac
        {
            Some(MINUTE_MS)
        } else {
            session.next_tick_ms(host.uptime_ms())
        };
        host.wake_after(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeHost;
    use powerkit_core::always_on::{EXTEND_MINUTES, MINUTE_MS, Mode, PROCESS_POLL_MS, PowerSource};
    use powerkit_core::primitives::UtcTicks;

    const MINUTE_TICKS: i64 = 600_000_000;

    fn started(host: &mut FakeHost, session: Session) -> Controller {
        let mut controller = Controller::default();
        controller.start(host, session).unwrap();
        controller
    }
    fn on_battery(percent: u8) -> PowerSource {
        PowerSource {
            on_ac: false,
            battery: Some(percent),
        }
    }

    #[test]
    fn a_new_controller_is_off_and_holds_nothing() {
        let controller = Controller::default();
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(controller.bound_app(), None);
    }

    #[test]
    fn starting_and_stopping_moves_the_request_with_the_session() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let update = controller.start(&mut host, Session::Indefinite).unwrap();
        assert_eq!(update, Update::forced());
        assert_eq!(host.awake, (Mode::Indefinite, false));
        assert_eq!(host.wake, None);
        let interval = Session::interval(host.uptime, 30, IntervalOrigin::Preset);
        controller.start(&mut host, interval).unwrap();
        assert_eq!(host.awake.0, Mode::Until(host.uptime + 30 * MINUTE_MS));
        assert_eq!(host.wake, Some(MINUTE_MS));
        controller.start(&mut host, Session::Off).unwrap();
        assert_eq!(host.awake, (Mode::Off, false));
        assert_eq!(host.wake, None);
    }

    #[test]
    fn a_failed_request_leaves_the_session_untouched() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::Indefinite);
        host.fail_keep_awake = true;
        assert!(matches!(
            controller.start(&mut host, Session::Off),
            Err(Error::Power)
        ));
        assert_eq!(controller.session(), Session::Indefinite);
        assert_eq!(host.awake.0, Mode::Indefinite);
    }

    #[test]
    fn a_wake_up_that_cannot_be_set_restores_the_previous_request() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        host.fail_wake = true;
        let interval = Session::interval(host.uptime, 30, IntervalOrigin::Preset);
        assert!(matches!(
            controller.start(&mut host, interval),
            Err(Error::Timer(_))
        ));
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(host.awake.0, Mode::Off);
    }

    #[test]
    fn timer_failure_preserves_the_previous_live_binding_and_display() {
        let mut host = FakeHost::default();
        let exited = host.add_process(42, "editor");
        let mut controller = Controller::default();
        controller.bind(&mut host, 42).unwrap();
        host.fail_wake = true;
        // Toggling just the display does not depend on installing a new timer.
        controller.set_display(&mut host, true).unwrap();
        assert!(matches!(
            controller.request(&mut host, Request::Minutes(30)),
            Err(Error::Timer(_))
        ));
        assert_eq!(controller.bound_app(), Some("editor"));
        assert_eq!(host.awake, (Mode::Indefinite, true));
        assert_eq!(host.wake, Some(PROCESS_POLL_MS));
        host.fail_wake = false;
        controller.on_wake(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Process { pid: 42 });
        exited.set(true);
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.stop_reason(), Some(StopReason::ProcessExited));
        assert_eq!(host.awake, (Mode::Off, false));
    }

    #[test]
    fn failed_power_rollback_triggers_cleanup_and_propagates_the_error() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::Indefinite);
        host.fail_wake = true;
        host.fail_power_after = Some(1);
        assert!(matches!(
            controller.request(&mut host, Request::Minutes(10)),
            Err(Error::Rollback(_))
        ));
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(host.awake, (Mode::Off, false));
        assert_eq!(host.wake, None);
    }

    #[test]
    fn display_preference_reapplies_and_rolls_back_on_failure() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::Indefinite);
        controller.set_display(&mut host, true).unwrap();
        assert_eq!(host.awake, (Mode::Indefinite, true));
        host.fail_keep_awake = true;
        assert!(controller.set_display(&mut host, false).is_err());
        host.fail_keep_awake = false;
        // The rejected preference did not stick.
        controller.start(&mut host, Session::Indefinite).unwrap();
        assert_eq!(host.awake, (Mode::Indefinite, true));
    }

    #[test]
    fn the_deadline_ends_the_session_and_is_never_extended_by_a_wake() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::interval(0, 30, IntervalOrigin::Preset));
        host.uptime = 29 * MINUTE_MS;
        let update = controller.on_wake(&mut host).unwrap();
        assert_eq!(update.refresh, Refresh::IfChanged);
        assert!(controller.session().active());
        host.uptime = 30 * MINUTE_MS;
        let update = controller.on_wake(&mut host).unwrap();
        assert_eq!(update.refresh, Refresh::Forced);
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(host.awake.0, Mode::Off);
        assert_eq!(host.wake, None);
    }

    #[test]
    fn the_end_notice_fires_once_and_not_for_short_sessions() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::interval(0, 30, IntervalOrigin::Preset));
        host.uptime = 25 * MINUTE_MS - 1;
        assert_eq!(controller.on_wake(&mut host).unwrap().notices, []);
        host.uptime += 1;
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(controller.generation())]
        );
        host.uptime += MINUTE_MS;
        assert_eq!(controller.on_wake(&mut host).unwrap().notices, []);
        // Extending moves the deadline out of the lead, so the notice can fire again.
        controller.extend(&mut host).unwrap();
        assert_eq!(controller.on_wake(&mut host).unwrap().notices, []);
        host.uptime = 55 * MINUTE_MS;
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(controller.generation())]
        );
        // A session that starts inside the lead never announces its end.
        let short_session = Session::interval(host.uptime, 3, IntervalOrigin::Custom);
        let mut short = started(&mut host, short_session);
        host.uptime += MINUTE_MS;
        assert_eq!(short.on_wake(&mut host).unwrap().notices, []);
    }

    #[test]
    fn shortening_the_lead_arms_a_suppressed_notice_but_never_repeats_a_sent_one() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let mut prefs = Preferences {
            always_on_warn_minutes: 30,
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        controller.request(&mut host, Request::Minutes(30)).unwrap();
        host.uptime = 10 * MINUTE_MS;
        assert!(controller.on_wake(&mut host).unwrap().notices.is_empty());
        prefs.always_on_warn_minutes = 5;
        assert!(
            controller
                .configure(&mut host, &prefs)
                .unwrap()
                .notices
                .is_empty()
        );
        host.uptime = 25 * MINUTE_MS;
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(controller.generation())]
        );
        prefs.always_on_warn_minutes = 2;
        controller.configure(&mut host, &prefs).unwrap();
        host.uptime = 28 * MINUTE_MS;
        assert!(controller.on_wake(&mut host).unwrap().notices.is_empty());
    }

    #[test]
    fn the_notice_can_be_switched_off() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let prefs = Preferences {
            always_on_warn: false,
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        controller
            .start(&mut host, Session::interval(0, 30, IntervalOrigin::Preset))
            .unwrap();
        host.uptime = 30 * MINUTE_MS - 1;
        assert_eq!(controller.on_wake(&mut host).unwrap().notices, []);
    }

    #[test]
    fn resume_notifies_once_even_if_the_next_timer_would_end_the_session() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::interval(0, 30, IntervalOrigin::Preset));
        host.uptime = 30 * MINUTE_MS - 20_000;
        let token = controller.generation();
        assert_eq!(
            controller.reconcile(&mut host).unwrap().notices,
            [Notice::Ending(token)]
        );
        assert_eq!(host.wake, Some(20_000));
        assert!(controller.reconcile(&mut host).unwrap().notices.is_empty());
        host.uptime += 20_000;
        controller.extend_notice(&mut host, token).unwrap();
        assert_eq!(controller.stop_reason(), Some(StopReason::Expired));
        assert_eq!(host.awake, (Mode::Off, false));
        controller.extend_by(&mut host, 60).unwrap();
        assert_eq!(controller.session(), Session::Off);
    }

    #[test]
    fn stale_click_cannot_extend_a_new_session_or_extend_a_deadline_twice() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let prefs = Preferences {
            always_on_warn_minutes: 8,
            always_on_extend_minutes: 45,
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        controller.request(&mut host, Request::Minutes(30)).unwrap();
        let old = controller.generation();
        host.uptime = 22 * MINUTE_MS;
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(old)]
        );
        controller.request(&mut host, Request::Minutes(90)).unwrap();
        let new = controller.generation();
        host.uptime += 82 * MINUTE_MS;
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(new)]
        );
        let deadline = controller.session().deadline().unwrap();
        controller.extend_notice(&mut host, old).unwrap();
        assert_eq!(controller.session().deadline(), Some(deadline));
        controller.extend_notice(&mut host, new).unwrap();
        controller.extend_notice(&mut host, new).unwrap();
        assert_eq!(
            controller.session().deadline(),
            Some(deadline + 45 * MINUTE_MS)
        );
        controller.extend_by(&mut host, 15).unwrap();
        assert_eq!(
            controller.session().deadline(),
            Some(deadline + 60 * MINUTE_MS)
        );
    }

    #[test]
    fn a_click_before_the_zone_change_event_reprojects_without_extending() {
        let mut host = FakeHost::default();
        let local = LocalExpiry {
            year: 2026,
            month: 1,
            day: 1,
            minute_of_day: 60,
        };
        let first = host.utc.plus_ms(60 * MINUTE_MS);
        let shifted = host.utc.plus_ms(120 * MINUTE_MS);
        host.local_times = vec![(local, first)];
        let expiry = Session::expiry(host.uptime, host.utc, first).unwrap();
        let mut controller = started(&mut host, expiry);
        let old = controller.generation();
        host.uptime = 55 * MINUTE_MS;
        host.utc = host.utc.plus_ms(host.uptime);
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(old)]
        );
        host.local_times = vec![(local, shifted)];
        assert!(
            controller
                .extend_notice(&mut host, old)
                .unwrap()
                .notices
                .is_empty()
        );
        assert_ne!(controller.generation(), old);
        assert_eq!(
            controller.session(),
            Session::Expiry {
                end: 120 * MINUTE_MS,
                target: shifted
            }
        );
        host.uptime += 60 * MINUTE_MS;
        host.utc = host.utc.plus_ms(60 * MINUTE_MS);
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::Ending(controller.generation())]
        );
    }

    #[test]
    fn an_extension_after_expiry_or_battery_change_cannot_revive_a_session() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let mut prefs = Preferences::default();
        prefs.always_on_battery.ac_only = true;
        controller.configure(&mut host, &prefs).unwrap();
        controller.request(&mut host, Request::Minutes(30)).unwrap();
        host.uptime = 30 * MINUTE_MS + 500;
        controller.extend(&mut host).unwrap();
        assert_eq!(controller.stop_reason(), Some(StopReason::Expired));
        controller.request(&mut host, Request::Minutes(30)).unwrap();
        host.source = on_battery(90);
        controller.extend(&mut host).unwrap();
        assert_eq!(controller.stop_reason(), Some(StopReason::Battery));
    }

    #[test]
    fn extend_moves_a_deadline_and_ignores_sessions_without_one() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::Indefinite);
        assert_eq!(controller.extend(&mut host).unwrap(), Update::default());
        controller
            .start(&mut host, Session::interval(0, 30, IntervalOrigin::Preset))
            .unwrap();
        controller.extend(&mut host).unwrap();
        assert_eq!(
            controller.session().deadline(),
            Some((30 + u64::from(EXTEND_MINUTES)) * MINUTE_MS)
        );
    }

    #[test]
    fn toggle_stops_then_restarts_the_last_restartable_choice() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        // Nothing was started yet: the shortcut keeps awake indefinitely.
        controller.toggle(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Indefinite);
        controller
            .start(&mut host, Session::interval(0, 60, IntervalOrigin::Preset))
            .unwrap();
        controller.toggle(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Off);
        host.uptime = 5_000;
        controller.toggle(&mut host).unwrap();
        // A fresh hour from now, not the old deadline.
        assert_eq!(
            controller.session(),
            Session::interval(5_000, 60, IntervalOrigin::Preset)
        );
        // An expiry cannot restart from the shortcut, so the hour is kept.
        let target = UtcTicks(host.utc.0 + 10 * MINUTE_TICKS);
        let expiry = Session::expiry(host.uptime, host.utc, target).unwrap();
        controller.start(&mut host, expiry).unwrap();
        controller.toggle(&mut host).unwrap();
        controller.toggle(&mut host).unwrap();
        assert!(matches!(
            controller.session(),
            Session::Interval { minutes: 60, .. }
        ));
    }

    #[test]
    fn a_custom_interval_restarts_with_the_current_length() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::interval(0, 45, IntervalOrigin::Custom));
        controller.toggle(&mut host).unwrap();
        let prefs = Preferences {
            interval_minutes: 90,
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        controller.toggle(&mut host).unwrap();
        assert_eq!(
            controller.session(),
            Session::interval(0, 90, IntervalOrigin::Custom)
        );
    }

    #[test]
    fn a_clock_change_reprojects_an_expiry_and_a_passed_target_ends_it() {
        let mut host = FakeHost::default();
        let target = UtcTicks(host.utc.0 + 60 * MINUTE_TICKS);
        let expiry = Session::expiry(host.uptime, host.utc, target).unwrap();
        let mut controller = started(&mut host, expiry);
        // The wall clock jumped 30 minutes while uptime advanced one second.
        host.uptime += 1_000;
        host.utc = UtcTicks(host.utc.0 + 30 * MINUTE_TICKS);
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.session().remaining_minutes(host.uptime), 30);
        host.utc = target;
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(host.awake.0, Mode::Off);
    }

    #[test]
    fn a_resume_never_extends_an_interval() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::interval(0, 30, IntervalOrigin::Preset));
        // Uptime includes the time asleep, so the deadline has passed.
        host.uptime = 45 * MINUTE_MS;
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Off);
    }

    #[test]
    fn lock_releases_only_the_display_and_unlock_never_revives_an_expired_timer() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        controller.set_display(&mut host, true).unwrap();
        controller.set_locked(&mut host, true).unwrap();
        controller.request(&mut host, Request::Minutes(10)).unwrap();
        let mode = Mode::Until(10 * MINUTE_MS);
        assert_eq!(host.awake, (mode, false));
        controller.set_locked(&mut host, false).unwrap();
        assert_eq!(host.awake, (mode, true));
        assert!(controller.display_active());
        controller.set_locked(&mut host, true).unwrap();
        assert!(controller.locked());
        assert_eq!(host.awake, (mode, false));
        controller.set_display(&mut host, false).unwrap();
        controller.set_display(&mut host, true).unwrap();
        controller.reconcile(&mut host).unwrap();
        assert_eq!(host.awake, (mode, false));
        host.uptime = 10 * MINUTE_MS;
        controller.set_locked(&mut host, false).unwrap();
        assert_eq!(host.awake, (Mode::Off, false));
        assert_eq!(controller.stop_reason(), Some(StopReason::Expired));
    }

    #[test]
    fn changing_zones_between_two_occurrences_keeps_the_future_one() {
        let mut host = FakeHost::default();
        let local = LocalExpiry {
            year: 2026,
            month: 11,
            day: 1,
            minute_of_day: 90,
        };
        let original = host.utc.plus_ms(180 * MINUTE_MS);
        let first = host.utc.plus_ms(30 * MINUTE_MS);
        let second = host.utc.plus_ms(90 * MINUTE_MS);
        host.local_times = vec![(local, original)];
        let expiry = Session::expiry(host.uptime, host.utc, original).unwrap();
        let mut controller = started(&mut host, expiry);
        host.uptime += 45 * MINUTE_MS;
        host.utc = host.utc.plus_ms(45 * MINUTE_MS);
        host.local_times = vec![(local, first), (local, second)];
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.session().deadline(), Some(90 * MINUTE_MS));
    }

    #[test]
    fn calendar_expiry_keeps_the_selected_wall_time_across_zone_changes() {
        let mut host = FakeHost::default();
        let local = LocalExpiry {
            year: 2026,
            month: 1,
            day: 1,
            minute_of_day: 180,
        };
        let first = host.utc.plus_ms(180 * MINUTE_MS);
        let shifted = host.utc.plus_ms(120 * MINUTE_MS);
        host.local_times = vec![(local, first)];
        let expiry = Session::expiry(host.uptime, host.utc, first).unwrap();
        let mut controller = started(&mut host, expiry);
        let initial = controller.generation();
        host.local_times = vec![(local, shifted)];
        controller.reconcile(&mut host).unwrap();
        let new_zone = controller.generation();
        assert_ne!(initial, new_zone);
        assert_eq!(controller.session().deadline(), Some(120 * MINUTE_MS));
        // Crossing a repeated hour does not replace a selected second
        // occurrence with the first just because both are valid.
        host.local_times
            .insert(0, (local, host.utc.plus_ms(60 * MINUTE_MS)));
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.generation(), new_zone);
        assert_eq!(controller.session().deadline(), Some(120 * MINUTE_MS));
        host.local_times.clear();
        controller.reconcile(&mut host).unwrap();
        assert_eq!(controller.stop_reason(), Some(StopReason::Expired));
    }

    #[test]
    fn shorter_or_equal_intervals_do_not_warn_at_the_start() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let prefs = Preferences {
            always_on_warn_minutes: 12,
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        for length in [8, 12] {
            controller
                .request(&mut host, Request::Minutes(length))
                .unwrap();
            host.uptime += MINUTE_MS;
            assert!(controller.reconcile(&mut host).unwrap().notices.is_empty());
        }
    }

    #[test]
    fn unavailable_or_elapsed_cli_expiry_does_not_replace_an_active_request() {
        let mut host = FakeHost::default();
        let mut controller = started(&mut host, Session::Indefinite);
        let local = LocalExpiry {
            year: 2026,
            month: 1,
            day: 1,
            minute_of_day: 60,
        };
        assert!(matches!(
            controller.request(&mut host, Request::Until(local)),
            Err(Error::InvalidExpiry)
        ));
        host.local_times = vec![(local, host.utc)];
        assert!(matches!(
            controller.request(&mut host, Request::Until(local)),
            Err(Error::InvalidExpiry)
        ));
        assert_eq!(host.awake, (Mode::Indefinite, false));
        let target = host.utc.plus_ms(60 * MINUTE_MS);
        host.local_times = vec![(local, target)];
        controller
            .request(&mut host, Request::Until(local))
            .unwrap();
        assert_eq!(
            controller.session(),
            Session::Expiry {
                end: 60 * MINUTE_MS,
                target
            }
        );
    }

    #[test]
    fn battery_policy_blocks_a_start_and_stops_a_running_session() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let prefs = Preferences {
            always_on_battery: BatteryPolicy {
                ac_only: false,
                floor: 20,
            },
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        host.source = on_battery(10);
        assert!(matches!(
            controller.start(&mut host, Session::Indefinite),
            Err(Error::BatteryBlocked)
        ));
        assert_eq!(host.awake.0, Mode::Off);
        // Stopping is always allowed.
        controller.start(&mut host, Session::Off).unwrap();
        host.source = on_battery(50);
        controller.start(&mut host, Session::Indefinite).unwrap();
        host.source = on_battery(19);
        let update = controller.enforce_policy(&mut host).unwrap();
        assert_eq!(update.notices, [Notice::BatteryStopped]);
        assert_eq!(update.refresh, Refresh::Forced);
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(host.awake.0, Mode::Off);
        // Nothing left to stop: no second notice.
        assert_eq!(
            controller.enforce_policy(&mut host).unwrap(),
            Update::forced()
        );
    }

    #[test]
    fn a_stricter_policy_applies_as_soon_as_it_is_configured() {
        let mut host = FakeHost::default();
        host.source = on_battery(80);
        let mut controller = started(&mut host, Session::Indefinite);
        let prefs = Preferences {
            always_on_battery: BatteryPolicy {
                ac_only: true,
                floor: 0,
            },
            ..Preferences::default()
        };
        let update = controller.configure(&mut host, &prefs).unwrap();
        assert_eq!(update.notices, [Notice::BatteryStopped]);
        assert_eq!(controller.session(), Session::Off);
    }

    #[test]
    fn resume_checks_the_battery_without_a_power_event_and_surfaces_a_refused_stop() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let prefs = Preferences {
            always_on_battery: BatteryPolicy {
                ac_only: true,
                floor: 0,
            },
            ..Preferences::default()
        };
        controller.configure(&mut host, &prefs).unwrap();
        controller.start(&mut host, Session::Indefinite).unwrap();
        host.source = on_battery(15);
        host.fail_keep_awake = true;
        assert!(matches!(controller.reconcile(&mut host), Err(Error::Power)));
        assert!(matches!(
            controller.enforce_policy(&mut host),
            Err(Error::Power)
        ));
        assert_eq!(controller.stop_reason(), None);
        host.fail_keep_awake = false;
        assert_eq!(
            controller.reconcile(&mut host).unwrap().notices,
            [Notice::BatteryStopped]
        );
        assert_eq!(controller.stop_reason(), Some(StopReason::Battery));
        assert_eq!(host.awake, (Mode::Off, false));
    }

    #[test]
    fn the_indefinite_battery_poll_follows_ac_changes_and_detects_the_floor() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        let mut prefs = Preferences::default();
        prefs.always_on_battery.floor = 20;
        controller.configure(&mut host, &prefs).unwrap();
        controller.start(&mut host, Session::Indefinite).unwrap();
        assert_eq!(host.wake, None);
        host.source = on_battery(21);
        controller.enforce_policy(&mut host).unwrap();
        assert_eq!(host.wake, Some(MINUTE_MS));
        host.source = on_battery(19);
        assert_eq!(
            controller.on_wake(&mut host).unwrap().notices,
            [Notice::BatteryStopped]
        );
        assert_eq!(host.wake, None);
    }

    #[test]
    fn a_bound_session_follows_its_process_and_polls_it() {
        let mut host = FakeHost::default();
        let exited = host.add_process(42, "editor");
        let mut controller = Controller::default();
        controller.bind(&mut host, 42).unwrap();
        assert_eq!(controller.session(), Session::Process { pid: 42 });
        assert_eq!(controller.bound_app(), Some("editor"));
        assert_eq!(host.awake.0, Mode::Indefinite);
        assert_eq!(host.wake, Some(PROCESS_POLL_MS));
        assert!(controller.on_wake(&mut host).unwrap().notices.is_empty());
        assert!(controller.session().active());
        exited.set(true);
        controller.on_wake(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(controller.bound_app(), None);
        assert_eq!(host.awake.0, Mode::Off);
    }

    #[test]
    fn binding_refuses_itself_missing_processes_and_keeps_the_old_binding_on_failure() {
        let mut host = FakeHost::default();
        host.add_process(42, "editor");
        host.add_process(43, "player");
        let mut controller = Controller::default();
        let own = host.pid;
        assert!(matches!(
            controller.bind(&mut host, own),
            Err(Error::NoProcess)
        ));
        assert!(matches!(
            controller.bind(&mut host, 999),
            Err(Error::ProcessUnavailable)
        ));
        assert_eq!(controller.session(), Session::Off);
        controller.bind(&mut host, 42).unwrap();
        host.fail_keep_awake = true;
        assert!(controller.bind(&mut host, 43).is_err());
        // The session and the process it follows are unchanged.
        assert_eq!(controller.session(), Session::Process { pid: 42 });
        assert_eq!(controller.bound_app(), Some("editor"));
    }

    #[test]
    fn another_session_drops_the_watched_process() {
        let mut host = FakeHost::default();
        host.add_process(42, "editor");
        let mut controller = Controller::default();
        controller.bind(&mut host, 42).unwrap();
        controller.start(&mut host, Session::Indefinite).unwrap();
        assert_eq!(controller.bound_app(), None);
    }

    #[test]
    fn command_line_requests_map_to_sessions() {
        let mut host = FakeHost::default();
        host.add_process(42, "editor");
        let mut controller = Controller::default();
        controller.request(&mut host, Request::Minutes(15)).unwrap();
        assert_eq!(
            controller.session(),
            Session::interval(0, 15, IntervalOrigin::CommandLine)
        );
        controller.request(&mut host, Request::Indefinite).unwrap();
        assert_eq!(controller.session(), Session::Indefinite);
        controller.request(&mut host, Request::Process(42)).unwrap();
        assert_eq!(controller.session(), Session::Process { pid: 42 });
        controller.request(&mut host, Request::Off).unwrap();
        assert_eq!(controller.session(), Session::Off);
    }

    #[test]
    fn shortcut_restarts_the_exact_cli_duration_and_never_writes_the_saved_interval() {
        let mut host = FakeHost::default();
        let mut controller = Controller::default();
        for minutes in [90, 30] {
            controller
                .request(&mut host, Request::Minutes(minutes))
                .unwrap();
            controller.extend(&mut host).unwrap();
            controller.toggle(&mut host).unwrap();
            let prefs = Preferences {
                interval_minutes: 120,
                ..Preferences::default()
            };
            controller.configure(&mut host, &prefs).unwrap();
            host.uptime += 10 * MINUTE_MS;
            controller.toggle(&mut host).unwrap();
            assert_eq!(
                controller.session(),
                Session::interval(host.uptime, minutes, IntervalOrigin::CommandLine)
            );
        }
        assert!(host.saved.is_empty());
    }

    #[test]
    fn shutdown_releases_everything_even_when_the_release_fails() {
        let mut host = FakeHost::default();
        host.add_process(42, "editor");
        let mut controller = Controller::default();
        controller.bind(&mut host, 42).unwrap();
        controller.shutdown(&mut host).unwrap();
        assert_eq!(controller.session(), Session::Off);
        assert_eq!(controller.bound_app(), None);
        assert_eq!(host.awake, (Mode::Off, false));
        assert_eq!(host.wake, None);
        let mut controller = started(&mut host, Session::Indefinite);
        host.fail_keep_awake = true;
        assert!(matches!(controller.shutdown(&mut host), Err(Error::Power)));
        assert_eq!(controller.session(), Session::Off);
    }
}
