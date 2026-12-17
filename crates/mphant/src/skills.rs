//! `mph bot skills`: which of the hub's skills a bot may use.

use anyhow::{Context, Result, bail};
use mphant_client::Connection;
use mphant_protocol::{Command, ServerMessage, SkillInfo};

use crate::usage::misuse;
use crate::{bots, call, connect};

/// Names that are one plain path component, as the hub takes them: 1 to 64
/// of a-z, 0-9, `-` and `_`, starting with a letter or digit.
fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

/// The hub, the bot's choice (`None`: every skill) and the skills there are.
async fn open(bot: &str) -> Result<(Connection, Option<Vec<String>>, Vec<SkillInfo>)> {
    let mut hub = connect().await?;
    if !hub.supports(&Command::Skills) {
        bail!("the hub is too old for skills; update Miniphant on it");
    }
    let found = bots(&mut hub).await?.into_iter().find(|b| b.name == bot);
    let chosen = found
        .with_context(|| format!("no bot named `{bot}`"))?
        .skills;
    let skills = match hub.call(Command::Skills).await? {
        ServerMessage::Skills { skills, .. } => skills,
        ServerMessage::Failed { message, .. } => bail!(message),
        other => bail!("the hub answered {other:?} when asked for skills"),
    };
    Ok((hub, chosen, skills))
}

/// Says what `bot` may use; a chosen name without a skill behind it is
/// marked.
fn show(bot: &str, chosen: Option<&[String]>, skills: &[SkillInfo]) {
    match chosen {
        None => println!("{bot} may use every skill on the hub, now and later."),
        Some([]) => println!("{bot} may use no skill."),
        Some(chosen) => {
            println!("{bot} may use:");
            for name in chosen {
                match skills.iter().any(|s| &s.name == name) {
                    true => println!("  {name}"),
                    false => println!("  {name}  (no such skill on the hub)"),
                }
            }
        }
    }
}

async fn set(hub: &mut Connection, bot: &str, skills: Option<Vec<String>>) -> Result<()> {
    let set = Command::SetBotSkills {
        bot: bot.to_owned(),
        skills,
    };
    call(hub, set).await?;
    Ok(())
}

pub async fn list(bot: &str) -> Result<()> {
    let (_, chosen, skills) = open(bot).await?;
    show(bot, chosen.as_deref(), &skills);
    if skills.is_empty() {
        println!("\nThere are no skills on the hub: see `<MPHANT_HOME>/skills/<name>/SKILL.md`.");
        return Ok(());
    }
    println!("\nSkills on the hub:");
    for skill in &skills {
        println!("  {}\t{}", skill.name, skill.description);
    }
    Ok(())
}

/// Lets `bot` use `names` too. `--force` takes names the hub has no skill
/// for yet.
pub async fn add(bot: &str, args: &[&str]) -> Result<()> {
    let force = args.contains(&"--force");
    let names: Vec<&str> = args.iter().copied().filter(|a| *a != "--force").collect();
    if names.is_empty() {
        return Err(misuse("name the skills to add"));
    }
    check_names(&names)?;
    let (mut hub, chosen, skills) = open(bot).await?;
    if !force && let Some(missing) = names.iter().find(|n| !skills.iter().any(|s| s.name == **n)) {
        bail!("there is no skill `{missing}` on the hub; add it anyway with --force");
    }
    let Some(mut chosen) = chosen else {
        println!("{bot} already may use every skill on the hub, these included.");
        return Ok(());
    };
    let before = chosen.len();
    for name in names {
        if !chosen.iter().any(|c| c == name) {
            chosen.push(name.to_owned());
        }
    }
    if chosen.len() != before {
        chosen.sort();
        set(&mut hub, bot, Some(chosen.clone())).await?;
    }
    show(bot, Some(&chosen), &skills);
    Ok(())
}

/// Stops `bot` from using `names`. A bot that may use every skill is left
/// with every skill the hub has now but those.
pub async fn remove(bot: &str, names: &[&str]) -> Result<()> {
    check_names(names)?;
    let (mut hub, chosen, skills) = open(bot).await?;
    let mut kept = chosen
        .clone()
        .unwrap_or_else(|| skills.iter().map(|s| s.name.clone()).collect());
    kept.retain(|name| !names.contains(&name.as_str()));
    if chosen.as_ref() != Some(&kept) {
        set(&mut hub, bot, Some(kept.clone())).await?;
        if chosen.is_none() {
            println!("Skills added to the hub later are not given to {bot}.");
        }
    }
    show(bot, Some(&kept), &skills);
    Ok(())
}

/// Lets `bot` use every skill (`all`) or none.
pub async fn every(bot: &str, all: bool) -> Result<()> {
    let (mut hub, chosen, skills) = open(bot).await?;
    let wanted = (!all).then(Vec::new);
    if chosen != wanted {
        set(&mut hub, bot, wanted.clone()).await?;
    }
    show(bot, wanted.as_deref(), &skills);
    Ok(())
}

fn check_names(names: &[&str]) -> Result<()> {
    if let Some(bad) = names.iter().find(|n| !valid_name(n)) {
        bail!(
            "`{bad}` is not a skill's name: 1 to 64 of a-z, 0-9, - and _, starting with a letter or digit"
        );
    }
    Ok(())
}
