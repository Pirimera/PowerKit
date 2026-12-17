//! Standalone test receiver compiled into a fresh directory beside the DLL copy.
#![windows_subsystem = "windows"]

fn main() {
    let exe = std::env::current_exe().unwrap();
    let pending = exe.with_extension("pending");
    let args = std::env::args().skip(1).collect::<Vec<_>>().join("\n");
    // Publish only complete captures. Never open the supplied paths.
    std::fs::write(&pending, args).unwrap();
    std::fs::rename(pending, exe.with_extension("args")).unwrap();
}
