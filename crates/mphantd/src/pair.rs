//! `mphd pair`: a code on the terminal that pairs a phone or a computer, for
//! a machine without a screen. The running hub makes it, as for the apps.

use std::io::IsTerminal;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use mphant_client::replies::{self, Invited};
use mphant_client::{Connection, Error};
use mphant_protocol::login::Login;
use mphant_protocol::{Command, ServerMessage};
use qrcode::render::unicode::Dense1x2;
use qrcode::{EcLevel, QrCode};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::timeout;

use crate::{devices, fingerprint, join, peer, store};

/// `mphd pair [--read-only]`: shows a code, waits until a device used it, and
/// says which. Ends the code when interrupted.
pub async fn run(args: &[&str]) -> Result<()> {
    let control = match args {
        [] => true,
        ["--read-only"] => false,
        [other, ..] => bail!("unknown option `{other}`; usage: mphd pair [--read-only]"),
    };
    let home = store::default_home()?;
    let here = std::env::var_os("MPHANT_SESSION").is_some_and(|session| !session.is_empty());
    if control && here && devices::list(&home)?.iter().any(|device| !device.control) {
        bail!(
            "a device that may only watch sees this terminal, and could use the code itself; run `mphd pair` in another terminal, use the app, or give `--read-only`"
        );
    }
    // From where the sign-in came, nothing says who watches that terminal.
    if control && std::env::var_os("SSH_CONNECTION").is_some() && std::io::stdin().is_terminal() {
        eprint!(
            "If this is a Miniphant terminal of another computer, a device that may only watch there\n\
             sees the code too, and could use it. Enter shows the code, Ctrl-C ends this. "
        );
        if std::io::stdin().read_line(&mut String::new())? == 0 {
            bail!("no code was made");
        }
    }
    join::hub(&home, fingerprint(&home)?).await?;
    let path = home.join("hub-login");
    let login: Login = std::fs::read_to_string(&path)
        .map_err(anyhow::Error::from)
        .and_then(|login| Ok(login.parse()?))
        .with_context(|| format!("cannot read {}", path.display()))?;
    let mut hub = Connection::open(&login, None).await?;
    let invited = replies::invited(hub.call(Command::Invite { control }).await?)?;
    let invited = invited.map_err(anyhow::Error::msg)?;

    // Before the code is shown: from then on it has to be closed.
    let told_to_end = told_to_end()?;
    draw(&invited.link)?;
    println!("{}", invited.link);
    eprintln!(
        "Open Miniphant or the camera on the phone and point it at the code, or paste the link in\n\
         Miniphant on another computer, or run there: mph login <link>\n\
         It pairs one device{} and is valid for 10 minutes. Waiting; Ctrl-C ends it.",
        if control {
            ""
        } else {
            ", which may only watch,"
        }
    );
    if let Some(problem) = peer::relay_state(&home).and_then(|state| state.problem) {
        eprintln!("Only a device on this network can use it now: {problem}.");
    }

    let left = UNIX_EPOCH + Duration::from_secs(invited.until);
    let left = left.duration_since(SystemTime::now()).unwrap_or_default();
    tokio::select! {
        used = timeout(left, used(&mut hub, &invited)) => {
            let name = used.map_err(|_| anyhow!("the code is out of date; run `mphd pair` again"))??;
            eprintln!("{name} is connected.");
            Ok(())
        }
        () = told_to_end => {
            let close = Command::CloseInvite { ticket: invited.ticket };
            let _ = timeout(Duration::from_secs(1), hub.call(close)).await;
            bail!("the code was closed; no device used it");
        }
    }
}

/// Comes back when somebody ends this command, or closes its terminal.
fn told_to_end() -> Result<impl Future<Output = ()>> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut hangup = signal(SignalKind::hangup())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
        }
    })
}

/// The name of the device that used the invitation, once one did.
async fn used(hub: &mut Connection, invited: &Invited) -> Result<String, Error> {
    loop {
        if let ServerMessage::DeviceAdded { name, ticket, .. } = hub.recv().await?
            && ticket == Some(invited.ticket)
        {
            return Ok(name);
        }
    }
}

fn draw(link: &str) -> Result<()> {
    let code = QrCode::with_error_correction_level(link, EcLevel::L)
        .map_err(|e| anyhow!("cannot draw the QR code: {e}"))?
        .render::<Dense1x2>()
        .build();
    // Black on white whatever the terminal's theme: a code drawn in the
    // theme's own colors is inverted on dark terminals, and not every
    // scanner reads that.
    let colored = std::io::stderr().is_terminal();
    for line in code.lines() {
        if colored {
            eprintln!("\x1b[30;107m{line}\x1b[0m");
        } else {
            eprintln!("{line}");
        }
    }
    Ok(())
}
