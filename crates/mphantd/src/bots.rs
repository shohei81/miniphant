//! Bot definitions: plain files under `<home>/bots/<name>/` that the user can
//! read and edit.
//!
//! ```text
//! bot.toml        title, engine, model, working directory
//! BOT.md          role and instructions, written by the user
//! MEMORY.md       what the bot learned, written by the bot
//! chat.jsonl      the conversation
//! problems.jsonl  why turns failed, for the details behind a problem
//! session         the engine's own id for the conversation, if it keeps one
//! engine.json     what answered last, to notice when the engine was changed
//! .mphant/        the bot's own pairing link, so a harness can call `mph`,
//!                 and its incarnation, to which remote clients are bound
//! ```

use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use mphant_protocol::{
    BotMode, Capabilities, EngineChoice, EngineKind, MAX_NOTES_BYTES, Routine, hex,
};

use crate::engines::{HARNESSES, PROVIDERS, REMOTES};
use crate::problem::Subject;
use crate::vault::Vault;
use crate::{apps, mcp, routines, skills, store};

/// What a harness calls its ACP session mode `id`, as its own mode picker
/// shows it.
fn mode_name(id: &str) -> String {
    match id {
        "default" => "Default",
        "plan" => "Plan",
        "read-only" => "Read only",
        other => other,
    }
    .to_owned()
}

/// The engine `name` as people call it, e.g. `DeepSeek` for `deepseek`. An
/// engine not known by name is called what the user called it.
pub fn spoken(name: &str) -> &str {
    let harness = HARNESSES.iter().find(|h| h.name == name).map(|h| h.title);
    let provider = PROVIDERS.iter().find(|p| p.name == name).map(|p| p.title);
    let remote = REMOTES.iter().find(|r| r.name == name).map(|r| r.title);
    harness.or(provider).or(remote).unwrap_or(name)
}

/// The name the hub's tools have as an MCP server in a harness: `mph mcp`,
/// given to the harness in ACP `session/new`.
pub const MCP_SERVER: &str = "miniphant";

/// What the hub's own tools are for, as every engine is told.
const OWN_TOOLS: &str = "Your tools are how you act: `remember` keeps a lasting fact, `notify` \
    reaches the user's devices even when they are not looking at this chat, the \
    `routine` tools make you start work by yourself on a schedule (use them when the \
    user asks for something recurring), and the `session` tools let you see and \
    instruct the coding agents on this machine.";

/// How every bot works with the user, whatever its role or engine.
const MANNER: &str = "\n## How to work\n\n\
    - Be brief: answer first, in a few plain lines, without preamble, and no \
    longer than the question needs.\n\
    - Look ahead: when something will need doing later (a reply that is owed, \
    a date, a renewal, a document to bring), say so and offer a reminder or a \
    routine. Do not wait to be asked twice.\n\
    - Be careful with anything that leaves this chat: before something is \
    sent, posted, booked, shared or deleted, say exactly what and to whom. The \
    user approves it on their device. Never pay, transfer or buy: say what to \
    pay, to whom and by when.\n\
    - When it is unclear what the user wants, ask one short question rather \
    than guess.\n";

#[derive(Serialize, Deserialize)]
struct Manifest {
    title: String,
    /// The role the bot was made from, if it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cwd: Option<PathBuf>,
    /// A harness not known by name: the command that speaks ACP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<Vec<String>>,
    /// The ACP session mode in which that command asks before it acts, if
    /// it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asking_mode: Option<String>,
    /// A provider not known by name: its OpenAI-compatible base address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    /// The vault secret holding the key for `base_url`, or for a remote
    /// agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    /// A remote agent saved with the vendor, used instead of one the hub
    /// makes from `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
    /// The connectors and apps the bot may use; all when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connectors: Option<Vec<String>>,
    /// The skills the bot may use; all when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skills: Option<Vec<String>>,
}

/// What makes a harness ask the user, through the hub, before it runs a
/// command, changes or deletes a file, or reaches the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    /// The ACP session modes in which it asks. The first is set on every
    /// session the hub opens, and again whenever the harness leaves them
    /// all. Empty when something else makes it ask.
    pub modes: Vec<String>,
    /// Environment the harness is started with.
    pub env: Vec<(String, String)>,
    /// How it is told that the hub's own MCP tools need no asking of its
    /// own.
    pub trust: Trust,
    /// Whether it is told it may ask in a form, which the hub shows the
    /// user as it shows a permission request.
    pub forms: bool,
}

/// How a harness that asks before acting is told that the tools of the
/// hub's MCP server ([`MCP_SERVER`]) need no asking of its own: the hub
/// judges every call to them, as it judges a provider bot's. Asking again
/// would ask the user twice for every outward call, and once for every
/// look at the mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Nothing to tell: its `env` or `command` tells it (OpenCode, Grok
    /// Build), or it asks only for tools not marked `readOnlyHint`
    /// (Codex), or it is not known.
    Nothing,
    /// This JSON as `_meta` of ACP `session/new`, `session/load` and
    /// `session/resume` (Claude Code's `allowedTools`).
    Meta(&'static str),
    /// A settings overlay that allows each of the bot's tools by the name
    /// the harness gives it, given with `--config` (omp's
    /// `tools.approval`, which takes exact names only: see
    /// [`approval_overlay`]).
    ApprovalOverlay,
}

/// omp's settings overlay allowing the MCP tools `tools` of the hub's
/// server. omp names an MCP tool `mcp__<server>_<tool>`, each part
/// lower-cased, every character but `a-z`, `0-9` and `_` made `_`, runs of
/// `_` made one and `_` trimmed off the ends, a `<server>_` the tool's name
/// starts with dropped once, and a name longer than 64 characters cut and
/// given a hash (omp 19.4.11, docs `mcp-server-tool-authoring.md`). Such a
/// tool is left out: omp then refuses it, and the bot has `mph app call`.
pub(crate) fn approval_overlay<'a>(tools: impl IntoIterator<Item = &'a str>) -> String {
    fn part(name: &str, empty: &str) -> String {
        let mut out = String::with_capacity(name.len());
        for c in name.chars().flat_map(char::to_lowercase) {
            let c = if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            };
            if !(c == '_' && out.ends_with('_')) {
                out.push(c);
            }
        }
        match out.trim_matches('_') {
            "" => empty.to_owned(),
            trimmed => trimmed.to_owned(),
        }
    }
    let server = part(MCP_SERVER, "server");
    let mut overlay = String::from("tools:\n  approval:\n");
    for tool in tools {
        let tool = part(tool, "tool");
        let tool = tool
            .strip_prefix(&format!("{server}_"))
            .filter(|rest| !rest.is_empty())
            .unwrap_or(&tool);
        let name = format!("mcp__{server}_{tool}");
        if name.len() <= 64 {
            overlay.push_str(&format!("    {name}: allow\n"));
        }
    }
    overlay
}

/// What answers for a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Engine {
    /// A coding harness with its own tools, model settings and sign-in.
    Harness {
        command: Vec<String>,
        /// Whether it is known to take the hub's MCP server and use its
        /// tools, which it is then told about instead of `mph`.
        mcp: bool,
        /// `None` when the hub cannot make it ask before it acts.
        asking: Option<Asking>,
    },
    /// A model called directly. It can only use the tools the hub gives it.
    Provider {
        base_url: String,
        /// Name of the vault secret holding the API key.
        key: Option<String>,
        model: String,
    },
    /// An agent the vendor runs, with its session kept there.
    Remote {
        base_url: String,
        /// Name of the vault secret holding the API key.
        key: String,
        /// The agent saved with the vendor; `None` when the hub makes one
        /// from `model` with the hub's tools and nothing else.
        agent_id: Option<String>,
        model: Option<String>,
    },
}

impl Engine {
    pub fn kind(&self) -> EngineKind {
        match self {
            Self::Harness { .. } => EngineKind::Harness,
            Self::Provider { .. } => EngineKind::Provider,
            Self::Remote { .. } => EngineKind::Remote,
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        let asks = match self {
            Self::Harness { asking, .. } => asking.is_some(),
            Self::Provider { .. } => true,
            // A saved agent brings tools of its own, which act unasked
            // unless they hand their approvals back.
            Self::Remote { agent_id, .. } => agent_id.is_none(),
        };
        capabilities(self.kind(), asks)
    }
}

/// What a bot can do on an engine of `kind`, as the hub runs it today. A
/// harness is a program on this machine with its own shell, files, tools
/// and session, resumed over ACP; it asks before acting when `asks`. A
/// provider only answers: the hub runs its tools, asking where they need
/// it, and sends the conversation every turn. A remote agent runs at its
/// vendor, with no shell or files on this machine, its own tools and its
/// own session, which the hub continues. None is given images or a screen
/// yet.
fn capabilities(kind: EngineKind, asks: bool) -> Capabilities {
    let harness = kind == EngineKind::Harness;
    let remote = kind == EngineKind::Remote;
    Capabilities {
        shell: harness,
        files: harness,
        own_tools: harness || remote,
        resumes: harness || remote,
        images: false,
        computer_use: false,
        asks_before_acting: asks,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub dir: PathBuf,
    pub title: String,
    /// The engine's name as the user chose it.
    pub engine_name: String,
    pub model: Option<String>,
    pub engine: Engine,
    /// Where the bot works; `dir` when absent.
    pub cwd: Option<PathBuf>,
    pub routines: Vec<Routine>,
    /// The connectors and apps the bot may use; every one when `None`.
    pub connectors: Option<Vec<String>>,
    /// The skills it may use; every one when `None`.
    pub skills: Option<Vec<String>>,
    /// The role it was made from, if it was.
    pub role: Option<String>,
}

impl Definition {
    /// Whether the bot may use the connector or app `app`.
    pub fn may_use(&self, app: &str) -> bool {
        self.connectors
            .as_ref()
            .is_none_or(|chosen| chosen.iter().any(|c| c == app))
    }

    pub fn workdir(&self) -> &Path {
        self.cwd.as_deref().unwrap_or(&self.dir)
    }

    /// Name of the device the bot connects as.
    pub fn device(&self) -> String {
        format!("bot:{}", self.name)
    }

    pub fn login_path(&self) -> PathBuf {
        self.dir.join(".mphant/login")
    }

    fn session_path(&self) -> PathBuf {
        self.dir.join("session")
    }

    fn mode_path(&self) -> PathBuf {
        self.dir.join("mode")
    }

    /// The modes in which the bot's harness asks before acting.
    pub fn asking_modes(&self) -> &[String] {
        match &self.engine {
            Engine::Harness {
                asking: Some(asking),
                ..
            } => &asking.modes,
            _ => &[],
        }
    }

    /// The modes the user can switch the bot among: its asking modes, when
    /// there is more than one. Codex asks only in `read-only`, so it has
    /// none; Claude Code's `acceptEdits` and `bypassPermissions` would
    /// change files unasked, so it has `default` and `plan`.
    pub fn modes(&self) -> Vec<BotMode> {
        let modes = self.asking_modes();
        if modes.len() < 2 {
            return Vec::new();
        }
        modes
            .iter()
            .map(|id| BotMode {
                id: id.clone(),
                name: mode_name(id),
            })
            .collect()
    }

    /// The asking mode the bot's harness is put in: the one last chosen
    /// with [`Self::set_mode`] or taken by the harness itself, or the
    /// first. `None` when no mode makes it ask.
    pub fn mode(&self) -> Option<&str> {
        let modes = self.asking_modes();
        let chosen = fs::read_to_string(self.mode_path()).ok();
        let chosen = chosen.as_deref().map(str::trim);
        modes
            .iter()
            .find(|mode| Some(mode.as_str()) == chosen)
            .or(modes.first())
            .map(String::as_str)
    }

    /// Chooses the asking mode the harness is put in from its next turn on.
    pub fn set_mode(&self, mode: &str) -> Result<()> {
        if !self.asking_modes().iter().any(|asking| asking == mode) {
            bail!(
                "{} does not ask before acting in the mode `{mode}`",
                spoken(&self.engine_name)
            );
        }
        store::write_private(&self.mode_path(), mode.as_bytes())
    }

    /// The engine's id of the bot's conversation, if it has one.
    pub fn session(&self) -> Option<String> {
        let id = fs::read_to_string(self.session_path()).ok()?;
        Some(id.trim().to_owned()).filter(|id| !id.is_empty())
    }

    pub fn bind(&self, session: &str) -> Result<()> {
        store::write_private(&self.session_path(), session.as_bytes())
    }

    pub fn unbind(&self) -> Result<()> {
        match fs::remove_file(self.session_path()) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// The bot's engine as a problem message names it.
    pub(crate) fn subject(&self) -> Subject {
        Subject {
            who: spoken(&self.engine_name).to_owned(),
            voice: false,
            secret: match &self.engine {
                Engine::Provider { key, .. } => key.clone(),
                Engine::Remote { key, .. } => Some(key.clone()),
                Engine::Harness { .. } => None,
            },
        }
    }
}

/// Only loopback addresses may be reached without TLS.
pub(crate) fn encrypted_or_local(base_url: &str) -> bool {
    let local = |rest: &str| {
        let host = rest.split(['/', ':']).next().unwrap_or_default();
        matches!(host, "127.0.0.1" | "localhost") || rest.starts_with("[::1]")
    };
    base_url.starts_with("https://") || base_url.strip_prefix("http://").is_some_and(local)
}

/// Where the provider `name` is reached and which vault secret holds its
/// key. `base_url` and `key` describe a provider not known by name. `None`
/// when the name is unknown and no address is given.
pub fn provider(
    name: &str,
    base_url: Option<&str>,
    key: Option<&str>,
) -> Result<Option<(String, Option<String>)>> {
    let (base_url, key) = match (base_url, PROVIDERS.iter().find(|p| p.name == name)) {
        (Some(base_url), _) => (
            base_url.trim_end_matches('/').to_owned(),
            key.map(str::to_owned),
        ),
        (None, Some(known)) => (
            known.base_url.to_owned(),
            known.needs_key.then(|| name.to_owned()),
        ),
        (None, None) => return Ok(None),
    };
    if !encrypted_or_local(&base_url) {
        bail!("`{base_url}` is not encrypted; use https, or http only for this machine");
    }
    Ok(Some((base_url, key)))
}

fn engine(manifest: &Manifest) -> Result<Engine> {
    let name = manifest.engine.as_str();
    if let Some(command) = &manifest.command {
        if command.is_empty() {
            bail!("`command` is empty");
        }
        // A program the hub does not know asks only in a mode its
        // definition names.
        let asking = manifest.asking_mode.clone().map(|mode| Asking {
            modes: vec![mode],
            env: Vec::new(),
            trust: Trust::Nothing,
            forms: false,
        });
        // Nor is it known to take the hub's MCP server.
        return Ok(Engine::Harness {
            command: command.clone(),
            mcp: false,
            asking,
        });
    }
    if manifest.asking_mode.is_some() {
        bail!("`asking_mode` is only for a harness given by `command`");
    }
    if let Some(known) = REMOTES.iter().find(|known| known.name == name) {
        let base_url = manifest
            .base_url
            .as_deref()
            .unwrap_or(known.base_url)
            .trim_end_matches('/')
            .to_owned();
        if !encrypted_or_local(&base_url) {
            bail!("`{base_url}` is not encrypted; use https, or http only for this machine");
        }
        let given = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let (agent_id, model) = (given(&manifest.agent_id), given(&manifest.model));
        if agent_id.is_none() && model.is_none() {
            bail!("the engine `{name}` needs a saved agent (`agent_id`) or a model");
        }
        return Ok(Engine::Remote {
            base_url,
            key: manifest.key.clone().unwrap_or_else(|| name.to_owned()),
            agent_id,
            model,
        });
    }
    if manifest.agent_id.is_some() {
        bail!("`agent_id` is only for a remote agent such as `openai-agents`");
    }
    if let Some(known) = HARNESSES.iter().find(|known| known.name == name) {
        let asking = known.asks.then(|| Asking {
            modes: known.modes.iter().map(|&mode| mode.to_owned()).collect(),
            env: known
                .env
                .iter()
                .map(|&(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            trust: known.trust,
            forms: known.forms,
        });
        return Ok(Engine::Harness {
            command: known.command.iter().map(|&part| part.to_owned()).collect(),
            mcp: known.mcp,
            asking,
        });
    }
    let Some((base_url, key)) =
        provider(name, manifest.base_url.as_deref(), manifest.key.as_deref())?
    else {
        let known: Vec<&str> = HARNESSES
            .iter()
            .map(|h| h.name)
            .chain(PROVIDERS.iter().map(|p| p.name))
            .chain(REMOTES.iter().map(|r| r.name))
            .collect();
        bail!("unknown engine `{name}`; use one of: {}", known.join(", "));
    };
    let model = manifest
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .with_context(|| format!("the engine `{name}` needs a model"))?;
    Ok(Engine::Provider {
        base_url,
        key,
        model,
    })
}

/// Bot names become directory names, so nothing that could leave `bots/`.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn dir(home: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        bail!("bot names are 1 to 32 of a-z, 0-9 and `-`");
    }
    Ok(home.join("bots").join(name))
}

fn read_manifest(path: &Path, name: &str) -> Result<Manifest> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
}

pub fn load(home: &Path, name: &str) -> Result<Definition> {
    let dir = dir(home, name)?;
    let path = dir.join("bot.toml");
    let manifest = read_manifest(&path, name)?;
    Ok(Definition {
        name: name.to_owned(),
        routines: routines::list(&dir)?,
        dir,
        engine: engine(&manifest).with_context(|| format!("in {}", path.display()))?,
        title: manifest.title,
        engine_name: manifest.engine,
        model: manifest.model,
        cwd: manifest.cwd,
        connectors: manifest.connectors,
        skills: manifest.skills,
        role: manifest.role,
    })
}

/// A bot whose files cannot be read, by name, and why.
pub type Unreadable = (String, String);

/// Every bot, by name, and the bots whose files cannot be read. A broken
/// definition does not hide the others.
pub fn list(home: &Path) -> Result<(Vec<Definition>, Vec<Unreadable>)> {
    let entries = match fs::read_dir(home.join("bots")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(e).context("cannot read the bots directory"),
    };
    let (mut bots, mut skipped) = (Vec::new(), Vec::new());
    for entry in entries {
        let name = entry?.file_name();
        let Some(name) = name.to_str().filter(|n| valid_name(n)) else {
            continue;
        };
        match load(home, name) {
            Ok(bot) => bots.push(bot),
            Err(e) => skipped.push((name.to_owned(), format!("{e:#}"))),
        }
    }
    bots.sort_by(|a, b| a.name.cmp(&b.name));
    skipped.sort();
    Ok((bots, skipped))
}

/// `~/x` relative to the hub user's home; everything else must be absolute.
fn resolve_cwd(cwd: &str) -> Result<PathBuf> {
    let path = match cwd.strip_prefix("~/") {
        Some(rest) => {
            PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(rest)
        }
        None => PathBuf::from(cwd),
    };
    if !path.is_absolute() || !path.is_dir() {
        bail!("`{cwd}` is not an existing absolute directory on the hub's machine");
    }
    Ok(path)
}

pub fn create(
    home: &Path,
    name: &str,
    title: &str,
    engine_name: &str,
    model: Option<&str>,
    cwd: Option<&str>,
    instructions: &str,
) -> Result<Definition> {
    let manifest = manifest(title, engine_name, model, cwd, None)?;
    make(home, name, &manifest, instructions)
}

/// Makes a bot from the role `role`, which may use exactly `connectors`.
/// Without `engine` (a name, and a model for a provider) it gets the one
/// [`default_engine`] chooses.
#[allow(clippy::too_many_arguments)]
pub fn create_from_role(
    home: &Path,
    vault: &Vault,
    name: &str,
    title: &str,
    engine: Option<(&str, Option<&str>)>,
    instructions: &str,
    role: &str,
    connectors: Vec<String>,
) -> Result<Definition> {
    let mut manifest = match engine {
        Some((engine_name, model)) => manifest(title, engine_name, model, None, None)?,
        None => {
            let title = titled(title)?;
            let chosen = default_engine(home, vault)?.context(
                "nothing can answer for a bot on this machine yet: install OpenCode, Codex, \
                 Claude Code, omp or Grok Build, or store a provider's key and choose it",
            )?;
            Manifest { title, ..chosen }
        }
    };
    manifest.role = Some(role.to_owned());
    manifest.connectors = Some(connectors);
    make(home, name, &manifest, instructions)
}

fn make(home: &Path, name: &str, manifest: &Manifest, instructions: &str) -> Result<Definition> {
    let dir = dir(home, name)?;
    if !store::create_private(&dir.join("bot.toml"), toml::to_string(manifest)?.as_bytes())? {
        bail!("a bot named `{name}` already exists");
    }
    // Whatever a bot of this name left behind, its incarnation is not this
    // one's.
    match fs::remove_file(incarnation_path(&dir)) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            return Err(e).context("cannot clear what an earlier bot of that name left");
        }
        _ => {}
    }
    write_instructions(&dir, &manifest.title, instructions)?;
    store::write_private(&dir.join("MEMORY.md"), b"")?;
    store::create_private(&home.join("USER.md"), b"")?;
    load(home, name)
}

fn titled(title: &str) -> Result<String> {
    match title.trim() {
        "" => bail!("a bot needs a title"),
        title => Ok(title.to_owned()),
    }
}

/// What answers for a new bot nobody chose an engine for, as the settings
/// of its `bot.toml`; `None` when nothing can.
///
/// The engine most bots on the hub have, with the model and whatever their
/// `bot.toml` says about it (a command, an address), if it can answer now:
/// whoever made their bots with one engine gets it again. Else the first
/// harness the hub can make ask before it acts that is installed. A
/// provider is not chosen otherwise, since nothing says which model.
fn default_engine(home: &Path, vault: &Vault) -> Result<Option<Manifest>> {
    type Settings = (
        String,
        Option<String>,
        Option<Vec<String>>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    // In order of first use among the bots by name, with how many use it.
    let mut used: Vec<(Settings, usize)> = Vec::new();
    for bot in list(home)?.0 {
        if missing(&bot, vault).is_some() {
            continue;
        }
        let m = read_manifest(&bot.dir.join("bot.toml"), &bot.name)?;
        let settings = (
            m.engine,
            m.model,
            m.command,
            m.asking_mode,
            m.base_url,
            m.key,
            m.agent_id,
        );
        match used.iter_mut().find(|(known, _)| *known == settings) {
            Some((_, count)) => *count += 1,
            None => used.push((settings, 1)),
        }
    }
    let most = used
        .into_iter()
        .fold(None, |best: Option<(Settings, usize)>, next| match best {
            Some(best) if best.1 >= next.1 => Some(best),
            _ => Some(next),
        });
    if let Some(((engine, model, command, asking_mode, base_url, key, agent_id), _)) = most {
        return Ok(Some(Manifest {
            title: String::new(),
            role: None,
            engine,
            model,
            cwd: None,
            command,
            asking_mode,
            base_url,
            key,
            agent_id,
            connectors: None,
            skills: None,
        }));
    }
    HARNESSES
        .iter()
        .find(|harness| harness.asks && installed(harness.command[0]))
        .map(|harness| manifest("-", harness.name, None, None, None))
        .transpose()
}

/// Checks and builds what goes into `bot.toml`. `old` is the manifest being
/// replaced; its hand-written engine settings stay while the engine does.
fn manifest(
    title: &str,
    engine_name: &str,
    model: Option<&str>,
    cwd: Option<&str>,
    old: Option<Manifest>,
) -> Result<Manifest> {
    let title = titled(title)?;
    let engine_name = engine_name.trim();
    // Which connectors and skills it may use, and the role it was made
    // from, do not depend on the engine.
    let connectors = old.as_ref().and_then(|old| old.connectors.clone());
    let skills = old.as_ref().and_then(|old| old.skills.clone());
    let role = old.as_ref().and_then(|old| old.role.clone());
    let old = old.filter(|old| old.engine == engine_name);
    let (command, asking_mode, base_url, key, agent_id) = match old {
        Some(old) => (
            old.command,
            old.asking_mode,
            old.base_url,
            old.key,
            old.agent_id,
        ),
        None => (None, None, None, None, None),
    };
    let manifest = Manifest {
        title,
        role,
        engine: engine_name.to_owned(),
        model: model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()),
        cwd: cwd.map(resolve_cwd).transpose()?,
        command,
        asking_mode,
        base_url,
        key,
        agent_id,
        connectors,
        skills,
    };
    engine(&manifest)?;
    Ok(manifest)
}

fn write_instructions(dir: &Path, title: &str, instructions: &str) -> Result<()> {
    let instructions = match instructions.trim() {
        "" => format!("You are {title}."),
        text => text.to_owned(),
    };
    store::write_private(&dir.join("BOT.md"), format!("{instructions}\n").as_bytes())
}

/// Replaces what `create` set. Memory, routines and the conversation stay.
pub fn edit(
    home: &Path,
    name: &str,
    title: &str,
    engine_name: &str,
    model: Option<&str>,
    cwd: Option<&str>,
    instructions: &str,
) -> Result<()> {
    let dir = dir(home, name)?;
    let path = dir.join("bot.toml");
    let old = read_manifest(&path, name)?;
    let manifest = manifest(title, engine_name, model, cwd, Some(old))?;
    store::write_private(&path, toml::to_string(&manifest)?.as_bytes())?;
    write_instructions(&dir, &manifest.title, instructions)
}

/// Chooses the connectors and apps the bot may use; `None` for all.
pub fn set_connectors(home: &Path, name: &str, connectors: Option<Vec<String>>) -> Result<()> {
    let path = dir(home, name)?.join("bot.toml");
    let mut manifest = read_manifest(&path, name)?;
    manifest.connectors = connectors.map(|mut chosen| {
        chosen.sort();
        chosen.dedup();
        chosen
    });
    store::write_private(&path, toml::to_string(&manifest)?.as_bytes())
}

/// Chooses the skills the bot may use; `None` for all, an empty list for
/// none.
pub fn set_skills(home: &Path, name: &str, skills: Option<Vec<String>>) -> Result<()> {
    let path = dir(home, name)?.join("bot.toml");
    let mut manifest = read_manifest(&path, name)?;
    manifest.skills = skills.map(|mut chosen| {
        chosen.sort();
        chosen.dedup();
        chosen
    });
    store::write_private(&path, toml::to_string(&manifest)?.as_bytes())
}

pub fn read_instructions(home: &Path, name: &str) -> Result<String> {
    let bot = load(home, name)?;
    Ok(fs::read_to_string(bot.dir.join("BOT.md")).unwrap_or_default())
}

/// Reads one of the Markdown files a bot is told. One that does not exist
/// yet is empty.
fn read_notes(path: &Path) -> Result<String> {
    let Some(file) = store::open_regular(path)? else {
        return Ok(String::new());
    };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut text = String::new();
    file.take(MAX_NOTES_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .with_context(|| format!("{name} is not text"))?;
    if text.len() > MAX_NOTES_BYTES {
        bail!(
            "{name} has grown past {} KiB and cannot be shown here; read it on the hub's machine",
            MAX_NOTES_BYTES / 1024
        );
    }
    Ok(text)
}

fn write_notes(path: &Path, text: &str) -> Result<()> {
    if text.len() > MAX_NOTES_BYTES {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        bail!("{name} holds at most {} KiB", MAX_NOTES_BYTES / 1024);
    }
    // Whoever appends a line next finds the last one ended.
    let mut text = text.to_owned();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    store::write_private(path, text.as_bytes())
}

pub fn read_memory(home: &Path, name: &str) -> Result<String> {
    read_notes(&memory_path(&load(home, name)?))
}

pub fn write_memory(home: &Path, name: &str, text: &str) -> Result<()> {
    write_notes(&memory_path(&load(home, name)?), text)
}

/// What every bot on the hub is told about the user.
pub fn read_user_notes(home: &Path) -> Result<String> {
    read_notes(&home.join("USER.md"))
}

pub fn write_user_notes(home: &Path, text: &str) -> Result<()> {
    write_notes(&home.join("USER.md"), text)
}

/// A definition that came in an archive: checked, but not a bot yet.
pub struct Foreign {
    manifest: Manifest,
    engine: Engine,
    cwd: Option<PathBuf>,
}

impl Foreign {
    /// Reads a `bot.toml` from elsewhere. Its working directory is a path
    /// on another machine and is not taken over.
    pub fn parse(text: &str) -> Result<Self> {
        let mut manifest: Manifest = toml::from_str(text).context("its bot.toml is not valid")?;
        manifest.title = manifest.title.trim().to_owned();
        if manifest.title.is_empty() {
            bail!("its bot.toml has no title");
        }
        let cwd = manifest.cwd.take();
        let engine = engine(&manifest).context("in its bot.toml")?;
        // A key means something only for an address, or a remote agent.
        if manifest.base_url.is_none() && !matches!(engine, Engine::Remote { .. }) {
            manifest.key = None;
        }
        Ok(Self {
            manifest,
            engine,
            cwd,
        })
    }

    pub fn title(&self) -> &str {
        &self.manifest.title
    }

    /// The engine as people name it, e.g. `opencode` or `openai:gpt-5`.
    pub fn engine(&self) -> String {
        match &self.manifest.model {
            Some(model) => format!("{}:{model}", self.manifest.engine),
            None => self.manifest.engine.clone(),
        }
    }

    /// What its engine can do here.
    pub fn capabilities(&self) -> Capabilities {
        self.engine.capabilities()
    }

    /// The working directory it had where it came from.
    pub fn cwd(&self) -> Option<&Path> {
        self.cwd.as_deref()
    }

    /// What it would have this hub do that only the user can vouch for: an
    /// engine known by name is the hub's own choice of program or address,
    /// one spelled out in the file is the archive's.
    pub fn asks(&self) -> Vec<String> {
        let mut asks = Vec::new();
        if let Some(command) = &self.manifest.command {
            asks.push(format!(
                "its engine is the command {command:?}, a program that would run on this machine with your rights"
            ));
        }
        if let Some(base_url) = &self.manifest.base_url {
            let key = match &self.manifest.key {
                Some(key) => format!(" and the key `{key}` from this hub's vault"),
                None => String::new(),
            };
            asks.push(format!(
                "its engine is the address `{base_url}`, which would be sent the conversation{key}"
            ));
        } else if let Some(key) = self
            .manifest
            .key
            .as_ref()
            .filter(|key| **key != self.manifest.engine)
        {
            asks.push(format!(
                "its engine is the remote agent `{}`, which would be sent the key `{key}` from this hub's vault",
                self.manifest.engine
            ));
        }
        asks
    }

    /// The `bot.toml` to keep for it.
    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string(&self.manifest)?)
    }
}

/// What the user has to bring before the bot can answer, if anything.
pub fn missing(bot: &Definition, vault: &Vault) -> Option<String> {
    match &bot.engine {
        Engine::Harness { command, .. } if !installed(&command[0]) => {
            Some(format!("`{}` is not installed on this machine", command[0]))
        }
        Engine::Provider { key: Some(key), .. } | Engine::Remote { key, .. }
            if !vault.names().unwrap_or_default().contains(key) =>
        {
            Some(format!(
                "the key `{key}` is not in this hub's vault; store it with `mphd vault set {key}`"
            ))
        }
        _ => None,
    }
}

/// One plain sentence for whoever gives a bot an engine that does not ask
/// before it acts; `None` when it does.
pub fn unasked(bot: &Definition) -> Option<String> {
    (!bot.engine.capabilities().asks_before_acting).then(|| {
        format!(
            "{} does not ask before it acts: what this bot runs, changes, sends or deletes \
             will not wait for your approval.",
            spoken(&bot.engine_name)
        )
    })
}

/// Whether `program` can be started by name.
fn installed(program: &str) -> bool {
    matches!(
        crate::doctor::find(std::env::var_os("PATH").as_deref(), program),
        crate::doctor::Found::Runnable(_)
    )
}

/// The engines known by name, and whether each could answer right now.
pub fn engines(vault: &Vault) -> Vec<EngineChoice> {
    let secrets = vault.names().unwrap_or_default();
    let harnesses = HARNESSES.iter().map(|harness| EngineChoice {
        name: harness.name.to_owned(),
        kind: EngineKind::Harness,
        ready: installed(harness.command[0]),
        capabilities: capabilities(EngineKind::Harness, harness.asks),
    });
    let providers = PROVIDERS.iter().map(|provider| EngineChoice {
        name: provider.name.to_owned(),
        kind: EngineKind::Provider,
        ready: !provider.needs_key || secrets.contains(provider.name),
        capabilities: capabilities(EngineKind::Provider, true),
    });
    // As the apps make one: from a model, with the hub's tools only.
    let remotes = REMOTES.iter().map(|remote| EngineChoice {
        name: remote.name.to_owned(),
        kind: EngineKind::Remote,
        ready: secrets.contains(remote.name),
        capabilities: capabilities(EngineKind::Remote, true),
    });
    harnesses.chain(providers).chain(remotes).collect()
}

/// Removes the bot with every remote client bound to it, so that nothing
/// it was given passes to a bot made later under its name.
pub fn remove(home: &Path, name: &str) -> Result<()> {
    let dir = dir(home, name)?;
    // The clients go first: a registry that cannot be changed now leaves
    // the bot in place rather than its clients without one.
    mcp::forget_bot(home, name)?;
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => Err(e).with_context(|| format!("cannot remove {}", dir.display())),
    }
}

/// Where the bot's incarnation is kept, beside its login: never packed into
/// an archive or taken from one, and gone with the bot's directory.
fn incarnation_path(dir: &Path) -> PathBuf {
    dir.join(".mphant/incarnation")
}

fn read_incarnation(dir: &Path) -> Option<String> {
    let id = fs::read_to_string(incarnation_path(dir)).ok()?;
    Some(id.trim().to_owned()).filter(|id| !id.is_empty())
}

/// The bot's incarnation: a random id that tells it apart from every other
/// bot that had or will have its name. It is made the first time a remote
/// client is bound to the bot, and lives in the bot's directory, so a bot
/// that is removed, replaced by an import, or deleted by hand and made
/// again never has the incarnation its predecessor's clients were bound to.
pub fn incarnation(home: &Path, name: &str) -> Result<String> {
    let dir = dir(home, name)?;
    if !dir.join("bot.toml").is_file() {
        bail!("no bot named `{name}`");
    }
    if let Some(id) = read_incarnation(&dir) {
        return Ok(id);
    }
    // Not made with its parents: a bot removed meanwhile stays removed.
    let kept = dir.join(".mphant");
    match fs::DirBuilder::new().mode(0o700).create(&kept) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => return Err(e).with_context(|| format!("cannot create {}", kept.display())),
    }
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).context("no system randomness")?;
    // Two processes binding a client at once agree on whichever came first.
    store::create_private(&incarnation_path(&dir), hex::encode(&id).as_bytes())?;
    read_incarnation(&dir).with_context(|| format!("cannot read the incarnation of `{name}`"))
}

/// Says why the bot `name` is not the one a remote client was bound to, if
/// it is not: the bot of `incarnation`, or, for a client bound before bots
/// had incarnations (`None`), a bot already there when the client was made
/// at `since`, in seconds since the Unix epoch. Read on every request, so a
/// bot that is replaced turns its clients away at once.
pub fn bound(home: &Path, name: &str, incarnation: Option<&str>, since: u64) -> Result<()> {
    let dir = dir(home, name)?;
    ensure!(
        dir.join("bot.toml").is_file(),
        "its bot `{name}` no longer exists"
    );
    match incarnation {
        Some(id) => ensure!(
            read_incarnation(&dir).as_deref() == Some(id),
            "its bot `{name}` was removed or replaced since, and the bot of that name now is another"
        ),
        None => {
            let made = fs::metadata(&dir)
                .and_then(|m| m.created())
                .ok()
                .and_then(|made| made.duration_since(UNIX_EPOCH).ok())
                .map(|made| made.as_secs());
            predates(name, made, since)?;
        }
    }
    Ok(())
}

/// Whether a bot whose directory was made at `made` (seconds since the Unix
/// epoch) was there for a client made at `since`, before clients were bound
/// to incarnations. The bot then is the one the client was made for: names
/// are unique, and a bot made later is another. A file system that does not
/// say when a directory was made (`None`) shows nothing, and the client is
/// refused rather than handed to whichever bot has the name now.
fn predates(name: &str, made: Option<u64>, since: u64) -> Result<()> {
    let Some(made) = made else {
        bail!(
            "it was made before Miniphant told bots of one name apart, and this file system does \
             not record when the bot `{name}` was made, so it may be a later bot than the client's"
        );
    };
    ensure!(
        made <= since,
        "it was made before Miniphant told bots of one name apart, and the bot `{name}` was made \
         after it, so it is not the client's"
    );
    Ok(())
}

pub fn memory_path(bot: &Definition) -> PathBuf {
    bot.dir.join("MEMORY.md")
}

/// What the engine is told before the conversation: who the bot is, what it
/// knows, and how it reaches Miniphant. A model called directly, and a
/// harness known to take the hub's MCP server, get the hub's tools and are
/// told about them; any other harness gets the `mph` command line at `cli`.
pub fn instructions(home: &Path, bot: &Definition, cli: Option<&Path>) -> Result<String> {
    let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
    let role = read(bot.dir.join("BOT.md"));
    let user = read(home.join("USER.md"));
    let memory_path = memory_path(bot);
    let memory = read(memory_path.clone());
    let name = &bot.name;

    let mut text = format!("# {}\n\n{}\n", bot.title, role.trim());
    if !user.trim().is_empty() {
        text.push_str(&format!("\n## About the user\n\n{}\n", user.trim()));
    }
    text.push_str("\n## Memory\n\n");
    if memory.trim().is_empty() {
        text.push_str("You have not remembered anything yet.\n");
    } else {
        text.push_str(&format!(
            "What you remembered so far:\n\n{}\n",
            memory.trim()
        ));
    }
    text.push_str(MANNER);
    text.push_str(&format!(
        "\n## Miniphant\n\n\
         You are the bot `{name}`, running under Miniphant. The user talks to you \
         in a chat on their phone or computer and is often away. What you \
         remember is the only thing you keep when a conversation is started \
         over.\n\n"
    ));
    // A saved remote agent keeps the tools it was saved with: giving it the
    // hub's would replace them (`remote.rs`).
    if matches!(
        bot.engine,
        Engine::Remote {
            agent_id: Some(_),
            ..
        }
    ) {
        text.push_str(
            "Your tools are the ones you were set up with; Miniphant gives you none of \
             its own, so you cannot remember, notify or keep routines here.\n",
        );
        return Ok(text);
    }
    let apps: Vec<String> = apps::load(home)?
        .into_iter()
        .map(|a| a.name)
        .filter(|name| bot.may_use(name))
        .collect();
    // A harness that takes the hub's MCP server has the same tools as a
    // model; one that may not is told the command line instead.
    let over_mcp = matches!(bot.engine, Engine::Harness { mcp: true, .. });
    let cli = match bot.engine {
        Engine::Harness { mcp: false, .. } => cli,
        _ => None,
    };
    match cli {
        Some(cli) => {
            let cli = cli.display();
            text.push_str(&format!(
                "- When you learn a lasting fact about the user or your job, append \
                 one line to `{}`.\n\
                 - `{cli} notify <title> <body>` sends a notification to the user's \
                 devices. Use it for something they should see even when they are \
                 not looking at this chat.\n\
                 - `{cli} sessions` lists the coding agents on this machine, \
                 `{cli} read <pane> [lines]` shows one's terminal and \
                 `{cli} prompt <pane> <text>` gives it an instruction.\n\
                 - `{cli} routine add {name} <routine-name> --at HH:MM [--days mon,fri] \
                 <what>` makes you start that work by yourself every day at that \
                 time; `--every 30m` repeats on an interval instead, `--report` means \
                 you only look and tell, and `--until YYYY-MM-DD` ends it. Use it when \
                 the user asks for something recurring. `{cli} routines` lists them and \
                 `{cli} routine remove {name} <routine-name>` stops one.\n",
                memory_path.display(),
            ));
            if !apps.is_empty() {
                text.push_str(&format!(
                    "\n## Apps\n\n\
                     The user connected these services: {}. Their credentials stay with \
                     Miniphant; you use them through it.\n\n\
                     - `{cli} app tools <app>` describes an app's tools as JSON.\n\
                     - `{cli} app call <app> <tool> '<json arguments>'` calls one and \
                     prints the result.\n",
                    apps.join(", ")
                ));
            }
        }
        None => {
            if over_mcp {
                text.push_str(&format!("Your tools are the MCP server `{MCP_SERVER}`. "));
            }
            text.push_str(&format!("{OWN_TOOLS}\n"));
            if !apps.is_empty() {
                text.push_str(&format!(
                    "\n## Apps\n\n\
                     The user connected these services: {}. Their tools are named \
                     `<app>__<tool>`.\n",
                    apps.join(", ")
                ));
            }
        }
    }
    if !apps.is_empty() {
        text.push_str(
            "\nCalls that send, share, post, delete or create wait until the user approves \
             them on one of their devices. That can take minutes; wait for the \
             result. A call that is denied or refused is final: do not try to \
             reach the same end another way.\n",
        );
    }
    if apps.iter().any(|app| app == crate::browser::NAME) {
        text.push_str(
            "\nThe `browser` app is a web browser of your own; the user can watch it. \
             Read a page with `browser_snapshot` and act on its elements by their \
             `ref`. Paying, typing passwords or card and bank numbers, and running \
             code are refused: ask the user to take over the browser for those. \
             Submitting a form and clicking anything that sends, posts, books, \
             signs or deletes waits for the user's approval. Before a step whose \
             button does not say what it does (a \"Continue\" that books), tell the \
             user what it will do.\n",
        );
    }
    if apps.iter().any(|app| app == crate::grokbot::NAME) {
        text.push_str(
            "\nThe `grok-bot` app starts the user's Grok Bot routine. Grok Bot answers in \
             its own chat, not here: the call only tells whether a run started, so tell \
             the user to look in Grok Bot for the result.\n",
        );
    }
    text.push_str(&skills::told(home, bot.skills.as_deref(), cli.is_some()));
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_escape_the_bots_directory() {
        for good in ["a", "mail-bot", "x2", &"a".repeat(32)] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            "..",
            "../x",
            "a/b",
            "A",
            "-x",
            "a b",
            "a.b",
            &"a".repeat(33),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    fn manifest(engine: &str, model: Option<&str>) -> Manifest {
        Manifest {
            title: "T".into(),
            role: None,
            engine: engine.into(),
            model: model.map(str::to_owned),
            cwd: None,
            command: None,
            asking_mode: None,
            base_url: None,
            key: None,
            agent_id: None,
            connectors: None,
            skills: None,
        }
    }

    #[test]
    fn a_remote_agent_asks_only_with_the_hubs_tools_alone() {
        let mut made = manifest("openai-agents", Some("gpt-6-astra"));
        let remote = engine(&made).unwrap();
        assert_eq!(remote.kind(), EngineKind::Remote);
        let can = remote.capabilities();
        assert!(!can.shell && !can.files && can.own_tools && can.resumes);
        assert!(can.asks_before_acting);
        // A saved agent keeps tools of its own, which do not all ask.
        made.agent_id = Some("agt_123".into());
        made.model = None;
        assert!(!engine(&made).unwrap().capabilities().asks_before_acting);
        made.agent_id = None;
        assert!(engine(&made).is_err(), "neither an agent nor a model");
        let mut provider = manifest("openai", Some("gpt-6"));
        provider.agent_id = Some("agt_123".into());
        assert!(engine(&provider).is_err());
    }

    #[test]
    fn engines_resolve_to_a_harness_or_a_provider() {
        let Engine::Harness { command, .. } = engine(&manifest("opencode", None)).unwrap() else {
            panic!("opencode is a harness");
        };
        assert_eq!(command, ["opencode", "acp"]);

        let openai = engine(&manifest("openai", Some("gpt-5"))).unwrap();
        let expected = Engine::Provider {
            base_url: "https://api.openai.com/v1".into(),
            key: Some("openai".into()),
            model: "gpt-5".into(),
        };
        assert_eq!(openai, expected);
        let Engine::Provider { key, .. } = engine(&manifest("ollama", Some("llama3"))).unwrap()
        else {
            panic!("ollama is a provider");
        };
        assert_eq!(key, None);

        assert!(
            engine(&manifest("openai", None)).is_err(),
            "a provider needs a model"
        );
        assert!(engine(&manifest("emacs", None)).is_err());
    }

    #[test]
    fn a_harness_asks_before_acting_only_where_the_hub_can_make_it() {
        let asking = |name: &str| match engine(&manifest(name, None)).unwrap() {
            Engine::Harness { asking, .. } => asking,
            _ => panic!("{name} is a harness"),
        };
        let codex = asking("codex").expect("Codex can be made to ask");
        assert_eq!(codex.modes, ["read-only"]);
        assert_eq!(
            codex.env,
            [("INITIAL_AGENT_MODE".to_owned(), "read-only".to_owned())]
        );
        assert_eq!(asking("claude").unwrap().modes, ["default", "plan"]);
        assert!(asking("gemini").is_none());
        let Engine::Harness { command, .. } = engine(&manifest("omp", None)).unwrap() else {
            panic!("omp is a harness");
        };
        assert_eq!(command[2..], ["--approval-mode", "always-ask"]);
        // Only omp asks before its own edits in a form, refusing them
        // unasked when it is not told forms are taken.
        assert!(asking("omp").unwrap().forms);
        assert!(!asking("claude").unwrap().forms && !asking("codex").unwrap().forms);

        // Grok Build asks by its flag with Auto mode off, in whatever ACP
        // mode it is, and allows the hub's tools by a rule of its own.
        let grok = asking("grok").expect("Grok Build can be made to ask");
        assert!(grok.modes.is_empty() && !grok.forms);
        assert_eq!(
            grok.env,
            [("GROK_AUTO_PERMISSION_MODE".to_owned(), "false".to_owned())]
        );
        let Engine::Harness { command, .. } = engine(&manifest("grok", None)).unwrap() else {
            panic!("grok is a harness");
        };
        // Its flags reach the sessions only before `agent`.
        let agent = command.iter().position(|part| part == "agent").unwrap();
        let before = command[..agent].join(" ");
        assert!(before.contains("--permission-mode default"), "{command:?}");
        assert!(
            before.contains(&format!("--allow MCPTool({MCP_SERVER}__*)")),
            "{command:?}"
        );

        // A program of the user's own asks only in the mode it names.
        let mut own = manifest("mine", None);
        own.command = Some(vec!["my-agent".into()]);
        assert!(!engine(&own).unwrap().capabilities().asks_before_acting);
        own.asking_mode = Some("careful".into());
        assert!(engine(&own).unwrap().capabilities().asks_before_acting);
        let mut stray = manifest("codex", None);
        stray.asking_mode = Some("agent-full-access".into());
        assert!(
            engine(&stray).is_err(),
            "a known harness's mode is the hub's choice"
        );
        assert!(
            engine(&manifest("openai", Some("m")))
                .unwrap()
                .capabilities()
                .asks_before_acting
        );
    }

    #[test]
    fn only_modes_that_still_ask_can_be_chosen() {
        let dir = std::env::temp_dir().join(format!("mphant-mode-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let bot = |name: &str| Definition {
            name: "b".into(),
            dir: dir.clone(),
            title: "B".into(),
            engine_name: name.into(),
            model: None,
            engine: engine(&manifest(name, None)).unwrap(),
            cwd: None,
            routines: Vec::new(),
            connectors: None,
            skills: None,
            role: None,
        };
        let claude = bot("claude");
        let names: Vec<_> = claude.modes().into_iter().map(|m| m.name).collect();
        assert_eq!(names, ["Default", "Plan"]);
        assert_eq!(claude.mode(), Some("default"));
        claude.set_mode("plan").unwrap();
        assert_eq!(claude.mode(), Some("plan"));
        assert!(claude.set_mode("acceptEdits").is_err());
        assert!(claude.set_mode("bypassPermissions").is_err());
        assert_eq!(claude.mode(), Some("plan"));

        // Codex asks only in read-only: nothing to switch among, and the
        // plan chosen for another engine is not its mode.
        let codex = bot("codex");
        assert!(codex.modes().is_empty());
        assert_eq!(codex.mode(), Some("read-only"));
        assert!(codex.set_mode("auto").is_err());
        assert!(bot("gemini").modes().is_empty());
        assert!(bot("opencode").modes().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn engines_are_called_what_people_call_them() {
        assert_eq!(spoken("deepseek"), "DeepSeek");
        assert_eq!(spoken("moonshot-cn"), "Kimi");
        assert_eq!(spoken("claude"), "Claude Code");
        assert_eq!(spoken("my-own"), "my-own");
    }

    #[test]
    fn deepseek_glm_kimi_and_meta_are_engines_by_name() {
        // Each platform has its own key, so each name has its own secret.
        for (name, base_url) in [
            ("deepseek", "https://api.deepseek.com"),
            ("zhipu", "https://api.z.ai/api/paas/v4"),
            ("zhipu-cn", "https://open.bigmodel.cn/api/paas/v4"),
            ("moonshot", "https://api.moonshot.ai/v1"),
            ("moonshot-cn", "https://api.moonshot.cn/v1"),
            ("meta", "https://api.meta.ai/v1"),
        ] {
            let expected = Engine::Provider {
                base_url: base_url.into(),
                key: Some(name.into()),
                model: "m".into(),
            };
            assert_eq!(
                engine(&manifest(name, Some("m"))).unwrap(),
                expected,
                "{name}"
            );
            assert!(
                valid_name(name),
                "`{name}` must be usable as a vault secret's name"
            );
        }
        // The address can still be replaced by hand, keeping the name's key.
        let mut moved = manifest("zhipu", Some("glm-5.4"));
        moved.base_url = Some("https://open.bigmodel.cn/api/paas/v4/".into());
        moved.key = Some("zhipu".into());
        let Engine::Provider { base_url, key, .. } = engine(&moved).unwrap() else {
            panic!("zhipu is a provider");
        };
        assert_eq!(base_url, "https://open.bigmodel.cn/api/paas/v4");
        assert_eq!(key.as_deref(), Some("zhipu"));

        let Engine::Harness { command, .. } = engine(&manifest("kimi", None)).unwrap() else {
            panic!("kimi is a harness");
        };
        assert_eq!(command, ["kimi", "acp"]);
    }

    #[test]
    fn custom_providers_must_be_encrypted_unless_local() {
        let custom = |base_url: &str| {
            let mut m = manifest("mine", Some("m"));
            m.base_url = Some(base_url.into());
            engine(&m)
        };
        assert!(custom("https://llm.example.com/v1/").is_ok());
        assert!(custom("http://localhost:8080/v1").is_ok());
        assert!(custom("http://127.0.0.1:8080/v1").is_ok());
        assert!(custom("http://[::1]:8080/v1").is_ok());
        assert!(custom("http://llm.example.com/v1").is_err());
        assert!(custom("http://localhost.example.com/v1").is_err());
        assert!(custom("http://127.0.0.1.example.com/v1").is_err());
    }

    #[test]
    fn each_kind_of_engine_is_told_how_it_reaches_its_tools() {
        let home = std::env::temp_dir().join(format!("mphantd-told-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let apps = "[[app]]\nname = \"mail\"\ncommand = [\"true\"]\n";
        fs::write(home.join("apps.toml"), apps).unwrap();
        for name in ["report", "secret"] {
            let skill = skills::dir(&home).join(name);
            fs::create_dir_all(&skill).unwrap();
            let text = format!("---\nname: {name}\ndescription: How to {name}.\n---\nSteps.\n");
            fs::write(skill.join("SKILL.md"), text).unwrap();
        }
        let told_with = |manifest: Manifest, skills: Option<Vec<String>>| {
            let bot = Definition {
                name: "pal".into(),
                dir: home.join("bots/pal"),
                title: "Pal".into(),
                engine_name: manifest.engine.clone(),
                model: manifest.model.clone(),
                engine: engine(&manifest).unwrap(),
                cwd: None,
                routines: Vec::new(),
                connectors: None,
                skills,
                role: None,
            };
            instructions(&home, &bot, Some(Path::new("/opt/mph"))).unwrap()
        };
        let told = |manifest: Manifest| told_with(manifest, None);
        let allowed = told_with(manifest("openai", Some("gpt")), Some(vec!["report".into()]));
        assert!(allowed.contains("`report`: How to report."), "{allowed}");
        assert!(!allowed.contains("`secret`"), "{allowed}");
        let none = told_with(manifest("openai", Some("gpt")), Some(Vec::new()));
        assert!(!none.contains("## Skills"), "{none}");
        let mut custom = manifest("mine", None);
        custom.command = Some(vec!["mine-acp".into()]);
        let kinds = [
            ("opencode", told(manifest("opencode", None))),
            ("codex", told(manifest("codex", None))),
            ("claude", told(manifest("claude", None))),
            ("omp", told(manifest("omp", None))),
            ("grok", told(manifest("grok", None))),
            ("gemini", told(manifest("gemini", None))),
            ("custom", told(custom)),
            ("openai", told(manifest("openai", Some("gpt")))),
        ];
        fs::remove_dir_all(&home).unwrap();
        for (kind, text) in &kinds {
            let mcp = text.contains("MCP server `miniphant`");
            let cli = text.contains("/opt/mph");
            match *kind {
                // Harnesses seen to take the hub's MCP server: the server only.
                "opencode" | "codex" | "claude" | "omp" | "grok" => {
                    assert!(mcp && !cli, "{kind}: {text}")
                }
                // Those that may not: the command line only.
                "gemini" | "custom" => {
                    assert!(!mcp && cli, "{kind}: {text}");
                    assert!(text.contains("/opt/mph app call <app> <tool>"), "{kind}");
                }
                // A model: its tools, which are not a server to it.
                _ => assert!(!mcp && !cli, "{kind}: {text}"),
            }
            assert!(text.contains("`remember`") == !cli, "{kind}: {text}");
            // Skills by name and description, read by tool or, without the
            // hub's tools, as files.
            assert!(
                text.contains("`report`: How to report.") && text.contains("`secret`"),
                "{kind}: {text}"
            );
            assert!(!text.contains("Steps."), "{kind}: {text}");
            assert!(text.contains("`skill_read`") == !cli, "{kind}: {text}");
            assert!(
                text.contains("/skills/<name>/SKILL.md") == cli,
                "{kind}: {text}"
            );
            assert!(
                text.contains("mail") && text.contains("Calls that send"),
                "{kind}"
            );
        }
    }

    #[test]
    fn omp_is_told_each_tool_by_the_name_it_gives_it() {
        let long = format!("mail__{}", "x".repeat(60));
        let overlay = approval_overlay([
            "remember",
            "notes__read_note",
            "Mail.Send-Now",
            "miniphant__ping",
            "__",
            &long,
        ]);
        assert_eq!(
            overlay,
            "tools:\n  approval:\n\
             \x20   mcp__miniphant_remember: allow\n\
             \x20   mcp__miniphant_notes_read_note: allow\n\
             \x20   mcp__miniphant_mail_send_now: allow\n\
             \x20   mcp__miniphant_ping: allow\n\
             \x20   mcp__miniphant_tool: allow\n",
        );
    }

    #[test]
    fn a_bot_made_again_under_a_name_is_another_incarnation() {
        let home = std::env::temp_dir().join(format!("mphantd-incarnation-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let make = || create(&home, "pal", "Pal", "opencode", None, None, "").unwrap();
        make();
        let first = incarnation(&home, "pal").unwrap();
        assert_eq!(incarnation(&home, "pal").unwrap(), first);
        bound(&home, "pal", Some(&first), 0).unwrap();
        assert!(bound(&home, "pal", Some("another"), u64::MAX).is_err());

        // Removed and made again, or deleted by hand and made again: the
        // bot of that name now is not the one bound to.
        remove(&home, "pal").unwrap();
        let gone = format!("{:#}", bound(&home, "pal", Some(&first), 0).unwrap_err());
        assert_eq!(gone, "its bot `pal` no longer exists");
        assert!(incarnation(&home, "pal").is_err());
        assert!(!dir(&home, "pal").unwrap().exists());
        make();
        let replaced = format!("{:#}", bound(&home, "pal", Some(&first), 0).unwrap_err());
        assert!(replaced.contains("removed or replaced"), "{replaced}");
        let second = incarnation(&home, "pal").unwrap();
        assert_ne!(second, first);
        fs::remove_dir_all(dir(&home, "pal").unwrap()).unwrap();
        make();
        assert!(bound(&home, "pal", Some(&second), 0).is_err());

        // What a bot left behind in its directory is not taken over.
        let third = incarnation(&home, "pal").unwrap();
        fs::remove_file(dir(&home, "pal").unwrap().join("bot.toml")).unwrap();
        make();
        assert!(bound(&home, "pal", Some(&third), 0).is_err());
        assert_ne!(incarnation(&home, "pal").unwrap(), third);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_client_from_before_incarnations_keeps_only_a_bot_that_was_there_for_it() {
        predates("pal", Some(100), 100).unwrap();
        predates("pal", Some(99), 100).unwrap();
        let later = format!("{:#}", predates("pal", Some(101), 100).unwrap_err());
        assert!(later.contains("made after it"), "{later}");
        // Where the file system does not say when the bot was made, the
        // client is refused rather than guessed about.
        let unknown = format!("{:#}", predates("pal", None, u64::MAX).unwrap_err());
        assert!(unknown.contains("does not record"), "{unknown}");
    }
}
