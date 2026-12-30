//! `mph pages`: what programs serve as web pages on the hub's machine.

use anyhow::Result;
use mphant_client::replies;
use mphant_protocol::{Command, Page};
use serde_json::{Value, json};

use crate::explain::misuse;
use crate::{connect, find, reply, take_json};

/// `pages [session] [--json]`, given the words after `pages`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let id = match *words {
        [] => None,
        [id] => Some(id),
        [_, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = match id {
        Some(id) => Some(find(&mut hub, id).await?.id),
        None => None,
    };
    let list = Command::Pages {
        session,
        known: false,
    };
    let pages = reply(replies::pages(hub.call(list).await?))?;
    if as_json {
        let pages: Vec<Value> = pages.iter().map(value).collect();
        println!("{}", json!({ "pages": pages }));
    } else if pages.is_empty() {
        println!("Nothing serves a page there.");
    } else {
        for page in &pages {
            println!("{}", line(page));
        }
    }
    Ok(())
}

fn value(page: &Page) -> Value {
    json!({
        "address": page.address(),
        "port": page.port,
        "title": page.title,
        "program": page.program,
        "session": page.session,
    })
}

fn line(page: &Page) -> String {
    let title = page.title.as_deref().unwrap_or("no title");
    let mut line = format!("{}  {title} ({}", page.address(), page.program);
    if let Some(session) = &page.session {
        line += &format!(", session {session}");
    }
    line + ")"
}
