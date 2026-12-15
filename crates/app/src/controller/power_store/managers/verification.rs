//! Resolve one command per inventory or operation. A queued request can use
//! only the program and environment that supplied the reviewed rows.
use super::super::ProgramMap;
use super::*;
use powerkit_core::power_store::{ManagerProgram, OperationKind};

#[derive(Clone)]
pub(super) struct Invocation {
    kind: ManagerKind,
    program: PathBuf,
    prefix: Vec<String>,
}

fn changed() -> CatalogError {
    CatalogError::Failed(
        "Package or manager changed. Refresh the list and review the operation again.".into(),
    )
}

impl Cx<'_> {
    pub(super) fn pinned_program(&self, kind: ManagerKind) -> Option<(PathBuf, Vec<String>)> {
        self.pinned
            .as_ref()
            .filter(|p| p.kind == kind)
            .map(|p| (p.program.clone(), p.prefix.clone()))
    }

    pub(super) fn checking_target(&self) -> bool {
        self.verifying
    }

    fn bind(&mut self, kind: ManagerKind) -> Result<Option<ManagerProgram>, CatalogError> {
        self.check_search()?;
        if !self.is_enabled(kind) {
            return Ok(None);
        }
        let command = if kind == ManagerKind::Pip {
            pip::pip_invocation(self)
        } else {
            probe::locate(self, kind)
        };
        let Some((program, prefix)) = command else {
            return Ok(None);
        };
        let executable = program.to_str().ok_or_else(changed)?.to_owned();
        let configured = self.settings(kind).executable;
        let environment = self
            .programs
            .environment(kind, &program, &prefix, self.search_cancel)?;
        self.pinned = Some(Invocation {
            kind,
            program,
            prefix,
        });
        Ok(Some(ManagerProgram {
            executable,
            configured,
            environment,
        }))
    }

    fn local_rows(&self, kind: ManagerKind) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
        match kind {
            ManagerKind::Scoop => scoop::list_installed(self),
            ManagerKind::Chocolatey => chocolatey::list_installed(self),
            ManagerKind::Npm => npm::list_installed(self),
            ManagerKind::Pnpm | ManagerKind::Bun => global_js::list_installed(self, kind),
            ManagerKind::Pip => pip::list_installed(self),
            ManagerKind::Cargo => cargo_mgr::list_installed(self),
            ManagerKind::DotnetTool => dotnet_tool::list_installed(self),
            ManagerKind::PowerShell | ManagerKind::PowerShell7 => {
                powershell_mgr::list_installed(self, kind)
            }
            ManagerKind::Vcpkg => vcpkg::list_installed(self),
            ManagerKind::WinGet => Err(changed()),
        }
    }

    pub(super) fn inventory_rows(
        &self,
        kind: ManagerKind,
        programs: &Mutex<ProgramMap>,
    ) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
        let mut cx = self.clone();
        let Some(identity) = cx.bind(kind)? else {
            return Ok(None);
        };
        let rows = cx.local_rows(kind)?;
        if rows.is_some() {
            programs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(kind, std::sync::Arc::new(identity));
        }
        Ok(rows)
    }

    pub(super) fn verify_target(&mut self, op: &QueuedOperation) -> Result<(), CatalogError> {
        let kind = op.key.manager;
        let expected = op.program.as_deref().ok_or_else(changed)?;
        if self.settings(kind).executable != expected.configured
            || self.bind(kind)?.as_ref() != Some(expected)
        {
            return Err(changed());
        }
        if op.kind == OperationKind::Install {
            return Ok(());
        }
        // Read just this manager's local inventory, without outdated or
        // gallery queries. Do not authorize missing or ambiguous installations.
        self.verifying = true;
        let rows = self.local_rows(kind)?.ok_or_else(changed)?;
        let mut candidates = rows.iter().filter(|p| p.key == op.key);
        let row = candidates.next().ok_or_else(changed)?;
        if candidates.next().is_some()
            || !op
                .installed
                .as_ref()
                .is_some_and(|target| target.matches(row))
        {
            return Err(changed());
        }
        self.check_search()
    }
}
