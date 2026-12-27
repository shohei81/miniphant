//! `mph doctor`: what this device and the hub know of what may be wrong, to
//! read or to paste into an issue. `mphd doctor` looks at the hub's machine.

use anyhow::{Result, bail};
use mphant_client::diagnostics::{Diagnosis, HubLink};
use mphant_client::{Connection, replies};
use mphant_protocol::Command;
use mphant_protocol::diagnostics::ConnectionWay;
use serde_json::{Value, json};

use crate::explain::misuse;
use crate::{login, take_json};

/// `doctor [--json]`, given the words after `doctor`. Fails when the hub does
/// not say anything, after what is known without it.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    if let Some(odd) = words.first() {
        return Err(misuse(format!("unexpected `{odd}`")));
    }
    let found = diagnose().await?;
    if as_json {
        println!("{}", value(&found));
    } else {
        print!("{}", found.text(false));
    }
    match found.refused {
        Some(why) => bail!(why),
        None => Ok(()),
    }
}

async fn diagnose() -> Result<Diagnosis> {
    let (login, device) = login::login()?;
    let mut hub = match Connection::open(&login, device.as_ref()).await {
        Ok(hub) => hub,
        Err(error) => return Ok(Diagnosis::new(HubLink::failed(&error), Err(error))),
    };
    let mut link = HubLink::of(&hub);
    let answer = async {
        link.pinged(hub.ping().await?);
        replies::diagnostics(hub.call(Command::Diagnostics).await?)
    };
    let answer = answer.await;
    Ok(Diagnosis::new(link, answer))
}

fn value(found: &Diagnosis) -> Value {
    let link = &found.link;
    json!({
        "device": {
            "version": link.version,
            "protocol": link.protocol,
            "system": link.system,
            "now": link.now,
            "way": link.route.map(ConnectionWay::from),
            "address": link.address,
            "ping_us": link.ping_us,
        },
        "hub": found.hub,
        "error": found.refused,
    })
}
