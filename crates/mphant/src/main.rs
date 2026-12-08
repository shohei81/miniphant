use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use mphant_client::Connection;
use mphant_protocol::{Bot, Command, PairingLink, Routine, ServerMessage, Session};

const USAGE: &str = "usage: mphant <command>
  login <link>               save the link printed by `mphantd pair`
  sessions [--watch]         list sessions
  inbox                      show sessions waiting for an answer
  read <session> [lines]     print the end of a session's terminal
  prompt <session> <text>    send a prompt
  keys <session> <key>...    press keys, e.g. `enter`, `esc`, `1`
  bots                       list bots
  bot new <name> <harness> [--title T] [--cwd DIR] [--instructions FILE]
  bot start <name>           make sure the bot's session is running
  bot remove <name>          delete the bot's definition and memory
  notify <title> <body>      show a notice on every connected device
  notices                    print notices as they arrive
  routines                   list every bot's routines
  routine add <bot> <name> (--at HH:MM [--days mon,fri] | --every 30m)
              [--report] [--until YYYY-MM-DD] <what>
  routine remove <bot> <name>
  apps                       list the apps configured on the hub
  app tools <app>            describe an app's tools as JSON
  app call <app> <tool> [json]  call a tool; may wait for approval
  approvals                  list app calls waiting for approval
  approve <id> | deny <id>   answer one
<session> is the pane shown in `sessions`, e.g. w1:p1";

/// Lines of terminal shown per waiting session in `inbox`.
const INBOX_LINES: u32 = 15;
const DEFAULT_READ_LINES: u32 = 40;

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
    let saved = fs::read_to_string(&path).context("not logged in; run `mphant login <link>`")?;
    let link: PairingLink = saved
        .parse()
        .with_context(|| format!("{} is not valid", path.display()))?;
    Connection::connect(&link.addr, &link.code)
        .await
        .with_context(|| format!("hub at {}", link.addr))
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
        let agent = match &s.bot {
            Some(bot) => format!("{} · {bot}", s.agent),
            None => s.agent.clone(),
        };
        println!(
            "    [{}] {agent} ({}) {}",
            s.status,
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

/// Sends one command and turns a refusal into an error. Returns the terminal
/// text, if the command produces any.
async fn call(hub: &mut Connection, command: Command) -> Result<Option<String>> {
    match hub.call(command).await? {
        ServerMessage::Text { text, .. } => Ok(Some(text)),
        ServerMessage::Failed { message, .. } => bail!(message),
        _ => Ok(None),
    }
}

/// Runs one command against the session whose pane is `pane`.
async fn run(
    hub: &mut Connection,
    pane: &str,
    command: impl FnOnce(String) -> Command,
) -> Result<Option<String>> {
    let machine = machine(hub).await?;
    let session = machine
        .sessions
        .into_iter()
        .find(|s| s.pane_id == pane)
        .with_context(|| format!("no session at `{pane}`; see `mphant sessions`"))?;
    call(hub, command(session.id)).await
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
                .with_context(|| format!("{option} needs a value"))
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

async fn new_bot(name: &str, harness: &str, options: &[&str]) -> Result<()> {
    let (mut title, mut cwd, mut instructions) = (name.to_owned(), None, String::new());
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let value = *options
            .next()
            .with_context(|| format!("{option} needs a value"))?;
        match *option {
            "--title" => title = value.to_owned(),
            "--cwd" => cwd = Some(value.to_owned()),
            "--instructions" => {
                instructions = fs::read_to_string(value)
                    .with_context(|| format!("cannot read {value}"))?;
            }
            other => bail!("unknown option `{other}`"),
        }
    }
    let create = Command::CreateBot {
        name: name.to_owned(),
        title,
        harness: harness.to_owned(),
        cwd,
        instructions,
    };
    call(&mut connect().await?, create).await?;
    Ok(())
}

async fn notices() -> Result<()> {
    let mut hub = connect().await?;
    loop {
        if let ServerMessage::Notice { bot, title, body } = hub.recv().await? {
            println!("[{}] {title}: {body}", bot.as_deref().unwrap_or("device"));
        }
    }
}

async fn inbox() -> Result<()> {
    let mut hub = connect().await?;
    let machine = machine(&mut hub).await?;
    let waiting: Vec<_> = machine
        .sessions
        .iter()
        .filter(|s| s.status == "blocked")
        .collect();
    if waiting.is_empty() {
        println!("Nothing is waiting on {}.", machine.name);
    }
    for s in waiting {
        println!("── {} · {} ({}) ──", s.workspace, s.agent, s.pane_id);
        let read = Command::Read {
            session: s.id.clone(),
            lines: INBOX_LINES,
        };
        match hub.call(read).await? {
            ServerMessage::Text { text, .. } => println!("{}", text.trim_end()),
            ServerMessage::Failed { message, .. } => println!("(cannot read: {message})"),
            _ => {}
        }
    }
    Ok(())
}

async fn dispatch(args: &[&str]) -> Result<Option<()>> {
    match *args {
        ["login", link] => login(link)?,
        ["sessions"] => sessions(false).await?,
        ["sessions", "--watch"] => sessions(true).await?,
        ["inbox"] => inbox().await?,
        ["read", pane] | ["read", pane, _] => {
            let lines = match args.get(2) {
                Some(n) => n.parse().context("lines must be a number")?,
                None => DEFAULT_READ_LINES,
            };
            let mut hub = connect().await?;
            let read = |session| Command::Read { session, lines };
            if let Some(text) = run(&mut hub, pane, read).await? {
                println!("{}", text.trim_end());
            }
        }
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
        ["bots"] => {
            let bots = bots(&mut connect().await?).await?;
            if bots.is_empty() {
                println!("No bots. Create one with `mphant bot new <name> <harness>`.");
            }
            for bot in bots {
                let state = if bot.session.is_some() { "running" } else { "stopped" };
                println!("{}\t{state}\t{}\t{}", bot.name, bot.harness, bot.title);
            }
        }
        ["bot", "new", name, harness, ref options @ ..] => new_bot(name, harness, options).await?,
        ["bot", "start", name] => {
            let bot = (*name).to_owned();
            call(&mut connect().await?, Command::StartBot { bot }).await?;
        }
        ["bot", "remove", name] => {
            let bot = (*name).to_owned();
            call(&mut connect().await?, Command::RemoveBot { bot }).await?;
        }
        ["notify", title, ref words @ ..] => {
            let notify = Command::Notify {
                title: (*title).to_owned(),
                body: words.join(" "),
            };
            call(&mut connect().await?, notify).await?;
        }
        ["notices"] => notices().await?,
        ["routines"] => {
            for bot in bots(&mut connect().await?).await? {
                for r in &bot.routines {
                    let mode = if r.report { "report" } else { "act" };
                    println!("{}\t{}\t{}\t{mode}\t{}", bot.name, r.name, r.schedule(), r.what);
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
        ["approvals"] => {
            let mut hub = connect().await?;
            let waiting = loop {
                if let ServerMessage::Approvals { approvals } = hub.recv().await? {
                    break approvals;
                }
            };
            if waiting.is_empty() {
                println!("Nothing waits for approval.");
            }
            for a in waiting {
                let who = a.bot.as_deref().unwrap_or("a device");
                println!("#{}  {who} wants {}.{}\n{}", a.id, a.app, a.tool, a.arguments);
            }
        }
        [verdict @ ("approve" | "deny"), id] => {
            let decide = Command::Decide {
                approval: id.trim_start_matches('#').parse().context("not an approval number")?,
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
    match dispatch(&args).await {
        Ok(Some(())) => ExitCode::SUCCESS,
        Ok(None) => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("mphant: {e:#}");
            ExitCode::FAILURE
        }
    }
}
