//! Whether WebKit can make the sandbox it runs pages in. Where it cannot, it ends the
//! whole app as soon as there is a web view.

use std::path::Path;
use std::process::{Command, Stdio};

/// In a Flatpak the system that started it makes the sandbox. Elsewhere bubblewrap does,
/// and needs user namespaces, which some systems keep from programs.
pub fn has_sandbox() -> bool {
    if Path::new("/.flatpak-info").exists() {
        return true;
    }
    let tried = Command::new("bwrap")
        .args(["--unshare-all", "--ro-bind", "/", "/", "true"])
        .stdin(Stdio::null())
        .output();
    match tried {
        Ok(tried) if tried.status.success() => true,
        Ok(tried) => {
            let said = String::from_utf8_lossy(&tried.stderr);
            eprintln!("miniphant: no sandbox for pages: {}", said.trim());
            false
        }
        Err(e) => {
            eprintln!("miniphant: no sandbox for pages, bwrap does not start: {e}");
            false
        }
    }
}
