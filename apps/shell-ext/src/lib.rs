//! Explorer command for MediaRenamer.
//!
//! Windows 11 loads this DLL through the package's COM surrogate. The classic
//! verbs load it in-process. Both paths collect the selected paths and start
//! `powerkit.exe` beside this DLL. COM is owned by the host thread.
//!
//! The platform crate and packaging script read the same MediaRenamer class ID.
#![cfg(windows)]

use powerkit_core::{media_extensions, media_renamer::MAX_BATCH};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{Seek, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicI32, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER, HANDLE,
            HANDLE_FLAG_INHERIT, S_FALSE, S_OK, SetHandleInformation,
        },
        System::{
            Com::{CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl},
            LibraryLoader::GetModuleFileNameW,
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
                LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW,
                UpdateProcThreadAttribute,
            },
        },
        UI::Shell::{
            ECF_DEFAULT, ECS_ENABLED, ECS_HIDDEN, IEnumExplorerCommand, IExecuteCommand,
            IExecuteCommand_Impl, IExplorerCommand, IExplorerCommand_Impl, IObjectWithSelection,
            IObjectWithSelection_Impl, IShellItem, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
        },
    },
    core::{BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement},
};

const COMMAND_LIMIT: usize = 32_000;

fn class_id() -> Option<GUID> {
    GUID::try_from(include_str!("../../../packaging/msix/shell_clsid_rename.txt").trim())
        .ok()
        .filter(|id| *id != GUID::from_u128(0))
}

fn title() -> &'static str {
    match shell_ui_language() {
        ShellUi::English => "Rename with MediaRenamer",
        ShellUi::Arabic => "إعادة التسمية باستخدام MediaRenamer",
        ShellUi::Turkish => "MediaRenamer ile yeniden adlandır",
    }
}

fn accepts(path: &Path) -> bool {
    path.is_dir()
        || path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(media_extensions::is_media)
}

#[derive(Clone, Copy)]
enum ShellUi {
    Turkish,
    English,
    Arabic,
}

fn shell_ui_language() -> ShellUi {
    if let Some(lang) = read_powerkit_language() {
        return lang;
    }
    windows_shell_ui_language()
}

fn read_powerkit_language() -> Option<ShellUi> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let path = std::path::PathBuf::from(local)
        .join("PowerKit")
        .join("settings.txt");
    let text = std::fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "language" {
            continue;
        }
        return Some(match value.trim() {
            "en" => ShellUi::English,
            "ar" => ShellUi::Arabic,
            "tr" => ShellUi::Turkish,
            "system" => windows_shell_ui_language(),
            _ => return None,
        });
    }
    None
}

fn windows_shell_ui_language() -> ShellUi {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: returns the current user UI language; no pointers involved.
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x3ff;
    match primary {
        0x01 => ShellUi::Arabic,
        0x09 => ShellUi::English,
        _ => ShellUi::Turkish,
    }
}
static OBJECTS: AtomicI32 = AtomicI32::new(0);
static MODULE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[implement(IClassFactory)]
struct Factory;

impl Drop for Factory {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        riid: *const GUID,
        object: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the caller provided a writable interface slot.
        unsafe { *object = core::ptr::null_mut() };
        let verb: IUnknown = Verb::new().into();
        // SAFETY: riid and object are non-null. Query writes one interface pointer.
        unsafe { verb.query(riid, object) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            OBJECTS.fetch_add(1, Ordering::Relaxed);
        } else {
            OBJECTS.fetch_sub(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[implement(IExplorerCommand, IExecuteCommand, IObjectWithSelection)]
struct Verb {
    files: Mutex<Vec<PathBuf>>,
}

impl Verb {
    fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::Relaxed);
        Self {
            files: Mutex::new(Vec::new()),
        }
    }
}

impl Drop for Verb {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

impl IExplorerCommand_Impl for Verb_Impl {
    fn GetTitle(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        guard(|| copy_wide(title()))
    }

    fn GetIcon(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        guard(|| {
            let exe = install_dir()?.join("powerkit.exe");
            copy_wide(&format!("\"{}\",0", exe.display()))
        })
    }

    fn GetToolTip(&self, _items: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        class_id().ok_or_else(|| CLASS_E_CLASSNOTAVAILABLE.into())
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _slow: BOOL) -> Result<u32> {
        guard(|| {
            let enabled = items
                .as_ref()
                .and_then(|items| item_at(items, 0))
                .and_then(|item| path_of(&item))
                .is_some_and(|path| accepts(&path));
            Ok(if enabled {
                ECS_ENABLED.0 as u32
            } else {
                ECS_HIDDEN.0 as u32
            })
        })
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _context: Ref<IBindCtx>) -> Result<()> {
        guard(|| {
            let Some(items) = items.as_ref() else {
                return Ok(());
            };
            launch(&selected(items))
        })
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

impl IExecuteCommand_Impl for Verb_Impl {
    fn SetKeyState(&self, _state: u32) -> Result<()> {
        Ok(())
    }

    fn SetParameters(&self, _parameters: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn SetPosition(&self, _point: &windows::Win32::Foundation::POINT) -> Result<()> {
        Ok(())
    }

    fn SetShowWindow(&self, _show: i32) -> Result<()> {
        Ok(())
    }

    fn SetNoShowUI(&self, _no_ui: BOOL) -> Result<()> {
        Ok(())
    }

    fn SetDirectory(&self, _directory: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn Execute(&self) -> Result<()> {
        guard(|| {
            let files = self
                .files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            launch(&files)
        })
    }
}

impl IObjectWithSelection_Impl for Verb_Impl {
    fn SetSelection(&self, items: Ref<IShellItemArray>) -> Result<()> {
        guard(|| {
            let files = items.as_ref().map(selected).unwrap_or_default();
            *self
                .files
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = files;
            Ok(())
        })
    }

    fn GetSelection(
        &self,
        _riid: *const GUID,
        _interface: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

fn guard<T>(body: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(result) => result,
        Err(_) => Err(E_FAIL.into()),
    }
}

fn copy_wide(text: &str) -> Result<PWSTR> {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    // SAFETY: wide is NUL-terminated. SHStrDupW allocates a copy the caller frees.
    unsafe { SHStrDupW(PCWSTR(wide.as_ptr())) }
}

fn item_at(items: &IShellItemArray, index: u32) -> Option<IShellItem> {
    // SAFETY: index is bounded by the caller. GetItemAt returns an owned shell item.
    unsafe { items.GetItemAt(index) }.ok()
}

fn path_of(item: &IShellItem) -> Option<PathBuf> {
    // SAFETY: GetDisplayName returns a CoTaskMemAlloc string. It is copied and freed here.
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    if name.0.is_null() {
        return None;
    }
    let mut units = Vec::new();
    unsafe {
        let mut cursor = name.0;
        while units.len() < 32_767 && *cursor != 0 {
            units.push(*cursor);
            cursor = cursor.add(1);
        }
        CoTaskMemFree(Some(name.0.cast()));
    }
    Some(PathBuf::from(OsString::from_wide(&units)))
}

fn selected(items: &IShellItemArray) -> Vec<PathBuf> {
    // SAFETY: GetCount only reads the selection the shell passed in.
    let count = unsafe { items.GetCount() }.unwrap_or(0);
    (0..count)
        .filter_map(|index| item_at(items, index))
        .filter_map(|item| path_of(&item))
        .filter(|path| accepts(path))
        .take(MAX_BATCH)
        .collect()
}

fn install_dir() -> Result<PathBuf> {
    let module = MODULE.load(Ordering::Relaxed);
    if module == 0 {
        return Err(E_FAIL.into());
    }
    let mut buffer = vec![0u16; 32_768];
    // SAFETY: buffer is writable and belongs to this call. module is the DLL handle from DllMain.
    let length = unsafe {
        GetModuleFileNameW(
            Some(windows::Win32::Foundation::HMODULE(
                module as *mut core::ffi::c_void,
            )),
            &mut buffer,
        )
    } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(E_FAIL.into());
    }
    PathBuf::from(OsString::from_wide(&buffer[..length]))
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| E_FAIL.into())
}

fn launch(files: &[PathBuf]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    let dir = install_dir()?;
    let exe = dir.join("powerkit.exe");
    if !exe.is_file() {
        return Err(E_FAIL.into());
    }
    let mut command = inline_command(&exe, files);
    let list = if command.len() > COMMAND_LIMIT {
        let list = write_list(files).map_err(|_| windows::core::Error::from(E_FAIL))?;
        let args = [OsString::from("--rename-list"), OsString::from("-")];
        command = inline_command_args(&exe, &args);
        Some(list)
    } else {
        None
    };
    start_process(&exe, &dir, &mut command, list.as_ref())?;
    Ok(())
}

/// The child may inherit the selection file only. An ordinary inheriting
/// CreateProcess call could pass it unrelated handles belonging to Explorer.
struct Attributes(Vec<usize>);
impl Attributes {
    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.0.as_mut_ptr().cast())
    }
    fn new() -> Result<Self> {
        let mut bytes = 0;
        // SAFETY: the null call queries the allocation size for one attribute.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut bytes);
        }
        if bytes == 0 {
            return Err(E_FAIL.into());
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        // SAFETY: the aligned, writable backing allocation lives until Drop.
        // Construct the guard only after successful initialization.
        unsafe {
            InitializeProcThreadAttributeList(
                Some(LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast())),
                1,
                None,
                &mut bytes,
            )?;
        }
        Ok(Self(storage))
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: this thread initialized this list once and owns its storage.
        unsafe { DeleteProcThreadAttributeList(self.ptr()) }
    }
}

fn start_process(
    exe: &Path,
    dir: &Path,
    command: &mut [u16],
    list: Option<&File>,
) -> Result<OwnedHandle> {
    if command.len() > 32_767 || command.last() != Some(&0) {
        return Err(E_FAIL.into());
    }
    let directory: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let application: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut startup = STARTUPINFOEXW::default();
    let input;
    let mut attributes;
    let flags = if let Some(list) = list {
        input = HANDLE(list.as_raw_handle());
        attributes = Attributes::new()?;
        // SAFETY: the only permitted handle is borrowed from the local
        // selection file. Its address stays valid through list destruction.
        unsafe {
            UpdateProcThreadAttribute(
                attributes.ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(std::ptr::from_ref(&input).cast()),
                size_of::<HANDLE>(),
                None,
                None,
            )?;
            SetHandleInformation(input, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        }
        startup.lpAttributeList = attributes.ptr();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = input;
        EXTENDED_STARTUPINFO_PRESENT
    } else {
        startup.StartupInfo.cb = size_of::<STARTUPINFOW>() as u32;
        Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: NUL-terminated buffers and startup info live through this call.
    // Only a list handoff enables inheritance and supplies the restricted list.
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            list.is_some(),
            flags | CREATE_NO_WINDOW,
            None,
            PCWSTR(directory.as_ptr()),
            std::ptr::from_ref(&startup).cast(),
            &mut process,
        )?;
        // SAFETY: successful creation transfers one handle each to us. The
        // primary thread handle is not needed, the caller owns the process.
        drop(OwnedHandle::from_raw_handle(process.hThread.0));
        Ok(OwnedHandle::from_raw_handle(process.hProcess.0))
    }
}

fn inline_command(exe: &Path, files: &[PathBuf]) -> Vec<u16> {
    let mut args = Vec::with_capacity(files.len() + 1);
    args.push("--rename".into());
    args.extend(files.iter().map(|file| file.as_os_str().to_os_string()));
    inline_command_args(exe, &args)
}

fn inline_command_args(exe: &Path, args: &[OsString]) -> Vec<u16> {
    let mut units = Vec::new();
    push_quoted(&mut units, exe.as_os_str());
    for arg in args {
        units.push(u16::from(b' '));
        push_quoted(&mut units, arg);
    }
    units.push(0);
    units
}

fn push_quoted(out: &mut Vec<u16>, arg: &OsStr) {
    let wide: Vec<u16> = arg.encode_wide().collect();
    let quote = wide.is_empty()
        || wide.iter().any(|unit| {
            *unit == u16::from(b' ') || *unit == u16::from(b'\t') || *unit == u16::from(b'"')
        });
    if !quote {
        out.extend(wide);
        return;
    }
    out.push(u16::from(b'"'));
    let mut slashes = 0usize;
    for unit in wide {
        if unit == u16::from(b'\\') {
            slashes += 1;
            continue;
        }
        if unit == u16::from(b'"') {
            out.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2 + 1));
            out.push(u16::from(b'"'));
            slashes = 0;
            continue;
        }
        out.extend(std::iter::repeat_n(u16::from(b'\\'), slashes));
        slashes = 0;
        out.push(unit);
    }
    out.extend(std::iter::repeat_n(u16::from(b'\\'), slashes * 2));
    out.push(u16::from(b'"'));
}

fn write_list(files: &[PathBuf]) -> std::io::Result<File> {
    let name = format!(
        "powerkit-rename-{}-{}.txt",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    );
    let path = std::env::temp_dir().join(name);
    create_list(&path, files)
}

fn create_list(path: &Path, files: &[PathBuf]) -> std::io::Result<File> {
    let mut bytes = vec![0xFF, 0xFE];
    for file in files.iter().take(MAX_BATCH) {
        for unit in file.as_os_str().encode_wide() {
            bytes.extend(unit.to_le_bytes());
        }
        bytes.extend(u16::from(b'\n').to_le_bytes());
    }
    // This handle and its sole inherited copy own cleanup, even if launching
    // or reading fails. Never reuse or remove a path another process created.
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(path)?;
    file.write_all(&bytes)?;
    file.rewind()?;
    Ok(file)
}

/// # Safety
/// `class`, `iid` and `object` follow the COM `DllGetClassObject` contract.
/// A non-null `object` is writable for one interface pointer. The host owns the
/// returned pointer and releases it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    object: *mut *mut core::ffi::c_void,
) -> HRESULT {
    let trapped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if object.is_null() {
            return E_POINTER;
        }
        // SAFETY: object is non-null and writable for one pointer.
        unsafe { *object = core::ptr::null_mut() };
        // SAFETY: a non-null class points at the caller's CLSID for this call.
        if iid.is_null() || class.is_null() || Some(unsafe { *class }) != class_id() {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        OBJECTS.fetch_add(1, Ordering::Relaxed);
        let factory: IUnknown = Factory.into();
        // SAFETY: iid and object are non-null. Query writes the requested interface.
        unsafe { factory.query(iid, object) }
    }));
    trapped.unwrap_or(E_FAIL)
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(
    module: windows::Win32::Foundation::HMODULE,
    reason: u32,
    _reserved: *mut core::ffi::c_void,
) -> i32 {
    if reason == 1 {
        MODULE.store(module.0 as isize, Ordering::Relaxed);
    }
    1
}

#[cfg(test)]
mod command_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_renamer_keeps_its_registered_identity() {
        assert_eq!(
            class_id(),
            Some(GUID::from_u128(0x8B1F26EE_BA17_4297_BC8B_F1CEB76D65DB))
        );
    }

    #[test]
    fn rename_accepts_folders_and_media_only() {
        assert!(accepts(&std::env::temp_dir()));
        assert!(accepts(Path::new(r"C:\x\IMG_1.HEIC")));
        assert!(accepts(Path::new(r"C:\x\clip.mov")));
        assert!(!accepts(Path::new(r"C:\x\IMG_1.xmp")));
        assert!(!accepts(Path::new(r"C:\x\notes.txt")));
        let units = inline_command(
            Path::new(r"C:\PowerKit\powerkit.exe"),
            &[PathBuf::from(r"C:\My Photos")],
        );
        let text = String::from_utf16(&units[..units.len() - 1]).unwrap();
        assert_eq!(text, r#"C:\PowerKit\powerkit.exe --rename "C:\My Photos""#);
    }

    #[test]
    fn command_line_quotes_only_arguments_that_need_it() {
        let units = inline_command(
            Path::new(r"C:\Program Files\PowerKit\powerkit.exe"),
            &[
                PathBuf::from(r"C:\photos\a.jpg"),
                PathBuf::from(r"C:\My Photos\b.jpg"),
            ],
        );
        let text = String::from_utf16(&units[..units.len() - 1]).unwrap();
        assert_eq!(
            text,
            r#""C:\Program Files\PowerKit\powerkit.exe" --rename C:\photos\a.jpg "C:\My Photos\b.jpg""#
        );
    }

    #[test]
    fn a_long_selection_does_not_fit_the_command_line() {
        let files: Vec<_> = (0..400)
            .map(|index| PathBuf::from(format!(r"C:\photos\{index:04}-{}.jpg", "n".repeat(80))))
            .collect();
        let units = inline_command(Path::new(r"C:\PowerKit\powerkit.exe"), &files);
        assert!(units.len() > COMMAND_LIMIT);
    }

    #[test]
    fn long_selection_reaches_only_the_child_and_cleans_up() {
        use std::{
            io::{self, Read},
            os::windows::io::AsHandle,
        };
        use windows::Win32::{
            Foundation::WAIT_OBJECT_0,
            System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        };
        // Re-enter just this test in a child of the test executable. Use
        // a harmless libtest skip filter as the marker, never launch PowerKit.
        const CHILD: &str = "powerkit-selection-child";
        let files: Vec<_> = (0..MAX_BATCH + 1)
            .map(|index| {
                PathBuf::from(format!(
                    r"C:\My Photos\şب-{index:04}-{}.jpg",
                    "n".repeat(48)
                ))
            })
            .collect();
        if std::env::args().any(|arg| arg == CHILD) {
            let mut input = File::from(io::stdin().as_handle().try_clone_to_owned().unwrap());
            assert!(input.metadata().unwrap().is_file());
            let mut bytes = Vec::new();
            input.read_to_end(&mut bytes).unwrap();
            let mut expected = String::from("\u{feff}");
            for path in &files[..MAX_BATCH] {
                expected.push_str(path.to_str().unwrap());
                expected.push('\n');
            }
            assert_eq!(
                bytes,
                expected
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            );
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let args = [
            "--exact",
            "tests::long_selection_reaches_only_the_child_and_cleans_up",
            "--skip",
            CHILD,
        ]
        .map(OsString::from);
        let mut command = inline_command_args(&exe, &args);
        let path =
            std::env::temp_dir().join(format!("powerkit-list-child-{}.txt", std::process::id()));
        let list = create_list(&path, &files).unwrap();
        assert!(create_list(&path, &[]).is_err());
        let child = start_process(&exe, exe.parent().unwrap(), &mut command, Some(&list)).unwrap();
        drop(list);
        let mut code = 0;
        // SAFETY: the owned process handle and output slot live across the wait.
        unsafe {
            let handle = HANDLE(child.as_raw_handle());
            assert_eq!(WaitForSingleObject(handle, 10_000), WAIT_OBJECT_0);
            GetExitCodeProcess(handle, &mut code).unwrap();
        }
        assert_eq!(code, 0);
        assert!(!path.exists());
    }
}
