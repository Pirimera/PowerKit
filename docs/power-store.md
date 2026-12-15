# PowerStore design

PowerStore supports WinGet, Scoop, Chocolatey and the developer CLIs (npm,
pnpm, Bun, pip, Cargo, .NET Tool, Windows PowerShell, PowerShell 7, vcpkg). The
Power Store workspace (installed table, expandable catalogue and activity,
settings and details drawers) loads package lists on a worker thread
and runs a serial install / upgrade / uninstall queue. WinGet uses the
`powerkit-winget-worker.exe` Packaged COM child; other managers run as CLI children
off the UI thread (cancel ends the process tree). Opening Power Store (or returning
to it) keeps the last Installed list on screen and refreshes managers in the
background. The latest accepted Installed list is also saved to
`power-store-installed.txt` beside the settings file, so a cold start first shows
that saved list (read on the list worker) with a fixed status line and progress
indicator while the managers answer. A failed background refresh leaves the
previous rows in place. Missing managers are hidden from catalogue searches
and listed as "not installed" in Settings. Partial list success is allowed. Developer CLIs cover **global/user tools only** (no project
`node_modules` / venv / crate path trees). ARP-only installed rows stay visible
with source `local`. What has and has not been verified is listed under
[WinGet COM integration](#winget-com-integration) and
[Open questions](#open-questions).

PowerStore is a PowerKit tool that discovers, installs, updates and removes
software through existing Windows package managers. It is inspired by
[UniGetUI](https://github.com/Devolutions/UniGetUI) (MIT), but it is not a port:
it is written in Rust on PowerKit's own app window, WinUI 3 settings shell and
settings writer. No code is copied from UniGetUI.

The page, tray, periodic check and end of a successful batch use a shared
inventory request. A check can reuse an active read. A refresh or mutation
that invalidates it advances the generation and schedules a single follow-up.
The session processes operation completion before list replies on each tick.
An obsolete reply cannot change the rows, time, count, notification or cache.
The first successful empty list reports zero updates. A missing check result
remains unknown. Catalogue searches have their own generation and cancellation.

## Scope

In the first release:

- Search packages, show manifest details and install.
- List installed packages and uninstall.
- List available updates; update one, a selection or all.
- Skip a specific version or ignore all updates for a package.
- Per-package install options (scope, architecture, version, extra installer
  arguments), reused for later updates of that package. The options editor shows
  only the fields the package's manager honors: scope and architecture (WinGet),
  version (WinGet, Scoop, Chocolatey, pip) and extra arguments (WinGet, Chocolatey).
  A manager with none of them has no options section.
- Export and import a package list.
- Operation history with bounded logs.
- Periodic update check with a notify-area count and a toast. Updates are never
  installed automatically.

Not planned for the first release: automatic updates, cloud backup or Gist sync,
shortcut management, package share links, a CLI/IPC automation surface, a TUI,
portable mode, extensions (agent skills, git repositories) and a mandatory
third-party icon CDN (remote logos are optional and can be switched off).

## Package managers

Each command-line manager has its own adapter module under
`crates/app/src/controller/power_store/managers/`, and `managers/mod.rs` is the only
place that dispatches to them. The adapters reach the machine through the
`Programs` port (find a program, read an environment variable, run a program);
WinGet joins the same fan-out as the platform's native package service. The pages, queue and
persistence do not depend on how a manager is reached. Per-manager facts that the
UI needs (source name, install hint, which install options it honors) live as
methods on `ManagerKind` in `crates/core/src/power_store/manager.rs`.

| Managers | Transport |
| --- | --- |
| WinGet (`winget` and `msstore` sources) | WinGet COM/WinRT API |
| Scoop, Chocolatey | CLI with structured output where available |
| npm, pnpm, Bun, pip, Cargo, .NET Tool, Windows PowerShell, PowerShell 7, vcpkg | CLI |

The WinGet API (`Microsoft.Management.Deployment`) avoids parsing localized
console output and reports typed progress. Other managers have no comparable
API; their adapters must pin the command shapes they rely on, prefer JSON
output, and treat unparseable output as an operation error rather than guessing.

A manager that is not installed is hidden from the pages and shown as "not
installed" in PowerStore settings. An enabled manager with automatic detection
can offer a reviewed setup. The settings list and details share the same plan.
A disabled manager or a missing custom path never silently changes to a new
installation. Windows PowerShell is built in.

Manager setup uses typed, fixed targets. The controller revalidates the review
and the pending operation, and the Windows worker checks the program again
before dispatch. History retries rebuild the plan and request approval again.
Queue, progress, cancellation and the post-batch inventory check are shared
with normal operations. Each successful or interrupted setup also triggers a
program probe. Child processes see newly added machine and user PATH entries
without changing the PowerKit process environment. Registry strings end at
the first NUL. The session tracks each undetected manager separately.

- The [App Installer](https://apps.microsoft.com/detail/9nblggh4nns1) handoff
  opens the Store. The WinUI-free worker checks COM activation for up to three
  minutes. Opening the Store never counts as a successful installation.
- The WinGet worker uses the exact IDs in `ManagerSetup::package_id` for npm,
  standalone pnpm (`pnpm.pnpm`), Bun (`Oven-sh.Bun`), pip, Cargo, .NET tools,
  PowerShell 7 and [Chocolatey](https://docs.chocolatey.org/en-us/choco/setup/).
  Chocolatey below 2.0 uses its own upgrade command.
- [Scoop](https://github.com/ScoopInstaller/Install) verifies the installer
  against a pinned SHA-256 before invoking Windows PowerShell. Update the
  commit and digest together. [vcpkg](https://learn.microsoft.com/vcpkg/get_started/get-started)
  checks the cloned tag against a pinned commit before bootstrapping. A
  completed installation moves to the user's PowerKit Tools directory only
  if the destination is free. Both flows retain the system script policy.

Managers are identified by their icon in the settings drawers and the Source
column. The icons are in `brand/package-managers/`, embedded by
`window/manager_icon.rs`; most are unmodified copies of UniGetUI's (MIT) PNGs, and
npm uses the npm organization avatar because UniGetUI's npm icon is the Node.js
logo. pnpm and Bun use their official artwork.
The [asset notes](../brand/package-managers/README.md) record the
upstream commit, license notice and trademark information. Windows PowerShell
and PowerShell 7 share one icon. These embedded manager logos remain visible
when the user disables the optional icon database. Replace or add icons only
with assets whose license has been checked.

Each manager has a switch and a details button in the settings drawer.
The detail view shows the program path, version and a manual installation
link or command when available. A background probe runs when the drawer
opens or the program or switch changes. Disabled managers are located
without running them. A custom executable replaces PATH discovery. For pip,
choose either pip or an interpreter that runs `-m pip`. PowerStore reports
a missing custom file and offers to restore automatic detection.
WinGet has default scope and architecture settings. vcpkg has a default
triplet. Defaults apply only when a package has no value of its own, so the
options editor never freezes a manager default into a package. The WinGet
architecture restricts the installer choice (WinGet already prefers the native
architecture), so a package without a matching installer fails to install; the
vcpkg triplet is appended to a package name that carries none (`fmt` becomes
`fmt:arm64-windows`). The settings drawers show a
badge under each manager's name that says only whether it is installed
(installed, not installed, too old); the on/off state is the switch itself. A
switched-off manager is still located so the badge stays truthful (a file lookup,
the WinGet `winget` alias on PATH), but it is never run (WinGet's COM child is not
started, Chocolatey's version is not queried), is excluded from
list, Discover, update checks and counts, and its queued operations fail as
unavailable. If every manager is off the list is empty, not an error. Workers read
these settings through `Managers::configure`, which the UI thread
calls with the preferences at startup and after every save. Extra arguments stay
per-package; per-source toggles (for example `msstore`) and per-manager argument
overrides are not offered.
If App Installer / WinGet is missing or too old for the linked winmd, treat
WinGet as unavailable the same way (no crash, no silent CLI fallback). Chocolatey
below 2.0 is marked as too old and offers an update. The `list` and
`outdated` formats used here require Chocolatey 2.0 or later.

## Scoop and Chocolatey CLI

- **Scoop:** installed apps from `scoop export` JSON; updates by comparing each
  app's bucket manifest `version` to the installed version (no fragile `scoop
  status` table parse); Discover walks local `buckets/*/…json` for name /
  description matches; details read the bucket manifest; operations use
  `scoop install|update|uninstall` with `CREATE_NO_WINDOW`. Every Scoop package
  uses the source `scoop`; the bucket lives in the id: `main` packages keep the
  bare name, others read `bucket/name` (`java/microsoft-jdk`), which is also the
  form `scoop install` takes.
- **Chocolatey:** `choco list|outdated|search --limit-output --no-progress
  --no-color` pipe-delimited rows; operations use
  `choco install|upgrade|uninstall -y --no-progress`; source is the fixed label
  `chocolatey`. Details are best-effort from an exact search row.
- Shared spawn/cancel lives in the platform crate's `cli_process.rs`, the Windows
  form of the `Programs` port. Each child joins a Job Object,
  so cancel and timeout terminate the processes it started too (`.cmd` shims run
  through `cmd.exe`); the job is not kill-on-close, so a finished install may
  leave processes it started on purpose. Stdout and stderr drain on separate
  threads, so a chatty stderr cannot stall the child. Query stdout must be
  complete and fit in 16 MiB. Operation output and stderr retain up to 256 KiB
  per stream while the readers keep draining the pipes. List, search, details and
  probe calls (including the WinGet worker child) are bounded by
  `QUERY_TIMEOUT` (5 minutes) and then fail instead of loading forever;
  install, update and uninstall have no time limit and rely on cancel. A
  grandchild that started before the job assignment and keeps a pipe open is
  waited for only a 2-second grace period. Catalog fan-out is
  `managers/mod.rs`: merge the native service's results with Scoop/Chocolatey
  when present.
- Unit tests cover Scoop export JSON and Chocolatey `-r` row parsers without a
  live Scoop/Chocolatey install. On the ARM64 development machine Scoop is
  present and Chocolatey is not, so Chocolatey has only been seen in its
  "not installed" state.

## Developer CLI managers

Global/user-scope only. Shared spawn/cancel remains `cli_process.rs`.
`managers/queries.rs` permits one read at a time per manager across listing,
discovery, details and probes. Different managers can run concurrently.
Results merge in a fixed order. Starting another search cancels superseded
catalogue work without cancelling installations. Chocolatey checks its version
inside its listing job, once per list.

The process port exposes exit code, stdout and stderr separately.
`npm outdated` and `pnpm outdated` accept exit code 1 only with valid, nonempty
update data. A failed npm, pnpm, Bun or pip comparison keeps installed rows
unchecked. Bun's global list and update table are parsed separately. Empty
global installations skip the outdated command.

| Manager | List | Updates | Discover | Ops |
| --- | --- | --- | --- | --- |
| npm | `npm list -g --depth=0 --json` | `npm outdated -g --json` | `npm search --json` | `npm i\|update\|un -g` |
| pnpm | `pnpm list -g --depth=0 --json` | `pnpm outdated -g --json` | public npm registry | `pnpm add -g` / `update -g --latest` / `remove -g` |
| Bun | `bun pm ls -g` | `bun outdated -g` | public npm registry | `bun add -g` / `update -g --latest` / `remove -g` |
| pip | `python\|py -m pip list --format=json` | `list --outdated --format=json` | exact `pip index versions <id>` | `install` / `install -U` / `uninstall -y` |
| Cargo | `cargo install --list` | no auto-outdated; Update = `--force` | `cargo search` | `install` / `install --force` / `uninstall` |
| .NET Tool | `dotnet tool list -g` | Update = `dotnet tool update -g` | `dotnet tool search` | `tool install\|update\|uninstall -g` |
| Windows PS / PS 7 | `Get-InstalledModule \| ConvertTo-Json` | no gallery poll on list | `Find-Module` JSON | `Install\|Update\|Uninstall-Module` |
| vcpkg | `vcpkg list` | Update = reinstall | `vcpkg search` | `install` / `remove` |

Each discovery request owns a `managers/js_registry.rs` search. Enabled,
available pnpm and Bun share one cancellable public npm registry query
for the search text. npm uses its configured CLI registry. Details use
`npm view`, `pnpm view` or `bun info` with the selected program. The optional
`live_registry_search_returns_typescript` test exercises the public endpoint.
pnpm child processes receive a PATH that includes their global command
directory, without editing the user's environment. The public registry
notice follows the current draft source. JavaScript version comparisons
use SemVer precedence. Invalid values leave update status unchecked.

Only discovery groups JavaScript rows by exact registry name, including
the scope. Each option keeps the source's own version and package key.
An installed option takes precedence. An explicit change transfers a check
mark only to an eligible target. A manager becoming unavailable clears that
selection. Installed packages, jobs, history and transfers keep separate
manager keys. Package operations reject paths, flags and version selectors.

Parser fixtures live in `crates/core/src/power_store/tests.rs` and
`crates/core/src/power_store/global_js.rs`. The hand-run probe
`probe_lists_packages_from_the_installed_managers` lists packages and versions
from the managers installed on the machine; vcpkg and Chocolatey have not been
exercised that way.

## WinGet COM integration

Evidence: unpackaged native `aarch64-pc-windows-msvc` probe against
`Microsoft.DesktopAppInstaller` 1.30.300.0 on Windows 11 ARM64, using
`Microsoft.WindowsPackageManager.ComInterop` 1.29.380.

- `windows::Management::Deployment` in the `windows` crate is the MSIX
  deployment API, not WinGet. WinGet requires bindings generated from
  `Microsoft.Management.Deployment.winmd`.
- Generate bindings at build time with `windows-bindgen` (`--in default` plus
  the winmd, filter `Microsoft.Management.Deployment`). Link `onecoreuap`.
  Depend on `windows-core`, `windows-collections` and `windows-future` at the
  versions that match the pinned `windows` crate.
- Activate with `CoCreateInstance(..., CLSCTX_LOCAL_SERVER)` against the
  documented CLSIDs (for example PackageManager
  `{C53A4F16-787E-42A4-B304-29EFFB4BF597}`). The server is Packaged COM hosted
  by App Installer; the same path works for unpackaged callers.
- Ship `Microsoft.Management.Deployment.winmd` next to the running process
  image (and in the MSIX package root beside the executable). Without it,
  marshaling fails with `0x80073D54` (proxy registration not found). build.rs
  copies it beside development builds and `scripts/Package.ps1` stages it in the
  package root; PowerStore reports it as unavailable when the file is missing.
  The NuGet package marks this as out-of-proc /
  `FactoryLinkage=none`; PowerKit does not need the optional in-proc
  `Microsoft.Management.Deployment.dll` for the agreed model.
- The NuGet package is MIT (`license` expression MIT; upstream
  [winget-cli](https://github.com/microsoft/winget-cli) is MIT). Keep the winmd
  as a vendored build input with attribution; do not embed Store or winget
  secrets.
- Never call WinGet COM from the UI process. windows-reactor adds the Windows
  App Runtime framework to the process package graph (`AddPackageDependency`);
  with that graph present every WinGet call fails with
  `Package Microsoft.WindowsAppRuntime.2_<version>_<arch>__8wekyb3d8bbwe not found`
  (reproduced on native ARM64 with App Installer 1.30.300). PowerStore spawns
  `powerkit-winget-worker.exe --power-store-worker <verb> [value]` (a separate
  executable beside `powerkit.exe` that links no UI crate) with `CREATE_NO_WINDOW`
  from a worker thread; the child never bootstraps WinUI, does not inherit the
  graph, and returns tab-separated `P` package lines followed by `OK` or
  `ERR\t<unavailable|operation|cancelled>\t<message>` on stdout (`broker.rs`).
  `details <id> <source>` returns one `D` line with ten manifest fields
  (remote catalog first, then the installed one).
  Operations take `<verb> <id> <source> <scope> <architecture> <version>
  <extra-args> <installed-version> <installed-scope>`. Empty arguments mean
  unset. Installer preferences and the reviewed installation travel separately.
  The operation verbs are `install`, `checked-update` and `checked-uninstall`.
  Older workers cannot silently skip the target checks. Uninstall uses only the
  installed scope, leaving it unset when unknown. A display name alone never
  supplies a registry scope. Conflicting product-code scopes require WinGet
  to identify the scope. An upgrade uses the installed scope unless the
  package has its own explicit override.
  The worker streams `G\t<stage>\t<percent>` lines, leaving percent empty
  when WinGet reports none. A line on stdin or closing the pipe requests
  cancellation. The parent checks before starting the child. The child checks
  again after resolving the package and immediately before starting a change.
  For an operation already in progress the child calls `Cancel()`
  on the WinGet async operation. The child polls the operation status on its
  own thread because `IAsyncOperationWithProgress` is not `Send`.
- Install connects to the row's source catalog (`winget` or `msstore`).
  Upgrade and uninstall require a unique installed match for the reviewed ID,
  source, version and scope. Upgrade also requires `IsUpdateAvailable`.
  For WinGet MSIX identities the app distinguishes Store signatures, verified
  non-Store signatures and unknown ownership. An incomplete enumeration or
  unreadable signature leaves affected rows unverified. The worker repeats
  the ownership check before an upgrade or removal.
- Pin the ComInterop / winmd version deliberately and re-verify after WinGet
  upgrades. Prefer Size/GetAt over `for`/`IntoIterator` on projected WinRT
  vectors; the probe's iterator path hit `E_NOINTERFACE` while indexed access
  succeeded.
- Verified on native ARM64: connecting to the `winget` catalog and listing
  installed packages through a composite local catalog (`winget` + `msstore`),
  both unpackaged and from the worker inside an installed test MSIX.
  Worker-child smoke with the portable `jqlang.jq`:
  install with download/install progress, cancel during download (status
  `cancelled`, nothing installed), upgrade 1.7.1 → 1.8.2 and uninstall, each
  confirmed with `winget list`. Not exercised: installers that raise UAC,
  `msstore` installs, cancel during an installer run, and elevated
  `WinGetServerManualActivation_CreateInstance`.
- On `CLASS_NOT_REGISTERED`, the worker checks for the
  `Microsoft.DesktopAppInstaller_8wekyb3d8bbwe` package family via
  `Windows.Management.Deployment.PackageManager` and returns sentinel
  unavailable codes (`app-installer-missing` / `app-installer-too-old`) that
  the settings status card maps to localized copy. A numeric App Installer
  floor is intentionally not pinned.
- Emulated x64 (`x86_64-pc-windows-msvc` on ARM64 Windows): the worker's
  installed listing and Discover search answered. That is emulation coverage,
  not native x64.

## User interface

PowerStore is a full-pane workspace in the settings shell navigation rail,
displayed as "Power Store". Its header, unified filter/action toolbar and
five-column table header (`CheckBox`, `Application`, `Version`, `Source`,
`Actions`) stay pinned at the top while only the package rows scroll. The rows are
virtualized (`ItemsRepeater` with a lazy source), so only the rows on screen are built:

- The title, live activity summary, one-line status and thin progress indicator
  keep their places across refreshes, selections and failures. Empty, loading
  and unavailable states occupy the body. Errors take priority over transient
  messages until dismissed. History opens the relevant record or diagnostic.
- Last checked shows elapsed whole minutes, hours or days, with the original
  local timestamp in a tooltip. While the page is visible, the existing timer
  updates the label when its unit or count changes. Live checks record UTC.
  The Windows clock converts the saved local minute for older installed caches.
  No extra manager query is needed.
- The installed table groups actionable updates above other packages in the
  All view. Local text filtering matches names, IDs and sources. Source
  checkboxes allow multiple choices, and scope filters by user or machine.
  `PackageTextQuery` normalizes only search text and candidate fields. The
  installed list and history match Turkish dotted and dotless I, Arabic-Indic
  digits and text with or without common Arabic vowel marks. Original keys
  and queries sent to external managers are unchanged.
  Status separates actionable, current, ignored or skipped, and unchecked
  packages. A comparison without a result cannot mark a package current.
  Partial manager failures keep the successful rows and report the failed
  sources. A failed npm, pnpm, Bun, pip or Chocolatey comparison also preserves that
  manager's installed packages. The session carries each manager identity
  separately from its diagnostic text. Shortening a long message for history
  preserves the source list and the distinction between a partial and total
  failure.
- Name, package ID, installed date and updated date support both sort directions.
  Missing dates sort last. The application column header toggles name order.
  Dates combine uninstall registry metadata, installation folder timestamps
  and PowerStore operation history.
- At narrower widths the source, scope and sort controls move to a flyout.
  The status picker replaces the full row of status buttons. Source and then
  version join the application metadata as the available width shrinks.
- **Logos (UniGetUI-style, layered):** (1) Uninstall registry `DisplayIcon`
  when present; (2) otherwise the first HTTP(S) URL from WinGet
  `CatalogPackageMetadata.Icons`; (3) otherwise UniGetUI's public icon database
  (`screenshot-database-v2.json` from the MIT-licensed UniGetUI repository,
  cached daily as `%LOCALAPPDATA%\PowerKit\icon-database.json`), which carries
  logos for Scoop, Chocolatey, npm, pnpm, Bun, pip, Cargo and WinGet packages. Database keys
  follow UniGetUI's `GenerateIconId` and lookup order (`icon_db.rs`):
  `{Manager}.{id}`, the raw WinGet id, then the manager-specific id (WinGet drops
  the publisher or the `MSIX\`/`ARP\` prefix, Scoop drops the bucket and `.app`,
  Chocolatey drops `.install`/`.portable`, vcpkg drops `:triplet` and `[feature]`;
  then lowercase with `_ . space / ,` turned into `-`). Only the `icon` field is
  read and only `https` URLs are used.
  Local icons are extracted on the list worker, so lists appear immediately.
  Database lookup and downloads then run on a separate background loader that
  follows every list load: six parallel downloads (20 s limit each), scaled down
  to at most 96 px, stored as PNG in `%LOCALAPPDATA%\PowerKit\icons` (named by a
  hash of the URL, so a changed URL is a new file) and reused on later starts.
  A failed lookup is retried after ten minutes. The UI thread only reads the
  in-memory cache; logos fill in as they finish. Rows still without an icon show
  the first letter of the name. The Settings drawer toggle (**on by default**)
  controls database lookup and downloads. Session-only fallback URLs stay
  separate from manager metadata. Turning the switch off clears assignments
  immediately and stops pending downloads. An in-flight request can finish
  but late assignments are discarded. Local and WinGet manifest logos remain
  available. Changing the switch requires no package-manager refresh.
  Store API tiles and MSIX `Square44x44Logo` extraction remain open work.
- Source, installed, catalogue and import checkboxes are binary. Only the
  header shows a dash for a partial selection of displayed rows. The WinUI
  checkbox template can leave a dash after clearing. PowerStore covers the
  glyph area when unchecked, keeping the native checkbox and focus outline.
- The header selects or deselects the displayed rows, including those reached
  by scrolling. The 500-row cap applies after filtering and sorting. Selections
  outside that set remain checked and counted separately. Bulk commands and
  their counts use the same eligible subset. Clear selection clears the whole
  current list, including hidden checks. Update visible uses the displayed set.
  The tray's Update all covers all actionable updates.
- Select the package name or Show details in the overflow menu to open the
  inspector. Ordinary rows have no separate details button. Updatable rows
  offer Update and
  Store-managed MSIX rows open `ms-windows-store://downloadsandupdates`.
  The overflow menu and inspector offer Uninstall for eligible packages.
  Store-managed packages and PowerKit are excluded from removal and update.
  If MSIX ownership is uncertain, Refresh lets the user retry verification.
  The row, inspector and selection counts consult the same operation rules.
  Single and bulk uninstall show names, sources, IDs, versions and known
  scopes. Confirmation checks the original set, versions and options again.
  A changed set requires review and cannot include a new package.
- Find packages opens a trailing-edge overlay, on the left in Arabic. The
  panel spans 520–620 DIPs where space permits and fills the pane when
  expanded or narrow. Its query, source, results and selection are independent
  of installed filters. The closed panel retains its search state without
  rebuilding catalogue rows for each application snapshot. Opening details
  keeps results mounted for Back. The editor and result use element references
  to restore keyboard focus. Closing the panel leaves the queue running.
- Package details show supported options. Save and install or Save and update
  validates the draft before queueing. Operations keeps the filterable history
  mounted while the current operation and pending expander appear above it.
  Settings includes manager and display preferences. All labels are
  localized in Turkish, English and Arabic.

The notify-area menu has a PowerStore submenu after the other tools' submenus: a
disabled status row (update count, "no applicable updates", "not checked yet" or
"checking"), "Update all" (enabled only with updates), "Check for updates" and
"Open PowerStore". The root label shows the count, for example
"Power Store (3)".

The first periodic check runs 60 s after start, then every
`power_store_check_minutes` (15 minutes to 7 days; the page steps through 15,
30 min, 1, 2, 3, 6, 12 h, 1, 2, 3 and 7 days). A check lists installed packages
in the worker child; the count applies ignore and skip rules. When
`power_store_notify` is on and the count grows past the last notified value, a
balloon reports it; clicking it opens the Updates section. Nothing is installed
automatically.

## Operations

- Install, update and uninstall share one serial queue. The header opens
  Operations, and package rows show progress or waiting state. Cancellation
  and removal target an operation ID. A stale click cannot affect a different
  package that moved into the same position. Clear pending leaves the running
  item alone. WinGet cancellation may wait for an external installer to finish
  a stage. Shutdown requests cancellation, waits up to two seconds and detaches.
- Cached rows are read-only until a live inventory arrives. Each CLI listing
  captures a session-only program identity. The active Python environment
  is checked even when the launcher path stays the same. An interpreter
  without pip gives way to the next candidate only on confirmed absence.
  Program edits revoke pending work for the affected manager.
- CLI updates and removals re-read the manager's local list on the worker.
  The same executable handles verification and dispatch. A missing, changed
  or ambiguous target stops the operation. PowerShell uses `-RequiredVersion`.
  On ARM64, pnpm and Bun updated a test tool against a loopback registry,
  rejected a stale removal approval and removed the reviewed current version.
- Each queued update or removal carries the installed version and scope along
  with the manager, source and package ID. The session rechecks eligibility
  and identity before starting it. A changed installation invalidates the
  previous approval. A fresh removal review may open when no other review
  or retry lookup is pending. Conflicting or ambiguous requests are skipped.
- History filters by package, operation and outcome. The output expander
  shows the retained log and supports copying it. List diagnostics are scoped
  to the current session. A session sequence identifies expanded rows so two
  identical attempts within one minute can be inspected independently.
  Entries loaded from disk receive nonpositive IDs without changing the
  history file format. History and diagnostics use virtualized rows in the
  existing drawer viewport. A manual retry checks the current package, manager,
  eligibility and options before confirmation. Install retry looks up the
  exact ID on its source off the UI thread without replacing catalogue results.
- All manager calls, network access and process waits run on worker threads.
  Results return to the UI thread as messages; the UI thread never blocks on a
  manager. COM objects stay on the worker that created them unless explicitly
  marshaled.
- Each installer raises its own UAC prompt. PowerStore never runs elevated
  itself and does not keep an elevated helper. If a future need appears for
  admin-context activation, evaluate WinGet's manual activation helper then.
- PowerStore excludes PowerKit's own package from updates and uninstall; the
  Store owns PowerKit updates.
- A pending or running operation must not stop or restart an AlwaysOn session,
  and exit waits for or cancels the running operation before power cleanup.

## Persistence

Display preferences use `power_store_compact_rows` (default false),
`power_store_show_ids` and `power_store_show_dates` (both default true).
Open drawers, queries and selections live only in memory.

Persisted through the existing settings writer: `power_store_check_minutes`,
`power_store_notify`, `power_store_ignore`, `power_store_skip` and
`power_store_option=manager|source|id|scope|architecture|version|extra-args`
(at most 512 option entries; the scope must be `user` or `machine`, the
architecture `x64`, `arm64`, `x86` or `arm`, and every value a single line).
`power_store_manager=manager|enabled|scope|architecture|triplet|executable` stores
only managers that differ from the default (one line per manager; `enabled` is `1`
or `0`; `scope` is empty or `user`/`machine` and only valid for WinGet;
`architecture` is empty or one of the architectures above and only valid for
WinGet; `triplet` is empty or a Windows vcpkg triplet such as `arm64-windows` and
only valid for vcpkg; `executable` comes last
because it may contain `|`, is only valid for CLI managers and is at most 1024
characters on one line). Duplicate or invalid lines reject the settings file like
every other strict key.
Options are reused for later updates of the same package. Operation history is
`power-store-history.txt` beside `settings.txt` (header `powerkit-history=1`,
one tab-escaped line per operation), written through a temporary file and a
rename after each finished operation. It keeps the 200 most recent operations
and at most 4 KiB of log text per operation; the smoke test never loads or
writes it. The queue, search results and update lists are temporary.

`persistence.rs` runs an ordered worker for history reads, appends, clears
and inventory writes. A pending inventory snapshot can be replaced by a newer
one before serialization. A failed history read protects the existing file
until a successful reload or an explicit clear. The UI reports read or write
failures separately from package outcomes. Inventory files keep the
`powerkit-installed=1` header. An `icons\tmanager` line identifies direct
manager URLs. For older files, local icons are retained and network URLs
are deferred until a fresh manager response identifies their origin.

## Export format

Exports use the WinGet `winget export` JSON shape so `winget import` can read
the WinGet part directly. Packages from other managers and per-package options
are stored under a top-level `PowerKit` object in the same file. The product
exports installed packages that WinGet correlates with a catalog (ARP-only rows
cannot be reinstalled) and writes the file through a temporary file and a
rename. A partial export reports manager issues alongside the number written.
Import reads and merges both sections on a worker, preserving file order.
An unsupported PowerKit schema stops import. Invalid or duplicate entries
that are skipped are counted. The preview shows the effective options
for selected entries and flags unavailable managers, existing installations,
invalid options and the 512-entry preference limit. Only eligible selected
rows enter the queue with their reviewed options after any required save
succeeds. Blocked rows remain available for review.

Checked by hand: a `winget export` file with an added `PowerKit` section was
accepted by `winget import --ignore-versions --no-upgrade
--disable-interactivity`; WinGet processed its own packages and did not reject
the unknown property. Import in the product still shows the full list and lets
the user deselect items before anything is queued. Re-check after WinGet
updates in case schema validation tightens.

## Module layout

- `crates/core/src/power_store.rs` and `crates/core/src/power_store/`: pure package model, split by
  concern (`list`, `manager`, `package`, `operation`, `filters`, `preferences`,
  `history`, `parsers`, `escape`, `export`, `constants`); the root re-exports every
  item, so callers use `crate::power_store::Item`. Ignore/skip rules, queue state
  transitions and export parsing/serialization live here. Unit-tested without
  Windows.
- `crates/platform/windows/src/power_store/`: WinGet COM adapter (`winget.rs`, used
  only inside the worker child), the child-process `broker.rs`, the process
  runner `cli_process.rs` and `catalog.rs`, which gives `powerkit_app` its
  `Programs` port and WinGet as the native package service. The CLI adapters
  and the fan-out are `crates/app/src/controller/power_store/managers/`. The
  session in `crates/app/src/controller/power_store/` feeds the settings page
  and tray (lists, selection, periodic checks, details, history,
  export/import) and runs a serial install/update/uninstall queue off the UI
  thread with progress and cancel. `mod.rs` keeps the state and the public
  API. `listing.rs` loads both lists, `selection.rs` indexes installed keys and
  applies the filters, `navigation.rs` handles the drawers,
  `snapshot.rs` projects their state,
  `targets.rs` checks eligibility and confirmations, `operations.rs` runs the
  queue and `problems.rs` retains failures. `logo_loader.rs` loads logos.
  `transfer.rs` handles import and export, and `persistence.rs` orders the
  history and inventory file operations.
  `file_dialog.rs` in the platform crate holds the modal JSON open/save
  dialogs.
- `crates/ui/reactor/src/window/store_page.rs` renders the installed workspace,
  with `store_page/filters.rs` and `store_page/row.rs` for filters and row actions.
  `store_catalogue.rs` renders the catalogue. The `store_drawer/` modules separate
  the inspector, activity and settings panels.
- `third_party/winget/Microsoft.Management.Deployment.winmd`: vendored build
  input (ComInterop 1.29.380). `build.rs` generates bindings into `OUT_DIR` and
  copies the winmd next to `powerkit.exe`; packaging copies it into the stage
  directory.

## Product decisions

- ARP-only installed rows are shown with source `local` (not hidden by default)
  and appear in the source filter after `winget` / `msstore`.
- App Installer / WinGet unavailable status distinguishes **missing** (no
  `Microsoft.DesktopAppInstaller` package family) from **too old / incomplete**
  (package present but Packaged COM returns `CLASS_NOT_REGISTERED`). No numeric
  minimum App Installer version is pinned to the vendored winmd; activation
  success remains the gate, with those two status-card strings for the common
  failure modes. Other unavailable reasons (missing winmd beside the exe, and
  so on) keep their technical detail text.

## Open questions

- The latest queue checks, signature classification, cancellation, icon
  preferences and inventory races have synthetic tests. The earlier WinGet
  smoke runs above predate these changes. Live WinGet matching, changes to
  installed packages, network downloads and Store signature failures have
  not been retested by hand for this revision.

- The revised workspace still needs a live WinUI check of layout, keyboard
  focus and scroll restoration at minimum and wide sizes, high contrast, text
  scaling and Arabic mirroring. The Reactor recording test exercises the
  control tree across languages, window sizes and theme settings without
  launching a native window.

- Microsoft Store policy review for an app that installs third-party software.
  UniGetUI is listed in the Store, but PowerKit's submission still has to pass
  its own review.
- Inside a self-signed MSIX install the worker answered an installed listing,
  but the PowerStore page driving it and an install, update or uninstall were
  not checked there. In a package the Windows App Runtime is a static package
  dependency that the worker child inherits, unlike the dynamic dependency of
  unpackaged builds.
- Interactive physical coverage still open: `msstore` install, UAC-raising
  installers, and cancel after an external installer UI has appeared.

## Later work

1. Interactive `msstore` and UAC installer checks when an operator can
   approve prompts.
2. Optional polish: gallery outdated polling for PowerShell modules, Cargo
   crates.io version compare, and pip broad search if a stable CLI appears.
