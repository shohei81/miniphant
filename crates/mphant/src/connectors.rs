//! `mph connectors`, `mph connector …` and `mph bot connectors …`.

use anyhow::{Context, Result, bail};
use mphant_client::Connection;
use mphant_protocol::{Command, Connector, ConnectorState, ServerMessage};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::usage::misuse;
use crate::{bots, call, connect};

async fn list(hub: &mut Connection) -> Result<Vec<Connector>> {
    match hub.call(Command::Connectors).await? {
        ServerMessage::Connectors { connectors, .. } => Ok(connectors),
        ServerMessage::Failed { message, .. } => bail!(message),
        _ => bail!("the hub answered with something else"),
    }
}

fn state(connector: &Connector) -> &'static str {
    match connector.state {
        ConnectorState::NotAdded => "not added",
        ConnectorState::NeedsSignIn => "needs sign-in",
        ConnectorState::Ready => "ready",
        ConnectorState::Failing => "failing",
        ConnectorState::Unknown => "unknown",
    }
}

/// `mph connectors`
pub async fn show() -> Result<()> {
    for c in list(&mut connect().await?).await? {
        let kind = if c.custom { "custom" } else { c.kind.as_str() };
        println!("{}\t{}\t{kind}\t{}", c.name, state(&c), c.title);
        if !c.description.is_empty() {
            println!("    {}", c.description);
        }
        if let Some(problem) = &c.problem {
            println!("    {problem}");
        }
        if c.state != ConnectorState::NotAdded {
            for s in c.secrets.iter().filter(|s| !s.set && !s.optional) {
                println!(
                    "    needs: {} (`mph connector key {} {}`)",
                    s.label, c.name, s.key
                );
            }
            if c.oauth && !c.signed_in {
                println!("    needs: sign-in (`mph connector sign-in {}`)", c.name);
            }
        }
    }
    Ok(())
}

fn find(connectors: Vec<Connector>, name: &str) -> Result<Connector> {
    connectors
        .into_iter()
        .find(|c| c.name == name)
        .with_context(|| format!("there is no connector `{name}`; see `mph connectors`"))
}

/// Asks for one secret without showing it, and stores it.
async fn key(hub: &mut Connection, connector: &Connector, key: &str) -> Result<()> {
    let secret = connector
        .secrets
        .iter()
        .find(|s| s.key == key)
        .with_context(|| format!("{} asks for no `{key}`", connector.title))?;
    println!("{}: {}", secret.label, secret.help);
    if let Some(link) = &secret.link {
        println!("  {link}");
    }
    let typed = rpassword::prompt_password(format!("{}: ", secret.label))?;
    let set = Command::SetConnectorSecret {
        connector: connector.name.clone(),
        key: key.to_owned(),
        secret: typed,
    };
    call(hub, set).await?;
    Ok(())
}

/// `mph connector add <name>`: adds it, then asks for what it needs and
/// signs in, and sees that it works.
pub async fn add(name: &str) -> Result<()> {
    let mut hub = connect().await?;
    call(
        &mut hub,
        Command::AddConnector {
            connector: name.to_owned(),
        },
    )
    .await?;
    let connector = find(list(&mut hub).await?, name)?;
    if let Some(requires) = &connector.requires {
        println!(
            "{} runs on the hub's machine and needs {requires} there.",
            connector.title
        );
    }
    for secret in connector.secrets.iter().filter(|s| !s.set && !s.optional) {
        key(&mut hub, &connector, &secret.key).await?;
    }
    if connector.oauth && !connector.signed_in {
        drop(hub);
        sign_in(name).await?;
        hub = connect().await?;
    }
    println!("Starting {}…", connector.title);
    call(
        &mut hub,
        Command::CheckConnector {
            connector: name.to_owned(),
        },
    )
    .await?;
    println!("{} is ready.", connector.title);
    Ok(())
}

/// `mph connector key <name> <key>`
pub async fn set_key(name: &str, which: &str) -> Result<()> {
    let mut hub = connect().await?;
    let connector = find(list(&mut hub).await?, name)?;
    key(&mut hub, &connector, which).await
}

/// `mph connector remove <name> [--forget]`
pub async fn remove(name: &str, options: &[&str]) -> Result<()> {
    let forget = match options {
        [] => false,
        ["--forget"] => true,
        _ => return Err(misuse("the only option is --forget")),
    };
    let remove = Command::RemoveConnector {
        connector: name.to_owned(),
        forget,
    };
    call(&mut connect().await?, remove).await?;
    Ok(())
}

/// `mph connector check <name>`
pub async fn check(name: &str) -> Result<()> {
    call(
        &mut connect().await?,
        Command::CheckConnector {
            connector: name.to_owned(),
        },
    )
    .await?;
    println!("It works.");
    Ok(())
}

/// Takes the browser's one request on `listener` and returns its target,
/// the address it was sent back to.
async fn catch(listener: TcpListener, port: u16, found: mpsc::Sender<String>) {
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let mut request = vec![0u8; 16 * 1024];
        let read = stream.read(&mut request).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&request[..read]).into_owned();
        let mut words = request.split_whitespace();
        let (Some("GET"), Some(target)) = (words.next(), words.next()) else {
            continue;
        };
        if !target.starts_with("/callback") {
            continue;
        }
        let page = "Handed over to Miniphant. You can close this window.";
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = found.send(format!("http://127.0.0.1:{port}{target}")).await;
        return;
    }
}

/// `mph connector sign-in <name>`
pub async fn sign_in(name: &str) -> Result<()> {
    let mut hub = connect().await?;
    let started = hub
        .call(Command::SignIn {
            connector: name.to_owned(),
        })
        .await?;
    let (url, code, redirect) = match started {
        ServerMessage::SignIn {
            url,
            code,
            redirect,
            ..
        } => (url, code, redirect),
        ServerMessage::Failed { message, .. } => bail!(message),
        _ => bail!("the hub answered with something else"),
    };
    println!("Open this page to sign in:\n\n  {url}\n");
    if let Some(code) = &code {
        println!("and type the code {code}.");
    }
    let (found, mut redirected) = mpsc::channel(4);
    if let Some(redirect) = &redirect {
        // The hub listens on that port on its machine. Where it can be
        // taken here, this is another machine, and the browser here comes
        // back to this program, which hands the address on.
        let port = redirect_port(redirect);
        if let Some(port) = port
            && let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await
        {
            tokio::spawn(catch(listener, port, found.clone()));
        } else {
            println!(
                "If the page you end on does not load, copy its whole address from the \
                 browser and paste it here."
            );
            let found = found.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(tokio::io::stdin()).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if line.contains("state=") {
                        let _ = found.send(line.trim().to_owned()).await;
                    }
                }
            });
        }
    }
    drop(found);
    let mut waiting = connect().await?;
    let wait = waiting.call(Command::AwaitSignIn {
        connector: name.to_owned(),
    });
    tokio::pin!(wait);
    loop {
        tokio::select! {
            ended = &mut wait => {
                match ended? {
                    ServerMessage::Done { .. } => {
                        println!("Signed in.");
                        return Ok(());
                    }
                    ServerMessage::Failed { message, .. } => bail!(message),
                    _ => bail!("the hub answered with something else"),
                }
            }
            Some(address) = redirected.recv() => {
                let finish = Command::FinishSignIn { connector: name.to_owned(), redirect: address };
                if let Err(e) = call(&mut hub, finish).await {
                    println!("{e:#}");
                }
            }
        }
    }
}

/// The port of `http://127.0.0.1:<port>/…`.
fn redirect_port(address: &str) -> Option<u16> {
    let rest = address.strip_prefix("http://127.0.0.1:")?;
    rest.split('/').next()?.parse().ok()
}

/// `mph bot connectors <bot> [names… | --all | --none]`
pub async fn for_bot(bot: &str, names: &[&str]) -> Result<()> {
    let mut hub = connect().await?;
    let chosen = match names {
        [] => {
            let found = bots(&mut hub).await?.into_iter().find(|b| b.name == bot);
            let found = found.with_context(|| format!("no bot named `{bot}`"))?;
            match found.connectors {
                None => println!("{bot} may use every connector and app."),
                Some(chosen) if chosen.is_empty() => println!("{bot} may use no connector or app."),
                Some(chosen) => println!("{}", chosen.join("\n")),
            }
            return Ok(());
        }
        ["--all"] => None,
        ["--none"] => Some(Vec::new()),
        names => Some(names.iter().map(|n| (*n).to_owned()).collect()),
    };
    let set = Command::SetBotConnectors {
        bot: bot.to_owned(),
        connectors: chosen,
    };
    call(&mut hub, set).await?;
    Ok(())
}
