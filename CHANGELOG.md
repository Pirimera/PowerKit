# Changelog

Notable user-visible changes are recorded here. Release dates are added only after
publication; a source version is not proof of a published release.

## Unreleased

## 0.2.0

- Removed Image Resizer from PowerKit, including its Explorer command and
  command-line options. Existing settings for the other tools are preserved.
- ScreenRuler restores the compact toolbar's rounded corners. The bar follows
  the pointer while you drag the dotted grip and stops when you release it.
  The grip tooltip stays hidden during the drag.
  Right-click the toolbar or press Ctrl+L for the session list. Notices and
  the list open above the bar when space below is limited.
- Spacing tools now detect faint, consistent edges between nearby colors.
  A thin theme border separates PowerKit's main pane from its navigation
  rail and title bar even when acrylic colors round to the same shade.
- ScreenRuler releases pointer confinement on focus loss and ends measurement
  on lock, disconnect or suspend. A clipboard retry cannot close a new drag.
- ScreenRuler's WinUI toolbar now lists measurements from the current session.
  Highlight, copy or remove a result, or copy and clear the whole list.
- Use the arrow keys and Enter to measure by keyboard. The toolbar shows
  wheel adjustments to pixel tolerance. Ctrl+0 restores the saved value.
- ScreenRuler adds automatic contrast and outlined lines, plus an optional
  confirmation after a successful copy.
- ScreenRuler measures outermost pixels and the final point of a drag.
  Clearing a tool gives the desktop back. Live measurements keep clicks
  on the ruler, and a busy clipboard lets you retry the same measurement.
- ScreenRuler uses less memory, waits for a tool before capturing the screen
  and handles high-resolution wheels. Displayed and copied units use the
  same precision.
- Fixed a gap between the Always Top border and the pinned window, including
  around rounded corners. A one-pixel border keeps its full visible width.
- Always Top now lists pinned windows with their titles, available app icons
  and opacity controls. Show or unpin a single window from the list. The tray
  submenu opens the list and also lets you unpin all windows at once.
- Hide the Always Top border or switch to square corners. Both preferences
  apply to current and future pins and are saved across restarts.
- The AlwaysTop tray check and opacity commands follow the last eligible
  window you used. Closing a pinned window updates the page and tray tooltip.
  Turkish and Arabic labels now match the direction of opacity changes.
- AlwaysTop retries restoring a window's opacity and always-on-top setting
  if Windows refuses the first attempt. Borders follow display scaling.
- Shortcuts assigned to enabled tools take priority over automatic Win+Alt
  alternatives. If they conflict, the shortcut card names the command that
  uses the alternative.

- AlwaysOn shows the remaining time, local end time, power source and reason
  a session stopped. Stop or extend it from the page, edit the three preset
  durations and choose when to be warned and how much time a click adds.
- Locking Windows lets the display turn off while AlwaysOn keeps the system
  awake. On resume it checks the battery, the linked app and the deadline.
  Earlier notifications can no longer extend a replacement session.
- Use `--always-on-until` for a local end time or `--always-on-parent` to
  follow the calling process. The toggle shortcut remembers a command-line
  duration. Turning AlwaysOn off on Home also blocks command-line starts.

- PowerStore keeps cached packages read-only and verifies the program and
  installed copy again before an update or removal. PowerShell removes only
  the reviewed module version.
- PowerStore now detects alternative pip installations, retains warnings for
  each missing manager and handles padded Windows PATH values. JavaScript
  updates use SemVer. The public registry notice follows the search source.

- PowerStore now manages global pnpm and Bun tools. Search results for the
  same JavaScript package share a manager picker. Installed copies keep
  separate updates, removals and export entries for npm, pnpm and Bun.

- PowerStore settings can install missing package managers and update
  unsupported WinGet and Chocolatey versions. Review the additional software
  before confirming. WinGet setup opens App Installer in Microsoft Store.
  Other installations use the Operations queue and refresh the package list.

- PowerStore rechecks the installed version and scope before removal. If a
  queued package changes, its old approval expires. Ambiguous WinGet matches
  and MSIX packages whose Store ownership is unknown are blocked.
- Older update checks can no longer overwrite a newer package list. PowerStore
  recognizes npm updates reported with exit code 1 and leaves npm and pip
  packages unchecked when comparison data is unreadable.
- PowerStore import shows blocked packages and keeps requested options intact
  when saved preferences are full. Export warns when a manager reports a
  problem. History and package-list save errors are reported separately.
- PowerStore matches Turkish letter pairs and Arabic names without vowel
  marks in the installed list and history. Repeated attempts have separate
  output controls even when the same error happens in the same minute.
- PowerStore cancels superseded catalogue searches and skips rebuilding
  results in a closed panel. Turning off database logos keeps local and
  WinGet logos available.
- Empty PowerStore checkboxes no longer show a stray dash in the source
  filter or package lists. A dash in the header indicates a partial selection.
- PowerStore opens details from package names and the overflow menu. Operations
  shows active work and pending items above history when needed. Last checked
  shows relative time with an exact timestamp on hover. Turkish, English and
  Arabic labels and notifications have been revised.
- PowerStore keeps the installed list in place during refresh and catalogue
  search. Find packages opens an expandable panel with its own results,
  selection and package details. Narrow windows group secondary filters.
- PowerStore counts hidden selections and limits page actions to eligible
  visible packages. Removals require a review of names, sources and IDs.
- PowerStore shows active and pending work in the header. The activity panel
  supports queue cancellation, filtered history, copying saved output and
  manual retry with current options. Failures remain visible until dismissed.
- PowerStore separates unchecked packages from up-to-date ones and reports
  partial manager failures. Settings can change row spacing and hide IDs or dates.

## 0.1.0

First version of PowerKit: seven native Windows 11 tools in one tray application,
for ARM64 and x64, in Turkish, English and Arabic.

- AlwaysOn keeps Windows awake, and optionally the display: indefinitely, for 30, 60 or 120 minutes, for a custom interval, until a chosen date and time, or while a chosen app runs. It has a toggle shortcut, a notice before a timed session ends with a 30-minute extension, power conditions (only when plugged in, stop below a battery level) and `--always-on` command-line control. Every launch starts with AlwaysOn off.
- AlwaysTop pins any number of windows above the others with a colored border, from a shortcut, the tray or its page, and changes a pinned window's transparency in 10% steps. Border color, opacity and thickness, the shortcuts and the pin sound are yours to set. Pins are not saved.
- ScreenRuler measures on-screen pixels from a movable toolbar: a bounds rectangle, or spacing found by edge detection in both directions, horizontally or vertically. A click copies the measurement; extra units, tolerance, continuous capture and the line color are settings.
- ImageResizer resizes one or many images from the Explorer menu, the tray or its page, with four preset sizes and a custom one, fit, fill or stretch, and a preview before anything is written. A copy never overwrites the original; replacing keeps a backup.
- MediaRenamer renames photos and videos in place from their capture time, using a template you can edit. It shows every new name before renaming, keeps Live Photo pairs and sidecar files together, never overwrites a file, and can undo a batch from History, also after a restart.
- PowerStore lists the software installed through WinGet, Scoop, Chocolatey, npm, pip, Cargo, .NET tools, PowerShell and vcpkg in one table, shows available updates, and installs, updates and removes packages one at a time with progress and cancel. It checks for updates in the background and never installs them on its own.
- PowerMouse remaps the Middle, Back and Forward buttons, horizontal scroll and F13–F24 of any mouse to actions, held shortcuts, long presses, hold-and-swipe gestures, typed text or workflows, and adds an Actions Ring of eight slots around the cursor. For an MX Master 4 connected over Bluetooth it also uses the gesture button, mode shift button, haptic panel and thumb wheel, shows the battery, and sets sensor resolution and wheel behavior.
- The settings window has a Home page with a switch for every tool, a page per tool and a Settings page for language, theme, transparency, starting with Windows and the tray menu. The tray menu lists the tools you choose, in your order, with their shortcuts.
- PowerKit is packaged as MSIX for the Microsoft Store, which also delivers updates. Settings are kept in `%LOCALAPPDATA%\PowerKit` and remain after an uninstall.
