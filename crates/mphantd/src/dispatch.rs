//! What a device's commands do: whether it may send them, and the one
//! answer each gets. Those that change what a connection itself holds are
//! carried out where it is served ([`crate::serve`]).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use mphant_protocol::{
    Awake, AwakeNow, AwakeWhen, Command, MAX_CONVERSATIONS, MAX_MESSAGE_BYTES, MeantFor,
    ServerMessage, UsageSpent, Why,
};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::awake::Agents;
use crate::devices::Device;
use crate::refusal::{self, refuse};
use crate::worktree::Reader;
use crate::{Hub, awake, files, transcript, usage, worktree};

const MAX_READ_LINES: u32 = 2000;
/// How long an answer waits for what is paid by use.
const COUNTING: Duration = Duration::from_secs(3);
/// How long it waits for the hub to follow what the agents do.
const SETTLES: Duration = Duration::from_secs(1);

/// Whether the device may send the command at all. A device paired
/// read-only looks at what sessions show; it changes nothing, types
/// nothing, and does not look beyond the folders they work in.
pub(crate) fn permit(device: &Device, command: &Command) -> Result<()> {
    let looks = match command {
        Command::Seen { .. }
        | Command::Question { .. }
        | Command::Read { .. }
        // Without control only what is remembered.
        | Command::AgentCommands { .. }
        | Command::Attach { .. }
        | Command::Detach { .. }
        | Command::SessionChat { .. }
        | Command::LeaveSessionChat { .. }
        | Command::StepDetail { .. }
        | Command::Subagents { .. }
        | Command::Files { .. }
        | Command::ReadFile { .. }
        | Command::FindFiles { .. }
        | Command::FindText { .. }
        // An absolute path is refused where the file is read.
        | Command::Download { .. }
        | Command::Diff { .. }
        | Command::Usage { .. }
        | Command::OwnHub { .. }
        | Command::SeenNotice { .. } => true,
        Command::StartOptions
        | Command::Folders { .. }
        | Command::FindFolders { .. }
        | Command::NewSession(_)
        | Command::Conversations { .. }
        | Command::FindConversations { .. }
        | Command::SetUpAgent { .. }
        | Command::CloseSession { .. }
        | Command::RenameSession { .. }
        | Command::PinSession { .. }
        | Command::SetModel { .. }
        | Command::WriteConversation { .. }
        | Command::Prompt { .. }
        | Command::Stop { .. }
        | Command::Keys { .. }
        | Command::Answer { .. }
        | Command::Resize { .. }
        | Command::Connect { .. }
        | Command::Pages { .. }
        | Command::Upload { .. }
        | Command::Notify { .. }
        | Command::Invite { .. }
        | Command::CloseInvite { .. }
        | Command::Devices
        | Command::Diagnostics
        | Command::Awake { .. }
        | Command::RenameDevice { .. }
        | Command::RevokeDevice { .. }
        | Command::Introduce { .. }
        | Command::Trust { .. }
        | Command::Book { .. }
        | Command::Distrust
        | Command::Visible { .. }
        | Command::AnswerAsk { .. } => false,
    };
    if !device.control && !looks {
        refuse!(Why::WatchOnly, "this device is paired read-only");
    }
    Ok(())
}

pub(crate) fn failed(id: u64, error: &anyhow::Error) -> ServerMessage {
    ServerMessage::Failed {
        id,
        message: format!("{error:#}"),
        why: refusal::why(error),
    }
}

/// An answer as it goes over the connection.
pub(crate) fn serialize(reply: &ServerMessage) -> String {
    let json = serde_json::to_string(reply).expect("replies serialize");
    match reply.reply_id() {
        // The client would close the connection over it.
        Some(id) if json.len() > MAX_MESSAGE_BYTES => serialize(&ServerMessage::Failed {
            id,
            message: "the answer is too large to send".to_owned(),
            why: Some(Why::TooLarge),
        }),
        _ => json,
    }
}

impl Hub {
    /// Carries out a command the device may send, and answers it.
    pub(crate) async fn reply(
        self: &Arc<Self>,
        reader: Reader,
        id: u64,
        command: Command,
        meant: Option<MeantFor>,
    ) -> ServerMessage {
        self.execute(reader, id, command, meant.as_ref())
            .await
            .unwrap_or_else(|e| failed(id, &e))
    }

    async fn execute(
        self: &Arc<Self>,
        reader: Reader,
        id: u64,
        command: Command,
        meant: Option<&MeantFor>,
    ) -> Result<ServerMessage> {
        let terminals = &self.terminals;
        let mut notice = None;
        match command {
            Command::StartOptions => {
                let (home, harnesses, folders, more) = terminals.start_options().await?;
                return Ok(ServerMessage::StartOptions {
                    id,
                    home,
                    harnesses,
                    folders,
                    more,
                });
            }
            Command::Folders { path } => {
                let finder = terminals.finder();
                let listed = spawn_blocking(move || {
                    let listed = files::folders(&path, |inner| finder.is_closed(inner))?;
                    finder.listed(&listed.0);
                    anyhow::Ok(listed)
                });
                let (path, folders, truncated) = listed.await??;
                return Ok(ServerMessage::Folders {
                    id,
                    path: path.display().to_string(),
                    folders,
                    truncated,
                });
            }
            Command::NewSession(new) => {
                let (session, unsent) = terminals.open(new).await?;
                return Ok(ServerMessage::SessionOpened {
                    id,
                    session,
                    unsent_why: unsent.as_ref().map(|refused| refused.0.clone()),
                    unsent: unsent.map(|refused| refused.1),
                });
            }
            Command::SetUpAgent {
                harness,
                step,
                viewport,
            } => {
                let session = terminals.set_up(&harness, step, viewport).await?;
                return Ok(ServerMessage::SessionOpened {
                    id,
                    session,
                    unsent: None,
                    unsent_why: None,
                });
            }
            Command::Conversations { limit } => {
                let limit = limit.min(MAX_CONVERSATIONS) as usize;
                let conversations = terminals.kept_conversations(limit).await?;
                return Ok(ServerMessage::Conversations { id, conversations });
            }
            Command::WriteConversation { session } => {
                let path = self.write_conversation(&session).await?;
                return Ok(ServerMessage::Uploaded { id, path });
            }
            Command::SetModel {
                session,
                model,
                effort,
            } => {
                let (model, effort) = (model.as_deref(), effort.as_deref());
                terminals.set_model(&session, model, effort, meant).await?;
            }
            Command::CloseSession {
                session,
                remove_worktree: true,
            } => terminals.close_with_tree(&session).await?,
            Command::CloseSession { session, .. } => terminals.close(&session).await?,
            Command::RenameSession { session, name } => terminals.rename(&session, name)?,
            Command::PinSession { session, on } => terminals.pin(&session, on)?,
            Command::Seen { session } => self.seen(&session)?,
            Command::Prompt { session, text, .. } => {
                terminals.prompt(&session, &text, meant).await?;
            }
            Command::Stop { session } => terminals.stop(&session, meant)?,
            Command::Keys { session, keys } => terminals.keys(&session, &keys, meant)?,
            Command::Answer {
                session,
                seen,
                keys,
                text,
            } => {
                let answered = terminals.answer(&session, &seen, &keys, text.as_deref(), meant);
                if let Err(question) = answered.await? {
                    return Ok(ServerMessage::Question {
                        id,
                        session,
                        question,
                    });
                }
            }
            Command::Read { session, lines } => {
                let text = terminals.read(&session, lines.min(MAX_READ_LINES) as usize)?;
                return Ok(ServerMessage::Text { id, text });
            }
            Command::StepDetail { session, seq } => {
                let transcript::Detail { input, output, cut } =
                    self.step_detail(&session, seq).await?;
                return Ok(ServerMessage::StepDetail {
                    id,
                    session,
                    seq,
                    input,
                    output,
                    cut,
                });
            }
            Command::Subagents { session } => {
                let subagents = terminals.subagents(&session).await?;
                return Ok(ServerMessage::Subagents {
                    id,
                    session,
                    subagents,
                });
            }
            Command::Files { session, path } => {
                let cwd = terminals.cwd(&session)?;
                return spawn_blocking(move || {
                    let (entries, truncated) = worktree::list(&reader, &cwd, &path)?;
                    Ok(ServerMessage::Files {
                        id,
                        path,
                        entries,
                        truncated,
                    })
                })
                .await?;
            }
            Command::ReadFile { session, path } => {
                let cwd = terminals.cwd(&session)?;
                return spawn_blocking(move || {
                    let (size, body) = worktree::read(&reader, &cwd, &path)?;
                    Ok(ServerMessage::FileText {
                        id,
                        path,
                        size,
                        body,
                    })
                })
                .await?;
            }
            Command::Diff { session, turn } => {
                reader.root(&terminals.cwd(&session)?)?;
                let (files, turns) = terminals.diff(&session, turn).await?;
                return Ok(ServerMessage::Diff { id, files, turns });
            }
            Command::Usage { zone } => {
                let roots = self.config.transcripts.clone();
                let now = jiff::Timestamp::now().as_second().try_into().unwrap_or(0);
                let readings = spawn_blocking(move || usage::read(&roots, now));
                let (readings, spent) = tokio::join!(readings, self.spent(now, zone));
                let mut readings = readings?;
                if !reader.control() {
                    usage::leave_out_names(&mut readings);
                }
                return Ok(ServerMessage::Usage {
                    id,
                    engines: usage::engines(&readings),
                    readings,
                    spent: spent?,
                });
            }
            Command::Pages { session, known } => {
                let pages = self.pages(session, known).await?;
                return Ok(ServerMessage::Pages { id, pages });
            }
            Command::Diagnostics => {
                let report = Box::new(self.diagnostics().await?);
                return Ok(ServerMessage::Diagnostics { id, report });
            }
            Command::Awake { when } => {
                let awake = self.stay_awake(when).await?;
                return Ok(ServerMessage::Awake { id, awake });
            }
            Command::Notify {
                title,
                body,
                session,
            } => notice = Some(self.notify(&title, body, session)?),
            Command::SeenNotice { notice } => self.seen_notice(notice),
            Command::AgentCommands { .. }
            | Command::Attach { .. }
            | Command::Resize { .. }
            | Command::Detach { .. }
            | Command::Connect { .. }
            | Command::SessionChat { .. }
            | Command::LeaveSessionChat { .. }
            | Command::FindFiles { .. }
            | Command::FindText { .. }
            | Command::FindConversations { .. }
            | Command::FindFolders { .. }
            | Command::Download { .. }
            | Command::Upload { .. }
            | Command::Invite { .. }
            | Command::CloseInvite { .. }
            | Command::Devices
            | Command::RenameDevice { .. }
            | Command::RevokeDevice { .. }
            | Command::OwnHub { .. }
            | Command::Introduce { .. }
            | Command::Trust { .. }
            | Command::Book { .. }
            | Command::Distrust
            | Command::Question { .. }
            | Command::Visible { .. }
            | Command::AnswerAsk { .. } => unreachable!("carried out by the connection"),
        }
        Ok(ServerMessage::Done { id, notice })
    }

    /// Follows the user's choice, if there is one, and says what comes of it.
    async fn stay_awake(&self, when: Option<AwakeWhen>) -> Result<Awake> {
        let mut now = self.awake.subscribe();
        if let Some(when) = when {
            awake::choose(&self.config.home, when)?;
            self.refresh_awake()?;
        }
        // An agent may have gone to work this moment, and starting a program for
        // it takes another.
        let sessions = self.terminals.sessions();
        let follows = now.wait_for(|now| {
            now.awake.when == *self.awake_when.borrow()
                && now.agents == Agents::of(&sessions.borrow())
        });
        match timeout(SETTLES, follows).await {
            Ok(Ok(settled)) => Ok(settled.awake),
            _ => Ok(Awake {
                when: *self.awake_when.borrow(),
                now: AwakeNow::Unknown,
            }),
        }
    }

    /// What the harnesses used by key. The first time a month of conversations
    /// may have to be read for it: that goes on when the answer does not wait
    /// for it any longer, and a later one has it.
    async fn spent(&self, now: u64, zone: Option<String>) -> Result<Vec<UsageSpent>> {
        let roots = self.config.transcripts.clone();
        let read = async {
            let mut spending = self.spending.clone().lock_owned().await;
            spawn_blocking(move || spending.read(&roots, now, zone.as_deref())).await
        };
        match timeout(COUNTING, read).await {
            Ok(spent) => Ok(spent?),
            Err(_) => Ok(Vec::new()),
        }
    }
}
