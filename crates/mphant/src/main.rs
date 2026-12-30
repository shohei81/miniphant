mod agents;
mod commands;
mod doctor;
mod explain;
mod files;
mod history;
mod hook;
mod login;
mod model;
mod open;
mod pages;
mod status;
mod subagents;
mod windows;

use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use explain::{Misuse, misuse};
use login::connect;
use mphant_client::replies::{self, Reply};
use mphant_client::{Connection, tty};
use mphant_protocol::{Command, MeantFor, ServerMessage, Session};

const USAGE: &str = "usage: mph <command>
  login [link]               speak to the hub on this machine, or to the one whose
                             code or `mphd pair` gave the link
  status [--json]            what is on the hub and what waits for you; --json for
                             scripts
  sessions [--watch | --json]
                             list sessions, and with --watch each change
  new [harness] [folder] [--model M] [--effort E] [--text T] [--resume ID]
      [--worktree[=BRANCH]] [--no-vim] [--attach]
                             start a session with an agent such as claude, codex or
                             omp, or a shell without one, in the current folder
                             unless you name another, and print its number. A
                             folder alone is written as a path: ./web. --model and
                             --effort are for this session only, from what `agents`
                             lists. --text is submitted once it is ready, --resume
                             goes on with a conversation `history` lists, with its
                             agent and in its folder, --worktree gives it a working
                             tree of its own of the folder's git repository, on that
                             branch or a new one, without what is not committed in
                             the folder, --no-vim leaves the Vim mode of the agent's
                             text field as you configured it, and --attach shows the
                             session here
  agents [agent] [--json]    list the agents of the hub's machine, whether you are
                             signed in to them, and the models and efforts `new` can
                             start them with
  history [words...] [--json]
                             list the conversations the agents kept, the one used
                             last first, for `new --resume`: how long ago that was,
                             the agent, the id, what it is about, its folder, and
                             the session that has it open. With words, those in which
                             you or the agent said them, and the line where
  attach <session>           show the session's terminal in this one; Ctrl-\\ Ctrl-n
                             leaves it, and it goes on
  close <session> [--remove-worktree]
                             end a session and every program in it, and remove the
                             working tree --worktree gave it, unless something there
                             is not committed or another session works there
  rename <session> [name]    name a session; without a name, it is called after its
                             folder again
  pin <session>              keep a session before the others, on every device
  unpin <session>            let it go again
  inbox [--json]             show sessions waiting for an answer
  read <session> [lines] [--json]
                             print the end of a session's terminal
  prompt <session> <text>    send a prompt, or a command line to a shell that no
                             agent has left. To an agent, @session:3 in it is a file
                             with what session 3 changed and said; so it is in --text
  keys <session> <key>...    press keys, e.g. `enter`, `esc`, `1`
  stop <session>             stop what the agent does now
  subagents <session> [--json]
                             list the agents its agent started in this conversation,
                             the latest first: how long ago each ended, or began if
                             it goes on, its id, what it is to do, its kind, and what
                             it does now or did last
  commands <session> [--json]
                             list the commands the agent offers under `/`, each
                             with what it does
  model <session> [model] [--effort E] [--json]
                             print the model and effort the agent uses, or have it go
                             on with others from what `agents` lists. Claude Code,
                             Grok Build and Antigravity use them for new sessions
                             too
  files <session> [path] [--json]
                             list a session's folder or one in it, or print a file
  diff <session> [turn] [--json]
                             print what changed in a session's folder since the last
                             commit, as a patch, or during one of the agent's turns,
                             which --json lists
  pages [session] [--json]   list what programs serve as web pages on the hub's
                             machine, for a session, or for all and below the home
                             folder: the address there, the title, the program and
                             the session. The apps show them, also from elsewhere
  notify [--json] <title> <body>
                             show a notice on every connected device; run in a
                             session, it is about that session
  notices [--json]           print notices as they arrive
  doctor [--json]            what this device and the hub know of what may be wrong:
                             the connection, each session and how the hub reads it,
                             and the latest troubles. It names devices, addresses
                             and folders, and nothing that was said. `mphd doctor`
                             checks the hub's machine
  usage [--json]             how much is left of the limits of each account the agents
                             use, and what they used by key, by list prices
  --version                  tell which version of mph this is
<session> is the number shown in `sessions`, e.g. 3
--json prints one JSON object for scripts, and notices one per line as they come:
status     {machine, sessions: <count>, needs_you, waiting: [session]}
sessions   {machine, sessions: [session]}
agents     {agents: [{agent, title, installed, version, signed_in, account,
           default_model, default_effort, models: [{id, title, detail, efforts,
           default_effort}], detail}]}, signed_in null when it does not say
history    {conversations: [{agent, id, title, cwd, used_at, session}]}, session
           null unless one has it open; with words, each also with {text, role,
           messages}, and beside them `truncated`
inbox      {machine, waiting: [screen]}
read       screen
subagents  {subagents: [{id, title, role, status, step: {kind, title, target},
           started_at, ended_at, parent}]}, status working, done, failed or
           unknown, and parent the id of the subagent that started it, or null
commands   {commands: [{name, detail}]}
model      {session, model, effort}, null what is not known
files      {path, truncated, entries: [{name, kind, size}]}, or for a file
           {path, size, text}
diff       {files: [{path, old_path, added, removed, binary, too_large, hunks}],
           turns: [{number, started_at, files}]}
pages      {pages: [{address, port, title, program, session}]}, title null when
           it has none, session null for what belongs to none
notify     {notice: notice}, the notice sent
notices    {notice: notice}, a line for each
doctor     {device: {version, protocol, system, now, way, address, ping_us}, hub,
           error}, hub the report, null when there is none and error says why
usage      {usage: [{agent, as_of, windows: [{minutes, models, used_percent,
           resets_at}]}], quotas: [{provider, name, account, plan, as_of,
           windows: [{minutes, models, left_percent, resets_at, as_of}],
           extra: [{kind, used, limit, left, unit}], seen: [{agent, as_of}]}],
           spent: [{provider, name, today: {cost, tokens, unpriced}, month,
           agents}]}, usage what Claude Code and Codex recorded themselves,
           quotas one for each account whichever agents read it, cost in US
           dollars and null when nothing has a price
where a session is {session, agent, name, title, status, cwd, repo, branch,
worktree, subagents, context: {tokens, window, percent, compact}}, its agent
null for a shell, worktree whether it has a working tree of its own, subagents
how many of them are at work and context how full its agent's is, null while
nothing tells, as window and percent are; a screen the session with
{screen, error}, and a notice {id, session, title, body}";

/// Lines of terminal shown per waiting session in `inbox`.
const INBOX_LINES: u32 = 15;
const DEFAULT_READ_LINES: u32 = 40;

/// The session this runs in, if it runs in one.
fn own_session() -> Option<String> {
    std::env::var("MPHANT_SESSION")
        .ok()
        .filter(|session| !session.is_empty())
}

struct Machine {
    name: String,
    sessions: Vec<Session>,
}

/// The next list of sessions; the hub sends the first unasked.
async fn machine(hub: &mut Connection) -> Result<Machine> {
    loop {
        if let ServerMessage::Sessions { machine, sessions } = hub.recv().await? {
            return Ok(Machine {
                name: machine,
                sessions,
            });
        }
    }
}

fn print(machine: &Machine) {
    println!("{}", machine.name);
    for s in &machine.sessions {
        // As the protocol and `--json` spell it.
        let status = serde_json::to_value(s.status).unwrap_or_default();
        print!(
            "  {} [{}] {} ({}{})",
            s.id,
            status.as_str().unwrap_or("unknown"),
            status::agent(s),
            s.name,
            if s.pinned { ", pinned" } else { "" },
        );
        if let Some(branch) = &s.branch {
            print!(" {branch}");
        }
        match &s.title {
            Some(title) => println!("  {title}"),
            None => println!(),
        }
    }
}

/// Prints the session list. With `watch`, keeps printing each update until
/// the hub goes away.
async fn sessions(watch: bool) -> Result<()> {
    let mut hub = connect().await?;
    loop {
        print(&machine(&mut hub).await?);
        if !watch {
            return Ok(());
        }
    }
}

/// What a reading found in the hub's answer. A refusal becomes an error in
/// the hub's words, and an answer of another kind an error naming it.
fn reply<T>(reading: Reply<T>) -> Result<T> {
    match reading? {
        Ok(found) => Ok(found),
        Err(refusal) => bail!(refusal),
    }
}

/// `words` without `--json`, and whether it was among them.
fn take_json<'a>(words: &[&'a str]) -> Result<(Vec<&'a str>, bool)> {
    let mut rest = Vec::with_capacity(words.len());
    let mut as_json = false;
    for &word in words {
        match word {
            "--json" if as_json => return Err(misuse("unexpected `--json`")),
            "--json" => as_json = true,
            option if option.starts_with("--") => {
                return Err(misuse(format!("unknown option `{option}`")));
            }
            _ => rest.push(word),
        }
    }
    Ok((rest, as_json))
}

/// The session numbered `id`.
async fn find(hub: &mut Connection, id: &str) -> Result<Session> {
    machine(hub)
        .await?
        .sessions
        .into_iter()
        .find(|s| s.id == id)
        .with_context(|| format!("no session `{id}`; see `mph sessions`"))
}

/// Runs a command that answers with nothing against the session `id`.
async fn run(id: &str, command: impl FnOnce(String) -> Command) -> Result<()> {
    let mut hub = connect().await?;
    let session = find(&mut hub, id).await?;
    let agent = MeantFor::in_session(&session);
    let told = hub.call_for(agent, command(session.id)).await?;
    reply(replies::done(told))
}

/// `read <session> [lines] [--json]`, given the words after `read`.
async fn read(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let (id, lines) = match *words {
        [] => return Err(misuse("missing <session>")),
        [id] => (id, DEFAULT_READ_LINES),
        [id, lines] => {
            let lines = lines
                .parse()
                .map_err(|_| misuse("lines must be a number"))?;
            (id, lines)
        }
        [_, _, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = find(&mut hub, id).await?;
    let read = Command::Read {
        session: session.id.clone(),
        lines,
    };
    let text = reply(replies::said(hub.call(read).await?))?;
    let text = text.trim_end();
    if as_json {
        println!("{}", status::screen(&session, Ok(text)));
    } else {
        println!("{text}");
    }
    Ok(())
}

/// Prints each notice as it arrives, as text or one JSON object per line,
/// until the hub goes away.
async fn notices(as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    loop {
        if let ServerMessage::Notice {
            id,
            session,
            title,
            body,
            ..
        } = hub.recv().await?
        {
            let session = session.as_deref();
            if as_json {
                println!("{}", status::notice_json(id, session, &title, &body));
            } else {
                println!("[{}] {title}: {body}", session.unwrap_or("device"));
            }
        }
    }
}

/// Shows a notice on every device, about the session this runs in if it
/// does. With `as_json`, prints it as the devices got it, with the id the
/// hub gave it.
async fn notify(title: &str, body: String, as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    let command = Command::Notify {
        title: title.to_owned(),
        body,
        session: own_session(),
    };
    if !as_json {
        reply(replies::notice_shown(hub.call(command).await?))?;
        return Ok(());
    }
    // The hub tells every device, this one included, before or after the
    // answer, which names the notice: another device's may have the same
    // words.
    let sent = hub.send(command).await?;
    let mut heard = Vec::new();
    let mut mine = None;
    loop {
        if let Some((_, notice)) = heard.iter().find(|(id, _)| Some(*id) == mine) {
            println!("{notice}");
            return Ok(());
        }
        match hub.recv().await? {
            ServerMessage::Notice {
                id,
                session,
                title,
                body,
                ..
            } => heard.push((
                id,
                status::notice_json(id, session.as_deref(), &title, &body),
            )),
            answer if answer.reply_id() == Some(sent) => {
                let shown = reply(replies::notice_shown(answer))?;
                mine = Some(shown.context("the hub did not name the notice")?);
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
        // One that cannot be read, as it just ended, leaves the others.
        let screen = replies::said(hub.call(read).await?)?;
        let screen = screen.map(|text| text.trim_end().to_owned());
        screens.push((s, screen.map_err(|refusal| refusal.message)));
    }
    if as_json {
        println!("{}", status::inbox_json(&machine, &screens));
        return Ok(());
    }
    if screens.is_empty() {
        println!("Nothing is waiting on {}.", machine.name);
    }
    for (s, screen) in &screens {
        println!("── {} · {} ({}) ──", s.id, status::agent(s), s.name);
        match screen {
            Ok(text) => println!("{text}"),
            Err(message) => println!("(cannot read: {message})"),
        }
    }
    Ok(())
}

async fn dispatch(args: &[&str]) -> Result<Option<()>> {
    match *args {
        ["login"] => login::run(None).await?,
        ["login", link] if !link.starts_with('-') => login::run(Some(link)).await?,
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
        ["new", ref rest @ ..] => open::new(rest).await?,
        ["agents", ref rest @ ..] => agents::run(rest).await?,
        ["history", ref rest @ ..] => history::run(rest).await?,
        // For the desktop apps, whose terminal surfaces run a command.
        ["attach", "--pipe", path] => tty::pipe(Path::new(path)).await?,
        ["attach", session] if !session.starts_with('-') => open::attach(session).await?,
        ["close", "--remove-worktree", id] | ["close", id, "--remove-worktree"] => {
            let command = |session| Command::CloseSession {
                session,
                remove_worktree: true,
            };
            run(id, command).await?;
        }
        ["close", id] if !id.starts_with('-') => {
            let command = |session| Command::CloseSession {
                session,
                remove_worktree: false,
            };
            run(id, command).await?;
        }
        ["rename", id, ref words @ ..] => {
            let name = (!words.is_empty()).then(|| words.join(" "));
            run(id, |session| Command::RenameSession { session, name }).await?;
        }
        ["pin", id] => run(id, |session| Command::PinSession { session, on: true }).await?,
        ["unpin", id] => run(id, |session| Command::PinSession { session, on: false }).await?,
        ["inbox"] => inbox(false).await?,
        ["inbox", "--json"] => inbox(true).await?,
        ["read", ref rest @ ..] => read(rest).await?,
        ["prompt", id, ref words @ ..] if !words.is_empty() => {
            let text = words.join(" ");
            // It is sent once, so it needs no key.
            let prompt = |session| Command::Prompt {
                session,
                text,
                key: None,
            };
            run(id, prompt).await?;
        }
        ["keys", id, ref keys @ ..] if !keys.is_empty() => {
            let keys = keys.iter().map(|k| (*k).to_owned()).collect();
            run(id, |session| Command::Keys { session, keys }).await?;
        }
        ["stop", id] => run(id, |session| Command::Stop { session }).await?,
        ["subagents", ref rest @ ..] => subagents::run(rest).await?,
        ["commands", ref rest @ ..] => commands::run(rest).await?,
        ["pages", ref rest @ ..] => pages::run(rest).await?,
        ["model", ref rest @ ..] => model::run(rest).await?,
        ["files", ref rest @ ..] => files::files(rest).await?,
        ["diff", ref rest @ ..] => files::diff(rest).await?,
        ["notify", "--json"] => return Err(misuse("missing <title>")),
        ["notify", "--json", title, ref words @ ..] => notify(title, words.join(" "), true).await?,
        ["notify", title, ref words @ ..] => notify(title, words.join(" "), false).await?,
        ["notices"] => notices(false).await?,
        ["notices", "--json"] => notices(true).await?,
        ["usage"] => windows::run(false).await?,
        ["usage", "--json"] => windows::run(true).await?,
        ["doctor", ref rest @ ..] => doctor::run(rest).await?,
        // For the harness's own hooks; what went wrong is nobody's concern.
        ["hook", "claude", ..] => {
            hook::claude();
        }
        ["hook", "omp" | "pi", ..] => {
            hook::pieces();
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
    if let ["--version" | "-V" | "version"] = args[..] {
        println!("mph {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let done = dispatch(&args).await;
    match done {
        Ok(Some(())) => ExitCode::SUCCESS,
        Ok(None) => {
            eprint!("{}", explain::explain(USAGE, &args, None));
            ExitCode::from(2)
        }
        Err(e) => match e.downcast_ref::<Misuse>() {
            Some(Misuse(reason)) => {
                eprint!("{}", explain::explain(USAGE, &args, Some(reason)));
                ExitCode::from(2)
            }
            None => {
                eprintln!("mph: {e:#}");
                ExitCode::FAILURE
            }
        },
    }
}
