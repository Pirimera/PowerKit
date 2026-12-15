//! Spawn package-manager CLI children off the UI thread with bounded waits.
//!
//! Each child joins a Job Object so cancel and timeout end the whole process tree
//! (`.cmd` shims start `cmd.exe`, which starts the real tool). Stdout and stderr drain
//! on separate threads, so a chatty stream cannot fill its pipe and stall the child.
//! Readers that outlive the child (a grandchild still holds the pipe) are abandoned
//! after a short grace period instead of blocking the worker thread.
use super::broker::terminate_pid;
use super::winget::ManagerError;
use powerkit_app::controller::power_store::CatalogError;
use powerkit_app::controller::power_store::managers::{ProgramOutput, ProgramRun, Programs};
use std::collections::VecDeque;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
};
mod search_path;
pub(super) use search_path::with_current_path;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Upper bound for list, search, details and probe commands. Installs, updates and
/// uninstalls have no limit; the user cancels them.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);
/// How long the pipes may stay open after the child exits or is terminated.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// A query must parse the entire document. Diagnostics and operation output
/// only retain the final part of a long log.
const MAX_QUERY_BYTES: usize = 16 * 1024 * 1024;
const MAX_LOG_BYTES: usize = 256 * 1024;

/// Use PATH as refreshed by installers without mutating the host's environment.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let dirs = search_path::current();
    find_in_dirs(dirs, name).or_else(|| {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        local_vcpkg(name, &local)
    })
}

fn local_vcpkg(name: &str, local: &Path) -> Option<PathBuf> {
    if name != "vcpkg" || !local.is_absolute() {
        return None;
    }
    let executable = local.join(r"PowerKit\Tools\vcpkg\vcpkg.exe");
    executable.is_file().then_some(executable)
}

/// Only programs Windows can start directly are accepted: `.ps1` scripts and extensionless
/// shell shims (Scoop's `shims\scoop` is a `/bin/sh` script) fail to spawn, so a directory
/// holding only those is treated as "not installed" instead of a broken program.
fn find_in_dirs(dirs: impl IntoIterator<Item = PathBuf>, name: &str) -> Option<PathBuf> {
    const EXTENSIONS: [&str; 3] = [".exe", ".cmd", ".bat"];
    for dir in dirs {
        // Windows exposes a Python placeholder that launches the Store. A real
        // interpreter installed later on PATH must remain discoverable. Python
        // Store packages expose pip or py aliases separately.
        if name == "python" && dir.ends_with(r"Microsoft\WindowsApps") {
            continue;
        }
        for extension in EXTENSIONS {
            let candidate = dir.join(format!("{name}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The origin, path and page size are fixed. Only the UTF-8 query is encoded.
fn registry_url(query: &str) -> String {
    use std::fmt::Write;
    let mut url = String::from("https://registry.npmjs.org/-/v1/search?size=50&text=");
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'~') {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

#[test]
fn registry_search_encodes_scope_separators_and_unicode_as_data() {
    assert_eq!(
        registry_url("@a/z &ü#"),
        "https://registry.npmjs.org/-/v1/search?size=50&text=%40a%2Fz%20%26%C3%BC%23"
    );
}

/// Package-manager programs on Windows: looked up on PATH and run in a Job
/// Object. An operation (with a cancel handle) has no time limit; a query is
/// bounded by [`QUERY_TIMEOUT`].
pub struct Runner;
impl Programs for Runner {
    fn environment(
        &self,
        kind: powerkit_core::power_store::ManagerKind,
        program: &Path,
        prefix: &[String],
        cancelled: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Option<String>, CatalogError> {
        // A shim's target can change while the PATH entry stays the same.
        let resolved = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
        let mut identity = resolved
            .to_str()
            .ok_or_else(|| CatalogError::Failed("Invalid manager path".into()))?
            .to_owned();
        if kind == powerkit_core::power_store::ManagerKind::Pip {
            // py.exe may switch Python versions or virtual environments.
            let args: &[&str] = if prefix.is_empty() {
                &["--version"]
            } else {
                &[
                    "-c",
                    "import sys; print(ascii((sys.executable, sys.prefix)))",
                ]
            };
            let output = self.run(program, args, ProgramRun::Query(cancelled))?;
            if output.code != Some(0) || output.stdout.trim().is_empty() {
                return Err(CatalogError::Failed(
                    "Could not identify the Python environment".into(),
                ));
            }
            identity.push('\n');
            identity.push_str(output.stdout.trim());
        }
        Ok(Some(identity))
    }
    fn find(&self, name: &str) -> Option<PathBuf> {
        find_on_path(name)
    }
    fn var(&self, name: &str) -> Option<std::ffi::OsString> {
        std::env::var_os(name)
    }
    fn registry_search(
        &self,
        query: &str,
        cancelled: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<String, CatalogError> {
        let url = registry_url(query);
        let body = super::http::download(&url, 2 * 1024 * 1024, Duration::from_secs(20), cancelled);
        if ProgramRun::Query(cancelled).is_cancelled() {
            return Err(CatalogError::Cancelled);
        }
        body.and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or_else(|| {
                CatalogError::Failed("Could not read the npm registry search response".into())
            })
    }
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        mode: ProgramRun<'_>,
    ) -> Result<ProgramOutput, CatalogError> {
        let mut command = Command::new(program);
        command.args(args);
        with_current_path(&mut command);
        let label = program_label(program);
        let timeout = matches!(mode, ProgramRun::Query(_)).then_some(QUERY_TIMEOUT);
        Ok(run(&label, command, mode, timeout)?)
    }
}

/// Runs a prepared command bounded by `timeout` and returns its stdout whatever the
/// exit status; the caller parses its own protocol (the WinGet worker child).
pub fn run_command_stdout(
    label: &str,
    command: Command,
    timeout: Duration,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<String, ManagerError> {
    run(label, command, ProgramRun::Query(cancelled), Some(timeout)).map(|captured| captured.stdout)
}

fn program_label(program: &Path) -> String {
    program
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("cli")
        .to_string()
}

pub(super) fn run(
    label: &str,
    mut command: Command,
    mode: ProgramRun<'_>,
    timeout: Option<Duration>,
) -> Result<ProgramOutput, ManagerError> {
    if mode.is_cancelled() {
        return Err(ManagerError::Cancelled);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|error| ManagerError::Operation(format!("{label} could not start: {error}")))?;
    // A grandchild started before this assignment escapes the job; DRAIN_GRACE still
    // bounds the wait for any pipe it keeps open.
    let tree = ProcessTree::adopt(&child);
    if let ProgramRun::Operation(cancel) = mode {
        // The direct child ends at once; the loop below then ends its tree.
        let pid = child.id();
        cancel.attach(move || {
            let _ = terminate_pid(pid);
        });
    }
    let query = matches!(mode, ProgramRun::Query(_));
    let pipes = Pipes::drain(&mut child, query);
    let started = Instant::now();
    let outcome = loop {
        if mode.is_cancelled() {
            break Err(ManagerError::Cancelled);
        }
        if let Some(limit) = timeout.filter(|limit| started.elapsed() >= *limit) {
            break Err(ManagerError::Operation(format!(
                "{label} did not finish within {} s",
                limit.as_secs()
            )));
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => thread::sleep(POLL),
            Err(error) => break Err(ManagerError::Operation(format!("wait failed: {error}"))),
        }
    };
    if let ProgramRun::Operation(cancel) = mode {
        cancel.detach();
    }
    if outcome.is_err() {
        if let Some(tree) = &tree {
            tree.terminate();
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    let status = outcome?;
    let (stdout, stderr) = pipes.collect(label, query, DRAIN_GRACE)?;
    Ok(ProgramOutput {
        code: status.code(),
        stdout,
        stderr,
    })
}

/// Owns a Job Object holding one CLI child and every process it starts afterwards.
/// The job is not kill-on-close: a successful install may leave processes that the
/// package started on purpose. Only cancel and timeout terminate it.
struct ProcessTree(HANDLE);

impl ProcessTree {
    /// `None` when Windows refuses the job; the caller then kills the direct child only.
    fn adopt(child: &Child) -> Option<Self> {
        // SAFETY: null attributes and name create an unnamed job; the returned handle
        // is owned by `Self` and closed in Drop.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let tree = Self(job);
        // SAFETY: `job` is live, and the child's process handle stays open while
        // `child` is borrowed; assignment does not transfer either handle.
        let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) };
        (assigned != 0).then_some(tree)
    }

    fn terminate(&self) {
        // SAFETY: self.0 is the job handle owned by this value.
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        // SAFETY: self.0 is the owned job handle; closing it leaves the processes running.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Each reader drains its entire stream independently and sends at most
/// one bounded answer. Capping a channel of chunks would deadlock a child
/// with more output than the channel can hold while the parent waits.
struct Pipes {
    stdout: Receiver<Capture>,
    stderr: Receiver<Capture>,
}

impl Pipes {
    fn drain(child: &mut Child, query: bool) -> Self {
        let limit = if query {
            MAX_QUERY_BYTES
        } else {
            MAX_LOG_BYTES
        };
        Self {
            stdout: spawn_reader(child.stdout.take().expect("piped stdout"), limit),
            stderr: spawn_reader(child.stderr.take().expect("piped stderr"), MAX_LOG_BYTES),
        }
    }

    fn collect(
        self,
        label: &str,
        query: bool,
        grace: Duration,
    ) -> Result<(String, String), ManagerError> {
        let deadline = Instant::now() + grace;
        let receive = |rx: Receiver<Capture>| {
            rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        };
        let stdout = receive(self.stdout);
        if query && stdout.as_ref().is_none_or(|output| output.incomplete) {
            return Err(ManagerError::Operation(format!(
                "{label} output was incomplete or exceeded {MAX_QUERY_BYTES} bytes"
            )));
        }
        let stderr = receive(self.stderr);
        Ok((
            stdout.map(Capture::text).unwrap_or_default(),
            stderr.map(Capture::text).unwrap_or_default(),
        ))
    }
}

struct Capture {
    bytes: VecDeque<u8>,
    incomplete: bool,
}

impl Capture {
    fn text(mut self) -> String {
        let text = String::from_utf8_lossy(self.bytes.make_contiguous());
        if self.incomplete {
            format!("[output truncated]\n{text}")
        } else {
            text.into_owned()
        }
    }
}

fn spawn_reader(mut pipe: impl Read + Send + 'static, limit: usize) -> Receiver<Capture> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut buffer = [0u8; 8192];
        let mut bytes = VecDeque::new();
        let mut incomplete = false;
        loop {
            let read = match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    incomplete = true;
                    break;
                }
            };
            let overflow = (bytes.len() + read).saturating_sub(limit);
            if overflow > 0 {
                incomplete = true;
                bytes.drain(..overflow.min(bytes.len()));
            }
            bytes.extend(&buffer[read.saturating_sub(limit)..read]);
        }
        let _ = tx.send(Capture { bytes, incomplete });
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "queries the public npm registry"]
    fn live_registry_search_returns_typescript() {
        let body = Runner.registry_search("typescript", None).unwrap();
        let rows = powerkit_core::power_store::parse_npm_search_json(&body).unwrap();
        assert!(
            rows.iter()
                .any(|(name, version, _)| name == "typescript" && !version.is_empty())
        );
    }
    use powerkit_app::controller::power_store::managers::Cancel;

    fn cmd(script: &str) -> Command {
        let mut command = Command::new("cmd.exe");
        command.args(["/d", "/c"]).raw_arg(script);
        command
    }

    #[test]
    fn skips_extensionless_shims_and_powershell_scripts() {
        let root = std::env::temp_dir().join(format!("powerkit-path-{}", std::process::id()));
        let shims = root.join("shims");
        let tools = root.join("tools");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(shims.join("scoop"), "#!/bin/sh\n").unwrap();
        std::fs::write(shims.join("scoop.ps1"), "").unwrap();
        std::fs::write(tools.join("scoop.cmd"), "").unwrap();
        std::fs::write(tools.join("npm.ps1"), "").unwrap();

        let found = find_in_dirs([shims.clone(), tools.clone()], "scoop");
        assert_eq!(found, Some(tools.join("scoop.cmd")));
        assert_eq!(find_in_dirs([shims.clone(), tools.clone()], "npm"), None);
        assert_eq!(find_in_dirs([shims.clone()], "scoop"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn installed_interpreter_beats_a_placeholder_and_local_fallback_is_vcpkg_only() {
        let root = std::env::temp_dir().join(format!("powerkit-setup-{}", std::process::id()));
        let aliases = root.join(r"Microsoft\WindowsApps");
        let python = root.join("Python");
        let tools = root.join(r"PowerKit\Tools\vcpkg");
        for dir in [&aliases, &python, &tools] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(aliases.join("python.exe"), []).unwrap();
        std::fs::write(python.join("python.exe"), []).unwrap();
        std::fs::write(tools.join("vcpkg.exe"), []).unwrap();
        std::fs::write(tools.join("npm.cmd"), []).unwrap();
        assert_eq!(find_in_dirs([aliases.clone()], "python"), None);
        assert_eq!(
            find_in_dirs([aliases, python.clone()], "python"),
            Some(python.join("python.exe"))
        );
        assert_eq!(local_vcpkg("vcpkg", &root), Some(tools.join("vcpkg.exe")));
        assert_eq!(local_vcpkg("npm", &root), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_full_stderr_pipe_does_not_stall_stdout() {
        // ~200 KB on stderr is far past the pipe buffer; reading stdout first used to hang.
        let script = "\"(for /l %i in (1,1,4000) do @echo 0123456789012345678901234567890123456789 1>&2) & echo done\"";
        let captured = run(
            "cmd",
            cmd(script),
            ProgramRun::Query(None),
            Some(Duration::from_secs(60)),
        )
        .unwrap();
        assert_eq!(captured.code, Some(0));
        assert_eq!(captured.stdout.trim(), "done");
        assert!(captured.stderr.len() > 150_000);
    }

    #[test]
    fn timeout_ends_the_process_tree_promptly() {
        // cmd.exe starts ping, which inherits the pipes; killing cmd.exe alone would
        // leave the readers waiting for ping's 30 seconds.
        let started = Instant::now();
        let result = run(
            "cmd",
            cmd("ping -n 30 127.0.0.1"),
            ProgramRun::Query(None),
            Some(Duration::from_millis(500)),
        );
        assert!(
            matches!(result, Err(ManagerError::Operation(message)) if message.contains("did not finish"))
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn pre_cancelled_operations_and_queries_never_attempt_to_spawn() {
        let cancel = Cancel::default();
        cancel.cancel();
        let obsolete = std::sync::atomic::AtomicBool::new(true);
        for mode in [
            ProgramRun::Operation(&cancel),
            ProgramRun::Query(Some(&obsolete)),
        ] {
            // Attempting to launch a missing tool would be a start error.
            let result = run(
                "missing",
                Command::new("no-such-dir/definitely-missing-tool"),
                mode,
                None,
            );
            assert!(matches!(result, Err(ManagerError::Cancelled)));
        }
    }

    #[test]
    fn a_superseded_query_can_stop_a_slow_child() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let flag = AtomicBool::new(false);
        let started = Instant::now();
        let result = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(300));
                flag.store(true, Ordering::Release);
            });
            run(
                "cmd",
                cmd("ping -n 30 127.0.0.1"),
                ProgramRun::Query(Some(&flag)),
                Some(Duration::from_secs(5)),
            )
        });
        assert!(matches!(result, Err(ManagerError::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn failed_commands_keep_both_streams_and_their_exit_status() {
        let output = run(
            "cmd",
            cmd("echo data & echo broken 1>&2 & exit 1"),
            ProgramRun::Query(None),
            Some(Duration::from_secs(30)),
        )
        .unwrap();
        assert_eq!(output.code, Some(1));
        assert_eq!(output.stdout.trim(), "data");
        assert_eq!(output.stderr.trim(), "broken");
    }

    #[test]
    fn oversized_results_are_never_parsed_and_logs_keep_a_bounded_tail() {
        let pipes = || Pipes {
            stdout: spawn_reader(std::io::Cursor::new(vec![b'x'; 50_000]), 40),
            stderr: spawn_reader(std::io::Cursor::new(b"0123456789"), 4),
        };
        let error = pipes().collect("sample", true, DRAIN_GRACE).unwrap_err();
        assert!(error.to_string().contains("incomplete"));
        let (stdout, stderr) = pipes().collect("sample", false, DRAIN_GRACE).unwrap();
        assert_eq!(stdout, format!("[output truncated]\n{}", "x".repeat(40)));
        assert_eq!(stderr, "[output truncated]\n6789");
    }
}
