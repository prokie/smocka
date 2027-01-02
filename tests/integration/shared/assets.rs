//! The files in `assets/`, compared with the ones the game's crates mention.

use std::path::{Path, PathBuf};

use smocka::minigames::{Minigame, register_all};

/// The folder of every model and picture that the code under `dir` mentions.
fn folders_mentioned(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            folders_mentioned(&path, out);
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        for file in code.split('"').filter(|text| !text.contains('\n')) {
            let drawn = Path::new(file)
                .extension()
                .is_some_and(|extension| extension == "glb" || extension == "png");
            if drawn && let Some((folder, _)) = file.rsplit_once('/') {
                out.push(folder.to_owned());
            }
        }
    }
}

#[test]
fn every_minigame_preloads_the_folders_it_draws_from() {
    register_all();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for game in Minigame::ALL {
        let preloaded = game.info().assets;
        assert!(!preloaded.is_empty(), "{game:?}");
        for folder in preloaded {
            assert!(
                root.join("assets").join(folder).is_dir(),
                "{game:?} preloads {folder}, which isn't there"
            );
        }
        // Its own folder is named after its crate, which is where its code is.
        let own = Path::new(preloaded[0]).file_name().unwrap();
        let code = root.join("crates/minigames").join(own).join("src");
        let mut mentioned = Vec::new();
        folders_mentioned(&code, &mut mentioned);
        for folder in mentioned {
            assert!(
                preloaded.iter().any(|known| folder.starts_with(known)),
                "{game:?} uses {folder}, which isn't in its `assets`"
            );
        }
    }
}

#[test]
fn every_glb_asset_exists_and_is_referenced() {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    fn collect_glb_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect_glb_files(&path, root, out);
            } else if path.extension().is_some_and(|e| e == "glb") {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel);
            }
        }
    }

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let assets_root = manifest.join("assets");

    let mut rs_files = Vec::new();
    collect_rs_files(&manifest.join("src"), &mut rs_files);
    collect_rs_files(&manifest.join("crates"), &mut rs_files);
    let mut referenced = BTreeSet::new();
    for file in rs_files {
        let text = fs::read_to_string(&file).unwrap();
        let mut rest = text.as_str();
        while let Some(start) = rest.find("\"minigames/") {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('"') {
                let lit = &after[..end];
                if Path::new(lit)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
                    && lit != "minigames/melee/does_not_exist.glb"
                {
                    referenced.insert(lit.to_owned());
                }
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
    }

    let mut on_disk = BTreeSet::new();
    collect_glb_files(&assets_root.join("minigames"), &assets_root, &mut on_disk);

    assert!(!referenced.is_empty(), "expected referenced .glb assets");
    assert!(!on_disk.is_empty(), "expected .glb files on disk");

    for rel in &referenced {
        let full = assets_root.join(rel);
        assert!(
            full.is_file(),
            "referenced .glb missing from assets/: {rel}"
        );
        let bytes = fs::read(&full).unwrap();
        assert!(
            bytes.len() >= 4 && &bytes[..4] == b"glTF",
            "invalid glTF binary header in {rel}"
        );
    }

    let orphaned: Vec<_> = on_disk.difference(&referenced).cloned().collect();
    assert!(
        orphaned.is_empty(),
        "orphaned .glb files under assets/minigames/: {orphaned:?}"
    );
}
