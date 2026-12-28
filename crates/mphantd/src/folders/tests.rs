use std::os::unix::fs::PermissionsExt;

use super::*;

fn home(test: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("mphd-folders-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    home.canonicalize().unwrap()
}

fn make(home: &Path, folders: &[&str]) {
    for folder in folders {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
}

/// Everything that is found, below the home folder.
fn all(finder: &Finder, query: &str) -> Vec<String> {
    loop {
        let found = finder.find(query, 100, &AtomicBool::new(false));
        if !found.more {
            let below = |folder: &KnownFolder| {
                let path = Path::new(&folder.path).strip_prefix(&finder.home);
                path.unwrap().to_str().unwrap().to_owned()
            };
            return found.folders.iter().map(below).collect();
        }
    }
}

#[test]
fn a_few_letters_find_a_folder_and_the_likeliest_comes_first() {
    let home = home("letters");
    make(
        &home,
        &[
            "shop",
            "notes/old/shop-list",
            "src/webshop/.git",
            "src/webshop/lib/shopping",
            "src/mphant-desk",
            "somewhere/here/on/paper",
            "書類/論文",
        ],
    );
    let finder = Finder::with(&home, false);
    assert_eq!(
        all(&finder, "shop"),
        [
            "shop",
            "src/webshop",
            "notes/old/shop-list",
            "src/webshop/lib/shopping"
        ]
    );
    assert_eq!(all(&finder, "SHP"), ["shop"]);
    assert_eq!(all(&finder, "mphde"), ["src/mphant-desk"]);
    assert_eq!(all(&finder, "notes li"), ["notes/old/shop-list"]);
    assert_eq!(all(&finder, "論"), ["書類/論文"]);
    for nothing in ["", "  ", "nowhere", "nowhere shop"] {
        assert_eq!(all(&finder, nothing), [""; 0], "{nothing}");
    }
    let found = finder.find("webshop", 1, &AtomicBool::new(false));
    assert!(found.folders[0].repo);
    // One that was made since is there once what was seen is too old.
    make(&home, &["src/nowhere"]);
    *finder.walk.lock().unwrap() = None;
    assert_eq!(all(&finder, "nowhere"), ["src/nowhere"]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn what_is_not_to_be_entered_is_not() {
    let home = home("closed");
    make(
        &home,
        &[
            ".hidden/wanted",
            "app/node_modules/wanted",
            "app/target/wanted",
            "app/cache/wanted",
            "Some.app/wanted",
            "Pictures/All.photoslibrary/wanted",
            "Library/wanted",
            "Documents/wanted",
            "OneDrive - Work/wanted",
            "code/wanted",
        ],
    );
    fs::write(home.join("app/cache/CACHEDIR.TAG"), "").unwrap();
    let link = |to: &Path, at: &str| std::os::unix::fs::symlink(to, home.join(at)).unwrap();
    link(&home, "code/round");
    link(&home.join("code/wanted"), "wanted-too");
    link(&home.join("Documents/wanted"), "wanted-there");

    let finder = Finder::with(&home, true);
    assert_eq!(all(&finder, "wanted"), ["wanted-too", "code/wanted"]);
    let closed = finder.find("wanted", 9, &AtomicBool::new(false)).closed;
    let names = ["Documents", "OneDrive - Work", "Pictures"];
    let whole = |name: &str| home.join(name).to_str().unwrap().to_owned();
    assert_eq!(closed, names.map(whole));
    // They are found by their own names.
    assert_eq!(all(&finder, "doc"), ["Documents"]);
    assert_eq!(all(&finder, "cache"), [""; 0]);

    // Once a device listed one, the user has answered for that one.
    finder.listed(&home.join("Documents/wanted"));
    let now = all(&finder, "wanted");
    assert_eq!(
        now,
        [
            "wanted-too",
            "wanted-there",
            "code/wanted",
            "Documents/wanted"
        ]
    );

    // Where the system asks nothing, those are folders like others.
    let finder = Finder::with(&home, false);
    let now = all(&finder, "wanted");
    for there in [
        "Documents/wanted",
        "OneDrive - Work/wanted",
        "Library/wanted",
    ] {
        assert!(now.iter().any(|path| path == there), "{now:?}");
    }
    assert_eq!(now.len(), 6, "{now:?}");
    // One that cannot be read does not end the search.
    let code = home.join("code");
    let may = |mode| fs::set_permissions(&code, fs::Permissions::from_mode(mode)).unwrap();
    may(0);
    let finder = Finder::with(&home, true);
    assert!(all(&finder, "co").contains(&"code".to_owned()));
    may(0o755);
    fs::remove_dir_all(home).unwrap();
}

/// As many as people have. What it takes is printed with `--nocapture`.
#[test]
fn a_home_of_twenty_thousand_folders_is_searched_while_one_types() {
    let home = home("many");
    for area in 0..20 {
        for project in 0..20 {
            let project = home.join(format!("area{area}/project{project}"));
            for part in 0..50 {
                fs::create_dir_all(project.join(format!("part{part}"))).unwrap();
            }
            fs::write(project.join("package.json"), "{}").unwrap();
        }
    }
    let deep = "area19/project19/part49/deep/down/lighthouse";
    make(&home, &["shop", deep]);
    for built in 0..2000 {
        let built = format!("area0/node_modules/lighthouse{built}");
        fs::create_dir_all(home.join(built)).unwrap();
    }
    let finder = Finder::with(&home, true);
    let asks = |query| {
        let since = Instant::now();
        let found = finder.find(query, 30, &AtomicBool::new(false));
        (since.elapsed(), found)
    };
    let (first, found) = asks("sh");
    assert!(found.folders[0].path.ends_with("/shop"), "{found:?}");
    let since = Instant::now();
    assert_eq!(all(&finder, "light"), [deep]);
    let whole = first + since.elapsed();
    let (next, found) = asks("lighth");
    assert_eq!(found.folders.len(), 1);
    let seen = finder.walk().seen().folders.len();
    println!("{seen} folders: first answer {first:?}, all {whole:?}, next letter {next:?}");
    assert!(seen > 20_000, "{seen}");
    // Far more than it takes, for a machine busy with other work.
    assert!(first < Duration::from_secs(2), "{first:?}");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn nobody_who_asks_ends_it() {
    let home = home("left");
    make(&home, &["one/two"]);
    let finder = Finder::with(&home, false);
    let walk = finder.begin();
    walk.seen().asked = Instant::now().checked_sub(ASKED * 2).unwrap();
    walk.look();
    assert_eq!(walk.seen().folders.len(), 1);
    // What it did not see is looked for anew.
    assert!(walk.seen().over && !walk.is_fresh());
    fs::remove_dir_all(home).unwrap();
}
