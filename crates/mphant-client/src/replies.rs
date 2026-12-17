//! Commands whose answer the client reads for the caller. Each returns the
//! connection's error outside and the hub's refusal, in its words, inside.

use mphant_protocol::{
    Command, DiffTurn, FileBody, FileDiff, FileEntry, Question, ServerMessage, SkillInfo,
};

use crate::{Client, Error, Result};

/// A session [`Client::open_session`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub session: String,
    /// Why the first message was not sent, when it was not.
    pub unsent: Option<String>,
}

/// What became of [`Client::answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The keys were pressed.
    Pressed,
    /// Nothing was pressed; the session asks this now, or nothing.
    Changed(Option<Question>),
}

/// One folder of a session's working folder, from [`Client::files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Relative to the working folder; empty for the folder itself.
    pub path: String,
    pub entries: Vec<FileEntry>,
    /// It held more than these.
    pub truncated: bool,
}

/// A file of a session's working folder, from [`Client::read_file`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    pub path: String,
    /// In bytes.
    pub size: u64,
    pub body: FileBody,
}

/// The changes [`Client::diff`] was asked for, and the turns there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<FileDiff>,
    /// Oldest first.
    pub turns: Vec<DiffTurn>,
}

type Reply<T> = Result<std::result::Result<T, String>>;

impl Client {
    /// Shows a notice on every device connected to the hub, this one
    /// included, which hears it through [`crate::Observer::notice`].
    /// Answers with the notice's [`crate::Notice::id`], which tells it from
    /// another device's notice with the same words; none from a hub too old
    /// to name it.
    pub async fn notify(&self, title: String, body: String) -> Reply<Option<u64>> {
        notice_shown(self.call(Command::Notify { title, body }).await?)
    }

    /// Opens a session in herdr in `cwd`, running `harness` or a plain
    /// shell, and sends `text` to its harness as the first message.
    pub async fn open_session(
        &self,
        cwd: String,
        harness: Option<String>,
        text: Option<String>,
    ) -> Reply<Opened> {
        opened(
            self.call(Command::NewSession { cwd, harness, text })
                .await?,
        )
    }

    /// What a blocked session asks, read from its terminal now; `None`
    /// when it waits for nothing.
    pub async fn question(&self, session: String) -> Reply<Option<Question>> {
        asked(self.call(Command::Question { session }).await?)
    }

    /// Presses `keys` in the session's terminal if it still asks the
    /// question `seen` ([`Question::seen`]).
    pub async fn answer(
        &self,
        session: String,
        seen: String,
        keys: Vec<String>,
    ) -> Reply<Answered> {
        answered(
            self.call(Command::Answer {
                session,
                seen,
                keys,
            })
            .await?,
        )
    }

    /// One folder of the session's working folder, `path` relative to it.
    pub async fn files(&self, session: String, path: String) -> Reply<Folder> {
        folder(self.call(Command::Files { session, path }).await?)
    }

    /// A file of the session's working folder, `path` as in
    /// [`files`](Self::files).
    pub async fn read_file(&self, session: String, path: String) -> Reply<FileText> {
        file_text(self.call(Command::ReadFile { session, path }).await?)
    }

    /// What changed in the session's working folder: the working tree
    /// against `HEAD` without `turn`, or during that turn.
    pub async fn diff(&self, session: String, turn: Option<u32>) -> Reply<Changes> {
        changes(self.call(Command::Diff { session, turn }).await?)
    }

    /// The skills on the hub.
    pub async fn skills(&self) -> Reply<Vec<SkillInfo>> {
        skills(self.call(Command::Skills).await?)
    }
}

/// The hub's answer to `command`: what `take` finds in it, the hub's
/// refusal, or a protocol error for an answer of another kind.
fn read<T>(
    answer: ServerMessage,
    command: &str,
    take: impl FnOnce(ServerMessage) -> std::result::Result<T, ServerMessage>,
) -> Reply<T> {
    match take(answer) {
        Ok(value) => Ok(Ok(value)),
        Err(ServerMessage::Failed { message, .. }) => Ok(Err(message)),
        Err(other) => Err(Error::Protocol(format!(
            "{command} answered with {other:?}"
        ))),
    }
}

fn notice_shown(answer: ServerMessage) -> Reply<Option<u64>> {
    read(answer, "a notice", |answer| match answer {
        ServerMessage::Done { notice, .. } => Ok(notice),
        other => Err(other),
    })
}

fn opened(answer: ServerMessage) -> Reply<Opened> {
    read(answer, "a new session", |answer| match answer {
        ServerMessage::SessionOpened {
            session, unsent, ..
        } => Ok(Opened { session, unsent }),
        other => Err(other),
    })
}

fn asked(answer: ServerMessage) -> Reply<Option<Question>> {
    read(answer, "a question", |answer| match answer {
        ServerMessage::Question { question, .. } => Ok(question),
        other => Err(other),
    })
}

fn answered(answer: ServerMessage) -> Reply<Answered> {
    read(answer, "an answer", |answer| match answer {
        ServerMessage::Done { .. } => Ok(Answered::Pressed),
        ServerMessage::Question { question, .. } => Ok(Answered::Changed(question)),
        other => Err(other),
    })
}

fn folder(answer: ServerMessage) -> Reply<Folder> {
    read(answer, "a folder", |answer| match answer {
        ServerMessage::Files {
            path,
            entries,
            truncated,
            ..
        } => Ok(Folder {
            path,
            entries,
            truncated,
        }),
        other => Err(other),
    })
}

fn file_text(answer: ServerMessage) -> Reply<FileText> {
    read(answer, "a file", |answer| match answer {
        ServerMessage::FileText {
            path, size, body, ..
        } => Ok(FileText { path, size, body }),
        other => Err(other),
    })
}

fn changes(answer: ServerMessage) -> Reply<Changes> {
    read(answer, "a diff", |answer| match answer {
        ServerMessage::Diff { files, turns, .. } => Ok(Changes { files, turns }),
        other => Err(other),
    })
}

fn skills(answer: ServerMessage) -> Reply<Vec<SkillInfo>> {
    read(answer, "the skills", |answer| match answer {
        ServerMessage::Skills { skills, .. } => Ok(skills),
        other => Err(other),
    })
}

#[cfg(test)]
mod tests {
    use mphant_protocol::{Choice, FileKind};

    use super::*;

    fn done() -> ServerMessage {
        ServerMessage::Done {
            id: 3,
            notice: None,
        }
    }

    fn refusal() -> ServerMessage {
        ServerMessage::Failed {
            id: 3,
            message: "no".into(),
            refusal: None,
        }
    }

    fn text() -> ServerMessage {
        ServerMessage::Text {
            id: 3,
            text: "x".into(),
        }
    }

    fn question() -> Question {
        Question {
            text: "Run it?".into(),
            choices: vec![Choice {
                key: "1".into(),
                label: "Yes".into(),
            }],
            seen: "s".into(),
        }
    }

    /// Every reading passes the hub's refusal on in its words and takes an
    /// answer of another kind for a protocol error.
    fn refuses_and_rejects<T: std::fmt::Debug + PartialEq>(read: fn(ServerMessage) -> Reply<T>) {
        assert_eq!(read(refusal()).unwrap(), Err("no".to_owned()));
        assert!(matches!(read(text()), Err(Error::Protocol(_))));
    }

    #[test]
    fn notify_answers_with_the_notice_it_showed() {
        let done = |notice| ServerMessage::Done { id: 3, notice };
        assert_eq!(notice_shown(done(Some(17))).unwrap(), Ok(Some(17)));
        // An older hub does not name it.
        assert_eq!(notice_shown(done(None)).unwrap(), Ok(None));
        refuses_and_rejects(notice_shown);
    }

    #[test]
    fn open_session_answers_with_the_session_and_what_was_not_sent() {
        let answer = ServerMessage::SessionOpened {
            id: 3,
            session: "w1:p2".into(),
            unsent: Some("it asks first".into()),
        };
        assert_eq!(
            opened(answer).unwrap(),
            Ok(Opened {
                session: "w1:p2".into(),
                unsent: Some("it asks first".into()),
            })
        );
        refuses_and_rejects(opened);
    }

    #[test]
    fn question_answers_with_what_the_session_asks() {
        let asks = |question| ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question,
        };
        assert_eq!(asked(asks(Some(question()))).unwrap(), Ok(Some(question())));
        assert_eq!(asked(asks(None)).unwrap(), Ok(None));
        // Done answers a command that pressed keys, not a question.
        assert!(matches!(asked(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(asked);
    }

    #[test]
    fn answer_tells_pressed_from_a_changed_question() {
        assert_eq!(answered(done()).unwrap(), Ok(Answered::Pressed));
        let now = ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question: Some(question()),
        };
        assert_eq!(
            answered(now).unwrap(),
            Ok(Answered::Changed(Some(question())))
        );
        let gone = ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question: None,
        };
        assert_eq!(answered(gone).unwrap(), Ok(Answered::Changed(None)));
        refuses_and_rejects(answered);
    }

    #[test]
    fn files_answer_with_the_folder() {
        let entry = FileEntry {
            name: "src".into(),
            kind: FileKind::Folder,
            size: None,
        };
        let answer = ServerMessage::Files {
            id: 3,
            path: "crates".into(),
            entries: vec![entry.clone()],
            truncated: true,
        };
        assert_eq!(
            folder(answer).unwrap(),
            Ok(Folder {
                path: "crates".into(),
                entries: vec![entry],
                truncated: true,
            })
        );
        refuses_and_rejects(folder);
    }

    #[test]
    fn read_file_answers_with_the_file() {
        let answer = ServerMessage::FileText {
            id: 3,
            path: "a.txt".into(),
            size: 2,
            body: FileBody::Text { text: "hi".into() },
        };
        assert_eq!(
            file_text(answer).unwrap(),
            Ok(FileText {
                path: "a.txt".into(),
                size: 2,
                body: FileBody::Text { text: "hi".into() },
            })
        );
        refuses_and_rejects(file_text);
    }

    #[test]
    fn diff_answers_with_the_changes_and_turns() {
        let turn = DiffTurn {
            number: 1,
            started_at: 1_700_000_000,
            files: Some(2),
        };
        let answer = ServerMessage::Diff {
            id: 3,
            files: vec![],
            turns: vec![turn.clone()],
        };
        assert_eq!(
            changes(answer).unwrap(),
            Ok(Changes {
                files: vec![],
                turns: vec![turn],
            })
        );
        refuses_and_rejects(changes);
    }

    #[test]
    fn skills_answer_with_the_hubs_skills() {
        let skill = SkillInfo {
            name: "inbox".into(),
            description: "Triage the inbox.".into(),
        };
        let answer = ServerMessage::Skills {
            id: 3,
            skills: vec![skill.clone()],
        };
        assert_eq!(skills(answer).unwrap(), Ok(vec![skill]));
        refuses_and_rejects(skills);
    }
}
