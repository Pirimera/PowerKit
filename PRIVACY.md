# PowerKit privacy notice

[Türkçe](docs/privacy-tr.md) · Updated 17 December 2026

Piri Medya publishes PowerKit for Windows. You can use it without a PowerKit
account. The app processes files, screen pixels and input on your computer. It
does not send these to Piri Medya for analytics or advertising. Some tools
contact online services, including during background update checks.

## What the tools access

- **Always On** uses power and session status to keep your computer awake. If
  you link a session to an application, it checks the selected process and
  displays its name. **Always Top** identifies windows and reads their titles
  and icons to let you pin and manage them. PowerKit does not restore active
  sessions or pinned windows after restarting.
- **Screen Ruler** reads screen pixels in memory during measurement. This can
  include sensitive content visible on your displays. PowerKit does not save
  screen captures or measurements to disk. Results can be copied to the Windows
  clipboard, where your clipboard history and sync settings apply.
- **Media Renamer** reads the files and folders you add, including matching
  companion files. It uses paths, timestamps and camera information to suggest
  names. Details can show additional metadata, including GPS coordinates
  embedded in a photo. The tool changes names when you confirm. It does not
  upload your media or rewrite its contents. If you choose a shared or synced
  folder, your file service may propagate those changes.
- **Power Mouse** is off by default. When enabled, it processes mouse events,
  relevant keyboard events and connected device information to apply your
  mappings. A supported mouse can report its model, connection, hardware
  identifiers, settings and battery level. Text actions type your saved text
  into the active app. PowerKit also processes shortcuts you register or record.
- **Power Store** reads installed software names, identifiers, sources,
  versions, installation dates and paths where available. It uses these details
  to list software, check for updates and perform the operations you request.
  Exported package lists can contain installation options. Review them before
  sharing.

## When PowerKit connects to other services

**Package searches and updates.** Power Store is enabled by default. While
PowerKit runs, it normally starts checking for updates after one minute and
repeats every six hours. Opening Power Store or refreshing the list can trigger
another check. Enabled package managers can send package identifiers, versions
and search terms to their configured sources. Searches that include pnpm or Bun
send the query to the public npm registry. Filtering the installed list is
local. Power Store does not install updates automatically.

Package installation and manager setup can contact Microsoft Store, WinGet,
GitHub, package registries and software publishers. Your selected tools and
installers may use their own settings, accounts and logs. Their providers'
privacy practices apply. Microsoft Store handles updates to PowerKit itself.

**Images.** Power Store can download a public UniGetUI icon index from GitHub
and match package names on your computer. Image servers can infer the relevant
package from a logo request. In Power Store settings, turn off **Download
package logos** to stop new requests through this index. It is on by default. A
download already in progress may finish. WinGet logo links are handled
separately and can still be used, including links over unencrypted HTTP.

Power Mouse can download pictures of a recognized mouse from OpenLogi or
jsDelivr. The request uses a model-specific image path. It does not include the
mouse's serial number.

Online services can see your IP address, the requested resource and standard
request information. Links you open, Windows diagnostics and third-party
services are subject to those providers' settings and privacy notices.

## Your data and controls

Turn individual tools off on **Home**. To stop scheduled package checks, turn
off Power Store. Its settings also let you disable individual managers and
adjust the check interval. Closing the main window can leave PowerKit running in
the tray. Choose **Exit PowerKit** to quit.

PowerKit keeps data under `%LOCALAPPDATA%\PowerKit` in your Windows user
profile. These files rely on Windows access controls. PowerKit does not
separately encrypt them. Avoid saving passwords or other secrets in text actions
or installer arguments. Review command output before copying or sharing it.

- `settings.txt` holds preferences, including shortcuts, text actions, selected
  program paths and saved installer options.
- `media-renamer-history.txt` keeps up to 50 recent batches, including old,
  temporary and new paths, file sizes and times, for recovery and undo.
- `power-store-history.txt` keeps up to 200 operations with results and up to 4
  KiB of output per operation. Output can include account names and file paths.
  `power-store-installed.txt` stores the most recent package list.
- `icons`, `icon-database.json` and `mouse-assets` cache images and the icon
  index.

You can inspect these files in File Explorer and clear each tool's history with
**Clear history**. Clearing rename history removes the ability to undo those
batches. After exiting PowerKit you can remove individual data files or caches.
Settings and caches may be recreated when you use the app again. The folder can
remain after uninstall. Check the `Tools` subfolder first, as it can contain
software you installed, such as vcpkg. Files you exported elsewhere and other
programs' records are managed separately.

## Contact

For privacy questions or requests about your information, contact Piri Medya at
[powerkit@pirimera.com](mailto:powerkit@pirimera.com). If you email support, the
recipient receives your email address, message and any attachments you choose to
send.
