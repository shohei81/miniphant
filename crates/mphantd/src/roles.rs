//! Roles: what a new bot starts from. A role gives it a title,
//! instructions, the connectors it may use, routines, and the first thing
//! it does.
//!
//! The roles are `roles.toml`, compiled in. A file of the same shape at
//! `<home>/roles.toml` adds roles and replaces those of the same name.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use mphant_protocol::{BotRole, ConnectorState, Routine};
use serde::Deserialize;

use crate::archive::NameTaken;
use crate::bots::{self, Definition, valid_name};
use crate::vault::Vault;
use crate::{connectors, routines};

const BUILT_IN: &str = include_str!("../roles.toml");

/// Largest number tried after a role's name to name a new bot.
const MAX_SUFFIX: u32 = 99;

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    role: Vec<Entry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    title: String,
    #[serde(default)]
    summary: String,
    instructions: String,
    #[serde(default)]
    connectors: Vec<String>,
    #[serde(default, rename = "routine")]
    routines: Vec<Routine>,
    /// Said first when one of the connectors works.
    first: String,
    /// Said first when none does.
    first_alone: String,
}

impl Entry {
    fn check(&self) -> Result<()> {
        if !valid_name(&self.name) {
            bail!("role names are 1 to 32 of a-z, 0-9 and `-`");
        }
        let role = &self.name;
        for (what, text) in [
            ("title", &self.title),
            ("instructions", &self.instructions),
            ("first", &self.first),
            ("first_alone", &self.first_alone),
        ] {
            if text.trim().is_empty() {
                bail!("the role `{role}` needs {what}");
            }
        }
        let mut names = BTreeSet::new();
        for routine in &self.routines {
            routines::Plan::of(routine)
                .with_context(|| format!("the role `{role}`'s routine `{}`", routine.name))?;
            if !names.insert(&routine.name) {
                bail!("the role `{role}` has the routine `{}` twice", routine.name);
            }
        }
        Ok(())
    }

    /// What the bot is told first on a hub where `ready` connectors work.
    fn first(&self, ready: &BTreeSet<String>) -> &str {
        match self.connectors.iter().any(|c| ready.contains(c)) {
            true => &self.first,
            false => &self.first_alone,
        }
    }
}

fn parse(text: &str, origin: &str) -> Result<Vec<Entry>> {
    let file: File = toml::from_str(text).with_context(|| format!("{origin} is not valid"))?;
    for entry in &file.role {
        entry.check().with_context(|| format!("in {origin}"))?;
    }
    Ok(file.role)
}

/// The built-in roles with the hub's own file laid over them.
fn all(home: &Path) -> Result<Vec<Entry>> {
    let mut entries = parse(BUILT_IN, "the built-in roles")?;
    let path = home.join("roles.toml");
    match fs::read_to_string(&path) {
        Ok(text) => {
            for entry in parse(&text, &path.display().to_string())? {
                match entries.iter_mut().find(|known| known.name == entry.name) {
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

/// The connectors that work on this hub now.
fn ready(home: &Path, vault: &Vault) -> Result<BTreeSet<String>> {
    Ok(connectors::list(home, vault)?
        .into_iter()
        .filter(|c| c.state == ConnectorState::Ready)
        .map(|c| c.name)
        .collect())
}

/// The roles as a device sees them, with the first thing each would do on
/// this hub now.
pub fn list(home: &Path, vault: &Vault) -> Result<Vec<BotRole>> {
    let ready = ready(home, vault)?;
    Ok(all(home)?
        .into_iter()
        .map(|entry| BotRole {
            first: entry.first(&ready).to_owned(),
            name: entry.name,
            title: entry.title,
            summary: entry.summary,
            instructions: entry.instructions,
            connectors: entry.connectors,
            routines: entry.routines,
        })
        .collect())
}

/// What a device asks for in a new bot made from a role.
pub struct Request {
    pub role: String,
    pub name: Option<String>,
    pub title: Option<String>,
    pub engine: Option<String>,
    pub model: Option<String>,
    pub about: Option<String>,
    pub routines: Option<Vec<String>>,
}

/// A bot made from a role, and what it is to be told first.
pub struct Made {
    pub bot: Definition,
    pub first: String,
}

/// Makes a bot from a role, its routines included; their schedules count
/// from `now`.
pub fn create(
    home: &Path,
    vault: &Vault,
    request: Request,
    now: routines::Instant,
) -> Result<Made> {
    let role = all(home)?
        .into_iter()
        .find(|entry| entry.name == request.role)
        .with_context(|| format!("there is no role `{}`; see `mph roles`", request.role))?;
    let known: BTreeSet<String> = connectors::catalogue(home)?
        .iter()
        .map(|entry| entry.name().to_owned())
        .collect();
    if let Some(unknown) = role.connectors.iter().find(|c| !known.contains(*c)) {
        bail!(
            "the role `{}` uses the connector `{unknown}`, which this hub does not know",
            role.name
        );
    }
    let chosen: Vec<Routine> = match &request.routines {
        None => role.routines.clone(),
        Some(names) => names
            .iter()
            .map(|name| {
                role.routines
                    .iter()
                    .find(|routine| routine.name == *name)
                    .cloned()
                    .with_context(|| format!("the role `{}` has no routine `{name}`", role.name))
            })
            .collect::<Result<_>>()?,
    };

    let name = match request.name {
        // The user chose it, so it is not changed into another.
        Some(name) if bots::valid_name(&name) && home.join("bots").join(&name).exists() => {
            return Err(NameTaken(name).into());
        }
        Some(name) => name,
        None => free_name(home, &role.name)?,
    };
    let title = request.title.unwrap_or_else(|| role.title.clone());
    let mut instructions = role.instructions.trim().to_owned();
    if let Some(about) = request
        .about
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        instructions.push_str(&format!("\n\nWhat I want from you, in my words: {about}"));
    }
    let engine = request
        .engine
        .as_deref()
        .map(|engine| (engine, request.model.as_deref()));
    let bot = bots::create_from_role(
        home,
        vault,
        &name,
        &title,
        engine,
        &instructions,
        &role.name,
        role.connectors.clone(),
    )?;
    for routine in chosen {
        routines::set(&bot.dir, routine, now)?;
    }
    let first = role.first(&ready(home, vault)?).to_owned();
    Ok(Made {
        bot: bots::load(home, &name)?,
        first,
    })
}

/// The role's name, or the first of `<name>-2`, `<name>-3`, … that no bot
/// has.
fn free_name(home: &Path, role: &str) -> Result<String> {
    std::iter::once(role.to_owned())
        .chain((2..=MAX_SUFFIX).map(|n| format!("{role}-{n}")))
        .find(|name| valid_name(name) && !home.join("bots").join(name).exists())
        .with_context(|| format!("there are too many bots named after `{role}`; give it a name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_roles_are_valid_and_use_only_catalogue_connectors() {
        let roles = parse(BUILT_IN, "built-in").unwrap();
        let names: BTreeSet<&str> = roles.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names.len(), roles.len());
        for wanted in [
            "secretary",
            "home",
            "travel",
            "health",
            "money",
            "study",
            "assistant",
        ] {
            assert!(names.contains(wanted), "{wanted}");
        }

        let home = std::env::temp_dir().join(format!("mphantd-roles-{}", std::process::id()));
        let catalogue: BTreeSet<String> = connectors::catalogue(&home)
            .unwrap()
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect();
        for role in &roles {
            assert!(!role.connectors.is_empty(), "{}", role.name);
            for connector in &role.connectors {
                assert!(catalogue.contains(connector), "{}: {connector}", role.name);
            }
            // Suggested routines only look and tell, so a new bot changes
            // nothing by itself before the user asked it to.
            assert!(!role.routines.is_empty(), "{}", role.name);
            assert!(role.routines.iter().all(|r| r.report), "{}", role.name);
            assert_ne!(role.first, role.first_alone, "{}", role.name);
        }
    }

    #[test]
    fn a_role_with_a_broken_routine_or_without_a_first_task_is_refused() {
        let role = |extra: &str| {
            format!(
                "[[role]]\nname = \"x\"\ntitle = \"X\"\ninstructions = \"Do x.\"\n\
                 first = \"a\"\n{extra}"
            )
        };
        assert!(parse(&role("first_alone = \"b\"\n"), "test").is_ok());
        assert!(parse(&role(""), "test").is_err());
        let late = role(
            "first_alone = \"b\"\n[[role.routine]]\nname = \"r\"\nat = \"25:00\"\nwhat = \"y\"\n",
        );
        assert!(parse(&late, "test").is_err());
        let twice = role(
            "first_alone = \"b\"\n[[role.routine]]\nname = \"r\"\nevery = \"1h\"\nwhat = \"y\"\n\
             [[role.routine]]\nname = \"r\"\nevery = \"2h\"\nwhat = \"z\"\n",
        );
        assert!(parse(&twice, "test").is_err());
        let typo = role("first_alone = \"b\"\nconnector = [\"gmail\"]\n");
        assert!(parse(&typo, "test").is_err());
    }
}
