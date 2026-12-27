//! Letting other devices in, and adding machines to this app.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::run::Where;
use super::{Desk, Over};
use crate::key::{Code, Key};
use crate::picker::{Candidate, Go, Kind, Picker, Row};
use crate::{
    Connect, ConnectAnswer, ConnectState, DeviceKind, Effect, InviteSheet, InviteState,
    InvitedMachine, InvitedState, JoinAnswer, JoinRequest, Machine, Nearby, PickerRow, RequestCard,
    Response, Sheet, SheetAction, SshHost, fuzzy, icon,
};

/// How long the user pauses before keys are meant for a machine that wants
/// in: letting one in by accident would give it everything.
pub(super) const PAUSE: Duration = Duration::from_millis(500);

/// A machine nearby does not say what kind of computer it is.
const NEARBY: &str = icon::device(DeviceKind::Computer);

/// The sheet with the code.
#[derive(Debug)]
pub(super) struct Invite {
    /// The number it was asked for under.
    ask: u32,
    /// Its id, and its name in case it goes.
    machine: String,
    name: String,
    control: bool,
    /// Of the invitation that is open.
    ticket: Option<u64>,
    /// Of the one a device has used.
    used: Option<u64>,
    /// Since when a device is on show and no `<CR>` came: the user is to see
    /// who came before anything is given.
    pub(super) quiet_since: Instant,
    ends: Option<Instant>,
    /// The ids of the other machines the device was to get, as `state` lists
    /// them after the first.
    others: Vec<String>,
    state: InviteState,
}

/// A machine on its way into this app.
#[derive(Debug)]
pub(super) struct Adding {
    ask: u32,
    candidate: Candidate,
    name: String,
    state: ConnectState,
    /// Of the two answers, when there are.
    chosen: u32,
    /// Since when `state` is on show and no `<CR>` came. The one that chose
    /// the machine, held or pressed twice, must not agree to what follows.
    pub(super) quiet_since: Instant,
    /// It goes on in a terminal; the picker is closed.
    in_terminal: bool,
}

impl Desk {
    // ── A code for another device ──────────────────────────────────────

    /// Answers [`Effect::Invite`]; `until` in seconds since the Unix epoch.
    pub fn invited(
        &mut self,
        ask: u32,
        machine: &str,
        ticket: u64,
        link: &str,
        until: u64,
    ) -> Response {
        let mut out = Vec::new();
        match &mut self.over {
            Some(Over::Invite(invite)) if invite.ask == ask => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH);
                let left = Duration::from_secs(until).saturating_sub(now.unwrap_or_default());
                invite.ticket = Some(ticket);
                invite.ends = Some(Instant::now() + left.min(Duration::from_secs(3600)));
                invite.state = InviteState::Waiting {
                    link: link.into(),
                    until,
                };
            }
            // The user has closed the sheet, or wants another one.
            _ => out.push(Effect::CloseInvite {
                machine: machine.into(),
                ticket,
            }),
        }
        self.respond(true, out)
    }

    /// The same when there is no invitation.
    pub fn invite_failed(&mut self, ask: u32, problem: &str) {
        if let Some(Over::Invite(invite)) = &mut self.over
            && invite.ask == ask
        {
            invite.state = InviteState::Failed {
                problem: problem.into(),
            };
        }
    }

    /// A device was added to a machine, with the invitation `ticket` when it
    /// was one.
    pub fn device_added(
        &mut self,
        machine: &str,
        name: &str,
        kind: DeviceKind,
        ticket: Option<u64>,
    ) -> Response {
        let asks = !self.others(machine).is_empty();
        let here = self.machine(machine).is_some_and(|machine| machine.here);
        match &mut self.over {
            // The second one with the same code is as new as the first: the
            // user sees who it is, and is asked again.
            Some(Over::Invite(invite))
                if invite.machine == machine
                    && ticket.is_some()
                    && (invite.ticket == ticket || invite.used == ticket) =>
            {
                invite.ticket = None;
                invite.used = ticket;
                invite.ends = None;
                invite.quiet_since = Instant::now();
                invite.others = Vec::new();
                invite.state = InviteState::Connected {
                    name: name.into(),
                    kind,
                    icon: icon::device(kind).into(),
                    machines: vec![InvitedMachine {
                        name: invite.name.clone(),
                        icon: icon::machine(here).into(),
                        here,
                        state: InvitedState::Added,
                    }],
                    asks,
                };
            }
            _ => {
                let text = self.tr("{} is connected", "{}を接続しました");
                self.say(&text.replace("{}", name), false);
            }
        }
        self.respond(true, Vec::new())
    }

    /// The device that came gets the other machines too.
    fn give(&self, invite: &mut Invite, out: &mut Vec<Effect>) {
        let (Some(ticket), InviteState::Connected { machines, asks, .. }) =
            (invite.used, &mut invite.state)
        else {
            return;
        };
        *asks = false;
        let mut coming = Vec::new();
        for other in self.others(&invite.machine) {
            let state = if other.connected {
                coming.push(other.id.clone());
                InvitedState::Coming
            } else {
                InvitedState::Missed
            };
            machines.push(InvitedMachine {
                name: other.name,
                icon: icon::machine(other.here).into(),
                here: other.here,
                state,
            });
            invite.others.push(other.id);
        }
        if !coming.is_empty() {
            out.push(Effect::Introduce {
                machine: invite.machine.clone(),
                ticket,
                control: invite.control,
                machines: coming,
            });
        }
    }

    /// Answers [`Effect::Introduce`] with the ids of the machines the device
    /// got.
    pub fn introduced(&mut self, machine: &str, ticket: u64, machines: &[String]) {
        if let Some(Over::Invite(invite)) = &mut self.over
            && invite.machine == machine
            && invite.used == Some(ticket)
            && let InviteState::Connected {
                machines: shown, ..
            } = &mut invite.state
        {
            for (other, id) in shown[1..].iter_mut().zip(&invite.others) {
                other.state = if machines.contains(id) {
                    InvitedState::Added
                } else {
                    InvitedState::Missed
                };
            }
        }
    }

    /// The other machines whose hubs this app may ask for an invitation, now
    /// or once they are reachable.
    fn others(&self, but: &str) -> Vec<Machine> {
        let can = |machine: &&Machine| machine.control && machine.id != but;
        self.machines.iter().filter(can).cloned().collect()
    }

    /// The machine a code leads to: this computer, else the one the user
    /// works on.
    fn invite_machine(&self) -> Option<&Machine> {
        let near = self.session_near().map(|session| session.machine);
        let can = |machine: &&Machine| machine.connected && machine.control;
        let find = |is: &dyn Fn(&Machine) -> bool| {
            self.machines.iter().filter(can).find(|machine| is(machine))
        };
        find(&|machine| machine.here)
            .or_else(|| find(&|machine| Some(&machine.id) == near.as_ref()))
            .or_else(|| find(&|_| true))
    }

    pub(super) fn wants_phone(&self) -> bool {
        self.invite_machine()
            .is_some_and(|machine| machine.has_phone == Some(false))
            && self
                .machines
                .iter()
                .all(|machine| machine.has_phone != Some(true))
    }

    pub(super) fn open_invite(&mut self, out: &mut Vec<Effect>) {
        let Some(machine) = self.invite_machine() else {
            let problem = self.tr(
                "No machine is connected that this device may add others to.",
                "ほかのデバイスを追加できるマシンに接続していません。",
            );
            return self.say(problem, true);
        };
        let mut invite = Box::new(Invite {
            ask: 0,
            machine: machine.id.clone(),
            name: machine.name.clone(),
            control: true,
            ticket: None,
            used: None,
            quiet_since: Instant::now(),
            ends: None,
            others: Vec::new(),
            state: InviteState::Preparing,
        });
        self.ask_invite(&mut invite, out);
        self.over = Some(Over::Invite(invite));
    }

    fn ask_invite(&mut self, invite: &mut Invite, out: &mut Vec<Effect>) {
        self.close_invite(invite, out);
        self.requested += 1;
        invite.ask = self.requested;
        invite.ticket = None;
        invite.used = None;
        invite.ends = None;
        invite.state = InviteState::Preparing;
        out.push(Effect::Invite {
            ask: invite.ask,
            machine: invite.machine.clone(),
            control: invite.control,
        });
    }

    /// Nobody used the code, and nobody shall any more.
    pub(super) fn close_invite(&self, invite: &Invite, out: &mut Vec<Effect>) {
        if let Some(ticket) = invite.ticket {
            out.push(Effect::CloseInvite {
                machine: invite.machine.clone(),
                ticket,
            });
        }
    }

    pub(super) fn invite_ends(&self) -> Option<Instant> {
        match &self.over {
            Some(Over::Invite(invite)) => invite.ends,
            _ => None,
        }
    }

    pub(super) fn invite_ended(&mut self) {
        if let Some(Over::Invite(invite)) = &mut self.over {
            invite.ticket = None;
            invite.ends = None;
            invite.state = InviteState::OutOfDate;
        }
    }

    /// False for a key of the app's own menu.
    pub(super) fn invite_key(
        &mut self,
        mut invite: Box<Invite>,
        key: Key,
        out: &mut Vec<Effect>,
    ) -> bool {
        let asks = matches!(invite.state, InviteState::Connected { asks: true, .. });
        let is_enter = key.code == Code::Enter;
        let was_quiet = invite.quiet_since.elapsed() >= PAUSE;
        if is_enter {
            invite.quiet_since = Instant::now();
        }
        let action = match key.code {
            Code::Esc if asks => Some(SheetAction::NotNow),
            Code::Esc => Some(SheetAction::Close),
            Code::Enter => match invite.state {
                InviteState::Connected { .. } if !was_quiet => None,
                InviteState::Connected { .. } if asks => Some(SheetAction::Give),
                InviteState::Connected { .. } => Some(SheetAction::Close),
                InviteState::OutOfDate | InviteState::Failed { .. } => Some(SheetAction::NewCode),
                _ => None,
            },
            Code::Char('c') if key.ctrl => Some(SheetAction::Close),
            _ => match key.text() {
                Some('q') => Some(SheetAction::Close),
                Some('n') if asks => Some(SheetAction::NotNow),
                Some('n') => Some(SheetAction::NewCode),
                Some('c' | 'y') => Some(SheetAction::CopyLink),
                Some('w') => Some(SheetAction::Control),
                Some('r') => Some(SheetAction::Reach),
                _ => None,
            },
        };
        self.over = Some(Over::Invite(invite));
        if key.cmd {
            return false;
        }
        if let Some(action) = action {
            self.sheet_button(action, out);
        }
        true
    }

    /// A button may come up right under the pointer.
    pub(super) fn sheet_click(&mut self, action: SheetAction, out: &mut Vec<Effect>) {
        if let Some(Over::End(_)) = &self.over {
            return self.answer_ending(action, out);
        }
        let was_seen = match &self.over {
            Some(Over::Invite(invite)) => invite.quiet_since.elapsed() >= PAUSE,
            _ => false,
        };
        if was_seen || action != SheetAction::Give {
            self.sheet_button(action, out);
        }
    }

    fn sheet_button(&mut self, action: SheetAction, out: &mut Vec<Effect>) {
        let mut invite = match self.over.take() {
            Some(Over::Invite(invite)) => invite,
            over => {
                self.over = over;
                return;
            }
        };
        match action {
            SheetAction::Close => return self.close_invite(&invite, out),
            SheetAction::Reach => {
                self.close_invite(&invite, out);
                return out.push(Effect::Settings);
            }
            SheetAction::NewCode => self.ask_invite(&mut invite, out),
            SheetAction::CopyLink => {
                if let InviteState::Waiting { link, .. } = &invite.state {
                    self.say(self.tr("Link copied", "リンクをコピーしました"), false);
                    out.push(Effect::Copy(link.clone()));
                }
            }
            SheetAction::Give => {
                if matches!(invite.state, InviteState::Connected { asks: true, .. }) {
                    self.give(&mut invite, out);
                }
            }
            SheetAction::NotNow => {
                if let InviteState::Connected { asks, .. } = &mut invite.state {
                    *asks = false;
                }
            }
            SheetAction::Control => {
                // This code has done its work.
                if !matches!(invite.state, InviteState::Connected { .. }) {
                    invite.control = !invite.control;
                    self.ask_invite(&mut invite, out);
                }
            }
            // Of another sheet.
            SheetAction::Keep | SheetAction::Remove => {}
        }
        self.over = Some(Over::Invite(invite));
    }

    pub(super) fn sheet_shown(&self) -> Option<Sheet> {
        let Some(Over::Invite(invite)) = &self.over else {
            return None;
        };
        let others = self.others(&invite.machine).into_iter();
        Some(Sheet::Invite(InviteSheet {
            machine: invite.name.clone(),
            state: invite.state.clone(),
            control: invite.control,
            others: others.map(|machine| machine.name).collect(),
        }))
    }

    // ── Adding a machine ───────────────────────────────────────────────

    /// The machines on this network that can be asked, without those this
    /// app has already.
    pub fn set_nearby(&mut self, nearby: Vec<Nearby>) {
        self.nearby = nearby;
        self.refresh_picker();
    }

    /// The hosts of the user's SSH configuration, likewise.
    pub fn set_ssh_hosts(&mut self, hosts: Vec<SshHost>) {
        self.ssh_hosts = hosts;
        self.refresh_picker();
    }

    /// How far adding a machine has got.
    pub fn connecting(&mut self, ask: u32, mut state: ConnectState) -> Response {
        let Some(adding) = self.adding.as_mut().filter(|adding| adding.ask == ask) else {
            return self.respond(true, Vec::new());
        };
        if let ConnectState::Digits {
            number, confirmed, ..
        } = &mut state
        {
            *number = grouped(number);
            *confirmed = matches!(
                &adding.state,
                ConnectState::Digits { number: before, confirmed: true, .. } if before == number
            );
        }
        if !adding.in_terminal {
            if adding.state != state {
                adding.state = state;
                adding.chosen = 0;
                adding.quiet_since = Instant::now();
            }
        } else if let ConnectState::Failed { problem } = state {
            self.adding = None;
            self.say(&problem, true);
        }
        self.respond(true, Vec::new())
    }

    /// The machine is there, and this app has it. With `both` it may control
    /// this computer too.
    pub fn machine_added(&mut self, ask: u32, name: &str, both: bool) {
        let Some(adding) = self.adding.take_if(|adding| adding.ask == ask) else {
            return;
        };
        let is_open =
            matches!(&self.over, Some(Over::Picker(p)) if matches!(p.kind, Kind::Machines));
        if is_open && !adding.in_terminal {
            self.over = None;
        }
        let text = if both {
            self.tr(
                "{} is added. It may also type in the sessions of this computer.",
                "{}を追加しました。{}からもこのパソコンのセッションを操作できます。",
            )
        } else {
            self.tr("{} is added", "{}を追加しました")
        };
        self.say(&text.replace("{}", name), false);
    }

    pub(super) fn machine_rows(&self, query: &str) -> Vec<Row> {
        let query = query.trim();
        let elsewhere = self.tr("Elsewhere", "そのほか");
        let row = |group: &str, text: &str, detail: &str, matched, icon: &str, to| Row {
            shown: PickerRow {
                group: group.into(),
                text: text.into(),
                detail: detail.into(),
                matched,
                icon: Some(icon.into()),
                ..PickerRow::default()
            },
            go: Go::Add(to),
        };
        if query.starts_with("mphant://") {
            let text = self.tr("Connect with this link", "このリンクで接続");
            let to = Candidate::Link(Some(query.into()));
            return vec![row(elsewhere, text, "", Vec::new(), "link", to)];
        }
        let mut rows = Vec::new();
        let group = self.tr("Nearby", "近くのマシン");
        for Nearby {
            peer,
            name,
            version,
        } in &self.nearby
        {
            if let Some(found) = fuzzy::find(query, name) {
                let to = Candidate::Nearby(peer.clone());
                let detail = format!("Miniphant {version}");
                rows.push(row(group, name, &detail, found.at, NEARBY, to));
            }
        }
        let group = self.tr("From ~/.ssh/config", "~/.ssh/config から");
        for SshHost { name, detail } in &self.ssh_hosts {
            if let Some(found) = fuzzy::find(query, name) {
                let to = Candidate::Ssh(name.clone());
                rows.push(row(group, name, detail, found.at, "server", to));
            }
        }
        // A host the configuration does not name: with a user or a domain, or
        // when nothing else is meant.
        let is_host = !query.is_empty()
            && !query.starts_with('-')
            && query.chars().all(|c| c.is_ascii_graphic() && c != '/')
            && self.ssh_hosts.iter().all(|host| host.name != query);
        let paste = self.tr("Paste a link", "リンクを貼り付け");
        let is_meant =
            query.contains(['@', '.']) || rows.is_empty() && fuzzy::find(query, paste).is_none();
        if is_host && is_meant {
            let detail = self.tr("Connect over SSH", "SSHで接続");
            let to = Candidate::Ssh(query.into());
            rows.push(row(elsewhere, query, detail, Vec::new(), "server", to));
        }
        if let Some(found) = fuzzy::find(query, paste) {
            let to = Candidate::Link(None);
            let detail = self.tr("mphd pair prints one", "mphd pair が表示します");
            rows.push(row(elsewhere, paste, detail, found.at, "link", to));
        }
        rows
    }

    /// Stands where the machines nearby will, until there is one.
    pub(super) fn looking(&self, picker: &Picker) -> Option<PickerRow> {
        let is_empty = self.nearby.is_empty() && picker.query.is_empty();
        (is_empty && matches!(picker.kind, Kind::Machines)).then(|| PickerRow {
            group: self.tr("Nearby", "近くのマシン").into(),
            text: self
                .tr(
                    "Looking for machines nearby…",
                    "近くのマシンを探しています…",
                )
                .into(),
            ..PickerRow::default()
        })
    }

    pub(super) fn add_machine(&mut self, candidate: Candidate, out: &mut Vec<Effect>) {
        self.drop_adding(out);
        self.requested += 1;
        let ask = self.requested;
        let name = match &candidate {
            Candidate::Nearby(peer) => {
                let machine = self.nearby.iter().find(|machine| machine.peer == *peer);
                machine.map_or_else(String::new, |machine| machine.name.clone())
            }
            Candidate::Ssh(host) => host.clone(),
            Candidate::Link(_) => self.tr("Link", "リンク").into(),
        };
        out.push(match candidate.clone() {
            Candidate::Nearby(peer) => Effect::Ask { ask, peer },
            Candidate::Ssh(host) => Effect::SshAdd { ask, host },
            Candidate::Link(link) => Effect::Paste { ask, link },
        });
        self.adding = Some(Adding {
            ask,
            candidate,
            name,
            state: ConnectState::Connecting,
            chosen: 0,
            quiet_since: Instant::now(),
            in_terminal: false,
        });
    }

    /// The machine the picker connects to instead of listing some.
    pub(super) fn connect_shown(&self, kind: &Kind) -> Option<Connect> {
        let adding = self.adding.as_ref()?;
        if !matches!(kind, Kind::Machines) || adding.in_terminal {
            return None;
        }
        Some(Connect {
            name: adding.name.clone(),
            icon: match adding.candidate {
                Candidate::Nearby(_) => NEARBY,
                Candidate::Ssh(_) => "server",
                Candidate::Link(_) => "link",
            }
            .into(),
            state: adding.state.clone(),
            chosen: adding.chosen,
        })
    }

    /// The picker goes away, or back to its list.
    pub(super) fn cancel_add(&mut self, out: &mut Vec<Effect>) {
        self.drop_adding(out);
        self.refresh_picker();
    }

    fn drop_adding(&mut self, out: &mut Vec<Effect>) {
        let Some(adding) = self.adding.take_if(|adding| !adding.in_terminal) else {
            return;
        };
        let goes_on = matches!(
            adding.state,
            ConnectState::Connecting
                | ConnectState::Digits { .. }
                | ConnectState::NetworkAsked
                | ConnectState::NetworkDenied
        );
        if goes_on {
            out.push(Effect::CancelAdd { ask: adding.ask });
        }
    }

    /// False for a key of the app's own menu.
    pub(super) fn connect_key(&mut self, key: Key, gives_up: bool, out: &mut Vec<Effect>) -> bool {
        if key.cmd {
            return false;
        }
        if gives_up {
            self.connect_button(ConnectAnswer::Stop, out);
            return true;
        }
        let Some(adding) = &mut self.adding else {
            return true;
        };
        let answers = matches!(
            adding.state,
            ConnectState::NeedsTerminal { .. } | ConnectState::NotInstalled { .. }
        );
        let is_digits = matches!(adding.state, ConnectState::Digits { .. });
        let both = is_digits && key.text() == Some('b');
        if key.is(Code::Enter) || both {
            let was_quiet = adding.quiet_since.elapsed() >= PAUSE;
            adding.quiet_since = Instant::now();
            if was_quiet {
                let answer = match adding.chosen {
                    _ if both => ConnectAnswer::GoBothWays,
                    0 => ConnectAnswer::Go,
                    _ => ConnectAnswer::Stop,
                };
                self.connect_button(answer, out);
            }
        } else if answers {
            match key.text() {
                Some('1') => self.connect_button(ConnectAnswer::Go, out),
                Some('2') => self.connect_button(ConnectAnswer::Stop, out),
                Some('j') => adding.chosen = 1,
                Some('k') => adding.chosen = 0,
                _ if key.is(Code::Down) || key == Key::ctrl('n') => adding.chosen = 1,
                _ if key.is(Code::Up) || key == Key::ctrl('p') => adding.chosen = 0,
                _ => {}
            }
        }
        true
    }

    /// A button may come up right under the pointer.
    pub(super) fn connect_click(&mut self, answer: ConnectAnswer, out: &mut Vec<Effect>) {
        let adding = self.adding.as_ref();
        let was_seen = adding.is_some_and(|adding| adding.quiet_since.elapsed() >= PAUSE);
        if was_seen || answer == ConnectAnswer::Stop {
            self.connect_button(answer, out);
        }
    }

    fn connect_button(&mut self, answer: ConnectAnswer, out: &mut Vec<Effect>) {
        let is_shown = match &self.over {
            Some(Over::Picker(picker)) => self.connect_shown(&picker.kind).is_some(),
            _ => false,
        };
        let Some(adding) = self.adding.as_mut().filter(|_| is_shown) else {
            return;
        };
        if answer == ConnectAnswer::Stop {
            return self.cancel_add(out);
        }
        match (&mut adding.state, &adding.candidate) {
            (
                ConnectState::Digits {
                    allowed: true,
                    both: wants_both,
                    confirmed,
                    ..
                },
                _,
            ) => {
                let both = answer == ConnectAnswer::GoBothWays;
                if !*confirmed && (*wants_both || !both) {
                    *confirmed = true;
                    let ask = adding.ask;
                    out.push(Effect::AcceptAsk { ask, both });
                }
            }
            (ConnectState::NetworkDenied, _) => out.push(Effect::NetworkSettings),
            (ConnectState::Failed { .. }, candidate) => {
                let candidate = candidate.clone();
                self.add_machine(candidate, out);
            }
            (ConnectState::NeedsTerminal { .. }, Candidate::Ssh(host)) => {
                let host = host.clone();
                self.add_in_terminal(host, false, out);
            }
            (ConnectState::NotInstalled { .. }, Candidate::Ssh(host)) => {
                let host = host.clone();
                self.add_in_terminal(host, true, out);
            }
            _ => {}
        }
    }

    fn add_in_terminal(&mut self, host: String, install: bool, out: &mut Vec<Effect>) {
        let here = self
            .machines
            .iter()
            .find(|machine| machine.here && machine.connected && machine.control)
            .map(|machine| machine.id.clone());
        let Some(machine) = here else {
            let text = self.tr(
                "This needs a terminal, and Miniphant is not running on this computer. Run ssh {} in a terminal once, then try again.",
                "ターミナルが必要ですが、このパソコンでMiniphantが動いていません。ターミナルで一度 ssh {} を実行してから、もう一度試してください。",
            );
            let problem = text.replace("{}", &host);
            if let Some(adding) = &mut self.adding {
                adding.state = ConnectState::Failed { problem };
            }
            return;
        };
        let place = if self.is_free() {
            Where::Here
        } else {
            Where::Below
        };
        self.over = None;
        let Some(window) = self.window_for(place) else {
            self.adding = None;
            return;
        };
        let window = self.occupy(window, None, None).window;
        if let Some(adding) = &mut self.adding {
            adding.in_terminal = true;
            out.push(Effect::RunInTerminal {
                ask: adding.ask,
                window,
                machine,
                host,
                install,
            });
        }
    }

    // ── Another machine wants in ───────────────────────────────────────

    /// The machine that wants in to `machine`, or none once it was answered
    /// elsewhere, gave up or waited too long.
    pub fn set_join_request(&mut self, machine: &str, request: Option<JoinRequest>) {
        let first = self.first_joining();
        let at = self.joining.iter().position(|(hub, _)| hub == machine);
        match (at, request) {
            (Some(at), Some(request)) => self.joining[at].1 = request,
            (None, Some(request)) => self.joining.push((machine.into(), request)),
            (Some(at), None) => drop(self.joining.remove(at)),
            (None, None) => {}
        }
        self.joining_changed(first);
    }

    fn first_joining(&self) -> Option<(String, JoinRequest)> {
        self.joining.first().cloned()
    }

    fn joining_changed(&mut self, before: Option<(String, JoinRequest)>) {
        if self.first_joining() != before {
            // It is to be seen before a key or a click can answer it.
            self.joining_armed = false;
            self.joining_since = Some(Instant::now());
            self.last_key = self.joining_since;
        }
    }

    /// A click on the card of the request `id` of `hub`.
    pub(super) fn click_joining(
        &mut self,
        hub: &str,
        id: u64,
        answer: JoinAnswer,
        out: &mut Vec<Effect>,
    ) {
        let first = self.joining.first();
        let is_meant = first.is_some_and(|(first, request)| first == hub && request.id == id);
        let since = self.joining_since;
        let was_seen = since.is_some_and(|since| since.elapsed() >= PAUSE);
        if is_meant && was_seen {
            self.answer_joining(answer, out);
        }
    }

    /// Without its hub a request cannot be answered.
    pub(super) fn drop_joining(&mut self) {
        let first = self.first_joining();
        let machines = &self.machines;
        self.joining.retain(|(hub, _)| {
            let mut machines = machines.iter();
            machines.any(|machine| machine.connected && machine.id == *hub)
        });
        self.joining_changed(first);
    }

    /// A key was pressed: after a pause it is meant for the card.
    pub(super) fn arm_joining(&mut self) {
        let last = self.last_key.max(self.typed_at);
        let paused = last.is_none_or(|at| at.elapsed() >= PAUSE);
        self.joining_armed = !self.joining.is_empty() && (self.joining_armed || paused);
        self.last_key = Some(Instant::now());
    }

    pub(super) fn takes_for_joining(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        if !self.joining_armed || key.cmd {
            return false;
        }
        let both = self.joining.first().is_some_and(|(_, first)| first.both);
        match key.text() {
            Some('1') => self.answer_joining(JoinAnswer::Allow, out),
            Some('2') if both => self.answer_joining(JoinAnswer::AllowBoth, out),
            Some('2') => self.answer_joining(JoinAnswer::Refuse, out),
            Some('3') if both => self.answer_joining(JoinAnswer::Refuse, out),
            Some('y') => self.answer_joining(JoinAnswer::Allow, out),
            Some('b') => self.answer_joining(JoinAnswer::AllowBoth, out),
            Some('n') => self.answer_joining(JoinAnswer::Refuse, out),
            _ => {}
        }
        true
    }

    fn answer_joining(&mut self, answer: JoinAnswer, out: &mut Vec<Effect>) {
        let offers = |request: &JoinRequest| answer != JoinAnswer::AllowBoth || request.both;
        if !self.joining.first().is_some_and(|(_, first)| offers(first)) {
            return;
        }
        let before = self.first_joining();
        let (machine, JoinRequest { id, .. }) = self.joining.remove(0);
        self.joining_changed(before);
        out.push(Effect::AnswerAsk {
            machine,
            id,
            answer,
        });
    }

    pub(super) fn joining_shown(&self) -> Option<RequestCard> {
        let (machine, request) = self.joining.first()?;
        let hub = machine.clone();
        let machine = self.machine(machine);
        Some(RequestCard {
            hub,
            id: request.id,
            name: request.name.clone(),
            kind: request.kind,
            icon: icon::device(request.kind).into(),
            number: grouped(&request.number),
            both: request.both,
            machine: machine.map_or_else(String::new, |machine| machine.name.clone()),
            more: self.joining.len() as u32 - 1,
        })
    }
}

/// `042 137`, as it is compared from one screen to the other.
fn grouped(number: &str) -> String {
    match number.split_at_checked(3) {
        Some((front, back)) if number.len() == 6 => format!("{front} {back}"),
        _ => number.into(),
    }
}
