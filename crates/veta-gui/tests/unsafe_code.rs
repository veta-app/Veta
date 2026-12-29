//! Keeps `unsafe` code in one file (decision 143): the workspace denies it,
//! every crate takes the workspace's lints, and no other file lifts them.

use std::path::{Path, PathBuf};

/// The text of `file`, with the same line endings on every system.
fn text(file: &Path) -> String {
    std::fs::read_to_string(file)
        .expect("a text file")
        .replace("\r\n", "\n")
}

/// The files below `dir` that are Rust code.
fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn only_one_file_allows_unsafe_code() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let workspace = text(&crates.join("../Cargo.toml"));
    assert!(workspace.contains("\nunsafe_code = \"deny\"\n"));
    for member in std::fs::read_dir(crates).unwrap() {
        let manifest = member.unwrap().path().join("Cargo.toml");
        assert!(
            text(&manifest).contains("[lints]\nworkspace = true"),
            "{} doesn't take the workspace's lints",
            manifest.display()
        );
    }

    let mut files = Vec::new();
    rust_files(crates, &mut files);
    files.retain(|file| {
        !file.ends_with("veta-gui/tests/unsafe_code.rs") && text(file).contains("unsafe_code")
    });
    assert_eq!(
        files,
        [crates.join("veta-gui/src/platform/macos_finder.rs")],
        "unsafe code needs the owner's approval first (decision 143)"
    );
}
