//! What the user has set in other terminals. It is read when they ask for it,
//! never by itself.

use std::path::Path;

use gtk::glib;
use mphant_desk::import::{self, Computer, Import, Places, World};

use crate::host;

/// Where the terminals of this computer have their files: inside a Flatpak the
/// host's, which lie under `/run/host`.
fn places() -> Places {
    let sandboxed = host::sandboxed();
    let home = glib::home_dir();
    let data = if sandboxed {
        std::env::var_os("HOST_XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), Into::into)
    } else {
        glib::user_data_dir()
    };
    let shared: Vec<String> = if sandboxed {
        vec![
            "/run/host/usr/local/share".into(),
            "/run/host/usr/share".into(),
        ]
    } else {
        let all = glib::system_data_dirs();
        all.iter().map(|dir| text(dir)).collect()
    };
    let resources = std::env::var("GHOSTTY_RESOURCES_DIR").ok();
    Places {
        home: text(&home),
        config: text(&host::config_dir()),
        data: text(&data),
        shared,
        themes: resources
            .into_iter()
            .map(|dir| format!("{dir}/themes"))
            .collect(),
        mac: false,
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('/').into()
}

fn computer() -> impl World {
    Computer {
        gsettings: |arguments: &[&str]| {
            let program = host::find("gsettings")?;
            let output = host::command(&program).args(arguments).output().ok()?;
            let printed = output.status.success().then_some(output.stdout)?;
            String::from_utf8(printed).ok()
        },
        // Fonts are named by their families here.
        family: |_: &str| None,
        shifted: |_: char| None,
    }
}

/// What there is on this computer. Runs programs: not on the main thread.
pub fn find() -> Vec<Import> {
    import::find(&places(), &computer())
}

/// What Ghostty is set to, or what keys it has where nobody has set anything.
/// Slow only where the host of a Flatpak has to be asked for it.
pub fn ghostty() -> Option<Import> {
    let places = places();
    import::ghostty(&places, &computer())
        .or_else(|| host::find("ghostty").map(|_| import::plain_ghostty(&places, &computer())))
}

/// What a file has that the user chose.
pub fn open(path: &Path) -> Option<Import> {
    import::open(&path.to_string_lossy(), &places(), &computer())
}
