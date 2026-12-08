use anyhow::{Context, Result};
use mphant_protocol::{DEFAULT_ADDR, PairingCode};
use mphantd::{Config, devices, herdr, store};
use tokio::net::TcpListener;

const USAGE: &str =
    "usage: mphantd [pair <device> [--read-only] | revoke <device> | devices]";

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
    let home = store::default_home()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let pair = |name: &str, control: bool| -> Result<()> {
        let code = PairingCode {
            fingerprint: mphantd::fingerprint(&home)?,
            secret: devices::pair(&home, name, control)?,
        };
        println!("{code}");
        eprintln!("Paired `{name}`. Run on that device: mphant login <code> [host:port]");
        eprintln!("The code is a credential and cannot be shown again.");
        Ok(())
    };
    match args[..] {
        [] => {}
        ["pair", name] => return pair(name, true),
        ["pair", name, "--read-only"] => return pair(name, false),
        ["revoke", name] => return devices::revoke(&home, name),
        ["devices"] => {
            for device in devices::list(&home)? {
                let access = if device.control { "control" } else { "read-only" };
                println!("{}\t{access}", device.name);
            }
            return Ok(());
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }

    let listen = std::env::var("MPHANT_LISTEN").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let config = Config {
        home,
        herdr_socket: herdr::default_socket()?,
        machine: machine_name().await?,
    };
    let listener = TcpListener::bind(&listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphantd: {} listening on {listen}", config.machine);
    mphantd::run(config, listener).await
}
