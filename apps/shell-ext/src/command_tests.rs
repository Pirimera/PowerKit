//! Exercise Explorer's COM entry points without registration or launching the app.

use super::*;
use std::{
    fs,
    os::windows::process::CommandExt,
    process::Command,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        UI::Shell::{Common::ITEMIDLIST, SHCreateShellItemArrayFromIDLists, SHParseDisplayName},
    },
    core::{Owned, s},
};

type GetClass =
    unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT;
type CanUnload = unsafe extern "system" fn() -> HRESULT;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: the test releases all interfaces on this thread before balancing CoInitializeEx.
        unsafe { CoUninitialize() };
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new(parent: &Path) -> Self {
        assert!(parent.is_absolute());
        let path = parent.join(format!(
            "powerkit shell {} {:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        // Never reuse a directory left by a previous run.
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // The receiver may still be exiting after publishing its arguments.
        let start = Instant::now();
        while let Err(error) = fs::remove_dir_all(&self.0) {
            if std::thread::panicking() || error.kind() == std::io::ErrorKind::NotFound {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "{error}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        // SAFETY: each successful SHParseDisplayName transfers one task-allocated PIDL.
        unsafe { CoTaskMemFree(Some(self.0.cast())) };
    }
}

fn shell_id(path: &Path) -> Pidl {
    let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut id = std::ptr::null_mut();
    // SAFETY: name is NUL-terminated and the output slot lives through the call.
    unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut id, 0, None) }.unwrap();
    Pidl(id)
}

fn check_rename_command(
    get_class: GetClass,
    can_unload: CanUnload,
    inspect: impl FnOnce(&IExplorerCommand, &IShellItemArray, [PathBuf; 3]),
) {
    // SAFETY: the test owns this apartment and keeps all COM objects on the calling thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .unwrap();
    let _apartment = Apartment;
    let dir = Fixture::new(&std::env::temp_dir());
    let [first, text, last, folder] =
        ["Çağrı 1.jpg", "notes.txt", "صورة 2.mov", "More media"].map(|name| dir.0.join(name));
    for file in [&first, &text, &last] {
        File::create_new(file).unwrap();
    }
    fs::create_dir(&folder).unwrap();
    let [a, b, c, d] = [&first, &text, &last, &folder].map(|path| shell_id(path));
    // SAFETY: all arrays use live absolute PIDLs from this apartment.
    let (mixed, non_media, reversed) = unsafe {
        (
            SHCreateShellItemArrayFromIDLists(&[a.0, b.0, c.0, d.0]).unwrap(),
            SHCreateShellItemArrayFromIDLists(&[b.0]).unwrap(),
            SHCreateShellItemArrayFromIDLists(&[d.0, c.0, b.0, a.0]).unwrap(),
        )
    };
    // SAFETY: both exports stay loaded throughout the test. The factory receives valid
    // GUIDs and a writable slot. from_raw takes its reference, released on this thread.
    unsafe {
        let class = class_id().unwrap();
        let mut raw = std::ptr::null_mut();
        assert_eq!(
            get_class(&GUID::from_u128(0), &IClassFactory::IID, &mut raw),
            CLASS_E_CLASSNOTAVAILABLE
        );
        assert!(raw.is_null());
        get_class(&class, &IClassFactory::IID, &mut raw)
            .ok()
            .unwrap();
        assert!(!raw.is_null());
        let factory = IClassFactory::from_raw(raw);
        assert_eq!(can_unload(), S_FALSE);
        let command: IExplorerCommand = factory.CreateInstance(None).unwrap();
        drop(factory);
        assert_eq!(can_unload(), S_FALSE);
        assert_eq!(command.GetCanonicalName().unwrap(), class);
        assert_eq!(
            command.GetState(&mixed, false).unwrap(),
            ECS_ENABLED.0 as u32
        );
        assert_eq!(
            command.GetState(&non_media, false).unwrap(),
            ECS_HIDDEN.0 as u32
        );
        assert_eq!(
            command.GetState(&reversed, false).unwrap(),
            ECS_ENABLED.0 as u32
        );
        let classic: IExecuteCommand = command.cast().unwrap();
        let selection: IObjectWithSelection = classic.cast().unwrap();
        selection.SetSelection(&mixed).unwrap();
        inspect(&command, &reversed, [first, last, folder]);
    }
    // SAFETY: the module is still loaded and the last command reference has been released.
    assert_eq!(unsafe { can_unload() }, S_OK);
}

#[test]
fn rename_command_handles_shell_selection() {
    check_rename_command(
        DllGetClassObject,
        DllCanUnloadNow,
        |command, _, expected| {
            // Only the linked test may inspect the Rust object behind the COM interface.
            // The Shell expands short names in TEMP, so compare canonical paths.
            let verb = command.cast_object_ref::<Verb>().unwrap();
            let files = verb.files.lock().unwrap();
            let actual: Vec<_> = files.iter().map(|p| p.canonicalize().unwrap()).collect();
            assert_eq!(actual, expected.map(|p| p.canonicalize().unwrap()));
        },
    );
}

fn build_receiver(dir: &Path) -> PathBuf {
    // Use the compiler beside Cargo, never a program found in the test directory.
    let rustc = Path::new(env!("CARGO")).with_file_name("rustc.exe");
    assert!(rustc.is_absolute());
    let exe = dir.join("powerkit.exe");
    let source = dir.join("receiver.rs");
    fs::write(&source, include_str!("command_tests/receiver.rs")).unwrap();
    let status = Command::new(rustc)
        .creation_flags(CREATE_NO_WINDOW.0)
        .arg(source)
        .args(["--edition=2024", "-Ctarget-feature=+crt-static", "--target"])
        .arg(format!("{}-pc-windows-msvc", std::env::consts::ARCH))
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap();
    assert!(status.success());
    exe
}

fn check_handoff(receiver: &Path, expected: [&Path; 3]) {
    let capture = receiver.with_extension("args");
    let start = Instant::now();
    while !capture.try_exists().unwrap() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "receiver timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let contents = fs::read_to_string(&capture).unwrap();
    fs::remove_file(&capture).unwrap();
    let mut args = contents.split('\n');
    assert_eq!(args.next(), Some("--rename"));
    let actual: Vec<_> = args.map(|arg| fs::canonicalize(arg).unwrap()).collect();
    assert_eq!(actual, expected.map(|path| path.canonicalize().unwrap()));
}

#[test]
#[ignore = "requires cargo build -p powerkit-shell-ext for the same target and profile"]
fn rename_command_from_built_dll() {
    let exe = std::env::current_exe().unwrap();
    let dir = Fixture::new(exe.parent().unwrap());
    let receiver = build_receiver(&dir.0);
    let path = dir.0.join("powerkit_shell.dll");
    let built = exe.ancestors().nth(2).unwrap().join("powerkit_shell.dll");
    fs::copy(built, &path).unwrap();
    let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: load the isolated DLL copy by absolute path, resolving dependencies
    // only in System32.
    // Owned holds the module until all calls and COM releases finish. The symbol
    // names and system ABI signatures match the two exports in lib.rs.
    unsafe {
        let module = Owned::new(
            LoadLibraryExW(PCWSTR(name.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap(),
        );
        let get = GetProcAddress(*module, s!("DllGetClassObject")).unwrap();
        let unload = GetProcAddress(*module, s!("DllCanUnloadNow")).unwrap();
        check_rename_command(
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClass>(get),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, CanUnload>(unload),
            |command, reversed, [first, last, folder]| {
                // GetIcon resolves the same sibling as launch. Check the module's
                // directory before invoking anything. The caller owns the string.
                let icon = command.GetIcon(None).unwrap();
                assert!(!icon.is_null());
                let text = icon.to_string();
                CoTaskMemFree(Some(icon.0.cast()));
                assert_eq!(text.unwrap(), format!("\"{}\",0", receiver.display()));

                // Invoke uses its explicit array. Execute must still see the
                // original mixed selection supplied through SetSelection.
                command.Invoke(reversed, None).unwrap();
                check_handoff(&receiver, [&folder, &last, &first]);
                command
                    .cast::<IExecuteCommand>()
                    .unwrap()
                    .Execute()
                    .unwrap();
                check_handoff(&receiver, [&first, &last, &folder]);
            },
        );
    }
}
