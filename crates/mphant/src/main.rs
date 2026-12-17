mod browser;
mod connectors;
mod mcp;
mod skills;
mod status;
mod usage;

use std::fs;
use std::io::{IsTerminal, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use mphant_client::replies::{self, Reply};
use mphant_client::{Connection, ImportChoices, Imported, Received};
use mphant_protocol::{
    Approval, Bot, CALL_SAMPLE_RATE, ChatMessage, Command, EngineKind, Fix, MAX_NOTES_BYTES,
    PairingLink, Role, Routine, ServerMessage, Session, VoiceSettings,
};
use usage::{Misuse, misuse};

const USAGE: &str = "usage: mph <command>
  login <link>               save the link printed by `mphd pair`
  status [--json]            what is on the hub and what waits for you, with the
                             command that answers it; --json for scripts
  sessions [--watch | --json]
                             list sessions, and with --watch each change
  inbox [--json]             show sessions waiting for an answer
  read <session> [lines] [--json]
                             print the end of a session's terminal
  prompt <session> <text>    send a prompt
  keys <session> <key>...    press keys, e.g. `enter`, `esc`, `1`
  engines                    list the engines a bot can have
  voice                      show which speech-to-speech model calls use
  voice <provider> <model> <voice> | voice off
  call <bot>                 a voice call: raw 24 kHz mono 16-bit audio on stdin and stdout
  bots [--json]              list bots
  roles                      list the roles a new bot can start from
  bot new <name> [engine] --role R [--model M] [--title T] [--about TEXT]
          [--routines a,b | --no-routines] [--start]
                             make a bot from a role: its instructions, connectors
                             and routines (all of them unless chosen). Without an
                             engine the hub picks the one your bots have, or an
                             installed harness. --about adds what you want help
                             with; --start has it do its first task
  bot new <name> <engine> [--model M] [--title T] [--cwd DIR] [--instructions FILE]
                             <engine> is a harness (opencode, codex, claude, gemini,
                             omp, grok, hermes, kimi) or a provider with --model (openai,
                             anthropic, google, xai, openrouter, groq, deepseek,
                             zhipu, moonshot, meta, ollama; zhipu-cn and moonshot-cn
                             are the mainland-China platforms)
  bot engine <name> <engine> [--model M]
                             give the bot another engine; it keeps its conversation
  chat <bot> [text]          talk to a bot; without text, show the conversation
  bot stop <name>            interrupt what the bot is doing
  bot retry <name>           have the bot answer again what last ended in a problem
  bot details <name>         print the technical detail behind the last problem
  bot reset <name>           start the bot's conversation over
  bot remove <name>          delete the bot's definition, memory and conversation
  bot memory <name> [--edit | --set <file>]
                             show what the bot remembers, or change it
  user [--edit | --set <file>]
                             show what every bot is told about you, or change it
  bot export <name> [file]   write all the bot keeps to one zip file of plain
                             files (default: <name>-<date>.zip)
  bot import <file> [--name <new-name>] [--replace] [--trust]
                             make a bot from such a file. --replace lets it take
                             the place of a bot with its name; --trust accepts
                             what the archive asks for that only you can vouch
                             for, such as a command to run as the bot's engine
  notify [--json] <title> <body>
                             show a notice on every connected device
  notices [--json]           print notices as they arrive
  routines                   list every bot's routines
  routine add <bot> <name> (--at HH:MM [--days mon,fri] | --every 30m)
              [--report] [--until YYYY-MM-DD] <what>
  routine remove <bot> <name>
  connectors                 list the services bots can be connected to, and
                             where each stands on the hub
  connector add <name>       add one: asks for its keys, signs in, checks it
  connector key <name> <key>
                             type in one of its keys again
  connector sign-in <name>   sign in to it (again) in a browser
  connector check <name>     start it and see that it works
  connector remove <name> [--forget]
                             stop using it; --forget also drops its keys and sign-in
  bot browser <bot> --watch <dir> [--frames N]
                             save the bot's open browser as pictures in <dir>, one
                             per change, until it closes (or N were saved)
  bot browser <bot> --take-over [--watch <dir>]
                             use the bot's browser yourself, e.g. to sign in for it:
                             type `click X Y`, `type TEXT`, `key KEY`, `scroll X Y DY`
                             or `open URL` (X, Y in the pictures' pixels); the end of
                             the input hands it back
  bot browser <bot> --forget
                             close the bot's browser and delete its profile
  bot connectors <bot> [<name>... | --all | --none]
                             show or choose the connectors and apps a bot may use
  bot skills list <bot>      show the skills a bot may use and those on the hub
  bot skills add <bot> <skill>... [--force]
                             let it use these too; --force takes a skill the hub
                             does not have yet
  bot skills remove <bot> <skill>...
                             stop it using these; the last one gone leaves none
  bot skills all <bot> | bot skills none <bot>
                             let it use every skill, now and later, or none
  apps                       list the apps on the hub: connectors and apps.toml
  app tools <app>            describe an app's tools as JSON
  app call <app> <tool> [json]  call a tool; may wait for approval
  mcp                        serve this bot's tools as an MCP server on the standard
                             streams; what a bot's harness is told to start
  approvals [--json]         list what waits for your approval
  approve <id> | deny <id>   answer one
<session> is the pane shown in `sessions`, e.g. w1:p1
--json prints one JSON object for scripts, and notices one per line as they come:
status     {machine, herdr, sessions: <count>, bots: <count>, busy: [<bot name>],
           needs_you, waiting: [session], approvals: [approval]}
sessions   {machine, herdr, sessions: [session]}
inbox      {machine, herdr, waiting: [screen]}
read       screen
bots       {bots: [bot]}
notify     {notice: notice}, the notice sent
notices    {notice: notice}, a line for each
approvals  {approvals: [approval]}
where a session is {session, agent, workspace, title, status, cwd}, a screen
the session with {screen, error}, a bot {name, title, engine, model, cwd, busy,
routines: [{name, schedule, what, report}]}, a notice {id, bot, title, body}
and an approval {id, bot, title, detail}";

/// Lines of terminal shown per waiting session in `inbox`.
const INBOX_LINES: u32 = 15;
const DEFAULT_READ_LINES: u32 = 40;
/// Messages shown by `chat <bot>`.
const CHAT_LINES: u32 = 30;

fn login_path() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MPHANT_HOME") {
        return Ok(PathBuf::from(dir).join("login"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".mphant/login"))
}

/// Saves this device's pairing link, readable by the owner only.
fn login(link: &str) -> Result<()> {
    let link: PairingLink = link.parse()?;
    let path = login_path()?;
    let dir = path.parent().context("login path has no directory")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(link.to_string().as_bytes())?;
    Ok(())
}

async fn connect() -> Result<Connection> {
    let path = login_path()?;
    let saved = fs::read_to_string(&path).context("not logged in; run `mph login <link>`")?;
    let link: PairingLink = saved
        .parse()
        .with_context(|| format!("{} is not valid", path.display()))?;
    let place = match (link.addr.as_str(), &link.relay) {
        ("", Some(relay)) => format!("hub through {relay}"),
        (addr, Some(relay)) => format!("hub at {addr} or through {relay}"),
        (addr, None) => format!("hub at {addr}"),
    };
    Connection::open(&link).await.with_context(|| place)
}

struct Machine {
    name: String,
    online: bool,
    sessions: Vec<Session>,
}

async fn machine(hub: &mut Connection) -> Result<Machine> {
    loop {
        if let ServerMessage::Sessions {
            machine,
            online,
            sessions,
        } = hub.recv().await?
        {
            return Ok(Machine {
                name: machine,
                online,
                sessions,
            });
        }
    }
}

fn print(machine: &Machine) {
    if !machine.online {
        println!("{} (herdr is not running)", machine.name);
        return;
    }
    println!("{}", machine.name);
    let mut workspace = None;
    for s in &machine.sessions {
        if workspace != Some(&s.workspace) {
            println!("  {}", s.workspace);
            workspace = Some(&s.workspace);
        }
        println!(
            "    [{}] {} ({}) {}",
            s.status,
            s.agent,
            s.pane_id,
            s.title.as_deref().unwrap_or("")
        );
    }
}

/// Prints the session list as machine → workspace → session. With `watch`,
/// keeps printing each update until the hub goes away.
async fn sessions(watch: bool) -> Result<()> {
    let mut hub = connect().await?;
    loop {
        print(&machine(&mut hub).await?);
        if !watch {
            return Ok(());
        }
    }
}

/// What waits for approval, as the hub tells every new connection.
async fn approvals(hub: &mut Connection) -> Result<Vec<Approval>> {
    loop {
        if let ServerMessage::Approvals { approvals } = hub.recv().await? {
            return Ok(approvals);
        }
    }
}

/// Sends one command and turns a refusal into an error. Returns the terminal
/// text, if the command produces any.
async fn call(hub: &mut Connection, command: Command) -> Result<Option<String>> {
    Ok(lenient(replies::ran(hub.call(command).await?))?.flatten())
}

/// What a reading found in the hub's answer. A refusal becomes an error in
/// the hub's words, and an answer of another kind an error naming it.
fn reply<T>(reading: Reply<T>) -> Result<T> {
    match reading? {
        Ok(found) => Ok(found),
        Err(refusal) => bail!(refusal),
    }
}

/// As [`reply`], but an answer of another kind is `None`: the commands
/// that read with it have always let one pass, and exit as they did.
fn lenient<T>(reading: Reply<T>) -> Result<Option<T>> {
    match reading {
        Ok(Ok(found)) => Ok(Some(found)),
        Ok(Err(refusal)) => bail!(refusal),
        Err(mphant_client::Error::Protocol(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// What `mph inbox` shows of a session from the answer to reading it: the
/// end of its terminal, or why it cannot be read. An answer of another
/// kind has always been a blank screen.
fn screen(answer: ServerMessage) -> Result<std::result::Result<String, String>> {
    Ok(match replies::said(answer) {
        Ok(Ok(text)) => Ok(text.trim_end().to_owned()),
        Ok(Err(refusal)) => Err(refusal),
        Err(mphant_client::Error::Protocol(_)) => Ok(String::new()),
        Err(e) => return Err(e.into()),
    })
}

/// Shows how far a transfer is, on one line, when someone is watching.
fn progress() -> impl FnMut(u64, u64) + Send {
    let watched = std::io::stderr().is_terminal();
    move |done, total| {
        if watched && total > 0 {
            eprint!(
                "\r{:>3}% of {} KiB",
                done * 100 / total,
                total.div_ceil(1024)
            );
            if done == total {
                eprintln!();
            }
        }
    }
}

/// Fetches the bot's archive into `file`, or into a file in this directory
/// named after the bot and today.
async fn export(bot: &str, file: Option<&str>) -> Result<()> {
    let file = match file {
        Some(file) => PathBuf::from(file),
        None => PathBuf::from(format!(
            "{bot}-{}.zip",
            chrono::Local::now().format("%Y-%m-%d")
        )),
    };
    let mut hub = connect().await?;
    mphant_client::export_bot(&mut hub, bot, &file, &mut progress()).await?;
    println!("{}", file.display());
    Ok(())
}

async fn import(file: &str, options: &[&str]) -> Result<()> {
    let mut choices = ImportChoices::default();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--name" => {
                let name = options
                    .next()
                    .ok_or_else(|| misuse("--name needs a value"))?;
                choices.name = Some((*name).to_owned());
            }
            "--replace" => choices.replace = true,
            "--trust" => choices.trust = true,
            other => return Err(misuse(format!("unknown option `{other}`"))),
        }
    }
    let mut hub = connect().await?;
    let imported =
        mphant_client::import_bot(&mut hub, Path::new(file), choices, &mut progress()).await?;
    match imported {
        Imported::Bot { notes, .. } => notes.iter().for_each(|note| println!("{note}")),
        Imported::Untrusted { reasons } => {
            let mut refusal = String::from(
                "nothing was imported. Only you can vouch for what this archive asks:",
            );
            for reason in reasons {
                refusal.push_str(&format!("\n  - {reason}"));
            }
            refusal.push_str(
                "\nThe archive is a zip file of plain files; read it, and import it with --trust if you agree.",
            );
            bail!(refusal);
        }
    }
    Ok(())
}

/// A file for the editor that goes when the editing is over.
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Lets the user change `text` in their editor and returns what they saved.
fn edit(text: &str) -> Result<String> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".to_owned());
    let mut words = editor.split_whitespace();
    let program = words.next().context("EDITOR is empty")?;
    let draft = Draft(std::env::temp_dir().join(format!("mph-{}.md", std::process::id())));
    // What a bot remembers is private, also while it is being edited.
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft.0)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .with_context(|| format!("cannot write {}", draft.0.display()))?;
    let status = std::process::Command::new(program)
        .args(words)
        .arg(&draft.0)
        .status()
        .with_context(|| format!("cannot run `{editor}`"))?;
    if !status.success() {
        bail!("`{editor}` did not finish; nothing was changed");
    }
    fs::read_to_string(&draft.0).with_context(|| format!("cannot read {}", draft.0.display()))
}

/// Shows, edits or replaces what a bot remembers or, without a bot, what
/// every bot is told about the user.
async fn notes(bot: Option<&str>, options: &[&str]) -> Result<()> {
    let read = || match bot {
        Some(bot) => Command::Memory {
            bot: bot.to_owned(),
        },
        None => Command::UserNotes,
    };
    let replace = |text: String| match bot {
        Some(bot) => Command::SetMemory {
            bot: bot.to_owned(),
            text,
        },
        None => Command::SetUserNotes { text },
    };
    match *options {
        [] => {
            let text = call(&mut connect().await?, read())
                .await?
                .unwrap_or_default();
            print!("{text}");
            if !text.is_empty() && !text.ends_with('\n') {
                println!();
            }
        }
        ["--set", file] => {
            let text = fs::read_to_string(file).with_context(|| format!("cannot read {file}"))?;
            if text.len() > MAX_NOTES_BYTES {
                bail!("{file} has more than {} KiB", MAX_NOTES_BYTES / 1024);
            }
            call(&mut connect().await?, replace(text)).await?;
        }
        ["--edit"] => {
            let old = call(&mut connect().await?, read())
                .await?
                .unwrap_or_default();
            // No connection is held while the editor is open.
            let new = edit(&old)?;
            if new == old {
                eprintln!("Nothing was changed.");
            } else if new.len() > MAX_NOTES_BYTES {
                bail!(
                    "that is more than {} KiB; nothing was changed",
                    MAX_NOTES_BYTES / 1024
                );
            } else {
                call(&mut connect().await?, replace(new)).await?;
            }
        }
        _ => return Err(misuse("give --edit, --set <file>, or nothing to read")),
    }
    Ok(())
}

/// The session whose pane is `pane`.
async fn find(hub: &mut Connection, pane: &str) -> Result<Session> {
    machine(hub)
        .await?
        .sessions
        .into_iter()
        .find(|s| s.pane_id == pane)
        .with_context(|| format!("no session at `{pane}`; see `mph sessions`"))
}

/// Runs one command against the session whose pane is `pane`.
async fn run(
    hub: &mut Connection,
    pane: &str,
    command: impl FnOnce(String) -> Command,
) -> Result<Option<String>> {
    let session = find(hub, pane).await?;
    call(hub, command(session.id)).await
}

/// `read <session> [lines] [--json]`, given the words after `read`.
async fn read(args: &[&str]) -> Result<()> {
    let (mut pane, mut lines, mut as_json) = (None, None, false);
    for &arg in args {
        match arg {
            "--json" if !as_json => as_json = true,
            "--json" => return Err(misuse("unexpected `--json`")),
            option if option.starts_with("--") => {
                return Err(misuse(format!("unknown option `{option}`")));
            }
            _ if pane.is_none() => pane = Some(arg),
            _ if lines.is_none() => {
                lines = Some(arg.parse().map_err(|_| misuse("lines must be a number"))?);
            }
            _ => return Err(misuse(format!("unexpected `{arg}`"))),
        }
    }
    let pane = pane.ok_or_else(|| misuse("missing <session>"))?;
    let lines = lines.unwrap_or(DEFAULT_READ_LINES);
    let mut hub = connect().await?;
    let session = find(&mut hub, pane).await?;
    let read = Command::Read {
        session: session.id.clone(),
        lines,
    };
    let text = call(&mut hub, read).await?;
    let text = text.as_deref().map(str::trim_end);
    if as_json {
        println!("{}", status::screen(&session, Ok(text.unwrap_or_default())));
    } else if let Some(text) = text {
        println!("{text}");
    }
    Ok(())
}

async fn bots(hub: &mut Connection) -> Result<Vec<Bot>> {
    loop {
        if let ServerMessage::Bots { bots } = hub.recv().await? {
            return Ok(bots);
        }
    }
}

/// `--at`/`--every` and friends, followed by the words of the instruction.
fn parse_routine(name: &str, options: &[&str]) -> Result<Routine> {
    let mut routine = Routine {
        name: name.to_owned(),
        what: String::new(),
        at: None,
        days: Vec::new(),
        every: None,
        report: false,
        until: None,
    };
    let mut rest = options.iter();
    while let Some(option) = rest.next() {
        let mut value = || {
            rest.next()
                .map(|v| (*v).to_owned())
                .ok_or_else(|| misuse(format!("{option} needs a value")))
        };
        match *option {
            "--at" => routine.at = Some(value()?),
            "--every" => routine.every = Some(value()?),
            "--until" => routine.until = Some(value()?),
            "--days" => routine.days = value()?.split(',').map(str::to_owned).collect(),
            "--report" => routine.report = true,
            word => {
                if !routine.what.is_empty() {
                    routine.what.push(' ');
                }
                routine.what.push_str(word);
            }
        }
    }
    Ok(routine)
}

async fn new_bot(name: &str, engine: &str, options: &[&str]) -> Result<()> {
    let (mut title, mut model, mut cwd) = (name.to_owned(), None, None);
    let mut instructions = String::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = *options
            .next()
            .ok_or_else(|| misuse(format!("{option} needs a value")))?;
        match *option {
            "--title" => title = value.to_owned(),
            "--model" => model = Some(value.to_owned()),
            "--cwd" => cwd = Some(value.to_owned()),
            "--instructions" => {
                instructions =
                    fs::read_to_string(value).with_context(|| format!("cannot read {value}"))?;
            }
            other => return Err(misuse(format!("unknown option `{other}`"))),
        }
    }
    let create = Command::CreateBot {
        name: name.to_owned(),
        title,
        engine: engine.to_owned(),
        model,
        cwd,
        instructions,
    };
    // The hub says so when the engine will act without asking.
    if let Some(warning) = call(&mut connect().await?, create).await? {
        println!("{warning}");
    }
    Ok(())
}

/// Makes a bot from a role, `options` holding `--role` and, first, the
/// engine if one is chosen.
async fn new_bot_from_role(name: &str, options: &[&str]) -> Result<()> {
    let (engine, options) = match options {
        [engine, rest @ ..] if !engine.starts_with("--") => (Some((*engine).to_owned()), rest),
        _ => (None, options),
    };
    let (mut role, mut title, mut model, mut about) = (None, None, None, None);
    let (mut routines, mut start) = (None, false);
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let mut value = || {
            options
                .next()
                .map(|value| (*value).to_owned())
                .ok_or_else(|| misuse(format!("{option} needs a value")))
        };
        match *option {
            "--role" => role = Some(value()?),
            "--title" => title = Some(value()?),
            "--model" => model = Some(value()?),
            "--about" => about = Some(value()?),
            "--routines" => {
                routines = Some(value()?.split(',').map(str::to_owned).collect());
            }
            "--no-routines" => routines = Some(Vec::new()),
            "--start" => start = true,
            other => return Err(misuse(format!("unknown option `{other}`"))),
        }
    }
    let create = Command::CreateBotFromRole {
        role: role.ok_or_else(|| misuse("--role needs a value"))?,
        name: Some(name.to_owned()),
        title,
        engine,
        model,
        about,
        routines,
        start,
    };
    let mphant_client::Created { bot, notes } =
        reply(replies::created(connect().await?.call(create).await?))?;
    notes.iter().for_each(|note| println!("{note}"));
    if start {
        println!("It is on its first task: mph chat {bot}");
    }
    Ok(())
}

async fn switch_engine(name: &str, engine: &str, options: &[&str]) -> Result<()> {
    let model = match options {
        [] => None,
        ["--model", model] => Some((*model).to_owned()),
        _ => return Err(misuse("the only option is --model M")),
    };
    let mut hub = connect().await?;
    let bot = bots(&mut hub)
        .await?
        .into_iter()
        .find(|bot| bot.name == name)
        .with_context(|| format!("no bot named `{name}`"))?;
    let instructions = Command::Instructions {
        bot: name.to_owned(),
    };
    let instructions = call(&mut hub, instructions).await?.unwrap_or_default();
    // Everything but the engine stays as it is.
    let edit = Command::EditBot {
        bot: bot.name,
        title: bot.title,
        engine: engine.to_owned(),
        model,
        cwd: bot.cwd,
        instructions,
    };
    if let Some(warning) = call(&mut hub, edit).await? {
        println!("{warning}");
    }
    Ok(())
}

/// Prints one message of a conversation. What the user said is only worth
/// showing when reading back, not right after typing it.
fn show(message: &ChatMessage, with_user: bool) {
    let text = message.text.trim_end();
    match message.role {
        Role::User if with_user => println!("> {text}"),
        Role::User => {}
        Role::Routine => println!("> [routine] {text}"),
        Role::Bot => println!("{text}"),
        // A line from the hub itself, e.g. that another engine answers now.
        Role::Action if message.mark.is_some() => println!("  — {text}"),
        Role::Action if message.failed => println!("  · {text} (failed)"),
        Role::Action => println!("  · {text}"),
        Role::Problem => println!("  ! {text}"),
    }
}

/// Prints what can be done about a problem, as commands.
fn advise(bot: &str, message: &ChatMessage) {
    let Some(problem) = &message.problem else {
        return;
    };
    if let (Some(Fix::AddKey), Some(secret)) = (problem.fix, &problem.secret) {
        println!("    add the key on the hub's machine: mphd vault set {secret}");
    }
    if problem.retry || problem.fix.is_some() {
        println!("    try again: mph bot retry {bot}");
    }
    println!("    details: mph bot details {bot}");
}

async fn voice(args: &[&str]) -> Result<()> {
    let voice = match *args {
        [] => {
            match lenient(replies::voice(connect().await?.call(Command::Voice).await?))? {
                Some(Some(v)) => println!("{}\t{}\t{}", v.engine, v.model, v.voice),
                Some(None) => println!("No voice model is chosen; calls cannot be placed."),
                None => {}
            }
            return Ok(());
        }
        ["off"] => None,
        [engine, model, name] => Some(VoiceSettings {
            engine: engine.to_owned(),
            model: model.to_owned(),
            voice: name.to_owned(),
        }),
        _ => return Err(misuse("give a provider, a model and a voice, or `off`")),
    };
    call(&mut connect().await?, Command::SetVoice { voice }).await?;
    Ok(())
}

/// A voice call over the standard streams: raw audio in from standard
/// input, the bot's voice out to standard output, both at the call's sample
/// rate, mono, 16-bit little-endian. Ends when the input does and the bot
/// has been quiet for a moment, or when the hub ends the call.
async fn voice_call(bot: &str) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// 50 ms of audio.
    const PIECE: usize = (CALL_SAMPLE_RATE as usize / 20) * 2;
    /// How long after the last input the call stays up for an answer.
    const LINGER: std::time::Duration = std::time::Duration::from_secs(8);

    let mut hub = connect().await?;
    call(
        &mut hub,
        Command::StartCall {
            bot: bot.to_owned(),
        },
    )
    .await?;
    let (mut input, mut output) = (tokio::io::stdin(), tokio::io::stdout());
    let mut piece = vec![0; PIECE];
    let mut pace = tokio::time::interval(std::time::Duration::from_millis(50));
    let mut open = true;
    let hang_up = tokio::time::sleep(std::time::Duration::MAX);
    tokio::pin!(hang_up);
    loop {
        tokio::select! {
            // Read at the speed of speech, so a file plays like a voice.
            _ = pace.tick(), if open => match input.read(&mut piece).await? {
                0 => {
                    open = false;
                    hang_up.as_mut().reset(tokio::time::Instant::now() + LINGER);
                }
                read => hub.send_audio(piece[..read - read % 2].to_vec()).await?,
            },
            received = hub.receive() => match received? {
                Received::Audio(said) => {
                    output.write_all(&said).await?;
                    output.flush().await?;
                    if !open {
                        hang_up.as_mut().reset(tokio::time::Instant::now() + LINGER);
                    }
                }
                Received::Message(ServerMessage::CallInterrupted) => eprintln!("(interrupted)"),
                Received::Message(ServerMessage::CallEnded { reason }) => {
                    if let Some(reason) = reason {
                        bail!("the call ended: {reason}");
                    }
                    return Ok(());
                }
                Received::Message(ServerMessage::Chat { bot: from, message }) if from == bot && message.done => {
                    // The words go to the terminal, beside the audio.
                    let who = match message.role {
                        Role::User => "you",
                        Role::Bot => "bot",
                        Role::Action => "  ·",
                        _ => "  !",
                    };
                    eprintln!("{who}: {}", message.text.trim_end());
                }
                Received::Message(_) | Received::Chunk { .. } | Received::Frame { .. } => {}
            },
            () = &mut hang_up, if !open => {
                call(&mut hub, Command::EndCall).await?;
                return Ok(());
            }
        }
    }
}

/// Says `text` to the bot and prints what it does until it has answered.
async fn chat(bot: &str, text: &str) -> Result<()> {
    let mut hub = connect().await?;
    let said = hub
        .send(Command::Say {
            bot: bot.to_owned(),
            text: text.to_owned(),
        })
        .await?;
    // The message as the hub numbered it; the bot may still be answering
    // earlier ones.
    let mut mine = None;
    loop {
        match hub.recv().await? {
            ServerMessage::Failed { id, message, .. } if id == said => bail!(message),
            ServerMessage::Chat { bot: from, message } if from == bot && message.done => {
                if mine.is_none() && message.role == Role::User && message.text == text.trim() {
                    mine = Some(message.seq);
                } else if mine.is_some() {
                    show(&message, false);
                    advise(bot, &message);
                }
            }
            ServerMessage::Answered { bot: from, seq } if from == bot && Some(seq) == mine => {
                return Ok(());
            }
            _ => {}
        }
    }
}

/// Has the bot answer again what last ended in a problem, and prints what
/// it does until it has answered.
async fn retry(bot: &str) -> Result<()> {
    let mut hub = connect().await?;
    let asked = hub
        .send(Command::Retry {
            bot: bot.to_owned(),
            problem: None,
        })
        .await?;
    let mut answering = None;
    loop {
        match hub.recv().await? {
            answer if answer.reply_id() == Some(asked) => {
                answering = lenient(replies::retrying(answer))?;
            }
            ServerMessage::Chat { bot: from, message }
                if from == bot && message.done && answering.is_some() =>
            {
                // A message repeated at the end shows what is being answered.
                show(&message, true);
                advise(bot, &message);
            }
            ServerMessage::Answered { bot: from, seq } if from == bot && Some(seq) == answering => {
                return Ok(());
            }
            _ => {}
        }
    }
}

/// Prints each notice as it arrives, as text or one JSON object per line,
/// until the hub goes away.
async fn notices(as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    loop {
        if let ServerMessage::Notice {
            bot,
            title,
            body,
            id,
        } = hub.recv().await?
        {
            if as_json {
                println!("{}", status::notice_json(id, bot.as_deref(), &title, &body));
            } else {
                println!("[{}] {title}: {body}", bot.as_deref().unwrap_or("device"));
            }
        }
    }
}

/// Shows a notice on every device. With `as_json`, prints it as the
/// devices got it, with the id the hub gave it.
async fn notify(title: &str, body: String, as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    let command = Command::Notify {
        title: title.to_owned(),
        body: body.clone(),
    };
    if !as_json {
        call(&mut hub, command).await?;
        return Ok(());
    }
    // The hub tells every device, this one included, and answers with the
    // notice's id, the notice coming before or after the answer. Another
    // device's notice may have the same words: only an older hub, whose
    // answer names none, leaves the first one heard to stand for this one.
    let sent = hub.send(command).await?;
    let title = title.trim();
    let mut heard = Vec::new();
    // Once answered, the notice the answer names, if it names one.
    let mut answered: Option<Option<u64>> = None;
    loop {
        if let Some(mine) = answered {
            let found = heard
                .iter()
                .find(|(id, _)| mine.is_none_or(|mine| *id == mine));
            if let Some((_, notice)) = found {
                println!("{notice}");
                return Ok(());
            }
        }
        match hub.recv().await? {
            ServerMessage::Notice {
                bot,
                title: shown,
                body: said,
                id,
            } if shown == title && said == body => {
                heard.push((id, status::notice_json(id, bot.as_deref(), &shown, &said)));
            }
            // An answer of another kind names no notice.
            answer if answer.reply_id() == Some(sent) => {
                answered = Some(lenient(replies::notice_shown(answer))?.flatten());
            }
            _ => {}
        }
    }
}

async fn inbox(as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    let machine = machine(&mut hub).await?;
    let mut screens = Vec::new();
    for s in status::waiting(&machine) {
        let read = Command::Read {
            session: s.id.clone(),
            lines: INBOX_LINES,
        };
        screens.push((s, screen(hub.call(read).await?)?));
    }
    if as_json {
        println!("{}", status::inbox_json(&machine, &screens));
        return Ok(());
    }
    if screens.is_empty() {
        println!("Nothing is waiting on {}.", machine.name);
    }
    for (s, screen) in &screens {
        println!("── {} · {} ({}) ──", s.workspace, s.agent, s.pane_id);
        match screen {
            Ok(text) => println!("{text}"),
            Err(message) => println!("(cannot read: {message})"),
        }
    }
    Ok(())
}

async fn dispatch(args: &[&str]) -> Result<Option<()>> {
    match *args {
        ["login", link] => login(link)?,
        ["status"] => status::run(false).await?,
        ["status", "--json"] => status::run(true).await?,
        ["sessions"] => sessions(false).await?,
        ["sessions", "--watch"] => sessions(true).await?,
        ["sessions", "--json"] => {
            let machine = machine(&mut connect().await?).await?;
            println!("{}", status::sessions_json(&machine));
        }
        ["sessions", "--watch", "--json"] | ["sessions", "--json", "--watch"] => {
            return Err(misuse("--json prints one answer, so not with --watch"));
        }
        ["inbox"] => inbox(false).await?,
        ["inbox", "--json"] => inbox(true).await?,
        ["read", ref rest @ ..] => read(rest).await?,
        ["prompt", pane, ref words @ ..] if !words.is_empty() => {
            let text = words.join(" ");
            let mut hub = connect().await?;
            run(&mut hub, pane, |session| Command::Prompt { session, text }).await?;
        }
        ["keys", pane, ref keys @ ..] if !keys.is_empty() => {
            let keys = keys.iter().map(|k| (*k).to_owned()).collect();
            let mut hub = connect().await?;
            run(&mut hub, pane, |session| Command::Keys { session, keys }).await?;
        }
        ["voice", ref rest @ ..] => voice(rest).await?,
        ["call", bot] => voice_call(bot).await?,
        ["engines"] => {
            let answer = connect().await?.call(Command::Engines).await?;
            for engine in lenient(replies::engines(answer))?.unwrap_or_default() {
                let kind = match engine.kind {
                    EngineKind::Harness => "harness",
                    EngineKind::Provider => "provider",
                    EngineKind::Remote => "remote agent",
                };
                let state = match (engine.ready, engine.kind) {
                    (true, _) => "ready",
                    (false, EngineKind::Harness) => "not installed",
                    (false, EngineKind::Provider | EngineKind::Remote) => "no key in the vault",
                };
                let asks = match engine.capabilities.asks_before_acting {
                    true => "asks before acting",
                    false => "acts without asking",
                };
                println!("{}\t{kind}\t{state}\t{asks}", engine.name);
            }
        }
        ["bots", "--json"] => {
            let bots = bots(&mut connect().await?).await?;
            println!("{}", status::bots_json(&bots));
        }
        ["bots"] => {
            let bots = bots(&mut connect().await?).await?;
            if bots.is_empty() {
                println!("No bots. Create one with `mph bot new <name> <engine>`.");
            }
            for bot in bots {
                let state = if bot.busy { "busy" } else { "idle" };
                let engine = match &bot.model {
                    Some(model) => format!("{}:{model}", bot.engine),
                    None => bot.engine.clone(),
                };
                println!("{}\t{state}\t{engine}\t{}", bot.name, bot.title);
            }
        }
        ["roles"] => {
            let answer = connect().await?.call(Command::Roles).await?;
            for role in lenient(replies::roles(answer))?.unwrap_or_default() {
                println!("{}\t{}\t{}", role.name, role.title, role.summary);
            }
        }
        ["bot", "new", name, ref options @ ..] if options.contains(&"--role") => {
            new_bot_from_role(name, options).await?;
        }
        ["bot", "new", name, engine, ref options @ ..] => new_bot(name, engine, options).await?,
        ["bot", "engine", name, engine, ref options @ ..] => {
            switch_engine(name, engine, options).await?
        }
        ["bot", "stop", name] => {
            let bot = (*name).to_owned();
            call(&mut connect().await?, Command::Stop { bot }).await?;
        }
        ["bot", "retry", name] => retry(name).await?,
        ["bot", "details", name] => {
            let detail = Command::ProblemDetail {
                bot: (*name).to_owned(),
                problem: None,
            };
            if let Some(detail) = call(&mut connect().await?, detail).await? {
                println!("{detail}");
            }
        }
        ["bot", "reset", name] => {
            let bot = (*name).to_owned();
            call(&mut connect().await?, Command::NewChat { bot }).await?;
        }
        ["bot", "memory", name, ref options @ ..] => notes(Some(name), options).await?,
        ["user", ref options @ ..] => notes(None, options).await?,
        ["bot", "export", name] => export(name, None).await?,
        ["bot", "export", name, file] => export(name, Some(file)).await?,
        ["bot", "import", file, ref options @ ..] => import(file, options).await?,
        ["chat", bot] => {
            let history = Command::History {
                bot: (*bot).to_owned(),
                limit: CHAT_LINES,
            };
            let answer = connect().await?.call(history).await?;
            let messages = lenient(replies::history(answer))?.unwrap_or_default();
            messages.iter().for_each(|m| show(m, true));
            // What to do about a problem matters while it is the last word.
            if let Some(last) = messages.last() {
                advise(bot, last);
            }
        }
        ["chat", bot, ref words @ ..] => chat(bot, &words.join(" ")).await?,
        ["bot", "remove", name] => {
            let bot = (*name).to_owned();
            call(&mut connect().await?, Command::RemoveBot { bot }).await?;
        }
        ["notify", "--json"] => return Err(misuse("missing <title>")),
        ["notify", "--json", title, ref words @ ..] => notify(title, words.join(" "), true).await?,
        ["notify", title, ref words @ ..] => notify(title, words.join(" "), false).await?,
        ["notices"] => notices(false).await?,
        ["notices", "--json"] => notices(true).await?,
        ["routines"] => {
            for bot in bots(&mut connect().await?).await? {
                for r in &bot.routines {
                    let mode = if r.report { "report" } else { "act" };
                    println!(
                        "{}\t{}\t{}\t{mode}\t{}",
                        bot.name,
                        r.name,
                        r.schedule(),
                        r.what
                    );
                }
            }
        }
        ["routine", "add", bot, name, ref options @ ..] => {
            let routine = parse_routine(name, options)?;
            let bot = (*bot).to_owned();
            call(&mut connect().await?, Command::SetRoutine { bot, routine }).await?;
        }
        ["routine", "remove", bot, name] => {
            let remove = Command::RemoveRoutine {
                bot: (*bot).to_owned(),
                routine: (*name).to_owned(),
            };
            call(&mut connect().await?, remove).await?;
        }
        ["connectors"] => connectors::show().await?,
        ["connector", "add", name] => connectors::add(name).await?,
        ["connector", "key", name, key] => connectors::set_key(name, key).await?,
        ["connector", "sign-in", name] => connectors::sign_in(name).await?,
        ["connector", "check", name] => connectors::check(name).await?,
        ["connector", "remove", name, ref options @ ..] => {
            connectors::remove(name, options).await?
        }
        ["bot", "connectors", bot, ref names @ ..] => connectors::for_bot(bot, names).await?,
        ["bot", "skills", "list", bot] => skills::list(bot).await?,
        ["bot", "skills", "add", bot, ref names @ ..] if !names.is_empty() => {
            skills::add(bot, names).await?
        }
        ["bot", "skills", "remove", bot, ref names @ ..] if !names.is_empty() => {
            skills::remove(bot, names).await?
        }
        ["bot", "skills", "all", bot] => skills::every(bot, true).await?,
        ["bot", "skills", "none", bot] => skills::every(bot, false).await?,
        ["bot", "browser", bot, ref options @ ..] => browser::run(bot, options).await?,
        ["apps"] => {
            if let Some(names) = call(&mut connect().await?, Command::Apps).await? {
                println!("{names}");
            }
        }
        ["app", "tools", app] => {
            let tools = Command::AppTools {
                app: (*app).to_owned(),
            };
            if let Some(tools) = call(&mut connect().await?, tools).await? {
                println!("{tools}");
            }
        }
        ["app", "call", app, tool] | ["app", "call", app, tool, _] => {
            let run = Command::AppCall {
                app: (*app).to_owned(),
                tool: (*tool).to_owned(),
                arguments: args.get(4).copied().unwrap_or("{}").to_owned(),
            };
            if let Some(result) = call(&mut connect().await?, run).await? {
                println!("{result}");
            }
        }
        ["mcp"] => mcp::serve().await?,
        ["approvals", "--json"] => {
            let waiting = approvals(&mut connect().await?).await?;
            println!("{}", status::approvals_json(&waiting));
        }
        ["approvals"] => {
            let waiting = approvals(&mut connect().await?).await?;
            if waiting.is_empty() {
                println!("Nothing waits for approval.");
            }
            for a in waiting {
                let who = a.bot.as_deref().unwrap_or("a device");
                println!("#{}  {who}: {}\n{}", a.id, a.title, a.detail);
            }
        }
        [verdict @ ("approve" | "deny"), id] => {
            let decide = Command::Decide {
                approval: id
                    .trim_start_matches('#')
                    .parse()
                    .map_err(|_| misuse("not an approval number"))?,
                allow: verdict == "approve",
            };
            call(&mut connect().await?, decide).await?;
        }
        _ => return Ok(None),
    }
    Ok(Some(()))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Asked for, after any command, the usage is the answer: on stdout, not
    // a failure, and before anything is read, written or sent.
    if args.first() == Some(&"help") || args.iter().any(|a| matches!(*a, "--help" | "-h")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match dispatch(&args).await {
        Ok(Some(())) => ExitCode::SUCCESS,
        Ok(None) => {
            eprint!("{}", usage::explain(USAGE, &args, None));
            ExitCode::from(2)
        }
        Err(e) => match e.downcast_ref::<Misuse>() {
            Some(Misuse(reason)) => {
                eprint!("{}", usage::explain(USAGE, &args, Some(reason)));
                ExitCode::from(2)
            }
            None => {
                eprintln!("mph: {e:#}");
                ExitCode::FAILURE
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::{EngineChoice, Role};

    use super::*;

    fn refusal() -> ServerMessage {
        ServerMessage::Failed {
            id: 3,
            message: "no bot named `ghost`".into(),
            refusal: None,
        }
    }

    fn text(text: &str) -> ServerMessage {
        ServerMessage::Text {
            id: 3,
            text: text.into(),
        }
    }

    fn done() -> ServerMessage {
        ServerMessage::Done {
            id: 3,
            notice: None,
        }
    }

    /// An answer no command has.
    fn stray() -> ServerMessage {
        ServerMessage::CallInterrupted
    }

    #[test]
    fn reply_gives_the_hubs_words_and_names_an_answer_of_another_kind() {
        let found = reply(replies::roles(ServerMessage::Roles {
            id: 3,
            roles: vec![],
        }));
        assert!(found.unwrap().is_empty());
        let refused = reply(replies::roles(refusal())).unwrap_err();
        assert_eq!(refused.to_string(), "no bot named `ghost`");
        let other = reply(replies::roles(done())).unwrap_err().to_string();
        assert!(other.contains("the roles answered with Done"), "{other}");
    }

    #[test]
    fn lenient_lets_an_answer_of_another_kind_pass_and_refusals_fail() {
        let engines: Vec<EngineChoice> = vec![];
        let answer = ServerMessage::Engines {
            id: 3,
            engines: engines.clone(),
        };
        assert_eq!(lenient(replies::engines(answer)).unwrap(), Some(engines));
        // voice, engines, roles and chat print nothing for it and succeed.
        assert_eq!(lenient(replies::voice(stray())).unwrap(), None);
        assert_eq!(lenient(replies::engines(done())).unwrap(), None);
        assert_eq!(lenient(replies::roles(text("x"))).unwrap(), None);
        assert_eq!(lenient(replies::history(done())).unwrap(), None);
        let refused = lenient(replies::history(refusal())).unwrap_err();
        assert_eq!(refused.to_string(), "no bot named `ghost`");
    }

    #[test]
    fn a_command_answers_with_its_text_or_nothing() {
        let ran = |answer| lenient(replies::ran(answer)).map(Option::flatten);
        assert_eq!(ran(text("warning")).unwrap(), Some("warning".to_owned()));
        assert_eq!(ran(done()).unwrap(), None);
        // As ever, any other answer is no text.
        assert_eq!(ran(stray()).unwrap(), None);
        let history = ServerMessage::History {
            id: 3,
            messages: vec![ChatMessage {
                seq: 1,
                at: 0,
                role: Role::Bot,
                text: "hi".into(),
                done: true,
                failed: false,
                problem: None,
                mark: None,
            }],
        };
        assert_eq!(ran(history).unwrap(), None);
        assert_eq!(
            ran(refusal()).unwrap_err().to_string(),
            "no bot named `ghost`"
        );
    }

    #[test]
    fn an_inbox_screen_is_the_text_why_not_or_blank() {
        assert_eq!(
            screen(text("Run it?\n\n")).unwrap(),
            Ok("Run it?".to_owned())
        );
        assert_eq!(
            screen(refusal()).unwrap(),
            Err("no bot named `ghost`".to_owned())
        );
        // An answer of another kind is a blank screen, not a failure.
        assert_eq!(screen(done()).unwrap(), Ok(String::new()));
    }

    #[test]
    fn notify_takes_an_answer_of_another_kind_for_no_notice() {
        let shown = |answer| lenient(replies::notice_shown(answer)).map(Option::flatten);
        let named = ServerMessage::Done {
            id: 3,
            notice: Some(17),
        };
        assert_eq!(shown(named).unwrap(), Some(17));
        assert_eq!(shown(done()).unwrap(), None);
        assert_eq!(shown(text("x")).unwrap(), None);
        assert!(shown(refusal()).is_err());
    }

    #[test]
    fn retry_waits_on_through_an_answer_of_another_kind() {
        let answer = ServerMessage::Retrying { id: 3, seq: 12 };
        assert_eq!(lenient(replies::retrying(answer)).unwrap(), Some(12));
        assert_eq!(lenient(replies::retrying(done())).unwrap(), None);
        assert!(lenient(replies::retrying(refusal())).is_err());
    }
}
