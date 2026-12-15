//! Puts the program's icon (and its file details) into the Windows `.exe`: Explorer, the taskbar
//! and the tray icon use it. Elsewhere it only tells cargo to rebuild when a migration changes.

fn main() {
    // `sqlx::migrate!` copies the migrations into the program when it compiles; this makes cargo
    // compile again when a migration file is added or changed.
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=assets/markaz.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    embed_resource::compile("assets/markaz.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("the Windows resources compile");
}
