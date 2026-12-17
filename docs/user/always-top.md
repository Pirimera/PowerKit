# AlwaysTop

[User guide](README.md) · [Türkçe](tr/always-top.md)

AlwaysTop keeps a window above all the others, so a video, a note or a
terminal stays visible while you work in another application. Any number of
windows can be pinned at once.

## Pin and unpin

| From | How |
| --- | --- |
| Keyboard | Click the window, then press Win+Ctrl+T. The same shortcut unpins it |
| Tray menu | **Keep window on top** pins or unpins the last eligible window you used. A check means that window is pinned |
| Always Top page | **Pin or unpin** does the same |

By default, a colored border sits flush against the pinned window.
The page and tray menu show its title, or the count if several windows are
pinned. When you close a pinned window, the page and the tray icon's tooltip
update automatically.

Pinning a second window leaves the first pinned. Turning off AlwaysTop on
Home or exiting PowerKit releases all pins.

## Pinned windows

Open **Always Top** or choose **Pinned windows** in its tray submenu.
Each row shows a title, an app icon when available and the window's opacity.

- Choose **Show** to bring that window forward, even if it is minimized.
- Use **−** and **+** in a row to adjust just that window. A dash in place
  of a percentage means PowerKit cannot read the opacity. The buttons are
  then unavailable.
- Choose **Unpin** to release one window. **Unpin all** on the page or in
  the tray releases every pin and leaves the windows open.

In a narrow window, hover over an action icon to see its name.

## Adjust window opacity

Click a pinned window. Win+Ctrl+- lowers its opacity and Win+Ctrl++ raises
it in steps of 10 percentage points between 20% and 100%. The tray opacity
commands are available only when **Keep window on top** is checked. If you
switch to an unpinned window, other windows keep their opacity.

Unpinning restores the window's original opacity. If Windows cannot restore
the opacity or the previous always-on-top setting immediately, leave the
window and PowerKit open. PowerKit retries in the background.

## Settings

| Setting | What it does |
| --- | --- |
| Activation shortcut | Pins or unpins the window in front. Default Win+Ctrl+T |
| Increase opacity, Decrease opacity | Defaults Win+Ctrl++ and Win+Ctrl+- |
| Show border | On by default. Turn it off to hide all borders. Windows stay pinned and your other border settings are kept |
| Rounded corners | On by default. Follows the Windows corner preference for each window. Turn it off for square borders |
| Use system accent color | The border takes the Windows accent color. Turn it off to choose a **Border color** |
| Border opacity | 10% to 100%. Default 100% |
| Border thickness | 1 to 32 pixels at 100% display scaling. Default 4 |
| Play sound | Plays a Windows sound when a window is pinned or unpinned and when its opacity changes |

## Good to know

- If a default shortcut is busy, PowerKit tries Win+Alt with the same key.
  A shortcut you assigned to an enabled tool takes priority. Check the
  Always Top page for the active shortcut or a conflict message.
- PowerKit saves shortcuts and border settings. It starts each session
  without restoring pins or window opacity.
- If PowerKit cannot read a window's original opacity settings, it reports
  the problem and leaves them unchanged.
- PowerKit's own windows and the taskbar cannot be pinned.
- A window of an application that runs as administrator cannot be pinned.
- The border is hidden while its window is minimized.

The list, switching between real apps, tray commands, shortcut conflicts,
opacity restoration and border appearance across displays have not been
verified by hand for this change.
