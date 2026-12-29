//! What sessions can be started with on this machine, as the harnesses last
//! said it. They are asked in the background, all at once, so that nobody
//! waits for one that takes its time.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use mphant_protocol::{AgentAccount, AgentModel, Harness, SetUpStep, Why};
use tokio::process::Command;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::said::{Asked, Env, Models, Said, opencode_effort};
use super::uses::Listed;
use super::{KNOWN, Known, isolate, plain, set_up_command};
use crate::refusal::{self, Refused};
use crate::{files, start, transcript};

/// How long an answer waits for what is being asked.
const PATIENCE: Duration = Duration::from_millis(300);
/// How old what was said may be before it is asked again.
const FRESH: Duration = Duration::from_secs(60);
/// The same while one of them has not answered: a busy machine may have made
/// it too slow.
const MISSED: Duration = Duration::from_secs(5);
/// How long a harness has for each of its commands, which only one that hangs
/// needs. The first start after an update takes seconds, as a Mac looks into the
/// new program, and Claude Code, signed in with a key and offline, says its models
/// after seventeen. Nobody waits for it: meanwhile there is what was said before.
pub(crate) const LIMIT: Duration = Duration::from_secs(25);
/// How long the user's shell may take to say its environment.
const SHELL_START: Duration = Duration::from_secs(10);
/// How long a new session waits for a harness that has to say something
/// first.
const NEEDED: Duration = Duration::from_secs(15);
/// The most models a refusal names.
const NAMED: usize = 12;

/// Whether `harness` can be told to use another model while it runs
/// (`terminals/model.rs`).
pub(crate) fn switches(harness: &Known) -> bool {
    matches!(
        harness.name,
        "claude" | "codex" | "omp" | "pi" | "opencode" | "grok" | "agy"
    )
}

#[derive(Clone)]
pub(crate) struct Offers(Arc<Inner>);

struct Inner {
    shell: String,
    told: watch::Sender<Told>,
}

struct Told {
    /// The environment of the user's login shell, once it is known.
    env: Option<Arc<Env>>,
    /// In the order of [`KNOWN`].
    harnesses: Vec<Harness>,
    /// The other names a harness has for its models ([`Listed::names`]).
    names: HashMap<&'static str, Vec<(String, String)>>,
    /// How many tokens they take ([`Listed::windows`]).
    windows: HashMap<&'static str, HashMap<String, u64>>,
    /// Counts what was heard of their models.
    number: u64,
    /// Folders other programs know.
    folders: Vec<String>,
    /// Harnesses somebody installed from here.
    installed: HashSet<&'static str>,
    asking: Asking,
    /// Harnesses that did not say all they were asked the last time.
    missed: HashSet<&'static str>,
    /// When all were last asked.
    at: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asking {
    No,
    Yes,
    /// Once more after this time: something has changed meanwhile.
    Again,
}

/// With what a harness is started, as it was found to be possible.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Choice {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The effort it would go on with instead, as it used it last.
    pub used: Option<String>,
    /// The settings the user gives it by its environment, which those made
    /// for the choice have to keep.
    pub settings: Option<String>,
}

/// The variable a harness takes settings from, as JSON.
pub(crate) fn settings_variable(harness: &str) -> Option<&'static str> {
    match harness {
        "opencode" => Some("OPENCODE_CONFIG_CONTENT"),
        "grok" => Some("GROK_CONFIG"),
        _ => None,
    }
}

impl Offers {
    pub fn new(shell: String) -> Self {
        let own = Env::own();
        let mut harnesses: Vec<Harness> = KNOWN
            .iter()
            .map(|known| Harness {
                name: known.name.to_owned(),
                title: known.title.to_owned(),
                installed: false,
                version: None,
                account: AgentAccount::Unknown,
                models: Vec::new(),
                default_model: None,
                default_effort: None,
                detail: None,
                why: None,
                steps: Vec::new(),
                resumes: transcript::AGENTS.contains(&known.name),
                switches: switches(known),
            })
            .collect();
        find(&mut harnesses, &own, &HashSet::new());
        Self(Arc::new(Inner {
            shell,
            told: watch::Sender::new(Told {
                env: None,
                harnesses,
                names: HashMap::new(),
                windows: HashMap::new(),
                number: 0,
                folders: Vec::new(),
                installed: HashSet::new(),
                asking: Asking::No,
                missed: HashSet::new(),
                at: None,
            }),
        }))
    }

    /// The harnesses, the installed ones first, the folders other programs
    /// know, and whether they are still being asked.
    pub async fn now(&self) -> (Vec<Harness>, Vec<String>, bool) {
        let old = |told: &Told| {
            let fresh = if told.missed.is_empty() {
                FRESH
            } else {
                MISSED
            };
            told.at.is_none_or(|at| at.elapsed() > fresh)
        };
        if old(&self.0.told.borrow()) {
            self.ask();
        }
        let mut told = self.0.told.subscribe();
        let done = told.wait_for(|told| told.asking == Asking::No);
        let _ = timeout(PATIENCE, done).await;
        let told = self.0.told.borrow();
        let mut harnesses = told.harnesses.clone();
        harnesses.sort_by_key(|harness| !harness.installed);
        (harnesses, told.folders.clone(), told.asking != Asking::No)
    }

    /// Asks all of them, unless that is going on.
    fn ask(&self) {
        let begins = self.0.told.send_if_modified(|told| {
            let begins = told.asking == Asking::No;
            if begins {
                told.asking = Asking::Yes;
            }
            begins
        });
        if begins {
            self.spawn();
        }
    }

    /// Asks all of them, once more if that is going on: what they say has
    /// changed.
    pub fn ask_again(&self) {
        let mut begins = false;
        self.0.told.send_modify(|told| {
            begins = told.asking == Asking::No;
            told.asking = if begins { Asking::Yes } else { Asking::Again };
        });
        if begins {
            self.spawn();
        }
    }

    fn spawn(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                this.ask_all().await;
                let mut again = false;
                this.0.told.send_modify(|told| {
                    again = told.asking == Asking::Again;
                    told.asking = if again { Asking::Yes } else { Asking::No };
                    told.at = Some(Instant::now());
                });
                if !again {
                    return;
                }
            }
        });
    }

    async fn ask_all(&self) {
        let env = Arc::new(environment(&self.0.shell).await);
        self.0.told.send_modify(|told| {
            find(&mut told.harnesses, &env, &told.installed);
            told.env = Some(env.clone());
            told.number += 1;
            told.missed.clear();
        });
        let mut asked = JoinSet::new();
        for (index, known) in KNOWN.iter().enumerate() {
            let Some(program) = files::program(env.path(), known.program) else {
                continue;
            };
            let env = env.clone();
            asked.spawn(async move { (index, said(known, program, &env, LIMIT).await) });
        }
        let folders = files::elsewhere(env.path());
        let harnesses = async {
            while let Some(said) = asked.join_next().await {
                if let Ok((index, said)) = said {
                    self.heard(index, said);
                }
            }
        };
        let (folders, ()) = tokio::join!(folders, harnesses);
        self.0.told.send_modify(|told| told.folders = folders);
    }

    /// Keeps what a harness said, and what it said before where it said
    /// nothing now.
    fn heard(&self, index: usize, said: Said) {
        self.0.told.send_modify(|told| {
            let known = &KNOWN[index];
            if said.is_whole(known) {
                told.missed.remove(known.name);
            } else {
                told.missed.insert(known.name);
            }
            let harness = &mut told.harnesses[index];
            harness.version = said.version.or(harness.version.take());
            if said.account == AgentAccount::SignedOut {
                harness.models.clear();
                harness.default_model = None;
                harness.default_effort = None;
            }
            if said.account != AgentAccount::Unknown {
                harness.account = said.account;
            }
            if let Some(models) = said.models {
                let Models {
                    list,
                    default,
                    default_effort,
                    detail,
                    why,
                    names,
                    windows,
                } = models;
                told.names.insert(known.name, names);
                told.windows.insert(known.name, windows);
                told.number += 1;
                harness.models = list;
                harness.default_model = default;
                harness.default_effort = default_effort;
                harness.detail = detail;
                harness.why = why;
            }
        });
    }

    /// Whether `harness` can be started with this model and effort. What it
    /// said before is enough for what it listed; else it is asked now.
    pub async fn check(
        &self,
        harness: &'static Known,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<Choice> {
        // Signed out, its start is a sign-in, with a browser.
        let grok = harness.name == "grok";
        if model.is_none() && effort.is_none() && !grok {
            return Ok(Choice::default());
        }
        if grok || refusal(&self.of(harness), model, effort).is_some() {
            self.ask_one(harness).await;
        }
        if let Some(refused) = refusal(&self.of(harness), model, effort) {
            return Err(refused.into());
        }
        Ok(self.choice(harness, model, effort))
    }

    /// The same for one that goes on as it was before the computer was restarted.
    /// Its model was right then: it is not asked for again, as the network may take
    /// a while to be there.
    pub async fn as_before(
        &self,
        harness: &'static Known,
        model: Option<&str>,
        effort: Option<&str>,
        resumes: bool,
    ) -> Result<Choice> {
        if harness.name == "grok"
            && let Err(e) = self.check(harness, None, None).await
            && matches!(refusal::why(&e), Some(Why::SignedOut { .. }))
        {
            return Err(e);
        }
        let (model, effort) = match harness.name {
            // The conversation has them.
            "opencode" if resumes => (None, None),
            "grok" if resumes => (model, None),
            _ => (model, effort),
        };
        if model.is_none() && effort.is_none() {
            return Ok(Choice::default());
        }
        if settings_variable(harness.name).is_some() {
            self.env().await;
        }
        Ok(self.choice(harness, model, effort))
    }

    fn choice(&self, harness: &Known, model: Option<&str>, effort: Option<&str>) -> Choice {
        // Its effort belongs to a model it is told as well.
        let needs_model = harness.name == "opencode" && effort.is_some();
        let model = match model {
            None if needs_model => self.of(harness).default_model,
            model => model.map(str::to_owned),
        };
        let env = self.0.told.borrow().env.clone();
        let settings = settings_variable(harness.name)
            .and_then(|name| env.as_ref()?.get(name))
            .map(str::to_owned);
        let used = (model.as_deref())
            .filter(|_| needs_model)
            .and_then(|model| opencode_effort(env.as_ref()?, model))
            .filter(|used| Some(used.as_str()) != effort);
        Choice {
            model,
            effort: effort.map(str::to_owned),
            used,
            settings,
        }
    }

    /// Hands on what `harness` lists, with the number of the list: another
    /// one means that it may have changed.
    pub fn listed<T>(&self, harness: &Known, take: impl FnOnce(Listed, u64) -> T) -> T {
        let told = self.0.told.borrow();
        let none = HashMap::new();
        let listed = Listed {
            harness: &told.harnesses[index(harness)],
            names: told.names.get(harness.name).map_or(&[], Vec::as_slice),
            windows: told.windows.get(harness.name).unwrap_or(&none),
        };
        take(listed, told.number)
    }

    /// Has `harness` say that it has these models.
    #[cfg(test)]
    pub fn tell(&self, harness: &Known, models: Models) {
        let said = Said {
            models: Some(models),
            ..Said::default()
        };
        self.heard(index(harness), said);
    }

    /// Waits until the lists have another number than `before`, and returns
    /// it.
    pub async fn changed(&self, before: u64) -> u64 {
        let mut told = self.0.told.subscribe();
        let told = told.wait_for(|told| told.number != before).await;
        told.expect("the sender is kept here").number
    }

    fn of(&self, harness: &Known) -> Harness {
        self.0.told.borrow().harnesses[index(harness)].clone()
    }

    /// The environment programs have in the user's terminals, as soon as it is
    /// known.
    pub async fn env(&self) -> Option<Arc<Env>> {
        let mut told = self.0.told.subscribe();
        if told.borrow().env.is_none() {
            self.ask();
        }
        let known = timeout(NEEDED, told.wait_for(|told| told.env.is_some()));
        known.await.ok()?.ok()?.env.clone()
    }

    async fn ask_one(&self, harness: &'static Known) {
        let Some(env) = self.env().await else {
            return;
        };
        if let Some(program) = files::program(env.path(), harness.program) {
            let said = said(harness, program, &env, NEEDED).await;
            self.heard(index(harness), said);
        }
    }

    /// Notes that a harness is being set up; when what this returns is
    /// dropped, all are asked again.
    pub fn setting_up(&self, harness: &'static Known, step: SetUpStep) -> SettingUp {
        SettingUp {
            offers: self.clone(),
            installs: (step == SetUpStep::Install).then_some(harness.name),
        }
    }
}

pub(crate) struct SettingUp {
    offers: Offers,
    installs: Option<&'static str>,
}

impl Drop for SettingUp {
    fn drop(&mut self) {
        if let Some(name) = self.installs {
            let told = &self.offers.0.told;
            told.send_modify(|told| {
                told.installed.insert(name);
            });
        }
        self.offers.ask_again();
    }
}

fn index(harness: &Known) -> usize {
    let mut names = KNOWN.iter().map(|known| known.name);
    names
        .position(|name| name == harness.name)
        .expect("only known harnesses are asked for")
}

async fn said(harness: &Known, program: PathBuf, env: &Env, limit: Duration) -> Said {
    let asked = Asked {
        program: &program,
        env,
        limit,
    };
    asked.ask(harness).await
}

/// Notes which harnesses are on the `PATH` of `env`. Of one that is not
/// there nothing is known, except that somebody has just installed it.
fn find(harnesses: &mut [Harness], env: &Env, installed: &HashSet<&'static str>) {
    for (harness, known) in harnesses.iter_mut().zip(KNOWN) {
        let there = files::program(env.path(), known.program).is_some();
        if !there {
            let missed = installed.contains(known.name);
            harness.version = None;
            harness.account = AgentAccount::Unknown;
            harness.models = Vec::new();
            harness.default_model = None;
            harness.default_effort = None;
            harness.why = missed.then(|| Why::NotOnPath {
                program: known.program.to_owned(),
            });
            harness.detail = missed.then(|| {
                format!(
                    "Put the folder of `{}` on your PATH, so that a new shell finds it.",
                    known.program
                )
            });
        } else if !harness.installed {
            (harness.detail, harness.why) = (None, None);
        }
        harness.installed = there;
        let step = if there {
            SetUpStep::SignIn
        } else {
            SetUpStep::Install
        };
        let has = set_up_command(known, step).is_some();
        harness.steps = has.then_some(step).into_iter().collect();
    }
}

/// Why a harness cannot be started so, in a sentence to show.
fn refusal(harness: &Harness, model: Option<&str>, effort: Option<&str>) -> Option<Refused> {
    let title = &harness.title;
    let agent = || title.clone();
    if harness.name == "grok" {
        match harness.account {
            AgentAccount::SignedIn { .. } => {}
            AgentAccount::SignedOut => {
                let said = format!(
                    "Sign in to {title} first: starting it signed out would open a browser."
                );
                return Some(Refused(Why::SignedOut { agent: agent() }, said));
            }
            AgentAccount::Unknown => {
                let said = format!(
                    "Try again, or start {title} in a shell: it did not say whether it is signed in, and signed out it would open a browser."
                );
                return Some(Refused(Why::MaybeSignedOut { agent: agent() }, said));
            }
        }
    }
    let find = |id: &str| harness.models.iter().find(|model| model.id == id);
    if let Some(id) = model
        && find(id).is_none()
    {
        if harness.models.is_empty() {
            let detail = harness.detail.as_deref();
            let detail = detail.unwrap_or("It did not say which models it has.");
            let why = harness.why.clone().unwrap_or_else(|| Why::NoModels {
                agent: agent(),
                version: None,
                lists: None,
            });
            let said = format!("Start {title} without a model. {detail}");
            return Some(Refused(why, said));
        }
        let ids = harness.models.iter().map(|model| model.id.as_str());
        let why = Why::NoSuchModel {
            agent: agent(),
            has: named(ids.clone()),
        };
        let said = format!(
            "Take one of the models of {title}, not `{id}`. {}",
            has(ids)
        );
        return Some(Refused(why, said));
    }
    let effort = effort?;
    let Some(used) = model.or(harness.default_model.as_deref()).and_then(find) else {
        let said = format!("Choose a model of {title} too: which efforts there are depends on it.");
        return Some(Refused(Why::ModelToo { agent: agent() }, said));
    };
    let AgentModel { title, efforts, .. } = used;
    if efforts.iter().any(|known| known == effort) {
        return None;
    }
    let why = Why::NoSuchEffort {
        model: title.clone(),
        has: named(efforts.iter().map(String::as_str)),
    };
    let said = if efforts.is_empty() {
        format!("Leave the effort out: {title} takes none.")
    } else {
        let efforts = efforts.iter().map(String::as_str);
        format!(
            "Take one of the efforts of {title}, not `{effort}`. {}",
            has(efforts)
        )
    };
    Some(Refused(why, said))
}

fn named<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    names.take(NAMED).map(str::to_owned).collect()
}

fn has<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let named: Vec<&str> = names.take(NAMED).collect();
    let named = named.join(", ");
    match more {
        0 => format!("It has {named}."),
        n => format!("It has {named} and {n} more."),
    }
}

/// The environment programs have in a terminal of the user, which a hub
/// started with the system does not have itself. This process's own when the
/// shell does not say.
async fn environment(shell: &str) -> Env {
    if !plain(shell) {
        return Env::own();
    }
    // Whatever the profile prints comes before.
    const MARK: &[u8] = b"\nmphant-environment:";
    let mut command = Command::new(shell);
    command
        .args([
            "-l",
            "-i",
            "-c",
            "printf '\\nmphant-environment:'; /usr/bin/env -0",
        ])
        .env("SHELL", shell)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    isolate(&mut command);
    let said = match timeout(SHELL_START, start::output(&mut command)).await {
        Ok(Ok(output)) => output.stdout,
        _ => return Env::own(),
    };
    let marks = said.windows(MARK.len()).position(|bytes| bytes == MARK);
    let env = marks.map(|at| Env::read(&said[at + MARK.len()..]));
    env.filter(|env| !env.path().is_empty())
        .unwrap_or_else(Env::own)
}

#[cfg(test)]
mod tests;
