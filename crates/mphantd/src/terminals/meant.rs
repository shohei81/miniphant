//! What is meant for an agent reaches that one or nobody: a shell would run
//! the words, and another agent would act on them. Who has the keyboard is asked
//! of the system each time the hub types, as an agent can end at any moment.

use std::time::Duration;

use anyhow::Result;
use mphant_protocol::{MeantFor, Why};
use mphant_term::Host;

use super::live::{Agent, Live, millis};
use super::{Terminal, agents};
use crate::refusal::{Refused, refuse};

/// How long after an agent began another conversation (`/clear`) what was
/// written in the one before is still for it.
const LATELY: Duration = Duration::from_secs(30);

/// Who gets what the hub types.
#[derive(Debug, Clone)]
pub(super) enum To {
    /// The agent that this names, with its run.
    Agent(MeantFor),
    Shell,
}

/// Bytes on their way to a program, and to which one, if not to any.
pub(super) struct Typed {
    pub bytes: Vec<u8>,
    pub to: Option<To>,
}

impl Agent {
    /// Its [`mphant_protocol::Session::run`].
    pub fn run(&self) -> String {
        format!("{}-{}", self.pid(), millis(self.started))
    }

    fn is(&self, meant: &MeantFor) -> bool {
        if self.name() != meant.agent {
            return false;
        }
        let same_run = meant.run.as_ref().is_none_or(|run| *run == self.run());
        match (&meant.conversation, self.conversation_id()) {
            (Some(meant), Some(now)) if meant == now => true,
            (Some(meant), Some(_)) => same_run && self.had(meant, LATELY),
            _ => same_run,
        }
    }
}

impl Live {
    /// The agent that has the keyboard at this moment.
    fn agent_here(&self) -> Option<&Agent> {
        let agent = self.agent.as_ref()?;
        let running = agents::running(agents::foreground(self.first)?)?;
        (running.pid == agent.pid() && agent.lives()).then_some(agent)
    }

    /// Who gets what is `meant` for an agent, or for whoever is there.
    pub fn addressed(&self, meant: Option<&MeantFor>) -> Result<To> {
        let Some(agent) = self.agent_here() else {
            if meant.is_none() && !self.had_agent() {
                return Ok(To::Shell);
            }
            return Err(self.gone().into());
        };
        if let Some(meant) = meant.filter(|meant| !agent.is(meant)) {
            let title = agent.known().title;
            if agent.name() == meant.agent {
                refuse!(
                    Why::NoSession,
                    "Look at what it does now, then send: {title} is in another conversation than the one this was meant for."
                );
            }
            refuse!(
                Why::NoSession,
                "Choose another session, or send this to {title}: the agent it was meant for has ended."
            );
        }
        Ok(To::Agent(MeantFor {
            agent: agent.name().to_owned(),
            run: Some(agent.run()),
            conversation: meant.and_then(|meant| meant.conversation.clone()),
        }))
    }

    /// Whether `to` still has the keyboard.
    pub fn reaches(&self, to: &To) -> Result<()> {
        match to {
            To::Agent(meant) => self.addressed(Some(meant)).map(drop),
            To::Shell => {
                let front = agents::foreground(self.first);
                if front.and_then(agents::running).is_some() {
                    refuse!(Why::Soon, "Send it again: an agent just started here.");
                }
                Ok(())
            }
        }
    }

    fn gone(&self) -> Refused {
        if self.has_stopped_agent() {
            let said = "Bring the agent back in its terminal first, with `fg`: it is stopped.";
            return Refused(Why::Screen, said.into());
        }
        let said = "Start the agent again first: it has ended, and the shell would run this.";
        Refused(Why::NoSession, said.into())
    }
}

/// Types into `terminal` for as long as `to` has the keyboard.
pub(super) struct Typist<'a> {
    pub host: &'a Host,
    pub terminal: &'a Terminal,
    pub to: To,
}

impl Typist<'_> {
    pub fn write(&self, bytes: Vec<u8>) -> Result<()> {
        let mut live = self.terminal.live();
        live.reaches(&self.to)?;
        live.types(&bytes);
        live.send(self.host, self.terminal.id, bytes, Some(&self.to));
        Ok(())
    }

    pub fn press(&self, name: &str, times: usize) -> Result<()> {
        self.write(self.terminal.key(name).repeat(times))
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::Session;

    use super::super::tests::{WAIT, listed, open, sessions_in, viewport, with_claude};
    use super::super::{Terminals, View};
    use super::*;
    use crate::refusal::why;

    fn meant(session: &Session) -> MeantFor {
        MeantFor::in_session(session).expect("an agent is there")
    }

    /// Runs `line` in the shell, and waits for the agent it starts.
    async fn starts(terminals: &Terminals, view: &mut View, line: &str) -> Session {
        view.write(line.as_bytes()).unwrap();
        listed(terminals, |session| session.agent.is_some()).await
    }

    /// Every way there is to type `text` for `agent` ends with `kind`.
    async fn refused(terminals: &Terminals, id: &str, text: &str, agent: &MeantFor, kind: &Why) {
        let to = Some(agent);
        let keys = ["enter".to_owned()];
        for told in [
            terminals.prompt(id, text, to).await,
            terminals.prompt(id, text, None).await,
            terminals.keys(id, &keys, to),
            terminals.set_model(id, Some("opus"), None, to).await,
        ] {
            assert_eq!(why(&told.unwrap_err()).as_ref(), Some(kind));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn words_for_an_agent_that_is_gone_are_typed_nowhere() {
        let (terminals, home) = sessions_in("meant", with_claude).await;
        let leaked = home.join("proj/leaked");
        // Else the shell writes there as it ends.
        let profile = format!("PATH={}/bin:$PATH\nunset HISTFILE\n", home.display());
        std::fs::write(home.join(".profile"), profile).unwrap();
        let id = open(&terminals, &home, viewport(80, 24)).await;
        // Nobody left this shell, so it takes a command.
        terminals.prompt(&id, "echo so >ran", None).await.unwrap();
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        let first = meant(&starts(&terminals, &mut view, "claude\n").await);
        terminals.prompt(&id, "hello", Some(&first)).await.unwrap();
        assert!(home.join("proj/ran").exists());

        // Stopped, it still is the one, and has not got the keyboard.
        view.write(b"\x1a").unwrap();
        listed(&terminals, |session| session.agent.is_none()).await;
        refused(&terminals, &id, "touch leaked", &first, &Why::Screen).await;
        let back = starts(&terminals, &mut view, "fg\n").await;
        assert_eq!(back.run, first.run);
        // The stand-in draws its field again when it is told something.
        view.write(b"\n").unwrap();
        terminals.prompt(&id, "again", Some(&first)).await.unwrap();

        view.write(b"quit\n").unwrap();
        listed(&terminals, |session| session.agent.is_none()).await;
        refused(&terminals, &id, "touch leaked", &first, &Why::NoSession).await;

        // Something that takes words has the keyboard.
        view.write(b"cat >leaked-too\n").unwrap();
        listed(&terminals, |session| {
            session.program.as_deref() == Some("cat")
        })
        .await;
        refused(&terminals, &id, "touch leaked", &first, &Why::NoSession).await;
        assert!(terminals.stop(&id, Some(&first)).is_err());
        view.write(b"\x04").unwrap();
        listed(&terminals, |session| session.program.is_none()).await;
        assert_eq!(
            std::fs::read_to_string(home.join("proj/leaked-too")).unwrap(),
            ""
        );

        // The same harness once more, which knows nothing of the first.
        let second = meant(&starts(&terminals, &mut view, "claude\n").await);
        assert_eq!(second.agent, first.agent);
        let told = terminals.prompt(&id, "touch leaked", Some(&first)).await;
        assert_eq!(why(&told.unwrap_err()), Some(Why::NoSession));
        view.write(b"quit\n").unwrap();
        listed(&terminals, |session| session.agent.is_none()).await;

        // And another one.
        std::fs::write(home.join("codex"), "cat >>leaked\n").unwrap();
        let other = starts(&terminals, &mut view, "sh ../codex\n").await;
        assert_eq!(other.agent.as_deref(), Some("codex"));
        for old in [&first, &second] {
            let told = terminals.prompt(&id, "touch leaked", Some(old)).await;
            assert_eq!(why(&told.unwrap_err()), Some(Why::NoSession));
        }
        let read = std::fs::read_to_string(&leaked).unwrap_or_default();
        assert_eq!(read, "");
        view.write(b"\x04").unwrap();
        listed(&terminals, |session| session.agent.is_none()).await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_conversation_says_for_whom_words_are_when_there_is_one() {
        let (terminals, home) = sessions_in("meant-in", with_claude).await;
        let new = mphant_protocol::NewSession {
            cwd: home.join("proj").to_string_lossy().into_owned(),
            harness: Some("claude".to_owned()),
            viewport: viewport(80, 24),
            text: Some("hello".to_owned()),
            ..Default::default()
        };
        let (id, unsent) = terminals.open(new).await.unwrap();
        assert_eq!(unsent, None);
        let now = meant(&listed(&terminals, |s| s.conversation.is_some()).await);
        // It ended meanwhile and was opened again.
        let reopened = MeantFor {
            run: Some("1-1".to_owned()),
            ..now.clone()
        };
        terminals
            .prompt(&id, "more", Some(&reopened))
            .await
            .unwrap();
        // The user went on with another one there.
        let other = MeantFor {
            conversation: Some("another".to_owned()),
            ..now.clone()
        };
        let told = terminals.prompt(&id, "more", Some(&other)).await;
        assert_eq!(why(&told.unwrap_err()), Some(Why::NoSession));
        // What was written just before it began another one is still for it.
        let terminal = terminals.terminal(&id).unwrap();
        terminal.live().hooked("after-clear".to_owned());
        terminals.prompt(&id, "at once", Some(&now)).await.unwrap();
        let seen = |live: &Live| {
            let agent = live.agent.as_ref().unwrap();
            !agent.had(now.conversation.as_ref().unwrap(), Duration::ZERO)
        };
        assert!(terminal.shows(WAIT, seen).await);
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }
}
