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
use tokio::task::spawn_blocking;

use crate::{Hub, agents, files};
use heard::Heard;

/// Programs of our own: what an app listens at leads to another machine.
const OURS: [&str; 4] = ["mphd", "mph", "miniphant", "Miniphant"];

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
    session: Option<String>,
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
            let is_wanted = session.is_none() || one.session == session;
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
            let Found { listener, session } = one;
            // One that is silent may still be starting: it is asked again.
            if heard != Heard::Silence {
                served.insert(listener.clone(), heard.clone());
            }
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
                session,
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
        if agents::program(pid).is_some_and(|name| OURS.contains(&&*name)) {
            continue;
        }
        let cwd = agents::folder(pid);
        let session = in_session(pid, roots)
            .or_else(|| noted(pid, roots, socket.as_deref()))
            .or_else(|| in_folder(cwd.as_deref()?, roots, &user));
        if session.is_none() && !cwd.is_some_and(|cwd| is_work(&cwd, &user)) {
            continue;
        }
        for port in ports {
            let listener = Listener { port, pid, started };
            let one = Found {
                listener,
                session: session.clone(),
            };
            // A server and those it started may all have the port.
            let first = found.get(&port).is_none_or(|known| {
                let known = (
                    known.session.is_none(),
                    known.listener.started,
                    known.listener.pid,
                );
                (one.session.is_none(), started, pid) < known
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

/// The session in whose folder `cwd` is: the one deepest down, and of those in the
/// same the one used last. In a folder that holds the home folder there is
/// everybody's work.
fn in_folder(cwd: &Path, roots: &[Root], user: &Path) -> Option<String> {
    let mut deepest: Option<(&Path, &str)> = None;
    for root in roots {
        let Some(folder) = root.cwd.as_deref() else {
            continue;
        };
        let is_in = cwd.starts_with(folder) && !user.starts_with(folder);
        if is_in && deepest.is_none_or(|(known, _)| folder != known && folder.starts_with(known)) {
            deepest = Some((folder, &root.session));
        }
    }
    deepest.map(|(_, session)| session.to_owned())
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
    called(&args).unwrap_or_else(|| agents::program(pid).unwrap_or_default())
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
            ("/home/me/web", Some("2")),
            ("/home/me/web/src", Some("2")),
            ("/home/me/web/api/src", Some("4")),
            ("/home/me/website", None),
            ("/home/me", None),
        ] {
            let found = in_folder(Path::new(cwd), &roots, user);
            assert_eq!(found.as_deref(), session, "{cwd}");
        }
        assert!(is_work(Path::new("/home/me/other"), user));
        assert!(!is_work(user, user));
        assert!(!is_work(Path::new("/usr/share"), user));
    }
}
