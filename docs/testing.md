# Testing and troubleshooting

## Automated checks

~~~powershell
./scripts/Check.ps1 -Architecture arm64
cargo build --locked --release --target aarch64-pc-windows-msvc
./scripts/Test-AlwaysOn.ps1
~~~

Check.ps1 checks repository metadata/links via the scripts crate, rustfmt, unit tests and Clippy.
`scripts/Package.ps1` builds the MSIX from release binaries; see
[releasing](releasing.md#local-msix).

Smoke checks use a separate mutex/window class, skip user preferences, and
release their power request on their own thread. They may briefly show a test
window. They are not a substitute for real sleep or installed-package testing.

## Physical acceptance

### Install

- Install the signed test MSIX; verify Start menu and Installed apps entries,
  that start-with-Windows toggles the PowerKit entry in Settings > Apps >
  Startup, and that the Windows 11 Explorer menu shows Image Resizer and
  MediaRenamer.

### AlwaysOn

- Exercise indefinite/timed AlwaysOn with display option on and off, including a
  custom interval (edit it while running: the countdown restarts) and an expiry
  with and without a date. Change the system clock or time zone during an expiry:
  the wall-clock end time must hold.
- Verify stop/exit restores idle sleep; test battery and AC independently.
  With "Only when plugged in", unplugging must stop AlwaysOn and starting on
  battery must be refused; with a battery floor, AlwaysOn must stop below it.
- Bind AlwaysOn to an app, close the app, and confirm the session ends within
  a few seconds. Check the stop reason, power source and remaining time.
- Start a six-minute session with the default five-minute warning. Click the
  warning and check for a 30-minute extension. Change both settings and repeat.
  A warning for an earlier session must have no effect. Check +15, +30, +60
  and a different configured amount with the tray visible and hidden.
- Change the three presets and confirm the page and tray agree. Editing a
  preset leaves the running deadline alone. Reject duplicates. Check the
  active card in each language for expiry, process and command-line modes.
- Run `powerkit --always-on 90` with and without a running instance. Press
  Win+Ctrl+Shift+A twice and verify a fresh 90 minutes. Try a local time and
  an explicit future date with `--always-on-until`, then `--always-on-parent`
  from a disposable shell. Close that shell and check the session ends.
  Disable the module on Home. Both launch paths should reject starts and
  still accept `--always-on off`.
- Check `powercfg /requests` from an elevated terminal for "PowerKit AlwaysOn".
  With the display option on, lock the PC and check that the display can
  sleep. Unlock before and after expiry. Also start while locked. After
  resume confirm both request types match the surviving session. On battery
  test the floor during indefinite use and unplug during sleep with AC only.

### Window, settings and tray

- Test manual sleep/resume, tray hide/show, Explorer restart and different monitor DPI.
  Confirm the branded icon on the window, in the Start menu shortcut and on the
  taskbar, including after a second launch, and the light/dark/paused tray glyphs.
- Open the main window in light and dark app themes, including a live switch
  and high contrast: title-bar chrome and the settings pages should follow
  AppsUseLightTheme, with Home first in the navigation rail, then the tool pages, and Settings at its foot.
  Home shows the welcome hero, tool cards with enable toggles, package facts and
  the changelog; Settings holds language/theme, tray visibility, startup,
  transparency and exit. Switching theme should restyle the
  settings window; disabling the tray icon should remove it and still allow
  reopen via a second Start menu launch. With Start with Windows on and the
  tray icon shown, signing in (or launching with `--background`) must leave
  PowerKit in the tray without opening settings and without starting WinUI yet
  (no `WinUIDesktopWin32WindowClass`); a Start or tray open then loads the shell.
  A normal Start-menu launch still opens settings immediately.
  Navigation should use soft selected pills; toggles and preference rows should read as Settings cards.
- Open the tray menu in light and dark taskbar themes, including a live switch;
  it should follow the taskbar colors, and each tool entry should show its rail
  icon in the menu text color (at 100% and a scaled DPI). ScreenRuler and
  ImageResizer are single root items; while measuring, ScreenRuler shows a check
  in place of its icon. In Settings, the tray menu list should hide a tool with
  its switch and reorder with the up/down buttons; reopen the menu to confirm,
  and restart PowerKit to confirm the layout was saved. The Shortcuts submenu
  must list the registered shortcuts of enabled tools with their keys, follow a
  changed shortcut, drop a tool switched off on Home, and open the matching
  tool page when an entry is chosen; its Settings switch must hide it while the
  shortcuts keep working. Resting the pointer on AlwaysOn, the AlwaysTop pin
  and opacity commands or ScreenRuler must show the shortcut in a tooltip above
  the menu, which disappears when the pointer moves on or the menu closes.
  Recording a chord that another PowerKit shortcut uses must keep the old chord
  and name the holder under the card. With a chord held by another app (for
  example a second instance of a hotkey tool), the card must say the shortcut is
  inactive. After switching ScreenRuler off and on on Home, its shortcut must
  work without a restart; a tool started switched off must not hold its chord.
  With language, theme,
  transparency, tray icon, tray layout and startup changed, "Restore default
  settings" must do nothing on Cancel; on Reset it must restore those values
  (startup leaves Settings > Apps > Startup) and leave tool settings untouched.
- AlwaysOn is a submenu whose root label
  shows remaining time (or the end time of an expiry); mode uses a radio group
  that includes the custom interval and, while one runs, a disabled expiry item;
  display sleep uses a check.

### AlwaysTop

- Pin File Explorer with Win+Ctrl+T, focus an unpinned Notepad window and
  open the tray. The submenu should name Explorer, with **Keep window on
  top** unchecked and both opacity commands disabled. Use the check to pin
  Notepad. Both windows should stay pinned. Focus each in turn and verify
  that tray opacity changes affect only the last focused window.
- Open **Pinned windows** from the AlwaysTop tray submenu. Check the icons
  and titles. Change a title and check the list follows. Minimize one
  window, then use **Show** on that row. Verify that the intended window
  comes forward. Change each row's opacity independently. Unpin one,
  pin it again and try **Unpin all** from both the list and tray. Windows
  should stay open and regain their previous opacity and topmost state.
- With two pins, turn **Show border** off. The rings and their settings
  should disappear while the pins and opacity controls still work. Add a
  third pin, restore the borders and toggle **Rounded corners**. Verify
  the saved appearance after restarting with no pins, then pin a window.
- Keep the Always Top page visible and close one of two pinned windows.
  Confirm the page and tray tooltip change from a count to the remaining
  title, then clear the pin status when the last window closes. No settings
  edit or reopening of the page should be needed.
- Change the border color, opacity and thickness. Try 1, 4 and 32 px while
  moving a window between displays at different scales. The frame should
  stay immediately behind the window, hide on minimize and return on
  restore. Switch between Explorer and another topmost window. Check that
  Explorer keeps its pin and the app you switch to keeps focus.
- Check Win+Ctrl+- and Win+Ctrl++ from 100% down to 20% and back. Verify
  the direction of the tray and settings labels in all three languages.
  Toggle **Play sound** and check pin, unpin and opacity cues, including
  after a restart. A step at either limit should be silent.
- With another app holding Win+Ctrl+T, verify the Win+Alt+T fallback.
  Pin a window and lower its opacity to 80%.
  Assign Win+Alt+T to **Increase opacity**. The pin card should name
  that command. Focus the window and confirm Win+Alt+T raises it to 90%.
  Release Win+Ctrl+T and restart PowerKit. Check that both shortcuts work.
- Use a disposable window already set to stay on top or partly transparent.
  Pin it, change its opacity and unpin it. Check that the original settings
  return. Repeat by switching AlwaysTop off on Home and by exiting PowerKit.
  On a test window that temporarily refuses restoration, check that the
  border disappears, the error appears once and restoration finishes after
  the refusal ends. A new launch must start without pins.

### ScreenRuler

- On an interactive ARM64 Windows desktop with Windows App Runtime 2.4+ run
  `cargo test --locked --target aarch64-pc-windows-msvc -p powerkit --bin powerkit shell::ruler_smoke::winui_ruler_toolbar -- --exact --ignored --test-threads=1 --nocapture`.
  The isolated host checks a real secondary WinUI window with hidden settings,
  the DWM corner preference, a synthetic wheel message and temporary notice,
  list expansion, one synthetic row, Escape and reuse. It never takes a
  screenshot or writes to the clipboard. Visually check all four corners
  against a contrasting background as Windows can override the preference.
- On an idle interactive desktop with standard mouse buttons, run separately
  `cargo test --locked --target aarch64-pc-windows-msvc -p powerkit --bin powerkit shell::ruler_smoke::drag::winui_ruler_drag -- --exact --ignored --test-threads=1 --nocapture`.
  This opt-in test briefly moves the system pointer and sends mouse input.
  It checks that the test grip is under the pointer before each press, reads
  the real window bounds twice while dragging, checks the position after
  release and a quick click, and verifies that a right click opens the
  list without moving the grip. It then restores the pointer.
- In a separate process, run
  `cargo test --locked --target aarch64-pc-windows-msvc -p powerkit --bin powerkit shell::ruler_smoke::shell_edges::winui_shell_edges -- --exact --ignored --test-threads=1 --nocapture`.
  Leave the synthetic Home window unobstructed. The diagnostic checks the
  owner of every sampled point and reads two narrow strips of composited
  pixels at the navigation rail and title bar. It checks both directions
  against the visible boundary at default tolerance and saves no images.
- Run the hidden-window check on a Windows desktop with composition enabled
  using `cargo test --locked --target aarch64-pc-windows-msvc -p powerkit-platform-windows ruler::paint::tests::hidden_layer -- --ignored`.
  It submits synthetic frames without capturing the desktop or sending input.
- Start with no tool, press Ctrl+1 twice and verify normal desktop input
  resumes with the bar open. Hold Ctrl+2 and check for a single selection.
  In continuous Bounds drag over a disposable click counter and verify that
  its count stays unchanged. Check the visible cross cursor before pressing.
  Change tools during a drag, then check that the pointer can leave the monitor.
- Measure a single stripe along each display edge, including pure magenta.
  Verify that a fast drag includes its release pixel. Change display scaling
  with the toolbar alone and during measurement. Check for stale pixels when
  crossing monitors, hovering over the bar or cancelling a drag.
- With a high-resolution wheel compare four deltas of 30 with one of 120.
  Changing a different setting should preserve the adjusted tolerance. Use a
  test clipboard owner to hold the clipboard, then check Retry copies the
  original text after moving the pointer and Cancel keeps the session open.
- Launch from Win+Ctrl+Shift+M and the tray after a background start. Settings
  should stay hidden. Check light, dark and high contrast. Check tooltips,
  Narrator names, checked state and Tab order in English, Turkish and Arabic.
  Hover over the dotted grip until its tooltip opens. Press and drag, then
  pause while holding the button. The tooltip should stay hidden throughout
  the drag. The bar should follow immediately and stop on release. Move away
  and hover again to see the tip. Try a quick click without movement,
  then move the mouse. The bar should stay still. Check the mirrored grip in
  Arabic. Right-click the toolbar or press Ctrl+L to toggle the list. At the
  bottom of a display, check the grip position while notices appear and
  disappear and while the list opens upwards. Try dragging between
  monitors with different scaling and dropping under the taskbar. The whole bar
  should fit the work area and reopen at the last drag position. Close from the
  toolbar and verify the tray and settings status.
- From settings start with no tool, switch apps and choose a tool. The frozen
  image should match the newly visible app. Change display layout and verify
  the selected mode and tolerance survive while stale rows and marks clear.
  Ctrl+1 through Ctrl+4 select Bounds, Spacing, Horizontal and Vertical.
  Check one-pixel arrow steps and ten-pixel Ctrl steps at 150% scale. Enter
  starts Bounds and the next Enter copies. Escape during a keyboard rectangle
  cancels it. Test Shift+Enter and Shift+release on each tool. Confirm an
  ordinary spacing click closes after copying. Escape in Bounds must copy
  the kept dimensions, including additional units at the correct scale.
- Check faint edges on a light and a dark surface. At tolerance 30 a consistent
  step between flat surfaces should stop a line, while isolated noise and
  smooth gradients should not. Check lock, suspend and disconnect during
  measurement. Switch apps during a drag and verify the pointer is free.
- Measure duplicate rectangles on different monitors, then switch tools.
  Check that the list retains order, scrolls past five rows, highlights the
  original location even with no tool selected and lets desktop clicks through
  in that case. Check per-row copy and removal, Copy all and Clear all. Closing
  and reopening must start with an empty list. Verify successful copies show
  a short confirmation even after closing. Disable the setting and repeat.
- Check the tolerance strip at 0 and 255, Ctrl+0 after a partial wheel step
  and scrolling within the expanded list. Test fixed, outlined and automatic
  ink on dark, light and changing backgrounds, including stationary marks,
  line ends, display edges and continuous capture. Verify saved preferences
  for mode, capture, channel detection, feet, color, style and confirmation.

### ImageResizer

- Image Resizer opens from its tray command, the Windows 11 compact Explorer
  menu, or Show more options. Several selected images open one dialog. Changing
  a size invalidates the preview; Resize stays disabled until every file
  previews without error. Copy mode must not overwrite the source. Replace must
  leave the new file in place and the previous bytes in a `.bak` that is then
  sent to the recycle bin when that succeeds. Confirm the settings page
  filename, JPEG quality, fallback encoder, PNG interlace, TIFF compression,
  metadata removal and keep-date, then launch again with those
  values still saved. With Developer Mode on, the compact command appears after
  registration; Explorer may need a restart. If registration is rejected, the
  classic verb still opens one dialog for the whole selection.

### MediaRenamer

- MediaRenamer: work only on copies of test media, never on originals. Add
  files, a folder (with and without subfolders) and dropped items; confirm HEIC
  plus Live Photo MOV pairs and `.xmp`/`.aae` sidecars stay one row, that RAW
  and missing-codec files show their state, that OneDrive online-only files are
  listed as such and not downloaded, and that two photos from the same second
  get the sub-second or `_1` suffix. Rename, then Undo from History; kill
  PowerKit during a large rename and confirm the next launch shows the batch as
  interrupted with Undo for what was renamed. From Explorer, select many files
  and a folder in both menus with unapplied rows open: one confirmation, one
  combined preview.

### PowerStore

- Open PowerStore: the last saved list appears at once and the managers
  refresh in the background; a manager that is not installed is not shown.
  Filter by text, source, status and scope, and sort by name, id, install
  date and last update; updates stay pinned above installed apps. Open
  Discover, search, and confirm results use the same table.
- Install, update and uninstall one small package per available manager
  (WinGet through the helper program, and Scoop, Chocolatey, npm, pip, Cargo,
  .NET tool, PowerShell or vcpkg where installed). Queue several operations:
  they run one at a time, and cancelling one leaves the rest queued. Record
  which managers were exercised.
- The Package Info, History and Settings drawers open from the trailing edge
  and close on a click outside. Switch a manager off in Settings: its
  packages leave the list. Export the list and import it again.
- Tray submenu: the status row and count, "Update all" (enabled only with
  updates), "Check for updates" and "Open PowerStore". After a periodic check
  finds new updates, the notification opens PowerStore when clicked.
- Still open (see [PowerStore design](power-store.md#open-questions)): an
  `msstore` install, installers that raise UAC, cancel after an external
  installer window has appeared, and WinGet activation inside an installed
  MSIX.

### PowerMouse

- PowerMouse, generic layer (any mouse; record the model and connection):
  after signing in, saved bindings work without opening PowerKit. Middle,
  Back and Forward each as single action, hold down (a held shortcut such as
  push-to-talk stays down until release), long press (short and long) and
  hold-and-swipe (the cursor stays still; a slow 50 px swipe fires once).
  Horizontal scroll fires once per uninterrupted scroll. Typed text with
  Turkish characters, a workflow with a pause, a recorded shortcut. The
  vertical wheel is never changed by PowerMouse; the Scrolling and pointer
  tab's link opens Windows mouse settings. F13–F24 from a device that sends them.
  The tray item switches PowerMouse off and on. With an elevated window in front, buttons keep their
  own function; back in a normal window, remapping returns. Lock and unlock,
  sleep and resume, and switch to another user and back: remapping stops
  while away and returns. Exit while a mirrored button is held: nothing stays
  pressed. Precision touchpad: note whether horizontal scrolling and
  three-finger middle click are remapped.
- PowerMouse Actions Ring: open it from a bound button; hover highlights a
  slot; a click runs the slot's action in the application underneath, which
  keeps focus; the centre, outside, Esc, a right click and 10 s close it;
  opening it again while open closes it; at a screen edge it stays inside the
  work area; on a 150 % monitor labels stay legible.
- PowerMouse with MX Master 4 (Bluetooth; Logi Options+, OpenLogi and MX4Lite
  not running): the page shows the device, connection and battery. Gesture
  button, mode shift button and haptic panel each with a single action and
  with hold-and-swipe (device movement, no cursor travel); an unbound button
  keeps its own function. DPI presets and "keep" change and stop changing the
  pointer speed; wheel mode ratchet, free spin and SmartShift; high-resolution
  scrolling. Thumb wheel bound in one direction stops side scrolling and
  fires once per turn; check left and right are not swapped. Haptic tap, Next
  DPI, and Easy-Switch to a second paired computer and back. Mouse asleep,
  then woken: bindings and settings return. With MX4Lite or Options+ started,
  the page names it and the buttons return to the mouse. A tray notice at
  15 % battery.

### Recovery, upgrade and uninstall

- PowerKit recovery: with the packaged build running for over a minute, end
  `powerkit.exe` abnormally (Task Manager's "End task" is a normal end and
  does not count; a crash does) and confirm PowerKit returns within about
  ten seconds with PowerMouse working.
- Upgrade between two installed versions; preserve display, sound, hotkey,
  frame preferences, ScreenRuler settings and Image Resizer preferences, and start AlwaysOn, AlwaysTop and ScreenRuler off.
- Upgrade the installed MSIX with a newer test package while AlwaysOn runs and
  verify the session is not force-restarted.
- Install and uninstall a local self-signed test MSIX before Store submission;
  confirm the Windows App Runtime dependency is declared rather than
  redistributed and that PowerStore's WinGet worker still connects.
- After Store publication, verify Store install/update and winget against the Store
  package. Do not treat GitHub Releases as a product install path.
- Uninstall and verify app process, shortcuts and registration are removed.
  User preferences intentionally remain outside the installation root.

Keep other sleep blockers off when measuring sleep behavior. Record native versus
emulated architecture, Windows build, source revision and observed outcome.
A result applies to the revision it was observed on; do not present it as
evidence for a later build. The design documents list what has been verified
for [PowerMouse](power-mouse.md#verification-status) and
[PowerStore](power-store.md#winget-com-integration).

## Common issues

- Raw development executable: Store/winget updates apply only to a Store-installed
  package. Local unpackaged builds do not receive product updates.
- Local MSIX: sign with the self-signed test certificate and trust it in
  LocalMachine\TrustedPeople. Store packages are re-signed by the Store and will
  not share identity with that test install.
- Missing Windows App Runtime 2.4+ on unpackaged developer builds: PowerKit
  reports the requirement and exits instead of staying tray-only; an Explorer
  Image Resizer launch shows the same report and resizes nothing. Install the
  runtime or use a packaged Store/test MSIX that declares the dependency.
- Power request testing: timers, Windows sleep settings and other apps affect observations.
