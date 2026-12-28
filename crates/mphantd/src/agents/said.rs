//! What a harness says of itself: its version, whether the user is signed in,
//! its models and what it uses when nothing is chosen. Each is asked with its
//! own commands, or read from its own files where those say it sooner. None
//! of them signs anybody in, opens a browser or writes a setting.
//!
//! What they print may hold an address or part of a key. Only the words made
//! here leave this module, and nothing is logged.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use mphant_protocol::{AgentAccount, AgentModel, Why};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

use super::{Known, isolate, tagged_window, with_effort};
use crate::start;

/// The most of an answer that is read. omp's two hundred models are 80 kB.
const MOST: u64 = 8 << 20;

/// What one harness said. What it did not say is none: it did not answer in
/// time, or not in a way that is understood.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    pub version: Option<String>,
    pub account: AgentAccount,
    pub models: Option<Models>,
}

impl Said {
    /// Whether `harness` said all there is to hear of it.
    pub fn is_whole(&self, harness: &Known) -> bool {
        let told = matches!(
            harness.name,
            "claude" | "codex" | "omp" | "pi" | "opencode" | "grok" | "agy"
        );
        let models = self.models.is_some() || self.account == AgentAccount::SignedOut;
        self.version.is_some() && (models || !told)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Models {
    pub list: Vec<AgentModel>,
    pub default: Option<String>,
    pub default_effort: Option<String>,
    /// Why there are none to choose from.
    pub detail: Option<String>,
    /// The kind of that.
    pub why: Option<Why>,
    /// Other names it has for them ([`super::Listed::names`]).
    pub names: Vec<(String, String)>,
    /// How many tokens each takes ([`super::Listed::windows`]), as far as it
    /// says so.
    pub windows: HashMap<String, u64>,
}

/// The environment programs have in the user's terminals.
#[derive(Debug, Clone, Default)]
pub(crate) struct Env(BTreeMap<OsString, OsString>);

impl Env {
    /// This process's own.
    pub fn own() -> Self {
        Self(std::env::vars_os().collect())
    }

    /// What `env -0` printed.
    pub fn read(bytes: &[u8]) -> Self {
        use std::os::unix::ffi::OsStrExt;
        let pairs = bytes.split(|&b| b == 0).filter_map(|pair| {
            let at = pair.iter().position(|&b| b == b'=')?;
            let (name, value) = (&pair[..at], &pair[at + 1..]);
            Some((
                OsStr::from_bytes(name).into(),
                OsStr::from_bytes(value).into(),
            ))
        });
        Self(pairs.collect())
    }

    pub fn path(&self) -> &OsStr {
        self.os("PATH").unwrap_or_default()
    }

    fn os(&self, name: &str) -> Option<&OsStr> {
        self.0
            .get(OsStr::new(name))
            .map(OsString::as_os_str)
            .filter(|value| !value.is_empty())
    }

    pub fn vars(&self) -> &BTreeMap<OsString, OsString> {
        &self.0
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.os(name)?.to_str()
    }

    /// The folder `name` says, else `usual` in the home folder.
    fn folder(&self, name: &str, usual: &str) -> PathBuf {
        match self.os(name) {
            Some(folder) => folder.into(),
            None => Path::new(self.os("HOME").unwrap_or_default()).join(usual),
        }
    }
}

/// A harness's program, and how it is run.
pub(crate) struct Asked<'a> {
    pub program: &'a Path,
    pub env: &'a Env,
    /// How long each of its commands may take.
    pub limit: Duration,
}

struct Answer {
    ok: bool,
    out: Vec<u8>,
    err: Vec<u8>,
}

impl Asked<'_> {
    /// Runs it with `args`, away from any terminal it could ask something in.
    /// None when it did not end in time; then all it started is ended too.
    async fn run(&self, args: &[&str], input: &str) -> Option<Answer> {
        let mut command = Command::new(self.program);
        command
            .args(args)
            .env_clear()
            .envs(&self.env.0)
            // It is only asked: no time to look for a newer one.
            .env("DISABLE_AUTOUPDATER", "1")
            .env("GROK_DISABLE_AUTOUPDATER", "1")
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "1")
            .env("NO_COLOR", "1")
            // Not in a project, whose settings are not everybody's.
            .current_dir(self.env.folder("HOME", ""))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        isolate(&mut command);
        let mut child = start::spawn(&mut command).await.ok()?;
        let group = i32::try_from(child.id()?).ok()?;
        let mut stdin = child.stdin.take()?;
        let (stdout, stderr) = (child.stdout.take()?, child.stderr.take()?);
        let answer = async {
            // One that does not read may be done all the same.
            let give = async {
                let _ = stdin.write_all(input.as_bytes()).await;
                drop(stdin);
            };
            let ((), out, err) = tokio::join!(give, all(stdout), all(stderr));
            let ok = child.wait().await.ok()?.success();
            Some(Answer { ok, out, err })
        };
        let answered = timeout(self.limit, answer).await;
        if answered.is_err() {
            // SAFETY: only sends a signal. The group's leader was not waited
            // for, so its number is still this group's.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
        answered.ok().flatten()
    }

    /// What it prints for `args` when it succeeds.
    async fn printed(&self, args: &[&str]) -> Option<Vec<u8>> {
        let answer = self.run(args, "").await?;
        answer.ok.then_some(answer.out)
    }

    async fn json<T: DeserializeOwned>(&self, args: &[&str]) -> Option<T> {
        serde_json::from_slice(&self.printed(args).await?).ok()
    }

    async fn version(&self) -> Option<String> {
        let answer = self.run(&["--version"], "").await?;
        let said = |bytes: &[u8]| version(&String::from_utf8_lossy(bytes));
        answer
            .ok
            .then(|| said(&answer.out).or_else(|| said(&answer.err)))
            .flatten()
    }

    /// Everything it says of itself.
    pub async fn ask(&self, harness: &Known) -> Said {
        match harness.name {
            "claude" => self.claude().await,
            "codex" => self.codex().await,
            "omp" => self.omp().await,
            "pi" => self.pi().await,
            "opencode" => self.opencode().await,
            "grok" => self.grok().await,
            "agy" => self.agy().await,
            _ => Said {
                version: self.version().await,
                ..Said::default()
            },
        }
    }

    async fn claude(&self) -> Said {
        // It answers what an app that hosts it asks first, and ends with its
        // input. Without the user's hooks and plugins, and with no prompt.
        const HOSTED: &[&str] = &[
            "-p",
            "--safe-mode",
            "--no-session-persistence",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
        ];
        const QUESTIONS: &str = concat!(
            r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#,
            "\n",
            r#"{"type":"control_request","request_id":"settings","request":{"subtype":"get_settings"}}"#,
            "\n",
        );
        let (version, account, hosted) = tokio::join!(
            self.version(),
            self.run(&["auth", "status", "--json"], ""),
            self.run(HOSTED, QUESTIONS),
        );
        let config = self.env.folder("CLAUDE_CONFIG_DIR", ".claude");
        let models = hosted.and_then(|said| claude_models(&said.out));
        Said {
            version,
            account: account.map_or(AgentAccount::Unknown, |said| claude_account(&said.out)),
            models: models.map(|models| Models {
                windows: claude_windows(&models, &claude_catalog(&config)),
                ..models
            }),
        }
    }

    async fn codex(&self) -> Said {
        let home = self.env.folder("CODEX_HOME", ".codex");
        let models = async {
            // What it fetched last is what the account has; what it was
            // shipped with is the next best.
            let kept = std::fs::read(home.join("models_cache.json")).ok();
            let models = match kept.as_deref().and_then(codex_models) {
                Some(models) => models,
                None => codex_models(&self.printed(&["debug", "models", "--bundled"]).await?)?,
            };
            let config = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
            Some(codex_default(models, &config))
        };
        let (version, status, models) =
            tokio::join!(self.version(), self.run(&["login", "status"], ""), models);
        Said {
            version,
            account: status.map_or(AgentAccount::Unknown, |said| {
                codex_account(said.ok, &[said.out, said.err].concat())
            }),
            models,
        }
    }

    async fn omp(&self) -> Said {
        let (version, listed, roles, level) = tokio::join!(
            self.version(),
            self.json(&["models", "--json"]),
            self.json(&["config", "get", "modelRoles", "--json"]),
            self.json(&["config", "get", "defaultThinkingLevel", "--json"]),
        );
        let (account, models) = match listed {
            Some(listed) => omp_models(listed, roles, level),
            None => (AgentAccount::Unknown, None),
        };
        Said {
            version,
            account,
            models,
        }
    }

    async fn pi(&self) -> Said {
        // It answers a program that drives it, and ends with its input.
        // Without the user's extensions, which would take that for a session:
        // the models they bring are only on its list.
        const DRIVEN: &[&str] = &["--mode", "rpc", "--no-session", "--offline", "-ne"];
        const QUESTIONS: &str = concat!(
            r#"{"type":"get_available_models"}"#,
            "\n",
            r#"{"type":"get_state"}"#,
            "\n",
        );
        let (version, driven, listed) = tokio::join!(
            self.version(),
            self.run(DRIVEN, QUESTIONS),
            self.printed(&["--list-models", "--offline"]),
        );
        let agent = self.env.folder("PI_CODING_AGENT_DIR", ".pi/agent");
        let settings = std::fs::read(agent.join("settings.json")).unwrap_or_default();
        let (account, models) = pi_models(
            driven.filter(|said| said.ok).map(|said| said.out),
            listed.map(|out| String::from_utf8_lossy(&out).into_owned()),
            serde_json::from_slice(&settings).unwrap_or_default(),
        );
        Said {
            version,
            account,
            models,
        }
    }

    async fn opencode(&self) -> Said {
        let version = self.version().await;
        let major = version.as_deref().and_then(|v| v.split('.').next());
        // The second one's commands are others, and may start its server.
        if major != Some("1") {
            let detail = "Miniphant can choose a model for opencode 1 only.";
            return Said {
                models: version.is_some().then(|| Models {
                    detail: Some(detail.to_owned()),
                    why: Some(Why::NoModels {
                        agent: "opencode".to_owned(),
                        version: version.clone(),
                        lists: Some("1".to_owned()),
                    }),
                    ..Models::default()
                }),
                version,
                account: AgentAccount::Unknown,
            };
        }
        let Some(printed) = self.printed(&["models", "--verbose"]).await else {
            return Said {
                version,
                ..Said::default()
            };
        };
        let Models { list, windows, .. } = opencode_models(&String::from_utf8_lossy(&printed));
        let read = |path: PathBuf| std::fs::read_to_string(path).ok();
        let auth = self.env.folder("XDG_DATA_HOME", ".local/share");
        let auth = read(auth.join("opencode/auth.json"));
        let state = opencode_state(self.env);
        let config = self.env.folder("XDG_CONFIG_HOME", ".config");
        // Each counts over those before it.
        let files = ["config.json", "opencode.json", "opencode.jsonc"];
        let mut configs: Vec<String> = files
            .iter()
            .filter_map(|file| read(config.join("opencode").join(file)))
            .collect();
        configs.extend(self.env.get("OPENCODE_CONFIG_CONTENT").map(str::to_owned));
        Said {
            version,
            account: opencode_account(&list, auth.as_deref()),
            models: Some(Models {
                default: opencode_default(&list, &configs, state.as_deref()),
                list,
                windows,
                ..Models::default()
            }),
        }
    }

    async fn grok(&self) -> Said {
        let config = self.env.folder("GROK_HOME", ".grok").join("config.toml");
        let config = std::fs::read_to_string(config).unwrap_or_default();
        let (version, listed, who) = tokio::join!(
            self.version(),
            self.printed(&["models"]),
            self.json(&["whoami", "--format", "json"]),
        );
        let listed = listed.map(|out| String::from_utf8_lossy(&out).into_owned());
        let (account, models) = grok_models(listed.as_deref(), who, &config);
        Said {
            version,
            account,
            models,
        }
    }
}

impl Asked<'_> {
    async fn agy(&self) -> Said {
        let (version, status, listed) = tokio::join!(
            self.version(),
            self.run(&["login", "--status"], ""),
            // Signed out it says so, and no more.
            self.printed(&["models"]),
        );
        let settings = self.env.folder("HOME", "");
        let settings = settings.join(".gemini/antigravity-cli/settings.json");
        let settings = std::fs::read(settings).unwrap_or_default();
        let settings: Value = serde_json::from_slice(&settings).unwrap_or_default();
        Said {
            version,
            account: status.map_or(AgentAccount::Unknown, |said| {
                agy_account(said.ok, &[said.out, said.err].concat())
            }),
            models: listed.and_then(|listed| {
                agy_models(
                    &String::from_utf8_lossy(&listed),
                    settings["model"].as_str(),
                )
            }),
        }
    }
}

async fn all(from: impl AsyncRead + Unpin) -> Vec<u8> {
    let mut bytes = Vec::new();
    let _ = from.take(MOST).read_to_end(&mut bytes).await;
    bytes
}

/// The first number with a dot, or alone on its line, in what a program
/// prints for `--version`: `2.1.358 (Claude Code)`, `codex-cli 0.178.0`,
/// `omp/19.8.14`.
fn version(said: &str) -> Option<String> {
    said.split(|c: char| c.is_whitespace() || matches!(c, '/' | '(' | ')' | ','))
        .map(|word| word.strip_prefix('v').unwrap_or(word))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(|word| {
            let end = word.find(|c: char| !(c.is_ascii_alphanumeric() || ".-+".contains(c)));
            word[..end.unwrap_or(word.len())].to_owned()
        })
}

fn signed_in(with: impl Into<String>) -> AgentAccount {
    AgentAccount::SignedIn { with: with.into() }
}

/// How many providers there are to use, for a harness that has no account
/// of its own.
fn providers(count: usize) -> AgentAccount {
    match count {
        0 => AgentAccount::SignedOut,
        1 => signed_in("1 provider"),
        n => signed_in(format!("{n} providers")),
    }
}

// ── Claude Code ────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatus {
    logged_in: bool,
    #[serde(default)]
    auth_method: String,
    #[serde(default)]
    api_provider: Option<String>,
    #[serde(default)]
    subscription_type: Option<String>,
}

fn claude_account(said: &[u8]) -> AgentAccount {
    let Ok(status) = serde_json::from_slice::<ClaudeStatus>(said) else {
        return AgentAccount::Unknown;
    };
    if !status.logged_in {
        return AgentAccount::SignedOut;
    }
    match status.api_provider.as_deref() {
        Some("bedrock") => return signed_in("Amazon Bedrock"),
        Some("vertex") => return signed_in("Google Vertex"),
        Some("foundry") => return signed_in("Microsoft Foundry"),
        _ => {}
    }
    match (status.auth_method.as_str(), status.subscription_type) {
        ("api_key", _) => signed_in("API key"),
        // One word, whatever a later version puts there.
        (_, Some(plan)) if plan.chars().all(|c| c.is_ascii_alphabetic()) && !plan.is_empty() => {
            let (first, rest) = plan.split_at(1);
            signed_in(format!("Claude {}{rest}", first.to_ascii_uppercase()))
        }
        _ => signed_in("Claude"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeModel {
    value: String,
    #[serde(default)]
    resolved_model: Option<String>,
    display_name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
}

fn claude_models(said: &[u8]) -> Option<Models> {
    let mut rows = None;
    let mut applied = Value::Null;
    for line in said.split(|&b| b == b'\n') {
        let Ok(mut line) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if let Some(models) = line.pointer_mut("/response/response/models") {
            rows = serde_json::from_value::<Vec<ClaudeModel>>(models.take()).ok();
        } else if let Some(settings) = line.pointer_mut("/response/response/applied") {
            applied = settings.take();
        }
    }
    let rows = rows?;
    // "Default" is what choosing nothing means.
    let rows = || rows.iter().filter(|row| row.value != "default");
    let default = applied["model"].as_str().map(|used| {
        rows()
            .find(|row| row.value == used || row.resolved_model.as_deref() == Some(used))
            .map_or(used, |row| &row.value)
            .to_owned()
    });
    let names = rows().filter_map(|row| Some((row.resolved_model.as_deref()?, &row.value)));
    let names = names.flat_map(|(model, id)| {
        [model.to_owned(), claude_name(model)].map(|name| (name, id.clone()))
    });
    Some(Models {
        default,
        names: names.collect(),
        default_effort: applied["effort"].as_str().map(str::to_owned),
        list: rows()
            .map(|row| AgentModel {
                id: row.value.clone(),
                title: row.display_name.clone(),
                detail: row.description.clone().filter(|text| !text.is_empty()),
                efforts: row.supported_effort_levels.clone(),
                default_effort: None,
            })
            .collect(),
        ..Models::default()
    })
}

#[derive(Default, Deserialize)]
struct ClaudeCatalog {
    catalog: ClaudeSurface,
}

#[derive(Default, Deserialize)]
struct ClaudeSurface {
    config: ClaudeConfig,
}

#[derive(Default, Deserialize)]
struct ClaudeConfig {
    models: Vec<ClaudeRow>,
}

#[derive(Deserialize)]
struct ClaudeRow {
    id: String,
    section: String,
    runtime: ClaudeRuntime,
}

#[derive(Deserialize)]
struct ClaudeRuntime {
    max_input_tokens: u64,
}

/// What Claude Code last fetched of the models an account has. The list it
/// tells an app has no sizes. There is a file for each account, and small ones
/// beside them that say something else.
fn claude_catalog(config: &Path) -> Vec<ClaudeRow> {
    let files = std::fs::read_dir(config.join("cache/model-catalog"));
    let files = files.into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    files.sort_unstable();
    let latest = files.iter().rev().find_map(|(_, path)| {
        let catalog = serde_json::from_slice::<ClaudeCatalog>(&std::fs::read(path).ok()?);
        Some(catalog.ok()?.catalog.config.models)
    });
    latest.unwrap_or_default()
}

/// How many tokens the models take, by their full names and by what the list
/// calls them. The catalog has the most a model can take. Those it keeps under
/// `overflow`, the older ones, may take that only when their name asks for it
/// (`claude-opus-4-6[1m]`), so it says nothing of them.
fn claude_windows(models: &Models, catalog: &[ClaudeRow]) -> HashMap<String, u64> {
    let rows = catalog.iter().filter(|row| row.section == "main");
    let mut windows: HashMap<String, u64> = rows
        .map(|row| (row.id.clone(), row.runtime.max_input_tokens))
        .collect();
    for (name, id) in &models.names {
        if let Some(window) = tagged_window(name).or_else(|| windows.get(name).copied()) {
            windows.insert(id.clone(), window);
        }
    }
    windows
}

/// What Claude Code's screen calls the model `claude-opus-5-6`: `opus 5.6`.
fn claude_name(model: &str) -> String {
    let is_date = |part: &&str| part.len() == 8 && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts = model.trim_start_matches("claude-").split('-');
    let first = parts.next().unwrap_or_default();
    let number: Vec<&str> = parts.filter(|part| !is_date(part)).collect();
    format!("{first} {}", number.join("."))
}

// ── Codex ──────────────────────────────────────────────────────────────

/// Its words for an API key hold a part of it, so none of them is passed on.
fn codex_account(ok: bool, said: &[u8]) -> AgentAccount {
    let said = String::from_utf8_lossy(said);
    if said.contains("Not logged in") {
        AgentAccount::SignedOut
    } else if !ok {
        AgentAccount::Unknown
    } else if said.contains("ChatGPT") {
        signed_in("ChatGPT")
    } else if said.contains("API key") {
        signed_in("API key")
    } else {
        signed_in("")
    }
}

#[derive(Deserialize)]
struct CodexModels {
    models: Vec<CodexModel>,
}

#[derive(Deserialize)]
struct CodexModel {
    slug: String,
    display_name: String,
    #[serde(default)]
    description: Option<String>,
    visibility: String,
    #[serde(default)]
    priority: i64,
    #[serde(default)]
    default_reasoning_level: Option<String>,
    #[serde(default)]
    supported_reasoning_levels: Vec<CodexEffort>,
    #[serde(default)]
    context_window: Option<u64>,
    /// How much of it Codex fills.
    #[serde(default)]
    effective_context_window_percent: Option<u64>,
}

#[derive(Deserialize)]
struct CodexEffort {
    effort: String,
}

/// The models it offers, the first one its own choice.
fn codex_models(said: &[u8]) -> Option<Models> {
    let CodexModels { mut models } = serde_json::from_slice(said).ok()?;
    let windows = models.iter().filter_map(|model| {
        let percent = model.effective_context_window_percent.unwrap_or(100);
        let window = model.context_window?.saturating_mul(percent) / 100;
        Some((model.slug.clone(), window))
    });
    let windows = windows.collect();
    models.retain(|model| model.visibility == "list");
    models.sort_by_key(|model| model.priority);
    let list = models.into_iter().map(|model| AgentModel {
        id: model.slug,
        title: model.display_name,
        detail: model.description.filter(|text| !text.is_empty()),
        efforts: (model.supported_reasoning_levels.into_iter())
            .map(|level| level.effort)
            .collect(),
        default_effort: model.default_reasoning_level,
    });
    let list: Vec<_> = list.collect();
    (!list.is_empty()).then_some(Models {
        list,
        windows,
        ..Models::default()
    })
}

fn codex_default(models: Models, config: &str) -> Models {
    let config: toml::Table = config.parse().unwrap_or_default();
    let set = |key: &str| config.get(key)?.as_str().map(str::to_owned);
    // The user's own size counts for every model, as far as that can take it;
    // what came of it is only in the rollout.
    let sized = config.contains_key("model_context_window");
    Models {
        default: set("model").or_else(|| Some(models.list.first()?.id.clone())),
        default_effort: set("model_reasoning_effort"),
        windows: if sized {
            HashMap::new()
        } else {
            models.windows
        },
        ..models
    }
}

// ── omp ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct OmpModels {
    models: Vec<OmpModel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OmpModel {
    selector: String,
    provider: String,
    name: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    thinking: Option<Vec<String>>,
    #[serde(default)]
    context_window: Option<u64>,
}

/// It lists the models of the providers it can use, and no others.
fn omp_models(
    said: OmpModels,
    roles: Option<Value>,
    level: Option<Value>,
) -> (AgentAccount, Option<Models>) {
    let mut models = said.models;
    models.retain(|model| model.kind.as_deref().is_none_or(|kind| kind == "chat"));
    let account = {
        let named: BTreeSet<&str> = models.iter().map(|m| m.provider.as_str()).collect();
        providers(named.len())
    };
    let windows = models
        .iter()
        .filter_map(|model| Some((model.selector.clone(), model.context_window?)))
        .collect();
    let list: Vec<AgentModel> = models
        .into_iter()
        .map(|model| AgentModel {
            id: model.selector,
            title: model.name,
            detail: Some(model.provider),
            efforts: model.thinking.unwrap_or_default(),
            default_effort: None,
        })
        .collect();
    let mut default = roles
        .as_ref()
        .and_then(|roles| roles["value"]["default"].as_str())
        .map(str::to_owned);
    let mut effort = level
        .as_ref()
        .and_then(|level| level["value"].as_str())
        .map(str::to_owned);
    // `provider/id:level`; an id may have a colon of its own.
    let known = |id: &str| list.iter().any(|model| model.id == id);
    if let Some(set) = &default
        && !known(set)
        && let Some((id, level)) = set.rsplit_once(':')
        && known(id)
    {
        effort = Some(level.to_owned());
        default = Some(id.to_owned());
    }
    // Its status line leaves out who made the model.
    let names = list.iter().filter_map(|model| {
        let short = model.title.strip_prefix("Claude ")?;
        Some((short.to_owned(), model.id.clone()))
    });
    let models = Models {
        names: names.collect(),
        list,
        windows,
        default,
        default_effort: effort,
        ..Models::default()
    };
    (account, Some(models))
}

// ── pi ─────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PiModel {
    id: String,
    name: String,
    provider: String,
    #[serde(default)]
    reasoning: bool,
    #[serde(default)]
    context_window: Option<u64>,
    /// What the provider calls a level; null for one the model has not.
    #[serde(default)]
    thinking_level_map: BTreeMap<String, Value>,
}

impl PiModel {
    fn efforts(&self) -> Vec<String> {
        const LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];
        let has = |level: &&&str| match self.thinking_level_map.get(**level) {
            Some(named) => !named.is_null(),
            None => !matches!(**level, "xhigh" | "max"),
        };
        let levels = LEVELS.iter().filter(|_| self.reasoning).filter(has);
        levels.map(|&level| level.to_owned()).collect()
    }
}

/// What pi `driven` by a program said, the table it prints for
/// `--list-models`, and the user's settings, which name what is used where
/// only an extension has it.
fn pi_models(
    driven: Option<Vec<u8>>,
    listed: Option<String>,
    settings: Value,
) -> (AgentAccount, Option<Models>) {
    if driven.is_none() && listed.is_none() {
        return (AgentAccount::Unknown, None);
    }
    let mut known: Vec<PiModel> = Vec::new();
    let mut state = Value::Null;
    for line in driven.unwrap_or_default().split(|&b| b == b'\n') {
        let Ok(mut line) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        match line["command"].as_str() {
            Some("get_available_models") => {
                let models = line["data"]["models"].take();
                known = serde_json::from_value(models).unwrap_or_default();
            }
            Some("get_state") => state = line["data"].take(),
            _ => {}
        }
    }
    let id = |model: &PiModel| format!("{}/{}", model.provider, model.id);
    let named: BTreeSet<String> = known.iter().map(id).collect();
    // `provider  model  context  max-out  thinking  images`
    let rows = listed.iter().flat_map(|listed| listed.lines());
    let rows = rows.skip_while(|row| !row.starts_with("provider ")).skip(1);
    known.extend(rows.filter_map(|row| {
        let mut row = row.split_whitespace();
        let (provider, id) = (row.next()?.to_owned(), row.next()?.to_owned());
        let context_window = in_short(row.next()?);
        let reasoning = row.nth(1)? == "yes";
        (!named.contains(&format!("{provider}/{id}"))).then(|| PiModel {
            name: id.clone(),
            id,
            provider,
            reasoning,
            context_window,
            thinking_level_map: BTreeMap::new(),
        })
    }));

    let word = |value: &Value| value.as_str().map(str::to_owned);
    let both = |of: &Value, provider: &str, id: &str| {
        Some(format!("{}/{}", of[provider].as_str()?, of[id].as_str()?))
    };
    let set = both(&settings, "defaultProvider", "defaultModel");
    let set = set.filter(|set| !named.contains(set) && known.iter().any(|m| id(m) == *set));
    let (default, default_effort) = match set {
        Some(set) => (Some(set), word(&settings["defaultThinkingLevel"])),
        None => (
            both(&state["model"], "provider", "id"),
            word(&state["thinkingLevel"]),
        ),
    };
    let providers_of: BTreeSet<&str> = known.iter().map(|m| m.provider.as_str()).collect();
    let account = providers(providers_of.len());
    let models = Models {
        // Its last row leaves out the provider where there is only one.
        names: known.iter().map(|m| (m.id.clone(), id(m))).collect(),
        windows: (known.iter())
            .filter_map(|model| Some((id(model), model.context_window?)))
            .collect(),
        list: (known.iter())
            .map(|model| AgentModel {
                id: id(model),
                title: model.name.clone(),
                detail: Some(model.provider.clone()),
                efforts: model.efforts(),
                default_effort: None,
            })
            .collect(),
        default,
        default_effort,
        ..Models::default()
    };
    (account, Some(models))
}

/// The number `200K` or `1M` stands for.
fn in_short(said: &str) -> Option<u64> {
    let (number, unit) = match said.strip_suffix('K') {
        Some(number) => (number, 1e3),
        None => (said.strip_suffix('M')?, 1e6),
    };
    let number: f64 = number.parse().ok()?;
    Some((number * unit) as u64)
}

// ── opencode ───────────────────────────────────────────────────────────

/// Its own provider, some of whose models need no account.
const OPENCODE: &str = "opencode";

#[derive(Deserialize)]
struct OpencodeModel {
    name: String,
    #[serde(default)]
    variants: serde_json::Map<String, Value>,
    #[serde(default)]
    limit: OpencodeLimit,
}

/// 0 where it is not known.
#[derive(Default, Deserialize)]
#[serde(default)]
struct OpencodeLimit {
    context: u64,
}

/// A line `provider/id` and the model as JSON, for each.
fn opencode_models(said: &str) -> Models {
    let mut models = Models::default();
    let mut rest = said;
    while let Some((line, after)) = rest.split_once('\n') {
        rest = after;
        let id = line.trim();
        let Some((provider, _)) = id.split_once('/') else {
            continue;
        };
        if !rest.starts_with('{') {
            continue;
        }
        let mut objects = serde_json::Deserializer::from_str(rest).into_iter::<OpencodeModel>();
        let Some(Ok(model)) = objects.next() else {
            continue;
        };
        rest = &rest[objects.byte_offset()..];
        if model.limit.context > 0 {
            models.windows.insert(id.to_owned(), model.limit.context);
        }
        models.list.push(AgentModel {
            id: id.to_owned(),
            title: model.name,
            detail: Some(provider.to_owned()),
            efforts: in_order(model.variants.into_iter()),
            default_effort: None,
        });
    }
    models
}

/// The names of the variants that are not turned off, the smallest first as
/// far as they are known.
fn in_order(variants: impl Iterator<Item = (String, Value)>) -> Vec<String> {
    let mut names: Vec<String> = variants
        .filter(|(_, about)| about["disabled"] != true)
        .map(|(name, _)| name)
        .collect();
    names.sort_by_key(|name| rank(name));
    names
}

/// How much thought an effort stands for, beside others.
fn rank(effort: &str) -> usize {
    const ORDER: &[&str] = &[
        "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
    ];
    let mut order = ORDER.iter();
    order
        .position(|known| *known == effort)
        .unwrap_or(ORDER.len())
}

/// `auth` is its file of keys, of which only the providers are read.
fn opencode_account(list: &[AgentModel], auth: Option<&str>) -> AgentAccount {
    let of = |model: &AgentModel| model.id.split('/').next().map(str::to_owned);
    let mut named: BTreeSet<String> = list.iter().filter_map(of).collect();
    let free = named.remove(OPENCODE);
    let keys: Option<BTreeMap<String, serde::de::IgnoredAny>> =
        auth.and_then(|auth| serde_json::from_str(auth).ok());
    if keys.is_some_and(|keys| keys.contains_key(OPENCODE)) {
        named.insert(OPENCODE.to_owned());
    }
    match named.len() {
        0 if free => signed_in("free models"),
        n => providers(n),
    }
}

/// What opencode remembers of the models used last.
fn opencode_state(env: &Env) -> Option<String> {
    let state = env.folder("XDG_STATE_HOME", ".local/state");
    std::fs::read_to_string(state.join("opencode/model.json")).ok()
}

/// The effort opencode used last with `model`, which it goes on with whatever
/// its settings say.
pub(crate) fn opencode_effort(env: &Env, model: &str) -> Option<String> {
    let state: Value = serde_json::from_str(&opencode_state(env)?).ok()?;
    let used = state["variant"][model].as_str()?;
    (used != "default").then(|| used.to_owned())
}

/// The model its settings name, else the one used last that is still there.
fn opencode_default(
    list: &[AgentModel],
    configs: &[String],
    state: Option<&str>,
) -> Option<String> {
    let set = configs.iter().rev().find_map(|config| {
        let config: Value = serde_json::from_str(&plain_json(config)).ok()?;
        Some(config["model"].as_str()?.to_owned())
    });
    if set.is_some() {
        return set;
    }
    let state: Value = serde_json::from_str(state?).ok()?;
    state["recent"].as_array()?.iter().find_map(|used| {
        let (provider, model) = (used["providerID"].as_str()?, used["modelID"].as_str()?);
        let id = format!("{provider}/{model}");
        list.iter().any(|model| model.id == id).then_some(id)
    })
}

/// JSON as people write it, without its comments and the commas before a
/// closing bracket.
fn plain_json(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                plain.push(c);
                plain.extend(chars.next());
                continue;
            }
            '"' => quoted = !quoted,
            '/' if !quoted && chars.peek() == Some(&'/') => {
                chars.by_ref().find(|&c| c == '\n');
                continue;
            }
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                continue;
            }
            '}' | ']' if !quoted => {
                let end = plain.trim_end().len();
                if plain[..end].ends_with(',') {
                    plain.truncate(end - 1);
                }
            }
            _ => {}
        }
        plain.push(c);
    }
    plain
}

// ── Grok Build ─────────────────────────────────────────────────────────

/// What `grok models` prints, what `grok whoami` says, and the user's
/// settings, which alone tell the efforts of a model of their own.
fn grok_models(
    listed: Option<&str>,
    who: Option<Value>,
    config: &str,
) -> (AgentAccount, Option<Models>) {
    let config: toml::Table = config.parse().unwrap_or_default();
    let said = listed.unwrap_or_default();
    let first = said.lines().next().unwrap_or_default();
    let session = who
        .as_ref()
        .and_then(|who| who["isAuthenticated"].as_bool());
    // A key of the environment or of the model itself is no sign-in, and only
    // the list tells of one.
    let own_key = first.contains("its own API key");
    let account = if session == Some(true) {
        signed_in("xAI")
    } else if own_key || first.contains("XAI_API_KEY") {
        signed_in("API key")
    } else if first.contains("not authenticated") || session == Some(false) && listed.is_some() {
        AgentAccount::SignedOut
    } else {
        AgentAccount::Unknown
    };
    if listed.is_none() || account == AgentAccount::SignedOut {
        return (account, None);
    }
    let own = |id: &str| config.get("model")?.get(id)?.as_table();
    let mut default = None;
    let mut list = Vec::new();
    let mut windows = HashMap::new();
    for line in said.lines() {
        let line = line.trim();
        let Some(row) = line.strip_prefix("* ").or_else(|| line.strip_prefix("- ")) else {
            continue;
        };
        let id = row.strip_suffix(" (default)").unwrap_or(row).trim();
        if line.starts_with('*') {
            default = Some(id.to_owned());
        }
        let set = own(id);
        // Without a sign-in, one that has no key either would start one.
        let has_key =
            set.is_some_and(|set| set.contains_key("api_key") || set.contains_key("env_key"));
        if own_key && !has_key && session != Some(true) {
            continue;
        }
        let window = set.and_then(|set| set.get("context_window")?.as_integer());
        if let Some(window) = window.and_then(|window| u64::try_from(window).ok()) {
            windows.insert(id.to_owned(), window);
        }
        let word = |key: &str| set?.get(key)?.as_str().map(str::to_owned);
        let efforts = set
            .and_then(|set| set.get("reasoning_efforts")?.as_array())
            .into_iter()
            .flatten()
            .filter_map(|effort| effort.as_str().or_else(|| effort.get("value")?.as_str()))
            .map(str::to_owned);
        list.push(AgentModel {
            id: id.to_owned(),
            title: word("name").unwrap_or_else(|| id.to_owned()),
            detail: None,
            efforts: efforts.collect(),
            default_effort: None,
        });
    }
    let effort = config
        .get("models")
        .and_then(|models| models.get("default_reasoning_effort")?.as_str());
    let models = Models {
        list,
        windows,
        default,
        default_effort: effort.map(str::to_owned),
        ..Models::default()
    };
    (account, Some(models))
}

// ── Antigravity ────────────────────────────────────────────────────────

/// What `agy login --status` says may name the account, so none of its words
/// is passed on.
fn agy_account(ok: bool, said: &[u8]) -> AgentAccount {
    let said = String::from_utf8_lossy(said);
    if !ok {
        return match said.contains("not signed in") {
            true => AgentAccount::SignedOut,
            false => AgentAccount::Unknown,
        };
    }
    signed_in(if said.contains("API key") {
        "API key"
    } else if said.contains("LLM Gateway") {
        "an LLM gateway"
    } else {
        "Google"
    })
}

/// The lines of `agy models`, a slug such as `gemini-4-neon-high`, a tab and
/// the title `Gemini 4 Neon (High)`: one for each effort of a model, which `--model` and `--effort` name apart.
/// `set` is the title in the user's settings.
fn agy_models(listed: &str, set: Option<&str>) -> Option<Models> {
    let mut models = Models::default();
    for line in listed.lines() {
        let Some((slug, title)) = line.split_once('\t') else {
            continue;
        };
        let (slug, title) = (slug.trim(), title.trim());
        let apart = with_effort(title).and_then(|(name, effort)| {
            let id = slug.strip_suffix(effort)?.strip_suffix('-')?;
            Some((id, name, effort))
        });
        let (id, name, effort) = match apart {
            Some((id, name, effort)) => (id, name, Some(effort)),
            None => (slug, title, None),
        };
        let known = models.list.iter().position(|model| model.id == id);
        let at = known.unwrap_or_else(|| {
            models.list.push(AgentModel {
                id: id.to_owned(),
                title: name.to_owned(),
                ..AgentModel::default()
            });
            models.list.len() - 1
        });
        let model = &mut models.list[at];
        if let Some(effort) = effort {
            model.efforts.push(effort.to_owned());
            models.names.push((slug.to_owned(), id.to_owned()));
        }
        if set == Some(title) {
            models.default = Some(id.to_owned());
            models.default_effort = effort.map(str::to_owned);
        }
    }
    for model in &mut models.list {
        model.efforts.sort_by_key(|effort| rank(effort));
    }
    (!models.list.is_empty()).then_some(models)
}

#[cfg(test)]
mod tests;
