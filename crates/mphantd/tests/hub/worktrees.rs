//! Sessions with a working tree of their own: made, listed, compared and
//! removed with the real git, which leaves the main checkout as it was.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Program, Output};
use std::time::Duration;

use mphant_protocol::{Command, NewSession, NewWorktree, ServerMessage, Session};
use tokio::time::timeout;

use crate::common::{Home, Hub, WAIT};
use crate::sessions::{Device, prompt};

/// A repository `proj` in the user's home folder, with a commit on `main`,
/// changes that are not committed, and a hub.
struct Bench {
    home: Home,
    hub: Hub,
    laptop: Device,
}

/// What must stay as it was: the status with the branch, and the index.
type Checkout = (String, Vec<u8>);

impl Bench {
    async fn new(test: &str) -> Self {
        let home = Home::new(test);
        fs::write(
            home.user().join(".gitconfig"),
            "[user]\nname = t\nemail = t@t\n[init]\ndefaultBranch = main\n\
             [protocol \"file\"]\nallow = always\n",
        )
        .unwrap();
        let proj = home.project();
        let hub = Hub::start(&home).await;
        let laptop = Device::connect(&home, &hub, "laptop", true).await;
        let bench = Self { home, hub, laptop };
        fs::create_dir(proj.join("src")).unwrap();
        fs::write(proj.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(proj.join(".gitignore"), "ignored\n").unwrap();
        bench.git(&proj, &["init", "-q"]);
        bench.commit(&proj, "begin");
        fs::write(proj.join("src/main.rs"), "fn main() { changed }\n").unwrap();
        fs::write(proj.join("src/new.rs"), "").unwrap();
        bench
    }

    fn run(&self, dir: &Path, args: &[&str]) -> Output {
        Program::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("HOME", self.home.user())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .output()
            .unwrap()
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.run(dir, args);
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, dir: &Path, message: &str) {
        self.git(dir, &["add", "-A"]);
        self.git(dir, &["commit", "-q", "-m", message]);
    }

    fn proj(&self) -> PathBuf {
        self.home.project().canonicalize().unwrap()
    }

    /// Where the working trees are made.
    fn beside(&self) -> PathBuf {
        self.proj().with_extension("worktrees")
    }

    fn checkout(&self) -> Checkout {
        let proj = self.proj();
        let status = ["status", "--porcelain=v2", "--branch"];
        let index = fs::read(proj.join(".git/index")).unwrap();
        (self.git(&proj, &status), index)
    }

    fn branches(&self) -> Vec<String> {
        let list = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
        let branches = self.git(&self.proj(), &list);
        branches.lines().map(str::to_owned).collect()
    }

    /// Opens a session with a tree of its own; returns it once the hub has read
    /// where it works.
    async fn open(&mut self, folder: &Path, branch: Option<&str>) -> Session {
        let answer = self.laptop.ask(apart(folder, branch)).await;
        let ServerMessage::SessionOpened { session, .. } = answer else {
            panic!("{answer:?}");
        };
        self.place(&session).await
    }

    async fn place(&mut self, session: &str) -> Session {
        let read = |d: &Device| d.session(session).is_some_and(|s| s.repo.is_some());
        self.laptop.until("where it works", read).await;
        self.laptop.session(session).unwrap().clone()
    }

    async fn refused(&mut self, command: Command, says: &str) {
        let why = self.laptop.refused(command).await;
        assert!(why.contains(says), "{why:?} does not say {says:?}");
    }

    /// Ending `session` with its tree is refused, and it goes on.
    async fn stays(&mut self, session: &Session, says: &str) {
        self.refused(close(&session.id), says).await;
        assert!(self.laptop.session(&session.id).is_some());
        assert!(cwd(session).is_dir());
    }
}

fn apart(folder: &Path, branch: Option<&str>) -> Command {
    Command::NewSession(NewSession {
        cwd: folder.to_str().unwrap().into(),
        worktree: Some(NewWorktree {
            branch: branch.map(str::to_owned),
            ..NewWorktree::default()
        }),
        ..NewSession::default()
    })
}

/// A session where the one was whose tree went with it.
fn again(folder: &Path) -> Command {
    Command::NewSession(NewSession {
        cwd: folder.to_str().unwrap().into(),
        worktree: Some(NewWorktree {
            again: true,
            ..NewWorktree::default()
        }),
        ..NewSession::default()
    })
}

fn close(session: &str) -> Command {
    Command::CloseSession {
        session: session.into(),
        remove_worktree: true,
    }
}

fn cwd(session: &Session) -> PathBuf {
    session.cwd.as_ref().unwrap().into()
}

fn script(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn a_session_works_in_a_tree_of_its_own_until_that_is_removed() {
    let mut bench = Bench::new("tree").await;
    let proj = bench.proj();
    // As the user's own git: with their hooks, which find their programs.
    script(&bench.home.user().join("bin/prepares"), "echo > ignored");
    script(&proj.join(".git/hooks/post-checkout"), "prepares");
    let before = bench.checkout();

    let session = bench.open(&proj.join("src"), None).await;
    let branch = session.branch.clone().unwrap();
    assert!(branch.starts_with("shell-"), "{branch}");
    let tree = bench.beside().join(&branch);
    assert_eq!(cwd(&session), tree.join("src"));
    assert_eq!(
        (session.repo.as_deref(), session.worktree),
        (Some("proj"), true)
    );
    // Only what was committed came along.
    let main = tree.join("src/main.rs");
    assert_eq!(fs::read_to_string(&main).unwrap(), "fn main() {}\n");
    assert!(!tree.join("src/new.rs").exists());
    assert!(tree.join("ignored").exists());

    fs::write(tree.join("src/mine.rs"), "mine\n").unwrap();
    let diff = Command::Diff {
        session: session.id.clone(),
        turn: None,
    };
    let ServerMessage::Diff { files, .. } = bench.laptop.ask(diff).await else {
        panic!("no diff");
    };
    let changed: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(changed, ["mine.rs"]);
    // Also where the user has git not mention such files, and would lose them.
    bench.git(&proj, &["config", "status.showUntrackedFiles", "no"]);
    bench.stays(&session, "src/mine.rs").await;
    bench.git(&proj, &["config", "--unset", "status.showUntrackedFiles"]);

    // Another hub knows it for the same.
    let Bench { home, hub, laptop } = bench;
    drop((hub, laptop));
    let hub = Hub::start(&home).await;
    let laptop = Device::connect(&home, &hub, "desktop", true).await;
    let mut bench = Bench { home, hub, laptop };
    assert!(bench.place(&session.id).await.worktree);

    // Its own commits outlive it.
    bench.commit(&tree, "mine");
    bench.laptop.done(close(&session.id)).await;
    assert!(bench.laptop.session(&session.id).is_none());
    assert!(!bench.beside().exists());
    assert_eq!(bench.branches(), ["main", &branch]);

    // Without any there is nothing to keep, nor in what git ignores.
    let session = bench.open(&proj, None).await;
    assert!(cwd(&session).join("ignored").exists());
    bench.laptop.done(close(&session.id)).await;
    assert!(!bench.beside().exists());
    assert_eq!(bench.branches(), ["main", &branch]);
    assert_eq!(bench.checkout(), before);

    // The folder to propose again is the one that was chosen.
    let options = bench.laptop.ask(Command::StartOptions).await;
    let ServerMessage::StartOptions { folders, .. } = options else {
        panic!("{options:?}");
    };
    let folders: Vec<_> = folders
        .iter()
        .map(|f| (Path::new(&f.path), f.repo))
        .collect();
    assert_eq!(folders, [(&*proj, true), (&*proj.join("src"), true)]);
}

#[tokio::test]
async fn a_tree_that_cannot_be_made_leaves_nothing() {
    let mut bench = Bench::new("no-tree").await;
    let proj = bench.proj();
    let user = bench.home.user();
    let before = bench.checkout();
    for (name, says) in [
        ("main", "is checked out in"),
        ("-f", "cannot be the name"),
        ("a b", "cannot be the name"),
        ("@{-1}", "cannot be the name"),
        ("main/more", "refs/heads/main"),
    ] {
        bench.refused(apart(&proj, Some(name)), says).await;
    }
    bench
        .refused(apart(&user, None), "no repository here")
        .await;
    let fresh = user.join("fresh");
    bench.git(&user, &["init", "-q", "fresh"]);
    bench.refused(apart(&fresh, None), "no commit yet").await;

    let with = |set: fn(&mut NewSession)| {
        let Command::NewSession(mut new) = apart(&proj, None) else {
            unreachable!();
        };
        set(&mut new);
        Command::NewSession(new)
    };
    let resumes = with(|new| new.resume = Some("some".into()));
    bench.refused(resumes, "goes on in the folder it has").await;
    let codex = with(|new| new.harness = Some("codex".into()));
    bench.refused(codex, "Codex is not installed").await;
    let model = with(|new| {
        new.harness = Some("claude".into());
        new.model = Some("huge".into());
    });
    bench.refused(model, "huge").await;

    // A filter that fails stops git halfway.
    fs::write(proj.join(".git/info/attributes"), "*.rs filter=broken\n").unwrap();
    bench.git(&proj, &["config", "filter.broken.smudge", "false"]);
    bench.git(&proj, &["config", "filter.broken.required", "true"]);
    bench.refused(apart(&proj, None), "smudge filter").await;
    fs::remove_file(proj.join(".git/info/attributes")).unwrap();

    let narrow = user.join("narrow");
    bench.git(&user, &["clone", "-q", "proj", "narrow/proj"]);
    let mode = |mode| fs::set_permissions(&narrow, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    let why = bench
        .laptop
        .refused(apart(&narrow.join("proj"), None))
        .await;
    mode(0o755);
    assert!(why.contains("proj.worktrees"), "{why}");
    assert!(why.contains("Permission denied"), "{why}");
    let left = bench.git(&narrow.join("proj"), &["branch", "--list", "shell-*"]);
    assert_eq!(left, "");

    assert!(!bench.beside().exists());
    assert_eq!(bench.branches(), ["main"]);
    assert_eq!(bench.checkout(), before);
    assert!(bench.laptop.sessions.is_empty());
}

#[tokio::test]
async fn a_tree_goes_again_when_its_session_does_not_start() {
    let mut bench = Bench::new("unstarted").await;
    let proj = bench.proj();
    let before = bench.checkout();
    // The user's shell is there until the tree is made.
    let shell = bench.home.user().join("bin/bash");
    script(&shell, "exec /bin/bash \"$@\"");
    script(
        &proj.join(".git/hooks/post-checkout"),
        "rm \"$HOME/bin/bash\"; touch \"$HOME/made\"",
    );
    let mut mphd = bench.home.mphd();
    mphd.env("MPHANT_LISTEN", "127.0.0.1:0")
        .env("SHELL", &shell);
    let Bench { home, hub, laptop } = bench;
    drop((hub, laptop));
    let hub = Hub::run(&home, &mut mphd).await;
    let laptop = Device::connect(&home, &hub, "desktop", true).await;
    bench = Bench { home, hub, laptop };

    bench.laptop.refused(apart(&proj, Some("new"))).await;
    assert!(bench.home.user().join("made").exists());
    assert!(!bench.beside().exists());
    assert_eq!(bench.branches(), ["main"]);
    assert_eq!(bench.checkout(), before);
}

#[tokio::test]
async fn a_tree_has_the_branch_that_is_wanted() {
    let mut bench = Bench::new("branches").await;
    let proj = bench.proj();
    let before = bench.checkout();
    let at = |session: &Session| {
        let folder = cwd(session)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        (folder, session.branch.clone().unwrap())
    };
    let is = |folder: &str, branch: &str| (folder.to_owned(), branch.to_owned());

    // One that is there, and stays when its tree goes.
    bench.git(&proj, &["branch", "fix/it"]);
    let there = bench.open(&proj, Some("fix/it")).await;
    assert_eq!(at(&there), is("fix-it", "fix/it"));
    bench.refused(apart(&proj, Some("fix/it")), "fix-it").await;
    // Another one whose folder would be the same.
    let same = bench.open(&proj, Some("fix-it")).await;
    assert_eq!(at(&same), is("fix-it-2", "fix-it"));

    // From where the session was asked for, beside the main checkout all the
    // same.
    let tree = cwd(&same);
    fs::write(tree.join("more"), "").unwrap();
    bench.commit(&tree, "more");
    bench.git(&tree, &["switch", "-q", "--detach"]);
    let next = bench.open(&tree, Some("next")).await;
    assert_eq!(cwd(&next), bench.beside().join("next"));
    assert!(cwd(&next).join("more").exists());
    bench.git(&tree, &["switch", "-q", "fix-it"]);

    // One without a commit of its own goes, whatever it began with.
    bench.laptop.done(close(&next.id)).await;
    bench.laptop.done(close(&there.id)).await;
    bench.laptop.done(close(&same.id)).await;
    assert_eq!(bench.branches(), ["fix-it", "fix/it", "main"]);
    bench.git(&proj, &["branch", "-q", "-D", "fix-it", "fix/it"]);
    // So does one whose commits another branch has by now.
    let merged = bench.open(&proj, Some("merged")).await;
    fs::write(cwd(&merged).join("more"), "").unwrap();
    bench.commit(&cwd(&merged), "more");
    bench.git(&proj, &["branch", "onto", "merged"]);
    bench.laptop.done(close(&merged.id)).await;
    assert_eq!(bench.branches(), ["main", "onto"]);
    assert_eq!(bench.checkout(), before);

    // One that only a remote has; and a repository without a checkout.
    let user = bench.home.user();
    let clone = user.join("clone");
    bench.git(&user, &["clone", "-q", "proj", "clone"]);
    bench.git(&user, &["clone", "-q", "--bare", "proj", "bare.git"]);
    let theirs = bench.open(&clone, Some("onto")).await;
    assert!(cwd(&theirs).join("more").exists());
    let upstream = ["rev-parse", "--abbrev-ref", "onto@{upstream}"];
    assert_eq!(bench.git(&clone, &upstream), "origin/onto");
    bench.git(&clone, &["remote", "add", "other", "../proj"]);
    bench.git(&clone, &["fetch", "-q", "other"]);
    bench.git(&clone, &["branch", "-r", "-d", "origin/onto"]);
    bench.git(&clone, &["fetch", "-q", "origin"]);
    bench.laptop.done(close(&theirs.id)).await;
    let several = "origin/onto, other/onto";
    bench.refused(apart(&clone, Some("onto")), several).await;
    let bare = bench.open(&user.join("bare.git"), None).await;
    let beside = user.canonicalize().unwrap().join("bare.worktrees");
    assert_eq!(cwd(&bare).parent(), Some(&*beside));
    assert_eq!(bare.repo.as_deref(), Some("bare"));
    bench.laptop.done(close(&bare.id)).await;
    assert!(!beside.exists());
}

#[tokio::test]
async fn two_sessions_at_once_get_a_tree_each() {
    let mut bench = Bench::new("both").await;
    let proj = bench.proj();
    bench.git(&proj, &["branch", "a/b"]);
    bench.git(&proj, &["branch", "a-b"]);
    let mut phone = Device::connect(&bench.home, &bench.hub, "phone", true).await;
    for (one, other) in [(None, None), (Some("a/b"), Some("a-b"))] {
        let (one, other) = tokio::join!(
            bench.laptop.ask(apart(&proj, one)),
            phone.ask(apart(&proj, other))
        );
        let mut folders = Vec::new();
        for answer in [one, other] {
            let ServerMessage::SessionOpened { session, .. } = answer else {
                panic!("{answer:?}");
            };
            folders.push(cwd(&bench.place(&session).await));
        }
        assert_ne!(folders[0], folders[1]);
    }
}

#[tokio::test]
async fn a_tree_stays_while_anything_hangs_on_it() {
    let mut bench = Bench::new("stays").await;
    let proj = bench.proj();
    bench.commit(&proj, "all");
    let before = bench.checkout();
    let session = bench.open(&proj, Some("work")).await;
    let tree = cwd(&session);

    let shell = bench.laptop.open(&tree.join("src"), None).await;
    let works = format!("Session {shell} works in this working tree too.");
    bench.stays(&session, &works).await;
    let end = Command::CloseSession {
        session: shell,
        remove_worktree: false,
    };
    bench.laptop.done(end).await;

    let main = tree.join("src/main.rs");
    let committed = fs::read(&main).unwrap();
    fs::write(&main, "changed\n").unwrap();
    bench.stays(&session, "src/main.rs").await;
    fs::write(&main, committed).unwrap();

    bench.git(
        &proj,
        &[
            "worktree",
            "lock",
            "--reason",
            "mine",
            tree.to_str().unwrap(),
        ],
    );
    bench.stays(&session, "locked (mine)").await;
    bench.git(&proj, &["worktree", "unlock", tree.to_str().unwrap()]);

    bench.git(&tree, &["switch", "-q", "--detach"]);
    let empty = ["commit", "-q", "--allow-empty", "-m", "lost"];
    bench.git(&tree, &empty);
    bench.stays(&session, "on no branch").await;
    bench.git(&tree, &["switch", "-q", "work"]);

    let moved = bench.beside().join("moved");
    fs::rename(&tree, &moved).unwrap();
    let moves = |d: &Device| {
        d.session(&session.id)
            .is_some_and(|s| s.cwd.as_deref() == moved.to_str())
    };
    // It looks where it is when something happens.
    bench.laptop.done(prompt(&session.id, "true")).await;
    bench.laptop.until("the moved tree", moves).await;
    bench.refused(close(&session.id), "was moved here").await;
    fs::rename(&moved, &tree).unwrap();
    bench.laptop.done(prompt(&session.id, "true")).await;
    let back = |d: &Device| {
        d.session(&session.id)
            .is_some_and(|s| s.cwd.as_deref() == tree.to_str())
    };
    bench.laptop.until("the tree where it was", back).await;

    let user = bench.home.user();
    bench.git(&user, &["clone", "-q", "proj", "part"]);
    let part = user.join("part");
    bench.git(
        &tree,
        &[
            "submodule",
            "--quiet",
            "add",
            part.to_str().unwrap(),
            "part",
        ],
    );
    bench.commit(&tree, "part");
    bench.stays(&session, "Submodules").await;
    // A submodule has no room for one.
    bench
        .refused(apart(&tree.join("part"), None), "submodule")
        .await;

    // The user's own trees are nothing to the hub, nor is the main checkout.
    let own = user.join("own");
    bench.git(&proj, &["worktree", "add", "-q", own.to_str().unwrap()]);
    for folder in [&own, &proj] {
        let session = bench.laptop.open(folder, None).await;
        let session = bench.place(&session).await;
        assert!(!session.worktree);
        bench.stays(&session, "did not make").await;
    }
    assert_eq!(bench.checkout(), before);
}

#[tokio::test]
async fn a_slow_checkout_holds_up_nobody_and_needs_no_device() {
    let mut bench = Bench::new("slow").await;
    let proj = bench.proj();
    let user = bench.home.user();
    // What it leaves running has git's output for its own.
    let hook = "touch \"$HOME/begun\"\nwhile [ ! -e \"$HOME/go\" ]; do sleep 0.05; done\n\
                sleep 60 &\nexit 1";
    script(&proj.join(".git/hooks/post-checkout"), hook);
    let mut phone = Device::connect(&bench.home, &bench.hub, "phone", true).await;
    let asked = tokio::spawn({
        let new = apart(&proj, Some("slow"));
        async move {
            phone.ask(new).await;
        }
    });
    let begun = async {
        while !user.join("begun").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(WAIT, begun).await.unwrap();
    let shell = bench.laptop.open(&user, None).await;
    bench.laptop.attach(&shell, None).await;
    bench.laptop.write("echo $((6 * 7))\r").await;
    bench.laptop.row("42").await;

    // The phone is gone before its session is there.
    asked.abort();
    assert!(asked.await.unwrap_err().is_cancelled());
    fs::write(user.join("go"), "").unwrap();
    let there = |d: &Device| d.sessions.iter().any(|s| s.worktree);
    bench.laptop.until("the session", there).await;
}

#[tokio::test]
async fn a_tree_that_went_with_its_session_is_made_again() {
    let mut bench = Bench::new("tree-again").await;
    let proj = bench.proj();
    let session = bench.open(&proj.join("src"), None).await;
    let (folder, branch) = (cwd(&session), session.branch.clone().unwrap());
    let tree = bench.beside().join(&branch);
    bench
        .refused(again(&bench.beside().join("other")), "does not know")
        .await;

    // Its branch went as well: it had nothing of its own.
    bench.laptop.done(close(&session.id)).await;
    assert_eq!(bench.branches(), ["main"]);
    let answer = bench.laptop.ask(again(&folder)).await;
    let ServerMessage::SessionOpened { session, .. } = answer else {
        panic!("{answer:?}");
    };
    let session = bench.place(&session).await;
    assert_eq!((cwd(&session), session.worktree), (folder.clone(), true));
    assert_eq!(session.branch.as_ref(), Some(&branch));

    // One with commits stayed, and is what the tree has again, with all of
    // them; and the hub knows once more that it made both.
    fs::write(tree.join("src/mine.rs"), "mine\n").unwrap();
    bench.commit(&tree, "mine");
    bench.laptop.done(close(&session.id)).await;
    assert!(!tree.exists());
    // While the branch is in use elsewhere it cannot come back.
    bench.git(&proj, &["stash", "-u", "-q"]);
    bench.git(&proj, &["checkout", "-q", &branch]);
    bench.refused(again(&folder), "is checked out in").await;
    assert!(!tree.exists());
    bench.git(&proj, &["checkout", "-q", "main"]);
    let answer = bench.laptop.ask(again(&folder)).await;
    let ServerMessage::SessionOpened { session, .. } = answer else {
        panic!("{answer:?}");
    };
    bench.place(&session).await;
    assert_eq!(
        fs::read_to_string(folder.join("mine.rs")).unwrap(),
        "mine\n"
    );
    // It is there already for another one.
    let answer = bench.laptop.ask(again(&folder)).await;
    assert!(
        matches!(answer, ServerMessage::SessionOpened { .. }),
        "{answer:?}"
    );
}

#[tokio::test]
async fn a_tree_on_no_branch_is_made_again_at_its_commit() {
    let mut bench = Bench::new("tree-detached").await;
    let session = bench.open(&bench.proj(), None).await;
    let folder = cwd(&session);
    let commit = bench.git(&folder, &["rev-parse", "HEAD"]);
    bench.git(&folder, &["checkout", "-q", "--detach"]);
    bench.laptop.done(close(&session.id)).await;
    let answer = bench.laptop.ask(again(&folder)).await;
    assert!(
        matches!(answer, ServerMessage::SessionOpened { .. }),
        "{answer:?}"
    );
    assert_eq!(bench.git(&folder, &["rev-parse", "HEAD"]), commit);
    assert_eq!(bench.git(&folder, &["branch", "--show-current"]), "");
}
