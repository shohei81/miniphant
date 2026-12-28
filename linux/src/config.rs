//! The user's configuration file: where it is, and word of its changes. What
//! it says is the desk's ([`mphant_desk::config`]).

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::host;

pub fn path() -> PathBuf {
    host::config_dir().join("miniphant/config.toml")
}

/// The folder with the user's own themes.
pub fn themes() -> PathBuf {
    host::config_dir().join("miniphant/themes")
}

/// The file's text; none while there is no file.
pub fn read() -> io::Result<String> {
    match fs::read_to_string(path()) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        read => read,
    }
}

/// Puts a file with nothing but examples in place when there is none, for
/// the user to edit.
pub fn ensure() -> io::Result<PathBuf> {
    let path = path();
    if !path.exists() {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&path, mphant_desk::config::TEMPLATE)?;
    }
    Ok(path)
}

/// Puts `text` in the file's place in one go. One that is a link, as dotfiles
/// often are, stays one: what it leads to is replaced.
pub fn write(text: &str) -> io::Result<()> {
    write_to(&path(), text)
}

/// Puts a theme of the user's own into its folder.
pub fn write_theme(theme: &mphant_desk::ThemeFile) -> io::Result<()> {
    write_to(&theme_path(&theme.name), &theme.text)
}

pub fn remove_theme(name: &str) -> io::Result<()> {
    fs::remove_file(theme_path(name))
}

fn theme_path(name: &str) -> PathBuf {
    themes().join(format!("{name}.toml"))
}

fn write_to(path: &Path, text: &str) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            path.to_owned()
        }
        target => target?,
    };
    let temporary = target.with_extension("toml.new");
    fs::write(&temporary, text)?;
    if let Ok(known) = fs::metadata(&target) {
        fs::set_permissions(&temporary, known.permissions())?;
    }
    fs::File::open(&temporary)?.sync_all()?;
    fs::rename(&temporary, &target)
}

/// Editors write a file in several steps; it is read once they are done.
const SETTLED: Duration = Duration::from_millis(150);

/// Calls `changed` after the file or one of the themes was written, made or
/// removed, for as long as what this returns is kept.
pub fn watch(changed: impl Fn() + 'static) -> Vec<gio::FileMonitor> {
    let path = path();
    // A file that is a link, as dotfiles often are, changes where it points.
    let target = fs::canonicalize(&path)
        .ok()
        .filter(|target| *target != path);
    let changed = Rc::new(changed);
    let waiting: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
    let watch = |path: &Path| {
        // Of a folder it is what is in it.
        let monitor = gio::File::for_path(path)
            .monitor(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            .ok()?;
        let (changed, waiting) = (changed.clone(), waiting.clone());
        monitor.connect_changed(move |_, _, _, _| {
            let (changed, done) = (changed.clone(), waiting.clone());
            let next = glib::timeout_add_local_once(SETTLED, move || {
                done.take();
                changed();
            });
            if let Some(before) = waiting.replace(Some(next)) {
                before.remove();
            }
        });
        Some(monitor)
    };
    let themes = themes();
    // A folder is watched as one only while it is there.
    let _ = fs::create_dir_all(&themes);
    [Some(path.as_path()), target.as_deref(), Some(&themes)]
        .into_iter()
        .flatten()
        .filter_map(watch)
        .collect()
}
