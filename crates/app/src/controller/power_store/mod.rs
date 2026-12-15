//! PowerStore session: the Installed list, independent Discover drawer, the
//! serial operation queue, periodic update checks, side-drawer state, history
//! and export/import.
//!
//! The session lives on the main thread and is polled by it. Every call that
//! reaches a package manager, the network or a file runs on a worker thread
//! through [`PackageCatalog`], so the main thread never waits on one. Only one
//! install, update or uninstall runs at a time; the rest wait in the queue.
use crate::ports::PackageCatalog;
use powerkit_core::locale::UiLanguage;
use powerkit_core::power_store::CheckAge;
use powerkit_core::power_store::{
    ExportPackage, History, HistoryEntry, HistoryOutcome, InstallOptions, InstalledCache,
    LIST_WORKER_STOPPED, ListMode, ListViewQuery, ManagerKind, ManagerSettings, OperationKind,
    OperationProgress, OperationQueue, PackageDetails, PackageKey, PackageSummary,
    PowerStorePreferences, QueuedOperation, ScopeFilter, SortKey, StatusFilter, available_sources,
    export_document, query_packages_with_availability,
};
use powerkit_core::primitives::UtcTicks;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod discovery;
mod listing;
mod logo_loader;
mod manager_setup;
pub mod managers;
pub use manager_setup::ManagerSetupState;
pub use powerkit_core::power_store::ManagerSetup;
mod navigation;
mod operations;
mod persistence;
mod problems;
mod selection;
mod snapshot;
mod targets;
#[cfg(test)]
mod tests;
mod transfer;

use listing::ListOutcome;
pub use problems::{ManagerIssue, Problem};
pub use targets::Confirmation;
use targets::PendingConfirmation;
pub use transfer::{ImportBlock, ImportRow};

/// Why a catalog call did not produce a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogError {
    /// No package manager could answer: none is installed, or none is switched on.
    Unavailable(String),
    /// The user cancelled the operation.
    Cancelled,
    Failed(String),
}
impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) | Self::Failed(message) => f.write_str(message),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}
impl std::error::Error for CatalogError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagerPresence {
    Available,
    Missing,
    TooOld,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerStatus {
    pub kind: ManagerKind,
    pub presence: ManagerPresence,
}

/// Commands that supplied the accepted inventory. Never persisted.
pub type ProgramMap = BTreeMap<ManagerKind, Arc<powerkit_core::power_store::ManagerProgram>>;

/// Installed rows plus manager presence and Store ownership.
pub struct InstalledList {
    /// A catalog without CLI providers can omit the map.
    pub programs: Option<ProgramMap>,
    pub packages: Vec<PackageSummary>,
    pub managers: Vec<ManagerStatus>,
    pub store_managed: BTreeSet<PackageKey>,
    /// MSIX candidates whose Store ownership could not be established.
    pub store_unverified: BTreeSet<PackageKey>,
    pub issues: Vec<ManagerIssue>,
}

/// What a manager's detail drawer shows about the program behind it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManagerProbe {
    /// The program PowerStore would run; `None` when it cannot be found.
    pub path: Option<String>,
    /// Version reported by the program; `None` when the manager is off or did not answer.
    pub version: Option<String>,
}

/// Runs one install, update or uninstall on a worker thread, reporting progress.
pub type RunOperation =
    Box<dyn FnOnce(&mut dyn FnMut(OperationProgress)) -> Result<(), CatalogError> + Send>;
/// Asks a running operation to stop. Safe to call from the main thread at any time.
pub type CancelOperation = Arc<dyn Fn() + Send + Sync>;

/// An operation ready to run, with the way to cancel it.
pub struct Prepared {
    pub run: RunOperation,
    pub cancel: CancelOperation,
}

/// Whether an icon location is downloaded rather than read from a local file.
pub fn is_http_url(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

pub const MAX_VISIBLE_PACKAGES: usize = 500;
/// Exit runs on the UI thread (also for WM_ENDSESSION), so it only briefly waits for a
/// cancelled operation; the child also cancels on its own once our stdin pipe closes.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);
/// The first background check waits so it never competes with app startup.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Loading,
    Ready,
    Unavailable(String),
    Failed(String),
}

/// Where one package stands in the serial operation queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowOperation {
    Running {
        id: u64,
        kind: OperationKind,
        progress: Option<OperationProgress>,
        cancelling: bool,
    },
    Pending {
        kind: OperationKind,
        id: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageRow {
    pub key: PackageKey,
    /// Choices in a single Discover result. Installed rows keep their own manager.
    pub install_managers: Vec<ManagerKind>,
    /// Queued or running operation for this package; shown on its own row.
    pub operation: Option<RowOperation>,
    pub name: String,
    pub version: String,
    pub available: String,
    pub actionable_update: bool,
    pub installed: bool,
    pub installable: bool,
    pub removable: bool,
    pub ambiguous: bool,
    pub store_unverified: bool,
    pub unchecked: bool,
    pub ignored: bool,
    pub skipped: bool,
    pub selected: bool,
    pub configured: bool,
    /// Delivered by Microsoft Store: no WinGet update count; the action opens Store updates.
    pub store_managed: bool,
    pub scope: String,
    pub install_date: String,
    pub updated_at: String,
    /// PNG logo bytes already prepared by the catalog worker.
    pub icon: Option<Arc<[u8]>>,
}

impl PackageRow {
    fn new(
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
        selected: bool,
        store_managed: bool,
        icon: Option<Arc<[u8]>>,
    ) -> Self {
        let installed = package.version.is_some();
        let ignored = prefs.filters.is_ignored(&package.key);
        let skipped = package
            .available_version
            .as_deref()
            .is_some_and(|avail| prefs.filters.skipped_version(&package.key) == Some(avail));
        // An installed package ahead of the catalog has no newer version to show.
        let available = if installed && !package.update_available {
            String::new()
        } else {
            package.available_version.clone().unwrap_or_default()
        };
        let scope = package
            .scope
            .clone()
            .or_else(|| {
                prefs
                    .options
                    .get(&package.key)
                    .and_then(|opt| opt.scope.clone())
            })
            .unwrap_or_default();
        Self {
            key: package.key.clone(),
            install_managers: Vec::new(),
            operation: None,
            name: package.name.clone(),
            version: package.version.clone().unwrap_or_default(),
            available,
            actionable_update: false,
            installed,
            removable: false,
            ambiguous: false,
            store_unverified: false,
            installable: false,
            unchecked: package.status(&prefs.filters, store_managed) == StatusFilter::Unchecked,
            ignored,
            skipped,
            selected,
            configured: prefs.options.contains_key(&package.key),
            store_managed,
            scope,
            install_date: package.install_date.clone().unwrap_or_default(),
            updated_at: package.updated_at.clone().unwrap_or_default(),
            icon,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationLabel {
    pub id: u64,
    pub key: PackageKey,
    pub kind: OperationKind,
    pub name: String,
}

impl OperationLabel {
    fn new(id: u64, operation: &QueuedOperation) -> Self {
        Self {
            id,
            key: operation.key.clone(),
            kind: operation.kind,
            name: operation.name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpResult {
    Succeeded,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpStatus {
    pub running: Option<OperationLabel>,
    pub progress: Option<OperationProgress>,
    pub cancelling: bool,
    pub pending: usize,
    pub pending_items: Vec<OperationLabel>,
    pub last: Option<(OperationLabel, OpResult)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DetailsView {
    #[default]
    Hidden,
    Loading(String),
    Ready(PackageDetails),
    Failed(String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectorView {
    pub key: PackageKey,
    pub name: String,
    pub version: String,
    pub available: String,
    pub actionable_update: bool,
    pub installed: bool,
    pub installable: bool,
    pub removable: bool,
    pub store_unverified: bool,
    pub store_managed: bool,
    pub operation: Option<RowOperation>,
    pub ignored: bool,
    pub skipped_version: Option<String>,
    pub scope: String,
    pub install_date: String,
    pub updated_at: String,
    pub options: InstallOptions,
    pub details: DetailsView,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DrawerView {
    #[default]
    Hidden,
    Discover,
    Inspector(Box<InspectorView>),
    History,
    Settings,
    /// Detail settings of one package manager, opened from the settings drawer.
    Manager(ManagerKind),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum ActiveDrawer {
    #[default]
    Hidden,
    Discover,
    Inspector {
        key: PackageKey,
        name: String,
        from_discover: bool,
    },
    History,
    Settings,
    Manager(ManagerKind),
}

/// One-shot feedback banner shown on the Power Store page or drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    AppInstallerOpenFailed,
    ManagerNotDetected(ManagerKind),
    HistoryReadFailed,
    HistoryWriteFailed,
    CacheWriteFailed,
    Exported(usize, String),
    PartialExport(usize, String, Vec<ManagerIssue>),
    ExportFailed(String),
    Imported(usize),
    ImportSkipped(usize),
    ImportSchema(u32),
    ImportFailed(String),
    OptionsSaved(String),
    OptionsRejected,
    OperationUnavailable,
    Copied(String),
    /// A background refresh failed, so the rows on screen are the previous list.
    RefreshFailed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateCheck {
    pub count: Option<usize>,
    pub checking: bool,
    pub last_checked: Option<String>,
    pub age: Option<CheckAge>,
}

impl UpdateCheck {
    pub fn last_checked_text(&self, language: UiLanguage) -> Option<String> {
        self.age
            .map(|age| age.label(language))
            .or_else(|| self.last_checked.clone())
    }
}

/// Page requests from the settings shell, applied on the UI thread by the app window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    ResetFilters,
    SetFilterText(String),
    /// Adds (`true`) or removes one source from the multi-select source filter.
    SetSourceChecked(String, bool),
    ClearSourceFilter,
    SetStatusFilter(StatusFilter),
    SetScopeFilter(ScopeFilter),
    /// Picks a key or flips its direction when it is already active (column header).
    SetSortKey(SortKey),
    SetSort(SortKey, bool),
    OpenDiscover,
    StartDiscover {
        query: String,
        source: Option<String>,
    },
    ExitDiscover,
    SetDiscoverSelected(PackageKey, bool),
    SetInstallManager(PackageKey, ManagerKind),
    ClearDiscoverSelection,
    SetSelected(PackageKey, bool),
    SetSelectAllVisible(bool),
    ClearSelection,
    Queue(OperationKind, PackageKey, String),
    QueueSelected(OperationKind),
    Confirm(u64),
    CancelConfirmation,
    Retry(HistoryEntry),
    /// Queues actionable updates that match the current list filters (page "Update all").
    QueueVisibleUpdates,
    /// Opens Microsoft Store's own updates page for Store-delivered packages.
    OpenStoreUpdates,
    IgnoreSelected,
    OpenInspector(PackageKey),
    ToggleHistoryDrawer,
    ShowHistory,
    ShowProblem,
    ShowDiscoverProblem,
    DismissProblem,
    ToggleSettingsDrawer,
    CloseDrawer,
    SaveOptions(PackageKey, InstallOptions),
    SaveAndQueue(PackageKey, InstallOptions, OperationKind),
    SkipVersion(PackageKey, String),
    Ignore(PackageKey),
    Unignore(PackageKey),
    Unskip(PackageKey),
    CopyId(String),
    CopyLog(String),
    DismissNotice,
    /// Next longer (`true`) or shorter check interval.
    StepCheckMinutes(bool),
    SetNotify(bool),
    SetRemoteIcons(bool),
    SetCompactRows(bool),
    SetShowIds(bool),
    SetShowDates(bool),
    SetManagerEnabled(ManagerKind, bool),
    /// Opens one manager's detail drawer from the settings drawer.
    OpenManagerDrawer(ManagerKind),
    RequestManagerSetup(ManagerKind),
    RecheckManager(ManagerKind),
    /// Goes back from a manager's detail drawer to the settings drawer.
    ShowSettingsDrawer,
    /// Opens a file dialog to choose the program a CLI manager runs.
    PickManagerExecutable(ManagerKind),
    /// Goes back to finding the manager's program on PATH.
    ResetManagerExecutable(ManagerKind),
    /// Default install scope (`user` / `machine`) for the manager; `None` is automatic.
    SetManagerScope(ManagerKind, Option<String>),
    /// Default installer architecture (see `ARCHITECTURES`) for the manager; `None` is automatic.
    SetManagerArchitecture(ManagerKind, Option<String>),
    /// Default vcpkg triplet (see `VCPKG_TRIPLETS`); `None` leaves the choice to vcpkg.
    SetManagerTriplet(ManagerKind, Option<String>),
    Export,
    Import,
    SetImport(PackageKey, bool),
    InstallImport,
    ClearImport,
    ClearHistory,
    RemovePending(u64),
    CancelRunning(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub status: Status,
    pub discover_query: String,
    pub discover_source: Option<String>,
    pub discover_open: bool,
    pub discover_status: Status,
    pub discover_packages: Rc<[PackageRow]>,
    pub discover_count: usize,
    pub discover_selected_count: usize,
    pub discover_issues: Vec<ManagerIssue>,
    pub discover_descriptions: BTreeMap<PackageKey, String>,
    pub installed_issues: Vec<ManagerIssue>,
    pub query: ListViewQuery,
    pub sources: Vec<String>,
    /// Shared so the page's virtualized table can keep rows without copying them again.
    pub packages: Rc<[PackageRow]>,
    pub total_installed: usize,
    pub pinned_count: usize,
    pub visible_count: usize,
    /// Actionable updates inside the current list filters (not the global check count).
    pub visible_updatable_count: usize,
    pub truncated: bool,
    pub selected_count: usize,
    pub selected_visible_count: usize,
    pub selected_hidden_count: usize,
    pub selected_ignorable_count: usize,
    pub selected_updatable_count: usize,
    pub selected_removable_count: usize,
    pub all_visible_selected: bool,
    /// Background list refresh while the previous Installed rows stay on screen.
    pub refreshing: bool,
    /// The Installed rows are the list saved by an earlier run, not yet confirmed.
    pub from_cache: bool,
    pub op: OpStatus,
    pub check: UpdateCheck,
    pub drawer: DrawerView,
    pub history: Rc<[HistoryEntry]>,
    /// ID of the newest row. Records loaded from disk have non-positive IDs.
    pub history_head: i64,
    pub retry_checking: bool,
    pub import: Vec<ImportRow>,
    pub notice: Option<Notice>,
    pub confirmation: Option<Confirmation>,
    pub problem: Option<Problem>,
    pub focus_problem: Option<Problem>,
    pub diagnostics: Rc<[Problem]>,
    pub ignored: Vec<PackageKey>,
    pub skipped: Vec<(PackageKey, String)>,
    pub check_minutes: u32,
    pub notify: bool,
    pub remote_icons: bool,
    pub compact_rows: bool,
    pub show_ids: bool,
    pub show_dates: bool,
    pub managers: Vec<ManagerStatus>,
    pub manager_setups: BTreeMap<ManagerKind, ManagerSetupState>,
    pub undetected_setups: BTreeSet<ManagerKind>,
    /// Saved per-manager settings; managers not listed use the defaults.
    pub manager_settings: BTreeMap<ManagerKind, ManagerSettings>,
    /// Program path and version looked up when a manager's drawer was opened or edited.
    pub manager_probes: BTreeMap<ManagerKind, ProbeView>,
}

/// A manager's program lookup as the drawer shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeView {
    Checking,
    Done(ManagerProbe),
}

struct ProbeEntry {
    /// Which lookup this is; an older lookup finishing late must not replace a newer one.
    serial: u64,
    view: ProbeView,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            status: Status::Idle,
            discover_query: String::new(),
            discover_source: None,
            discover_open: false,
            discover_status: Status::Idle,
            discover_packages: Rc::from(Vec::new()),
            discover_count: 0,
            discover_selected_count: 0,
            discover_issues: Vec::new(),
            discover_descriptions: BTreeMap::new(),
            installed_issues: Vec::new(),
            query: ListViewQuery::default(),
            sources: vec!["winget".into(), "msstore".into()],
            packages: Rc::from(Vec::new()),
            total_installed: 0,
            pinned_count: 0,
            visible_count: 0,
            visible_updatable_count: 0,
            truncated: false,
            selected_count: 0,
            selected_visible_count: 0,
            selected_hidden_count: 0,
            selected_ignorable_count: 0,
            selected_updatable_count: 0,
            selected_removable_count: 0,
            all_visible_selected: false,
            refreshing: false,
            from_cache: false,
            op: OpStatus::default(),
            check: UpdateCheck::default(),
            drawer: DrawerView::Hidden,
            history: Rc::default(),
            history_head: 0,
            retry_checking: false,
            import: Vec::new(),
            notice: None,
            confirmation: None,
            problem: None,
            focus_problem: None,
            diagnostics: Rc::default(),
            ignored: Vec::new(),
            skipped: Vec::new(),
            check_minutes: powerkit_core::power_store::DEFAULT_CHECK_MINUTES,
            notify: true,
            remote_icons: false,
            compact_rows: false,
            show_ids: true,
            show_dates: true,
            // Located on a worker by `refresh_managers`; the UI thread never probes here.
            managers: Vec::new(),
            manager_setups: BTreeMap::new(),
            undetected_setups: BTreeSet::new(),
            manager_settings: BTreeMap::new(),
            manager_probes: BTreeMap::new(),
        }
    }
}

enum OpOutcome {
    Progress(OperationProgress),
    Finished(OpResult),
}

enum JobOutcome {
    Details(PackageKey, Result<Box<PackageDetails>, String>),
    Transfer(transfer::Outcome),
    /// A manager program lookup (see [`Session::probe_manager`]) with its serial.
    Probed(ManagerKind, u64, ManagerProbe),
    /// Startup presence of every manager (see [`Session::refresh_managers`]).
    Managers(Vec<ManagerStatus>),
}

pub struct Session {
    catalog: Arc<dyn PackageCatalog>,
    installed_status: Status,
    discover_status: Status,
    discover_query: String,
    discover_source: Option<String>,
    query: ListViewQuery,
    installed_packages: Vec<PackageSummary>,
    programs: Option<ProgramMap>,
    installed_index: selection::InstalledIndex,
    /// Installed rows whose MSIX package Microsoft Store delivers (from the last list load).
    store_managed: BTreeSet<PackageKey>,
    store_unverified: BTreeSet<PackageKey>,
    discover_packages: Vec<PackageSummary>,
    js_variants: BTreeMap<String, Vec<PackageSummary>>,
    discover_selected: BTreeSet<PackageKey>,
    discover_descriptions: BTreeMap<PackageKey, String>,
    discover_issues: Vec<ManagerIssue>,
    installed_issues: Vec<ManagerIssue>,
    selected: BTreeSet<PackageKey>,
    // Each list mode has its own worker channel and generation: a Discover search must
    // not drop or stale-out an Installed load that is still running.
    installed_generation: u64,
    installed_receiver: Option<Receiver<ListOutcome>>,
    discover_generation: u64,
    discover_receiver: Option<Receiver<ListOutcome>>,
    discover_cancel: Arc<std::sync::atomic::AtomicBool>,
    /// True while a silent Installed refresh runs; previous rows stay visible.
    refreshing: bool,
    files: persistence::Files,
    /// True while the Installed rows come from the cache, before a fresh list.
    from_cache: bool,
    queue: OperationQueue,
    running_id: u64,
    running: Option<QueuedOperation>,
    refresh_after_batch: bool,
    progress: Option<OperationProgress>,
    cancel: Option<CancelOperation>,
    cancelling: bool,
    last: Option<(OperationLabel, OpResult)>,
    op_receiver: Option<Receiver<OpOutcome>>,
    op_worker: Option<JoinHandle<()>>,
    jobs: Vec<Receiver<JobOutcome>>,
    updates: Option<Vec<PackageSummary>>,
    inventory: listing::InventoryRequests,
    next_check: Option<Instant>,
    last_checked: Option<String>,
    checked_utc: Option<UtcTicks>,
    check_age: Option<CheckAge>,
    notified: usize,
    drawer: ActiveDrawer,
    details: DetailsView,
    details_key: Option<PackageKey>,
    import: transfer::ImportState,
    notice: Option<Notice>,
    copying_log: bool,
    confirmation: Option<PendingConfirmation>,
    confirmation_serial: u64,
    retry_lookup: Option<targets::RetryLookup>,
    problems: VecDeque<Problem>,
    diagnostics: VecDeque<Problem>,
    focus_problem: Option<Problem>,
    discover_problem: Option<Problem>,
    history: History,
    history_head: i64,
    managers: Vec<ManagerStatus>,
    store_watch: Option<manager_setup::StoreWatch>,
    // Whether the installer reported success, pending a fresh inventory.
    setup_checks: BTreeMap<ManagerKind, bool>,
    // A batch can leave more than one manager missing after a successful exit.
    undetected_setups: BTreeSet<ManagerKind>,
    probes: BTreeMap<ManagerKind, ProbeEntry>,
    probe_serial: u64,
    logos: logo_loader::Logos,
}

impl Session {
    /// An idle session over `catalog`; nothing is loaded until asked.
    pub fn new(catalog: Arc<dyn PackageCatalog>) -> Self {
        Self {
            catalog,
            installed_status: Status::Idle,
            discover_status: Status::Idle,
            discover_query: String::new(),
            discover_source: None,
            query: ListViewQuery::default(),
            installed_packages: Vec::new(),
            programs: None,
            installed_index: Default::default(),
            store_managed: BTreeSet::new(),
            store_unverified: BTreeSet::new(),
            discover_packages: Vec::new(),
            js_variants: BTreeMap::new(),
            discover_selected: BTreeSet::new(),
            discover_descriptions: BTreeMap::new(),
            discover_issues: Vec::new(),
            installed_issues: Vec::new(),
            selected: BTreeSet::new(),
            installed_generation: 0,
            installed_receiver: None,
            discover_generation: 0,
            discover_receiver: None,
            discover_cancel: Default::default(),
            refreshing: false,
            files: Default::default(),
            from_cache: false,
            queue: OperationQueue::default(),
            running_id: 0,
            running: None,
            refresh_after_batch: false,
            progress: None,
            cancel: None,
            cancelling: false,
            last: None,
            op_receiver: None,
            op_worker: None,
            jobs: Vec::new(),
            updates: None,
            inventory: Default::default(),
            next_check: None,
            last_checked: None,
            checked_utc: None,
            check_age: None,
            notified: 0,
            drawer: ActiveDrawer::Hidden,
            details: DetailsView::Hidden,
            details_key: None,
            import: Default::default(),
            notice: None,
            confirmation: None,
            confirmation_serial: 0,
            retry_lookup: None,
            copying_log: false,
            problems: VecDeque::new(),
            diagnostics: VecDeque::new(),
            focus_problem: None,
            discover_problem: None,
            history: History::default(),
            history_head: 0,
            managers: Vec::new(),
            store_watch: None,
            setup_checks: BTreeMap::new(),
            undetected_setups: BTreeSet::new(),
            probes: BTreeMap::new(),
            probe_serial: 0,
            logos: Default::default(),
        }
    }
}

impl Session {
    /// The running or waiting operation for `key`, so the table row can show its state.
    fn row_operation(&self, key: &PackageKey) -> Option<RowOperation> {
        if let Some(running) = self.running.as_ref().filter(|running| &running.key == key) {
            return Some(RowOperation::Running {
                id: self.running_id,
                kind: running.kind,
                progress: self.progress,
                cancelling: self.cancelling,
            });
        }
        self.queue
            .pending_for(key)
            .map(|(id, kind)| RowOperation::Pending { id, kind })
    }

    /// PowerKit itself and Store-delivered packages are never removed from this page.
    fn is_removable(&self, key: &PackageKey) -> bool {
        !key.is_own_package()
            && !self.store_managed.contains(key)
            && !self.store_unverified.contains(key)
            && !self.installed_index.ambiguous(key)
    }

    /// Updatable packages after ignore/skip rules; `None` before the first check.
    pub fn update_count(&self, prefs: &PowerStorePreferences) -> Option<usize> {
        self.updates.as_ref().map(|updates| {
            updates
                .iter()
                .filter(|row| self.can_update(row, prefs))
                .count()
        })
    }

    pub fn checking(&self) -> bool {
        self.inventory.checking
    }

    /// Opens the unified Installed view (tray / toast) and refreshes without blanking
    /// a previously loaded list.
    pub fn show_installed(&mut self) {
        self.close_drawer();
        self.ensure_loaded();
    }

    /// Loads or silently refreshes when navigating to the Power Store page.
    pub fn ensure_loaded(&mut self) {
        if self.installed_receiver.is_some() {
            return;
        }
        self.ensure_managers();
        match self.installed_status {
            Status::Idle => self.refresh_installed(false),
            Status::Ready | Status::Failed(_) | Status::Unavailable(_) => {
                self.refresh_installed(true);
            }
            Status::Loading => {}
        }
    }

    pub fn refresh_active(&mut self) {
        self.refresh_installed(true);
    }

    pub fn clear_pending(&mut self) {
        self.queue.clear();
    }

    pub fn remove_pending(&mut self, id: u64) -> bool {
        self.queue.remove_id(id).is_some()
    }

    pub fn cancel_running_id(&mut self, id: u64) {
        if self.running_id == id {
            self.cancel_running();
        }
    }

    pub fn cancel_running(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel();
            self.cancelling = true;
        }
    }

    pub fn set_notice(&mut self, notice: Notice) {
        self.notice = Some(notice);
    }

    pub fn begin_copy(&mut self, log: bool) {
        self.copying_log = log;
    }

    pub fn copied(&mut self, text: String) {
        // The clipboard receives the whole log. Never echo it in the header.
        let id = if std::mem::take(&mut self.copying_log) {
            String::new()
        } else {
            text
        };
        self.notice = Some(Notice::Copied(id));
    }

    pub fn dismiss_notice(&mut self) {
        if let Some(manager) = self.visible_setup_warning() {
            self.undetected_setups.remove(&manager);
            return;
        }
        self.notice = None;
        self.last = None;
    }

    /// Overlays PowerStore's own operation timestamps onto installed package summaries.
    fn overlay_history_dates(history: &History, packages: &mut [PackageSummary]) {
        if history.is_empty() {
            return;
        }
        let positions: BTreeMap<_, _> = packages
            .iter()
            .enumerate()
            .map(|(index, package)| (package.key.clone(), index))
            .collect();
        for entry in history.newest_first() {
            if entry.outcome != HistoryOutcome::Succeeded {
                continue;
            }
            let date_part = entry.time.get(..10).unwrap_or(&entry.time);
            if let Some(&index) = positions.get(&entry.key) {
                let package = &mut packages[index];
                match entry.kind {
                    OperationKind::Install => {
                        if package.install_date.is_none() && !date_part.is_empty() {
                            package.install_date = Some(date_part.to_string());
                        }
                        if package
                            .updated_at
                            .as_deref()
                            .is_none_or(|existing| date_part > existing)
                        {
                            package.updated_at = Some(date_part.to_string());
                        }
                    }
                    OperationKind::Update => {
                        if package
                            .updated_at
                            .as_deref()
                            .is_none_or(|existing| date_part > existing)
                        {
                            package.updated_at = Some(date_part.to_string());
                        }
                    }
                    OperationKind::Uninstall => {}
                }
            }
        }
    }

    /// Locates every manager on a worker, off the UI thread. Prefer calling from
    /// [`Self::ensure_loaded`] / [`Self::show_installed`] rather than cold start so
    /// logon does not compete with PATH probes; a switched-off Chocolatey is not probed.
    pub fn refresh_managers(&mut self) {
        self.spawn_job(|catalog| JobOutcome::Managers(catalog.manager_statuses()));
    }

    fn ensure_managers(&mut self) {
        if self.managers.is_empty() {
            self.refresh_managers();
        }
    }

    /// Refresh only the displayed unit. This never queries a manager or runs a check.
    pub fn advance_check_clock(&mut self, now: UtcTicks) -> bool {
        let age = self
            .checked_utc
            .and_then(|checked| CheckAge::between(checked, now));
        let changed = age != self.check_age;
        self.check_age = age;
        changed
    }

    /// Starts a periodic check when due. Call from the UI timer.
    pub fn tick(&mut self, now: Instant, check_minutes: u32) {
        let due = *self.next_check.get_or_insert(now + FIRST_CHECK_DELAY);
        if now >= due && !self.inventory.checking {
            self.next_check = Some(now + Duration::from_secs(u64::from(check_minutes) * 60));
            self.check_now();
        }
    }

    /// Reschedules the next periodic check after the interval changed.
    pub fn reschedule(&mut self, check_minutes: u32) {
        self.next_check = Some(Instant::now() + Duration::from_secs(u64::from(check_minutes) * 60));
    }

    /// Drops pending work, cancels the running operation and waits at most
    /// `SHUTDOWN_WAIT`; an operation still running after that is detached.
    pub fn shutdown(&mut self) {
        let deadline = Instant::now() + SHUTDOWN_WAIT;
        self.logos.cancel();
        self.retry_lookup = None;
        self.queue.clear();
        self.cancel_running();
        if let Some(receiver) = self.op_receiver.take() {
            let finished = loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                match receiver.recv_timeout(remaining) {
                    Ok(OpOutcome::Progress(_)) => {}
                    Ok(OpOutcome::Finished(result)) => {
                        let _ = self.record(result);
                        break true;
                    }
                    Err(RecvTimeoutError::Disconnected) => break true,
                    Err(RecvTimeoutError::Timeout) => break false,
                }
            };
            let worker = self.op_worker.take();
            if finished && let Some(handle) = worker {
                let _ = handle.join();
            }
        }
        self.running = None;
        self.progress = None;
        self.cancel = None;
        self.cancelling = false;
        self.store_watch = None;
        self.setup_checks.clear();
        self.undetected_setups.clear();
        self.jobs.clear();
        self.discover_cancel
            .store(true, std::sync::atomic::Ordering::Release);
        self.refreshing = false;
        for receiver in [
            self.installed_receiver.take(),
            self.discover_receiver.take(),
        ]
        .into_iter()
        .flatten()
        {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let _ = receiver.recv_timeout(remaining.min(Duration::from_millis(50)));
        }
        self.inventory = Default::default();
        self.refresh_after_batch = false;
        self.discover_cancel = Default::default();
        if self.installed_status == Status::Loading {
            self.installed_status = Status::Idle;
        }
        if self.discover_status == Status::Loading {
            self.discover_status = Status::Idle;
        }
        self.files.flush(deadline);
    }

    /// Applies finished background work. Returns whether the snapshot changed and,
    /// when a check found more updates than last notified, the new count.
    pub fn poll(&mut self, prefs: &PowerStorePreferences) -> (bool, Option<usize>) {
        // Invalidate pre-operation reads before accepting any replies from this tick.
        let op_changed = self.poll_ops(prefs);
        let list_changed = self.poll_list();
        let notify = self.take_check_notification(prefs);
        let job_changed = self.poll_jobs();
        if list_changed || job_changed {
            self.reconcile_install_managers(prefs);
        }
        let store_changed = self.poll_store_watch(prefs, Instant::now());
        let retry_changed = self.poll_retry(prefs);
        let icon_changed = self.poll_icons();
        let files_changed = self.poll_files();
        (
            list_changed
                || op_changed
                || store_changed
                || job_changed
                || retry_changed
                || icon_changed
                || files_changed,
            notify,
        )
    }

    /// Runs `job` on a worker with the catalog; [`Self::poll`] applies its outcome.
    fn spawn_job(&mut self, job: impl FnOnce(&dyn PackageCatalog) -> JobOutcome + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        self.jobs.push(receiver);
        let catalog = self.catalog.clone();
        std::thread::spawn(move || {
            let _ = sender.send(job(catalog.as_ref()));
        });
    }

    fn poll_jobs(&mut self) -> bool {
        let mut finished = Vec::new();
        self.jobs.retain(|receiver| match receiver.try_recv() {
            Ok(outcome) => {
                finished.push(outcome);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        let changed = !finished.is_empty();
        for outcome in finished {
            match outcome {
                JobOutcome::Details(key, result) => {
                    if let Ok(details) = &result
                        && !details.description.trim().is_empty()
                        && self.discover_packages.iter().any(|row| row.key == key)
                    {
                        self.discover_descriptions
                            .insert(key.clone(), details.description.clone());
                    }
                    if self.details_key.as_ref() == Some(&key) {
                        self.details = match result {
                            Ok(details) => DetailsView::Ready(*details),
                            Err(error) => DetailsView::Failed(key.id, error),
                        };
                    }
                }
                JobOutcome::Probed(kind, serial, probe) => {
                    if let Some(entry) = self.probes.get_mut(&kind)
                        && entry.serial == serial
                    {
                        entry.view = ProbeView::Done(probe);
                    }
                }
                JobOutcome::Managers(statuses) => {
                    // A list load that finished first already holds fresher presence
                    // (WinGet is refined by COM), so this applies only while none exists.
                    if self.managers.is_empty() {
                        self.managers = statuses;
                    }
                }
                JobOutcome::Transfer(result) => self.finish_transfer(result),
            }
        }
        changed
    }

    fn store_updates(&mut self, installed: &[PackageSummary]) {
        self.updates = Some(
            installed
                .iter()
                .filter(|package| package.update_available)
                .cloned()
                .collect(),
        );
    }
}
