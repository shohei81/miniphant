use std::io::IsTerminal;
use std::net::SocketAddr;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use mphant_protocol::{DEFAULT_ADDR, PairingCode, PairingLink};
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, devices, herdr, store};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;
use tokio::net::TcpListener;

const USAGE: &str = "usage: mphd [command]
  (none)                                        run the hub
  pair <device> [--read-only] [--addr host:port]  pair a device
  revoke <device>                               unpair a device
  devices                                       list paired devices
  vault set <name>                              store a secret for apps (read from stdin)
  vault remove <name>                           delete a secret
  vault list                                    list secret names";

async fn machine_name() -> Result<String> {
    let output = tokio::process::Command::new("hostname")
        .arg("-s")
        .output()
        .await
        .context("failed to run `hostname`")?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Asked for, the usage is the answer: on stdout, and not a failure.
    if matches!(args[..], ["--help" | "-h" | "help"]) {
        println!("{USAGE}");
        return Ok(());
    }
    let home = store::default_home()?;
    let listen = std::env::var("MPHANT_LISTEN").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let pair = |name: &str, options: &[&str]| -> Result<()> {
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
        // Prefer where the running hub actually listens over what this
        // process was configured with.
        let running = std::fs::read_to_string(home.join("listen")).ok();
        let addr = addr.or(running.as_deref()).unwrap_or(&listen);
        if addr
            .parse::<SocketAddr>()
            .is_ok_and(|a| a.ip().is_unspecified())
        {
            bail!(
                "the hub listens on every interface; say which address the device should use with --addr host:port"
            );
        }
        let link = PairingLink {
            addr: addr.to_owned(),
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
        ["devices"] => {
            for device in devices::list(&home)? {
                let access = if device.control {
                    "control"
                } else {
                    "read-only"
                };
                println!("{}\t{access}", device.name);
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
    };
    let listener = TcpListener::bind(&listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphd: {} listening on {listen}", config.machine);
    mphantd::run(config, listener).await
}
