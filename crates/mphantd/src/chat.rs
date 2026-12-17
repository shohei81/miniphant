//! Bot conversations. The hub owns each bot's conversation: it keeps the
//! messages, takes what the user says from any device, and has the bot's
//! engine answer one message at a time. Clients only show it.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_protocol::{ChatMessage, Mark, ProblemKind, Role, ServerMessage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::futures::Notified;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::acp::{self, Incoming};
use crate::bots::{self, Asking, Definition, Engine, Trust};
use crate::problem::{self, Cause, Record, Subject, Trouble, Turn, failure};
use crate::{Hub, Verdict, handover, provider, remote, seen, store};

/// An engine nobody talks to is stopped after this long. Its conversation
/// continues when the next message starts it again.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// A message that is still being written is shown again at most this often.
pub(crate) const FLUSH: Duration = Duration::from_millis(100);
/// How long an engine has to wind down after being told to stop.
const STOP_GRACE: Duration = Duration::from_secs(10);
const MAX_SAY_CHARS: usize = 20_000;
const MAX_HISTORY: usize = 500;
/// How long a voice call waits for work it handed to the engine.
const HAND_OVER_WAIT: Duration = Duration::from_secs(10 * 60);
/// Lines of voice calls kept for the engine's next turn.
const MAX_HEARD_LINES: usize = 60;
/// Shown for speech on a call that could not be written down.
const INAUDIBLE: &str = "(inaudible)";

/// A bot's conversation while the hub runs.
pub(crate) struct Chat {
    jobs: mpsc::UnboundedSender<Job>,
    stop: Arc<Notify>,
    state: Arc<Mutex<State>>,
}

pub(crate) struct State {
    next_seq: u64,
    /// Messages still being written; they are not in the file yet.
    live: Vec<ChatMessage>,
    /// What was said on voice calls since the engine last took a turn.
    heard: Vec<String>,
}

enum Job {
    /// Answer the message `seq`. `answer` also gets what the bot said.
    Turn {
        seq: u64,
        text: String,
        answer: Option<oneshot::Sender<String>>,
    },
    /// Start the conversation over.
    Reset,
    /// The bot's definition was edited: see whether another engine answers
    /// from here on.
    Refresh,
}

/// What answers for a bot, as far as the user chose it. Kept in the bot's
/// `engine.json` after every look, to notice when it is no longer the same.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Label {
    engine: String,
    /// The model, where the hub is what calls it. A harness has its own
    /// model settings, which the hub neither sets nor sees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

impl Label {
    fn of(bot: &Definition) -> Self {
        Self {
            engine: bot.engine_name.clone(),
            model: match &bot.engine {
                Engine::Provider { model, .. } => Some(model.clone()),
                // A saved agent is named by its id.
                Engine::Remote {
                    agent_id, model, ..
                } => agent_id.clone().or_else(|| model.clone()),
                Engine::Harness { .. } => None,
            },
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join("engine.json")
    }

    /// The label of what answered last, if anything did.
    fn last(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(Self::path(dir)).ok()?).ok()
    }

    /// The engine as people call it, with the model where one was chosen.
    fn spoken(&self) -> String {
        let engine = bots::spoken(&self.engine);
        match &self.model {
            Some(model) => format!("{engine} ({model})"),
            None => engine.to_owned(),
        }
    }
}

/// Whether the bot was edited to be answered by something else than what
/// answered it last.
pub(crate) fn engine_differs(bot: &Definition) -> bool {
    Label::last(&bot.dir).is_some_and(|last| last != Label::of(bot))
}

/// A started engine.
pub(crate) enum Running {
    Harness {
        made_for: (Engine, PathBuf),
        agent: Box<acp::Agent>,
        session: String,
        /// The session has not been told who the bot is yet.
        fresh: bool,
        /// The asking mode the session was last put in or reported.
        mode: Option<String>,
    },
    Provider {
        made_for: Engine,
        model: provider::Model,
    },
    Remote {
        made_for: Engine,
        agent: remote::Agent,
    },
}

pub(crate) fn log_path(dir: &Path) -> PathBuf {
    dir.join("chat.jsonl")
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The finished messages of a conversation, oldest first.
fn stored(dir: &Path) -> Result<Vec<ChatMessage>> {
    let path = log_path(dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    // A line cut short by a crash is skipped rather than fatal.
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

fn append(dir: &Path, message: &ChatMessage) -> Result<()> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(log_path(dir))?
        .write_all(line.as_bytes())?;
    Ok(())
}

/// A new message at the end of the conversation.
fn compose(state: &Mutex<State>, role: Role, text: &str, done: bool) -> ChatMessage {
    let mut state = state.lock().expect("chat lock");
    state.next_seq += 1;
    ChatMessage {
        seq: state.next_seq,
        at: now(),
        role,
        text: text.to_owned(),
        done,
        failed: false,
        problem: None,
        mark: None,
    }
}

/// Collects what the bot produces during one turn and shows it as chat
/// messages: text grows in place, and each action gets a line of its own.
pub(crate) struct Reply<'a> {
    hub: &'a Hub,
    bot: &'a Definition,
    state: &'a Mutex<State>,
    text: Option<ChatMessage>,
    /// Actions that have not finished, by the engine's id for them.
    actions: Vec<(String, ChatMessage)>,
    shown: Instant,
    dirty: bool,
    /// Everything the bot wrote in words during this turn.
    said: String,
    /// The user's message while they are still speaking on a call.
    speaking: Option<ChatMessage>,
    /// The action that failed, while the bot has said nothing since.
    failed: Option<String>,
    /// What the bot was writing when its engine failed, if it only said
    /// the error: the problem takes its place.
    echo: Option<ChatMessage>,
    /// The actions the user denied during this turn, by the engine's id
    /// for them, with their titles.
    denied: Vec<(String, String)>,
}

impl<'a> Reply<'a> {
    pub(crate) fn new(hub: &'a Hub, bot: &'a Definition, state: &'a Mutex<State>) -> Self {
        Self {
            hub,
            bot,
            state,
            text: None,
            actions: Vec::new(),
            shown: Instant::now(),
            dirty: false,
            said: String::new(),
            speaking: None,
            failed: None,
            echo: None,
            denied: Vec::new(),
        }
    }

    /// Marks the place of what the user is saying right now, so it stays
    /// ahead of the bot's answer once its words are known.
    pub(crate) fn user_speaking(&mut self) {
        if self.speaking.is_none() {
            let message = self.message(Role::User, "…", false);
            self.show(&message);
            self.speaking = Some(message);
        }
    }

    /// Shows what the user said aloud, and keeps it for the engine.
    pub(crate) fn user(&mut self, text: &str) {
        let text = text.trim();
        let mut message = match self.speaking.take() {
            Some(message) => message,
            None if text.is_empty() => return,
            None => self.message(Role::User, "", true),
        };
        message.text = if text.is_empty() { INAUDIBLE } else { text }.to_owned();
        message.done = true;
        self.show(&message);
        if !text.is_empty() {
            self.hear(format!("User: {text}"));
        }
    }

    /// Keeps a line of a voice call to tell the engine about later.
    pub(crate) fn hear(&self, line: String) {
        let mut state = self.state.lock().expect("chat lock");
        if state.heard.len() == MAX_HEARD_LINES {
            state.heard.remove(0);
        }
        state.heard.push(line);
    }

    fn message(&self, role: Role, text: &str, done: bool) -> ChatMessage {
        compose(self.state, role, text, done)
    }

    fn show(&self, message: &ChatMessage) {
        self.hub
            .show(&self.bot.name, &self.bot.dir, self.state, message);
    }

    /// Whether text arrived that clients have not seen.
    pub(crate) fn dirty(&self) -> bool {
        self.dirty
    }

    pub(crate) fn flush(&mut self) {
        if self.dirty
            && let Some(message) = &self.text
        {
            self.show(message);
        }
        self.dirty = false;
        self.shown = Instant::now();
    }

    /// Adds to the message the bot is writing.
    pub(crate) fn text(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        self.said.push_str(chunk);
        self.failed = None;
        match &mut self.text {
            Some(message) => message.text.push_str(chunk),
            None => self.text = Some(self.message(Role::Bot, chunk, false)),
        }
        self.dirty = true;
        if self.shown.elapsed() >= FLUSH {
            self.flush();
        }
    }

    /// Ends the message the bot is writing; later text starts a new one.
    pub(crate) fn close_text(&mut self) {
        if let Some(mut message) = self.text.take() {
            message.done = true;
            self.show(&message);
        }
        self.dirty = false;
    }

    /// The title of an action that has not finished.
    pub(crate) fn action_title(&self, id: &str) -> Option<&str> {
        let (_, message) = self.actions.iter().find(|(known, _)| known == id)?;
        Some(&message.text)
    }

    /// Starts or updates the line for something the bot does. `status` is
    /// ACP's: `completed` and `failed` end it.
    pub(crate) fn action(&mut self, id: &str, title: Option<&str>, status: Option<&str>) {
        // What the engine says about it after the user denied it changes
        // nothing: its line is the user's decision.
        if self.denied.iter().any(|(known, _)| known == id) {
            return;
        }
        self.close_text();
        let at = match self.actions.iter().position(|(known, _)| known == id) {
            Some(at) => at,
            None => {
                let message = self.message(Role::Action, "Working", false);
                self.actions.push((id.to_owned(), message));
                self.actions.len() - 1
            }
        };
        let message = &mut self.actions[at].1;
        if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) {
            message.text = title.to_owned();
        }
        message.failed = status == Some("failed");
        message.done = matches!(status, Some("completed" | "failed"));
        if message.done {
            let (_, message) = self.actions.remove(at);
            self.failed = message.failed.then(|| message.text.clone());
            self.show(&message);
        } else {
            self.show(&self.actions[at].1);
        }
    }

    /// Shows that the user denied the action `id`, titled `title`: its line
    /// says so and is done, and it is not a failure of the bot's.
    pub(crate) fn deny(&mut self, id: &str, title: &str) {
        self.close_text();
        let mut message = match self.actions.iter().position(|(known, _)| known == id) {
            Some(at) => self.actions.remove(at).1,
            None => self.message(Role::Action, "", true),
        };
        message.text = format!("You denied {title}");
        message.done = true;
        message.failed = false;
        message.mark = Some(Mark::Denied);
        self.show(&message);
        self.denied.push((id.to_owned(), title.to_owned()));
    }

    /// Whether the user denied anything the bot wanted to do this turn.
    pub(crate) fn denied(&self) -> bool {
        !self.denied.is_empty()
    }

    /// The id and title of the one action still open that calls the tool
    /// `tool`, titled `tool` or `tool: …` as omp titles its calls.
    pub(crate) fn open_call(&self, tool: &str) -> Option<(String, String)> {
        let mut open = self.actions.iter().filter(|(_, message)| {
            let rest = message.text.strip_prefix(tool);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(": "))
        });
        match (open.next(), open.next()) {
            (Some((id, message)), None) => Some((id.clone(), message.text.clone())),
            _ => None,
        }
    }

    /// Takes back the message the bot is writing when it only repeats
    /// `error`: some harnesses say their error as a message before they fail
    /// the turn with it (claude-agent-acp on a usage limit). The problem
    /// then takes that message's place instead of following it.
    pub(crate) fn take_echo(&mut self, error: &str) {
        let Some(message) = &self.text else {
            return;
        };
        let text = message.text.trim();
        if text.is_empty() || !error.contains(text) {
            return;
        }
        if let Some(at) = self.said.rfind(text) {
            self.said.truncate(at);
        }
        self.echo = self.text.take();
        self.dirty = false;
    }

    /// Says why the bot could not go on, in the sentence for that kind of
    /// trouble, and returns the sentence. `turn` is what failed, when the
    /// trouble ended a turn.
    pub(crate) fn problem(
        &mut self,
        trouble: &Trouble,
        subject: &Subject,
        turn: Option<Turn>,
    ) -> String {
        self.close_text();
        let (name, dir) = (&self.bot.name, &self.bot.dir);
        let instead = self.echo.take();
        self.hub
            .post_problem_as(name, dir, self.state, trouble, subject, turn, instead)
    }

    /// Ends everything still open, however the turn ended.
    pub(crate) fn finish(&mut self) {
        self.close_text();
        if self.speaking.is_some() {
            self.user("");
        }
        for (_, mut message) in std::mem::take(&mut self.actions) {
            message.done = true;
            self.show(&message);
        }
    }
}

/// What a permission request is about, for the user to judge.
fn describe(params: &Value, reply: &Reply, inputs: &HashMap<String, Value>) -> (String, String) {
    let call = &params["toolCall"];
    let id = call["toolCallId"].as_str().unwrap_or_default();
    let title = call["title"]
        .as_str()
        .or_else(|| reply.action_title(id))
        .unwrap_or("Use a tool")
        .to_owned();
    let input = match &call["rawInput"] {
        Value::Null => inputs.get(id).unwrap_or(&Value::Null),
        given => given,
    };
    (title, shown(input))
}

/// What a tool call is given, for the user to read.
fn shown(input: &Value) -> String {
    match input {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        input => serde_json::to_string_pretty(input).unwrap_or_default(),
    }
}

impl Hub {
    /// Sends a message of a conversation to every device, and keeps it:
    /// in memory while it is being written, in the file once it is done.
    fn show(&self, bot: &str, dir: &Path, state: &Mutex<State>, message: &ChatMessage) {
        {
            let mut state = state.lock().expect("chat lock");
            state.live.retain(|m| m.seq != message.seq);
            if !message.done {
                state.live.push(message.clone());
            }
        }
        if message.done
            && let Err(e) = append(dir, message)
        {
            eprintln!("mphd: cannot keep the chat of `{bot}`: {e:#}");
        }
        let json = serde_json::to_string(&ServerMessage::Chat {
            bot: bot.to_owned(),
            message: message.clone(),
        })
        .expect("chat messages serialize");
        // No receivers only means no device is connected right now.
        let _ = self.events.send(json.into());
    }

    /// Writes a problem into the conversation of the bot `bot` in `dir`: the
    /// sentence for its kind in the chat, the detail in the bot's log.
    /// Returns the sentence.
    pub(crate) fn post_problem(
        &self,
        bot: &str,
        dir: &Path,
        state: &Mutex<State>,
        trouble: &Trouble,
        subject: &Subject,
        turn: Option<Turn>,
    ) -> String {
        self.post_problem_as(bot, dir, state, trouble, subject, turn, None)
    }

    /// Like [`post_problem`](Self::post_problem), in the place of the
    /// message `instead` when given: devices replace it, as a message with
    /// a known `seq`.
    #[allow(clippy::too_many_arguments)]
    fn post_problem_as(
        &self,
        bot: &str,
        dir: &Path,
        state: &Mutex<State>,
        trouble: &Trouble,
        subject: &Subject,
        turn: Option<Turn>,
        instead: Option<ChatMessage>,
    ) -> String {
        let (text, problem) = problem::describe(trouble.kind, subject);
        let mut message = match instead {
            Some(mut message) => {
                message.role = Role::Problem;
                message.text = text.clone();
                message.done = true;
                message
            }
            None => compose(state, Role::Problem, &text, true),
        };
        message.problem = Some(problem);
        let record = Record {
            seq: message.seq,
            at: message.at,
            kind: trouble.kind,
            detail: trouble.detail.clone(),
            turn,
        };
        // Kept first, so the details are there when the message arrives.
        if let Err(e) = problem::keep(dir, record) {
            eprintln!("mphd: cannot keep the details of a problem of `{bot}`: {e:#}");
        }
        self.show(bot, dir, state, &message);
        text
    }

    /// Notices that the bot is no longer answered by what answered it last.
    /// The old engine's own memory of the conversation is dropped, since
    /// the new one cannot read it and starts from the transcript instead,
    /// and the chat gets one line saying who answers now. Returns whether
    /// the engine changed.
    fn engine_change(&self, bot: &Definition, state: &Mutex<State>) -> Result<bool> {
        let now = Label::of(bot);
        let last = Label::last(&bot.dir);
        if last.as_ref() == Some(&now) {
            return Ok(false);
        }
        let changed = last.is_some();
        if changed {
            bot.unbind()?;
            provider::forget(bot)?;
        }
        store::write_private(&Label::path(&bot.dir), &serde_json::to_vec(&now)?)?;
        // A conversation that has not begun has nothing to mark.
        if changed && !stored(&bot.dir)?.is_empty() {
            let text = format!("Now answered by {}.", now.spoken());
            let mut line = compose(state, Role::Action, &text, true);
            line.mark = Some(Mark::EngineChanged);
            self.show(&bot.name, &bot.dir, state, &line);
        }
        Ok(changed)
    }

    /// Has the bot's conversation look at its definition again, after an
    /// edit that may have changed the engine.
    pub(crate) fn engine_edited(self: &Arc<Self>, bot: &Definition) -> Result<()> {
        // A worker that is gone belongs to a bot that is being removed.
        let _ = self.chat(bot)?.jobs.send(Job::Refresh);
        Ok(())
    }

    /// Tells every device that the message `seq` has been answered.
    fn answered(&self, bot: &str, seq: u64) {
        let answered = serde_json::to_string(&ServerMessage::Answered {
            bot: bot.to_owned(),
            seq,
        })
        .expect("events serialize");
        let _ = self.events.send(answered.into());
    }

    fn set_busy(&self, bot: &str, busy: bool) {
        {
            let mut all = self.busy.lock().expect("busy lock");
            if busy {
                all.insert(bot.to_owned());
            } else {
                all.remove(bot);
            }
        }
        self.publish_bots();
    }

    pub(crate) fn is_busy(&self, bot: &str) -> bool {
        self.busy.lock().expect("busy lock").contains(bot)
    }

    /// The bot's conversation, with a worker that answers what is said.
    fn chat(self: &Arc<Self>, bot: &Definition) -> Result<Arc<Chat>> {
        let mut chats = self.chats.lock().expect("chats lock");
        if let Some(chat) = chats.get(&bot.name) {
            return Ok(chat.clone());
        }
        let next_seq = stored(&bot.dir)?.last().map_or(0, |m| m.seq);
        let (jobs, queue) = mpsc::unbounded_channel();
        let chat = Arc::new(Chat {
            jobs,
            stop: Arc::new(Notify::new()),
            state: Arc::new(Mutex::new(State {
                next_seq,
                live: Vec::new(),
                heard: Vec::new(),
            })),
        });
        chats.insert(bot.name.clone(), chat.clone());
        // The worker must not hold the queue's sender, or it would never
        // see the conversation being dropped.
        tokio::spawn(self.clone().work(
            bot.name.clone(),
            queue,
            chat.stop.clone(),
            chat.state.clone(),
        ));
        Ok(chat)
    }

    /// Adds a message to the bot's conversation and has the bot answer it.
    /// `prompt` is what the engine is given when that is more than the
    /// message shown.
    pub(crate) fn say(
        self: &Arc<Self>,
        bot: &str,
        role: Role,
        text: &str,
        prompt: Option<&str>,
    ) -> Result<()> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_SAY_CHARS {
            bail!("a message has 1 to {MAX_SAY_CHARS} characters");
        }
        let bot = bots::load(&self.config.home, bot)?;
        let chat = self.chat(&bot)?;
        let message = compose(&chat.state, role, text, true);
        self.show(&bot.name, &bot.dir, &chat.state, &message);
        chat.jobs
            .send(Job::Turn {
                seq: message.seq,
                text: prompt.unwrap_or(text).to_owned(),
                answer: None,
            })
            .ok()
            .context("the bot was removed")
    }

    /// The bot's conversation, for a voice call to write into.
    pub(crate) fn call_state(self: &Arc<Self>, bot: &Definition) -> Result<Arc<Mutex<State>>> {
        Ok(self.chat(bot)?.state.clone())
    }

    /// Adds a line about what happened to the bot's conversation, e.g. that
    /// the user took over its browser. The bot does not answer it.
    pub(crate) fn note(self: &Arc<Self>, bot: &Definition, text: &str) -> Result<()> {
        let chat = self.chat(bot)?;
        let line = compose(&chat.state, Role::Action, text, true);
        self.show(&bot.name, &bot.dir, &chat.state, &line);
        Ok(())
    }

    /// Hands a task from a voice call to the bot's engine and waits for
    /// what it answers. The work shows in the chat like any other turn.
    pub(crate) async fn hand_over(
        self: &Arc<Self>,
        bot: &Definition,
        task: &str,
    ) -> Result<String> {
        let task = task.trim();
        if task.is_empty() || task.chars().count() > MAX_SAY_CHARS {
            bail!("a task has 1 to {MAX_SAY_CHARS} characters");
        }
        let chat = self.chat(bot)?;
        let shown = format!("From the call: {task}");
        let message = compose(&chat.state, Role::Action, &shown, true);
        self.show(&bot.name, &bot.dir, &chat.state, &message);
        let (answer, answered) = oneshot::channel();
        chat.jobs
            .send(Job::Turn {
                seq: message.seq,
                text: task.to_owned(),
                answer: Some(answer),
            })
            .ok()
            .context("the bot was removed")?;
        match timeout(HAND_OVER_WAIT, answered).await {
            Ok(Ok(said)) if said.trim().is_empty() => {
                Ok("Done; there was nothing to report.".to_owned())
            }
            Ok(Ok(said)) => Ok(said),
            Ok(Err(_)) => bail!("the bot was removed"),
            // The work goes on; only the caller stops waiting.
            Err(_) => Ok(
                "This is taking long. It keeps running and the result will be in the chat."
                    .to_owned(),
            ),
        }
    }

    /// The `seq` of the newest message in the bot's conversation, including
    /// one being written; 0 for none.
    pub(crate) fn latest_seq(&self, bot: &Definition) -> Result<u64> {
        if let Some(chat) = self.chats.lock().expect("chats lock").get(&bot.name) {
            return Ok(chat.state.lock().expect("chat lock").next_seq);
        }
        Ok(stored(&bot.dir)?.last().map_or(0, |m| m.seq))
    }

    /// The last `limit` messages, including the ones being written.
    pub(crate) fn history(&self, bot: &str, limit: usize) -> Result<Vec<ChatMessage>> {
        let bot = bots::load(&self.config.home, bot)?;
        let mut messages = stored(&bot.dir)?;
        if let Some(chat) = self.chats.lock().expect("chats lock").get(&bot.name) {
            messages.extend(chat.state.lock().expect("chat lock").live.iter().cloned());
        }
        messages.sort_by_key(|m| m.seq);
        let limit = limit.min(MAX_HISTORY);
        Ok(messages.split_off(messages.len().saturating_sub(limit)))
    }

    /// Has the bot answer again the message that ended in a problem, and
    /// returns the `seq` of the message it is answering. `problem` is the
    /// problem message, or `None` for the latest. While that problem is
    /// still the end of the conversation the answer simply follows it;
    /// after anything else was said, the original message is repeated at
    /// the end first, so the answer stands below what it answers.
    pub(crate) fn retry(self: &Arc<Self>, bot: &str, problem: Option<u64>) -> Result<u64> {
        let bot = bots::load(&self.config.home, bot)?;
        let record = problem::find(&bot.dir, problem)?;
        let turn = record
            .turn
            .context("that problem did not end a message, so there is nothing to send again")?;
        let chat = self.chat(&bot)?;
        let kept = stored(&bot.dir)?;
        let writing = !chat.state.lock().expect("chat lock").live.is_empty();
        let at_the_end = kept.last().map(|m| m.seq) == Some(record.seq) && !writing;
        let seq = if at_the_end {
            if self.is_busy(&bot.name) {
                bail!("the bot is already working on it");
            }
            turn.seq
        } else {
            let original = kept
                .iter()
                .find(|m| m.seq == turn.seq)
                .context("the message that failed is no longer in the conversation")?;
            let again = compose(&chat.state, original.role, &original.text, true);
            self.show(&bot.name, &bot.dir, &chat.state, &again);
            again.seq
        };
        chat.jobs
            .send(Job::Turn {
                seq,
                text: turn.prompt,
                answer: None,
            })
            .ok()
            .context("the bot was removed")?;
        Ok(seq)
    }

    /// The detail the hub kept for a problem message, or for the latest.
    pub(crate) fn problem_detail(&self, bot: &str, problem: Option<u64>) -> Result<String> {
        let bot = bots::load(&self.config.home, bot)?;
        Ok(problem::find(&bot.dir, problem)?.detail)
    }

    /// Writes into the bot's conversation why a voice call failed, and
    /// returns the sentence for whoever is on the call.
    pub(crate) fn call_problem(
        self: &Arc<Self>,
        bot: &Definition,
        subject: &Subject,
        error: &anyhow::Error,
    ) -> String {
        let trouble = Trouble::of(error);
        match self.chat(bot) {
            Ok(chat) => {
                self.post_problem(&bot.name, &bot.dir, &chat.state, &trouble, subject, None)
            }
            Err(_) => problem::describe(trouble.kind, subject).0,
        }
    }

    /// Interrupts the turn in progress, if there is one.
    pub(crate) fn stop_bot(&self, bot: &str) -> Result<()> {
        bots::load(&self.config.home, bot)?;
        if let Some(chat) = self.chats.lock().expect("chats lock").get(bot) {
            // Only a turn that is waiting right now hears this; nothing is
            // kept for the next one.
            chat.stop.notify_waiters();
        }
        Ok(())
    }

    /// Stops the bot and starts its conversation over.
    pub(crate) fn new_chat(self: &Arc<Self>, bot: &str) -> Result<()> {
        let bot = bots::load(&self.config.home, bot)?;
        let chat = self.chat(&bot)?;
        chat.stop.notify_waiters();
        chat.jobs
            .send(Job::Reset)
            .ok()
            .context("the bot was removed")
    }

    /// Ends the bot's worker and engine. For a bot that is being removed.
    pub(crate) fn drop_chat(&self, bot: &str) {
        if let Some(chat) = self.chats.lock().expect("chats lock").remove(bot) {
            chat.stop.notify_waiters();
        }
        self.busy.lock().expect("busy lock").remove(bot);
    }

    fn reset(&self, name: &str, state: &Mutex<State>) -> Result<()> {
        let bot = bots::load(&self.config.home, name)?;
        bot.unbind()?;
        provider::forget(&bot)?;
        problem::clear(&bot.dir)?;
        // The new conversation has not been seen.
        seen::forget(&bot.dir)?;
        // The old conversation is kept for the user, out of the way.
        let log = log_path(&bot.dir);
        if log.exists() {
            let archive = bot.dir.join("chats");
            fs::create_dir_all(&archive)?;
            fs::rename(&log, archive.join(format!("{}.jsonl", now())))?;
        }
        state.lock().expect("chat lock").live.clear();
        let json = serde_json::to_string(&ServerMessage::Cleared {
            bot: name.to_owned(),
        })?;
        let _ = self.events.send(json.into());
        Ok(())
    }

    /// Answers a conversation's messages in order until it is dropped.
    async fn work(
        self: Arc<Self>,
        name: String,
        mut queue: mpsc::UnboundedReceiver<Job>,
        stop: Arc<Notify>,
        state: Arc<Mutex<State>>,
    ) {
        let mut running: Option<Running> = None;
        // A job taken off the queue while looking at what follows a stop.
        let mut next: Option<Job> = None;
        loop {
            let job = match next.take() {
                Some(job) => job,
                None => tokio::select! {
                    job = queue.recv() => match job {
                        Some(job) => job,
                        None => return,
                    },
                    () = sleep(IDLE), if running.is_some() => {
                        running = None;
                        continue;
                    }
                },
            };
            let (seq, mut text, answer) = match job {
                Job::Turn { seq, text, answer } => (seq, text, answer),
                Job::Reset => {
                    running = None;
                    if let Err(e) = self.reset(&name, &state) {
                        eprintln!("mphd: cannot start over with `{name}`: {e:#}");
                    }
                    continue;
                }
                Job::Refresh => {
                    let changed = bots::load(&self.config.home, &name)
                        .and_then(|bot| self.engine_change(&bot, &state));
                    match changed {
                        Ok(true) => running = None,
                        Ok(false) => {}
                        Err(e) => eprintln!("mphd: bot `{name}`: {e:#}"),
                    }
                    continue;
                }
            };
            // The definition is read for every turn, so edits to the bot's
            // files apply to the next message.
            let bot = match bots::load(&self.config.home, &name) {
                Ok(bot) => bot,
                Err(e) => {
                    let dir = self.config.home.join("bots").join(&name);
                    // A bot that is gone has nobody to tell.
                    if !dir.is_dir() {
                        eprintln!("mphd: bot `{name}`: {e:#}");
                        continue;
                    }
                    // Its files were edited into something that cannot answer.
                    let subject = Subject {
                        who: "The bot".to_owned(),
                        voice: false,
                        secret: None,
                    };
                    let turn = Some(Turn { seq, prompt: text });
                    let sentence =
                        self.post_problem(&name, &dir, &state, &Trouble::of(&e), &subject, turn);
                    if let Some(answer) = answer {
                        let _ = answer.send(format!("error: {sentence}"));
                    }
                    self.answered(&name, seq);
                    continue;
                }
            };
            // An edit by hand may have changed the engine since the last turn.
            match self.engine_change(&bot, &state) {
                Ok(true) => running = None,
                Ok(false) => {}
                Err(e) => eprintln!("mphd: bot `{name}`: {e:#}"),
            }
            // What was said on a voice call never went through the engine.
            let heard = std::mem::take(&mut state.lock().expect("chat lock").heard);
            let heard = (!heard.is_empty()).then(|| {
                format!(
                    "(Since your last message here you were on a voice call with the user. \
                     What was said:\n{}\n)",
                    heard.join("\n")
                )
            });
            self.set_busy(&name, true);
            let mut reply = Reply::new(&self, &bot, &state);
            let stopped = stop.notified();
            tokio::pin!(stopped);
            // From here on a stop request reaches this turn.
            stopped.as_mut().enable();
            let outcome = self
                .turn(
                    &bot,
                    &mut running,
                    seq,
                    heard.as_deref(),
                    &text,
                    stopped,
                    &mut reply,
                )
                .await;
            // Trying again gives the engine all of it once more.
            if let Some(heard) = heard {
                text = format!("{heard}\n\n{text}");
            }
            if let Err(e) = &outcome {
                reply.take_echo(&format!("{e:#}"));
            }
            reply.finish();
            let mut said = std::mem::take(&mut reply.said);
            let trouble = match outcome {
                Ok(Some(trouble)) => Some(trouble),
                Ok(None) => reply.failed.take().map(|action| {
                    let detail =
                        format!("`{action}` failed and the engine ended the turn without a reply");
                    Trouble::new(ProblemKind::Tool, detail)
                }),
                Err(e) => {
                    // Whatever state the engine is in, the next turn starts
                    // a new one.
                    running = None;
                    Some(Trouble::of(&e))
                }
            };
            // A stop that belongs to removing the bot or to starting its
            // conversation over is not news.
            let silent = trouble
                .as_ref()
                .is_some_and(|t| t.kind == ProblemKind::Stopped)
                && {
                    next = queue.try_recv().ok();
                    matches!(next, Some(Job::Reset))
                        || !self.chats.lock().expect("chats lock").contains_key(&name)
                };
            if let Some(trouble) = trouble.filter(|_| !silent) {
                let turn = Turn { seq, prompt: text };
                let sentence = reply.problem(&trouble, &bot.subject(), Some(turn));
                said = match said.trim() {
                    "" => format!("error: {sentence}"),
                    said => format!("{said}\n\n({sentence})"),
                };
            }
            // Whoever handed this over is told what the user denied when
            // the bot said nothing else.
            if said.trim().is_empty() && reply.denied() {
                let denied = reply
                    .denied
                    .iter()
                    .map(|(_, title)| format!("The user denied {title}."));
                said = denied.collect::<Vec<_>>().join("\n");
            }
            if let Some(answer) = answer {
                // Whoever handed this over may have stopped waiting.
                let _ = answer.send(said);
            }
            self.answered(&name, seq);
            self.set_busy(&name, false);
        }
    }

    /// Answers the message `seq` with the bot's engine, starting it if need
    /// be. An engine that starts with no memory of the conversation, because
    /// it is a new one or lost its own, is first told what was said so far.
    /// One that has its memory is told only what it missed: `heard`, what
    /// was said on a voice call.
    #[allow(clippy::too_many_arguments)]
    async fn turn(
        self: &Arc<Self>,
        bot: &Definition,
        running: &mut Option<Running>,
        seq: u64,
        heard: Option<&str>,
        text: &str,
        mut stopped: Pin<&mut Notified<'_>>,
        reply: &mut Reply<'_>,
    ) -> Result<Option<Trouble>> {
        let stopped_early = || Trouble::new(ProblemKind::Stopped, "stopped on request");
        // The message with what the engine has to read before it. The
        // conversation so far includes what was said on calls.
        let told = |blank: bool| -> Result<String> {
            let so_far = match blank {
                true => {
                    let mut earlier = stored(&bot.dir)?;
                    earlier.retain(|message| message.seq < seq);
                    handover::compose(&earlier)
                }
                false => None,
            };
            Ok(match so_far.as_deref().or(heard) {
                Some(before) => format!("{before}\n\n{text}"),
                None => text.to_owned(),
            })
        };
        match &bot.engine {
            Engine::Harness {
                command, asking, ..
            } => {
                let wanted = (bot.engine.clone(), bot.workdir().to_owned());
                if !matches!(running, Some(Running::Harness { made_for, .. }) if *made_for == wanted)
                {
                    *running = None;
                    let started = tokio::select! {
                        started = self.start_harness(bot, command, asking.as_ref()) => started?,
                        () = stopped.as_mut() => return Ok(Some(stopped_early())),
                    };
                    *running = Some(Running::Harness {
                        made_for: wanted,
                        agent: Box::new(started.0),
                        session: started.1,
                        fresh: started.2,
                        mode: bot.mode().map(str::to_owned),
                    });
                }
                let Some(Running::Harness {
                    agent,
                    session,
                    fresh,
                    mode,
                    ..
                }) = running
                else {
                    unreachable!("the harness was just started");
                };
                // The user may have switched modes since the last turn.
                if let Some(chosen) = bot.mode()
                    && mode.as_deref() != Some(chosen)
                {
                    agent.set_mode(session, chosen).await.with_context(|| {
                        format!(
                            "{} would not switch to its mode `{chosen}`",
                            bots::spoken(&bot.engine_name)
                        )
                    })?;
                    *mode = Some(chosen.to_owned());
                }
                let mut prompt = Vec::new();
                let text = told(*fresh)?;
                if *fresh {
                    let cli = Some(self.config.cli.as_path());
                    let who = bots::instructions(&self.config.home, bot, cli)?;
                    prompt.push(json!({"type": "text", "text": who}));
                    *fresh = false;
                }
                prompt.push(json!({"type": "text", "text": text}));
                self.prompt_harness(bot, agent, session, mode, prompt, stopped, reply)
                    .await
            }
            Engine::Provider { .. } => {
                if !matches!(running, Some(Running::Provider { made_for, .. }) if *made_for == bot.engine)
                {
                    *running = Some(Running::Provider {
                        made_for: bot.engine.clone(),
                        model: provider::Model::load(bot)?,
                    });
                }
                let Some(Running::Provider { model, .. }) = running else {
                    unreachable!("the model was just loaded");
                };
                let text = told(model.blank())?;
                // A turn that is dropped half way leaves the model's
                // context as it was before.
                tokio::select! {
                    done = model.turn(self, bot, &text, reply) => done,
                    () = stopped.as_mut() => Ok(Some(stopped_early())),
                }
            }
            Engine::Remote { .. } => {
                if !matches!(running, Some(Running::Remote { made_for, .. }) if *made_for == bot.engine)
                {
                    *running = Some(Running::Remote {
                        made_for: bot.engine.clone(),
                        agent: remote::Agent::new()?,
                    });
                }
                let Some(Running::Remote { agent, .. }) = running else {
                    unreachable!("the agent was just made");
                };
                // The agent keeps its own session; a stopped turn is
                // cancelled there too.
                tokio::select! {
                    done = agent.turn(self, bot, &told, reply) => done,
                    () = stopped.as_mut() => {
                        agent.cancel(self, bot);
                        Ok(Some(stopped_early()))
                    }
                }
            }
        }
    }

    /// Starts the bot's harness and opens its conversation there, in the
    /// mode that makes it ask before it acts where it has one.
    async fn start_harness(
        &self,
        bot: &Definition,
        command: &[String],
        asking: Option<&Asking>,
    ) -> Result<(acp::Agent, String, bool)> {
        // The harness reaches the hub as the device `bot:<name>`: through
        // the MCP server `mph mcp`, which it starts itself and speaks to on
        // that server's standard streams, or with the `mph` command line.
        self.ensure_login(bot)?;
        let bot_home = bot.dir.join(".mphant");
        let bot_home = bot_home.to_str().context("the bot's path is not UTF-8")?;
        let mut env = vec![("MPHANT_HOME", bot_home), ("MPHANT_BOT", bot.name.as_str())];
        if let Some(asking) = asking {
            env.extend(
                asking
                    .env
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str())),
            );
        }
        // How the harness learns that the hub's own MCP tools need no asking
        // of its own: the hub judges every call to them.
        let mut command = command.to_vec();
        let meta = match asking.map_or(Trust::Nothing, |asking| asking.trust) {
            Trust::Nothing => None,
            Trust::Meta(meta) => Some(serde_json::from_str::<Value>(meta)?),
            Trust::ApprovalOverlay => {
                let tools = self.tools_for_mcp(bot).await;
                let names = tools.iter().filter_map(|tool| tool["name"].as_str());
                let path = bot.dir.join(".mphant/approvals.yml");
                store::write_private(&path, bots::approval_overlay(names).as_bytes())?;
                let path = path.to_str().context("the bot's path is not UTF-8")?;
                command.extend(["--config".to_owned(), path.to_owned()]);
                None
            }
        };
        let log = bot.dir.join("engine.log");
        let forms = asking.is_some_and(|asking| asking.forms);
        #[cfg(debug_assertions)]
        let timeouts = acp::Timeouts::from_env();
        #[cfg(not(debug_assertions))]
        let timeouts = acp::Timeouts::default();
        let mut agent =
            acp::Agent::start_within(&command, bot.workdir(), &env, &log, forms, timeouts).await?;
        // A harness may start its MCP servers with an environment of its own,
        // so the server is told which login is the bot's.
        let servers = json!([{
            "name": bots::MCP_SERVER,
            "command": self.config.cli,
            "args": ["mcp"],
            "env": [{"name": "MPHANT_HOME", "value": bot_home}],
        }]);
        let (session, fresh) = agent
            .open(
                bot.session().as_deref(),
                bot.workdir(),
                &servers,
                meta.as_ref(),
            )
            .await?;
        // Every session, new or continued: a continued one may have been
        // left in another mode, and a harness may start in its own. A new
        // session that will not is not kept, so the next one is told who
        // the bot is.
        if let Some(mode) = asking.and(bot.mode()) {
            agent.set_mode(&session, mode).await.with_context(|| {
                format!(
                    "{} would not switch to its mode `{mode}`, in which it asks before acting",
                    bots::spoken(&bot.engine_name)
                )
            })?;
        }
        bot.bind(&session)?;
        Ok((agent, session, fresh))
    }

    /// Gives the harness one prompt and relays what it does until the turn
    /// ends.
    #[allow(clippy::too_many_arguments)]
    async fn prompt_harness(
        self: &Arc<Self>,
        bot: &Definition,
        agent: &mut acp::Agent,
        session: &str,
        mode: &mut Option<String>,
        prompt: Vec<Value>,
        mut stopped: Pin<&mut Notified<'_>>,
        reply: &mut Reply<'_>,
    ) -> Result<Option<Trouble>> {
        let cancel = json!({"sessionId": session});
        let sent = agent
            .send(
                "session/prompt",
                json!({"sessionId": session, "prompt": prompt}),
            )
            .await?;
        // Set once the agent was told to stop: when it must have done so.
        let mut deadline: Option<Instant> = None;
        let mut writing: Option<String> = None;
        // What each tool call was given. A permission request may name the
        // call without repeating it.
        let mut inputs: HashMap<String, Value> = HashMap::new();
        // The modes in which the harness asks before acting, and the request
        // that puts it back in one after it left them.
        let modes = bot.asking_modes();
        let mut restoring: Option<u64> = None;
        loop {
            let incoming = tokio::select! {
                incoming = agent.read() => incoming?,
                () = stopped.as_mut(), if deadline.is_none() => {
                    agent.notify("session/cancel", cancel.clone()).await?;
                    deadline = Some(Instant::now() + STOP_GRACE);
                    continue;
                }
                () = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                    let shut_down = "the engine did not stop when asked and was shut down";
                    return Err(failure(ProblemKind::Stopped, shut_down));
                }
                () = sleep(FLUSH), if reply.dirty() => {
                    reply.flush();
                    continue;
                }
            };
            if let Incoming::Update(update) = &incoming
                && let Some(now) = acp::mode_of(update)
                && !modes.is_empty()
                && mode.as_deref() != Some(now)
            {
                // Another mode that asks, e.g. Claude Code leaving plan
                // when the user approved its plan, is what the user's
                // switch shows from now on. Any other is left for the first.
                let kept = match modes.iter().any(|asking| asking == now) {
                    true => now.to_owned(),
                    false => modes[0].clone(),
                };
                if kept != now && restoring.is_none() {
                    let back = json!({"sessionId": session, "modeId": kept});
                    restoring = Some(agent.send("session/set_mode", back).await?);
                }
                if mode.as_deref() != Some(kept.as_str()) {
                    bot.set_mode(&kept)?;
                    *mode = Some(kept);
                }
            }
            match incoming {
                // A harness that will not go back is shut down with what it
                // was doing.
                Incoming::Reply { id, result } if Some(id) == restoring => {
                    restoring = None;
                    if let Err(e) = result {
                        return Err(e.context(format!(
                            "{} left the modes in which it asks before acting and would not go back to `{}`",
                            bots::spoken(&bot.engine_name),
                            modes[0]
                        )));
                    }
                }
                Incoming::Reply { id, result } if id == sent => {
                    let result = match result {
                        Ok(result) => result,
                        // An engine may answer a stop with an error.
                        Err(e) if deadline.is_some() => {
                            return Err(e.context(Cause(ProblemKind::Stopped)));
                        }
                        Err(e) => return Err(e),
                    };
                    let reason = result["stopReason"].as_str().unwrap_or_default();
                    let kind = match reason {
                        "refusal" => ProblemKind::Refused,
                        "max_tokens" | "max_turn_requests" => ProblemKind::CutShort,
                        // A harness may end the turn on a denial (Codex);
                        // that is the user's decision, not a stop.
                        "cancelled" if deadline.is_none() && reply.denied() => return Ok(None),
                        "cancelled" => ProblemKind::Stopped,
                        _ => return Ok(None),
                    };
                    let detail =
                        format!("the engine ended the turn with the stop reason `{reason}`");
                    return Ok(Some(Trouble::new(kind, detail)));
                }
                Incoming::Update(update) => match update["sessionUpdate"].as_str() {
                    Some("agent_message_chunk") => {
                        let id = update["messageId"].as_str();
                        if id.is_some() && id != writing.as_deref() {
                            reply.close_text();
                            writing = id.map(str::to_owned);
                        }
                        if let Some(chunk) = update["content"]["text"].as_str() {
                            reply.text(chunk);
                        }
                    }
                    Some("tool_call" | "tool_call_update") => {
                        if let Some(id) = update["toolCallId"].as_str() {
                            if !update["rawInput"].is_null() {
                                inputs.insert(id.to_owned(), update["rawInput"].clone());
                            }
                            reply.action(id, update["title"].as_str(), acp::step_status(&update));
                        }
                    }
                    _ => {}
                },
                Incoming::Permission { id, params } => {
                    if deadline.is_some() {
                        agent.permit(&id, None).await?;
                        continue;
                    }
                    reply.close_text();
                    let call = params["toolCall"]["toolCallId"]
                        .as_str()
                        .unwrap_or_default();
                    let (title, detail) = describe(&params, reply, &inputs);
                    let folder = Some(bot.workdir().display().to_string());
                    let verdict = tokio::select! {
                        verdict = self.ask(Some(&bot.name), title.clone(), detail, folder) => Some(verdict),
                        () = stopped.as_mut() => None,
                    };
                    match verdict {
                        Some(verdict) => {
                            let option = acp::option(&params, verdict == Verdict::Allowed);
                            agent.permit(&id, option).await?;
                            // However the harness goes on, failing the step
                            // (OpenCode) or ending the turn (Codex), the
                            // chat shows the user's decision once.
                            if verdict == Verdict::Denied {
                                reply.deny(call, &title);
                            }
                        }
                        None => {
                            agent.permit(&id, None).await?;
                            agent.notify("session/cancel", cancel.clone()).await?;
                            deadline = Some(Instant::now() + STOP_GRACE);
                        }
                    }
                }
                // The same question in a form, which names no tool call; the
                // open call of the tool it names is taken to be the one.
                Incoming::Approval { id, form } => {
                    if deadline.is_some() {
                        agent.approve(&id, &form, None).await?;
                        continue;
                    }
                    reply.close_text();
                    let (call, title) = reply
                        .open_call(&form.title)
                        .unwrap_or_else(|| (String::new(), form.title.clone()));
                    // What the call is given says more than the form, which
                    // names only the file an `edit` changes.
                    let detail = inputs
                        .get(&call)
                        .map(shown)
                        .filter(|detail| !detail.is_empty())
                        .unwrap_or_else(|| form.detail.clone());
                    let folder = Some(bot.workdir().display().to_string());
                    let asked = self.ask(Some(&bot.name), title.clone(), detail, folder);
                    let verdict = tokio::select! {
                        verdict = asked => Some(verdict),
                        () = stopped.as_mut() => None,
                    };
                    let allowed = verdict.map(|verdict| verdict == Verdict::Allowed);
                    agent.approve(&id, &form, allowed).await?;
                    match allowed {
                        Some(true) => {}
                        Some(false) => reply.deny(&call, &title),
                        None => {
                            agent.notify("session/cancel", cancel.clone()).await?;
                            deadline = Some(Instant::now() + STOP_GRACE);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Chats by bot name.
pub(crate) type Chats = Mutex<HashMap<String, Arc<Chat>>>;

impl Drop for Reply<'_> {
    /// A turn or a call that is abandoned leaves no message half written.
    fn drop(&mut self) {
        self.finish();
    }
}
