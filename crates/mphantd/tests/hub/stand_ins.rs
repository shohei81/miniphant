//! The stand-ins every crate's tests talk to are built into the test
//! binaries themselves (see `fakes`), so the tests need nothing but Rust and
//! the system's shell: no fixture or test may start another language's
//! interpreter.

use super::*;

fn files_under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

#[test]
fn no_fixture_or_test_starts_another_interpreter() {
    // Spelled apart, so this file does not name it.
    let interpreter = ["py", "thon"].concat();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&crates).unwrap() {
        let tests = entry.unwrap().path().join("tests");
        if tests.is_dir() {
            files_under(&tests, &mut found);
        }
    }
    // It looked where the tests are: this file is among them.
    assert!(
        found
            .iter()
            .any(|path| path.ends_with("mphantd/tests/hub/stand_ins.rs")),
        "{found:?}"
    );
    let named: Vec<&PathBuf> = found
        .iter()
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "py")
                || String::from_utf8_lossy(&std::fs::read(path).unwrap())
                    .to_lowercase()
                    .contains(&interpreter)
        })
        .collect();
    assert!(
        named.is_empty(),
        "these fixtures or tests name {interpreter}; make a stand-in in \
         crates/mphantd/tests/fakes instead: {named:?}"
    );
}
