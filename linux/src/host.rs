//! Programs on this computer: herdr and the hub's `mphd`. Inside a Flatpak
//! they are the host's, outside the sandbox, and run through
//! `flatpak-spawn --host`.

use std::path::{Path, PathBuf};
use std::process::Command;

use gtk::glib;

pub fn sandboxed() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Where `program` is: `PATH` first, then the usual install places, since
/// an app started from a desktop menu may not have the shell's `PATH`.
pub fn find(program: &str) -> Option<PathBuf> {
    if sandboxed() {
        let script = r#"command -v "$1" || for dir in "$HOME/.local/bin" "$HOME/.cargo/bin" /usr/local/bin; do [ -x "$dir/$1" ] && exec echo "$dir/$1"; done"#;
        let output = command(Path::new("sh"))
            .args(["-c", script, "sh", program])
            .output()
            .ok()?;
        let printed = String::from_utf8_lossy(&output.stdout);
        return printed
            .lines()
            .find(|line| line.starts_with('/'))
            .map(PathBuf::from);
    }
    let home = glib::home_dir();
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain([
            home.join(".local/bin"),
            home.join(".cargo/bin"),
            "/usr/local/bin".into(),
        ])
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// Runs `program`, a path `find` gave, on this computer.
pub fn command(program: &Path) -> Command {
    if sandboxed() {
        let mut command = Command::new("flatpak-spawn");
        command.arg("--host").arg(program);
        command
    } else {
        Command::new(program)
    }
}
