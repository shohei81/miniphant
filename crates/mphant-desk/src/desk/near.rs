//! Which machine a command is about. What is started goes to the machine of the
//! window, or waits for it: never to another one because that is there.

use super::{Content, Desk};
use crate::picker::{Choice, Go, Row};
use crate::{Effect, PickerRow, SessionRef, View, icon};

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
        if let Some(meant) = &self.meant {
            return self.machine(&meant.machine).map(|_| meant.clone());
        }
        let session = self.session_near();
        let machine = self
            .machine_here()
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

    /// Some machine can be used now, other than this one.
    pub(super) fn has_other(&self, machine: &str) -> bool {
        self.start_machines().any(|other| other.id != machine)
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

    /// In place of the folders of a machine that is away: that they come, and
    /// the other machines by name, each to choose.
    pub(super) fn away_rows(&self, machine: &str) -> Vec<Row> {
        let Some(machine) = self.machine(machine) else {
            return Vec::new();
        };
        let text = if machine.connected {
            self.tr("On {} this device only watches", "{}は表示のみです")
        } else {
            self.tr(
                "The folders on {} come here once it is connected",
                "{}に接続すると、フォルダがここに表示されます",
            )
        };
        let text = text.replace("{}", &machine.name);
        let mut rows = vec![Row {
            shown: PickerRow {
                text: text.clone(),
                quiet: true,
                ..PickerRow::default()
            },
            go: Go::No(text),
        }];
        let on = self.tr("Start on {} instead", "代わりに{}で始める");
        rows.extend(self.start_machines().map(|other| Row {
            shown: PickerRow {
                text: on.replace("{}", &other.name),
                icon: Some(icon::machine(other.here).into()),
                ..PickerRow::default()
            },
            go: Go::Choose(Choice::Machine(other.id.clone())),
        }));
        rows
    }

    /// The name of a machine, as soon as there is more than one.
    pub(super) fn machine_said(&self, machine: &str) -> Option<&str> {
        let machine = self.machine(machine).filter(|_| self.machines.len() > 1)?;
        Some(&machine.name)
    }

    /// What a session is called, with its machine.
    pub(super) fn with_machine(&self, session: &SessionRef, name: &str) -> String {
        match self.machine_said(&session.machine) {
            Some(machine) => self
                .tr("{} on {machine}", "{machine}の{}")
                .replace("{}", name)
                .replace("{machine}", machine),
            None => name.into(),
        }
    }

    /// The name of a machine that is not this computer.
    pub(super) fn machine_elsewhere(&self, machine: &str) -> Option<&str> {
        let is_here = self.machine(machine).is_some_and(|machine| machine.here);
        self.machine_said(machine).filter(|_| !is_here)
    }

    /// As [`with_machine`](Self::with_machine), where it is told only of another
    /// machine than this computer.
    pub(super) fn with_other_machine(&self, session: &SessionRef, name: &str) -> String {
        match self.machine_elsewhere(&session.machine) {
            Some(_) => self.with_machine(session, name),
            None => name.into(),
        }
    }
}
