//! The two approved user installations that have no WinGet package. Only
//! fixed download sources and commands can reach the cancellable CLI runner.
use super::cli_process;
use powerkit_app::controller::power_store::CatalogError;
use powerkit_app::controller::power_store::managers::{Cancel, ProgramOutput, ProgramRun};
use powerkit_core::power_store::{ManagerKind, OperationProgress, ProgressStage};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{env, fs, io};
use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, MoveFileW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

// Update the raw GitHub commit and the SHA-256 of the unmodified bytes together.
const SCOOP_URL: &str = "https://raw.githubusercontent.com/ScoopInstaller/Install/e983215f03f87e63e341337fe106fb5fc9c35bd1/install.ps1";
const SCOOP_SHA256: &str = "4D2E09DDC6DEBA5268DC8125F5234C16327CC3F39B104172E91FE3838AC9C639";
const VCPKG_TAG: &str = "2026.10.16";
const VCPKG_COMMIT: &str = "9eec002df1cd109f8f104cd966a763daf9751489";

pub(super) fn install(
    kind: ManagerKind,
    cancel: &Cancel,
    progress: &mut dyn FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    check(cancel)?;
    if !matches!(kind, ManagerKind::Scoop | ManagerKind::Vcpkg) {
        return Err(CatalogError::Failed("Unsupported installer".into()));
    }
    let tools = directory("LOCALAPPDATA")?.join(r"PowerKit\Tools");
    let target = match kind {
        ManagerKind::Scoop if env::var_os("SCOOP").is_some_and(|s| !s.is_empty()) => {
            directory("SCOOP")?
        }
        ManagerKind::Scoop => directory("USERPROFILE")?.join("scoop"),
        _ => tools.join("vcpkg"),
    };
    require_new(&target)?;
    let stage = Stage::create(&tools).map_err(io_failure)?;
    let ps = powershell()?;
    progress(OperationProgress::new(ProgressStage::Downloading, 0.0));
    if kind == ManagerKind::Scoop {
        install_scoop(&stage.path, &target, &ps, cancel, progress)?;
    } else {
        install_vcpkg(&stage.path, &target, &ps, cancel, progress)?;
    }
    progress(OperationProgress::new(ProgressStage::Finishing, 0.0));
    Ok(())
}

fn install_scoop(
    stage: &Path,
    target: &Path,
    ps: &Path,
    cancel: &Cancel,
    progress: &mut dyn FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    // Never interpolate a path from the environment into PowerShell code.
    let mut download = shell(ps, stage);
    download.arg("-Command").arg(format!(
        "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; \
         Invoke-WebRequest -UseBasicParsing -Uri '{SCOOP_URL}' -OutFile .\\install.ps1 \
         -MaximumRedirection 0 -TimeoutSec 90"
    ));
    run(download, cancel)?;
    // Keep the file read-only to other opens from verification through execution.
    let _guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(stage.join("install.ps1"))
        .map_err(io_failure)?;
    let mut verify = shell(ps, stage);
    verify.args([
        "-Command",
        "$ErrorActionPreference = 'Stop'; (Get-FileHash -Algorithm SHA256 -LiteralPath .\\install.ps1).Hash",
    ]);
    verify_pin(&run(verify, cancel)?, SCOOP_SHA256)?;
    require_new(target)?;
    progress(OperationProgress::new(ProgressStage::Installing, 0.0));
    let mut installer = shell(ps, stage);
    installer
        .args(["-File", r".\install.ps1", "-ScoopDir"])
        .arg(target);
    run(installer, cancel)?;
    if !target.join(r"shims\scoop.cmd").is_file() {
        return Err(CatalogError::Failed(
            "Scoop did not create its command shim".into(),
        ));
    }
    Ok(())
}

fn install_vcpkg(
    stage: &Path,
    target: &Path,
    ps: &Path,
    cancel: &Cancel,
    progress: &mut dyn FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    let git = cli_process::find_on_path("git")
        .filter(|p| p.is_absolute() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .ok_or_else(|| CatalogError::Unavailable("vcpkg requires Git for Windows".into()))?;
    let git_command = || {
        let mut command = Command::new(&git);
        // No inherited work tree, URL substitutions, hook templates, credentials
        // or certificate overrides for this public, pinned repository.
        for (key, _) in env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
            {
                command.env_remove(key);
            }
        }
        command
            .current_dir(stage)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    };
    let mut clone = git_command();
    clone.args([
        "clone",
        "--depth",
        "1",
        "--branch",
        VCPKG_TAG,
        "--single-branch",
        "https://github.com/microsoft/vcpkg.git",
        "vcpkg",
    ]);
    run(clone, cancel)?;
    let mut verify = git_command();
    verify.args(["-C", "vcpkg", "rev-parse", "--verify", "HEAD"]);
    verify_pin(&run(verify, cancel)?, VCPKG_COMMIT)?;
    let repo = stage.join("vcpkg");
    progress(OperationProgress::new(ProgressStage::Installing, 0.0));
    // Invoke the script behind bootstrap-vcpkg.bat with the user's normal
    // execution policy. The batch wrapper overrides that policy.
    let mut bootstrap = shell(ps, &repo);
    bootstrap.args(["-File", r".\scripts\bootstrap.ps1", "-disableMetrics"]);
    run(bootstrap, cancel)?;
    check(cancel)?;
    publish(&repo, target)
}

fn shell(ps: &Path, directory: &Path) -> Command {
    let mut command = Command::new(ps);
    command
        .current_dir(directory)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive"]);
    command
}

fn powershell() -> Result<PathBuf, CatalogError> {
    let mut buffer = [0u16; 260];
    // SAFETY: the caller owns this writable buffer for the entire synchronous
    // call. No UI affinity or retained pointer, and the length excludes NUL.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(CatalogError::Unavailable(
            "Windows system directory not found".into(),
        ));
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

fn run(mut command: Command, cancel: &Cancel) -> Result<String, CatalogError> {
    check(cancel)?;
    cli_process::with_current_path(&mut command);
    let output = cli_process::run("PowerStore", command, ProgramRun::Operation(cancel), None)?;
    check(cancel)?;
    checked_output(output)
}

fn checked_output(output: ProgramOutput) -> Result<String, CatalogError> {
    if output.code == Some(0) {
        return Ok(output.stdout);
    }
    let detail = [output.stderr.trim(), output.stdout.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or("Installer failed");
    Err(CatalogError::Failed(match output.code {
        Some(code) => format!("{detail} (exit {code})"),
        None => detail.to_string(),
    }))
}

fn directory(name: &str) -> Result<PathBuf, CatalogError> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| CatalogError::Failed(format!("{name} must be an absolute path")))
}

fn check(cancel: &Cancel) -> Result<(), CatalogError> {
    if cancel.is_cancelled() {
        Err(CatalogError::Cancelled)
    } else {
        Ok(())
    }
}

fn io_failure(error: io::Error) -> CatalogError {
    CatalogError::Failed(error.to_string())
}

fn verify_pin(actual: &str, expected: &str) -> Result<(), CatalogError> {
    if actual.trim().eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(CatalogError::Failed(
            "Installer integrity check failed".into(),
        ))
    }
}

fn require_new(target: &Path) -> Result<(), CatalogError> {
    match target.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_failure(e)),
        Ok(_) => Err(CatalogError::Failed(format!(
            "Installation folder already exists: {}",
            target.display()
        ))),
    }
}

fn publish(repo: &Path, target: &Path) -> Result<(), CatalogError> {
    if !repo.join("vcpkg.exe").is_file() {
        return Err(CatalogError::Failed("vcpkg.exe was not created".into()));
    }
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let from = wide(repo);
    let to = wide(target);
    // SAFETY: these owned NUL-terminated paths outlive this synchronous call.
    // MoveFileW never replaces a destination created by a concurrent installer.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io_failure(io::Error::last_os_error()));
    }
    Ok(())
}

/// An exclusive scratch directory beside the final vcpkg installation. A
/// cancelled job only owns this directory, never a manager's existing tree.
struct Stage {
    path: PathBuf,
    canonical: PathBuf,
}

impl Stage {
    fn create(parent: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(parent)?;
        let root = parent.canonicalize()?;
        loop {
            let name = format!(
                ".setup-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let directory = parent.join(&name);
            match fs::create_dir(&directory) {
                Ok(()) => {
                    return Ok(Self {
                        path: directory,
                        canonical: root.join(name),
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // A redirected parent or scratch junction must not redirect cleanup.
        if self
            .path
            .canonicalize()
            .is_ok_and(|path| path == self.canonical)
        {
            let _ = fs::remove_dir_all(&self.canonical);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_invalid_targets_stop_before_preparation() {
        let cancel = Cancel::default();
        let mut no_progress = |_| panic!("no process should be started");
        assert!(install(ManagerKind::Npm, &cancel, &mut no_progress).is_err());
        cancel.cancel();
        for kind in [ManagerKind::Scoop, ManagerKind::Vcpkg] {
            assert!(matches!(
                install(kind, &cancel, &mut no_progress),
                Err(CatalogError::Cancelled)
            ));
        }
    }

    #[test]
    fn only_a_complete_pin_and_a_successful_exit_are_accepted() {
        assert!(
            verify_pin(
                &format!("{}\r\n", SCOOP_SHA256.to_lowercase()),
                SCOOP_SHA256
            )
            .is_ok()
        );
        assert!(verify_pin(&SCOOP_SHA256[1..], SCOOP_SHA256).is_err());
        assert!(verify_pin(&format!("{VCPKG_COMMIT}\nextra"), VCPKG_COMMIT).is_err());
        let result = checked_output(ProgramOutput {
            code: Some(1),
            stdout: "summary".into(),
            stderr: "download failed".into(),
        });
        assert!(result.unwrap_err().to_string().contains("download failed"));
    }

    #[test]
    fn only_completed_installations_can_claim_an_unused_target() {
        let root = Stage::create(&env::temp_dir()).unwrap();
        let target = root.path.join("vcpkg");
        let scratch = Stage::create(&root.path).unwrap();
        let repo = scratch.path.join("vcpkg");
        fs::create_dir(&repo).unwrap();
        assert!(publish(&repo, &target).is_err());
        assert!(require_new(&target).is_ok());
        fs::write(repo.join("vcpkg.exe"), b"first").unwrap();
        publish(&repo, &target).unwrap();
        assert!(require_new(&target).is_err());
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("vcpkg.exe"), b"second").unwrap();
        assert!(publish(&repo, &target).is_err());
        drop(scratch);
        assert_eq!(fs::read(target.join("vcpkg.exe")).unwrap(), b"first");
    }
}
