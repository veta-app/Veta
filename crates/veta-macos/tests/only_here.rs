//! Keeps `unsafe` code in one file (decision 143): this crate is only
//! `src/lib.rs`, and every other crate takes the workspace's lints, which
//! forbid it.

use std::path::Path;

#[test]
fn unsafe_code_stays_in_one_file() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert_eq!(std::fs::read_dir(here.join("src")).unwrap().count(), 1);

    let crates = here.parent().unwrap();
    let workspace = std::fs::read_to_string(crates.join("../Cargo.toml")).unwrap();
    assert!(workspace.contains("\nunsafe_code = \"forbid\"\n"));
    for other in std::fs::read_dir(crates).unwrap() {
        let other = other.unwrap().path();
        if other == here {
            continue;
        }
        let manifest = std::fs::read_to_string(other.join("Cargo.toml")).unwrap();
        assert!(
            manifest.contains("[lints]\nworkspace = true"),
            "{} doesn't take the workspace's lints",
            other.display()
        );
    }
}
