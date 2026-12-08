//! Bot definitions: plain files under `<home>/bots/<name>/` that the user can
//! read and edit.
//!
//! ```text
//! bot.toml    title, harness, working directory
//! BOT.md      role and instructions, written by the user
//! MEMORY.md   what the bot learned, written by the bot
//! AGENTS.md   generated from the above; what the harness is told to read
//! session     id of the terminal the bot runs in
//! .mphant/    the bot's own pairing link, so it can call `mphant`
//! ```

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use mphant_protocol::Routine;

use crate::{apps, routines, store};

#[derive(Serialize, Deserialize)]
struct Manifest {
    title: String,
    harness: String,
    cwd: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Definition {
    pub name: String,
    pub dir: PathBuf,
    pub title: String,
    pub harness: String,
    /// Where the bot works; `dir` when absent.
    pub cwd: Option<PathBuf>,
    /// Terminal the bot was last started in. It may no longer exist.
    pub session: Option<String>,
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
}

/// Bot names become directory names, so nothing that could leave `bots/`.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn dir(home: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        bail!("bot names are 1 to 32 of a-z, 0-9 and `-`");
    }
    Ok(home.join("bots").join(name))
}

pub fn load(home: &Path, name: &str) -> Result<Definition> {
    let dir = dir(home, name)?;
    let path = dir.join("bot.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let manifest: Manifest =
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
    let session = fs::read_to_string(dir.join("session"))
        .ok()
        .map(|id| id.trim().to_owned());
    Ok(Definition {
        name: name.to_owned(),
        routines: routines::list(&dir)?,
        dir,
        title: manifest.title,
        harness: manifest.harness,
        cwd: manifest.cwd,
        session,
    })
}

/// Every bot, by name. A bot whose files cannot be read is reported and
/// skipped so one broken definition does not hide the others.
pub fn list(home: &Path) -> Result<Vec<Definition>> {
    let entries = match fs::read_dir(home.join("bots")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).context("cannot read the bots directory"),
    };
    let mut bots = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        let Some(name) = name.to_str().filter(|n| valid_name(n)) else {
            continue;
        };
        match load(home, name) {
            Ok(bot) => bots.push(bot),
            Err(e) => eprintln!("mphantd: skipping bot `{name}`: {e:#}"),
        }
    }
    bots.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(bots)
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
    harness: &str,
    cwd: Option<&str>,
    instructions: &str,
) -> Result<Definition> {
    let dir = dir(home, name)?;
    if title.trim().is_empty() || harness.trim().is_empty() {
        bail!("a bot needs a title and a harness");
    }
    let manifest = Manifest {
        title: title.trim().to_owned(),
        harness: harness.trim().to_owned(),
        cwd: cwd.map(resolve_cwd).transpose()?,
    };
    if !store::create_private(&dir.join("bot.toml"), toml::to_string(&manifest)?.as_bytes())? {
        bail!("a bot named `{name}` already exists");
    }
    let instructions = match instructions.trim() {
        "" => format!("You are {}.", manifest.title),
        text => text.to_owned(),
    };
    store::write_private(&dir.join("BOT.md"), format!("{instructions}\n").as_bytes())?;
    store::write_private(&dir.join("MEMORY.md"), b"")?;
    store::create_private(&home.join("USER.md"), b"")?;
    load(home, name)
}

pub fn remove(home: &Path, name: &str) -> Result<()> {
    let dir = dir(home, name)?;
    match fs::remove_dir_all(&dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => bail!("no bot named `{name}`"),
        Err(e) => Err(e).with_context(|| format!("cannot remove {}", dir.display())),
    }
}

/// Remembers which terminal the bot runs in.
pub fn bind(bot: &Definition, session: &str) -> Result<()> {
    store::write_private(&bot.dir.join("session"), session.as_bytes())
}

/// Writes `AGENTS.md`, the one file a harness needs to read to become this
/// bot, and returns its path. `cli` is the `mphant` binary the bot may run.
pub fn render(home: &Path, bot: &Definition, cli: &Path) -> Result<PathBuf> {
    let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
    let instructions = read(bot.dir.join("BOT.md"));
    let user = read(home.join("USER.md"));
    let memory = bot.dir.join("MEMORY.md");
    let cli = cli.display();

    let mut text = format!(
        "<!-- Generated by Miniphant on every start. Edit BOT.md instead. -->\n\n# {}\n\n{}\n",
        bot.title,
        instructions.trim()
    );
    if !user.trim().is_empty() {
        text.push_str(&format!("\n## About the user\n\n{}\n", user.trim()));
    }
    text.push_str(&format!(
        "\n## Memory\n\n\
         Your long-term memory is `{memory}`. Read it before you start. When you \
         learn a lasting fact about the user or your job, append one line to it. \
         It is the only thing you keep between sessions.\n\
         \n## Miniphant\n\n\
         You are the bot `{name}`, running under Miniphant. The user reads your \
         terminal from other devices and is often away from it.\n\n\
         - `{cli} notify <title> <body>` sends a notification to the user's \
         devices. Use it when you finish something they are waiting for or \
         need a decision from them.\n\
         - `{cli} sessions` lists the other agents on this machine.\n\
         - `{cli} read <pane> [lines]` shows another agent's terminal and \
         `{cli} prompt <pane> <text>` gives it an instruction.\n\
         - `{cli} routine add {name} <routine-name> --at HH:MM [--days mon,fri] \
         <what>` makes you start that work by yourself every day at that \
         time; `--every 30m` repeats on an interval instead, `--report` means \
         you only look and tell, and `--until YYYY-MM-DD` ends it. Use it when \
         the user asks for something recurring. `{cli} routines` lists them and \
         `{cli} routine remove {name} <routine-name>` stops one.\n",
        memory = memory.display(),
        name = bot.name,
    ));
    let apps: Vec<String> = apps::load(home)?.into_iter().map(|a| a.name).collect();
    if !apps.is_empty() {
        text.push_str(&format!(
            "\n## Apps\n\n\
             The user connected these services: {}. Their credentials stay with \
             Miniphant; you use them through it.\n\n\
             - `{cli} app tools <app>` describes an app's tools as JSON.\n\
             - `{cli} app call <app> <tool> '<json arguments>'` calls one and \
             prints the result.\n\n\
             Calls that send, share, post or delete wait until the user \
             approves them on one of their devices. That can take minutes; wait \
             for the command to finish. A call that is denied or refused is \
             final: do not try to reach the same end another way.\n",
            apps.join(", ")
        ));
    }

    let path = bot.dir.join("AGENTS.md");
    store::write_private(&path, text.as_bytes())?;
    Ok(path)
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
}
