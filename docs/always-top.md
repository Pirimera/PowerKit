# AlwaysTop design

Contributor notes for the AlwaysTop tool: PowerToys Always On Top parity, the
`top/` module map, open checks and the optional product backlog. Runtime
behavior is defined in [architecture](architecture.md).

## Contract

AlwaysTop pins eligible top-level windows with `SetProp` plus
`SetWindowPos(HWND_TOPMOST, …)`, keeps any number of pins until they are
released, the windows close or PowerKit exits, optionally draws a D2D FrameDrawer
ring behind each pin, steps layered opacity between 20% and 100% in exact 10%
increments, and plays Windows Media cues when sound is enabled. Pins and window
opacity are not persisted. Defaults: Win+Ctrl+T (pin), Win+Ctrl++ / Win+Ctrl+-
(opacity), with Win+Alt fallbacks when those defaults are taken.

| Surface | Role |
| --- | --- |
| `crates/core/src/always_top.rs` | Pure pin session (none, one or a count), opacity/frame clamps |
| `crates/core/src/hotkey.rs` | Shared keyboard chords, defaults and Win+Alt fallback for all tools |
| `crates/app/src/controller/always_top.rs` | Which window a command acts on, pin or unpin, opacity steps, the tray's opacity target and the cues |
| `crates/platform/windows/src/foreground.rs` | Eligible roots and the last focused target shared with AlwaysOn process binding |
| `crates/platform/windows/src/top/` | UI-thread pin ownership, hooks, border host, opacity and smoke (see the module map below) |
| `crates/platform/windows/src/frame.rs` | D2D hollow ring (FrameDrawer port) |
| `crates/ui/reactor/src/window/always_top.rs` | Virtualized list of active pins and actions for each window |

The pin shortcut acts on the current foreground root window. The tray check
and the page's pin button use the last eligible window. The submenu caption summarizes
all pins. Its check describes the target, and the opacity commands are enabled
only for that checked target. An enabled tool's stored shortcut has priority
over any automatic fallback. The submenu also opens the list and offers
**Unpin all** whenever there is at least one pin.

The list shows active pins in pin order. Buttons address the selected
`PinId`, which changes when the same window is pinned again. Each action
validates that the original marker still exists. Only **Show** requests
focus. The UI disables both opacity buttons if the layered attributes are
unreadable. Bulk unpin tries every window, reports the first error and
plays at most one cue. Titles and opacity refresh while the page is visible.
Each pin caches its application icon or a missing-icon result once.

Rules the implementation keeps:

- Every window of PowerKit's own process is ineligible, including the unowned
  WinUI settings window.
- Destroy events match the exact HWND. A child cannot release its root's pin.
  A unique value in `PowerKit.AlwaysTop.Pinned` distinguishes window lifetimes
  even when Windows reuses a handle. Losing the marker ends tracking without
  writing the old window's styles to the new one.
- Both `frame_enabled` and `frame_rounded` default to true for existing
  installations. Turning off the border destroys the ring windows and
  releases the drawers and D2D factory. Pins and opacity survive. Turning
  borders back on recreates visible rings using the saved appearance.
  Minimized, hidden and cloaked windows keep their rings hidden.
- Unpinning drops the active pin and its ring first. Each failed restore
  keeps its marker and only the unfinished steps until a retry succeeds
  or the target disappears. Re-pinning retries outstanding work before
  reading the original style. Release processes every window and reports
  the first failure. A window that started topmost keeps that flag.
- Opacity changes preserve color keys. The first change records the original
  layered bit, flags, key and alpha. A window without `LWA_ALPHA` starts
  at 100% opacity. An unreadable layered window is left alone. A failed
  operation does not play a cue.
- Only the foreground hook stays installed without pins. The first pin starts
  the pin-specific hooks and one 500 ms app timer. The timer covers missing
  borders and pending restores, even with no border HWND. The shell poll backs
  it up. Detaching a pin posts one coalesced view change to the shell.
- The ring caches successful draws by size, color, opacity, thickness and
  radius. Failed draws and rings shown again retry even with the same inputs.
  The accent color is read once and refreshed on `WM_SETTINGCHANGE` and
  `WM_DWMCOLORIZATIONCOLORCHANGED`.
- D2D never runs while the pin state is borrowed: the ring paints with its
  drawer moved out of the pin.
- `top::shutdown` releases the D2D factory after every pin is gone. Leaving
  that to the thread-local destructor at process exit raises an exception in
  KERNELBASE.

## PowerToys Always On Top parity

| Feature | PowerToys | PowerKit | Notes |
| --- | --- | --- | --- |
| Pin / unpin focused window | Yes | Yes | Tray path uses last eligible, not live foreground |
| Multiple simultaneous pins | Yes | Yes | |
| Activation + opacity hotkeys | Yes | Yes | Same default chords and opacity bounds |
| Border color / opacity / thickness | Yes | Yes | Accent or custom RGB |
| Accent vs custom border color | Yes | Yes | |
| Pin / opacity sound | Yes | Yes | Uses global `sound` preference |
| Pinned-window opacity steps | Yes | Yes | Layered style restored on unpin |
| Show border toggle | Yes | Yes | Applies immediately to all pins |
| Rounded corners toggle | Yes | Yes | Follows DWM when on, square corners when off |
| Excluded apps | Yes | No | Not implemented |
| Do not activate in Game Mode | Yes | No | Not implemented |
| Title-bar system menu item | Yes | No | Separate product decision |
| Elevated windows / UIAccess | Partial | No | Separate product decision; Store/package cost is high |

Excluded apps and Game Mode blocking remain separate product decisions.
Evaluate UIAccess only with the
Store package identity and an elevation policy.

## Open checks

- Background repairs use `SWP_NOACTIVATE`. Check Explorer focus and
  stacking with competing topmost windows by hand. Calls to other processes
  remain synchronous, so responsiveness with an unresponsive target still
  needs a desktop check.
- Tests inject a refused topmost restore and use real hidden HWNDs to
  exercise color-key restoration, rejected style changes, marker replacement
  and notification delivery. The isolated smoke check drives the event and
  timer handlers directly, including recovery after independent ring loss.
- The physical checklist is in [testing](testing.md#alwaystop).

## Module map

`PinGuard`, the `thread_local` `PinState`, HWND restore and border destroy stay
on the UI thread. The shell dispatches maintenance ticks and change signals
through `top::on_timer` and `top::take_changed`.

| Module | Responsibility |
| --- | --- |
| `mod.rs` | `PinState`, `PinGuard`, preferences, `Desktop` port, commands, change notification and sound cues |
| `pin.rs` | Window identity, titles, active pins, topmost setting and pending restores |
| `list.rs` | Pin rows, identity checks, restoring a minimized window and foreground requests |
| `icon.rs` | Bounded icon lookup and a private copy for the shared WIC encoder |
| `border.rs` | Frame paint, border class/HWND lifecycle, visibility, size and z-order |
| `opacity.rs` | Layered apply/restore and step helpers |
| `hook.rs` | Pin-specific WinEvents, app timer and fallback maintenance |
| `smoke.rs` | HWND smoke paths, kept out of production helpers |

The pin and opacity shortcuts are not registered here. The shared registry in
`crates/app/src/controller/hotkeys.rs` decides the chords, the Win+Alt fallback
for a slot's own default and the labels;
`crates/platform/windows/src/hotkeys.rs` makes the `RegisterHotKey` calls.

## Optional product backlog (beyond PowerToys)

Priority order for later product decisions:

1. **Click-through**: let clicks pass through a translucent pinned window
   (PowerToys does not offer this; high value on a single display).
2. **Excluded-app templates**: starter lists for games and launchers once
   excluded apps exist.
3. **Per-monitor topmost**: optional chord that only raises on the current
   monitor to reduce multi-monitor z-order noise.
4. **AlwaysTop-specific sound**: `pin_sound` separate from the global `sound`
   preference.
5. **Brief border emphasis**: short visual pulse on pin when sound is off.
