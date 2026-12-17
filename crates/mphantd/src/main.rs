use std::io::IsTerminal;
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use mphant_protocol::{DEFAULT_ADDR, PairingCode, PairingLink, hex};
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, bots, devices, herdr, mcp, relay, store};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use tokio::net::TcpListener;

const USAGE: &str = "usage: mphd [command]
  (none)                                        run the hub
  pair <device> [--read-only] [--addr host:port]  pair a device
  revoke <device>                               unpair a device
  rename <device> <new-name>                    give a paired device another name
  devices                                       list paired devices, their access and when each was last connected
  doctor [--json]                               tell which engines could answer here, and how to fix the others
  relay <host>                                  also be reachable through the relay at host
  relay off                                     stop using the relay
  relay status                                  show the relay and whether the hub is registered
  relay id                                      print this hub's id, for a relay's HUBS list
  relay mcp on|off|status [--json]              serve MCP for remote agents through your own relay
  vault set <name>                              store a secret for apps (read from stdin)
  vault remove <name>                           delete a secret
  vault list                                    list secret names
  mcp token new <client> --bot <bot> --tools <tool,…>
                                                let a remote agent call these tools of a bot over MCP
  mcp token list [--json]                       list the clients that have a token, and which the hub refuses
  mcp token revoke <client>                     take a client's token away
  mcp oauth new <client> --bot <bot> --tools <tool,…> --redirect <uri> [--secret]
                                                let a remote agent sign in with OAuth for these tools
  mcp oauth list [--json]                       list OAuth clients, how many grants each holds, and which the hub refuses
  mcp oauth revoke <client>                     remove an OAuth client and end its grants

MCP for remote agents is off by default. MPHANT_MCP_LISTEN=127.0.0.1:4748
serves it on that loopback address. `mphd relay mcp on` serves it at
https://<relay>/mcp/<hub id> through a relay you deployed yourself, and is
refused for any other relay. That relay terminates TLS for MCP: it sees MCP
requests and answers, tokens included, though never device traffic, which
stays pinned TLS end to end. Only the tools a client's token names can be
called, and sending, sharing, posting or deleting still waits for your
approval on your devices. Revoke a client with `mphd mcp token revoke`; see
docs/remote-mcp.md. OAuth (`mphd mcp oauth new`) is served wherever MCP is,
once a client is registered; signing in asks on your devices.";

async fn machine_name() -> Result<String> {
    let output = tokio::process::Command::new("hostname")
        .arg("-s")
        .output()
        .await
        .context("failed to run `hostname`")?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn relay_status(home: &std::path::Path) -> Result<()> {
    let id = hex::encode(&mphantd::fingerprint(home)?);
    let Some(host) = relay::configured(home)? else {
        println!("No relay. Set one with `mphd relay <host>`.\nHub id: {id}");
        return Ok(());
    };
    println!("Relay: {host}\nHub id: {id}");
    let since = |at: std::time::SystemTime| {
        chrono::DateTime::<chrono::Local>::from(at)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    };
    match relay::state(home) {
        Some(state) if state.host == host && state.registered => {
            println!(
                "Registered since {}, as the hub last reported.",
                since(state.since)
            );
            if relay::mcp_on(home)? {
                println!("Remote MCP: on (`mphd relay mcp status`)");
            }
        }
        Some(state) if state.host == host => println!(
            "Not registered at {}: {}",
            since(state.since),
            state.reason.as_deref().unwrap_or("no reason given")
        ),
        _ => println!("The hub has not reported on this relay yet; is it running?"),
    }
    Ok(())
}

/// When a client was made, in the local time zone with its offset.
fn local_time(at: u64) -> Result<String> {
    Ok(chrono::DateTime::from_timestamp(i64::try_from(at)?, 0)
        .map(|at| {
            at.with_timezone(&chrono::Local)
                .format("%Y-%m-%dT%H:%M:%S%:z")
                .to_string()
        })
        .unwrap_or_default())
}

/// A word for the shell as it is, or in single quotes.
fn shell_word(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.,:/@=+%".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// Whether the hub accepts a client of `kind` (`token` or `oauth`) now, by
/// its own rule (`bots::bound`, read on every request), as the JSON fields
/// `state` (`ok`, or why it is refused: `deleted`, its bot is gone;
/// `replaced`, the bot of that name is another; `legacy`, made before bots
/// were told apart and not provably for this bot), `reason` and `hint`.
/// `again` is what follows `--bot <bot>` to make it again.
fn standing(
    home: &std::path::Path,
    kind: &str,
    name: &str,
    bot: &str,
    incarnation: Option<&str>,
    created: u64,
    again: &str,
) -> serde_json::Map<String, serde_json::Value> {
    let mut fields = serde_json::Map::new();
    let Err(e) = bots::bound(home, bot, incarnation, created) else {
        fields.insert("state".into(), "ok".into());
        return fields;
    };
    // `bots::bound` refused it; only the label comes from here.
    let gone = !bots::valid_name(bot) || !home.join("bots").join(bot).join("bot.toml").is_file();
    let (state, hint) = if gone {
        (
            "deleted",
            format!(
                "`mphd mcp {kind} revoke {name}`; to keep the client, make the bot `{bot}` \
                 again, then `mphd mcp {kind} new {name} --bot {bot} {again}`"
            ),
        )
    } else {
        (
            if incarnation.is_some() {
                "replaced"
            } else {
                "legacy"
            },
            format!(
                "to let it use the bot `{bot}` there now, `mphd mcp {kind} revoke {name}`, then \
                 `mphd mcp {kind} new {name} --bot {bot} {again}`"
            ),
        )
    };
    fields.insert("state".into(), state.into());
    fields.insert("reason".into(), format!("{e:#}").into());
    fields.insert("hint".into(), hint.into());
    fields
}

/// `mphd mcp token list` and `mphd mcp oauth list`: one line per client,
/// ending in `ok` or `refused (<state>)`, with why and what to do on
/// standard error; or all of it as JSON. Never a token, secret or digest.
fn mcp_list(home: &std::path::Path, kind: &str, json: bool) -> Result<()> {
    let mut clients = Vec::new();
    if kind == "token" {
        for c in mcp::list(home)? {
            let tools = c.tools.join(",");
            let again = format!("--tools {}", shell_word(&tools));
            let incarnation = c.bot_incarnation.as_deref();
            let mut fields = standing(home, kind, &c.name, &c.bot, incarnation, c.created, &again);
            let line = format!("{}\t{}\t{tools}\t{}", c.name, c.bot, local_time(c.created)?);
            fields.insert("name".into(), c.name.into());
            fields.insert("bot".into(), c.bot.into());
            fields.insert("tools".into(), c.tools.into());
            fields.insert("created".into(), c.created.into());
            clients.push((line, fields));
        }
    } else {
        for (c, grants) in mcp::oauth_clients(home)? {
            let tools = c.tools.join(",");
            let secret = c.secret_sha256.is_some();
            let again = oauth_again(&c);
            let incarnation = c.bot_incarnation.as_deref();
            let mut fields = standing(home, kind, &c.name, &c.bot, incarnation, c.created, &again);
            let line = format!(
                "{}\t{}\t{tools}\t{}\t{}\t{}\t{grants} grants\t{}",
                c.name,
                c.bot,
                c.client_id,
                if secret { "secret" } else { "public" },
                c.redirect_uris.join(","),
                local_time(c.created)?
            );
            fields.insert("name".into(), c.name.into());
            fields.insert("bot".into(), c.bot.into());
            fields.insert("tools".into(), c.tools.into());
            fields.insert("client_id".into(), c.client_id.into());
            fields.insert("secret".into(), secret.into());
            fields.insert("redirect_uris".into(), c.redirect_uris.into());
            fields.insert("grants".into(), grants.into());
            fields.insert("created".into(), c.created.into());
            clients.push((line, fields));
        }
    }
    if json {
        let clients: Vec<_> = clients.into_iter().map(|(_, fields)| fields).collect();
        println!("{}", serde_json::to_string_pretty(&clients)?);
        return Ok(());
    }
    for (line, fields) in &clients {
        match fields["state"].as_str() {
            Some("ok") => println!("{line}\tok"),
            state => println!("{line}\trefused ({})", state.unwrap_or_default()),
        }
    }
    for (_, fields) in clients.iter().filter(|(_, f)| f["state"] != "ok") {
        eprintln!(
            "The hub refuses `{}`: {}. Fix: {}",
            fields["name"].as_str().unwrap_or_default(),
            fields["reason"].as_str().unwrap_or_default(),
            fields["hint"].as_str().unwrap_or_default()
        );
    }
    Ok(())
}

/// What follows `--bot <bot>` in `mphd mcp oauth new` to make `c` again.
fn oauth_again(c: &mcp::OAuthClient) -> String {
    let mut again = format!("--tools {}", shell_word(&c.tools.join(",")));
    for uri in &c.redirect_uris {
        again.push_str(&format!(" --redirect {}", shell_word(uri)));
    }
    if c.secret_sha256.is_some() {
        again.push_str(" --secret");
    }
    again
}

fn relay_mcp_status(home: &std::path::Path, json: bool) -> Result<()> {
    let host = relay::configured(home)?;
    let on = relay::mcp_on(home)?;
    let endpoint = match &host {
        Some(host) => Some(mphant_protocol::relay::mcp_url(
            host,
            &hex::encode(&mphantd::fingerprint(home)?),
        )),
        None => None,
    };
    let carried = match (&host, relay::state(home)) {
        (Some(host), Some(state)) if &state.host == host && state.registered => Some(state.mcp),
        _ => None,
    };
    // Who may call: never a token, secret or digest, only that one exists.
    // Each with whether the hub accepts it now (`standing`).
    let mut clients: Vec<serde_json::Value> = Vec::new();
    for c in mcp::list(home)? {
        let again = format!("--tools {}", shell_word(&c.tools.join(",")));
        let incarnation = c.bot_incarnation.as_deref();
        let mut fields = standing(
            home,
            "token",
            &c.name,
            &c.bot,
            incarnation,
            c.created,
            &again,
        );
        fields.insert("name".into(), c.name.into());
        fields.insert("bot".into(), c.bot.into());
        fields.insert("kind".into(), "token".into());
        fields.insert("tools".into(), c.tools.into());
        clients.push(fields.into());
    }
    for (c, grants) in mcp::oauth_clients(home)? {
        let again = oauth_again(&c);
        let incarnation = c.bot_incarnation.as_deref();
        let mut fields = standing(
            home,
            "oauth",
            &c.name,
            &c.bot,
            incarnation,
            c.created,
            &again,
        );
        fields.insert("name".into(), c.name.into());
        fields.insert("bot".into(), c.bot.into());
        fields.insert("kind".into(), "oauth".into());
        fields.insert("tools".into(), c.tools.into());
        fields.insert("grants".into(), grants.into());
        fields.insert("secret".into(), c.secret_sha256.is_some().into());
        clients.push(fields.into());
    }
    let refused = clients.iter().filter(|c| c["state"] != "ok").count();
    if json {
        let status = serde_json::json!({
            "relay": host,
            "on": on && host.is_some(),
            "endpoint": endpoint,
            "registered": carried.is_some(),
            "carried": carried == Some(true),
            "clients": clients,
            "refused": refused,
        });
        println!("{}", serde_json::to_string_pretty(&status)?);
        return Ok(());
    }
    match (&host, &endpoint) {
        (Some(host), Some(url)) => {
            println!(
                "Remote MCP through {host}: {}",
                if on { "on" } else { "off" }
            );
            println!("Endpoint: {url}");
            match carried {
                Some(true) => println!("The relay says it is yours and carries MCP for this hub."),
                Some(false) => println!(
                    "The relay does not say it is yours (SELF_DEPLOYED), or is too old: it carries no MCP."
                ),
                None => println!("The hub is not registered at the relay now."),
            }
        }
        _ => println!("Remote MCP through a relay: off; the hub uses no relay."),
    }
    if clients.is_empty() {
        println!("Clients: none (`mphd mcp token new`, `mphd mcp oauth new`)");
        return Ok(());
    }
    println!(
        "Clients (`mphd mcp token list`, `mphd mcp oauth list`): {}, {refused} refused",
        clients.len()
    );
    for c in &clients {
        let detail = match c["kind"].as_str() {
            Some("oauth") => format!(
                "oauth\t{} grants\t{}",
                c["grants"],
                if c["secret"] == true {
                    "secret"
                } else {
                    "public"
                }
            ),
            _ => "token".to_owned(),
        };
        let state = match c["state"].as_str() {
            Some("ok") => "ok".to_owned(),
            state => format!("refused ({})", state.unwrap_or_default()),
        };
        println!(
            "  {}\t{}\t{detail}\t{state}",
            c["name"].as_str().unwrap_or_default(),
            c["bot"].as_str().unwrap_or_default()
        );
    }
    for c in clients.iter().filter(|c| c["state"] != "ok") {
        eprintln!(
            "The hub refuses `{}`: {}. Fix: {}",
            c["name"].as_str().unwrap_or_default(),
            c["reason"].as_str().unwrap_or_default(),
            c["hint"].as_str().unwrap_or_default()
        );
    }
    Ok(())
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
    let home = store::default_home()?;
    let listen = std::env::var("MPHANT_LISTEN").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let pair = |name: &str, options: &[&str]| -> Result<()> {
        devices::check_name(name)?;
        if name.starts_with("bot:") {
            bail!("device names starting with `bot:` are reserved for bots");
        }
        let (mut control, mut addr) = (true, None);
        let mut options = options.iter();
        while let Some(option) = options.next() {
            match *option {
                "--read-only" => control = false,
                "--addr" => addr = Some(*options.next().context("--addr needs host:port")?),
                other => bail!("unknown option `{other}`\n{USAGE}"),
            }
        }
        let relay = relay::configured(&home)?;
        // Prefer where the running hub actually listens over what this
        // process was configured with.
        let running = std::fs::read_to_string(home.join("listen")).ok();
        let addr = match addr {
            Some(addr) => addr.to_owned(),
            None => {
                let listening = running.as_deref().unwrap_or(&listen);
                let ip = listening.parse::<SocketAddr>().ok().map(|a| a.ip());
                match (ip, &relay) {
                    // No other device reaches a hub on loopback; through
                    // the relay they can.
                    (Some(ip), Some(_)) if ip.is_loopback() => String::new(),
                    (Some(ip), Some(_)) if ip.is_unspecified() => {
                        eprintln!(
                            "The hub listens on every interface; the link goes through the relay only. Add --addr host:port to let the device try that address first."
                        );
                        String::new()
                    }
                    (Some(ip), None) if ip.is_unspecified() => bail!(
                        "the hub listens on every interface; say which address the device should use with --addr host:port"
                    ),
                    _ => listening.to_owned(),
                }
            }
        };
        let link = PairingLink {
            addr,
            relay,
            code: PairingCode {
                fingerprint: mphantd::fingerprint(&home)?,
                secret: devices::pair(&home, name, control)?,
            },
        };
        let qr = QrCode::new(link.to_string())
            .map_err(|e| anyhow!("cannot draw the QR code: {e}"))?
            .render::<Dense1x2>()
            .build();
        // Black on white whatever the terminal's theme: a code drawn in the
        // theme's own colors is inverted on dark terminals, and not every
        // scanner reads that.
        let colored = std::io::stderr().is_terminal();
        for line in qr.lines() {
            if colored {
                eprintln!("\x1b[30;107m{line}\x1b[0m");
            } else {
                eprintln!("{line}");
            }
        }
        println!("{link}");
        eprintln!("Paired `{name}`. Scan the code in the app, or run: mph login <link>");
        eprintln!("The link is a credential and cannot be shown again.");
        Ok(())
    };
    let vault = Vault {
        home: home.clone(),
        backend: Backend::from_env(),
    };
    match args[..] {
        [] => {}
        ["pair", name, ref options @ ..] => return pair(name, options),
        ["revoke", name] => return devices::revoke(&home, name),
        ["rename", from, to] => return devices::rename(&home, from, to),
        ["relay", "id"] => {
            println!("{}", hex::encode(&mphantd::fingerprint(&home)?));
            return Ok(());
        }
        ["relay", "status"] => return relay_status(&home),
        ["relay", "mcp"] | ["relay", "mcp", "status"] => return relay_mcp_status(&home, false),
        ["relay", "mcp", "status", "--json"] => return relay_mcp_status(&home, true),
        ["relay", "mcp", "on"] => {
            relay::set_mcp(&home, true)?;
            let host = relay::configured(&home)?.unwrap_or_default();
            let id = hex::encode(&mphantd::fingerprint(&home)?);
            println!("{}", mphant_protocol::relay::mcp_url(&host, &id));
            eprintln!(
                "Remote MCP is on through {host}, at the address above, within a few seconds.\n\
                 The relay terminates TLS for MCP: it sees MCP requests and answers, tokens\n\
                 included. It never sees device traffic, which stays pinned TLS end to end.\n\
                 Clients need a token: `mphd mcp token new <client> --bot <bot> --tools <tool,…>`,\n\
                 or sign in with OAuth once registered with `mphd mcp oauth new`;\n\
                 they get only those tools, and sending, sharing, posting or deleting still waits\n\
                 for your approval. `mphd mcp token revoke <client>` takes one away,\n\
                 `mphd relay mcp off` turns it all off."
            );
            return Ok(());
        }
        ["relay", "mcp", "off"] => {
            relay::set_mcp(&home, false)?;
            eprintln!(
                "Remote MCP through the relay is off; the relay refuses MCP requests within a few seconds."
            );
            return Ok(());
        }
        ["relay", "mcp", ..] => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
        ["relay", "off"] => {
            relay::configure(&home, None)?;
            eprintln!("The hub no longer uses a relay; devices reach it at its address only.");
            return Ok(());
        }
        ["relay", host] => {
            let host = relay::configure(&home, Some(host))?.unwrap_or_default();
            eprintln!(
                "The hub registers at {host} within a few seconds; check with `mphd relay status`.\n\
                 Links from `mphd pair` now name the relay. Devices that connect to the hub, at its\n\
                 address or through the relay it used before, are told the new one and use it from\n\
                 then on; a device that cannot reach the hub at all can be given it in its settings.\n\
                 A relay you deployed yourself serves only the hubs in its HUBS list; this hub's id\n\
                 is {}.",
                hex::encode(&mphantd::fingerprint(&home)?)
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
                    .and_then(|&at| chrono::DateTime::from_timestamp(i64::try_from(at).ok()?, 0))
                    .map_or_else(
                        || "never".to_owned(),
                        |at| {
                            at.with_timezone(&chrono::Local)
                                .format("%Y-%m-%dT%H:%M:%S%:z")
                                .to_string()
                        },
                    );
                println!("{}\t{access}\t{at}", device.name);
            }
            return Ok(());
        }
        ["vault", "list"] => {
            for name in vault.names()? {
                println!("{name}");
            }
            return Ok(());
        }
        ["vault", "set", name] => {
            // Never taken from the command line, where other programs and
            // the shell history would see it.
            let secret = if std::io::stdin().is_terminal() {
                rpassword::prompt_password(format!("Secret `{name}`: "))?
            } else {
                std::io::read_to_string(std::io::stdin())?
            };
            return vault.set(name, secret.trim_end_matches(['\r', '\n']));
        }
        ["vault", "remove", name] => return vault.remove(name),
        ["mcp", "oauth", "new", client, ref options @ ..] => {
            let (mut bot, mut tools, mut redirects, mut secret) =
                (None, Vec::new(), Vec::new(), false);
            let mut options = options.iter();
            while let Some(option) = options.next() {
                match *option {
                    "--bot" => bot = Some(*options.next().context("--bot needs a bot's name")?),
                    "--tools" => {
                        let names = options.next().context("--tools needs tool names")?;
                        tools.extend(names.split(',').map(|t| t.trim().to_owned()));
                    }
                    "--redirect" => redirects
                        .push((*options.next().context("--redirect needs a URI")?).to_owned()),
                    "--secret" => secret = true,
                    other => bail!("unknown option `{other}`\n{USAGE}"),
                }
            }
            let bot = bot.context("say which bot's tools with --bot <bot>")?;
            let (id, secret) =
                mcp::new_oauth_client(&home, client, bot, &tools, &redirects, secret)?;
            println!("client_id: {id}");
            if let Some(secret) = &secret {
                println!("client_secret: {secret}");
            }
            eprintln!(
                "Registered `{client}` for OAuth, acting as the bot `{bot}`. Type the client id{}\n\
                 into the agent's settings; {}. Signing in shows a code\n\
                 and asks on your devices: approve only if the codes match. Calls that send,\n\
                 share, post or delete still wait for your approval.",
                if secret.is_some() { " and secret" } else { "" },
                if secret.is_some() {
                    "the secret cannot be shown again"
                } else {
                    "it is a public client, held to PKCE"
                },
            );
            return Ok(());
        }
        ["mcp", "oauth", "list"] => return mcp_list(&home, "oauth", false),
        ["mcp", "oauth", "list", "--json"] => return mcp_list(&home, "oauth", true),
        ["mcp", "oauth", "revoke", client] => return mcp::revoke(&home, client),
        ["mcp", "token", "new", client, ref options @ ..] => {
            let (mut bot, mut tools) = (None, Vec::new());
            let mut options = options.iter();
            while let Some(option) = options.next() {
                match *option {
                    "--bot" => bot = Some(*options.next().context("--bot needs a bot's name")?),
                    "--tools" => {
                        let names = options.next().context("--tools needs tool names")?;
                        tools.extend(names.split(',').map(|t| t.trim().to_owned()));
                    }
                    other => bail!("unknown option `{other}`\n{USAGE}"),
                }
            }
            let bot = bot.context("say which bot's tools with --bot <bot>")?;
            let token = mcp::new_token(&home, client, bot, &tools)?;
            println!("{token}");
            eprintln!(
                "Made a token for `{client}`, acting as the bot `{bot}`. Give it to the client as\n\
                 `Authorization: Bearer <token>`; it cannot be shown again. Calls that send,\n\
                 share, post or delete still wait for your approval."
            );
            return Ok(());
        }
        ["mcp", "token", "list"] => return mcp_list(&home, "token", false),
        ["mcp", "token", "list", "--json"] => return mcp_list(&home, "token", true),
        ["mcp", "token", "revoke", client] => return mcp::revoke(&home, client),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }

    let config = Config {
        home,
        herdr_socket: herdr::default_socket()?,
        machine: machine_name().await?,
        cli: std::env::current_exe()?
            .canonicalize()?
            .with_file_name("mph"),
        routine_tick: Duration::from_secs(15),
        vault: vault.backend,
        transcripts: mphantd::transcript::Roots::of(std::path::Path::new(
            &std::env::var_os("HOME").context("HOME is not set")?,
        )),
        browser: std::env::var_os("MPHANT_BROWSER").map(Into::into),
        mcp_listen: match std::env::var("MPHANT_MCP_LISTEN") {
            Ok(addr) if !addr.is_empty() => Some(addr.parse().with_context(|| {
                format!("MPHANT_MCP_LISTEN is `{addr}`, not an address such as 127.0.0.1:4748")
            })?),
            _ => None,
        },
    };
    let listener = TcpListener::bind(&listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphd: {} listening on {listen}", config.machine);
    mphantd::run(config, listener).await
}
