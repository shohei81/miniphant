//! Which coding agent runs in a terminal, how each is started, and with what.

use std::path::Path;

use anyhow::{Context, Result};
use mphant_protocol::{SetUpStep, Why};
use serde_json::{Value, json};
use tokio::process::Command;

use crate::refusal::Refused;
use crate::store;

mod offers;
mod said;
mod uses;

pub(crate) use offers::{Choice, LIMIT, Offers, switches};
#[cfg(test)]
pub(crate) use said::Models;
pub(crate) use said::{Asked, Env};
pub(crate) use uses::{Listed, Uses, is_level, tagged_window, with_effort};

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
    known("pi", "pi", "pi"),
    known("opencode", "opencode", "opencode"),
    known("grok", "Grok Build", "grok"),
    known("agy", "Antigravity", "agy"),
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

/// The model and effort the agent `running` was started with, as far as its
/// command line says, and whether the hub had it start in its Vim mode.
pub(crate) fn given(running: Running) -> (Uses, bool) {
    let args = system::args(running.pid).unwrap_or_default();
    (uses::given(running.agent.name, &args), in_vim(&args))
}

/// The setting, and the files with it, that have a harness start in its Vim mode.
const CODEX_VIM: &str = "tui.vim_mode_default=true";
const CLAUDE_VIM: &str = "claude-vim.json";
const OMP_VIM: &str = "omp-vim.yml";
const AGY_VIM: &str = "agy-vim.json";

fn in_vim(args: &[String]) -> bool {
    let all = [CODEX_VIM, CLAUDE_VIM, OMP_VIM, AGY_VIM];
    args.iter().any(|arg| all.contains(&base(arg)))
}

/// Whether the process `pid` still is an agent, and did not end or become
/// another program.
pub(crate) fn is_agent(pid: u32) -> bool {
    system::args(pid).is_some_and(|args| agent(&args).is_some())
}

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
        let group = group.get_or_insert_with(|| system::group(leader));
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
        return interactive(agent, &args[1..]).then_some(agent);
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
        ("/@earendil-works/pi-coding-agent/", "pi"),
    ];
    let agent = by_program(name).or_else(|| {
        let (_, name) = package.iter().find(|(part, _)| path.contains(part))?;
        named(name)
    })?;
    interactive(agent, &args[script + 1..]).then_some(agent)
}

/// Whether `agent` with these arguments talks in its terminal, and does not
/// just print an answer or manage its settings.
fn interactive(agent: &Known, args: &[String]) -> bool {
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
    // Words with which the others may be given a prompt.
    let own: &[&str] = match agent.name {
        "agy" => &[
            "--prompt",
            "--hub",
            "agent",
            "agents",
            "changelog",
            "conversations",
            "help",
            "mic-serve",
            "remote-control",
            "server",
            "usage",
        ],
        _ => &[],
    };
    let mut after_flag = false;
    for arg in args {
        let flag = arg.starts_with('-');
        let is = |words: &[&str]| words.contains(&arg.as_str());
        if is(PRINTS) || (flag || !after_flag) && is(own) || !flag && !after_flag && is(COMMANDS) {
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
    /// The id of the conversation the harness was told to begin, or to go on
    /// with.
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
    matches!(agent, "claude" | "omp" | "pi")
}

/// The extension that has omp tell what it writes: the text of each message
/// as it comes, a few times a second, to one `mph hook omp` that runs as long
/// as omp does. The prompt too: of a conversation's first turn omp writes
/// nothing down before it has an answer. omp loads it once more for every
/// subagent, whose words are not said to the user. Whatever goes wrong there is
/// nothing to omp. pi takes the same one, with [`PI_SESSION`] in it.
const WRITES: &str = r#"import { spawn } from "node:child_process";
const CLI = __CLI__;
const HARNESS = "__HARNESS__";
const BEGAN = Date.now().toString(36);
const PAUSE = 80;
let loads = 0;
const isSubagent = (context) => context?.agent?.kind === "sub";
export default function (pi) {
  const load = loads++;
  let child, message = 0, index = 0, text = "", timer;
  const tell = (what) => {
    try {
      if (!child) {
        child = spawn(CLI, ["hook", HARNESS], { stdio: ["pipe", "ignore", "ignore"] });
        child.on("error", () => {});
        child.stdin.on("error", () => {});
        child.unref();
      }
      child.stdin.write(JSON.stringify(what) + "\n");
    } catch {}
  };
  const send = (end, prompt) => {
    clearTimeout(timer);
    timer = undefined;
    if (!text && !(end && index)) return;
    const name = `${process.pid}-${BEGAN}-${load}-${message}`;
    tell({ message: name, index, text, end: !!end, prompt: !!prompt });
    index += 1;
    text = "";
  };
  const next = (prompt) => {
    send(true, prompt);
    message += 1;
    index = 0;
  };
  pi.on("message_update", (event, context) => {
    if (isSubagent(context)) return;
    const says = event.assistantMessageEvent;
    if (says?.type === "text_start" && index + text.length > 0) next();
    if (says?.type !== "text_delta" || !says.delta) return;
    text += says.delta;
    timer ??= setTimeout(send, PAUSE);
  });
  pi.on("message_end", (event, context) => {
    if (isSubagent(context)) return;
    const { role, content } = event.message ?? {};
    if (role === "user") {
      const parts = Array.isArray(content) ? content : [{ type: "text", text: content }];
      text = parts.filter((part) => part.type === "text").map((part) => part.text).join("\n");
    }
    next(role === "user");
  });
  pi.on("session_shutdown", () => {
    send();
    child?.stdin.end();
    child = undefined;
  });
__SESSION__}
"#;

/// pi tells which conversation it shows, at the start and after `/new`,
/// `/resume` and `/fork`, each of which loads its extensions anew.
const PI_SESSION: &str = r#"  pi.on("session_start", (_, ctx) => tell({ session: ctx.sessionManager.getSessionId() }));
"#;

/// Writes the extension with which `harness` tells what it writes to `cli`,
/// and returns where it is.
fn writes(harness: &str, dir: &Path, cli: &Path) -> Result<String> {
    let session = if harness == "pi" { PI_SESSION } else { "" };
    let text = WRITES
        .replace("__CLI__", &json!(cli.to_string_lossy()).to_string())
        .replace("__HARNESS__", harness)
        .replace("__SESSION__", session);
    let path = dir.join(format!("{harness}-writes.js"));
    store::write_private(&path, text.as_bytes())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Runs `agent` in the user's login shell, so that it has their `PATH` and
/// environment, and leaves such a shell behind when it ends. With `vim`, it
/// starts in its Vim mode if it has one that can be asked for this once; the
/// model and effort of `choice` count this once too. With `resume` it goes on
/// with the conversation of that id. What the harness is told is in files in
/// `dir` and in the environment, so that no shell has to quote it. `cli` is the
/// `mph` its hook runs.
pub(crate) fn start(
    agent: &Known,
    vim: bool,
    choice: &Choice,
    resume: Option<&str>,
    shell: &str,
    dir: &Path,
    cli: &Path,
) -> Result<Start> {
    let mut env = vec![("SHELL".to_owned(), shell.to_owned())];
    let mut command = agent.program.to_owned();
    let mut session = resume.map(str::to_owned);
    let mut give = |command: &mut String, flag: &str, name: &str, value: String| {
        command.push_str(&format!(" {flag} \"${name}\""));
        env.push((name.to_owned(), value));
    };
    const SETTINGS: &str = "MPHANT_START_SETTINGS";
    const SESSION: &str = "MPHANT_START_SESSION";
    const MODEL: &str = "MPHANT_START_MODEL";
    const EFFORT: &str = "MPHANT_START_EFFORT";
    const EXTENSION: &str = "MPHANT_START_EXTENSION";
    if let Some(id) = resume {
        let how = match agent.name {
            "codex" => "resume",
            "opencode" | "pi" => "--session",
            _ => "--resume",
        };
        give(&mut command, how, SESSION, id.to_owned());
    }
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
            let path = dir.join(if vim { CLAUDE_VIM } else { "claude.json" });
            store::write_private(&path, settings.to_string().as_bytes())?;
            give(
                &mut command,
                "--settings",
                SETTINGS,
                path.to_string_lossy().into_owned(),
            );
        }
        "omp" => {
            if vim {
                let path = dir.join(OMP_VIM);
                store::write_private(&path, b"tui:\n  vimMode: true\n")?;
                give(
                    &mut command,
                    "--config",
                    SETTINGS,
                    path.to_string_lossy().into_owned(),
                );
            }
            give(&mut command, "-e", EXTENSION, writes("omp", dir, cli)?);
        }
        "pi" => give(&mut command, "-e", EXTENSION, writes("pi", dir, cli)?),
        "codex" if vim => command.push_str(&format!(" -c {CODEX_VIM}")),
        "agy" => {
            // These count over the user's own, and are never saved. A server
            // that several share would have the conversation instead of the
            // process in the terminal, by which it is found.
            let mut settings = json!({ "sharedServer": "off" });
            if vim {
                settings["editorMode"] = "vim".into();
                settings["vimInsertFirst"] = true.into();
            }
            let path = dir.join(if vim { AGY_VIM } else { "agy.json" });
            store::write_private(&path, settings.to_string().as_bytes())?;
            give(
                &mut command,
                "--settings",
                SETTINGS,
                path.to_string_lossy().into_owned(),
            );
        }
        // Grok's Vim mode is in its own settings only, and the others have
        // none that is known.
        _ => {}
    }
    if session.is_none() && matches!(agent.name, "claude" | "omp" | "pi") {
        let id = uuid()?;
        give(&mut command, "--session-id", SESSION, id.clone());
        session = Some(id);
    }
    if let Some(model) = &choice.model {
        let flag = match agent.name {
            "claude" | "omp" | "pi" | "agy" => Some("--model"),
            "codex" | "grok" => Some("-m"),
            // Its flag would make it the model of every later start.
            _ => None,
        };
        if let Some(flag) = flag {
            give(&mut command, flag, MODEL, model.clone());
        }
    }
    if let Some(effort) = &choice.effort {
        let given = match agent.name {
            "claude" | "agy" => Some(("--effort", effort.clone())),
            "omp" | "pi" => Some(("--thinking", effort.clone())),
            "codex" => Some(("-c", format!("model_reasoning_effort={effort}"))),
            // Grok's flag writes it into the user's settings.
            _ => None,
        };
        if let Some((flag, value)) = given {
            give(&mut command, flag, EFFORT, value);
        }
    }
    if let Some((name, settings)) = settings(agent, choice)? {
        // In front of the command, as the user's profile may set it too.
        command = format!("{name}=\"${SETTINGS}\" {command}");
        env.push((SETTINGS.to_owned(), settings));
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

/// The settings that carry a choice to a harness without flags for it, and
/// the variable it reads them from: the user's own with the choice added.
fn settings(agent: &Known, choice: &Choice) -> Result<Option<(&'static str, String)>> {
    let mut made = json!({});
    match agent.name {
        "opencode" => {
            let Some(model) = &choice.model else {
                return Ok(None);
            };
            made["model"] = json!(model);
            // A model of an agent's own would count over the other.
            for name in ["build", "plan"] {
                made["agent"][name]["model"] = json!(model);
                if let Some(effort) = &choice.effort {
                    made["agent"][name]["variant"] = json!(effort);
                }
            }
            // What was used last with the model counts over both, unless there
            // is no such thing.
            if let Some(used) = &choice.used
                && let Some((provider, id)) = model.split_once('/')
            {
                made["provider"][provider]["models"][id]["variants"][used]["disabled"] =
                    json!(true);
            }
        }
        "grok" => {
            let Some(effort) = &choice.effort else {
                return Ok(None);
            };
            made["models"]["default_reasoning_effort"] = json!(effort);
            if let Some(model) = &choice.model {
                made["models"]["default"] = json!(model);
            }
        }
        _ => return Ok(None),
    }
    let name = offers::settings_variable(agent.name).expect("both have one");
    let settings = match &choice.settings {
        None => made,
        Some(own) => {
            let mut own: Value = serde_json::from_str(own)
                .ok()
                .filter(Value::is_object)
                .with_context(|| {
                    let said =
                        format!("`{name}` is set and no JSON, so no choice can be added to it.");
                    let variable = name.to_owned();
                    Refused(Why::BadSettings { variable }, said)
                })?;
            merge(&mut own, made);
            own
        }
    };
    Ok(Some((name, settings.to_string())))
}

/// Puts what `over` says into `into`, and leaves the rest of it.
fn merge(into: &mut Value, over: Value) {
    match (into, over) {
        (Value::Object(into), Value::Object(over)) => {
            for (key, value) in over {
                merge(into.entry(key).or_insert(Value::Null), value);
            }
        }
        (into, over) => *into = over,
    }
}

/// What installs a harness, or signs the user in to it: its maker's own
/// command, for `sh`. With a code to type elsewhere where it has that, as the
/// user may sit at another machine.
fn set_up_command(agent: &Known, step: SetUpStep) -> Option<&'static str> {
    Some(match (step, agent.name) {
        // The script is there as a whole before any of it runs, and it can
        // ask something.
        (SetUpStep::Install, "claude") => {
            r#"s=$(curl -fsSL https://claude.ai/install.sh) && bash -c "$s""#
        }
        (SetUpStep::Install, "codex") => {
            r#"s=$(curl -fsSL https://chatgpt.com/codex/install.sh) && sh -c "$s""#
        }
        (SetUpStep::Install, "omp") => r#"s=$(curl -fsSL https://omp.sh/install) && sh -c "$s""#,
        (SetUpStep::Install, "pi") => r#"s=$(curl -fsSL https://pi.dev/install.sh) && sh -c "$s""#,
        // The first version, whose models can be chosen, where it is to be
        // had; the script gets the second.
        (SetUpStep::Install, "opencode") => {
            r#"if command -v npm >/dev/null; then npm install -g opencode-ai@1
elif command -v brew >/dev/null; then brew install anomalyco/tap/opencode
else s=$(curl -fsSL https://opencode.ai/v2/install) && bash -c "$s"
fi"#
        }
        (SetUpStep::Install, "grok") => {
            r#"s=$(curl -fsSL https://x.ai/cli/install.sh) && bash -c "$s""#
        }
        (SetUpStep::Install, "agy") => {
            r#"s=$(curl -fsSL https://antigravity.google/cli/install.sh) && bash -c "$s""#
        }
        (SetUpStep::SignIn, "claude") => "claude auth login",
        (SetUpStep::SignIn, "codex") => "codex login --device-auth",
        (SetUpStep::SignIn, "omp") => "omp login",
        // It signs in to a provider, and names those it knows when it is given
        // none of them.
        (SetUpStep::SignIn, "pi") => {
            r#"pi auth login '?' 2>&1 | grep '^Providers: '
printf '\nWhich one? ' && read -r provider && pi auth login --no-browser "$provider""#
        }
        (SetUpStep::SignIn, "opencode") => "opencode auth login",
        (SetUpStep::SignIn, "grok") => "grok login --device-auth",
        (SetUpStep::SignIn, "agy") => "agy login --no-browser",
        _ => return None,
    })
}

/// Runs what [`set_up_command`] says in the user's login shell, and ends with
/// it; when it went wrong, only after the user has read why.
pub(crate) fn set_up(agent: &Known, step: SetUpStep, shell: &str) -> Result<Start> {
    let command = set_up_command(agent, step).with_context(|| {
        let what = match step {
            SetUpStep::Install => "install",
            SetUpStep::SignIn => "sign in to",
        };
        let said = format!("Miniphant does not know how to {what} {}", agent.title);
        let agent = agent.title.to_owned();
        Refused(Why::SetUpByHand { agent }, said)
    })?;
    let script = format!(
        "{command}\n[ $? = 0 ] || {{ printf '\\n%s\\n' 'Enter closes this, then try again.'; read -r _; }}\n"
    );
    let runs = if plain(shell) { shell } else { "/bin/sh" };
    let argv = [runs, "-l", "-i", "-c", "exec /bin/sh -c \"$MPHANT_SET_UP\""];
    Ok(Start {
        argv: argv.map(str::to_owned).to_vec(),
        env: vec![
            ("SHELL".to_owned(), shell.to_owned()),
            ("MPHANT_SET_UP".to_owned(), script),
        ],
        session: None,
    })
}

/// Has `command` run in a session of its own: an interactive shell would else
/// take the terminal of a hub that was started from one, and a program could
/// ask something there. It leads a process group, too.
pub(crate) fn isolate(command: &mut Command) {
    // SAFETY: `setsid` is safe between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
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

/// Whether the shell `pid` still runs what [`start`] gave it, and has not
/// become the one that is left behind. While it becomes that one, nothing can
/// be read of it.
pub(crate) fn starts(pid: u32) -> bool {
    system::args(pid).is_none_or(|args| args.iter().any(|arg| arg == "-c"))
}

pub(crate) use system::{
    args, boot, born, folder, foreground, memory, open_files, parent, process, program, started,
    variable,
};

/// What the system knows of a process.
#[cfg(target_os = "macos")]
mod system {
    use std::cell::RefCell;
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

    impl Process {
        pub(crate) fn age(&self) -> Duration {
            self.started.elapsed().unwrap_or_default()
        }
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

    fn about(pid: u32) -> Option<libc::proc_bsdinfo> {
        info(pid, libc::PROC_PIDTBSDINFO)
    }

    fn start(info: &libc::proc_bsdinfo) -> SystemTime {
        UNIX_EPOCH
            + Duration::from_secs(info.pbi_start_tvsec)
            + Duration::from_micros(info.pbi_start_tvusec)
    }

    /// [`Process::started`] alone: the name of its terminal takes the system
    /// hundreds of times as long to find.
    pub(crate) fn started(pid: u32) -> Option<SystemTime> {
        about(pid).map(|info| start(&info))
    }

    /// [`Process::parent`] alone.
    pub(crate) fn parent(pid: u32) -> Option<u32> {
        about(pid).map(|info| info.pbi_ppid)
    }

    /// What tells the process from every other one that had its number since the
    /// system started. None once it has ended.
    pub(crate) fn born(pid: u32) -> Option<u64> {
        let info = about(pid)?;
        Some(info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec)
    }

    /// Another one each time the system starts.
    pub(crate) fn boot() -> String {
        let mut id = [0_u8; 64];
        let mut size = id.len();
        // SAFETY: the buffer is as large as said, and `size` then says how much
        // of it was filled.
        let failed = unsafe {
            libc::sysctlbyname(
                c"kern.bootsessionuuid".as_ptr(),
                id.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        let id = if failed == 0 { &id[..size] } else { &[] };
        let id = id.split(|&byte| byte == 0).next().unwrap_or_default();
        String::from_utf8_lossy(id).into_owned()
    }

    pub(crate) fn process(pid: u32) -> Option<Process> {
        let info = about(pid)?;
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
            started: start(&info),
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

    /// The name of the file it runs. What it calls itself may be anything.
    pub(crate) fn program(pid: u32) -> Option<String> {
        let mut path = vec![0; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = path.len() as u32;
        // SAFETY: the buffer is as large as said.
        let read = unsafe { libc::proc_pidpath(pid as c_int, path.as_mut_ptr().cast(), size) };
        path.truncate(usize::try_from(read).unwrap_or(0));
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(&path));
        Some(path.file_name()?.to_string_lossy().into_owned())
    }

    /// The memory it has, in bytes.
    pub(crate) fn memory(pid: u32) -> Option<u64> {
        let info: libc::proc_taskinfo = info(pid, libc::PROC_PIDTASKINFO)?;
        Some(info.pti_resident_size)
    }

    /// The files it has open.
    pub(crate) fn open_files(pid: u32) -> Vec<PathBuf> {
        /// `PROC_PIDFDVNODEPATHINFO` of `<sys/proc_info.h>`, and what it fills.
        const PATH: c_int = 2;
        #[repr(C)]
        struct Open {
            /// `proc_fileinfo`
            about: [u64; 3],
            file: libc::vnode_info_path,
        }
        const EACH: usize = size_of::<libc::proc_fdinfo>();
        let pid = pid as c_int;
        // SAFETY: without a buffer it only says how large one has to be.
        let size =
            unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        let mut list: Vec<libc::proc_fdinfo> =
            Vec::with_capacity(usize::try_from(size).unwrap_or(0) / EACH);
        // SAFETY: the buffer is as large as said, and as much of it is used as
        // the system says it filled.
        unsafe {
            let size = (list.capacity() * EACH) as c_int;
            let into = list.as_mut_ptr().cast();
            let filled = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, into, size);
            let count = usize::try_from(filled).unwrap_or(0) / EACH;
            list.set_len(count.min(list.capacity()));
        }
        let files = list
            .iter()
            .filter(|open| open.proc_fdtype == libc::PROX_FDTYPE_VNODE as u32);
        files
            .filter_map(|open| {
                let mut file = MaybeUninit::<Open>::uninit();
                let size = size_of::<Open>() as c_int;
                // SAFETY: the buffer is as large as said, and only read when
                // the system filled all of it with plain integers and a path
                // that ends in NUL.
                let path = unsafe {
                    let into = file.as_mut_ptr().cast();
                    let read = libc::proc_pidfdinfo(pid, open.proc_fd, PATH, into, size);
                    (read == size).then(|| {
                        let file = file.assume_init_ref();
                        let path = file.file.vip_path.as_flattened();
                        CStr::from_ptr(path.as_ptr()).to_bytes().to_vec()
                    })?
                };
                let path = std::ffi::OsStr::from_bytes(&path);
                (!path.is_empty()).then(|| PathBuf::from(path))
            })
            .collect()
    }

    /// Who leads the group in the foreground of its terminal.
    pub(crate) fn foreground(pid: u32) -> Option<u32> {
        let info = about(pid)?;
        (info.e_tpgid != 0 && info.e_tpgid != u32::MAX).then_some(info.e_tpgid)
    }

    /// The processes in the group that `leader` leads, each with its parent.
    pub(super) fn group(leader: u32) -> Vec<(u32, u32)> {
        let mut pids = [0 as libc::pid_t; 256];
        let size = size_of_val(&pids) as c_int;
        // SAFETY: the buffer is as large as said.
        let count = unsafe {
            libc::proc_listpgrppids(leader as libc::pid_t, pids.as_mut_ptr().cast(), size)
        };
        let count = usize::try_from(count).unwrap_or(0).min(pids.len());
        let pids = pids[..count].iter().map(|&pid| pid as u32);
        pids.filter_map(|pid| Some((pid, about(pid)?.pbi_ppid)))
            .collect()
    }

    /// Its arguments, the program's name first.
    pub(crate) fn args(pid: u32) -> Option<Vec<String>> {
        words(pid, |words, args| {
            Some(words.take(args).map(text).collect())
        })
    }

    /// What the variable `name` was when it started. The system's own programs
    /// do not tell.
    pub(crate) fn variable(pid: u32, name: &str) -> Option<String> {
        words(pid, |words, args| {
            let mut variables = words.skip(args).take_while(|word| !word.is_empty());
            variables.find_map(|word| {
                let value = word.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
                Some(text(value))
            })
        })
    }

    type Words<'a> = std::slice::Split<'a, u8, fn(&u8) -> bool>;

    fn text(word: &[u8]) -> String {
        String::from_utf8_lossy(word).into_owned()
    }

    /// What `read` makes of the arguments, with the variables behind them, and
    /// of how many of the words are arguments.
    fn words<T>(pid: u32, read: impl FnOnce(Words, usize) -> Option<T>) -> Option<T> {
        thread_local! {
            /// As much as a command line and its environment may take. Into
            /// less the system writes the end of them, and calls that a
            /// success. Memory is taken only for what was ever written.
            static BUFFER: RefCell<Box<[u8]>> = RefCell::new(vec![0; 1 << 20].into());
        }
        BUFFER.with_borrow_mut(|buffer| {
            let (words, count) = words_in(pid, buffer)?;
            read(words, count)
        })
    }

    fn words_in(pid: u32, buffer: &mut [u8]) -> Option<(Words<'_>, usize)> {
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as c_int];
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
        // The number of arguments, the program's path, padding, the arguments
        // and the variables, each ending in NUL.
        let (count, rest) = buffer[..size].split_first_chunk::<4>()?;
        let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
        let path = rest.iter().position(|&b| b == 0)?;
        let start = path + rest[path..].iter().position(|&b| b != 0)?;
        Some((rest[start..].split(|&b| b == 0), count))
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{LazyLock, OnceLock};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct Process {
        pub parent: u32,
        /// Always the same for one process, but up to a second early: the
        /// system tells in whole seconds when it was started itself.
        pub started: SystemTime,
        /// From when the system started, to the tick.
        after: Duration,
        /// Its terminal, e.g. `pts-3`.
        pub tty: Option<String>,
    }

    impl Process {
        pub(crate) fn age(&self) -> Duration {
            let mut up = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: only writes the time where it is told to.
            unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut up) };
            Duration::new(up.tv_sec as u64, up.tv_nsec as u32).saturating_sub(self.after)
        }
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

    /// How long after the system the process of this `stat` started.
    fn after(stat: &[String]) -> Option<Duration> {
        let ticks: u64 = stat.get(19)?.parse().ok()?;
        // SAFETY: only asks for a number.
        let rate = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        Some(Duration::from_millis(ticks * 1000 / rate))
    }

    fn start(after: Duration) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(booted()) + after
    }

    /// [`Process::started`] alone.
    pub(crate) fn started(pid: u32) -> Option<SystemTime> {
        after(&stat(pid)?).map(start)
    }

    /// [`Process::parent`] alone.
    pub(crate) fn parent(pid: u32) -> Option<u32> {
        stat(pid)?.get(1)?.parse().ok()
    }

    /// What tells the process from every other one that had its number since the
    /// system started. None once it has ended, also while nobody has heard of it.
    pub(crate) fn born(pid: u32) -> Option<u64> {
        let stat = stat(pid)?;
        let ended = matches!(stat.first().map(String::as_str), Some("Z" | "X"));
        stat.get(19)?.parse().ok().filter(|_| !ended)
    }

    /// Another one each time the system starts.
    pub(crate) fn boot() -> String {
        let id = fs::read_to_string("/proc/sys/kernel/random/boot_id");
        id.unwrap_or_default().trim().to_owned()
    }

    pub(crate) fn process(pid: u32) -> Option<Process> {
        let stat = stat(pid)?;
        let after = after(&stat)?;
        let tty = fs::read_link(format!("/proc/{pid}/fd/0")).ok();
        let tty = tty
            .as_deref()
            .and_then(|path| path.to_str()?.strip_prefix("/dev/"));
        Some(Process {
            parent: stat.get(1)?.parse().ok()?,
            started: start(after),
            after,
            tty: tty
                .filter(|tty| tty.starts_with("pts/") || tty.starts_with("tty"))
                .map(|tty| tty.replace('/', "-")),
        })
    }

    /// The folder it works in.
    pub(crate) fn folder(pid: u32) -> Option<PathBuf> {
        fs::read_link(format!("/proc/{pid}/cwd")).ok()
    }

    /// The name of the file it runs. What it calls itself may be anything.
    pub(crate) fn program(pid: u32) -> Option<String> {
        let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let name = path.file_name()?.to_string_lossy();
        // After an update of what still runs.
        let name = name.strip_suffix(" (deleted)").unwrap_or(&name);
        Some(name.to_owned())
    }

    /// The memory it has, in bytes.
    pub(crate) fn memory(pid: u32) -> Option<u64> {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let line = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?;
        let kilobytes: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
        Some(kilobytes * 1024)
    }

    /// The files it has open.
    pub(crate) fn open_files(pid: u32) -> Vec<PathBuf> {
        let open = fs::read_dir(format!("/proc/{pid}/fd"));
        let open = open.into_iter().flatten().flatten();
        open.filter_map(|open| fs::read_link(open.path()).ok())
            .collect()
    }

    /// Who leads the group in the foreground of its terminal.
    pub(crate) fn foreground(pid: u32) -> Option<u32> {
        stat(pid)?.get(5)?.parse().ok()
    }

    /// The processes in the group that `leader` leads, each with its parent,
    /// as far down as an agent is looked for.
    pub(super) fn group(leader: u32) -> Vec<(u32, u32)> {
        // Not every kernel is built to tell the children of a process.
        static TELLS: LazyLock<bool> =
            LazyLock::new(|| fs::exists("/proc/thread-self/children").unwrap_or(false));
        if *TELLS {
            below(leader)
        } else {
            among_all(leader)
        }
    }

    /// [`group`], from one process to its children.
    pub(super) fn below(leader: u32) -> Vec<(u32, u32)> {
        let mut found: Vec<_> = member(leader, leader).into_iter().collect();
        let mut level = 0..found.len();
        for _ in 1..super::DEPTH {
            for at in level.clone() {
                for pid in children(found[at].0) {
                    if found.iter().all(|&(known, _)| known != pid) {
                        found.extend(member(pid, leader));
                    }
                }
            }
            level = level.end..found.len();
        }
        found
    }

    /// [`group`], from every process there is.
    pub(super) fn among_all(leader: u32) -> Vec<(u32, u32)> {
        numbers("/proc")
            .filter_map(|pid| member(pid, leader))
            .collect()
    }

    /// `pid` and its parent, if it is in the group that `leader` leads.
    fn member(pid: u32, leader: u32) -> Option<(u32, u32)> {
        let stat = stat(pid)?;
        let group: u32 = stat.get(2)?.parse().ok()?;
        (group == leader).then_some((pid, stat.get(1)?.parse().ok()?))
    }

    /// The processes that any thread of `pid` started.
    pub(super) fn children(pid: u32) -> Vec<u32> {
        let tasks = format!("/proc/{pid}/task");
        let mut children = Vec::new();
        for task in numbers(&tasks) {
            let of = fs::read_to_string(format!("{tasks}/{task}/children")).unwrap_or_default();
            children.extend(
                of.split_whitespace()
                    .filter_map(|pid| pid.parse::<u32>().ok()),
            );
        }
        children
    }

    /// What in the folder `path` has a number for its name.
    fn numbers(path: &str) -> impl Iterator<Item = u32> + use<> {
        let entries = fs::read_dir(path).into_iter().flatten().flatten();
        entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok())
    }

    /// What the variable `name` was when it started.
    pub(crate) fn variable(pid: u32, name: &str) -> Option<String> {
        let all = fs::read(format!("/proc/{pid}/environ")).ok()?;
        all.split(|&b| b == 0).find_map(|one| {
            let value = one.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
            Some(String::from_utf8_lossy(value).into_owned())
        })
    }

    /// Its arguments, the program's name first.
    pub(crate) fn args(pid: u32) -> Option<Vec<String>> {
        let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        // For a moment the system has none of a program that only begins.
        if line.is_empty() {
            return None;
        }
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
    use std::time::Duration;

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
            ("/bin/sh /home/me/.local/bin/pi --model a/b", "pi"),
            (
                "node /x/@earendil-works/pi-coding-agent/dist/bundle/cli.js",
                "pi",
            ),
            // It writes over its own command line.
            ("pi  ", "pi"),
            ("cursor-agent", "cursor"),
            ("agy --resume 1 --settings /x/server.json", "agy"),
            ("codex usage", "codex"),
        ] {
            assert_eq!(runs(line), Some(name), "{line}");
        }
        for line in [
            "claude -p hello",
            "codex exec fix",
            "omp --version",
            "node /x/node_modules/.bin/pi --list-models",
            "opencode serve",
            "agy --prompt hello",
            "agy conversations list",
            "agy usage",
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
        std::fs::write(&script, "sleep 600\nexit\n").unwrap();
        // A shell that runs the wrapper of an agent as its child.
        let line = format!("/bin/sh {} --resume; exit", script.display());
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &line])
            .current_dir(&dir)
            .process_group(0)
            .spawn()
            .unwrap();
        let found = (0..3000).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            running(child.id())
        });
        let found = found.expect("the agent is found");
        assert_eq!(found.agent.name, "claude");
        assert_ne!(found.pid, child.id());
        assert_eq!(folder(found.pid).as_deref(), Some(dir.as_path()));
        let process = process(found.pid).unwrap();
        assert_eq!(process.parent, child.id());
        assert!(process.started.elapsed().unwrap() < Duration::from_secs(60));
        assert!((1..60_000).contains(&process.age().as_millis()));
        assert_eq!(started(found.pid), Some(process.started));
        // SAFETY: only sends a signal to the group made above.
        unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
        child.wait().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_command_line_is_read_whole_whatever_was_read_before() {
        let long = "x".repeat(100_000);
        // It waits for its input, and never gets to the files.
        let lines = [vec!["/bin/cat", "-", &long], vec!["/bin/cat", "-", "", "y"]];
        let mut children = lines.each_ref().map(|line| {
            std::process::Command::new(line[0])
                .args(&line[1..])
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        });
        // One that only just started may not have its command line yet.
        let started = (0..3000).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let mut all = children.iter().zip(&lines);
            all.all(|(child, line)| system::args(child.id()).is_some_and(|args| args == *line))
        });
        assert!(started);
        for at in [1, 0, 1, 0] {
            let args = system::args(children[at].id()).unwrap();
            assert!(args == lines[at], "{at}: {} arguments", args.len());
        }
        for child in &mut children {
            child.kill().unwrap();
            child.wait().unwrap();
            assert_eq!(system::args(child.id()), None);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_group_is_found_by_its_children_as_among_all_processes() {
        use std::os::unix::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("mphd-groups-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("nest");
        // As deep as an agent is looked for, and beside it a process in a group
        // of its own.
        let nest = "if [ $1 = 1 ]; then setsid sleep 30 & fi
[ $1 = DEPTH ] && exec sleep 30
/bin/sh $0 $(($1 + 1))
exit
";
        std::fs::write(&script, nest.replace("DEPTH", &DEPTH.to_string())).unwrap();
        let mut leader = std::process::Command::new("/bin/sh")
            .arg(&script)
            .arg("1")
            .process_group(0)
            .spawn()
            .unwrap();
        let sorted = |mut group: Vec<(u32, u32)>| {
            group.sort_unstable();
            group
        };
        let group = (0..3000).find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let group = sorted(system::among_all(leader.id()));
            (group.len() == DEPTH && system::children(leader.id()).len() == 2).then_some(group)
        });
        let group = group.expect("all of them start");
        assert_eq!(sorted(system::below(leader.id())), group);
        assert_eq!(sorted(system::group(leader.id())), group);
        assert!(group.contains(&(leader.id(), std::process::id())));
        // It was started from a thread that is not the first.
        assert!(system::children(std::process::id()).contains(&leader.id()));
        let own = system::children(leader.id()).into_iter();
        for pid in own.filter(|pid| group.iter().all(|(member, _)| member != pid)) {
            // SAFETY: only sends a signal to a process started above.
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
        // SAFETY: only sends a signal to the group made above.
        unsafe { libc::killpg(leader.id() as i32, libc::SIGKILL) };
        leader.wait().unwrap();
        assert_eq!(system::below(leader.id()), []);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn vim_mode_is_asked_for_this_once_and_values_go_by_the_environment() {
        let dir = std::env::temp_dir().join(format!("mphd-starts-{}", std::process::id()));
        let cli = Path::new("/Applications/It's here/mph");
        let start = |name: &str, vim| {
            start(
                named(name).unwrap(),
                vim,
                &Choice::default(),
                None,
                "/bin/zsh",
                &dir,
                cli,
            )
            .unwrap()
        };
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
        // Its conversation is found by its process, whatever the user set.
        assert_eq!(
            settings(&start("agy", false)).unwrap(),
            r#"{"sharedServer":"off"}"#
        );
        let agy: Value = serde_json::from_str(&settings(&start("agy", true)).unwrap()).unwrap();
        assert_eq!(
            agy,
            json!({ "sharedServer": "off", "editorMode": "vim", "vimInsertFirst": true })
        );
        assert!(start("codex", true).argv[4].starts_with("codex -c tui.vim_mode_default=true;"));
        assert!(start("codex", false).argv[4].starts_with("codex;"));
        // Any hub sees at the process how it was started.
        let runs = |start: Start| {
            let mut line = start.argv[4].replace(';', " ");
            for (name, value) in &start.env {
                line = line.replace(&format!("\"${name}\""), value);
            }
            let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            in_vim(&args)
        };
        for name in ["claude", "codex", "omp", "agy"] {
            assert!(
                runs(start(name, true)) && !runs(start(name, false)),
                "{name}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_harness_goes_on_with_a_conversation_in_its_own_way() {
        let dir = std::env::temp_dir().join(format!("mphd-resumes-{}", std::process::id()));
        for (name, model, command) in [
            (
                "claude",
                Some("opus"),
                "claude --resume \"$MPHANT_START_SESSION\" --settings \"$MPHANT_START_SETTINGS\" --model \"$MPHANT_START_MODEL\";",
            ),
            (
                "codex",
                Some("gpt"),
                "codex resume \"$MPHANT_START_SESSION\" -c tui.vim_mode_default=true -m \"$MPHANT_START_MODEL\";",
            ),
            (
                "omp",
                None,
                "omp --resume \"$MPHANT_START_SESSION\" --config \"$MPHANT_START_SETTINGS\" -e \"$MPHANT_START_EXTENSION\";",
            ),
            (
                "pi",
                Some("a/b"),
                "pi --session \"$MPHANT_START_SESSION\" -e \"$MPHANT_START_EXTENSION\" --model \"$MPHANT_START_MODEL\";",
            ),
            (
                "opencode",
                None,
                "opencode --session \"$MPHANT_START_SESSION\";",
            ),
            (
                "grok",
                Some("grok-5"),
                "grok --resume \"$MPHANT_START_SESSION\" -m \"$MPHANT_START_MODEL\";",
            ),
            (
                "agy",
                Some("gemini"),
                "agy --resume \"$MPHANT_START_SESSION\" --settings \"$MPHANT_START_SETTINGS\" --model \"$MPHANT_START_MODEL\";",
            ),
        ] {
            let choice = Choice {
                model: model.map(str::to_owned),
                ..Choice::default()
            };
            let agent = named(name).unwrap();
            let cli = Path::new("/mph");
            let start = start(agent, true, &choice, Some("a-1"), "/bin/zsh", &dir, cli).unwrap();
            let given = &start.argv[4];
            assert!(given.starts_with(command), "{given}");
            assert!(!given.contains("--session-id"), "{given}");
            assert_eq!(start.session.as_deref(), Some("a-1"));
            let id = ("MPHANT_START_SESSION".to_owned(), "a-1".to_owned());
            assert!(start.env.contains(&id));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_choice_goes_to_each_harness_the_way_it_keeps_for_this_once() {
        let dir = std::env::temp_dir().join(format!("mphd-choices-{}", std::process::id()));
        let chosen = |name: &str, choice: &Choice| {
            let agent = named(name).unwrap();
            let cli = Path::new("/mph");
            start(agent, false, choice, None, "/bin/zsh", &dir, cli)
        };
        let choice = Choice {
            model: Some("a/b c".into()),
            effort: Some("high".into()),
            ..Choice::default()
        };
        for (name, flags, effort) in [
            (
                "claude",
                " --model \"$MPHANT_START_MODEL\" --effort \"$MPHANT_START_EFFORT\";",
                "high",
            ),
            (
                "omp",
                " --model \"$MPHANT_START_MODEL\" --thinking \"$MPHANT_START_EFFORT\";",
                "high",
            ),
            (
                "pi",
                " --session-id \"$MPHANT_START_SESSION\" --model \"$MPHANT_START_MODEL\" --thinking \"$MPHANT_START_EFFORT\";",
                "high",
            ),
            (
                "agy",
                "agy --settings \"$MPHANT_START_SETTINGS\" --model \"$MPHANT_START_MODEL\" --effort \"$MPHANT_START_EFFORT\";",
                "high",
            ),
            (
                "codex",
                "codex -m \"$MPHANT_START_MODEL\" -c \"$MPHANT_START_EFFORT\";",
                "model_reasoning_effort=high",
            ),
        ] {
            let start = chosen(name, &choice).unwrap();
            assert!(start.argv[4].contains(flags), "{name}: {}", start.argv[4]);
            let has = |name: &str, value: &str| start.env.contains(&(name.into(), value.into()));
            assert!(has("MPHANT_START_MODEL", "a/b c") && has("MPHANT_START_EFFORT", effort));
        }

        // As JSON, beside what the user gives that way.
        let given = |start: &Start| -> Value {
            let (_, given) = start.env.last().unwrap();
            serde_json::from_str(given).unwrap()
        };
        let own = Choice {
            settings: Some(
                r#"{"theme":"x","agent":{"build":{"prompt":"p","model":"old"}}}"#.into(),
            ),
            used: Some("low".into()),
            ..choice.clone()
        };
        let opencode = chosen("opencode", &own).unwrap();
        assert!(
            opencode.argv[4]
                .starts_with("OPENCODE_CONFIG_CONTENT=\"$MPHANT_START_SETTINGS\" opencode;")
        );
        assert_eq!(
            given(&opencode),
            json!({
                "theme": "x",
                "model": "a/b c",
                "agent": {
                    "build": { "prompt": "p", "model": "a/b c", "variant": "high" },
                    "plan": { "model": "a/b c", "variant": "high" },
                },
                "provider": { "a": { "models": { "b c": {
                    "variants": { "low": { "disabled": true } },
                } } } },
            })
        );
        let grok = chosen("grok", &choice).unwrap();
        assert!(
            grok.argv[4].starts_with(
                "GROK_CONFIG=\"$MPHANT_START_SETTINGS\" grok -m \"$MPHANT_START_MODEL\";"
            ),
            "{}",
            grok.argv[4]
        );
        assert_eq!(given(&grok)["models"]["default_reasoning_effort"], "high");
        let odd = Choice {
            settings: Some("not json".into()),
            ..own
        };
        assert!(chosen("opencode", &odd).is_err());
        for name in ["opencode", "grok"] {
            let plain = chosen(name, &Choice::default()).unwrap();
            assert!(plain.argv[4].starts_with(&format!("{name};")));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn omp_and_pi_get_an_extension_that_tells_what_they_write() {
        let dir = std::env::temp_dir().join(format!("mphd-writes-{}", std::process::id()));
        let written = |harness: &str| {
            let path = writes(harness, &dir, Path::new("/It's \"here\"/mph")).unwrap();
            assert!(path.ends_with(&format!("/{harness}-writes.js")));
            std::fs::read_to_string(path).unwrap()
        };
        let (omp, pi) = (written("omp"), written("pi"));
        for (harness, text) in [("omp", &omp), ("pi", &pi)] {
            assert!(
                text.contains(r#"const CLI = "/It's \"here\"/mph";"#),
                "{text}"
            );
            assert!(text.contains(&format!("const HARNESS = \"{harness}\";")));
            assert!(!text.contains("__"), "{text}");
        }
        assert!(pi.contains("session_start") && !omp.contains("session_start"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_extension_tells_nothing_of_subagents_and_ends_its_hook() {
        // As omp has it: loaded for the agent, for a subagent and once more for
        // the agent, all in one process.
        const OMP: &str = r#"import extension from "./extension.mjs";
const load = () => {
  const on = {};
  extension({ on: (event, does) => { on[event] = does; } });
  return on;
};
const says = (on, kind, text) => {
  const context = { agent: { kind } };
  for (const event of [{ type: "text_start" }, { type: "text_delta", delta: text }]) {
    on.message_update({ assistantMessageEvent: event }, context);
  }
  on.message_end({ message: { role: "assistant" } }, context);
};
const [agent, helper, again] = [load(), load(), load()];
says(agent, "main", "to the user");
says(helper, "sub", "to the agent");
says(again, "main", "to the user again");
for (const on of [agent, helper, again]) on.session_shutdown();
"#;
        let js = ["node", "bun"].into_iter().find(|js| {
            let version = std::process::Command::new(js).arg("--version").output();
            version.is_ok_and(|version| version.status.success())
        });
        let Some(js) = js else {
            return eprintln!("neither node nor bun is here to run the extension");
        };
        let dir = std::env::temp_dir().join(format!("mphd-told-{}", std::process::id()));
        let told = dir.join("told");
        std::fs::create_dir_all(&told).unwrap();
        // For `mph hook omp`: each writes what it hears to a file of its own, and
        // names it when that ended.
        let hook = format!(
            "#!/bin/sh\ncd '{}' && cat >.$$ && mv .$$ $$\n",
            told.display()
        );
        crate::program::write(&dir.join("mph"), hook);
        let extension = writes("omp", &dir, &dir.join("mph")).unwrap();
        std::fs::rename(extension, dir.join("extension.mjs")).unwrap();
        std::fs::write(dir.join("omp.mjs"), OMP).unwrap();
        let ran = std::process::Command::new(js)
            .arg(dir.join("omp.mjs"))
            .status()
            .unwrap();
        assert!(ran.success());

        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let hooks = loop {
            let files = std::fs::read_dir(&told).unwrap().map(Result::unwrap);
            let (going, ended): (Vec<_>, Vec<_>) = files
                .map(|file| file.path())
                .partition(|file| file.to_string_lossy().contains("/."));
            if going.is_empty() && ended.len() >= 2 {
                break ended;
            }
            assert!(std::time::Instant::now() < deadline, "{going:?} {ended:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut said: Vec<(String, String)> = hooks
            .iter()
            .flat_map(|file| {
                let lines = std::fs::read_to_string(file).unwrap();
                let pieces: Vec<Value> = lines
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                pieces
            })
            .filter(|piece| piece["text"] != "")
            .map(|piece| {
                let word = |name: &str| piece[name].as_str().unwrap().to_owned();
                (word("text"), word("message"))
            })
            .collect();
        said.sort();
        let texts: Vec<&str> = said.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["to the user", "to the user again"]);
        assert_ne!(said[0].1, said[1].1, "one name is one message to the hub");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_shell_of_which_nothing_can_be_read_is_not_the_one_left_behind() {
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", "read -r _"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(shell.stdin.take());
        // Until somebody asks how it ended, the system reads of it as it does of one
        // that only begins.
        let mut ended = std::mem::MaybeUninit::uninit();
        let how = libc::WEXITED | libc::WNOWAIT;
        // SAFETY: only writes how it ended where it is told to.
        let waited = unsafe { libc::waitid(libc::P_PID, shell.id(), ended.as_mut_ptr(), how) };
        assert_eq!(waited, 0);
        assert_eq!((args(shell.id()), starts(shell.id())), (None, true));
        shell.wait().unwrap();
    }

    #[test]
    fn a_set_up_ends_with_its_command_unless_that_went_wrong() {
        let codex = named("codex").unwrap();
        let start = set_up(codex, SetUpStep::SignIn, "/bin/sh").unwrap();
        let runs = |fake: &str| {
            let (_, script) = start.env.last().unwrap();
            let script = script.replace("codex login --device-auth", fake);
            let done = std::process::Command::new(&start.argv[0])
                .args(["-c", &start.argv[4]])
                .env("MPHANT_SET_UP", script)
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            String::from_utf8(done.stdout).unwrap()
        };
        assert!(
            start
                .env
                .last()
                .unwrap()
                .1
                .contains("codex login --device-auth")
        );
        assert_eq!(runs("echo in"), "in\n");
        assert_eq!(runs("false"), "\nEnter closes this, then try again.\n");
        assert!(set_up(named("amp").unwrap(), SetUpStep::Install, "/bin/sh").is_err());
    }
}
