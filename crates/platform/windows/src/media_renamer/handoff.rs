//! Explorer handoff for MediaRenamer: the message that confirms a received
//! selection outside `SendMessage` and the classic per-user context-menu verbs.
//! The request itself arrives through `instance.rs`.
use super::super::{package, shell_package, ui_strings, wide};
use powerkit_core::media_extensions;
use std::ptr::null;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

/// Posted to the app window after WM_COPYDATA so confirmation runs outside SendMessage.
pub const HANDOFF: u32 = WM_APP + 11;
const VERB_KEY: &str = "PowerKit.MediaRenamer";

/// Classic verbs on media files and folders; Windows 11 shows the sparse-package verb.
pub fn register_context_menu() {
    // The MSIX manifest owns registration, including after language changes.
    if package::is_packaged() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let dll = dir.join("powerkit_shell.dll");
    let exe = exe.display().to_string().replace('"', "");
    let dll = dll
        .is_file()
        .then(|| dll.display().to_string().replace('"', ""));
    register_verbs(
        &exe,
        dll.as_deref(),
        ui_strings().rename.verb,
        set_sz,
        delete_value,
    );
    if dll.is_some() {
        shell_package::start(dir.to_path_buf());
    }
}

fn register_verbs(
    exe: &str,
    dll: Option<&str>,
    title: &str,
    mut set: impl FnMut(&str, Option<&str>, &str) -> bool,
    mut remove: impl FnMut(&str, &str),
) {
    let clsid = format!(
        "{{{}}}",
        include_str!("../../../../../packaging/msix/shell_clsid_rename.txt").trim()
    );
    let registered = dll.is_some_and(|dll| {
        let key = format!(r"Software\Classes\CLSID\{clsid}");
        let server = format!(r"{key}\InprocServer32");
        set(&key, None, "PowerKit MediaRenamer")
            && set(&server, None, dll)
            && set(&server, Some("ThreadingModel"), "Apartment")
    });
    let icon = format!("\"{exe}\",0");
    let fallback = format!("\"{exe}\" --rename \"%1\"");
    let bases = media_extensions::media()
        .map(|extension| format!(r"Software\Classes\SystemFileAssociations\.{extension}"))
        .chain([r"Software\Classes\Directory".to_owned()]);
    for base in bases {
        let key = format!(r"{base}\shell\{VERB_KEY}");
        let command = format!(r"{key}\command");
        set(&key, None, title);
        set(&key, Some("MultiSelectModel"), "Player");
        set(&key, Some("Icon"), &icon);
        set(&command, None, &fallback);
        // Older builds placed DelegateExecute on the verb instead of its command.
        remove(&key, "DelegateExecute");
        if !registered || !set(&command, Some("DelegateExecute"), &clsid) {
            remove(&command, "DelegateExecute");
        }
    }
}

fn delete_value(subkey: &str, name: &str) {
    let subkey = wide(subkey);
    let name = wide(name);
    // SAFETY: both strings are NUL-terminated and live for this call. No key handle is returned.
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, subkey.as_ptr(), name.as_ptr());
    }
}

fn set_sz(subkey: &str, name: Option<&str>, value: &str) -> bool {
    let subkey = wide(subkey);
    let name = name.map(wide);
    let mut value = wide(value);
    // SAFETY: registry strings are NUL-terminated and live for this call. No key handle is returned.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ref().map_or(null(), |name| name.as_ptr()),
            REG_SZ,
            value.as_mut_ptr().cast(),
            (value.len() * 2) as u32,
        )
    };
    status == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_verbs_keep_the_fallback_and_delegate_only_to_a_registered_server() {
        for (dll, server_ready) in [
            (None, false),
            (Some("shell.dll"), false),
            (Some("shell.dll"), true),
        ] {
            let mut fallbacks = Vec::new();
            let mut delegates = Vec::new();
            let mut removed = Vec::new();
            register_verbs(
                "app.exe",
                dll,
                "Rename",
                |key, name, value| {
                    if name == Some("ThreadingModel") {
                        return server_ready;
                    }
                    if name == Some("DelegateExecute") {
                        delegates.push(key.to_owned());
                    } else if key.ends_with(r"\command") {
                        assert_eq!(value, r#""app.exe" --rename "%1""#);
                        fallbacks.push(key.to_owned());
                    }
                    true
                },
                |key, name| {
                    assert_eq!(name, "DelegateExecute");
                    if key.ends_with(r"\command") {
                        removed.push(key.to_owned());
                    }
                },
            );
            assert_eq!(fallbacks.len(), media_extensions::media().count() + 1);
            if server_ready {
                assert_eq!(delegates, fallbacks);
                assert!(removed.is_empty());
            } else {
                assert_eq!(removed, fallbacks);
                assert!(delegates.is_empty());
            }
        }
    }
}
