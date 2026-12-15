//! Install, update and uninstall operations: kinds, progress and the serial queue.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Install,
    Update,
    Uninstall,
}

impl OperationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Update => "update",
            Self::Uninstall => "uninstall",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "install" => Self::Install,
            "update" => Self::Update,
            "uninstall" => Self::Uninstall,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressStage {
    Queued,
    Downloading,
    Installing,
    Uninstalling,
    Finishing,
}

impl ProgressStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Downloading => "downloading",
            Self::Installing => "installing",
            Self::Uninstalling => "uninstalling",
            Self::Finishing => "finishing",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "queued" => Self::Queued,
            "downloading" => Self::Downloading,
            "installing" => Self::Installing,
            "uninstalling" => Self::Uninstalling,
            "finishing" => Self::Finishing,
            _ => return None,
        })
    }
}

/// Progress of the running operation. `percent` is absent when the manager reports none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationProgress {
    pub stage: ProgressStage,
    pub percent: Option<u8>,
}

impl OperationProgress {
    /// `fraction` is the manager's 0.0–1.0 value; zero, negative and NaN mean "unknown".
    pub fn new(stage: ProgressStage, fraction: f64) -> Self {
        Self {
            stage,
            percent: (fraction > 0.0).then(|| (fraction.min(1.0) * 100.0).round() as u8),
        }
    }
}

/// Identity of an installed instance when the user requested the operation.
/// A requested installer version or scope is not evidence of the installed one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledTarget {
    pub version: String,
    pub scope: Option<String>,
}

impl InstalledTarget {
    pub fn from_row(package: &PackageSummary) -> Option<Self> {
        Some(Self {
            version: package.version.clone()?,
            scope: package.scope.clone(),
        })
    }

    pub fn matches(&self, package: &PackageSummary) -> bool {
        package.version.as_ref() == Some(&self.version) && package.scope == self.scope
    }
}

/// The CLI and environment that supplied an inventory. Session only. Never
/// deserialize a program from a package document, history record or cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerProgram {
    pub executable: String,
    pub configured: Option<String>,
    pub environment: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedOperation {
    pub program: Option<std::sync::Arc<ManagerProgram>>,
    /// Set only for a reviewed manager setup, never for a package import or CLI request.
    pub setup: Option<ManagerSetup>,
    pub kind: OperationKind,
    pub key: PackageKey,
    pub name: String,
    pub installed: Option<InstalledTarget>,
    pub options: InstallOptions,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperationQueue {
    // Preserve identity across removals, reordering and a subsequent queue clear.
    // A stale click must never cancel the item that just took the old one's place.
    serial: u64,
    items: VecDeque<(u64, QueuedOperation)>,
    // At most one entry per kind. Keep the earliest ID for the row action.
    by_package: std::collections::HashMap<PackageKey, Vec<(u64, OperationKind)>>,
}

impl OperationQueue {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn push(&mut self, operation: QueuedOperation) {
        if operation.key.is_own_package()
            && matches!(
                operation.kind,
                OperationKind::Update | OperationKind::Uninstall
            )
        {
            return;
        }
        // Page and tray "Update all" can both name the same package; it runs once.
        let pending = self.by_package.entry(operation.key.clone()).or_default();
        if pending.iter().any(|(_, kind)| *kind == operation.kind) {
            return;
        }
        self.serial += 1;
        pending.push((self.serial, operation.kind));
        self.items.push_back((self.serial, operation));
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.by_package.clear();
    }

    pub fn pop_front(&mut self) -> Option<QueuedOperation> {
        self.pop_with_id().map(|(_, operation)| operation)
    }

    pub fn pop_with_id(&mut self) -> Option<(u64, QueuedOperation)> {
        self.take(0)
    }

    pub fn pending_for(&self, key: &PackageKey) -> Option<(u64, OperationKind)> {
        self.by_package.get(key)?.first().copied()
    }

    fn take(&mut self, index: usize) -> Option<(u64, QueuedOperation)> {
        let (id, operation) = self.items.remove(index)?;
        if let Some(pending) = self.by_package.get_mut(&operation.key) {
            pending.retain(|(serial, _)| *serial != id);
            if pending.is_empty() {
                self.by_package.remove(&operation.key);
            }
        }
        Some((id, operation))
    }

    pub fn remove_at(&mut self, index: usize) -> Option<QueuedOperation> {
        self.take(index).map(|(_, operation)| operation)
    }

    pub fn remove_id(&mut self, id: u64) -> Option<QueuedOperation> {
        let index = self.items.iter().position(|(serial, _)| *serial == id)?;
        self.remove_at(index)
    }

    pub fn iter(&self) -> impl Iterator<Item = &QueuedOperation> {
        self.items.iter().map(|(_, operation)| operation)
    }

    pub fn with_ids(&self) -> impl Iterator<Item = (u64, &QueuedOperation)> {
        self.items
            .iter()
            .map(|(serial, operation)| (*serial, operation))
    }
}
