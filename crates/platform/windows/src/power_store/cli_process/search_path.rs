//! Installers edit the persistent PATH. A running PowerKit still inherits its
//! original PATH, so look for additions at each CLI lookup and child launch.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::Command;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};

pub(super) fn current() -> Vec<PathBuf> {
    merged([
        std::env::var_os("PATH"),
        persistent(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
        persistent(HKEY_CURRENT_USER, "Environment"),
    ])
}

pub(in super::super) fn with_current_path(command: &mut Command) {
    let mut dirs = current();
    let program = std::path::Path::new(command.get_program());
    if program
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("pnpm"))
    {
        // Standalone pnpm checks the global bin directory on the first add.
        // Append it for this child only, without "pnpm setup" or a persistent PATH edit.
        append_pnpm_dirs(&mut dirs, |key| std::env::var_os(key).map(PathBuf::from));
    }
    set_path(command, &dirs);
}

fn append_pnpm_dirs(dirs: &mut Vec<PathBuf>, var: impl Fn(&str) -> Option<PathBuf>) {
    let absolute = |key| var(key).filter(|p| p.is_absolute());
    let mut push = |path: PathBuf| {
        if !dirs
            .iter()
            .any(|dir| dir.as_os_str().eq_ignore_ascii_case(path.as_os_str()))
        {
            dirs.push(path);
        }
    };
    if let Some(explicit) =
        absolute("PNPM_CONFIG_GLOBAL_BIN_DIR").or_else(|| absolute("npm_config_global_bin_dir"))
    {
        push(explicit);
        return;
    }
    if let Some(home) = absolute("PNPM_HOME").or_else(|| {
        absolute("XDG_DATA_HOME")
            .or_else(|| absolute("LOCALAPPDATA"))
            .map(|base| base.join("pnpm"))
    }) {
        push(home.join("bin"));
        // pnpm 10 and older use the home directory itself.
        push(home);
    }
}

fn set_path(command: &mut Command, dirs: &[PathBuf]) {
    // Shims like npm.cmd and scoop.cmd need this for their own children too.
    if let Ok(path) = std::env::join_paths(dirs) {
        command.env("PATH", path);
    }
}

fn merged(paths: [Option<OsString>; 3]) -> Vec<PathBuf> {
    let mut dirs = Vec::<PathBuf>::new();
    for path in paths.into_iter().flatten() {
        for dir in std::env::split_paths(&path) {
            // Empty entries and relative paths would search a working directory.
            if dir.is_absolute()
                && !dirs
                    .iter()
                    .any(|d| d.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
            {
                dirs.push(dir);
            }
        }
    }
    dirs
}

fn persistent(hive: HKEY, subkey: &str) -> Option<OsString> {
    let key = crate::wide(subkey);
    let name = crate::wide("Path");
    // Bound the read to the Windows environment variable size limit. Request
    // an expanded string so entries such as %USERPROFILE%\.cargo\bin resolve.
    let mut buf = vec![0u16; 32_768];
    let mut bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: predefined registry handles are borrowed and thread-independent.
    // Both names are NUL terminated, buf has the specified writable size for the
    // duration of the call and Windows does not retain any pointers.
    let status = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    registry_path(buf.get(..bytes as usize / 2)?)
}

fn registry_path(value: &[u16]) -> Option<OsString> {
    // REG_SZ ends at the first terminator. Some expanded registry values
    // have extra padding that Windows rejects in a child environment block.
    let end = value.iter().position(|&unit| unit == 0)?;
    Some(OsString::from_wide(&value[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_padding_never_reaches_a_child_environment() {
        let path = r"C:\Tools;D:\İş";
        let mut wide: Vec<_> = path.encode_utf16().collect();
        assert_eq!(registry_path(&wide), None);
        wide.extend([0, 0, 0, 65, 0]);
        assert_eq!(registry_path(&wide), Some(OsString::from(path)));
        for dir in current() {
            use std::os::windows::ffi::OsStrExt;
            assert!(!dir.as_os_str().encode_wide().any(|unit| unit == 0));
        }
    }

    #[test]
    fn pnpm_bin_append_respects_custom_paths_and_process_priority() {
        for (variable, value, expected) in [
            ("LOCALAPPDATA", r"C:\Temp", r"C:\Temp\pnpm\bin"),
            ("XDG_DATA_HOME", r"D:\Tools", r"D:\Tools\pnpm\bin"),
            ("PNPM_HOME", r"C:\Home", r"C:\Home\bin"),
            ("PNPM_CONFIG_GLOBAL_BIN_DIR", r"D:\bin", r"D:\bin"),
        ] {
            let mut dirs = vec![PathBuf::from(r"C:\First")];
            let get = |key: &str| {
                if key == variable {
                    Some(PathBuf::from(value))
                } else if key == "LOCALAPPDATA" {
                    Some(PathBuf::from(r"C:\Other"))
                } else {
                    None
                }
            };
            append_pnpm_dirs(&mut dirs, get);
            let first = dirs.clone();
            append_pnpm_dirs(&mut dirs, get);
            assert_eq!(dirs, first);
            assert_eq!(dirs[0], PathBuf::from(r"C:\First"));
            assert_eq!(dirs[1], PathBuf::from(expected));
        }
    }

    #[test]
    fn preserves_process_priority_and_adds_fresh_machine_and_user_tools() {
        let paths = merged([
            Some(r"C:\custom;;.\local;C:\Tools".into()),
            Some(r"C:\TOOLS;C:\Program Files\nodejs".into()),
            Some(r"relative;D:\Users\İpek\.cargo\bin;C:\custom".into()),
        ]);
        assert_eq!(
            paths,
            [
                PathBuf::from(r"C:\custom"),
                PathBuf::from(r"C:\Tools"),
                PathBuf::from(r"C:\Program Files\nodejs"),
                PathBuf::from(r"D:\Users\İpek\.cargo\bin"),
            ]
        );
        assert_eq!(merged([None, None, Some(r"C:\Tools".into())]), paths[1..2]);
        let mut command = Command::new("npm.cmd");
        set_path(&mut command, &paths);
        let (name, value) = command.get_envs().next().unwrap();
        assert_eq!(name, "PATH");
        assert_eq!(
            std::env::split_paths(value.unwrap()).collect::<Vec<_>>(),
            paths
        );
    }
}
