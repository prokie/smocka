//! Gives the Windows executable its icon.

use std::env;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // The system built for, not the one building: `cfg!(windows)` would be the latter.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_icon();
    }
}

/// Put the icon, and the name Windows shows for the game (in Task Manager, say), in `smocka.exe`.
/// Linux and macOS executables can't hold an icon.
fn embed_windows_icon() {
    const ICON: &str = "icon/smocka.ico";
    println!("cargo::rerun-if-changed={ICON}");
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("ProductName", "Smocka")
        .set("FileDescription", "Smocka")
        .compile_for("smocka")
        .expect("failed to put the icon in the Windows executable");
}
