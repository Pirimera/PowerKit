//! The package managers PowerStore drives through their command-line
//! programs, and the fan-out that asks all of them at once.
//!
//! Each adapter builds the manager's commands and reads its output with the
//! parsers in `powerkit-core`; none of that depends on an operating system.
//! What does is starting a program and ending its process tree, which is the
//! [`Programs`] port. The platform's own package service (WinGet on Windows)
//! is not a command-line program; it joins the fan-out through
//! [`NativePackages`].
//!
//! Everything here runs on session worker threads. A manager the user
//! switched off is located but never started.
use super::{
    CatalogError, InstalledList, ManagerIssue, ManagerPresence, ManagerProbe, ManagerStatus,
};
use powerkit_core::power_store::{
    ManagerKind, ManagerSettings, NO_MANAGERS_AVAILABLE, NO_SEARCH_ANSWER, OperationProgress,
    PackageDetails, PackageKey, PackageSummary, PowerStorePreferences, ProgressStage,
    QueuedOperation,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchList {
    pub packages: Vec<PackageSummary>,
    pub issues: Vec<ManagerIssue>,
}

mod cargo_mgr;
mod chocolatey;
mod dotnet_tool;
mod global_js;
mod js_registry;
mod npm;
mod pip;
mod powershell_mgr;
mod probe;
mod process;
mod queries;
mod scoop;
mod vcpkg;
mod verification;

pub use process::{Cancel, ProgramOutput, ProgramRun, Programs};
use queries::{Job, QuerySlots, job};

/// The platform's own package service, asked beside the command-line
/// managers under one manager kind.
pub trait NativePackages: Send + Sync {
    fn kind(&self) -> ManagerKind;
    /// Source names that belong to this service.
    fn sources(&self) -> &'static [&'static str];
    /// Whether the service looks installed, without calling it.
    fn seems_installed(&self) -> bool;
    fn list_installed(&self) -> Result<Vec<PackageSummary>, CatalogError>;
    /// `source` is one of [`Self::sources`], or `None` for all of them.
    fn search(
        &self,
        query: &str,
        source: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<Vec<PackageSummary>, CatalogError>;
    fn details(&self, key: &PackageKey) -> Result<PackageDetails, CatalogError>;
    /// How a listing that failed as unavailable is shown: missing, or
    /// present but too old to answer.
    fn presence_when_unavailable(&self, message: &str) -> ManagerPresence;
    /// Runs after a successful listing: the platform may prepare local logos
    /// and returns store-managed keys and keys whose ownership could not be verified.
    fn after_listing(
        &self,
        packages: &[PackageSummary],
    ) -> (BTreeSet<PackageKey>, BTreeSet<PackageKey>);
}

/// What an adapter sees while it answers one request: the programs port and
/// the manager settings as they were when the request started.
#[derive(Clone)]
pub(crate) struct Cx<'a> {
    pinned: Option<verification::Invocation>,
    verifying: bool,
    programs: &'a dyn Programs,
    search_cancel: Option<&'a AtomicBool>,
    settings: BTreeMap<ManagerKind, ManagerSettings>,
    update_errors: std::sync::Arc<Mutex<Vec<ManagerIssue>>>,
}
impl Cx<'_> {
    /// An outdated query can fail after a successful installed listing.
    /// Keep those packages available to the user with no comparison result.
    fn update_output<T>(&self, kind: ManagerKind, result: Result<T, CatalogError>) -> Option<T> {
        match result {
            Ok(text) => Some(text),
            Err(error) => {
                self.update_errors
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(ManagerIssue::new(kind, error));
                None
            }
        }
    }

    fn settings(&self, kind: ManagerKind) -> ManagerSettings {
        self.settings.get(&kind).cloned().unwrap_or_default()
    }
    pub(crate) fn find(&self, name: &str) -> Option<PathBuf> {
        self.programs.find(name)
    }
    pub(crate) fn var(&self, name: &str) -> Option<std::ffi::OsString> {
        self.programs.var(name)
    }
    fn check_search(&self) -> Result<(), CatalogError> {
        if ProgramRun::Query(self.search_cancel).is_cancelled() {
            return Err(CatalogError::Cancelled);
        }
        Ok(())
    }

    fn query(&self, program: &Path, args: &[&str]) -> Result<ProgramOutput, CatalogError> {
        self.check_search()?;
        self.programs
            .run(program, args, ProgramRun::Query(self.search_cancel))
    }
    /// The default CLI contract requires a zero exit code.
    pub(crate) fn run_output(&self, program: &Path, args: &[&str]) -> Result<String, CatalogError> {
        self.query(program, args)?.into_stdout(program)
    }
    /// An operation: runs until it ends or `cancel` is requested.
    pub(crate) fn run_collect(
        &self,
        program: &Path,
        args: &[&str],
        cancel: Option<&Cancel>,
        on_progress: Option<&mut dyn FnMut(OperationProgress)>,
    ) -> Result<String, CatalogError> {
        if let Some(on_progress) = on_progress {
            on_progress(OperationProgress {
                stage: ProgressStage::Installing,
                percent: None,
            });
        }
        // A missing handle still means "no time limit" for an operation.
        let unlimited = Cancel::default();
        let cancel = cancel.unwrap_or(&unlimited);
        if cancel.is_cancelled() {
            return Err(CatalogError::Cancelled);
        }
        self.programs
            .run(program, args, ProgramRun::Operation(cancel))?
            .into_stdout(program)
    }
    pub(crate) fn is_enabled(&self, kind: ManagerKind) -> bool {
        self.settings(kind).enabled
    }
    /// The program a manager runs: nothing when the manager is off, the
    /// user's chosen file when it exists (a missing custom file is reported
    /// as "not found", never replaced silently by another install),
    /// otherwise whatever `discover` finds.
    pub(crate) fn resolve_program(
        &self,
        kind: ManagerKind,
        discover: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        if let Some((program, _)) = self.pinned_program(kind) {
            return Some(program);
        }
        resolve(&self.settings(kind), discover)
    }
    /// Where the manager's program is, whatever its switch says. Settings
    /// show this next to the switch, so it only looks for the file and never
    /// runs it.
    pub(crate) fn locate_program(
        &self,
        kind: ManagerKind,
        discover: impl FnOnce() -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        let settings = ManagerSettings {
            enabled: true,
            ..self.settings(kind)
        };
        resolve(&settings, discover)
    }
    /// vcpkg triplet to build for when a package name carries none.
    pub(crate) fn default_triplet(&self, kind: ManagerKind) -> Option<String> {
        self.settings(kind).triplet
    }
    /// The user's custom program, if one is set (callers gate on the switch).
    pub(crate) fn custom_executable(&self, kind: ManagerKind) -> Option<PathBuf> {
        self.settings(kind).executable.map(PathBuf::from)
    }
}
fn resolve(
    settings: &ManagerSettings,
    discover: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !settings.enabled {
        return None;
    }
    match settings.executable.as_deref() {
        Some(path) => {
            let path = PathBuf::from(path);
            path.is_file().then_some(path)
        }
        None => discover(),
    }
}

/// Source names that are a manager, not a Scoop bucket.
const CLI_SOURCES: &[&str] = &[
    "chocolatey",
    "scoop",
    "npm",
    "pnpm",
    "bun",
    "pip",
    "cargo",
    "dotnet",
    "powershell",
    "powershell7",
    "vcpkg",
];

/// Every package manager of the machine behind one set of questions.
pub struct Managers {
    programs: Box<dyn Programs>,
    native: Box<dyn NativePackages>,
    queries: QuerySlots,
    /// Preferences live on the main thread; workers read this copy, which
    /// the shell replaces at startup and after every manager edit.
    settings: RwLock<BTreeMap<ManagerKind, ManagerSettings>>,
}
impl Managers {
    pub fn new(programs: Box<dyn Programs>, native: Box<dyn NativePackages>) -> Self {
        Self {
            programs,
            native,
            queries: QuerySlots::default(),
            settings: RwLock::new(BTreeMap::new()),
        }
    }
    /// Replaces the manager settings workers see with those in `prefs`.
    pub fn configure(&self, prefs: &PowerStorePreferences) {
        let mut settings = self
            .settings
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        *settings = prefs.managers.clone();
    }
    fn cx(&self) -> Cx<'_> {
        Cx {
            programs: &*self.programs,
            search_cancel: None,
            pinned: None,
            verifying: false,
            update_errors: Default::default(),
            settings: self
                .settings
                .read()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone(),
        }
    }
    pub fn is_enabled(&self, kind: ManagerKind) -> bool {
        self.cx().is_enabled(kind)
    }

    /// Validate a reviewed, fixed installer again just before dispatch on the worker.
    /// A changed custom program must never receive a setup request intended for PATH.
    pub fn validate_setup(&self, operation: &QueuedOperation) -> Result<(), CatalogError> {
        let invalid = || {
            CatalogError::Unavailable(
                "Manager or setup options changed. Check the manager again.".into(),
            )
        };
        let setup = operation.setup.ok_or_else(invalid)?;
        let kind = setup.manager;
        let cx = self.cx();
        if !setup.supported()
            || kind == ManagerKind::WinGet
            || &setup.operation() != operation
            || !cx.is_enabled(kind)
            || cx.custom_executable(kind).is_some()
            || (setup.package_id().is_some() && !cx.is_enabled(ManagerKind::WinGet))
        {
            return Err(invalid());
        }
        let current = probe::locate(&cx, kind);
        if setup.kind == powerkit_core::power_store::OperationKind::Update {
            let (program, _) = current.ok_or_else(invalid)?;
            if kind != ManagerKind::Chocolatey || chocolatey::version_ok(&cx, &program)? {
                return Err(invalid());
            }
        } else if current.is_some() {
            let missing_component = match kind {
                ManagerKind::Pip => pip::runtime_only(&cx),
                ManagerKind::DotnetTool => dotnet_tool::runtime_only(&cx),
                _ => false,
            };
            if !missing_component {
                return Err(invalid());
            }
        }
        Ok(())
    }

    /// Which managers are installed, without starting any of them.
    pub fn statuses(&self) -> Vec<ManagerStatus> {
        self.statuses_for(&self.cx())
    }

    fn statuses_for(&self, cx: &Cx<'_>) -> Vec<ManagerStatus> {
        let status = |kind, available: bool| ManagerStatus {
            kind,
            presence: if available {
                ManagerPresence::Available
            } else {
                ManagerPresence::Missing
            },
        };
        vec![
            // A listing refines this with the service's real answer.
            status(self.native.kind(), self.native.seems_installed()),
            status(ManagerKind::Scoop, scoop::is_available(cx)),
            status(ManagerKind::Chocolatey, chocolatey::is_available(cx)),
            status(ManagerKind::Npm, npm::is_available(cx)),
            status(
                ManagerKind::Pnpm,
                global_js::locate(cx, ManagerKind::Pnpm).is_some(),
            ),
            status(
                ManagerKind::Bun,
                global_js::locate(cx, ManagerKind::Bun).is_some(),
            ),
            status(ManagerKind::Pip, pip::is_available(cx)),
            status(ManagerKind::Cargo, cargo_mgr::is_available(cx)),
            status(ManagerKind::DotnetTool, dotnet_tool::is_available(cx)),
            status(
                ManagerKind::PowerShell,
                powershell_mgr::is_available(cx, ManagerKind::PowerShell),
            ),
            status(
                ManagerKind::PowerShell7,
                powershell_mgr::is_available(cx, ManagerKind::PowerShell7),
            ),
            status(ManagerKind::Vcpkg, vcpkg::is_available(cx)),
        ]
    }

    /// Installed packages of every enabled manager, asked at the same time.
    pub fn list_installed(&self) -> Result<InstalledList, CatalogError> {
        self.inventory().map_err(|(error, _)| error)
    }

    /// Preserve refined service statuses even if no manager returned rows.
    pub fn inventory(&self) -> Result<InstalledList, (CatalogError, Vec<ManagerStatus>)> {
        let cx = &self.cx();
        let native = self.native.kind();
        let mut packages = Vec::new();
        let mut statuses = self.statuses_for(cx);
        let mut any_ok = false;
        let mut issues = Vec::new();
        let mut last_error: Option<CatalogError> = None;

        let programs = &Mutex::default();
        // A switched-off native service is not called at all.
        let mut jobs: Vec<(ManagerKind, Job<'_>)> = Vec::new();
        if cx.is_enabled(native) {
            jobs.push((native, job(|| self.native.list_installed().map(Some))));
        }
        for kind in statuses
            .iter()
            .map(|s| s.kind)
            .filter(|&kind| kind != native && cx.is_enabled(kind))
        {
            jobs.push((kind, job(move || cx.inventory_rows(kind, programs))));
        }
        for (kind, answer) in self.queries.gather(jobs, None) {
            match answer {
                Ok(Some(rows)) => {
                    packages.extend(rows);
                    any_ok = true;
                    set_presence(&mut statuses, kind, ManagerPresence::Available);
                }
                // A switched-off adapter also answers `None`; keep the
                // located-program status.
                Ok(None) if kind == ManagerKind::Chocolatey && chocolatey::is_available(cx) => {
                    set_presence(&mut statuses, kind, ManagerPresence::TooOld);
                }
                Ok(None) if kind != native && cx.is_enabled(kind) => {
                    set_presence(&mut statuses, kind, ManagerPresence::Missing);
                }
                Ok(None) => {}
                // The native service keeps its own presence rules: one that
                // is missing or too old is reported as such instead of as a
                // generic failure.
                Err(CatalogError::Unavailable(message)) if kind == native => {
                    let presence = self.native.presence_when_unavailable(&message);
                    set_presence(&mut statuses, kind, presence);
                    issues.push(ManagerIssue::new(kind, &message));
                    last_error = Some(CatalogError::Unavailable(message));
                }
                Err(error) => {
                    if kind != native {
                        set_presence(&mut statuses, kind, ManagerPresence::Available);
                    }
                    issues.push(ManagerIssue::new(kind, &error));
                    last_error = Some(error);
                }
            }
        }

        let all_disabled = statuses.iter().all(|status| !cx.is_enabled(status.kind));
        if any_ok || all_disabled {
            issues.append(&mut cx.update_errors.lock().unwrap_or_else(|e| e.into_inner()));
            let (store_managed, store_unverified) = self.native.after_listing(&packages);
            Ok(InstalledList {
                programs: Some(std::mem::take(
                    &mut *programs.lock().unwrap_or_else(|e| e.into_inner()),
                )),
                issues,
                packages,
                managers: statuses,
                store_managed,
                store_unverified,
            })
        } else {
            Err((
                last_error
                    .unwrap_or_else(|| CatalogError::Unavailable(NO_MANAGERS_AVAILABLE.into())),
                statuses,
            ))
        }
    }

    /// Packages matching `query`; `source` narrows the search to one source.
    pub fn search(&self, query: &str, source: Option<&str>) -> Result<SearchList, CatalogError> {
        self.search_current(query, source, &AtomicBool::new(false))
    }

    pub fn search_current(
        &self,
        query: &str,
        source: Option<&str>,
        cancelled: &AtomicBool,
    ) -> Result<SearchList, CatalogError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(CatalogError::Cancelled);
        }
        let cx = &Cx {
            search_cancel: Some(cancelled),
            ..self.cx()
        };
        let native = self.native.kind();
        let source = source.map(str::trim).filter(|value| !value.is_empty());
        let all = source.is_none_or(|value| value.eq_ignore_ascii_case("all"));
        // Every manager whose source name is the chosen one (or all of them)
        // is asked at once.
        let wanted = |kind: ManagerKind| {
            all || source.is_some_and(|value| value.eq_ignore_ascii_case(kind.as_str()))
        };
        let is_native_source = |value: &str| {
            self.native
                .sources()
                .iter()
                .any(|name| value.eq_ignore_ascii_case(name))
        };

        let registry = &js_registry::Search::default();
        let mut jobs: Vec<(ManagerKind, Job<'_>)> = Vec::new();
        let native_source = source.filter(|value| is_native_source(value));
        if cx.is_enabled(native) && (all || native_source.is_some()) {
            jobs.push((
                native,
                job(move || {
                    self.native
                        .search(query, native_source, cancelled)
                        .map(Some)
                }),
            ));
        }
        // Scoop also answers for bucket names, which are not fixed sources.
        let is_fixed = |value: &str| {
            is_native_source(value)
                || CLI_SOURCES
                    .iter()
                    .any(|name| value.eq_ignore_ascii_case(name))
        };
        let want_scoop = all
            || source.is_some_and(|value| value.eq_ignore_ascii_case("scoop"))
            || source.is_some_and(|value| !is_fixed(value));
        if want_scoop {
            jobs.push((
                ManagerKind::Scoop,
                job(move || {
                    scoop::search(cx, query)
                        .map(|rows| rows.map(|rows| scoop_bucket_rows(rows, source)))
                }),
            ));
        }
        if wanted(ManagerKind::Chocolatey) {
            jobs.push((
                ManagerKind::Chocolatey,
                job(move || chocolatey::search(cx, query)),
            ));
        }
        for kind in ManagerKind::JS {
            if wanted(kind) {
                jobs.push((kind, job(move || registry.results(cx, kind, query))));
            }
        }
        if wanted(ManagerKind::Pip) {
            jobs.push((ManagerKind::Pip, job(move || pip::search(cx, query))));
        }
        if wanted(ManagerKind::Cargo) {
            jobs.push((
                ManagerKind::Cargo,
                job(move || cargo_mgr::search(cx, query)),
            ));
        }
        if wanted(ManagerKind::DotnetTool) {
            jobs.push((
                ManagerKind::DotnetTool,
                job(move || dotnet_tool::search(cx, query)),
            ));
        }
        for kind in [ManagerKind::PowerShell, ManagerKind::PowerShell7] {
            if wanted(kind) {
                jobs.push((kind, job(move || powershell_mgr::search(cx, kind, query))));
            }
        }
        if wanted(ManagerKind::Vcpkg) {
            jobs.push((ManagerKind::Vcpkg, job(move || vcpkg::search(cx, query))));
        }

        let mut packages = Vec::new();
        let mut any_ok = false;
        let mut issues = Vec::new();
        let mut last_error: Option<CatalogError> = None;
        jobs.retain(|(kind, _)| cx.is_enabled(*kind));
        for (kind, answer) in self.queries.gather(jobs, Some(cancelled)) {
            match answer {
                Ok(Some(rows)) => {
                    packages.extend(rows);
                    any_ok = true;
                }
                Ok(None) => {}
                Err(error) => {
                    issues.push(ManagerIssue::new(kind, &error));
                    last_error = Some(error);
                }
            }
        }
        if cancelled.load(Ordering::Acquire) {
            Err(CatalogError::Cancelled)
        } else if any_ok {
            Ok(SearchList { packages, issues })
        } else {
            Err(last_error.unwrap_or_else(|| CatalogError::Failed(NO_SEARCH_ANSWER.into())))
        }
    }

    pub fn details(&self, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
        let _slot = self.queries.acquire(key.manager, None)?;
        let cx = &self.cx();
        if key.manager == self.native.kind() {
            if !cx.is_enabled(key.manager) {
                return Err(native_disabled(key.manager));
            }
            return self.native.details(key);
        }
        match key.manager {
            ManagerKind::Scoop => scoop::details(cx, key),
            ManagerKind::Chocolatey => chocolatey::details(cx, key),
            ManagerKind::Npm | ManagerKind::Pnpm | ManagerKind::Bun => {
                js_registry::details(cx, key)
            }
            ManagerKind::Pip => pip::details(cx, key),
            ManagerKind::Cargo => cargo_mgr::details(cx, key),
            ManagerKind::DotnetTool => dotnet_tool::details(key),
            ManagerKind::PowerShell | ManagerKind::PowerShell7 => {
                powershell_mgr::details(cx, key.manager, key)
            }
            ManagerKind::Vcpkg => vcpkg::details(cx, key),
            ManagerKind::WinGet => Err(native_disabled(key.manager)),
        }
    }

    /// Runs an install, update or uninstall of a command-line manager. The
    /// native service runs its own operations; `None` says the operation is
    /// its to run, unless it is switched off.
    pub fn run_operation(
        &self,
        operation: &QueuedOperation,
        cancel: &Cancel,
        on_progress: impl FnMut(OperationProgress),
    ) -> Option<Result<(), CatalogError>> {
        if cancel.is_cancelled() {
            return Some(Err(CatalogError::Cancelled));
        }
        let kind = operation.key.manager;
        let cx = &mut Cx {
            search_cancel: Some(cancel.flag()),
            ..self.cx()
        };
        if kind.is_js()
            && (!operation.key.source.eq_ignore_ascii_case(kind.as_str())
                || !powerkit_core::power_store::valid_js_package_id(&operation.key.id))
        {
            return Some(Err(CatalogError::Failed(
                "Invalid JavaScript registry package identity".into(),
            )));
        }
        if kind == self.native.kind() {
            return (!cx.is_enabled(kind)).then(|| Err(native_disabled(kind)));
        }
        let _slot = match self.queries.acquire(kind, Some(cancel.flag())) {
            Ok(slot) => slot,
            Err(error) => return Some(Err(error)),
        };
        if operation.setup.is_none() {
            if let Err(error) = cx.verify_target(operation) {
                return Some(Err(error));
            }
        } else if kind != ManagerKind::Chocolatey
            || !operation
                .setup
                .is_some_and(|setup| setup.operation() == *operation)
        {
            return Some(Err(CatalogError::Failed("Invalid manager setup".into())));
        }
        Some(match kind {
            ManagerKind::Scoop => scoop::run_operation(cx, operation, cancel, on_progress),
            ManagerKind::Chocolatey => {
                chocolatey::run_operation(cx, operation, cancel, on_progress)
            }
            ManagerKind::Npm => npm::run_operation(cx, operation, cancel, on_progress),
            ManagerKind::Pnpm | ManagerKind::Bun => {
                global_js::run_operation(cx, operation, cancel, on_progress)
            }
            ManagerKind::Pip => pip::run_operation(cx, operation, cancel, on_progress),
            ManagerKind::Cargo => cargo_mgr::run_operation(cx, operation, cancel, on_progress),
            ManagerKind::DotnetTool => {
                dotnet_tool::run_operation(cx, operation, cancel, on_progress)
            }
            ManagerKind::PowerShell | ManagerKind::PowerShell7 => {
                powershell_mgr::run_operation(cx, kind, operation, cancel, on_progress)
            }
            ManagerKind::Vcpkg => vcpkg::run_operation(cx, operation, cancel, on_progress),
            ManagerKind::WinGet => Err(native_disabled(kind)),
        })
    }

    /// Where a manager's program is and which version it reports.
    pub fn probe(&self, kind: ManagerKind) -> ManagerProbe {
        let _slot = self.queries.acquire(kind, None);
        probe::probe(&self.cx(), kind)
    }
}

fn native_disabled(kind: ManagerKind) -> CatalogError {
    CatalogError::Unavailable(format!(
        "{} is turned off in PowerStore settings",
        kind.as_str()
    ))
}

/// Scoop answers every bucket at once; a bucket name as the source keeps only
/// that bucket.
fn scoop_bucket_rows(rows: Vec<PackageSummary>, source: Option<&str>) -> Vec<PackageSummary> {
    match source {
        Some(value)
            if !value.eq_ignore_ascii_case("all") && !value.eq_ignore_ascii_case("scoop") =>
        {
            rows.into_iter()
                .filter(|package| package.key.source.eq_ignore_ascii_case(value))
                .collect()
        }
        _ => rows,
    }
}

fn set_presence(statuses: &mut [ManagerStatus], kind: ManagerKind, presence: ManagerPresence) {
    if let Some(status) = statuses.iter_mut().find(|status| status.kind == kind) {
        status.presence = presence;
    }
}

#[cfg(test)]
mod tests;
