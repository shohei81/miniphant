//! The catalogue of connectors: services a hub knows how to reach, ready to
//! be added with a click and signed in to.
//!
//! The catalogue is `connectors.toml`, compiled in. A file of the same shape
//! at `<home>/connectors.toml` adds entries and replaces those of the same
//! name. Which of them are in use on this hub, and why one last failed, is
//! kept in `<home>/connectors.json`. What the user typed in for one is in the
//! vault as `<connector>.<key>`; its sign-in as `<connector>.oauth`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use mphant_protocol::{Connector, ConnectorSecret, ConnectorState};
use serde::{Deserialize, Serialize};

use crate::apps::{self, App};
use crate::oauth;
use crate::store;
use crate::vault::Vault;

const BUILT_IN: &str = include_str!("../connectors.toml");

/// The browser's tools, from the `browser` entry of the built-in catalogue:
/// its `[connector.screen]` table and its `ask`. A hub's own catalogue file
/// cannot change them.
#[derive(Debug, Deserialize)]
pub(crate) struct BrowserTools {
    pub free: Vec<String>,
    pub judged: Vec<String>,
    pub ask: Vec<String>,
    pub refuse: Vec<String>,
}

static BROWSER_TOOLS: LazyLock<BrowserTools> = LazyLock::new(|| {
    #[derive(Deserialize)]
    struct Screen {
        free: Vec<String>,
        judged: Vec<String>,
        refuse: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Browser {
        name: String,
        #[serde(default)]
        ask: Vec<String>,
        screen: Option<Screen>,
    }
    #[derive(Deserialize)]
    struct Catalogue {
        connector: Vec<Browser>,
    }
    let catalogue: Catalogue = toml::from_str(BUILT_IN).expect("connectors.toml is valid");
    let browser = catalogue
        .connector
        .into_iter()
        .find(|entry| entry.name == crate::browser::NAME)
        .expect("connectors.toml has a browser entry");
    let screen = browser
        .screen
        .expect("the browser entry has a [connector.screen] table");
    BrowserTools {
        free: screen.free,
        judged: screen.judged,
        ask: browser.ask,
        refuse: screen.refuse,
    }
});

pub(crate) fn browser_tools() -> &'static BrowserTools {
    &BROWSER_TOOLS
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    connector: Vec<Entry>,
}

/// Something the user types in for a connector.
#[derive(Debug, Clone, Deserialize)]
pub struct Secret {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub help: String,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub optional: bool,
}

/// A connector of the catalogue.
#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub requires: Option<String>,
    #[serde(default, rename = "secret")]
    pub secrets: Vec<Secret>,
    /// How it runs, as an app; `secret:<key>` already turned into the
    /// vault name.
    #[serde(flatten)]
    pub app: App,
}

/// The vault name of what the user typed for `key` of `connector`.
pub fn secret_name(connector: &str, key: &str) -> String {
    format!("{connector}.{key}")
}

impl Entry {
    /// Turns `secret:<key>` into `vault:<connector>.<key>` and checks that
    /// every key used is one the user is asked for.
    fn resolve(mut self) -> Result<Self> {
        let name = self.app.name.clone();
        let keys: BTreeSet<&str> = self.secrets.iter().map(|s| s.key.as_str()).collect();
        let mut unknown = None;
        let mut fill = |value: &mut String| {
            if let Some((before, key)) = value.rsplit_once("secret:") {
                if !keys.contains(key) {
                    unknown = Some(key.to_owned());
                }
                *value = format!("{before}vault:{}", secret_name(&name, key));
            }
        };
        self.app.env.values_mut().for_each(&mut fill);
        self.app.headers.values_mut().for_each(&mut fill);
        if let Some(oauth) = &mut self.app.oauth {
            oauth.client_id.iter_mut().for_each(&mut fill);
            oauth.client_secret.iter_mut().for_each(&mut fill);
        }
        if let Some(key) = unknown {
            bail!("connector `{name}` uses `secret:{key}`, which it does not ask for");
        }
        for secret in &self.secrets {
            if !crate::vault::valid_name(&secret_name(&name, &secret.key))
                || secret.key.contains('.')
            {
                bail!(
                    "connector `{name}` has a secret key `{}` that cannot be stored",
                    secret.key
                );
            }
        }
        self.app.check()?;
        Ok(self)
    }

    pub fn name(&self) -> &str {
        &self.app.name
    }
}

fn parse(text: &str, origin: &str) -> Result<Vec<Entry>> {
    let file: File = toml::from_str(text).with_context(|| format!("{origin} is not valid"))?;
    file.connector
        .into_iter()
        .map(|entry| entry.resolve().with_context(|| format!("in {origin}")))
        .collect()
}

/// The catalogue: the built-in one with the hub's own file laid over it.
pub fn catalogue(home: &Path) -> Result<Vec<Entry>> {
    let mut entries = parse(BUILT_IN, "the built-in catalogue")?;
    let path = home.join("connectors.toml");
    match fs::read_to_string(&path) {
        Ok(text) => {
            for entry in parse(&text, &path.display().to_string())? {
                match entries
                    .iter_mut()
                    .find(|known| known.name() == entry.name())
                {
                    Some(known) => *known = entry,
                    None => entries.push(entry),
                }
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
    Ok(entries)
}

/// Which connectors are in use, and why any last failed.
#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    added: BTreeSet<String>,
    #[serde(default)]
    problems: BTreeMap<String, String>,
}

fn state_path(home: &Path) -> std::path::PathBuf {
    home.join("connectors.json")
}

fn read_state(home: &Path) -> Result<State> {
    let path = state_path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn write_state(home: &Path, state: &State) -> Result<()> {
    store::write_private(&state_path(home), &serde_json::to_vec_pretty(state)?)
}

/// The connectors added on this hub, as apps.
pub fn added(home: &Path) -> Result<Vec<App>> {
    let state = read_state(home)?;
    Ok(catalogue(home)?
        .into_iter()
        .filter(|entry| state.added.contains(entry.name()))
        .map(|entry| entry.app)
        .collect())
}

/// The catalogue entry `name`.
pub fn entry(home: &Path, name: &str) -> Result<Entry> {
    catalogue(home)?
        .into_iter()
        .find(|entry| entry.name() == name)
        .with_context(|| format!("there is no connector `{name}`; see `mph connectors`"))
}

pub fn add(home: &Path, name: &str) -> Result<()> {
    entry(home, name)?;
    if apps::written(home)?.iter().any(|app| app.name == name) {
        bail!("`{name}` is already an app in apps.toml; remove it there first");
    }
    let mut state = read_state(home)?;
    state.added.insert(name.to_owned());
    state.problems.remove(name);
    write_state(home, &state)
}

/// Takes the connector out of use; with `forget`, also what the vault
/// holds for it alone.
pub fn remove(home: &Path, vault: &Vault, name: &str, forget: bool) -> Result<()> {
    let entry = entry(home, name)?;
    let mut state = read_state(home)?;
    if !state.added.remove(name) && !forget {
        bail!("`{name}` is not added");
    }
    state.problems.remove(name);
    write_state(home, &state)?;
    if forget {
        for secret in &entry.secrets {
            let stored = secret_name(name, &secret.key);
            if vault.has(&stored) {
                vault.remove(&stored)?;
            }
        }
        oauth::forget(vault, name)?;
    }
    Ok(())
}

/// Stores what the user typed for `key`.
pub fn set_secret(home: &Path, vault: &Vault, name: &str, key: &str, secret: &str) -> Result<()> {
    let entry = entry(home, name)?;
    if !entry.secrets.iter().any(|s| s.key == key) {
        bail!("connector `{name}` asks for no `{key}`");
    }
    if secret.trim().is_empty() {
        bail!("that is empty");
    }
    vault.set(&secret_name(name, key), secret.trim())?;
    // A new key, or the client a sign-in runs under, is worth a new try;
    // a sign-in made under another client is not valid any more.
    if entry
        .app
        .oauth
        .as_ref()
        .is_some_and(|o| o.secrets().any(|s| s == secret_name(name, key)))
    {
        oauth::forget(vault, name)?;
    }
    note(home, name, None)
}

/// Notes why the connector failed, or that it works. Only for added ones.
pub fn note(home: &Path, name: &str, problem: Option<String>) -> Result<()> {
    let mut state = read_state(home)?;
    if !state.added.contains(name) {
        return Ok(());
    }
    let changed = match problem {
        Some(problem) => state.problems.insert(name.to_owned(), problem.clone()) != Some(problem),
        None => state.problems.remove(name).is_some(),
    };
    if changed {
        write_state(home, &state)
    } else {
        Ok(())
    }
}

/// What is missing before the app can start, if anything: a key or the
/// sign-in. Unlocks nothing.
pub fn missing(app: &App, vault: &Vault) -> bool {
    let oauth_secrets = app.oauth.iter().flat_map(|o| o.secrets());
    let keys = app
        .secrets()
        .into_iter()
        .chain(oauth_secrets)
        .any(|name| !vault.has(name));
    keys || app.oauth.is_some() && !oauth::signed_in(vault, &app.name)
}

/// The catalogue with where each stands, then the apps written by hand.
pub fn list(home: &Path, vault: &Vault) -> Result<Vec<Connector>> {
    let state = read_state(home)?;
    let mut listed: Vec<Connector> = catalogue(home)?
        .into_iter()
        .map(|entry| {
            let name = entry.name().to_owned();
            let secrets = entry
                .secrets
                .iter()
                .map(|s| ConnectorSecret {
                    key: s.key.clone(),
                    label: s.label.clone(),
                    help: s.help.clone(),
                    link: s.link.clone(),
                    optional: s.optional,
                    set: vault.has(&secret_name(&name, &s.key)),
                })
                .collect();
            let problem = state.problems.get(&name).cloned();
            let mut connector = described(&entry.app, false, vault);
            connector.title = entry.title;
            connector.description = entry.description;
            connector.kind = entry.kind;
            connector.requires = entry.requires;
            connector.source = entry.source;
            connector.secrets = secrets;
            connector.state = if !state.added.contains(&name) {
                ConnectorState::NotAdded
            } else if missing(&entry.app, vault) {
                ConnectorState::NeedsSignIn
            } else if problem.is_some() {
                ConnectorState::Failing
            } else {
                ConnectorState::Ready
            };
            if connector.state == ConnectorState::Failing {
                connector.problem = problem;
            }
            connector
        })
        .collect();
    for app in apps::written(home)? {
        let mut connector = described(&app, true, vault);
        connector.state = match missing(&app, vault) {
            true => ConnectorState::NeedsSignIn,
            false => ConnectorState::Ready,
        };
        listed.push(connector);
    }
    Ok(listed)
}

fn described(app: &App, custom: bool, vault: &Vault) -> Connector {
    Connector {
        name: app.name.clone(),
        title: app.name.clone(),
        description: String::new(),
        kind: String::new(),
        custom,
        state: ConnectorState::Ready,
        problem: None,
        runs: app.runs(),
        requires: None,
        source: None,
        secrets: Vec::new(),
        oauth: app.oauth.is_some(),
        signed_in: oauth::signed_in(vault, &app.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalogue_is_valid_and_asks_for_what_it_uses() {
        let entries = parse(BUILT_IN, "built-in").unwrap();
        let names: Vec<&str> = entries.iter().map(Entry::name).collect();
        for kind in [
            "mail", "calendar", "notes", "files", "tasks", "search", "code", "chat", "issues",
            "maps",
        ] {
            assert!(entries.iter().any(|e| e.kind == kind), "{kind}");
        }
        assert_eq!(names.len(), names.iter().collect::<BTreeSet<_>>().len());
        let brave = entries.iter().find(|e| e.name() == "brave-search").unwrap();
        assert_eq!(brave.app.env["BRAVE_API_KEY"], "vault:brave-search.api-key");
        let github = entries.iter().find(|e| e.name() == "github").unwrap();
        assert_eq!(
            github.app.headers["Authorization"],
            "Bearer vault:github.token"
        );
        let gmail = entries.iter().find(|e| e.name() == "gmail").unwrap();
        assert_eq!(
            gmail.app.oauth.as_ref().unwrap().client_id.as_deref(),
            Some("vault:gmail.client-id")
        );
    }

    /// What an entry documents about its tools, which the hub itself does
    /// not read.
    #[derive(Deserialize)]
    struct Documented {
        name: String,
        #[serde(default)]
        reads: Vec<String>,
        #[serde(default)]
        outward: Vec<String>,
        #[serde(default)]
        read_only: bool,
    }

    #[derive(Deserialize)]
    struct DocumentedFile {
        connector: Vec<Documented>,
    }

    #[test]
    fn every_entry_names_its_source_and_version_and_asks_before_acting() {
        let entries = parse(BUILT_IN, "built-in").unwrap();
        let documented = toml::from_str::<DocumentedFile>(BUILT_IN)
            .unwrap()
            .connector;
        assert_eq!(entries.len(), documented.len());
        for (entry, doc) in entries.iter().zip(&documented) {
            let name = entry.name();
            assert_eq!(name, doc.name);
            let source = entry.source.as_deref().unwrap_or_default();
            assert!(source.starts_with("https://"), "{name} has no source");
            match &entry.app.url {
                Some(url) => assert!(url.starts_with("https://"), "{name}: {url}"),
                // The hub's own code, which runs nothing else.
                None if entry.app.hub => {}
                // A package run on the hub's machine is pinned to a version.
                None => assert!(
                    entry.app.command.iter().any(|arg| arg
                        .rsplit_once('@')
                        .is_some_and(|(package, version)| !package.is_empty()
                            && version.starts_with(|c: char| c.is_ascii_digit()))),
                    "{name} is not pinned to a version"
                ),
            }
            assert_eq!(
                doc.read_only,
                doc.outward.is_empty(),
                "{name} has to name its outward tools, or say it has none"
            );
            assert!(
                !doc.reads.is_empty() || !doc.outward.is_empty(),
                "{name} documents no tools"
            );
            for tool in &doc.reads {
                assert_eq!(
                    entry.app.rule(tool, None),
                    apps::Rule::Allow,
                    "{name}: {tool}"
                );
            }
            for tool in &doc.outward {
                assert_ne!(
                    entry.app.rule(tool, None),
                    apps::Rule::Allow,
                    "{name}: {tool}"
                );
            }
        }
    }

    #[test]
    fn the_browser_entry_holds_the_one_table_of_browser_tools() {
        let tools = browser_tools();
        let lists = [&tools.free, &tools.judged, &tools.ask, &tools.refuse];
        let mut seen = BTreeSet::new();
        for tool in lists.iter().flat_map(|list| list.iter()) {
            assert!(seen.insert(tool), "{tool} is in more than one list");
        }
        for tool in tools.free.iter().chain(&tools.judged).chain(&tools.ask) {
            assert!(crate::screen::known(tool), "{tool}");
        }
        for tool in &tools.refuse {
            assert!(!crate::screen::known(tool), "{tool}");
        }
        let entries = parse(BUILT_IN, "built-in").unwrap();
        let browser = entries
            .iter()
            .find(|entry| entry.name() == crate::browser::NAME)
            .unwrap();
        assert_eq!(browser.app.ask, tools.ask);
        let documented = toml::from_str::<DocumentedFile>(BUILT_IN)
            .unwrap()
            .connector
            .into_iter()
            .find(|doc| doc.name == crate::browser::NAME)
            .unwrap();
        for tool in &documented.reads {
            assert!(tools.free.contains(tool), "{tool} reads but is not free");
        }
        for tool in &documented.outward {
            assert!(tools.ask.contains(tool), "{tool} is outward but not asked");
        }
    }

    #[test]
    fn a_secret_that_is_not_asked_for_is_refused() {
        let text = r#"
[[connector]]
name = "x"
title = "X"
command = ["x"]
env = { KEY = "secret:nope" }
"#;
        assert!(parse(text, "test").is_err());
    }
}
