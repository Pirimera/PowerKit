//! AlwaysTop controller: which window a pin command acts on, whether it pins
//! or unpins, and how opacity steps.
//!
//! The platform owns the pins themselves (keeping a window on top, its frame,
//! its transparency) behind [`PinnableWindows`]. This controller only decides.
//! Tray commands use the same last eligible foreground window as AlwaysOn.
//! The platform observes focus and retains the target while PowerKit has focus.
use crate::ports::PinnableWindows;
use powerkit_core::always_top::{OPACITY_STEP, Pin, step_opacity};
use std::{cell::Cell, fmt, io};

/// An opaque top-level window handle. Only the platform gives it meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

/// A single pin lifetime. Unpinning and re-pinning creates a fresh id, even
/// when the operating system still uses the same window handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PinId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinAction {
    Show(PinId),
    Unpin(PinId),
    IncreaseOpacity(PinId),
    DecreaseOpacity(PinId),
    UnpinAll,
}

/// A short sound that confirms a pin or opacity change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    PinOn,
    PinOff,
    OpacityUp,
    OpacityDown,
}

/// Why a pin command did nothing.
#[derive(Debug)]
pub enum Error {
    /// There is no window the command could pin.
    NoWindow,
    /// The platform could not pin or unpin the window.
    Platform(io::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoWindow => f.write_str("there is no window to pin"),
            Self::Platform(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Default)]
pub struct Controller {
    sound: Cell<bool>,
}
impl Controller {
    pub const fn new() -> Self {
        Self {
            sound: Cell::new(false),
        }
    }

    /// Whether pin and opacity changes play a cue.
    pub fn set_sound(&self, enabled: bool) {
        self.sound.set(enabled);
    }

    /// Nothing, one window by title, or a count.
    pub fn status(&self, host: &impl PinnableWindows) -> Pin {
        let (count, single) = host.pin_summary();
        Pin::summary(count, single.map(|pin| host.title(pin)).unwrap_or_default())
    }

    /// The window a tray command acts on: the remembered one while it can
    /// still be pinned, else `candidate` (the window in front) when that can.
    pub fn target(
        &self,
        host: &impl PinnableWindows,
        candidate: Option<WindowId>,
    ) -> Option<WindowId> {
        host.remembered()
            .filter(|window| host.eligible(*window))
            .or_else(|| candidate.filter(|window| host.eligible(*window)))
    }

    /// Drops pins whose window is gone. `true` when any was dropped.
    pub fn reconcile(&self, host: &mut impl PinnableWindows) -> bool {
        let mut changed = false;
        for pin in host.pinned() {
            if !host.is_pinned(pin) {
                let _ = host.unpin(pin);
                changed = true;
            }
        }
        changed
    }

    /// The pin shortcut: toggles the window in front. Over a PowerKit window
    /// the shortcut does nothing and is not an error; a PowerKit window is
    /// never pinned and the user did nothing wrong.
    pub fn toggle_shortcut(&self, host: &mut impl PinnableWindows) -> Result<Pin, Error> {
        match host.foreground() {
            Some(front) if host.is_own(front) => Ok(self.status(host)),
            front => self.toggle_window(host, front),
        }
    }

    /// The tray command: toggles the remembered window, or `candidate` when
    /// none is remembered. Dead pins are dropped first.
    pub fn toggle_from(
        &self,
        host: &mut impl PinnableWindows,
        candidate: Option<WindowId>,
    ) -> Result<Pin, Error> {
        self.reconcile(host);
        let target = self.target(host, candidate);
        self.toggle_window(host, target)
    }

    fn toggle_window(
        &self,
        host: &mut impl PinnableWindows,
        target: Option<WindowId>,
    ) -> Result<Pin, Error> {
        let target = target
            .filter(|window| host.eligible(*window))
            .ok_or(Error::NoWindow)?;
        if host.is_pinned(target) {
            host.unpin(target).map_err(Error::Platform)?;
            self.play(host, Cue::PinOff);
        } else {
            host.pin(target).map_err(Error::Platform)?;
            self.play(host, Cue::PinOn);
        }
        Ok(self.status(host))
    }

    /// The opacity shortcuts: steps the window in front when it is pinned.
    pub fn step_foreground_opacity(
        &self,
        host: &mut impl PinnableWindows,
        delta: i32,
    ) -> io::Result<bool> {
        match host.foreground() {
            Some(front) => self.step_opacity(host, front, delta),
            None => Ok(false),
        }
    }

    /// Never adjust a different pin if the target was closed or lost eligibility.
    pub fn step_tray_opacity(
        &self,
        host: &mut impl PinnableWindows,
        delta: i32,
    ) -> io::Result<bool> {
        match self.target(host, None) {
            Some(target) => self.step_opacity(host, target, delta),
            None => Ok(false),
        }
    }

    /// A missing pin and a limit are harmless. A failed read or write is an error.
    pub fn step_opacity(
        &self,
        host: &mut impl PinnableWindows,
        window: WindowId,
        delta: i32,
    ) -> io::Result<bool> {
        if !host.is_pinned(window) {
            return Ok(false);
        }
        let current = host.opacity(window)?;
        let next = step_opacity(current, delta);
        if next == current {
            return Ok(false);
        }
        host.set_opacity(window, next)?;
        self.play(
            host,
            if delta > 0 {
                Cue::OpacityUp
            } else {
                Cue::OpacityDown
            },
        );
        Ok(true)
    }

    /// List actions are bound to a pin lifetime. A click queued before a
    /// window closed or was re-pinned must not act on its replacement.
    pub fn act(&self, host: &mut impl PinnableWindows, action: PinAction) -> io::Result<()> {
        use PinAction::*;
        match action {
            Show(id) => {
                if let Some(window) = host.resolve_pin(id) {
                    host.show(window)?;
                }
            }
            Unpin(id) => {
                if let Some(window) = host.resolve_pin(id) {
                    host.unpin(window)?;
                    self.play(host, Cue::PinOff);
                }
            }
            IncreaseOpacity(id) | DecreaseOpacity(id) => {
                if let Some(window) = host.resolve_pin(id) {
                    let delta = if matches!(action, IncreaseOpacity(_)) {
                        OPACITY_STEP
                    } else {
                        -OPACITY_STEP
                    };
                    self.step_opacity(host, window, delta)?;
                }
            }
            UnpinAll => {
                if host.pin_summary().0 != 0 {
                    self.release(host)?;
                    self.play(host, Cue::PinOff);
                }
            }
        }
        Ok(())
    }

    /// Unpins every window, even after one fails, and reports the first failure.
    pub fn release(&self, host: &mut impl PinnableWindows) -> io::Result<()> {
        let mut first = host.retry_restores();
        for pin in host.pinned() {
            if let Err(error) = host.unpin(pin)
                && first.is_ok()
            {
                first = Err(error);
            }
        }
        first
    }

    fn play(&self, host: &mut impl PinnableWindows, cue: Cue) {
        if self.sound.get() {
            host.play(cue);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeWindows;
    use powerkit_core::always_top::{MAX_OPACITY, MIN_OPACITY, OPACITY_STEP};

    const NOTEPAD: WindowId = WindowId(8);
    const EDITOR: WindowId = WindowId(16);
    const SETTINGS: WindowId = WindowId(24);
    const DESKTOP: WindowId = WindowId(32);

    /// Notepad and an editor can be pinned; the settings window is PowerKit's
    /// own and the desktop is a shell surface.
    fn desktop() -> FakeWindows {
        let mut host = FakeWindows::default();
        host.add(NOTEPAD, "Notepad");
        host.add(EDITOR, "Editor");
        host.add_own(SETTINGS);
        host.add_ineligible(DESKTOP);
        host
    }

    #[test]
    fn actions_use_the_selected_lifetime_even_after_focus_changes() {
        let mut host = desktop();
        let top = Controller::new();
        host.pin(NOTEPAD).unwrap();
        host.pin(EDITOR).unwrap();
        host.front = Some(SETTINGS);
        host.remembered = Some(EDITOR);
        let selected = host.pin_ids[&NOTEPAD];
        top.set_sound(true);
        top.act(&mut host, PinAction::DecreaseOpacity(selected))
            .unwrap();
        assert_eq!(host.opacity_of(NOTEPAD), 90);
        assert_eq!(host.opacity_of(EDITOR), 100);
        assert_eq!(host.front, Some(SETTINGS));
        top.act(&mut host, PinAction::Show(selected)).unwrap();
        assert_eq!(host.front, Some(NOTEPAD));
        top.act(&mut host, PinAction::IncreaseOpacity(selected))
            .unwrap();
        assert_eq!(host.opacity_of(NOTEPAD), 100);
        top.act(&mut host, PinAction::Unpin(selected)).unwrap();
        assert_eq!(host.pins, [EDITOR]);
        assert_eq!(host.cues, [Cue::OpacityDown, Cue::OpacityUp, Cue::PinOff]);

        host.front = Some(SETTINGS);
        host.pin(NOTEPAD).unwrap();
        assert_ne!(host.pin_ids[&NOTEPAD], selected);
        for stale in [
            PinAction::Unpin(selected),
            PinAction::DecreaseOpacity(selected),
            PinAction::Show(selected),
        ] {
            top.act(&mut host, stale).unwrap();
        }
        assert_eq!(host.front, Some(SETTINGS));
        assert_eq!(host.opacity_of(NOTEPAD), 100);
        assert_eq!(host.pins, [EDITOR, NOTEPAD]);
        top.act(&mut host, PinAction::UnpinAll).unwrap();
        top.act(&mut host, PinAction::UnpinAll).unwrap();
        assert!(host.pins.is_empty());
        assert_eq!(
            host.cues,
            [Cue::OpacityDown, Cue::OpacityUp, Cue::PinOff, Cue::PinOff]
        );
    }

    #[test]
    fn a_failed_bulk_unpin_still_releases_every_other_window_without_a_success_cue() {
        let mut host = desktop();
        let top = Controller::new();
        host.pin(NOTEPAD).unwrap();
        host.pin(EDITOR).unwrap();
        top.set_sound(true);
        host.fail_unpin = Some(NOTEPAD);
        assert!(top.act(&mut host, PinAction::UnpinAll).is_err());
        assert!(host.pins.is_empty() && host.pin_ids.is_empty() && host.cues.is_empty());
        assert_eq!(host.pending, [NOTEPAD]);
    }

    #[test]
    fn the_shortcut_toggles_the_window_in_front() {
        let mut host = desktop();
        let top = Controller::new();
        host.front = Some(NOTEPAD);
        assert_eq!(top.toggle_shortcut(&mut host).unwrap(), Pin::on("Notepad"));
        assert_eq!(host.pins, [NOTEPAD]);
        // Pinning another window keeps the first.
        host.front = Some(EDITOR);
        assert_eq!(
            top.toggle_shortcut(&mut host).unwrap(),
            Pin::Several { count: 2 }
        );
        host.front = Some(NOTEPAD);
        assert_eq!(top.toggle_shortcut(&mut host).unwrap(), Pin::on("Editor"));
        assert_eq!(host.pins, [EDITOR]);
    }

    #[test]
    fn the_shortcut_over_a_powerkit_window_does_nothing_and_is_not_an_error() {
        let mut host = desktop();
        let top = Controller::new();
        host.front = Some(NOTEPAD);
        top.toggle_shortcut(&mut host).unwrap();
        host.front = Some(SETTINGS);
        assert_eq!(top.toggle_shortcut(&mut host).unwrap(), Pin::on("Notepad"));
        assert_eq!(host.pins, [NOTEPAD]);
        // Other windows that cannot be pinned, and no window at all, explain why.
        host.front = Some(DESKTOP);
        assert!(matches!(
            top.toggle_shortcut(&mut host),
            Err(Error::NoWindow)
        ));
        host.front = None;
        assert!(matches!(
            top.toggle_shortcut(&mut host),
            Err(Error::NoWindow)
        ));
        assert_eq!(host.pins, [NOTEPAD]);
    }

    #[test]
    fn the_tray_acts_on_the_remembered_window_not_on_what_is_in_front() {
        let mut host = desktop();
        let top = Controller::new();
        host.remembered = Some(NOTEPAD);
        // The tray menu is in front now.
        assert_eq!(
            top.toggle_from(&mut host, Some(DESKTOP)).unwrap(),
            Pin::on("Notepad")
        );
        // Taking focus inside PowerKit does not change the target.
        host.front = Some(SETTINGS);
        assert_eq!(top.target(&host, Some(EDITOR)), Some(NOTEPAD));
        assert_eq!(top.toggle_from(&mut host, Some(EDITOR)).unwrap(), Pin::Off);
    }

    #[test]
    fn without_a_remembered_window_the_tray_uses_an_eligible_candidate_or_fails() {
        let mut host = desktop();
        let top = Controller::new();
        assert_eq!(top.target(&host, None), None);
        assert_eq!(top.target(&host, Some(DESKTOP)), None);
        assert!(matches!(
            top.toggle_from(&mut host, None),
            Err(Error::NoWindow)
        ));
        assert!(host.pins.is_empty());
        assert_eq!(top.status(&host), Pin::Off);
        assert_eq!(top.target(&host, Some(EDITOR)), Some(EDITOR));
        host.remembered = Some(EDITOR);
        assert_eq!(top.target(&host, None), Some(EDITOR));
        // A remembered window that closed is not a target any more.
        host.close(EDITOR);
        assert_eq!(top.target(&host, None), None);
        host.remembered = Some(DESKTOP);
        assert_eq!(top.target(&host, None), None);
    }

    #[test]
    fn closed_windows_are_dropped_before_a_tray_command_and_by_reconcile() {
        let mut host = desktop();
        let top = Controller::new();
        host.front = Some(NOTEPAD);
        top.toggle_shortcut(&mut host).unwrap();
        host.front = Some(EDITOR);
        top.toggle_shortcut(&mut host).unwrap();
        assert!(!top.reconcile(&mut host));
        host.close(NOTEPAD);
        assert!(top.reconcile(&mut host));
        assert_eq!(host.pins, [EDITOR]);
        assert_eq!(top.status(&host), Pin::on("Editor"));
        host.close(EDITOR);
        host.remembered = Some(NOTEPAD);
        assert!(matches!(
            top.toggle_from(&mut host, None),
            Err(Error::NoWindow)
        ));
        assert!(host.pins.is_empty());
    }

    #[test]
    fn a_failed_pin_or_restore_never_plays_a_success_cue() {
        let mut host = desktop();
        let top = Controller::new();
        top.set_sound(true);
        host.front = Some(NOTEPAD);
        host.fail = true;
        assert!(matches!(
            top.toggle_shortcut(&mut host),
            Err(Error::Platform(_))
        ));
        assert!(host.pins.is_empty() && host.cues.is_empty());
        host.fail = false;
        top.toggle_shortcut(&mut host).unwrap();
        host.fail = true;
        assert!(matches!(
            top.toggle_shortcut(&mut host),
            Err(Error::Platform(_))
        ));
        assert!(host.pins.is_empty());
        assert_eq!(host.pending, [NOTEPAD]);
        assert_eq!(host.cues, [Cue::PinOn]);
    }

    #[test]
    fn cues_follow_the_change_and_only_while_sound_is_on() {
        let mut host = desktop();
        let top = Controller::new();
        host.front = Some(NOTEPAD);
        top.toggle_shortcut(&mut host).unwrap();
        assert!(
            top.step_foreground_opacity(&mut host, -OPACITY_STEP)
                .unwrap()
        );
        assert!(host.cues.is_empty());
        top.set_sound(true);
        assert!(
            top.step_foreground_opacity(&mut host, -OPACITY_STEP)
                .unwrap()
        );
        assert!(
            top.step_foreground_opacity(&mut host, OPACITY_STEP)
                .unwrap()
        );
        top.toggle_shortcut(&mut host).unwrap();
        top.toggle_shortcut(&mut host).unwrap();
        assert_eq!(
            host.cues,
            [Cue::OpacityDown, Cue::OpacityUp, Cue::PinOff, Cue::PinOn]
        );
    }

    #[test]
    fn opacity_steps_only_pinned_windows_and_stops_at_the_limits() {
        let mut host = desktop();
        let top = Controller::new();
        top.set_sound(true);
        host.front = Some(NOTEPAD);
        // Not pinned yet.
        assert!(
            !top.step_foreground_opacity(&mut host, -OPACITY_STEP)
                .unwrap()
        );
        top.toggle_shortcut(&mut host).unwrap();
        host.cues.clear();
        // Already fully opaque: no change, no cue.
        assert!(
            !top.step_foreground_opacity(&mut host, OPACITY_STEP)
                .unwrap()
        );
        assert!(host.cues.is_empty());
        let mut steps = 0;
        while top
            .step_foreground_opacity(&mut host, -OPACITY_STEP)
            .unwrap()
        {
            steps += 1;
        }
        assert_eq!(host.opacity_of(NOTEPAD), MIN_OPACITY);
        assert_eq!(steps, (MAX_OPACITY - MIN_OPACITY) / OPACITY_STEP);
        // A failed change reports an error and plays nothing.
        host.cues.clear();
        host.fail = true;
        assert!(
            top.step_foreground_opacity(&mut host, OPACITY_STEP)
                .is_err()
        );
        assert!(host.cues.is_empty());
        host.fail = false;
        host.front = None;
        assert!(
            !top.step_foreground_opacity(&mut host, OPACITY_STEP)
                .unwrap()
        );
    }

    #[test]
    fn tray_opacity_never_falls_back_to_an_unrelated_pin() {
        let mut host = desktop();
        let top = Controller::new();
        host.front = Some(NOTEPAD);
        top.toggle_shortcut(&mut host).unwrap();
        for target in [None, Some(EDITOR), Some(DESKTOP)] {
            host.remembered = target;
            assert!(!top.step_tray_opacity(&mut host, -OPACITY_STEP).unwrap());
        }
        assert_eq!(host.opacity_of(NOTEPAD), MAX_OPACITY);
        host.front = Some(EDITOR);
        top.toggle_shortcut(&mut host).unwrap();
        host.remembered = Some(NOTEPAD);
        assert!(top.step_tray_opacity(&mut host, -OPACITY_STEP).unwrap());
        assert_eq!(host.opacity_of(NOTEPAD), MAX_OPACITY - OPACITY_STEP);
        host.close(NOTEPAD);
        assert!(!top.step_tray_opacity(&mut host, -OPACITY_STEP).unwrap());
        assert_eq!(host.opacity_of(EDITOR), MAX_OPACITY);
    }

    #[test]
    fn release_unpins_everything_and_reports_the_first_failure() {
        let mut host = desktop();
        let top = Controller::new();
        for window in [NOTEPAD, EDITOR] {
            host.front = Some(window);
            top.toggle_shortcut(&mut host).unwrap();
        }
        host.fail_unpin = Some(NOTEPAD);
        assert!(top.release(&mut host).is_err());
        assert!(host.pins.is_empty());
        assert_eq!(host.pending, [NOTEPAD]);
        assert!(top.toggle_from(&mut host, Some(NOTEPAD)).is_err());
        assert_eq!(host.pending, [NOTEPAD]);
        host.fail_unpin = None;
        top.release(&mut host).unwrap();
        assert!(host.pending.is_empty());
        assert_eq!(top.status(&host), Pin::Off);
    }
}
