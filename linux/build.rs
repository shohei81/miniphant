use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    glib_build_tools::compile_resources(
        &["data"],
        "data/resources.gresource.xml",
        "resources.gresource",
    );
    list_icons();
}

/// Writes the names and the path data of all icons down, by name, for
/// `src/desk/icon.rs`.
fn list_icons() {
    let folder = Path::new("data/icons");
    println!("cargo::rerun-if-changed={}", folder.display());
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .expect("the icons, which design/icons/build.py writes")
        .map(|entry| entry.expect("a file").path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "path"))
        .collect();
    files.sort_by(|a, b| a.file_stem().cmp(&b.file_stem()));
    let icons: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            let name = path.file_stem().expect("a name").to_string_lossy();
            let data = fs::read_to_string(path).expect("path data");
            (name.into_owned(), data.trim().to_owned())
        })
        .collect();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo")).join("icons.rs");
    fs::write(out, format!("&{icons:?}")).expect("a place to write to");
}
