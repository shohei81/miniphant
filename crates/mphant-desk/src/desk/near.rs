//! Which machine a command is about. What is started goes to the machine of the
//! window, or waits for it: never to another one because that is there.

use super::{Content, Desk};
use crate::{Effect, SessionRef, View};

/// Where the user is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Near {
    pub machine: String,
    /// The session there whose folder counts.
    pub session: Option<SessionRef>,
}

impl Desk {
    /// The machine the user is on and, in a window that shows nothing, the one
    /// he was on last, whether it is connected or not. None when he was nowhere
    /// yet.
    pub(super) fn near(&self) -> Option<Near> {
        let session = self.session_near();
        let machine = self
            .meant
            .clone()
            .or_else(|| self.machine_here())
            .or_else(|| Some(session.as_ref()?.machine.clone()))?;
        self.machine(&machine)?;
        Some(Near {
            session: session.filter(|session| session.machine == machine),
            machine,
        })
    }

    /// That of the window with the keyboard, or of the row in a list.
    fn machine_here(&self) -> Option<String> {
        if let Some(session) = self.session_here() {
            return Some(session.machine);
        }
        if self.sidebar.focused {
            return None;
        }
        let pane = self.pane();
        if let Content::Text(View::Diagnosis { machine }) = &pane.content {
            return Some(machine.clone());
        }
        let mut starts = self.starts.iter();
        let start = starts.find(|start| Some(start.window) == pane.starting);
        let start = start.map(|start| start.machine.clone());
        start.or_else(|| Some(pane.was.as_ref()?.machine.clone()))
    }

    pub(super) fn is_ready(&self, machine: &str) -> bool {
        self.machine(machine)
            .is_some_and(|machine| machine.connected && machine.control)
    }

    /// Where something new starts: near the user, once that machine is there.
    /// Who was nowhere yet has it on this computer, or on the only machine
    /// there is.
    pub(super) fn start_near(&mut self, out: &mut Vec<Effect>) -> Option<Near> {
        if let Some(near) = self.near() {
            if self.is_ready(&near.machine) {
                return Some(near);
            }
            self.want(&near.machine);
            return None;
        }
        let ready: Vec<_> = self.start_machines().collect();
        let has_any = !ready.is_empty();
        let here = ready.iter().find(|machine| machine.here);
        let machine = here.or(ready.first().filter(|_| ready.len() == 1));
        if let Some(machine) = machine.map(|machine| machine.id.clone()) {
            return Some(Near {
                machine,
                session: None,
            });
        }
        if has_any {
            self.offer_session();
        } else {
            self.want_a_machine(out);
        }
        None
    }
}
