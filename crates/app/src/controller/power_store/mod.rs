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
    PowerStorePreferences, QueuedOperation, ScopeFilter, SortKey, StatusFilter, UpdateFilters,
    available_sources, export_document, filter_updatable, query_packages_with_store,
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

mod listing;
mod logo_loader;
pub mod managers;
mod operations;
mod problems;
mod snapshot;
mod targets;
#[cfg(test)]
mod tests;

use listing::ListOutcome;
use logo_loader::{IconMessage, carry_icons};
pub use problems::Problem;
pub use targets::Confirmation;
use targets::PendingConfirmation;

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

/// Installed rows plus manager presence; `store_managed` keys are rows the
/// platform's own store delivers and PowerStore must not update or remove.
pub struct InstalledList {
    pub packages: Vec<PackageSummary>,
    pub managers: Vec<ManagerStatus>,
    pub store_managed: BTreeSet<PackageKey>,
    pub issues: Vec<String>,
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
    /// Queued or running operation for this package; shown on its own row.
    pub operation: Option<RowOperation>,
    pub name: String,
    pub version: String,
    pub available: String,
    pub actionable_update: bool,
    pub installed: bool,
    pub installable: bool,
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
        let actionable_update = !store_managed
            && !package.key.is_own_package()
            && package.has_actionable_update(&prefs.filters);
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
            operation: None,
            name: package.name.clone(),
            version: package.version.clone().unwrap_or_default(),
            available,
            actionable_update,
            installed,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRow {
    pub package: ExportPackage,
    pub selected: bool,
}

/// One-shot feedback banner shown on the Power Store page or drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Exported(usize, String),
    ExportFailed(String),
    Imported(usize),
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
    pub discover_issues: Vec<String>,
    pub discover_descriptions: BTreeMap<PackageKey, String>,
    pub installed_issues: Vec<String>,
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
    pub history: Vec<HistoryEntry>,
    pub retry_checking: bool,
    pub import: Vec<ImportRow>,
    pub notice: Option<Notice>,
    pub confirmation: Option<Confirmation>,
    pub problem: Option<Problem>,
    pub focus_problem: Option<Problem>,
    pub diagnostics: Vec<Problem>,
    pub ignored: Vec<PackageKey>,
    pub skipped: Vec<(PackageKey, String)>,
    pub check_minutes: u32,
    pub notify: bool,
    pub remote_icons: bool,
    pub compact_rows: bool,
    pub show_ids: bool,
    pub show_dates: bool,
    pub managers: Vec<ManagerStatus>,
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
            history: Vec::new(),
            retry_checking: false,
            import: Vec::new(),
            notice: None,
            confirmation: None,
            problem: None,
            focus_problem: None,
            diagnostics: Vec::new(),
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
    Checked(Result<InstalledList, String>),
    Details(PackageKey, Result<Box<PackageDetails>, String>),
    Exported(Result<(usize, String), String>),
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
    /// Installed rows whose MSIX package Microsoft Store delivers (from the last list load).
    store_managed: BTreeSet<PackageKey>,
    discover_packages: Vec<PackageSummary>,
    discover_selected: BTreeSet<PackageKey>,
    discover_descriptions: BTreeMap<PackageKey, String>,
    discover_issues: Vec<String>,
    installed_issues: Vec<String>,
    selected: BTreeSet<PackageKey>,
    // Each list mode has its own worker channel and generation: a Discover search must
    // not drop or stale-out an Installed load that is still running.
    installed_generation: u64,
    installed_receiver: Option<Receiver<ListOutcome>>,
    discover_generation: u64,
    discover_receiver: Option<Receiver<ListOutcome>>,
    /// True while a silent Installed refresh runs; previous rows stay visible.
    refreshing: bool,
    /// Where the last Installed list is saved; `None` keeps lists in memory only.
    installed_cache_path: Option<PathBuf>,
    /// True while the Installed rows come from `installed_cache_path`, before a fresh list.
    from_cache: bool,
    /// Mirrors preferences; catalog workers read it without touching settings.
    remote_icons: bool,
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
    checking: bool,
    next_check: Option<Instant>,
    last_checked: Option<String>,
    checked_utc: Option<UtcTicks>,
    check_age: Option<CheckAge>,
    notified: usize,
    drawer: ActiveDrawer,
    details: DetailsView,
    details_key: Option<PackageKey>,
    import: Vec<ImportRow>,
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
    history_path: Option<PathBuf>,
    managers: Vec<ManagerStatus>,
    probes: BTreeMap<ManagerKind, ProbeEntry>,
    probe_serial: u64,
    /// Logo work of the latest list: database lookups and downloads run off the UI thread.
    icon_receiver: Option<Receiver<IconMessage>>,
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
            store_managed: BTreeSet::new(),
            discover_packages: Vec::new(),
            discover_selected: BTreeSet::new(),
            discover_descriptions: BTreeMap::new(),
            discover_issues: Vec::new(),
            installed_issues: Vec::new(),
            selected: BTreeSet::new(),
            installed_generation: 0,
            installed_receiver: None,
            discover_generation: 0,
            discover_receiver: None,
            refreshing: false,
            installed_cache_path: None,
            from_cache: false,
            remote_icons: false,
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
            checking: false,
            next_check: None,
            last_checked: None,
            checked_utc: None,
            check_age: None,
            notified: 0,
            drawer: ActiveDrawer::Hidden,
            details: DetailsView::Hidden,
            details_key: None,
            import: Vec::new(),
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
            history_path: None,
            managers: Vec::new(),
            probes: BTreeMap::new(),
            probe_serial: 0,
            icon_receiver: None,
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
            .with_ids()
            .find(|(_, queued)| &queued.key == key)
            .map(|(id, queued)| RowOperation::Pending {
                kind: queued.kind,
                id,
            })
    }

    /// PowerKit itself and Store-delivered packages are never removed from this page.
    fn is_removable(&self, key: &PackageKey) -> bool {
        !key.is_own_package() && !self.store_managed.contains(key)
    }

    /// Updatable packages after ignore/skip rules; `None` before the first check.
    pub fn update_count(&self, filters: &UpdateFilters) -> Option<usize> {
        self.updates.as_ref().map(|updates| {
            filter_updatable(updates, filters)
                .into_iter()
                .filter(|package| self.is_removable(&package.key))
                .count()
        })
    }

    pub fn checking(&self) -> bool {
        self.checking
    }

    pub fn reset_filters(&mut self) {
        self.query = ListViewQuery {
            sort_by: self.query.sort_by,
            sort_ascending: self.query.sort_ascending,
            ..ListViewQuery::default()
        };
    }

    fn filtered(&self, prefs: &PowerStorePreferences) -> Vec<&PackageSummary> {
        query_packages_with_store(
            &self.installed_packages,
            ListMode::Installed,
            &self.query,
            prefs,
            &self.store_managed,
        )
    }

    pub fn set_filter_text(&mut self, text: String) {
        self.query.filter_text = text;
    }

    pub fn set_source_checked(&mut self, source: &str, checked: bool) {
        let source = source.trim().to_ascii_lowercase();
        if source.is_empty() {
            return;
        }
        if checked {
            self.query.sources.insert(source);
        } else {
            self.query.sources.remove(&source);
        }
    }

    pub fn clear_source_filter(&mut self) {
        self.query.sources.clear();
    }

    pub fn set_status_filter(&mut self, status: StatusFilter) {
        self.query.status = status;
    }

    pub fn set_scope_filter(&mut self, scope: ScopeFilter) {
        self.query.scope = scope;
    }

    pub fn set_sort_key(&mut self, key: SortKey) {
        if self.query.sort_by == key {
            self.query.sort_ascending = !self.query.sort_ascending;
        } else {
            self.query.sort_by = key;
            self.query.sort_ascending = key.default_ascending();
        }
    }

    pub fn set_sort(&mut self, key: SortKey, ascending: bool) {
        self.query.sort_by = key;
        self.query.sort_ascending = ascending;
    }

    pub fn start_discover(&mut self, query: String, source: Option<String>) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.open_discover();
        self.discover_query = trimmed;
        self.discover_source = source.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));
        self.discover_packages.clear();
        self.discover_selected.clear();
        self.discover_descriptions.clear();
        self.discover_issues.clear();
        self.discover_problem = None;
        self.refresh_discover();
    }

    fn discover_open(&self) -> bool {
        matches!(
            self.drawer,
            ActiveDrawer::Discover
                | ActiveDrawer::Inspector {
                    from_discover: true,
                    ..
                }
        )
    }

    pub fn open_discover(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::Discover;
    }

    pub fn exit_discover(&mut self) {
        if self.discover_open() {
            self.close_drawer();
        }
    }

    pub fn set_discover_selected(&mut self, key: PackageKey, selected: bool) {
        if selected {
            if self
                .discover_packages
                .iter()
                .take(MAX_VISIBLE_PACKAGES)
                .any(|package| package.key == key)
            {
                self.discover_selected.insert(key);
            }
        } else {
            self.discover_selected.remove(&key);
        }
    }

    pub fn clear_discover_selection(&mut self) {
        self.discover_selected.clear();
    }

    /// Opens the unified Installed view (tray / toast) and refreshes without blanking
    /// a previously loaded list.
    pub fn show_installed(&mut self) {
        self.ensure_managers();
        self.close_drawer();
        self.refresh_installed(true);
    }

    /// Loads or silently refreshes when navigating to the Power Store page.
    pub fn ensure_loaded(&mut self) {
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

    pub fn set_remote_icons(&mut self, enabled: bool) {
        self.remote_icons = enabled;
    }

    pub fn set_selected(&mut self, key: PackageKey, selected: bool) {
        if selected {
            if self
                .installed_packages
                .iter()
                .any(|package| package.key == key)
            {
                self.selected.insert(key);
            }
        } else {
            self.selected.remove(&key);
        }
    }

    pub fn set_select_all_visible(&mut self, select: bool, prefs: &PowerStorePreferences) {
        let visible_keys: Vec<PackageKey> = self
            .filtered(prefs)
            .into_iter()
            .take(MAX_VISIBLE_PACKAGES)
            .map(|package| package.key.clone())
            .collect();
        if select {
            self.selected.extend(visible_keys);
        } else {
            for key in visible_keys {
                self.selected.remove(&key);
            }
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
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

    pub fn open_inspector(&mut self, key: PackageKey) {
        self.reset_retry();
        let fallback_name = self
            .installed_packages
            .iter()
            .chain(self.discover_packages.iter())
            .find(|package| package.key == key)
            .map(|package| package.name.clone())
            .unwrap_or_else(|| key.id.clone());
        self.drawer = ActiveDrawer::Inspector {
            key: key.clone(),
            name: fallback_name,
            from_discover: self.discover_open(),
        };
        if self.details_key.as_ref() != Some(&key)
            || matches!(self.details, DetailsView::Hidden | DetailsView::Failed(..))
        {
            self.details = DetailsView::Loading(key.id.clone());
            self.details_key = Some(key.clone());
            self.spawn_job(move |catalog| {
                JobOutcome::Details(
                    key.clone(),
                    catalog
                        .details(&key)
                        .map(Box::new)
                        .map_err(|e| e.to_string()),
                )
            });
        }
    }

    pub fn show_history(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = ActiveDrawer::History;
    }

    pub fn toggle_history_drawer(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = if matches!(self.drawer, ActiveDrawer::History) {
            ActiveDrawer::Hidden
        } else {
            ActiveDrawer::History
        };
    }

    pub fn toggle_settings_drawer(&mut self) {
        self.reset_retry();
        self.drawer = if matches!(self.drawer, ActiveDrawer::Settings) {
            ActiveDrawer::Hidden
        } else {
            ActiveDrawer::Settings
        };
    }

    /// Opens the settings drawer itself (also the way back from a manager's drawer).
    pub fn show_settings_drawer(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::Settings;
    }

    pub fn open_manager_drawer(&mut self, kind: ManagerKind) {
        self.drawer = ActiveDrawer::Manager(kind);
        self.probe_manager(kind);
    }

    /// Looks up the manager's program path and version off the UI thread. Call it after
    /// the manager settings were published, so the lookup sees the switch and program.
    pub fn probe_manager(&mut self, kind: ManagerKind) {
        self.probe_serial += 1;
        let serial = self.probe_serial;
        self.probes.insert(
            kind,
            ProbeEntry {
                serial,
                view: ProbeView::Checking,
            },
        );
        self.spawn_job(move |catalog| {
            JobOutcome::Probed(kind, serial, catalog.probe_manager(kind))
        });
    }

    pub fn close_drawer(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = ActiveDrawer::Hidden;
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
        self.notice = None;
        self.last = None;
    }

    pub fn load_import(&mut self, packages: Vec<ExportPackage>) {
        self.import = packages
            .into_iter()
            .map(|package| ImportRow {
                package,
                selected: true,
            })
            .collect();
        self.notice = Some(Notice::Imported(self.import.len()));
        self.drawer = ActiveDrawer::Settings;
    }

    pub fn set_import(&mut self, key: &PackageKey, selected: bool) {
        if let Some(row) = self.import.iter_mut().find(|row| &row.package.key == key) {
            row.selected = selected;
        }
    }

    pub fn clear_import(&mut self) {
        self.import.clear();
    }

    /// Selected import rows; the caller stores their options and queues installs.
    pub fn take_import_selection(&mut self) -> Vec<ExportPackage> {
        let selected = self
            .import
            .iter()
            .filter(|row| row.selected)
            .map(|row| row.package.clone())
            .collect();
        self.import.clear();
        selected
    }

    pub fn load_history(&mut self, path: PathBuf) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            self.history = History::parse(&text);
        }
        self.history_path = Some(path);
    }

    /// Sets where the Installed list is saved; the next cold load shows it first.
    pub fn set_installed_cache(&mut self, path: PathBuf) {
        self.installed_cache_path = Some(path);
    }

    pub fn clear_history(&mut self) {
        self.reset_retry();
        self.history.clear();
        self.focus_problem = None;
        self.diagnostics.clear();
        self.problems.clear();
        self.discover_problem = None;
        self.save_history();
    }

    fn save_history(&self) {
        if let Some(path) = &self.history_path {
            let _ = self.catalog.write_text(path, &self.history.serialize());
        }
    }

    /// Overlays PowerStore's own operation timestamps onto installed package summaries.
    fn overlay_history_dates(&self, packages: &mut [PackageSummary]) {
        for entry in self.history.newest_first() {
            if entry.outcome != HistoryOutcome::Succeeded {
                continue;
            }
            let date_part = entry.time.get(..10).unwrap_or(&entry.time);
            if let Some(package) = packages.iter_mut().find(|pkg| pkg.key == entry.key) {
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

    /// Starts an export of installed catalog packages with their stored options.
    pub fn export(&mut self, path: PathBuf, prefs: &PowerStorePreferences) {
        let options = prefs.options.clone();
        let created = self.catalog.now_iso_utc();
        self.spawn_job(move |catalog| {
            let result = catalog
                .list_installed()
                .map_err(|error| error.to_string())
                .and_then(|list| {
                    let packages: Vec<ExportPackage> = list
                        .packages
                        .into_iter()
                        // ARP-only / no-catalog rows cannot be reinstalled from export.
                        .filter(|package| {
                            package.available_version.is_some()
                                || package.key.manager != ManagerKind::WinGet
                        })
                        .map(|package| ExportPackage {
                            options: options.get(&package.key).cloned().unwrap_or_default(),
                            key: package.key,
                        })
                        .collect();
                    catalog
                        .write_text(&path, &export_document(&packages, &created))
                        .map_err(|error| error.to_string())?;
                    Ok((packages.len(), path.display().to_string()))
                });
            JobOutcome::Exported(result)
        });
    }

    /// Starts a background update check now, unless one is already running.
    pub fn check_now(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.spawn_job(move |catalog| {
            JobOutcome::Checked(catalog.list_installed().map_err(|error| error.to_string()))
        });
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
        if now >= due && !self.checking {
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
        self.retry_lookup = None;
        self.queue.clear();
        self.cancel_running();
        if let Some(receiver) = self.op_receiver.take() {
            let deadline = Instant::now() + SHUTDOWN_WAIT;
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
        self.jobs.clear();
        self.refreshing = false;
        for receiver in [
            self.installed_receiver.take(),
            self.discover_receiver.take(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = receiver.recv_timeout(Duration::from_millis(50));
        }
    }

    /// Applies finished background work. Returns whether the snapshot changed and,
    /// when a check found more updates than last notified, the new count.
    pub fn poll(&mut self, prefs: &PowerStorePreferences) -> (bool, Option<usize>) {
        let list_changed = self.poll_list();
        let op_changed = self.poll_ops(prefs);
        let (job_changed, notify) = self.poll_jobs(&prefs.filters);
        let retry_changed = self.poll_retry(prefs);
        let icon_changed = self.poll_icons();
        (
            list_changed || op_changed || job_changed || retry_changed || icon_changed,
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

    fn poll_jobs(&mut self, filters: &UpdateFilters) -> (bool, Option<usize>) {
        let mut finished = Vec::new();
        self.jobs.retain(|receiver| match receiver.try_recv() {
            Ok(outcome) => {
                finished.push(outcome);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        let mut notify = None;
        let changed = !finished.is_empty();
        for outcome in finished {
            match outcome {
                JobOutcome::Checked(result) => {
                    self.checking = false;
                    // A failed check keeps the previous result and time instead of
                    // reporting itself as a successful check.
                    if let Ok(list) = result {
                        self.managers = list.managers;
                        self.set_issues(ListMode::Installed, list.issues);
                        self.apply_installed(list.packages, list.store_managed);
                        let count = self.update_count(filters).unwrap_or_default();
                        if count > self.notified {
                            notify = Some(count);
                        }
                        self.notified = count;
                    } else if let Err(error) = result {
                        self.report_list_problem(ListMode::Installed, error);
                    }
                }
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
                JobOutcome::Exported(result) => {
                    self.notice = Some(match result {
                        Ok((count, path)) => Notice::Exported(count, path),
                        Err(error) => Notice::ExportFailed(error),
                    });
                }
            }
        }
        (changed, notify)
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

    fn prune_selection(&mut self) {
        let keys: BTreeSet<PackageKey> = self
            .installed_packages
            .iter()
            .map(|package| package.key.clone())
            .collect();
        self.selected.retain(|key| keys.contains(key));
        self.discover_packages
            .retain(|package| !keys.contains(&package.key));
        let available: BTreeSet<_> = self
            .discover_packages
            .iter()
            .map(|package| &package.key)
            .collect();
        self.discover_selected.retain(|key| available.contains(key));
        self.discover_descriptions
            .retain(|key, _| available.contains(key));
    }
}
