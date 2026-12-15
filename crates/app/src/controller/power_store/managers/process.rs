//! Process port shared by CLI package managers and the Windows runner.
use super::CatalogError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Read-only queries have a deadline. Mutating operations only end on a
/// result or an explicit cancellation request from the operation queue.
#[derive(Clone, Copy)]
pub enum ProgramRun<'a> {
    Query(Option<&'a AtomicBool>),
    Operation(&'a Cancel),
}

impl ProgramRun<'_> {
    pub fn is_cancelled(self) -> bool {
        match self {
            Self::Query(flag) => flag.is_some_and(|flag| flag.load(Ordering::Acquire)),
            Self::Operation(cancel) => cancel.is_cancelled(),
        }
    }
}

/// Adapters interpret manager-specific nonzero exit codes before discarding output.
#[derive(Debug)]
pub struct ProgramOutput {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl ProgramOutput {
    pub(super) fn failure(&self, program: &Path) -> CatalogError {
        let error = self.stderr.trim();
        if !error.is_empty() {
            return CatalogError::Failed(error.to_string());
        }
        let label = program
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("cli");
        CatalogError::Failed(match self.code {
            Some(code) => format!("{label} exited with code {code}"),
            None => format!("{label} exited without a status code"),
        })
    }

    pub(super) fn into_stdout(self, program: &Path) -> Result<String, CatalogError> {
        if self.code == Some(0) {
            Ok(self.stdout)
        } else {
            Err(self.failure(program))
        }
    }
}

/// Starting package-manager programs.
pub trait Programs: Send + Sync {
    /// A runtime may redirect one launcher to several environments. The
    /// opaque identity never leaves the session or enters the history.
    fn environment(
        &self,
        _kind: super::ManagerKind,
        _program: &Path,
        _prefix: &[String],
        _cancelled: Option<&AtomicBool>,
    ) -> Result<Option<String>, CatalogError> {
        Ok(None)
    }
    /// The first program called `name` on the search path that the platform
    /// can start directly.
    fn find(&self, name: &str) -> Option<PathBuf>;
    /// An environment variable as the programs would see it. Adapters read
    /// the environment only through this, so a manager's home is found the
    /// same way the manager finds it.
    fn var(&self, name: &str) -> Option<std::ffi::OsString>;
    /// Fetch one page of public package names, without requiring a Node installation.
    fn registry_search(
        &self,
        query: &str,
        cancelled: Option<&AtomicBool>,
    ) -> Result<String, CatalogError>;

    /// A completed command reports its exit code and both output streams.
    /// Failure to start, a timeout or cancellation returns an error.
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        run: ProgramRun<'_>,
    ) -> Result<ProgramOutput, CatalogError>;
}

/// A request to stop a running operation. The session keeps one end; the
/// platform attaches how to end the program once it has started one.
#[derive(Clone, Default)]
pub struct Cancel(Arc<CancelState>);
#[derive(Default)]
struct CancelState {
    requested: AtomicBool,
    stop: Mutex<Option<Box<dyn FnMut() + Send>>>,
}
impl Cancel {
    pub(super) fn flag(&self) -> &AtomicBool {
        &self.0.requested
    }
    /// Asks the operation to stop. A request made before a program runs is
    /// remembered.
    pub fn cancel(&self) {
        self.0.requested.store(true, Ordering::SeqCst);
        let mut stop = self
            .0
            .stop
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(stop) = stop.as_mut() {
            stop();
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.requested.load(Ordering::SeqCst)
    }
    /// Attaches how to end the running program. If cancel was already
    /// requested, `stop` runs at once.
    pub fn attach(&self, mut stop: impl FnMut() + Send + 'static) {
        let mut slot = self
            .0
            .stop
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if self.is_cancelled() {
            stop();
        }
        *slot = Some(Box::new(stop));
    }
    /// The program ended; a later cancel has nothing to end.
    pub fn detach(&self) {
        *self
            .0
            .stop
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_failures_report_stderr_or_the_numeric_code() {
        let program = Path::new("synthetic.exe");
        let output = |stderr: &str| ProgramOutput {
            code: Some(1),
            stdout: "partial".into(),
            stderr: stderr.into(),
        };
        assert_eq!(
            output(" no result ").into_stdout(program),
            Err(CatalogError::Failed("no result".into()))
        );
        assert_eq!(
            output("").into_stdout(program),
            Err(CatalogError::Failed(
                "synthetic.exe exited with code 1".into()
            ))
        );
    }
}
