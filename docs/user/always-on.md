# AlwaysOn

[User guide](README.md) · [Türkçe](tr/always-on.md)

AlwaysOn keeps Windows awake during a download, a presentation or a build.
The display can still turn off unless you select **Keep the display on too**.

## Start and stop

Open **Always On** and choose a mode. The card at the top shows the current
mode, power source, battery level when available and display behavior. For a
timed session it also shows the time left and the local end time. Choose
**Stop** to let Windows follow its normal power settings again.

| Mode | How to use it |
| --- | --- |
| Indefinite | Keep the computer awake until you stop the session. |
| Presets | Pick 30 minutes, 1 hour or 2 hours by default. In **Presets (min)** you can enter three different whole numbers from 1 to 5999. This changes the page and tray choices without changing a running timer. |
| Custom interval | Set 1 minute to 99 hours 59 minutes. The default is 4 hours. Changing this value restarts a running custom interval from the time of the edit. |
| Keep awake until | Choose a time and optionally a date, then select **Start**. The card is marked **Active** while this mode runs. |
| Keep on while an app runs | Click the app's window first, then select **Bind to last app**. The active card shows the linked app. AlwaysOn checks every five seconds whether its process has exited. |

The **Always On** tray menu also lets you start a duration, keep the computer
awake indefinitely, link an app or stop. It shows a scheduled end once set.
Disabling the tool on **Home** stops it and blocks new sessions, including
command-line requests. Turn it back on there to start another session.

### Shortcut

**Win+Ctrl+Shift+A** stops the active session. Press it again to start a
fresh countdown for the original duration, without extensions. A custom
interval uses its current saved length. A command-line duration keeps its
exact length and leaves the saved custom interval alone.

A scheduled end and an app link cannot be restarted by the shortcut. It
uses the last interval or indefinite mode from this run of PowerKit, or
starts an indefinite session if neither has been used. Change the keys in
**Toggle shortcut**.

## Extend a timer and get a warning

- On the session card, add **15**, **30** or **60** minutes. If your
  **Extension (min)** setting differs from all three, it appears here too.
  Extensions move the end of the current timer.
- **Warn before ending** is on by default. Set **Warn before the end (min)**
  from 1 to 60 minutes. The default is 5. A timer that starts with that
  much time or less skips the warning.
- Click a warning or use the tray's extend action to add **Extension (min)**,
  a whole number from 1 to 5999, initially 30. A warning belongs to one
  deadline. Stopping, replacing or extending the timer invalidates that
  warning. A later deadline can get a new warning.
- Notifications require the tray icon. If it is hidden, enable **Settings**
  > **Show system tray icon**. The page controls work without the icon.

## Power conditions, sleep and local time

- **Only when plugged in** blocks starts on battery and stops the session
  if you unplug. **Stop when battery falls below** sets a battery-only limit
  in 10% steps up to 90%. Set it to 0 to turn it off. The card explains
  automatic stops caused by power conditions, a timer ending or an app exit.
- Locking the computer lets the display turn off while Windows stays awake.
  On unlock, AlwaysOn keeps the display on again if you selected that option
  and the session is still active.
- AlwaysOn prevents idle sleep. You can still put the computer to sleep or
  close the lid, and screen savers still work. Time asleep counts toward a
  timer. On wake, AlwaysOn checks the end time, linked app and power conditions.
- A time without a date uses the next occurrence, usually tomorrow if the
  time has passed. An explicit date and time must be in the future. A
  daylight saving change can skip a local time or repeat it. Choose another
  time if yours is skipped. For a repeated time, the first occurrence still
  in the future wins.
- A scheduled end keeps the selected local date and time when the clock or
  time zone changes. If that time has passed or no longer exists, the session
  ends. A countdown keeps its original duration.

## From the command line

Run one request at a time. Use 24-hour local time in `HH:MM` or
`YYYY-MM-DDTHH:MM` format.

```powershell
powerkit --always-on on              # indefinitely
powerkit --always-on 90              # for 90 minutes
powerkit --always-on-until 18:30     # the next 18:30
powerkit --always-on-until 2030-06-15T18:30
powerkit --always-on-pid 1234        # while process 1234 runs
powerkit --always-on-parent          # while the process that launched this command runs
powerkit --always-on off
```

Use a positive whole number of minutes. Larger durations are capped at 5999
minutes. The parent process may be your terminal's shell. Ending the linked
process stops AlwaysOn and leaves PowerKit running.

A command starts PowerKit in the background or passes the request to the
running copy. A successful handoff means the request was queued. Power
conditions and process availability are checked when it runs. A malformed
request, a disabled tool blocking a start or a failed handoff reports an
error. You can still issue `--always-on off` when the tool is disabled.

## What PowerKit remembers

PowerKit saves your preferences. It always starts with AlwaysOn off unless
you explicitly request a new session. It never restores a previous timer,
app link, scheduled end or shortcut mode. To check the active power request,
run `powercfg /requests` as administrator and look for **PowerKit AlwaysOn**.

Physical sleep and wake, unplugging, battery drain, lock and unlock,
notification delivery and a Store update during a session have not been
verified by hand for this change.
