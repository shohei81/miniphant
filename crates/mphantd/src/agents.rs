//! Which coding agent runs in a terminal, and how each is started.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;
use tokio::process::Command;
use tokio::time::timeout;

use crate::store;

/// A coding agent the hub knows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Known {
    /// What the protocol calls it: [`mphant_protocol::Harness::name`].
    pub name: &'static str,
    /// What people call it.
    pub title: &'static str,
    /// Its program, as looked for on `PATH`.
    pub program: &'static str,
}

const fn known(name: &'static str, title: &'static str, program: &'static str) -> Known {
    Known {
        name,
        title,
        program,
    }
}

/// The agents the hub knows, those first whose screens it reads.
pub(crate) const KNOWN: &[Known] = &[
    known("claude", "Claude Code", "claude"),
    known("codex", "Codex", "codex"),
    known("omp", "omp", "omp"),
    known("opencode", "opencode", "opencode"),
    known("grok", "Grok Build", "grok"),
    known("gemini", "Gemini CLI", "gemini"),
    known("copilot", "GitHub Copilot", "copilot"),
    known("cursor", "Cursor", "cursor-agent"),
    known("amp", "Amp", "amp"),
];

/// The agent [`mphant_protocol::Session::agent`] calls `name`.
pub(crate) fn named(name: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.name == name)
}

// ── Which one runs ─────────────────────────────────────────────────────

/// An agent at work in a terminal's foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Running {
    pub agent: &'static Known,
    pub pid: u32,
}

/// Programs that only run another one: the shell the hub starts a harness
/// in, and what package managers put in front of a script.
const WRAPPERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "env",
    "node",
    "bun",
    "deno",
    "npx",
    "bunx",
    "npm",
    "pnpm",
    "yarn",
    "python",
    "python3",
    "uv",
    "uvx",
    "direnv",
    "mise",
    "caffeinate",
    "nice",
];

/// How deep an agent is looked for below the process that leads the
/// foreground.
const DEPTH: usize = 4;

/// The agent in the process group that `leader` leads.
pub(crate) fn running(leader: u32) -> Option<Running> {
    let mut level = vec![leader];
    let mut group: Option<Vec<(u32, u32)>> = None;
    for _ in 0..DEPTH {
        let mut wrappers = Vec::new();
        for &pid in &level {
            let Some(args) = system::args(pid) else {
                continue;
            };
            if let Some(agent) = agent(&args) {
                return Some(Running { agent, pid });
            }
            if args
                .first()
                .is_some_and(|arg| WRAPPERS.contains(&base(arg)))
            {
                wrappers.push(pid);
            }
        }
        if wrappers.is_empty() {
            return None;
        }
        let group = group.get_or_insert_with(|| {
            let members = system::group(leader).into_iter();
            members
                .filter_map(|pid| Some((pid, system::process(pid)?.parent)))
                .collect()
        });
        level = group
            .iter()
            .filter(|(pid, parent)| wrappers.contains(parent) && pid != parent)
            .map(|(pid, _)| *pid)
            .collect();
    }
    None
}

/// The last part of a program's path, without the `-` a login shell has in
/// front of its name.
fn base(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_prefix('-').unwrap_or(name)
}

/// The agent a command line runs in its terminal, if it is one.
fn agent(args: &[String]) -> Option<&'static Known> {
    let first = base(args.first()?);
    let by_program = |name: &str| KNOWN.iter().find(|known| known.program == name);
    if let Some(agent) = by_program(first) {
        return interactive(&args[1..]).then_some(agent);
    }
    if !WRAPPERS.contains(&first) {
        return None;
    }
    // `node …/bin/codex.js`, `bash …/claude`; for `bash -c '…'` the program
    // is a child.
    let script = args[1..].iter().position(|arg| !arg.starts_with('-'))? + 1;
    if args[1..script].iter().any(|arg| {
        !arg.starts_with("--") && arg.ends_with('c') && !matches!(first, "node" | "bun" | "deno")
    }) {
        return None;
    }
    let path = &args[script];
    let name = base(path);
    let name = [".js", ".mjs", ".cjs", ".ts", ".sh"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    // Packages whose script has a name of its own.
    let package = [
        ("/claude-code/", "claude"),
        ("/gemini-cli/", "gemini"),
        ("/@github/copilot/", "copilot"),
        ("/@sourcegraph/amp/", "amp"),
        ("/cursor-agent/", "cursor"),
    ];
    let agent = by_program(name).or_else(|| {
        let (_, name) = package.iter().find(|(part, _)| path.contains(part))?;
        named(name)
    })?;
    interactive(&args[script + 1..]).then_some(agent)
}

/// Whether an agent with these arguments talks in its terminal, and does not
/// just print an answer or manage its settings.
fn interactive(args: &[String]) -> bool {
    const PRINTS: &[&str] = &[
        "-p",
        "--print",
        "--single",
        "-h",
        "--help",
        "-V",
        "--version",
        "--list-models",
    ];
    const COMMANDS: &[&str] = &[
        "exec",
        "e",
        "run",
        "login",
        "logout",
        "auth",
        "mcp",
        "mcp-server",
        "app-server",
        "acp",
        "serve",
        "web",
        "completion",
        "completions",
        "update",
        "upgrade",
        "doctor",
        "plugin",
        "plugins",
        "providers",
        "models",
        "config",
        "stats",
        "export",
        "import",
        "install",
        "setup-token",
        "sandbox",
        "debug",
        "features",
        "inspect",
    ];
    let mut after_flag = false;
    for arg in args {
        let flag = arg.starts_with('-');
        if PRINTS.contains(&arg.as_str())
            || !flag && !after_flag && COMMANDS.contains(&arg.as_str())
        {
            return false;
        }
        // A flag's value is no command.
        after_flag = flag && !arg.contains('=');
    }
    true
}

// ── Starting one ───────────────────────────────────────────────────────

/// A program for a new terminal.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Start {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The id the harness was told to keep the conversation under.
    pub session: Option<String>,
}

/// The shell the user logs in with.
pub(crate) fn shell() -> String {
    let set = std::env::var("SHELL").ok();
    set.filter(|shell| shell.starts_with('/'))
        .or_else(account_shell)
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

/// Shells that take `-l -i -c` and a command with `"$NAME"` in it.
fn plain(shell: &str) -> bool {
    matches!(base(shell), "bash" | "zsh" | "fish" | "ksh" | "sh" | "dash")
}

/// A login shell.
pub(crate) fn start_shell(shell: &str) -> Start {
    Start {
        argv: vec![shell.to_owned(), "-l".to_owned()],
        env: vec![("SHELL".to_owned(), shell.to_owned())],
        session: None,
    }
}

/// Whether [`start`] has the harness tell what it writes while it does.
pub(crate) fn tells_writing(agent: &str) -> bool {
    matches!(agent, "claude" | "omp")
}

/// The extension that has omp tell what it writes: the text of each message
/// as it comes, a few times a second, to one `mph hook omp` that runs as long
/// as omp does. The prompt too: of a conversation's first turn omp writes
/// nothing down before it has an answer. Whatever goes wrong there is nothing
/// to omp.
const OMP_WRITES: &str = r#"import { spawn } from "node:child_process";
const CLI = __CLI__;
const PAUSE = 80;
export default function (pi) {
  let child, message = 0, index = 0, text = "", timer;
  const send = (end, prompt) => {
    clearTimeout(timer);
    timer = undefined;
    if (!text && !(end && index)) return;
    try {
      if (!child) {
        child = spawn(CLI, ["hook", "omp"], { stdio: ["pipe", "ignore", "ignore"] });
        child.on("error", () => {});
        child.stdin.on("error", () => {});
        child.unref();
      }
      const name = `${process.pid}-${message}`;
      const piece = { message: name, index, text, end: !!end, prompt: !!prompt };
      child.stdin.write(JSON.stringify(piece) + "\n");
    } catch {}
    index += 1;
    text = "";
  };
  const next = (prompt) => {
    send(true, prompt);
    message += 1;
    index = 0;
  };
  pi.on("message_update", (event) => {
    const says = event.assistantMessageEvent;
    if (says?.type === "text_start" && index + text.length > 0) next();
    if (says?.type !== "text_delta" || !says.delta) return;
    text += says.delta;
    timer ??= setTimeout(send, PAUSE);
  });
  pi.on("message_end", (event) => {
    const { role, content } = event.message ?? {};
    if (role === "user") {
      const parts = Array.isArray(content) ? content : [{ type: "text", text: content }];
      text = parts.filter((part) => part.type === "text").map((part) => part.text).join("\n");
    }
    next(role === "user");
  });
}
"#;

/// Runs `agent` in the user's login shell, so that it has their `PATH` and
/// environment, and leaves such a shell behind when it ends. With `vim`, it
/// starts in its Vim mode if it has one that can be asked for this once. What
/// the harness is told is in files in `dir` and in the environment, so that
/// no shell has to quote it. `cli` is the `mph` its hook runs.
pub(crate) fn start(
    agent: &Known,
    vim: bool,
    shell: &str,
    dir: &Path,
    cli: &Path,
) -> Result<Start> {
    let mut env = vec![("SHELL".to_owned(), shell.to_owned())];
    let mut command = agent.program.to_owned();
    let mut session = None;
    let mut give = |command: &mut String, flag: &str, name: &str, value: String| {
        command.push_str(&format!(" {flag} \"${name}\""));
        env.push((name.to_owned(), value));
    };
    const SETTINGS: &str = "MPHANT_START_SETTINGS";
    const SESSION: &str = "MPHANT_START_SESSION";
    match agent.name {
        "claude" => {
            // Settings given like this add to the user's own.
            let hook = format!("{} hook claude", quoted(&cli.to_string_lossy()));
            // It waits for the first, and goes on beside the second.
            let mut settings = json!({ "hooks": {
                "SessionStart": [{ "hooks": [{ "type": "command", "command": hook }] }],
                "MessageDisplay": [{ "hooks": [
                    { "type": "command", "command": hook, "async": true }
                ] }],
            } });
            if vim {
                settings["editorMode"] = "vim".into();
            }
            let path = dir.join(if vim {
                "claude-vim.json"
            } else {
                "claude.json"
            });
            store::write_private(&path, settings.to_string().as_bytes())?;
            give(
                &mut command,
                "--settings",
                SETTINGS,
                path.to_string_lossy().into_owned(),
            );
            let id = uuid()?;
            give(&mut command, "--session-id", SESSION, id.clone());
            session = Some(id);
        }
        "omp" => {
            if vim {
                let path = dir.join("omp-vim.yml");
                store::write_private(&path, b"tui:\n  vimMode: true\n")?;
                give(
                    &mut command,
                    "--config",
                    SETTINGS,
                    path.to_string_lossy().into_owned(),
                );
            }
            let path = dir.join("omp-writes.js");
            let cli = json!(cli.to_string_lossy()).to_string();
            store::write_private(&path, OMP_WRITES.replace("__CLI__", &cli).as_bytes())?;
            give(
                &mut command,
                "-e",
                "MPHANT_START_EXTENSION",
                path.to_string_lossy().into_owned(),
            );
            let id = uuid()?;
            give(&mut command, "--session-id", SESSION, id.clone());
            session = Some(id);
        }
        "codex" if vim => command.push_str(" -c tui.vim_mode_default=true"),
        // Grok's Vim mode is in its own settings only, and the others have
        // none that is known.
        _ => {}
    }
    command.push_str("; exec \"$SHELL\" -l -i");
    let runs = if plain(shell) { shell } else { "/bin/sh" };
    Ok(Start {
        argv: [runs, "-l", "-i", "-c", &command]
            .map(str::to_owned)
            .to_vec(),
        env,
        session,
    })
}

/// `text` as one word for `sh`.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A random UUID (version 4).
fn uuid() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex = mphant_protocol::hex::encode(&bytes);
    Ok([
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-"))
}

/// How long the user's shell may take to say its `PATH`.
const SHELL_START: Duration = Duration::from_secs(10);

/// The `PATH` programs have in a terminal of the user, which a hub started
/// with the system does not have itself.
pub(crate) async fn path(shell: &str) -> OsString {
    let own = std::env::var_os("PATH").unwrap_or_default();
    if !plain(shell) {
        return own;
    }
    const MARK: &str = "mphant-path:";
    let mut command = Command::new(shell);
    command
        .args(["-l", "-i", "-c", "printf '\\nmphant-path:%s\\n' \"$PATH\""])
        .env("SHELL", shell)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // SAFETY: `setsid` is safe between fork and exec. An interactive shell
    // would else take the terminal of a hub that was started from one.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let said = match timeout(SHELL_START, command.output()).await {
        Ok(Ok(output)) => String::from_utf8_lossy(&output.stdout).into_owned(),
        _ => return own,
    };
    said.lines()
        .rev()
        .find_map(|line| line.strip_prefix(MARK))
        .filter(|path| !path.is_empty())
        .map_or(own, OsString::from)
}

/// The agents whose program is on `path`.
pub(crate) fn installed(path: &OsStr) -> HashSet<&'static str> {
    KNOWN
        .iter()
        .filter(|known| crate::files::program(path, known.program).is_some())
        .map(|known| known.name)
        .collect()
}

/// Whether the shell `pid` still runs what [`start`] gave it, and has not
/// become the one that is left behind.
pub(crate) fn starts(pid: u32) -> bool {
    system::args(pid).is_some_and(|args| args.iter().any(|arg| arg == "-c"))
}

pub(crate) use system::{folder, foreground, process};

/// What the system knows of a process.
#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::mem::{MaybeUninit, size_of};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Process {
        pub parent: u32,
        pub started: SystemTime,
        /// Its terminal, e.g. `ttys003`.
        pub tty: Option<String>,
    }

    fn info<T>(pid: u32, flavor: c_int) -> Option<T> {
        let mut value = MaybeUninit::<T>::uninit();
        let size = size_of::<T>() as c_int;
        // SAFETY: the buffer is as large as said, and only read when the
        // system filled all of it with the plain integers it is made of.
        unsafe {
            let read = libc::proc_pidinfo(pid as c_int, flavor, 0, value.as_mut_ptr().cast(), size);
            (read == size).then(|| value.assume_init())
        }
    }

    pub(crate) fn process(pid: u32) -> Option<Process> {
        let info: libc::proc_bsdinfo = info(pid, libc::PROC_PIDTBSDINFO)?;
        let mut name = [0 as c_char; 64];
        // SAFETY: the buffer is as large as said; the name ends in NUL.
        let tty = unsafe {
            unsafe extern "C" {
                fn devname_r(
                    dev: libc::dev_t,
                    kind: libc::mode_t,
                    buf: *mut c_char,
                    len: c_int,
                ) -> *mut c_char;
            }
            let device = info.e_tdev as libc::dev_t;
            let found = devname_r(
                device,
                libc::S_IFCHR,
                name.as_mut_ptr(),
                name.len() as c_int,
            );
            (info.e_tdev != u32::MAX && !found.is_null())
                .then(|| CStr::from_ptr(found).to_string_lossy().into_owned())
        };
        Some(Process {
            parent: info.pbi_ppid,
            started: UNIX_EPOCH
                + Duration::from_secs(info.pbi_start_tvsec)
                + Duration::from_micros(info.pbi_start_tvusec),
            tty: tty.filter(|tty| tty.starts_with("tty")),
        })
    }

    /// The folder it works in.
    pub(crate) fn folder(pid: u32) -> Option<PathBuf> {
        let info: libc::proc_vnodepathinfo = info(pid, libc::PROC_PIDVNODEPATHINFO)?;
        let path = info.pvi_cdir.vip_path.as_flattened();
        // SAFETY: the system ends the path with NUL within the array.
        let path = unsafe { CStr::from_ptr(path.as_ptr()) };
        let path = std::ffi::OsStr::from_bytes(path.to_bytes());
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Who leads the group in the foreground of its terminal.
    pub(crate) fn foreground(pid: u32) -> Option<u32> {
        let info: libc::proc_bsdinfo = info(pid, libc::PROC_PIDTBSDINFO)?;
        (info.e_tpgid != 0 && info.e_tpgid != u32::MAX).then_some(info.e_tpgid)
    }

    /// The processes in the group that `leader` leads.
    pub(super) fn group(leader: u32) -> Vec<u32> {
        let mut pids = [0 as libc::pid_t; 256];
        let size = size_of_val(&pids) as c_int;
        // SAFETY: the buffer is as large as said.
        let count = unsafe {
            libc::proc_listpgrppids(leader as libc::pid_t, pids.as_mut_ptr().cast(), size)
        };
        let count = usize::try_from(count).unwrap_or(0).min(pids.len());
        pids[..count].iter().map(|&pid| pid as u32).collect()
    }

    /// Its arguments, the program's name first.
    pub(super) fn args(pid: u32) -> Option<Vec<String>> {
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as c_int];
        // As much as a command line and its environment may take.
        let mut buffer = vec![0u8; 1 << 20];
        let mut size = buffer.len();
        // SAFETY: the buffer is as large as said, and `size` then says how
        // much of it was filled.
        let failed = unsafe {
            libc::sysctl(
                name.as_mut_ptr(),
                name.len() as u32,
                buffer.as_mut_ptr().cast::<c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if failed != 0 {
            return None;
        }
        // The number of arguments, the program's path, padding, and the
        // arguments, each ending in NUL.
        let (count, rest) = buffer[..size].split_first_chunk::<4>()?;
        let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
        let path = rest.iter().position(|&b| b == 0)?;
        let start = path + rest[path..].iter().position(|&b| b != 0)?;
        let args = rest[start..].split(|&b| b == 0).take(count);
        Some(
            args.map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect(),
        )
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Process {
        pub parent: u32,
        pub started: SystemTime,
        /// Its terminal, e.g. `pts-3`.
        pub tty: Option<String>,
    }

    /// The fields of `/proc/<pid>/stat` after the program's name, which may
    /// hold spaces itself.
    fn stat(pid: u32) -> Option<Vec<String>> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (_, fields) = stat.rsplit_once(") ")?;
        Some(fields.split(' ').map(str::to_owned).collect())
    }

    /// When the system started, in seconds since the Unix epoch.
    fn booted() -> u64 {
        static BOOTED: OnceLock<u64> = OnceLock::new();
        *BOOTED.get_or_init(|| {
            let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
            stat.lines()
                .find_map(|line| line.strip_prefix("btime ")?.parse().ok())
                .unwrap_or(0)
        })
    }

    pub(crate) fn process(pid: u32) -> Option<Process> {
        let stat = stat(pid)?;
        let ticks: u64 = stat.get(19)?.parse().ok()?;
        // SAFETY: only asks for a number.
        let rate = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        let tty = fs::read_link(format!("/proc/{pid}/fd/0")).ok();
        let tty = tty
            .as_deref()
            .and_then(|path| path.to_str()?.strip_prefix("/dev/"));
        Some(Process {
            parent: stat.get(1)?.parse().ok()?,
            started: UNIX_EPOCH
                + Duration::from_secs(booted())
                + Duration::from_millis(ticks * 1000 / rate),
            tty: tty
                .filter(|tty| tty.starts_with("pts/") || tty.starts_with("tty"))
                .map(|tty| tty.replace('/', "-")),
        })
    }

    /// The folder it works in.
    pub(crate) fn folder(pid: u32) -> Option<PathBuf> {
        fs::read_link(format!("/proc/{pid}/cwd")).ok()
    }

    /// Who leads the group in the foreground of its terminal.
    pub(crate) fn foreground(pid: u32) -> Option<u32> {
        stat(pid)?.get(5)?.parse().ok()
    }

    /// The processes in the group that `leader` leads.
    pub(super) fn group(leader: u32) -> Vec<u32> {
        let group = leader.to_string();
        fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter(|&pid| stat(pid).is_some_and(|stat| stat.get(2) == Some(&group)))
            .collect()
    }

    /// Its arguments, the program's name first.
    pub(super) fn args(pid: u32) -> Option<Vec<String>> {
        let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let line = line.strip_suffix(b"\0").unwrap_or(&line);
        let args = line.split(|&b| b == 0);
        Some(
            args.map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect(),
        )
    }
}

/// The shell the system has for this user.
fn account_shell() -> Option<String> {
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = [0 as std::ffi::c_char; 4096];
    let mut found = std::ptr::null_mut();
    // SAFETY: the buffers are as large as said and outlive the entry, whose
    // strings end in NUL; it is only read when one was found.
    unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        );
        if found.is_null() || (*found).pw_shell.is_null() {
            return None;
        }
        let shell = std::ffi::CStr::from_ptr((*found).pw_shell).to_str().ok()?;
        shell.starts_with('/').then(|| shell.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(line: &str) -> Option<&'static str> {
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        agent(&args).map(|agent| agent.name)
    }

    #[test]
    fn an_agent_is_known_by_its_command_line_also_behind_a_wrapper() {
        for (line, name) in [
            ("claude", "claude"),
            ("/Users/me/.local/bin/claude --resume", "claude"),
            ("codex -c tui.vim_mode_default=true", "codex"),
            ("codex --model exec resume", "codex"),
            ("node /opt/homebrew/bin/codex", "codex"),
            ("node --no-warnings /x/@openai/codex/bin/codex.js", "codex"),
            ("node /x/@anthropic-ai/claude-code/cli.js", "claude"),
            ("bash /home/me/bin/claude --session-id 1", "claude"),
            ("bun /x/bin/omp", "omp"),
            ("cursor-agent", "cursor"),
        ] {
            assert_eq!(runs(line), Some(name), "{line}");
        }
        for line in [
            "claude -p hello",
            "codex exec fix",
            "omp --version",
            "opencode serve",
            "bash -l -i -c claude",
            "node server.js",
            "vim claude",
            "-zsh",
        ] {
            assert_eq!(runs(line), None, "{line}");
        }
    }

    #[test]
    fn the_system_tells_what_runs_in_a_group() {
        use std::os::unix::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("mphd-agents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let script = dir.join("claude");
        std::fs::write(&script, "sleep 30\nexit\n").unwrap();
        // A shell that runs the wrapper of an agent as its child.
        let line = format!("/bin/sh {} --resume; exit", script.display());
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &line])
            .current_dir(&dir)
            .process_group(0)
            .spawn()
            .unwrap();
        let found = (0..100).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            running(child.id())
        });
        let found = found.expect("the agent is found");
        assert_eq!(found.agent.name, "claude");
        assert_ne!(found.pid, child.id());
        assert_eq!(folder(found.pid).as_deref(), Some(dir.as_path()));
        let process = process(found.pid).unwrap();
        assert_eq!(process.parent, child.id());
        assert!(process.started.elapsed().unwrap() < Duration::from_secs(30));
        // SAFETY: only sends a signal to the group made above.
        unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
        child.wait().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn vim_mode_is_asked_for_this_once_and_values_go_by_the_environment() {
        let dir = std::env::temp_dir().join(format!("mphd-starts-{}", std::process::id()));
        let cli = Path::new("/Applications/It's here/mph");
        let start =
            |name: &str, vim| start(named(name).unwrap(), vim, "/bin/zsh", &dir, cli).unwrap();
        let settings = |start: &Start| {
            let (_, path) = start
                .env
                .iter()
                .find(|(name, _)| name == "MPHANT_START_SETTINGS")?;
            std::fs::read_to_string(path).ok()
        };

        let claude = start("claude", true);
        assert_eq!(claude.argv[..4], ["/bin/zsh", "-l", "-i", "-c"]);
        assert!(claude.argv[4].starts_with("claude --settings \"$MPHANT_START_SETTINGS\" "));
        assert!(!claude.argv[4].contains("Applications"));
        let given: serde_json::Value = serde_json::from_str(&settings(&claude).unwrap()).unwrap();
        assert_eq!(given["editorMode"], "vim");
        assert_eq!(
            given["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            r"'/Applications/It'\''s here/mph' hook claude"
        );
        // Claude Code does not wait for the one that tells what it writes.
        let writes = &given["hooks"]["MessageDisplay"][0]["hooks"][0];
        assert_eq!(writes["async"], true);
        let plain = settings(&start("claude", false)).unwrap();
        assert!(!plain.contains("editorMode") && plain.contains("hook claude"));
        assert_ne!(start("claude", true).session, claude.session);

        assert_eq!(
            settings(&start("omp", true)).unwrap(),
            "tui:\n  vimMode: true\n"
        );
        assert_eq!(settings(&start("omp", false)), None);
        assert!(start("codex", true).argv[4].starts_with("codex -c tui.vim_mode_default=true;"));
        assert!(start("codex", false).argv[4].starts_with("codex;"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn the_path_is_the_one_of_a_login_shell() {
        // Whatever the profile prints is not taken for it.
        assert!(!path("/bin/sh").await.is_empty());
        assert!(
            !path("/bin/bash")
                .await
                .to_string_lossy()
                .contains("mphant-path")
        );
    }
}
