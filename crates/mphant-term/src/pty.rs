//! Pseudo-terminals, and the programs in them.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::Stdio;
use std::ptr;

use anyhow::{Context, Result};
use tokio::process::{Child, Command};

use crate::Size;

/// What the variables are called that tell a program in a terminal which one
/// it is in: see [`crate::report`].
const ID: &str = "MPHANT_SESSION";
const SOCKET: &str = "MPHANT_TERMINAL_SOCKET";

/// The program in a new terminal.
pub(crate) struct Program<'a> {
    pub(crate) id: u64,
    pub(crate) socket: &'a Path,
    pub(crate) argv: &'a [String],
    pub(crate) env: &'a [(String, String)],
    pub(crate) cwd: &'a Path,
    pub(crate) size: Size,
}

pub(crate) struct Pty {
    pub(crate) master: OwnedFd,
    /// Held so that a program may close its terminal and open it again
    /// without the terminal ending.
    pub(crate) slave: OwnedFd,
    pub(crate) child: Child,
}

/// Starts a program that leads a session of its own in a new terminal.
pub(crate) fn spawn(program: &Program) -> Result<Pty> {
    let (master, slave) = open(program.size).context("cannot open a terminal")?;
    let (name, arguments) = program.argv.split_first().context("no program given")?;
    let mut command = Command::new(name);
    command
        .args(arguments)
        .env_clear()
        .envs(environment(std::env::vars_os(), program))
        .current_dir(program.cwd)
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave.try_clone()?));
    // SAFETY: only calls what may be called between fork and exec.
    unsafe {
        command.pre_exec(|| {
            lead_session()?;
            if libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command
        .spawn()
        .with_context(|| format!("cannot start {name} in {}", program.cwd.display()))?;
    Ok(Pty {
        master,
        slave,
        child,
    })
}

fn open(size: Size) -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut master, mut slave) = (-1, -1);
    let mut size = winsize(size);
    // SAFETY: both numbers are there to be written to; the name and the
    // settings may be left out.
    let (master, slave) = unsafe {
        check(libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut size,
        ))?;
        (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
    };
    for end in [&master, &slave] {
        // SAFETY: an open descriptor, and a call that takes a number.
        check(unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
    }
    // SAFETY: as above; `settings` is filled in before it is read.
    unsafe {
        let flags = check(libc::fcntl(master.as_raw_fd(), libc::F_GETFL))?;
        check(libc::fcntl(
            master.as_raw_fd(),
            libc::F_SETFL,
            flags | libc::O_NONBLOCK,
        ))?;
        // Backspace takes a whole character away, not its last byte.
        let mut settings: libc::termios = std::mem::zeroed();
        check(libc::tcgetattr(slave.as_raw_fd(), &mut settings))?;
        settings.c_iflag |= libc::IUTF8;
        check(libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &settings))?;
    }
    Ok((master, slave))
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn winsize(size: Size) -> libc::winsize {
    libc::winsize {
        ws_row: size.rows,
        ws_col: size.cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Makes the calling process, just forked, the leader of a new session that
/// inherits nothing but standard input, output and error.
pub(crate) fn lead_session() -> io::Result<()> {
    // SAFETY: all of these may be called between fork and exec, and take
    // numbers or a structure of this function.
    unsafe {
        check(libc::setsid())?;
        // One who starts programs in the background may ignore these, and
        // that is inherited.
        for signal in [
            libc::SIGHUP,
            libc::SIGINT,
            libc::SIGQUIT,
            libc::SIGPIPE,
            libc::SIGTERM,
            libc::SIGCHLD,
            libc::SIGTSTP,
            libc::SIGTTIN,
            libc::SIGTTOU,
        ] {
            libc::signal(signal, libc::SIG_DFL);
        }
        // Marked, not closed: the one with which the standard library hears
        // whether the program started is among them.
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        check(libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit))?;
        for descriptor in 3..limit.rlim_cur.min(65_536) as libc::c_int {
            libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    Ok(())
}

/// `base` without what tells of the terminal, the service or the agent the
/// host was started from, and with what tells of this terminal.
fn environment(
    base: impl Iterator<Item = (OsString, OsString)>,
    program: &Program,
) -> Vec<(OsString, OsString)> {
    /// Everything that begins like this.
    const FAMILIES: &[&str] = &[
        "ALACRITTY_",
        "GHOSTTY_",
        "HERDR_",
        "ITERM_",
        "KITTY_",
        "KONSOLE_",
        "LISTEN_",
        "TERM_",
        "TMUX",
        "VSCODE_",
        "WATCHDOG_",
        "WEZTERM_",
        "ZELLIJ",
    ];
    const NAMES: &[&str] = &[
        "CLAUDECODE",
        "CLAUDE_CODE_CHILD_SESSION",
        "CLAUDE_CODE_ENTRYPOINT",
        "CLAUDE_CODE_SESSION_ID",
        "CLAUDE_CODE_SSE_PORT",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
        "CODEX_SANDBOX",
        "CODEX_SANDBOX_NETWORK_DISABLED",
        "CODEX_THREAD_ID",
        "COLORFGBG",
        "COLUMNS",
        "GPG_TTY",
        "INSIDE_EMACS",
        "INVOCATION_ID",
        "JOURNAL_STREAM",
        "LC_TERMINAL",
        "LC_TERMINAL_VERSION",
        "LINES",
        "LaunchInstanceID",
        "MANAGERPID",
        "NOTIFY_SOCKET",
        "NVIM",
        "OLDPWD",
        "OMPCODE",
        "OMP_BASH_SESSION",
        "PI_SESSION_FILE",
        "PI_SESSION_ID",
        "PI_TERMINAL_OWNER_PID",
        "PI_TOOL_CALL_ID",
        "SHLVL",
        "STY",
        "SYSTEMD_EXEC_PID",
        "TERMCAP",
        "TERMINFO",
        "VIM",
        "VIMRUNTIME",
        "VTE_VERSION",
        "WINDOW",
        "WINDOWID",
        "WT_SESSION",
        "XPC_SERVICE_NAME",
        "_",
        "__CFBundleIdentifier",
    ];
    let foreign = |name: &OsStr| {
        name.to_str().is_some_and(|name| {
            NAMES.contains(&name) || FAMILIES.iter().any(|family| name.starts_with(family))
        })
    };
    let own = [
        ("TERM", "xterm-256color".into()),
        ("COLORTERM", "truecolor".into()),
        ("TERM_PROGRAM", "miniphant".into()),
        ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION").into()),
        ("PWD", program.cwd.as_os_str().to_owned()),
        (ID, program.id.to_string().into()),
        (SOCKET, program.socket.as_os_str().to_owned()),
    ];
    base.filter(|(name, _)| !foreign(name))
        .chain(own.map(|(name, value)| (name.into(), value)))
        .chain((program.env.iter()).map(|(name, value)| (name.into(), value.into())))
        .collect()
}

/// `terminal` is any end of it.
pub(crate) fn resize(terminal: &impl AsRawFd, size: Size) -> io::Result<()> {
    let size = winsize(size);
    // SAFETY: an open descriptor, and a structure this call only reads.
    check(unsafe { libc::ioctl(terminal.as_raw_fd(), libc::TIOCSWINSZ as _, &size) })?;
    Ok(())
}

/// The process group that has the terminal: what the user would interrupt.
pub(crate) fn foreground(terminal: &impl AsRawFd) -> Option<u32> {
    // SAFETY: an open descriptor.
    let group = unsafe { libc::tcgetpgrp(terminal.as_raw_fd()) };
    u32::try_from(group).ok().filter(|group| *group != 0)
}

pub(crate) fn read(from: &impl AsRawFd, into: &mut [u8]) -> io::Result<usize> {
    // SAFETY: an open descriptor, and as much room as is said.
    let read = unsafe { libc::read(from.as_raw_fd(), into.as_mut_ptr().cast(), into.len()) };
    usize::try_from(read).map_err(|_| io::Error::last_os_error())
}

pub(crate) fn write(to: &impl AsRawFd, bytes: &[u8]) -> io::Result<usize> {
    // SAFETY: an open descriptor, and as many bytes as is said.
    let written = unsafe { libc::write(to.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
    usize::try_from(written).map_err(|_| io::Error::last_os_error())
}

/// Sends `signal` to every process of a session, whatever process group it
/// is in. Returns whether there was any.
pub(crate) fn signal_session(leader: u32, signals: &[libc::c_int]) -> bool {
    let mut any = false;
    for process in processes() {
        // SAFETY: calls that take numbers. A process that ended in the
        // meantime is in no session.
        unsafe {
            if process > 1 && libc::getsid(process) == leader as libc::pid_t {
                any = true;
                for signal in signals {
                    libc::kill(process, *signal);
                }
            }
        }
    }
    any
}

/// Whether any program of the terminal is left whose first one is `leader`.
pub fn runs(leader: u32) -> bool {
    signal_session(leader, &[])
}

#[cfg(target_os = "macos")]
fn processes() -> Vec<libc::pid_t> {
    let mut processes: Vec<libc::pid_t> = Vec::new();
    // More may start between the two calls.
    // SAFETY: without a buffer it only counts.
    let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
    processes.resize(count.max(0) as usize + 256, 0);
    let bytes = size_of_val(&processes[..]) as libc::c_int;
    // SAFETY: as much room as is said.
    let count = unsafe { libc::proc_listallpids(processes.as_mut_ptr().cast(), bytes) };
    processes.truncate(count.max(0) as usize);
    processes
}

#[cfg(not(target_os = "macos"))]
fn processes() -> Vec<libc::pid_t> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_not_told_of_the_terminal_the_hub_runs_in() {
        let base = [
            ("PATH", "/bin"),
            ("TERM", "tmux-256color"),
            ("TERM_SESSION_ID", "w0t0p0"),
            ("TMUX", "/tmp/tmux,1,0"),
            ("HERDR_PANE_ID", "4"),
            ("CLAUDECODE", "1"),
            ("CLAUDE_CODE_USE_BEDROCK", "1"),
            ("MPHANT_SESSION", "3"),
            ("LANG", "ja_JP.UTF-8"),
        ];
        let program = Program {
            id: 12,
            socket: Path::new("/s"),
            argv: &[],
            env: &[
                ("LANG".into(), "C".into()),
                ("CLAUDE_CONFIG_DIR".into(), "/c".into()),
            ],
            cwd: Path::new("/work"),
            size: Size { cols: 80, rows: 24 },
        };
        let base = base.map(|(name, value)| (name.into(), value.into()));
        // Later ones win, as for a command.
        let environment: std::collections::BTreeMap<_, _> = environment(base.into_iter(), &program)
            .into_iter()
            .collect();
        let mut expected = vec![
            ("CLAUDE_CODE_USE_BEDROCK", "1"),
            ("CLAUDE_CONFIG_DIR", "/c"),
            ("COLORTERM", "truecolor"),
            ("LANG", "C"),
            ("MPHANT_SESSION", "12"),
            ("MPHANT_TERMINAL_SOCKET", "/s"),
            ("PATH", "/bin"),
            ("PWD", "/work"),
            ("TERM", "xterm-256color"),
            ("TERM_PROGRAM", "miniphant"),
            ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
        ];
        expected.sort();
        let environment: Vec<_> = (environment.iter())
            .map(|(name, value)| (name.to_str().unwrap(), value.to_str().unwrap()))
            .collect();
        assert_eq!(environment, expected);
    }
}
