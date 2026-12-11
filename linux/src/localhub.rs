//! The hub on this computer, as far as the app deals with it: pairing this
//! app and a phone with it, and listing and revoking its devices, through
//! its own `mphd` command. Inside a Flatpak the host's programs are out of
//! reach, and these are not offered.

use std::path::PathBuf;
use std::process::Command;

use gtk::glib;

pub struct Device {
    pub name: String,
    pub control: bool,
}

/// `mphd` on this computer, where install.sh or cargo put it.
pub fn mphd() -> Option<PathBuf> {
    if std::path::Path::new("/.flatpak-info").exists() {
        return None;
    }
    let home = glib::home_dir();
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain([home.join(".local/bin"), home.join(".cargo/bin"), "/usr/local/bin".into()])
        .map(|dir| dir.join("mphd"))
        .find(|candidate| candidate.is_file())
}

fn hub_home() -> PathBuf {
    std::env::var_os("MPHANT_HOME").map(PathBuf::from).unwrap_or_else(|| glib::home_dir().join(".mphant"))
}

/// Where the hub here listens, as this computer reaches it: an address on
/// every interface is reached on the loopback one.
pub fn address() -> Option<String> {
    let listen = std::fs::read_to_string(hub_home().join("listen")).ok()?;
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
    let output = Command::new(mphd).args(args).output().map_err(|e| format!("Cannot run mphd: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(crate::hub::sentence(said.trim().trim_start_matches("Error: ")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Pairs a device with the hub here; returns its pairing link.
pub fn pair(name: &str, addr: Option<&str>) -> Result<String, String> {
    let mut args = vec!["pair", name];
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
            let (name, access) = line.split_once('\t')?;
            Some(Device { name: name.to_owned(), control: access == "control" })
        })
        .collect())
}

pub fn revoke(name: &str) -> Result<(), String> {
    run(&["revoke", name]).map(|_| ())
}
