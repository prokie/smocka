//! The model files in `assets/`, compared with the ones any crate of the game mentions.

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
