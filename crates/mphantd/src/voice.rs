//! Voice calls. A call connects the user's microphone and speaker to a
//! speech-to-speech model: the model hears the user and answers in its own
//! voice, with no text in between. The model is chosen in
//! `<home>/voice.toml`:
//!
//! ```toml
//! engine = "xai"                 # or "openai"
//! model = "grok-voice-latest"
//! voice = "eve"
//! ```
//!
//! Any provider that speaks OpenAI's Realtime protocol over a WebSocket
//! works: give `base_url` (and `key`, a vault secret's name) for one not
//! known by name, and `dialect = "xai"` if it takes its session settings the
//! way xAI does. `transcribe` names the model that writes down what the user
//! says where the provider wants one named.
//!
//! During a call the model is the bot: it gets the bot's instructions and
//! memory, the bot's tools under the usual approval rules, and one more tool
//! that hands real work to the bot's engine. What both sides say is written
//! into the bot's conversation. The hub holds the connection to the
//! provider, so the key stays in its vault and a phone only talks to the hub.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{CALL_SAMPLE_RATE, ChatMessage, ProblemKind, Role, VoiceSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;

use crate::bots::{self, Definition};
use crate::chat::Reply;
use crate::problem::{self, Kind, Subject, Trouble, failure};
use crate::vault::Vault;
use crate::{Denied, Hub, provider, store};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// A call in which nobody speaks for this long is ended, so a forgotten
/// call does not run up a bill.
const QUIET_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How often a transcript that is still growing is shown again.
const FLUSH: Duration = Duration::from_millis(100);
/// Earlier messages the voice model is told about.
const RECALLED_MESSAGES: usize = 12;
const RECALLED_CHARS: usize = 300;
/// The tool that hands work to the bot's engine.
const WORK: &str = "work";

/// Where a session's settings go differs between providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Dialect {
    Openai,
    Xai,
}

#[derive(Serialize, Deserialize)]
struct File {
    engine: String,
    model: String,
    voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transcribe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dialect: Option<Dialect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

/// Everything needed to place a call.
pub(crate) struct Line {
    url: String,
    key: Option<String>,
    dialect: Dialect,
    voice: String,
    transcribe: Option<String>,
    subject: Subject,
}

/// What a call sends to the device.
pub(crate) enum CallOut {
    /// What the bot says, as raw audio.
    Audio(Vec<u8>),
    /// The user spoke over the bot.
    Interrupted,
    Ended(Option<String>),
}

fn path(home: &Path) -> PathBuf {
    home.join("voice.toml")
}

fn load(home: &Path) -> Result<Option<File>> {
    let path = path(home);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text)
            .map(Some)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

impl File {
    /// The provider's realtime address and the vault secret with its key.
    fn provider(&self) -> Result<(String, Option<String>)> {
        // Of the providers known by name, these have a realtime voice API.
        if self.base_url.is_none() && !matches!(self.engine.as_str(), "openai" | "xai") {
            bail!(
                "`{}` has no voice model known here; use openai or xai, or give a base_url in voice.toml",
                self.engine
            );
        }
        let (base_url, key) =
            bots::provider(&self.engine, self.base_url.as_deref(), self.key.as_deref())?
                .with_context(|| format!("unknown voice provider `{}`", self.engine))?;
        let socket = match base_url.split_once("://") {
            Some(("https", rest)) => format!("wss://{rest}"),
            Some((_, rest)) => format!("ws://{rest}"),
            None => bail!("`{base_url}` is not an address"),
        };
        Ok((format!("{socket}/realtime"), key))
    }

    fn dialect(&self) -> Dialect {
        self.dialect.unwrap_or(match self.engine.as_str() {
            "xai" => Dialect::Xai,
            _ => Dialect::Openai,
        })
    }
}

pub fn settings(home: &Path) -> Result<Option<VoiceSettings>> {
    Ok(load(home)?.map(|file| VoiceSettings {
        engine: file.engine,
        model: file.model,
        voice: file.voice,
    }))
}

/// Chooses the voice model, or none. What was written into the file by
/// hand stays while the provider's name does.
pub fn set(home: &Path, voice: Option<VoiceSettings>) -> Result<()> {
    let Some(voice) = voice else {
        return match fs::remove_file(path(home)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    };
    let old = load(home)?.filter(|old| old.engine == voice.engine.trim());
    let (transcribe, dialect, base_url, key) = match old {
        Some(old) => (old.transcribe, old.dialect, old.base_url, old.key),
        None => (None, None, None, None),
    };
    let file = File {
        engine: voice.engine.trim().to_owned(),
        model: voice.model.trim().to_owned(),
        voice: voice.voice.trim().to_owned(),
        transcribe,
        dialect,
        base_url,
        key,
    };
    if file.model.is_empty() || file.voice.is_empty() {
        bail!("a voice needs a model and a voice name, e.g. `grok-voice-latest` and `eve`");
    }
    file.provider()?;
    store::write_private(&path(home), toml::to_string(&file)?.as_bytes())
}

fn chosen(home: &Path) -> Result<File> {
    load(home)?
        .context("no voice model is chosen for this machine; choose one in the voice settings")
}

/// The provider calls go to, as a problem message names it. Fails with what
/// the user has to do when none is chosen.
pub(crate) fn subject(home: &Path) -> Result<Subject> {
    let file = chosen(home)?;
    let (_, secret) = file.provider()?;
    Ok(Subject {
        who: bots::spoken(&file.engine).to_owned(),
        voice: true,
        secret,
    })
}

/// Reads the settings and the key.
pub(crate) fn line(home: &Path, vault: &Vault) -> Result<Line> {
    let subject = subject(home)?;
    let file = chosen(home)?;
    let (socket, key) = file.provider()?;
    let key = match key {
        Some(name) => Some(
            vault
                .get(&name)
                .with_context(|| format!("the vault has no usable secret `{name}`"))
                .kind(ProblemKind::KeyMissing)?,
        ),
        None => None,
    };
    let model: String = file
        .model
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect();
    Ok(Line {
        url: format!("{socket}?model={model}"),
        key,
        dialect: file.dialect(),
        voice: file.voice,
        transcribe: file.transcribe,
        subject,
    })
}

impl Line {
    pub(crate) fn subject(&self) -> &Subject {
        &self.subject
    }
}

/// Why the provider did not take the call.
fn undialled(error: WsError, key: Option<&str>) -> anyhow::Error {
    match error {
        WsError::Http(response) => {
            let status = response.status();
            let body = response
                .body()
                .as_deref()
                .map(String::from_utf8_lossy)
                .unwrap_or_default();
            let kind = problem::of_status(status.as_u16(), &body);
            let said = problem::redact(&body, key);
            failure(
                kind,
                format!("the voice provider answered {status}: {said}"),
            )
        }
        other => anyhow::Error::new(other)
            .context("cannot reach the voice provider")
            .context(problem::Cause(ProblemKind::Network)),
    }
}

/// What the voice model is told: who the bot is, how a call differs from
/// the chat, and what was said there lately.
fn instructions(hub: &Hub, bot: &Definition, recent: &[ChatMessage]) -> Result<String> {
    let mut text = bots::instructions(&hub.config.home, bot, None)?;
    let desk = if bot.engine.capabilities().shell {
        "run commands, read and write files, and take as long as it needs"
    } else {
        "think a problem through at length"
    };
    text.push_str(&format!(
        "\n## This is a voice call\n\n\
         You are talking with the user, who hears you and sees nothing. Speak \
         briefly and naturally, in the language they speak. Never read out \
         lists, Markdown, code or links.\n\n\
         Use your tools yourself for quick things. For real work, call `{WORK}`: \
         it hands the task to your full self at the desk, who can {desk}. It \
         does not hear this call, so put everything it needs into the task. \
         Say that you are on it, and when the result comes back tell the user \
         the outcome in a sentence or two; the details are in the chat.\n\n\
         When something waits for the user's approval, tell them to look at \
         their screen.\n"
    ));
    let recalled: Vec<String> = recent
        .iter()
        .filter_map(|m| {
            let who = match m.role {
                Role::User => "User",
                Role::Bot => "You",
                _ => return None,
            };
            let said: String = m.text.chars().take(RECALLED_CHARS).collect();
            Some(format!("{who}: {}", said.trim()))
        })
        .collect();
    if !recalled.is_empty() {
        text.push_str(&format!(
            "\n## The conversation so far, in the chat\n\n{}\n",
            recalled.join("\n")
        ));
    }
    Ok(text)
}

/// The bot's tools in the shape the realtime protocol wants, plus the one
/// that reaches the bot's engine.
async fn tools(hub: &Hub, bot: &Definition) -> Vec<Value> {
    let mut tools: Vec<Value> = hub
        .tools_for_models(bot)
        .await
        .into_iter()
        .map(|mut tool| {
            let mut function = tool["function"].take();
            function["type"] = json!("function");
            function
        })
        .collect();
    tools.push(json!({
        "type": "function",
        "name": WORK,
        "description": "Hand a task to your full self at the desk and get back what it answered. \
                        It does not hear the call: describe the task completely.",
        "parameters": {
            "type": "object",
            "properties": {"task": {"type": "string"}},
            "required": ["task"],
        },
    }));
    tools
}

/// The messages that set a session up. The second one may be refused
/// without harm; the first must not carry anything a provider may reject.
fn session(line: &Line, instructions: &str, tools: Vec<Value>) -> Vec<Value> {
    let format = json!({"type": "audio/pcm", "rate": CALL_SAMPLE_RATE});
    match line.dialect {
        Dialect::Openai => {
            let mut updates = vec![json!({
                "type": "session.update",
                "session": {
                    "type": "realtime",
                    "instructions": instructions,
                    "output_modalities": ["audio"],
                    "audio": {
                        "input": {"format": format, "turn_detection": {"type": "semantic_vad"}},
                        "output": {"format": format, "voice": line.voice},
                    },
                    "tools": tools,
                    "tool_choice": "auto",
                },
            })];
            if let Some(model) = &line.transcribe {
                updates.push(json!({
                    "type": "session.update",
                    "session": {
                        "type": "realtime",
                        "audio": {"input": {"transcription": {"model": model}}},
                    },
                }));
            }
            updates
        }
        Dialect::Xai => vec![json!({
            "type": "session.update",
            "session": {
                "voice": line.voice,
                "instructions": instructions,
                "turn_detection": {"type": "server_vad"},
                "tools": tools,
                "audio": {"input": {"format": format}, "output": {"format": format}},
            },
        })],
    }
}

impl Line {
    /// Whether the provider writes down what the user says.
    fn transcribes(&self) -> bool {
        self.dialect == Dialect::Xai || self.transcribe.is_some()
    }
}

/// Runs a call until the provider or the silence ends it, and says why.
/// Dropping it hangs up. `mic` carries what the device hears.
pub(crate) async fn call(
    hub: Arc<Hub>,
    bot: Definition,
    line: Line,
    mut mic: mpsc::Receiver<Vec<u8>>,
    out: mpsc::Sender<CallOut>,
) -> Result<String> {
    let mut request = line
        .url
        .as_str()
        .into_client_request()
        .context("the voice provider's address is not valid")?;
    if let Some(key) = &line.key {
        let bearer = format!("Bearer {key}")
            .parse()
            .ok()
            .context("the API key cannot be sent as a header")?;
        request.headers_mut().insert(AUTHORIZATION, bearer);
    }
    let (socket, _) = timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
        .await
        .context("the voice provider did not answer in time")
        .kind(ProblemKind::Network)?
        .map_err(|e| undialled(e, line.key.as_deref()))?;
    let (mut sink, mut source) = socket.split();

    let state = hub.call_state(&bot)?;
    let recent = hub.history(&bot.name, RECALLED_MESSAGES)?;
    let told = instructions(&hub, &bot, &recent)?;
    for update in session(&line, &told, tools(&hub, &bot).await) {
        sink.send(Message::text(update.to_string())).await?;
    }

    let mut reply = Reply::new(&hub, &bot, &state);
    // Tool calls under way, and how many results the provider still waits for.
    let mut running: JoinSet<(String, Result<String>)> = JoinSet::new();
    let mut owed = 0usize;
    let mut quiet_since = Instant::now();
    let ended = loop {
        tokio::select! {
            heard = mic.recv() => {
                // The device is gone; whoever dropped it tells the user.
                let Some(heard) = heard else { break String::new() };
                let append = json!({"type": "input_audio_buffer.append", "audio": BASE64.encode(heard)});
                sink.send(Message::text(append.to_string())).await?;
            }
            message = source.next() => {
                let text = match message {
                    None | Some(Ok(Message::Close(_))) => break "the voice provider ended the call".to_owned(),
                    Some(Err(e)) => {
                        return Err(anyhow::Error::new(e).context("the connection to the voice provider failed"));
                    }
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(_)) => continue,
                };
                let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
                match event["type"].as_str() {
                    Some("response.output_audio.delta" | "response.audio.delta") => {
                        if let Some(audio) = event["delta"].as_str().and_then(|a| BASE64.decode(a).ok())
                            && out.send(CallOut::Audio(audio)).await.is_err()
                        {
                            break String::new();
                        }
                    }
                    Some("input_audio_buffer.speech_started") => {
                        quiet_since = Instant::now();
                        // Whatever the bot was saying is cut off here.
                        reply.close_text();
                        if line.transcribes() {
                            reply.user_speaking();
                        }
                        if out.send(CallOut::Interrupted).await.is_err() {
                            break String::new();
                        }
                    }
                    Some("conversation.item.input_audio_transcription.completed") => {
                        reply.user(event["transcript"].as_str().unwrap_or_default());
                    }
                    Some("response.output_audio_transcript.delta" | "response.audio_transcript.delta") => {
                        reply.text(event["delta"].as_str().unwrap_or_default());
                    }
                    Some("response.output_audio_transcript.done" | "response.audio_transcript.done") => {
                        quiet_since = Instant::now();
                        if let Some(said) = event["transcript"].as_str().filter(|s| !s.trim().is_empty()) {
                            reply.hear(format!("You: {}", said.trim()));
                        }
                        reply.close_text();
                    }
                    Some("response.function_call_arguments.done") => {
                        let field = |key: &str| event[key].as_str().unwrap_or_default().to_owned();
                        let (id, name, arguments) = (field("call_id"), field("name"), field("arguments"));
                        reply.action(&id, Some(&provider::title(&name)), Some("in_progress"));
                        owed += 1;
                        let (hub, bot) = (hub.clone(), bot.clone());
                        running.spawn(async move {
                            let result = if name == WORK {
                                match serde_json::from_str::<Value>(&arguments) {
                                    Ok(given) => {
                                        let task = given["task"].as_str().unwrap_or_default();
                                        hub.hand_over(&bot, task).await
                                    }
                                    Err(_) => Err(anyhow::anyhow!("the arguments must be a JSON object")),
                                }
                            } else {
                                hub.bot_tool(&bot, &name, &arguments).await
                            };
                            (id, result)
                        });
                    }
                    Some("error") => {
                        let said = event["error"].to_string();
                        let kind = problem::guess(&said).unwrap_or(ProblemKind::Unknown);
                        let said = problem::redact(&said, line.key.as_deref());
                        let trouble = Trouble::new(kind, format!("the voice provider reported: {said}"));
                        reply.problem(&trouble, &line.subject, None);
                    }
                    _ => {}
                }
            }
            Some(finished) = running.join_next() => {
                let Ok((id, result)) = finished else { continue };
                let output = match result {
                    Ok(output) => {
                        reply.action(&id, None, Some("completed"));
                        output
                    }
                    // The model is told, so it can tell the user.
                    Err(e) => {
                        let title = reply.action_title(&id).filter(|_| e.is::<Denied>()).map(str::to_owned);
                        match title {
                            Some(title) => reply.deny(&id, &title),
                            None => reply.action(&id, None, Some("failed")),
                        }
                        format!("error: {e:#}")
                    }
                };
                let item = json!({
                    "type": "conversation.item.create",
                    "item": {"type": "function_call_output", "call_id": id, "output": provider::for_model(output)},
                });
                sink.send(Message::text(item.to_string())).await?;
                owed -= 1;
                // The model answers once it has every result it asked for.
                if owed == 0 {
                    sink.send(Message::text(json!({"type": "response.create"}).to_string())).await?;
                }
                quiet_since = Instant::now();
            }
            () = sleep_until(quiet_since + QUIET_LIMIT), if owed == 0 => {
                break format!("nobody spoke for {} minutes", QUIET_LIMIT.as_secs() / 60);
            }
            () = sleep(FLUSH), if reply.dirty() => reply.flush(),
        }
    };
    reply.finish();
    Ok(ended)
}
