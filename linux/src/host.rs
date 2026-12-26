//! This computer outside the app: the hub's `mphd`, and files the user names
//! in the configuration. Inside a Flatpak they are the host's; its programs
//! run through `flatpak-spawn --host`.

use std::path::{Path, PathBuf};
use std::process::Command;

use gtk::glib;

pub fn sandboxed() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// The user's folder for configuration files: the host's, not the one a
/// Flatpak has for itself.
pub fn config_dir() -> PathBuf {
    if sandboxed() {
        return std::env::var_os("HOST_XDG_CONFIG_HOME")
            .map_or_else(|| glib::home_dir().join(".config"), PathBuf::from);
    }
    glib::user_config_dir()
}

/// A path as the user writes it: `~` is the home folder.
pub fn expand(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some("") => glib::home_dir(),
        Some(rest) if rest.starts_with('/') => glib::home_dir().join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

/// The other way round.
pub fn shorten(path: &Path) -> String {
    match path.strip_prefix(glib::home_dir()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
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
