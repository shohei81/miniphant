//! What programs of the user serve as web pages on this machine
//! ([`Command::Pages`]): who listens, for which session, and what the page is
//! called. Nothing is looked for unless a device asks.
//!
//! [`Command::Pages`]: mphant_protocol::Command::Pages

mod heard;
mod listening;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use anyhow::Result;
use futures_util::future::join_all;
use mphant_protocol::Page;
use mphant_protocol::ask::plain;
use tokio::task::spawn_blocking;

use crate::{Hub, agents, files};
use heard::Heard;

/// Programs of our own: what an app listens at leads to another machine.
const OURS: [&str; 4] = ["mphd", "mph", "miniphant", "Miniphant"];

/// The most characters of a program's name.
const NAME: usize = 60;

/// How far up an ancestor is looked for that is in a session.
const DEPTH: usize = 32;

/// A program that listens on a port.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Listener {
    port: u16,
    pid: u32,
    started: SystemTime,
}

/// What was heard of each that listens, as long as it does.
#[derive(Default)]
pub(crate) struct Served(Mutex<HashMap<Listener, Heard>>);

/// A session a program may belong to.
struct Root {
    session: String,
    /// The process that leads its terminal.
    leader: u32,
    cwd: Option<PathBuf>,
}

/// One that listens, and whose it is.
struct Found {
    listener: Listener,
    /// The one it was started from, or all that work in its folder, the one used
    /// last first.
    sessions: Vec<String>,
}

impl Hub {
    /// The pages of `session`, or all; with `known` what was heard of them
    /// before will do.
    pub(crate) async fn pages(&self, session: Option<String>, known: bool) -> Result<Vec<Page>> {
        if let Some(session) = &session {
            self.terminals.leader(session)?;
        }
        let roots = self.roots();
        let (user, hub) = (files::home(), self.config.home.clone());
        let mut found = spawn_blocking(move || find(&roots, &user, &hub)).await?;
        found.retain(|_, one| {
            let wants = |session: &String| one.sessions.contains(session);
            let is_wanted = session.as_ref().is_none_or(wants);
            is_wanted && !self.is_own_port(one.listener.port)
        });
        let before = {
            let mut served = self.served.0.lock().expect("served lock");
            // All that was heard of those that are gone.
            if session.is_none() {
                served.retain(|listener, _| {
                    let now = found.get(&listener.port);
                    now.is_some_and(|now| now.listener == *listener)
                });
            }
            served.clone()
        };
        let heard = found.into_values().map(async |one| {
            let heard = match before.get(&one.listener) {
                Some(heard) if known => heard.clone(),
                _ => heard::of(one.listener.port).await,
            };
            (one, heard)
        });
        let heard = join_all(heard).await;
        let mut served = self.served.0.lock().expect("served lock");
        let pages = heard.into_iter().filter_map(|(one, heard)| {
            let Found { listener, sessions } = one;
            // One that is silent may still be starting: it is asked again.
            if heard != Heard::Silence {
                served.insert(listener.clone(), heard.clone());
            }
            let silent = heard == Heard::Silence;
            let (https, title) = match heard {
                Heard::Page { https, title } => (https, title),
                Heard::Silence => (false, None),
                Heard::Other => return None,
            };
            Some(Page {
                port: listener.port,
                https,
                title,
                program: program(listener.pid),
                session: session.clone().or_else(|| sessions.into_iter().next()),
                silent,
            })
        });
        Ok(pages.collect())
    }

    /// The sessions there are, the one used last first.
    fn roots(&self) -> Vec<Root> {
        let sessions = self.terminals.sessions().borrow().clone();
        let mut sessions: Vec<_> = sessions.iter().collect();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.active_at));
        let root = |session: &&mphant_protocol::Session| {
            Some(Root {
                session: session.id.clone(),
                leader: self.terminals.leader(&session.id).ok()?,
                cwd: session.cwd.as_ref().map(PathBuf::from),
            })
        };
        sessions.iter().filter_map(root).collect()
    }
}

/// Who listens for a session, or in a folder below the home folder `user`, by
/// port. `hub` is the hub's own folder.
fn find(roots: &[Root], user: &Path, hub: &Path) -> BTreeMap<u16, Found> {
    let user = user.canonicalize().unwrap_or_else(|_| user.to_owned());
    let socket = mphant_term::socket(hub);
    let mut found = BTreeMap::<u16, Found>::new();
    for (pid, ports) in listening::all() {
        let Some(started) = agents::started(pid) else {
            continue;
        };
        let is_ours = agents::program(pid).is_some_and(|name| OURS.contains(&&*name));
        // What an agent itself listens at is there for its own parts.
        if is_ours || agents::is_agent(pid) {
            continue;
        }
        let cwd = agents::folder(pid);
        let from = in_session(pid, roots).or_else(|| noted(pid, roots, socket.as_deref()));
        let sessions = match (from, &cwd) {
            (Some(session), _) => vec![session],
            (None, Some(cwd)) => in_folder(cwd, roots, &user),
            (None, None) => Vec::new(),
        };
        if sessions.is_empty() && !cwd.is_some_and(|cwd| is_work(&cwd, &user)) {
            continue;
        }
        for port in ports {
            let listener = Listener { port, pid, started };
            let one = Found {
                listener,
                sessions: sessions.clone(),
            };
            // A server and those it started may all have the port.
            let first = found.get(&port).is_none_or(|known| {
                let known = (
                    known.sessions.is_empty(),
                    known.listener.started,
                    known.listener.pid,
                );
                (one.sessions.is_empty(), started, pid) < known
            });
            if first {
                found.insert(port, one);
            }
        }
    }
    found
}

/// The session in whose terminal the process or one it comes from was started.
fn in_session(pid: u32, roots: &[Root]) -> Option<String> {
    let mut pid = pid;
    for _ in 0..DEPTH {
        // SAFETY: only asks for a number.
        let leader = unsafe { libc::getsid(pid as libc::pid_t) };
        if let Some(root) = roots.iter().find(|root| root.leader as i32 == leader) {
            return Some(root.session.clone());
        }
        pid = agents::parent(pid).filter(|&parent| parent > 1)?;
    }
    None
}

/// The session its environment names, which it keeps when the one that started
/// it is gone. `socket` tells this hub's terminals from another's.
fn noted(pid: u32, roots: &[Root], socket: Option<&Path>) -> Option<String> {
    let session = agents::variable(pid, "MPHANT_SESSION")?;
    let its = agents::variable(pid, "MPHANT_TERMINAL_SOCKET")?;
    let is_here = Path::new(&its) == socket? && roots.iter().any(|root| root.session == session);
    is_here.then_some(session)
}

/// The sessions in whose folder `cwd` is: of the folder deepest down, in their
/// order. In a folder that holds the home folder there is everybody's work.
fn in_folder(cwd: &Path, roots: &[Root], user: &Path) -> Vec<String> {
    let folder = |root: &Root| {
        let folder = root.cwd.clone()?;
        (cwd.starts_with(&folder) && !user.starts_with(&folder)).then_some(folder)
    };
    // All of them are above `cwd`, so the longest is the deepest.
    let Some(deepest) = roots.iter().filter_map(folder).max() else {
        return Vec::new();
    };
    let there = roots
        .iter()
        .filter(|root| root.cwd.as_ref() == Some(&deepest));
    there.map(|root| root.session.clone()).collect()
}

/// Whether what works in `cwd` is likely something the user started himself. A
/// Mac's apps have their folders in the library.
fn is_work(cwd: &Path, user: &Path) -> bool {
    let below = cwd.strip_prefix(user).ok();
    below.is_some_and(|below| {
        let library = cfg!(target_os = "macos") && below.starts_with("Library");
        below != Path::new("") && !library
    })
}

/// What to call the program of a process: what an interpreter runs rather than
/// the interpreter.
fn program(pid: u32) -> String {
    let args = agents::args(pid).unwrap_or_default();
    let named = called(&args).or_else(|| agents::program(pid));
    named.map_or_else(String::new, |name| plain(&name, NAME))
}

fn called(args: &[String]) -> Option<String> {
    const RUN: [&str; 9] = [
        "node", "nodejs", "bun", "deno", "python", "ruby", "perl", "php", "java",
    ];
    let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
    let (first, mut rest) = args.split_first()?;
    // Some give themselves a title, `next-server (v16.0.1)`.
    let first = name(first.split(" (").next()?);
    let first = first.trim_start_matches('-');
    let family = first.to_ascii_lowercase();
    let family = family.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    if !RUN.contains(&family) {
        return (!first.is_empty() && !first.contains(' ')).then(|| first.to_owned());
    }
    while let Some((word, after)) = rest.split_first() {
        rest = after;
        match word.as_str() {
            // A module by its name.
            "-m" if family == "python" => return rest.first().cloned(),
            // The words after these are code, or go with the option.
            "-c" | "-e" | "-p" | "--eval" | "--print" => break,
            "-r"
            | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "-C"
            | "--conditions"
            | "--env-file" => rest = rest.get(1..).unwrap_or_default(),
            "run" | "x" | "serve" | "task" | "exec" if matches!(family, "bun" | "deno") => {}
            option if option.starts_with('-') => {}
            script => return Some(script_name(script)),
        }
    }
    Some(first.to_owned())
}

/// `vite` for `/src/web/node_modules/vite/bin/vite.js`, and the package's name
/// where the file's says nothing.
fn script_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let Some((_, inside)) = path.rsplit_once("node_modules/") else {
        return file.to_owned();
    };
    let stem = file.split('.').next().unwrap_or(file);
    let plain = ["index", "cli", "main", "bin", "server", "start", "dev"];
    let mut parts = inside.split('/');
    match parts.next() {
        Some(package) if plain.contains(&stem) && package.starts_with('@') => {
            format!("{package}/{}", parts.next().unwrap_or_default())
        }
        Some(package) if plain.contains(&stem) => package.to_owned(),
        _ => stem.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_called_what_people_call_it() {
        for (line, name) in [
            ("node /src/web/node_modules/.bin/vite --port 3000", "vite"),
            ("node /src/web/node_modules/vite/bin/vite.js", "vite"),
            (
                "node --require ./hook.js /w/node_modules/@foo/dev/cli.mjs",
                "@foo/dev",
            ),
            ("/usr/bin/python3.13 -u -m http.server 8000", "http.server"),
            ("Python manage.py runserver", "manage.py"),
            ("python3 -c import_this", "python3"),
            ("node server.js", "server.js"),
            ("bun run dev.ts", "dev.ts"),
            ("deno serve main.ts", "main.ts"),
            ("/opt/homebrew/bin/hugo server", "hugo"),
        ] {
            let args: Vec<_> = line.split(' ').map(str::to_owned).collect();
            assert_eq!(called(&args).as_deref(), Some(name), "{line}");
        }
        let title = ["next-server (v16.0.1)".to_owned()];
        assert_eq!(called(&title).as_deref(), Some("next-server"));
        assert_eq!(called(&[]), None);
    }

    #[test]
    fn a_program_belongs_to_the_deepest_folder_a_session_works_in() {
        let user = Path::new("/home/me");
        let root = |session: &str, cwd: &str| Root {
            session: session.into(),
            leader: 0,
            cwd: Some(cwd.into()),
        };
        // The one used last comes first.
        let roots = [
            root("1", "/home/me"),
            root("2", "/home/me/web"),
            root("3", "/home/me/web"),
            root("4", "/home/me/web/api"),
        ];
        for (cwd, session) in [
            ("/home/me/web", &["2", "3"][..]),
            ("/home/me/web/src", &["2", "3"]),
            ("/home/me/web/api/src", &["4"]),
            ("/home/me/website", &[]),
            ("/home/me", &[]),
        ] {
            let found = in_folder(Path::new(cwd), &roots, user);
            assert_eq!(found, session, "{cwd}");
        }
        assert!(is_work(Path::new("/home/me/other"), user));
        assert!(!is_work(user, user));
        assert!(!is_work(Path::new("/usr/share"), user));
    }
}
