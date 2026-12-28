//! Programs that tests write and run.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Puts a program at `path`. A child of its own writes it: what this process has
/// open, another test's child may hold for a moment, and Linux runs no file that
/// is open for writing.
pub fn write(path: &Path, contents: impl AsRef<[u8]>) {
    let mut sh = Command::new("/bin/sh")
        .args([
            "-c",
            r#"cat >"$1.new" && chmod 755 "$1.new" && mv -f "$1.new" "$1""#,
            "sh",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = sh.stdin.take().unwrap();
    stdin.write_all(contents.as_ref()).unwrap();
    drop(stdin);
    assert!(sh.wait().unwrap().success(), "{}", path.display());
}
