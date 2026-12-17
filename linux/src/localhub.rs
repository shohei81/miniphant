//! The hub on this computer, as far as the app deals with it: pairing this
//! app and a phone with it, and listing and revoking its devices, through
//! its own `mphd` command; inside a Flatpak, the host's.

use std::path::{Path, PathBuf};

use crate::host;

pub struct Device {
    pub name: String,
    pub control: bool,
}

/// `mphd` on this computer, where install.sh or cargo put it.
pub fn mphd() -> Option<PathBuf> {
    host::find("mphd")
}

/// The address the hub here wrote when it started listening.
fn listen() -> Option<String> {
    if host::sandboxed() {
        let output = host::command(Path::new("sh"))
            .args(["-c", r#"cat "${MPHANT_HOME:-$HOME/.mphant}/listen""#])
            .output()
            .ok()?;
        return output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let home = std::env::var_os("MPHANT_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| gtk::glib::home_dir().join(".mphant"));
    std::fs::read_to_string(home.join("listen")).ok()
}

/// Where the hub here listens, as this computer reaches it: an address on
/// every interface is reached on the loopback one.
pub fn address() -> Option<String> {
    let listen = listen()?;
    let listen = listen.trim();
    let port = listen.rsplit(':').next()?;
    if listen.starts_with("0.0.0.0:") || listen.starts_with("[::]:") {
        Some(format!("127.0.0.1:{port}"))
    } else {
        Some(listen.to_owned())
    }
}

fn run(args: &[&str]) -> Result<String, String> {
    let mphd = mphd().ok_or("mphd is not installed on this computer.")?;
    let output = host::command(&mphd)
        .args(args)
        .output()
        .map_err(|e| format!("Cannot run mphd: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(crate::hub::sentence(
            said.trim().trim_start_matches("Error: "),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Pairs a device with the hub here, read-only unless it may `control`;
/// returns its pairing link.
pub fn pair(name: &str, control: bool, addr: Option<&str>) -> Result<String, String> {
    let mut args = vec!["pair", name];
    if !control {
        args.push("--read-only");
    }
    if let Some(addr) = addr {
        args.extend(["--addr", addr]);
    }
    let printed = run(&args)?;
    printed
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("mphant://"))
        .map(str::to_owned)
        .ok_or_else(|| "mphd printed no pairing link.".to_owned())
}

pub fn devices() -> Result<Vec<Device>, String> {
    Ok(run(&["devices"])?
        .lines()
        .filter_map(|line| {
            // Then when it was last connected, which this list leaves out.
            let mut fields = line.split('\t');
            let (name, access) = (fields.next()?, fields.next()?);
            Some(Device {
                name: name.to_owned(),
                control: access == "control",
            })
        })
        .collect())
}

pub fn revoke(name: &str) -> Result<(), String> {
    run(&["revoke", name]).map(|_| ())
}
