# PowerStore

[User guide](README.md) · [Türkçe](tr/power-store.md)

PowerStore lists your installed software and runs installations, updates and
removals through the package managers on your computer. Use the filter above
the table to find an installed app. Choose **Find packages…** to search
online catalogs.

## Package managers

| Manager | Notes |
| --- | --- |
| WinGet | Included with App Installer on Windows. Supports the `winget` and `msstore` sources |
| Scoop | Uses the buckets available to Scoop |
| Chocolatey | Requires version 2.0 or later |
| npm, pip, Cargo, .NET Tool | Lists globally installed tools only |
| Windows PowerShell, PowerShell 7 | Lists installed modules |
| vcpkg | Uses the configured triplet for installations |

Missing managers do not appear in the table. PowerStore settings show the
command or link you can use to install a manager yourself.

## The package table

PowerStore shows the last saved list while it checks the managers in the
background. **Updates available** comes first, followed by **Installed
applications**. A thin progress bar and a brief message below the title
show the refresh status. The filters stay in place as the list changes.

| Control | What it does |
| --- | --- |
| Filter box | Matches an installed package's name, ID or source as you type |
| Sources | Shows packages from one or more selected sources |
| Status | Choose **All**, **Updates**, **Up to date**, **Ignored / Skipped** or **Not checked** |
| Scope | Filters by installations for your account or the whole computer |
| Sort | Orders packages by name, package ID, install date or last update |
| Refresh | Requests an updated list from the managers |

In a narrow window, open **Filters** for source, scope and sorting. Point to
an icon to read its command. **Clear filters** restores the full list.

**Not checked** includes packages whose update status PowerStore cannot
verify. If only some managers respond, you can still use the available
results. If a refresh fails, the previous list stays on screen. Open
**History** from the error message for details.

## Select, update or uninstall

Tick rows to select packages. The checkbox in the table header selects
the rows in the current results. If there are more than 500 matches, the
table shows the first 500. Narrow the list to reach another package.

- Changing a filter keeps your selection. The action bar counts visible
  and hidden selections separately. Each command shows how many visible
  packages qualify for that action.
- **Update**, **Ignore updates** and **Uninstall** act only on eligible
  selected rows in the current results. For example, if you select two apps
  and a filter hides one, only the visible app can appear in the uninstall
  confirmation. **Clear selection** also clears hidden selections.
- With no selection, **Update visible** queues the eligible updates in
  the displayed list. The tray menu's **Update all** covers eligible
  updates across the whole list, including hidden packages.
- To remove one app, choose **Uninstall…** from its **⋯** menu or open
  **Details** and choose **Uninstall**. Review the package names and
  sources before confirming any removal. Cancelling adds nothing to the
  queue. Microsoft Store apps and PowerKit itself cannot be removed here.

## Find and install new software

1. Choose **Find packages…**. A panel opens over your installed list.
   Choose **Expand panel** for more space. In a narrow window it already
   fills the workspace.
2. Enter a name or package ID, choose a source if needed, then press
   **Enter** or choose **Search**. The installed list's filters do not
   affect this search.
3. Choose a package name to see details in the same panel. Use **Back to
   search results** to return to your query, source and selections.
   Starting a new search clears the previous results and their checkboxes.
4. Choose **Install** for one package, or tick several and choose
   **Install selected**. Closing the panel returns you to the installed
   list. Queued operations continue.

A search may return results from only some sources. Use **History** on
the error message to see which requests failed. If there are no matching
uninstalled packages, try another name or source.

## Package details and install options

Choose a package name to see its source, versions and, when available,
publisher, description, license and homepage. Expand **Install options**
to set preferences for this package and its future updates.

| Option | Available for |
| --- | --- |
| Scope (User or Machine), Architecture | WinGet |
| Version | WinGet, Scoop, Chocolatey, pip |
| Extra installer arguments | WinGet, Chocolatey |

Architecture here is a preference for the installer. Choose **Save** to
keep your changes, or **Save and install** or **Save and update** to
apply them now. If a value is invalid, your edits stay in the panel for
correction and the operation does not start.

## Updates

PowerStore checks for updates one minute after PowerKit starts and then at
the interval you set. The tray menu shows the count. You can choose to get
notifications when new updates appear. **PowerStore never installs updates
automatically.**

| Command | Effect |
| --- | --- |
| Skip this version | Hides the offered version. A later version can appear again |
| Ignore updates | Hides updates for this package until you choose **Stop ignoring** |

## Queue and history

Choose the clock or the live operation summary in the header. The same
panel has two tabs.

- **Queue** shows the current operation and the packages waiting behind it.
  Operations run one at a time. Use **Cancel operation** for the running
  item, **Remove from queue** for one waiting item, or **Cancel pending**
  to clear all waiting items and leave the current operation running.
- **History** keeps the latest 200 operations. Search by package name or
  ID and filter by operation and result. Expand **Operation output** to
  read or copy the saved text. PowerStore saves up to 4 KiB per entry and
  marks shortened output. Errors from refreshes and catalog searches are
  available for the current session.

An error stays below the title until you dismiss it with **×**. Choose
**History** beside it to open the related record directly. **Show all
history** returns to the full history.

For a failed operation, choose **Retry**. PowerStore checks the package
and source again. Review the current install options before confirming.
An uninstall needs your confirmation again. If a retry is unavailable,
refresh the list and check that the manager is enabled.

An installer can ask for administrator permission in its own window.
PowerStore itself runs without elevation. Cancellation can take effect
after the installer finishes its current step.

## Settings

Use the gear to open **PowerStore settings**.

| Setting | What it does |
| --- | --- |
| Package managers | Turns managers on or off for lists, searches and update checks. Use the arrow beside a manager to choose its program, the default WinGet scope and architecture, or the default vcpkg triplet |
| Update check interval | From 15 minutes to 7 days |
| Notify about updates | Shows a notification for new updates |
| Compact rows | Reduces the spacing between package rows |
| Show package IDs, Show dates | Controls the extra information in each row |
| Remote package logos | Downloads missing logos from the UniGetUI icon database. On by default and requires a network connection |
| Ignored packages, Skipped versions | Lets you remove a package or version from these lists |
| Export, Import | Saves installed packages to a file or installs selected packages from a file |

PowerStore remembers display preferences after a restart. Open panels,
searches, selections and pending operations are temporary.

The export file uses the `winget export` format so `winget import` can read
its WinGet entries. Packages from other managers and your install options
are stored in a separate section. Export includes only packages a manager
can install again. When importing, leave only the packages you want checked.

## Good to know

- Software listed as `local` has no known package source for updates.
- **Update in Store** opens the Microsoft Store updates page for Store apps.
  PowerKit also receives its own updates through Microsoft Store.
- If WinGet is missing or too old, install or update **App Installer** from
  Microsoft Store.
- PowerStore cannot check for updates to Cargo, .NET Tool, vcpkg or
  PowerShell packages.

The new panel, filtering, confirmation, retry and display flows have not
yet been checked by hand across window sizes, themes, languages and text
scales. Real package changes using these flows, `msstore` installations,
administrator prompts, Chocolatey and vcpkg also await manual verification.
