use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use mphant_client::circle::Card;
use mphant_client::nearby::Reach;
use mphant_protocol::circle::Fingerprint;
use mphant_protocol::{AwakeWhen, DEFAULT_ADDR};
use mphantd::doctor::Reach as Found;
use mphantd::{Config, awake, circle, devices, machine_name, store};
use tokio::net::TcpListener;

const USAGE: &str = "usage: mphd [command]
  (none)                                        run the hub
  pair [--read-only]                            show a code that pairs a phone or a computer, and wait for it
  revoke <device>                               unpair a device; if it is one of yours, only a new code lets it in again
  distrust                                      forget which devices are yours, and unpair them; an app of yours here or over SSH brings them back, so revoke those to keep out
  rename <device> <new-name>                    give a paired device another name
  devices                                       list paired devices, their access and when each was last connected
  doctor [--json]                               tell which coding agents the hub finds here, and what is wrong with its terminals or service, and where other machines find this one
  terminals stop [--yes]                        end every session on this machine, with the programs running in them
  awake [agents|plugged-in|never]               show when this computer is kept awake, or choose: while an agent works or waits for you, whenever it is plugged in, or never
  reach [--json]                                show where devices of other machines find this one
  --version                                     tell which version of the hub this is

Sessions outlive the hub: stopping or updating it leaves their programs
running, and the next hub shows them again.";

fn said_awake(when: AwakeWhen) -> &'static str {
    match when {
        AwakeWhen::Agents | AwakeWhen::Unknown => {
            "agents: kept awake while an agent works or waits for you. On battery one that only waits keeps it awake for 30 minutes."
        }
        AwakeWhen::PluggedIn => {
            "plugged-in: kept awake whenever it is plugged in, and on battery while an agent works or, for 30 minutes, waits for you."
        }
        AwakeWhen::Never => "never: it sleeps as the system has it.",
    }
}

/// `mphd terminals stop`: ends the process that holds the terminals, and
/// every session with it, also those that would come back after a restart. `yes`
/// when the user need not be asked.
async fn stop_terminals(home: &Path, yes: bool) -> Result<()> {
    let running = match mphant_term::running(home).await {
        Ok(running) => Some(running.map_or(Vec::new(), |running| running.terminals)),
        // One of another version is ended all the same, uncounted.
        Err(e) if e.is::<mphant_term::Incompatible>() => None,
        Err(e) => return Err(e),
    };
    let sessions = match running.map(|open| open.len() + mphantd::on_their_way(home, &open)) {
        Some(0) => {
            eprintln!("No session is running.");
            return mphant_term::stop(home).await;
        }
        Some(1) => "1 session".to_owned(),
        Some(n) => format!("{n} sessions"),
        None => "Every session".to_owned(),
    };
    if !yes {
        let what = format!("{sessions} will end, with the programs running in them.");
        if !std::io::stdin().is_terminal() {
            bail!("{what} Add --yes to do so");
        }
        eprint!("{what} End them? [y/N] ");
        std::io::stderr().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim(), "y" | "Y" | "yes") {
            bail!("nothing was ended");
        }
    }
    mphantd::none_comes_back(home)?;
    mphant_term::stop(home).await
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Asked for, after any command, the usage is the answer: on stdout, not
    // a failure, and before anything is read or written.
    if args.first() == Some(&"help") || args.iter().any(|a| matches!(*a, "--help" | "-h")) {
        println!("{USAGE}");
        return Ok(());
    }
    if let ["--version" | "-V" | "version"] = args[..] {
        println!("mphd {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Before the home is found, which creates it: the doctor only looks.
    if args.first() == Some(&"doctor") {
        return mphantd::doctor::run(&args[1..]).await;
    }
    // For the phones, which run it over SSH and read its answer, whatever
    // goes wrong. Not in the usage: a person pairs.
    if args.first() == Some(&"join") {
        if !mphantd::join::run(&args[1..], machine_name().await).await {
            std::process::exit(1);
        }
        return Ok(());
    }
    // The process that holds the terminals, which the hub starts: it
    // touches nothing of the hub's.
    if let ["terminals", "serve", home] = args[..] {
        return mphant_term::host::serve(Path::new(home)).await;
    }
    let home = store::default_home()?;
    match args[..] {
        [] => {}
        ["pair", ref options @ ..] => return mphantd::pair::run(options).await,
        ["revoke", name] => {
            let lost = devices::revoke(&home, name, devices::Revoker::Here)?;
            if !lost.is_empty() {
                println!(
                    "{} came in by {name} alone and may not come here any more either: let those you know in again with a code.",
                    lost.join(", ")
                );
            }
            return Ok(());
        }
        ["distrust"] => {
            let names = circle::distrust(&home)?;
            match names.is_empty() {
                true => println!("No device was trusted here."),
                false => println!("Not trusted here any more: {}.", names.join(", ")),
            }
            return Ok(());
        }
        ["rename", from, to] => return devices::rename(&home, from, to),
        ["terminals", "stop"] => return stop_terminals(&home, false).await,
        ["terminals", "stop", "--yes"] => return stop_terminals(&home, true).await,
        ["awake"] => {
            println!("{}", said_awake(awake::read(&home)?));
            return Ok(());
        }
        ["awake", choice] => {
            let when = match choice {
                "agents" => AwakeWhen::Agents,
                "plugged-in" => AwakeWhen::PluggedIn,
                "never" => AwakeWhen::Never,
                _ => bail!("choose agents, plugged-in or never"),
            };
            awake::choose(&home, when)?;
            println!("{}", said_awake(when));
            return Ok(());
        }
        ["reach"] | ["reach", "--json"] => {
            let reach = Found::of(&home, &machine_name().await?).await;
            if args.len() > 1 {
                println!("{}", serde_json::to_string(&reach)?);
            } else {
                print!("{}", reach.text());
            }
            return Ok(());
        }
        ["devices"] => {
            let seen = devices::last_seen(&home)?;
            let book = circle::read(&home)?;
            let whose = |card: &Card| match circle::let_in_by(&book, card) {
                Some(by) => format!("yours, let in by {by}"),
                None => "yours".to_owned(),
            };
            let paired = devices::list(&home)?;
            let mut shown = Vec::new();
            // The app here has a login without a key, and is known by its name.
            let own = Fingerprint(mphantd::fingerprint(&home)?);
            let card = |device: &devices::Device| match device.login() {
                Some(login) => book.with_login(&login),
                None => book
                    .members()
                    .find(|card| card.hub == Some(own) && card.name == device.name),
            };
            for device in paired {
                let access = if device.control {
                    "control"
                } else {
                    "read-only"
                };
                // In the local time zone with its offset, for people and
                // the apps alike.
                let at = seen
                    .get(&device.token_sha256)
                    .and_then(|&at| Timestamp::from_second(i64::try_from(at).ok()?).ok())
                    .map_or_else(
                        || "never".to_owned(),
                        |at| {
                            at.to_zoned_datetime(TimeZone::system())
                                .strftime("%Y-%m-%dT%H:%M:%S%:z")
                                .to_string()
                        },
                    );
                let card = card(&device);
                shown.extend(card.iter().map(|card| card.id));
                let whose = card.map(|card| format!("\t{}", whose(&card)));
                let whose = whose.unwrap_or_default();
                println!("{}\t{access}\t{at}{whose}", device.name);
            }
            // Those who may come and have not yet.
            for card in book.members().filter(|card| !shown.contains(&card.id)) {
                println!("{}\tcontrol\tnever\t{}", card.name, whose(&card));
            }
            return Ok(());
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }

    let _only = store::own(&home)?;
    let hub = std::env::current_exe()?.canonicalize()?;
    let config = Config {
        machine: machine_name().await?,
        cli: hub.with_file_name("mph"),
        host: vec![
            OsString::from(hub),
            "terminals".into(),
            "serve".into(),
            home.clone().into(),
        ],
        // For the tests: seen and reached on this machine only, on an mDNS
        // port of their own.
        nearby: match std::env::var("MPHANT_NEARBY_PORT") {
            Ok(port) => Reach::Machine {
                port: port.parse().context("MPHANT_NEARBY_PORT is not a port")?,
            },
            Err(_) => Reach::Network,
        },
        home,
        transcripts: mphantd::transcript::Roots::of(Path::new(
            &std::env::var_os("HOME").context("HOME is not set")?,
        )),
    };
    let told = std::env::var("MPHANT_LISTEN").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let listen = mphantd::listen(&told)?;
    if told.contains(':') && told != listen.to_string() {
        eprintln!(
            "mphd: listening on {listen} instead of {told}: other machines have a port of their own (mphd reach)"
        );
    }
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphd: {} listening on {listen}", config.machine);
    mphantd::run(config, listener).await
}
