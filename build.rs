//! Generates the compile-time embedded asset table for single-file release builds
//! (`--no-default-features`, where the `dev` feature is disabled), and gives the Windows
//! executable its icon.
//!
//! When the `dev` feature is enabled (local `cargo run` / `cargo test`), this script emits an
//! empty stub so dev builds stay fast and read `assets/` live from disk with `file_watcher`.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    generate_asset_table();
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

fn generate_asset_table() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let out_file = out_dir.join("embedded_assets.rs");

    if env::var_os("CARGO_FEATURE_DEV").is_some() {
        fs::write(
            &out_file,
            "pub const EMBEDDED_ASSETS: &[(&str, &[u8])] = &[];\n",
        )
        .expect("failed to write empty embedded_assets.rs");
        return;
    }

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
    let assets_dir = manifest_dir.join("assets");

    let mut files = Vec::new();
    collect_files(&assets_dir, &assets_dir, &mut files);
    files.sort();

    let mut generated = String::from("pub const EMBEDDED_ASSETS: &[(&str, &[u8])] = &[\n");
    for rel in &files {
        use std::fmt::Write as _;
        writeln!(
            generated,
            "    ({rel:?}, include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/assets/\", {rel:?}))),"
        )
        .unwrap();
    }
    generated.push_str("];\n");

    let mut file = fs::File::create(&out_file).expect("failed to create embedded_assets.rs");
    file.write_all(generated.as_bytes())
        .expect("failed to write embedded_assets.rs");
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", dir.display()))
        .map(|entry| entry.expect("failed to read directory entry").path())
        .collect();
    entries.sort();

    for path in entries {
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'))
        {
            continue;
        }
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            println!("cargo::rerun-if-changed={}", path.display());
            let rel = path
                .strip_prefix(root)
                .expect("asset path must be inside assets/");
            let normalized = rel
                .components()
                .map(|c| {
                    c.as_os_str()
                        .to_str()
                        .expect("asset paths must be valid UTF-8")
                })
                .collect::<Vec<_>>()
                .join("/");
            out.push(normalized);
        }
    }
}
