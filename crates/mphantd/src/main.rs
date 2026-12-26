use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use mphant_client::nearby::Reach;
use mphant_protocol::DEFAULT_ADDR;
use mphant_protocol::login::RelayAt;
use mphantd::{Config, devices, peer, store};
use tokio::net::TcpListener;

const USAGE: &str = "usage: mphd [command]
  (none)                                        run the hub
  pair [--read-only]                            show a code that pairs a phone or a computer, and wait for it
  revoke <device>                               unpair a device
  rename <device> <new-name>                    give a paired device another name
  devices                                       list paired devices, their access and when each was last connected
  doctor [--json]                               tell which coding agents the hub finds here, and what is wrong with its terminals, service or relay
  terminals stop [--yes]                        end every session on this machine, with the programs running in them
  relay public                                  join devices that find no direct way through the public relays of iroh's makers (the default)
  relay <url> [--token <token> | --token-stdin]
                                                through a relay of your own, and ask nothing of theirs
  relay off                                     reach this machine directly or not at all
  relay status [--json]                         show the choice, and whether the hub is connected to its relay

Sessions outlive the hub: stopping or updating it leaves their programs
running, and the next hub shows them again.";

async fn machine_name() -> Result<String> {
    let output = tokio::process::Command::new("hostname")
        .arg("-s")
        .output()
        .await
        .context("failed to run `hostname`")?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// `mphd relay status`
fn relay_status(home: &Path, json: bool) -> Result<()> {
    let relay = peer::relay(home)?;
    let state = peer::relay_state(home);
    let (choice, own) = match &relay {
        None => ("off", None),
        Some(RelayAt::Public { .. }) => ("public", None),
        Some(RelayAt::Own { url, token }) => ("own", Some((url, token.is_some()))),
    };
    if json {
        let near = state.as_ref().and_then(|state| state.url.as_ref());
        println!(
            "{}",
            serde_json::json!({
                "relay": choice,
                "url": own.map(|(url, _)| url).or(near),
                "token": own.is_some_and(|(_, token)| token),
                "connected": state.as_ref().map(|state| state.connected),
                "problem": state.as_ref().and_then(|state| state.problem.as_ref()),
            })
        );
        return Ok(());
    }
    match own {
        None => println!("Relay: {choice}"),
        Some((url, true)) => println!("Relay: {url}, with a token"),
        Some((url, false)) => println!("Relay: {url}"),
    }
    let Some(state) = state else {
        if relay.is_some() {
            println!(
                "Not in use: no device of another machine is paired and no code is open, or the hub does not run."
            );
        }
        return Ok(());
    };
    let since = i64::try_from(state.since)
        .ok()
        .and_then(|at| Timestamp::from_second(at).ok())
        .map(|at| {
            at.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .context("the hub's last word on the relay has no time")?;
    match (state.connected, state.url, state.problem) {
        (true, Some(url), _) => println!("Connected to {url} since {since}."),
        (true, None, _) => println!("Connected since {since}."),
        (false, _, None) => println!("Connecting."),
        (false, _, Some(problem)) => println!("Not connected since {since}: {problem}."),
    }
    Ok(())
}

/// `mphd relay <url> [--token <token> | --token-stdin]`
fn own_relay(url: &str, options: &[&str]) -> Result<RelayAt> {
    let token = match options {
        [] => None,
        ["--token", token] => Some((*token).to_owned()),
        // Where other programs do not see it among the arguments.
        ["--token-stdin"] => {
            let mut token = String::new();
            std::io::stdin().read_line(&mut token)?;
            Some(token.trim().to_owned())
        }
        _ => bail!("usage: mphd relay <url> [--token <token> | --token-stdin]"),
    };
    peer::own(url, token)
}

/// `mphd terminals stop`: ends the process that holds the terminals, and
/// every session with it. `yes` when the user need not be asked.
async fn stop_terminals(home: &Path, yes: bool) -> Result<()> {
    let sessions = match mphant_term::running(home).await {
        Ok(None) => {
            eprintln!("No session is running.");
            return Ok(());
        }
        Ok(Some(running)) => match running.terminals.len() {
            1 => "1 session".to_owned(),
            n => format!("{n} sessions"),
        },
        // One of another version is ended all the same, uncounted.
        Err(e) if e.is::<mphant_term::Incompatible>() => "Every session".to_owned(),
        Err(e) => return Err(e),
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
        ["revoke", name] => return devices::revoke(&home, name),
        ["rename", from, to] => return devices::rename(&home, from, to),
        ["terminals", "stop"] => return stop_terminals(&home, false).await,
        ["terminals", "stop", "--yes"] => return stop_terminals(&home, true).await,
        ["relay", "status"] => return relay_status(&home, false),
        ["relay", "status", "--json"] => return relay_status(&home, true),
        ["relay", choice, ref options @ ..] => {
            let relay = match (choice, options) {
                ("off", []) => None,
                ("public", []) => Some(RelayAt::Public { near: None }),
                (url, options) => Some(own_relay(url, options)?),
            };
            peer::set_relay(&home, relay.as_ref())?;
            eprintln!(
                "{}\nThe running hub follows within seconds. Devices that are connected hear of it; one that is\n\
                 not, and finds no direct way, has to be paired again.",
                match &relay {
                    None =>
                        "No relay is used any more: devices reach this machine where a direct way leads to it.",
                    Some(RelayAt::Public { .. }) => "The public relays of iroh's makers are used.",
                    Some(RelayAt::Own { .. }) =>
                        "Your relay is used, and nothing is asked of iroh's makers.",
                }
            );
            return Ok(());
        }
        ["devices"] => {
            let seen = devices::last_seen(&home)?;
            for device in devices::list(&home)? {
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
                println!("{}\t{access}\t{at}", device.name);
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
            "mphd: listening on {listen} instead of {told}: other machines come through iroh now"
        );
    }
    let listener = TcpListener::bind(listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphd: {} listening on {listen}", config.machine);
    mphantd::run(config, listener).await
}
