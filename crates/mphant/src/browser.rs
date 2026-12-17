//! `mph bot browser`: watch a bot's browser, take it over, forget it.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use mphant_client::Received;
use mphant_protocol::{BrowserInput, Command, PointerAction, PointerButton, ServerMessage};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::usage::misuse;
use crate::{call, connect};

/// What a line typed during a take-over does.
fn input(line: &str) -> Result<Vec<BrowserInput>> {
    let (verb, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let numbers = || -> Result<Vec<i32>> {
        rest.split_whitespace()
            .map(|n| n.parse().with_context(|| format!("`{n}` is not a number")))
            .collect()
    };
    Ok(match verb {
        "click" => {
            let [x, y] = numbers()?[..] else {
                bail!("click X Y");
            };
            let press = |action| BrowserInput::Pointer {
                action,
                x,
                y,
                button: PointerButton::Left,
                clicks: 1,
            };
            vec![press(PointerAction::Down), press(PointerAction::Up)]
        }
        "scroll" => {
            let [x, y, dy] = numbers()?[..] else {
                bail!("scroll X Y DY");
            };
            vec![BrowserInput::Wheel { x, y, dx: 0, dy }]
        }
        "type" => vec![BrowserInput::Text {
            text: rest.to_owned(),
        }],
        "key" => vec![BrowserInput::Key {
            key: rest.trim().to_owned(),
        }],
        "open" => vec![BrowserInput::Navigate {
            url: rest.trim().to_owned(),
        }],
        _ => bail!("lines are `click X Y`, `type TEXT`, `key KEY`, `scroll X Y DY` or `open URL`"),
    })
}

/// `mph bot browser <bot> (--watch DIR [--frames N] | --take-over | --forget)`.
pub(crate) async fn run(bot: &str, options: &[&str]) -> Result<()> {
    let (mut watch, mut frames, mut take, mut forget) = (None, None, false, false);
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--watch" => {
                watch = Some(PathBuf::from(
                    options
                        .next()
                        .ok_or_else(|| misuse("--watch needs a directory"))?,
                ))
            }
            "--frames" => {
                let n: u64 = options
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or_else(|| misuse("--frames needs a number"))?;
                frames = Some(n);
            }
            "--take-over" => take = true,
            "--forget" => forget = true,
            other => return Err(misuse(format!("unknown option `{other}`"))),
        }
    }
    if !forget && watch.is_none() && !take {
        return Err(misuse("say --watch DIR, --take-over or --forget"));
    }
    let bot = bot.to_owned();
    let mut hub = connect().await?;
    if forget {
        call(&mut hub, Command::ForgetBrowser { bot }).await?;
        println!("The browser and its profile are gone.");
        return Ok(());
    }
    if take {
        call(&mut hub, Command::TakeOver { bot: bot.clone() }).await?;
        eprintln!(
            "You have the browser. Type `click X Y`, `type TEXT`, `key KEY`, `scroll X Y DY` or `open URL`; end the input to hand it back."
        );
    }
    if let Some(dir) = &watch {
        std::fs::create_dir_all(dir)?;
        call(&mut hub, Command::WatchBrowser { bot: bot.clone() }).await?;
    }
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut typing = take;
    let mut saved = 0;
    loop {
        tokio::select! {
            line = lines.next_line(), if typing => match line? {
                Some(line) if line.trim().is_empty() => {}
                Some(line) => match input(&line) {
                    Ok(inputs) => {
                        for input in inputs {
                            hub.send(Command::BrowserInput { bot: bot.clone(), input }).await?;
                        }
                    }
                    Err(e) => eprintln!("{e:#}"),
                },
                None => {
                    typing = false;
                    call(&mut hub, Command::HandBack { bot: bot.clone() }).await?;
                    eprintln!("Handed back.");
                    if watch.is_none() {
                        return Ok(());
                    }
                }
            },
            received = hub.receive() => match received? {
                Received::Frame { frame, jpeg } => {
                    let dir = watch.as_ref().context("a frame came that was not asked for")?;
                    let path = dir.join(format!("{:06}.jpg", frame.seq));
                    std::fs::write(&path, &jpeg)?;
                    println!("{}\t{}x{}\t{}\t{}", path.display(), frame.width, frame.height, frame.url, frame.title);
                    saved += 1;
                    if frames.is_some_and(|n| saved >= n) {
                        if typing {
                            call(&mut hub, Command::HandBack { bot: bot.clone() }).await?;
                        }
                        return Ok(());
                    }
                    hub.send(Command::FrameSeen { bot: bot.clone(), seq: frame.seq }).await?;
                }
                Received::Message(ServerMessage::BrowserClosed { .. }) => {
                    eprintln!("The browser was closed.");
                    return Ok(());
                }
                Received::Message(ServerMessage::Failed { message, .. }) => eprintln!("{message}"),
                _ => {}
            },
        }
    }
}
