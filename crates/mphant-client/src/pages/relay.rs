//! From a browser to a program and back. Each request is a connection of its own to
//! the program, which ends with the answer: so each is looked at, and the next one of
//! the browser may be for another port.

use std::io;
use std::time::Duration;

use tokio::io::{AsyncWriteExt, copy, copy_bidirectional_with_sizes, split};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::PIECE;
use super::http::{First, Head, is_from_here, say};
use crate::tunnel::Tunnel;

/// How long an answer may still take to a browser that sends no more and is most
/// likely gone.
const LINGERS: Duration = Duration::from_secs(60);

/// Leads a connection that begins with `first` to a program. When it gives no answer
/// the browser is told so if the way `tells`, and else hears nothing, as at the machine.
pub(super) async fn relay(
    stream: &mut TcpStream,
    mut tunnel: Tunnel,
    first: First,
    tells: bool,
) -> io::Result<()> {
    match first {
        First::Request(request, _) if !is_from_here(&request) => {
            let sentence = "Only pages of this machine ask here.";
            say(stream, "403 Forbidden", sentence).await
        }
        First::Request(request, sent) => pass_on(stream, tunnel, request, sent, tells).await,
        First::Other(sent) => {
            tunnel.write_all(&sent).await?;
            copy_bidirectional_with_sizes(stream, &mut tunnel, PIECE, PIECE).await?;
            Ok(())
        }
    }
}

/// One request and its answer. `sent` came behind its head.
async fn pass_on(
    stream: &mut TcpStream,
    mut tunnel: Tunnel,
    mut request: Head,
    mut sent: Vec<u8>,
    tells: bool,
) -> io::Result<()> {
    if request.get("Upgrade").is_none() {
        request.set("Connection", "close");
    }
    sent.splice(..0, request.write());
    // Of one that does not take it the answer tells more.
    let _ = tunnel.write_all(&sent).await;
    let mut came = Vec::new();
    let (mut from_browser, mut to_browser) = stream.split();
    let (mut from_program, mut to_program) = split(tunnel);
    let asks = async {
        // The rest of what is sent. A program may answer before the end of it.
        let _ = copy(&mut from_browser, &mut to_program).await;
        let _ = to_program.shutdown().await;
    };
    let answers = async {
        loop {
            let hung_up = || io::Error::other("The program hung up without an answer.");
            let answer = Head::read(&mut from_program, &mut came).await;
            let mut answer = match answer.and_then(|answer| answer.ok_or_else(hung_up)) {
                Ok(answer) => answer,
                Err(e) if tells => {
                    return say(&mut to_browser, "502 Bad Gateway", &e.to_string()).await;
                }
                Err(e) => return Err(e),
            };
            let status = answer.status()?;
            let goes_on = status == 101;
            // Or the browser would send the next request the same way.
            if !goes_on && status >= 200 {
                answer.remove("Keep-Alive");
                answer.set("Connection", "close");
            }
            to_browser.write_all(&answer.write()).await?;
            if goes_on || status >= 200 {
                break;
            }
        }
        to_browser.write_all(&came).await?;
        copy(&mut from_program, &mut to_browser).await?;
        to_browser.shutdown().await
    };
    tokio::pin!(asks, answers);
    tokio::select! {
        answered = &mut answers => answered,
        () = &mut asks => timeout(LINGERS, answers).await?,
    }
}
