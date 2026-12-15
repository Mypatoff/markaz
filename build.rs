//! Puts the program's icon (and its file details) into the Windows `.exe`: Explorer, the taskbar
//! and the tray icon use it. Nothing to do elsewhere.

fn main() {
    println!("cargo:rerun-if-changed=assets/markaz.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    embed_resource::compile("assets/markaz.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("the Windows resources compile");
}
