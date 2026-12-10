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
//! .mphant/        the bot's own pairing link, so a harness can call `mph`
//! ```

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use mphant_protocol::{Capabilities, EngineChoice, EngineKind, MAX_NOTES_BYTES, Routine};

use crate::problem::Subject;
use crate::vault::Vault;
use crate::{apps, routines, store};

struct Harness {
    name: &'static str,
    /// What people call it.
    title: &'static str,
    command: &'static [&'static str],
}

/// Harnesses known by name, with the command that makes each speak the
/// Agent Client Protocol on its standard streams.
const HARNESSES: &[Harness] = &[
    Harness { name: "opencode", title: "OpenCode", command: &["opencode", "acp"] },
    Harness { name: "codex", title: "Codex", command: &["npx", "-y", "@agentclientprotocol/codex-acp"] },
    Harness { name: "claude", title: "Claude Code", command: &["npx", "-y", "@agentclientprotocol/claude-agent-acp"] },
    Harness { name: "gemini", title: "Gemini CLI", command: &["gemini", "--acp"] },
    Harness { name: "omp", title: "omp", command: &["omp", "acp"] },
    Harness { name: "hermes", title: "Hermes", command: &["hermes", "acp"] },
    Harness { name: "kimi", title: "Kimi Code", command: &["kimi", "acp"] },
];

struct Provider {
    name: &'static str,
    /// What people call it.
    title: &'static str,
    /// The base address of its OpenAI-compatible API.
    base_url: &'static str,
    needs_key: bool,
}

/// Model providers known by name. The key is the vault secret named like
/// the provider.
///
/// Zhipu (GLM) and Moonshot (Kimi) run one platform for mainland China and
/// one for everywhere else, with separate accounts and keys; the `-cn` names
/// are the mainland ones. DeepSeek has a single address.
const PROVIDERS: &[Provider] = &[
    Provider { name: "openai", title: "OpenAI", base_url: "https://api.openai.com/v1", needs_key: true },
    Provider { name: "anthropic", title: "Anthropic", base_url: "https://api.anthropic.com/v1", needs_key: true },
    Provider { name: "google", title: "Google Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", needs_key: true },
    Provider { name: "xai", title: "xAI", base_url: "https://api.x.ai/v1", needs_key: true },
    Provider { name: "openrouter", title: "OpenRouter", base_url: "https://openrouter.ai/api/v1", needs_key: true },
    Provider { name: "groq", title: "Groq", base_url: "https://api.groq.com/openai/v1", needs_key: true },
    Provider { name: "deepseek", title: "DeepSeek", base_url: "https://api.deepseek.com", needs_key: true },
    Provider { name: "zhipu", title: "GLM", base_url: "https://api.z.ai/api/paas/v4", needs_key: true },
    Provider { name: "zhipu-cn", title: "GLM", base_url: "https://open.bigmodel.cn/api/paas/v4", needs_key: true },
    Provider { name: "moonshot", title: "Kimi", base_url: "https://api.moonshot.ai/v1", needs_key: true },
    Provider { name: "moonshot-cn", title: "Kimi", base_url: "https://api.moonshot.cn/v1", needs_key: true },
    Provider { name: "ollama", title: "Ollama", base_url: "http://127.0.0.1:11434/v1", needs_key: false },
];

/// The engine `name` as people call it, e.g. `DeepSeek` for `deepseek`. An
/// engine not known by name is called what the user called it.
pub fn spoken(name: &str) -> &str {
    let harness = HARNESSES.iter().find(|h| h.name == name).map(|h| h.title);
    let provider = PROVIDERS.iter().find(|p| p.name == name).map(|p| p.title);
    harness.or(provider).unwrap_or(name)
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    title: String,
    engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cwd: Option<PathBuf>,
    /// A harness not known by name: the command that speaks ACP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    command: Option<Vec<String>>,
    /// A provider not known by name: its OpenAI-compatible base address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    /// The vault secret holding the key for `base_url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

/// What answers for a bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Engine {
    /// A coding harness with its own tools, model settings and sign-in.
    Harness { command: Vec<String> },
    /// A model called directly. It can only use the tools the hub gives it.
    Provider {
        base_url: String,
        /// Name of the vault secret holding the API key.
        key: Option<String>,
        model: String,
    },
}

impl Engine {
    pub fn kind(&self) -> EngineKind {
        match self {
            Self::Harness { .. } => EngineKind::Harness,
            Self::Provider { .. } => EngineKind::Provider,
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        capabilities(self.kind())
    }
}

/// What a bot can do on an engine of `kind`, as the hub runs it today. A
/// harness is a program on this machine with its own shell, files, tools
/// and session, resumed over ACP. A provider only answers: the hub runs
/// its tools and sends the conversation every turn. Neither is given
/// images or a screen yet.
pub fn capabilities(kind: EngineKind) -> Capabilities {
    let harness = kind == EngineKind::Harness;
    Capabilities {
        shell: harness,
        files: harness,
        own_tools: harness,
        resumes: harness,
        images: false,
        computer_use: false,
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
}

impl Definition {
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
                Engine::Harness { .. } => None,
            },
        }
    }
}

/// Only loopback addresses may be reached without TLS.
fn encrypted_or_local(base_url: &str) -> bool {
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
        return Ok(Engine::Harness {
            command: command.clone(),
        });
    }
    if let Some(known) = HARNESSES.iter().find(|known| known.name == name) {
        return Ok(Engine::Harness {
            command: known.command.iter().map(|&part| part.to_owned()).collect(),
        });
    }
    let Some((base_url, key)) = provider(name, manifest.base_url.as_deref(), manifest.key.as_deref())?
    else {
        let known: Vec<&str> = HARNESSES
            .iter()
            .map(|h| h.name)
            .chain(PROVIDERS.iter().map(|p| p.name))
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
    })
}

/// Every bot, by name, and why any were skipped. A bot whose files cannot
/// be read is left out so one broken definition does not hide the others.
pub fn list(home: &Path) -> Result<(Vec<Definition>, Vec<String>)> {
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
            Err(e) => skipped.push(format!("skipping bot `{name}`: {e:#}")),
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
    let dir = dir(home, name)?;
    let manifest = manifest(title, engine_name, model, cwd, None)?;
    if !store::create_private(&dir.join("bot.toml"), toml::to_string(&manifest)?.as_bytes())? {
        bail!("a bot named `{name}` already exists");
    }
    write_instructions(&dir, &manifest.title, instructions)?;
    store::write_private(&dir.join("MEMORY.md"), b"")?;
    store::create_private(&home.join("USER.md"), b"")?;
    load(home, name)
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
    if title.trim().is_empty() {
        bail!("a bot needs a title");
    }
    let engine_name = engine_name.trim();
    let old = old.filter(|old| old.engine == engine_name);
    let (command, base_url, key) = match old {
        Some(old) => (old.command, old.base_url, old.key),
        None => (None, None, None),
    };
    let manifest = Manifest {
        title: title.trim().to_owned(),
        engine: engine_name.to_owned(),
        model: model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty()),
        cwd: cwd.map(resolve_cwd).transpose()?,
        command,
        base_url,
        key,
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
        if manifest.base_url.is_none() {
            manifest.key = None;
        }
        let cwd = manifest.cwd.take();
        let engine = engine(&manifest).context("in its bot.toml")?;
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
        Engine::Harness { command } if !installed(&command[0]) => {
            Some(format!("`{}` is not installed on this machine", command[0]))
        }
        Engine::Provider { key: Some(key), .. } if !vault.names().unwrap_or_default().contains(key) => {
            Some(format!("the key `{key}` is not in this hub's vault; store it with `mphd vault set {key}`"))
        }
        _ => None,
    }
}

/// Whether `program` can be started by name.
fn installed(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// The engines known by name, and whether each could answer right now.
pub fn engines(vault: &Vault) -> Vec<EngineChoice> {
    let secrets = vault.names().unwrap_or_default();
    let harnesses = HARNESSES.iter().map(|harness| EngineChoice {
        name: harness.name.to_owned(),
        kind: EngineKind::Harness,
        ready: installed(harness.command[0]),
        capabilities: capabilities(EngineKind::Harness),
    });
    let providers = PROVIDERS.iter().map(|provider| EngineChoice {
        name: provider.name.to_owned(),
        kind: EngineKind::Provider,
        ready: !provider.needs_key || secrets.contains(provider.name),
        capabilities: capabilities(EngineKind::Provider),
    });
    harnesses.chain(providers).collect()
}

pub fn remove(home: &Path, name: &str) -> Result<()> {
    let dir = dir(home, name)?;
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => Err(e).with_context(|| format!("cannot remove {}", dir.display())),
    }
}

pub fn memory_path(bot: &Definition) -> PathBuf {
    bot.dir.join("MEMORY.md")
}

/// What the engine is told before the conversation: who the bot is, what it
/// knows, and how it reaches Miniphant. A harness runs commands, so it gets
/// the `mph` command line at `cli`; a model called directly gets tools
/// instead and is told so.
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
        text.push_str(&format!("What you remembered so far:\n\n{}\n", memory.trim()));
    }
    text.push_str(&format!(
        "\n## Miniphant\n\n\
         You are the bot `{name}`, running under Miniphant. The user talks to you \
         in a chat on their phone or computer and is often away, so write short, \
         plain replies. What you remember is the only thing you keep when a \
         conversation is started over.\n\n"
    ));
    let apps: Vec<String> = apps::load(home)?.into_iter().map(|a| a.name).collect();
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
            text.push_str(
                "Your tools are how you act: `remember` keeps a lasting fact, `notify` \
                 reaches the user's devices even when they are not looking at this \
                 chat, the `routine` tools make you start work by yourself on a \
                 schedule (use them when the user asks for something recurring), and \
                 the `session` tools let you see and instruct the coding agents on \
                 this machine.\n",
            );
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
            "\nCalls that send, share, post or delete wait until the user approves \
             them on one of their devices. That can take minutes; wait for the \
             result. A call that is denied or refused is final: do not try to \
             reach the same end another way.\n",
        );
    }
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
        for bad in ["", "..", "../x", "a/b", "A", "-x", "a b", "a.b", &"a".repeat(33)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    fn manifest(engine: &str, model: Option<&str>) -> Manifest {
        Manifest {
            title: "T".into(),
            engine: engine.into(),
            model: model.map(str::to_owned),
            cwd: None,
            command: None,
            base_url: None,
            key: None,
        }
    }

    #[test]
    fn engines_resolve_to_a_harness_or_a_provider() {
        let Engine::Harness { command } = engine(&manifest("opencode", None)).unwrap() else {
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

        assert!(engine(&manifest("openai", None)).is_err(), "a provider needs a model");
        assert!(engine(&manifest("emacs", None)).is_err());
    }

    #[test]
    fn engines_are_called_what_people_call_them() {
        assert_eq!(spoken("deepseek"), "DeepSeek");
        assert_eq!(spoken("moonshot-cn"), "Kimi");
        assert_eq!(spoken("claude"), "Claude Code");
        assert_eq!(spoken("my-own"), "my-own");
    }

    #[test]
    fn deepseek_glm_and_kimi_are_engines_by_name() {
        // Each platform has its own key, so each name has its own secret.
        for (name, base_url) in [
            ("deepseek", "https://api.deepseek.com"),
            ("zhipu", "https://api.z.ai/api/paas/v4"),
            ("zhipu-cn", "https://open.bigmodel.cn/api/paas/v4"),
            ("moonshot", "https://api.moonshot.ai/v1"),
            ("moonshot-cn", "https://api.moonshot.cn/v1"),
        ] {
            let expected = Engine::Provider {
                base_url: base_url.into(),
                key: Some(name.into()),
                model: "m".into(),
            };
            assert_eq!(engine(&manifest(name, Some("m"))).unwrap(), expected, "{name}");
            assert!(valid_name(name), "`{name}` must be usable as a vault secret's name");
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

        let Engine::Harness { command } = engine(&manifest("kimi", None)).unwrap() else {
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
}
