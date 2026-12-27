//! A shell on a machine, for one without a hub: the user's login shell in a
//! terminal that `sshd` keeps for as long as the connection lasts.

use std::sync::Arc;
use std::thread;

use russh::client::Msg;
use russh::{Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Pty};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender, WeakUnboundedSender};
use tokio::sync::oneshot;
use tokio::task::yield_now;
use tokio::time::timeout;

use super::{ANSWER, Error, Machine, Open, Session, Step, unreachable};

/// Where a shell is shown. Called in order on a thread of the shell's own, so
/// a call may block, and only this shell waits: what the sink has not taken
/// holds the program up.
pub trait ShellSink: Send + Sync + 'static {
    /// Shows what the program printed, and returns what the terminal answers
    /// to what it asked in it: here nobody else does.
    fn output(&self, bytes: &[u8]) -> Vec<u8>;
    /// The shell ended, or `reason` says what cut it off. The last call. Unlike
    /// a hub's session, a shell does not outlive its connection.
    fn ended(&self, reason: Option<String>);
}

enum Ask {
    Type(Vec<u8>),
    Resize(u16, u16),
}

/// A shell shown and typed into. Dropping it ends the shell.
pub struct Shell {
    asks: UnboundedSender<Ask>,
    /// Heard as it is dropped, also while the machine takes nothing typed.
    _shown: oneshot::Sender<()>,
}

impl Shell {
    pub fn write(&self, bytes: Vec<u8>) {
        // Fails when the shell has ended, which its sink heard.
        let _ = self.asks.send(Ask::Type(bytes));
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.asks.send(Ask::Resize(cols, rows));
    }
}

/// A shell that runs and is not shown yet.
pub struct Opened {
    session: Arc<Session>,
    channel: Channel<Msg>,
}

impl Machine {
    /// Opens a shell of `cols` by `rows` characters, on the connection there
    /// is or a new one.
    pub async fn shell(
        &self,
        cols: u16,
        rows: u16,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<Opened, Error> {
        let (session, mut channel) = self.open(Open::Session, step).await?;
        let started = timeout(ANSWER, start(&mut channel, cols, rows))
            .await
            .unwrap_or_else(|_| Err(Error::Unreachable("it stopped answering".into())));
        if let Err(error) = started {
            // Others may keep the connection, and the shell may start late.
            let _ = channel.close().await;
            return Err(error);
        }
        Ok(Opened { session, channel })
    }
}

/// Has the machine start the user's shell in a terminal on `channel`.
async fn start(channel: &mut Channel<Msg>, cols: u16, rows: u16) -> Result<(), Error> {
    let asked = async {
        // Backspace takes a whole character away, not its last byte.
        let modes = [(Pty::IUTF8, 1)];
        channel
            .request_pty(
                true,
                "xterm-256color",
                cols.into(),
                rows.into(),
                0,
                0,
                &modes,
            )
            .await?;
        // As far as the machine takes them. Without a character set, the
        // shells of macOS take what is not ASCII apart.
        channel.set_env(false, "COLORTERM", "truecolor").await?;
        channel.set_env(false, "LC_CTYPE", "C.UTF-8").await?;
        channel.request_shell(true).await
    };
    asked.await.map_err(unreachable)?;
    // One answer for the terminal, one for the shell.
    for _ in 0..2 {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => break,
                Some(ChannelMsg::Failure) => {
                    return Err(Error::Failed(
                        "the machine opens no terminal for this login".into(),
                    ));
                }
                Some(_) => {}
                None => return Err(Error::Unreachable("the connection broke off".into())),
            }
        }
    }
    Ok(())
}

impl Opened {
    /// Shows the shell in `sink` from now on. Must be called inside a Tokio
    /// runtime.
    pub fn show(self, sink: impl ShellSink) -> Shell {
        let Self { session, channel } = self;
        let (asks, asked) = mpsc::unbounded_channel();
        let (shown, dropped) = oneshot::channel();
        let answers = asks.downgrade();
        let (output, input) = channel.split();
        let shows = async move {
            tokio::select! {
                // What was typed before the end is still sent if it can be.
                biased;
                () = types(asked, &input) => {}
                _ = dropped => {}
                reason = show(output, &sink, &answers) => sink.ended(reason),
            }
            // Ends the shell when it is only not shown any more.
            let _ = input.close().await;
            drop(session);
        };
        let runtime = Handle::current();
        thread::Builder::new()
            .name("mphant-terminal".into())
            .spawn(move || runtime.block_on(shows))
            .expect("a thread for the terminal starts");
        Shell {
            asks,
            _shown: shown,
        }
    }
}

/// Shows what comes until the shell ends; what cut it off, if that did.
async fn show(
    mut output: ChannelReadHalf,
    sink: &impl ShellSink,
    answers: &WeakUnboundedSender<Ask>,
) -> Option<String> {
    while let Some(message) = output.wait().await {
        match message {
            ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                let answer = sink.output(&data);
                if !answer.is_empty()
                    && let Some(answers) = answers.upgrade()
                {
                    let _ = answers.send(Ask::Type(answer));
                }
                // In a flood there is always more: typing has its turn first.
                yield_now().await;
            }
            ChannelMsg::Close => return None,
            _ => {}
        }
    }
    Some("the connection to the machine was lost".into())
}

/// Passes on what is typed until the [`Shell`] is dropped or the connection
/// is gone, which [`show`] hears as well.
async fn types(mut asked: UnboundedReceiver<Ask>, input: &ChannelWriteHalf<Msg>) {
    while let Some(ask) = asked.recv().await {
        let sent = match ask {
            Ask::Type(bytes) => input.data_bytes(bytes).await,
            Ask::Resize(cols, rows) => input.window_change(cols.into(), rows.into(), 0, 0).await,
        };
        if sent.is_err() {
            std::future::pending().await
        }
    }
}
