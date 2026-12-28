//! Letting other devices in, and adding machines to this app.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::compose::half_a_page;
use super::run::Where;
use super::{Desk, Over};
use crate::clock::Instant;
use crate::key::{Code, Key};
use crate::keymap::Scope;
use crate::picker::{Candidate, Go, Kind, Picker, Row};
use crate::{
    Accept, Connect, ConnectAnswer, ConnectState, DeviceKind, Effect, InviteQuestion, InviteSheet,
    InviteState, InvitedMachine, InvitedState, JoinAnswer, JoinRequest, Machine, Nearby, Newcomer,
    PickerRow, RequestCard, Response, Sheet, SheetAction, SshHost, fuzzy, icon,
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
    /// What the user is asked about that device.
    asks: Option<Asks>,
    /// Since when a device is on show and no `<CR>` came: the user is to see
    /// who came before anything is given.
    pub(super) quiet_since: Instant,
    ends: Option<Instant>,
    /// The ids of the other machines the device was to get, as `state` lists
    /// them after the first.
    others: Vec<String>,
    state: InviteState,
    /// The app's page has the place of the code.
    app: bool,
    /// The guide in the settings asked for it, and is there again after it.
    for_guide: bool,
}

#[derive(Debug, Clone)]
enum Asks {
    /// Whether it is the user's: then it gets these machines, now and later.
    Own(Vec<String>),
    /// Whether it gets the other machines there are now. It is of an earlier
    /// version, or only watches.
    Others,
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
    /// was one. `newcomer` is what it proved of itself when it may be the
    /// user's; `known` says that it is one of theirs already, which gets what
    /// it lacks by itself.
    pub fn device_added(
        &mut self,
        machine: &str,
        name: &str,
        kind: DeviceKind,
        ticket: Option<u64>,
        newcomer: Option<Newcomer>,
        known: bool,
    ) -> Response {
        let (name, kind, asks) = match newcomer {
            Some(Newcomer {
                name,
                kind,
                machines,
            }) => (name, kind, Some(Asks::Own(machines))),
            None => {
                let has_others = !known && !self.others(machine).is_empty();
                (name.into(), kind, has_others.then_some(Asks::Others))
            }
        };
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
                invite.asks = asks;
                invite.app = false;
                invite.state = InviteState::Connected {
                    name,
                    kind,
                    icon: icon::device(kind).into(),
                    machines: vec![InvitedMachine {
                        name: invite.name.clone(),
                        icon: icon::machine(here).into(),
                        here,
                        state: InvitedState::Added,
                    }],
                    question: None,
                };
            }
            _ => {
                let text = self.tr("{} is connected", "{}を接続しました");
                self.say(&text.replace("{}", &name), false);
            }
        }
        self.respond(true, Vec::new())
    }

    /// The user says yes to what is asked about the device that came.
    fn give(&self, invite: &mut Invite, out: &mut Vec<Effect>) {
        let (Some(ticket), Some(asks), InviteState::Connected { machines, .. }) =
            (invite.used, invite.asks.take(), &mut invite.state)
        else {
            return;
        };
        if let Asks::Own(names) = asks {
            let here = self.machines.iter().find(|machine| machine.here);
            let others = names.into_iter().filter(|name| *name != invite.name);
            machines.extend(others.map(|name| {
                let here = here.is_some_and(|machine| machine.name == name);
                InvitedMachine {
                    name,
                    icon: icon::machine(here).into(),
                    here,
                    state: InvitedState::Coming,
                }
            }));
            return out.push(Effect::LetJoin {
                machine: invite.machine.clone(),
                ticket,
            });
        }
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

    /// Answers [`Effect::LetJoin`], with the reason when it did not work: the
    /// user is asked again.
    pub fn joined(&mut self, machine: &str, ticket: u64, problem: Option<&str>) {
        if let Some(Over::Invite(invite)) = &mut self.over
            && invite.machine == machine
            && invite.used == Some(ticket)
            && let InviteState::Connected { machines, .. } = &mut invite.state
        {
            if problem.is_none() {
                for machine in machines {
                    machine.state = InvitedState::Added;
                }
            } else {
                let mut names = vec![invite.name.clone()];
                names.extend(machines.drain(1..).map(|machine| machine.name));
                invite.asks = Some(Asks::Own(names));
                invite.quiet_since = Instant::now();
            }
        }
        if let Some(problem) = problem {
            self.say(problem, true);
        }
    }

    /// What the sheet asks about the device that came.
    fn invite_question(&self, invite: &Invite) -> Option<InviteQuestion> {
        let question = |title: &str, text: String, yes: &str, no: String| InviteQuestion {
            title: title.into(),
            text,
            yes: yes.into(),
            no,
        };
        Some(match invite.asks.as_ref()? {
            // Of one computer there is nothing to choose: what differs is later.
            Asks::Own(machines) if machines.len() == 1 => question(
                self.tr("Whose is it?", "だれのデバイスですか？"),
                self.tr(
                    "Your own also gets the computers you add later.",
                    "自分のデバイスなら、今後追加するパソコンも使えるようになります。",
                )
                .into(),
                self.tr("Mine", "自分の"),
                self.tr("Somebody else's", "ほかの人の").into(),
            ),
            Asks::Own(machines) => question(
                self.tr("Is it yours?", "自分のデバイスですか？"),
                self.tr(
                    "It then gets all your machines, now and later: {}.",
                    "すべてのマシン（{}）が使えるようになり、今後追加したマシンも自動で届きます。",
                )
                .replace("{}", &machines.join(self.tr(", ", "、"))),
                self.tr("It is mine", "自分のデバイスです"),
                self.only(&invite.name),
            ),
            Asks::Others => {
                let others = self.others(&invite.machine).into_iter();
                let others: Vec<String> = others.map(|machine| machine.name).collect();
                question(
                    self.tr(
                        "Give it your other machines too?",
                        "ほかのマシンも使えるようにしますか？",
                    ),
                    others.join(self.tr(", ", "、")),
                    self.tr("Give them", "追加する"),
                    self.tr("Not now", "今はしない").into(),
                )
            }
        })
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
            return self.want_a_machine(out);
        };
        let mut invite = Box::new(Invite {
            ask: 0,
            machine: machine.id.clone(),
            name: machine.name.clone(),
            control: true,
            ticket: None,
            used: None,
            asks: None,
            quiet_since: Instant::now(),
            ends: None,
            others: Vec::new(),
            state: InviteState::Preparing,
            app: false,
            for_guide: false,
        });
        self.ask_invite(&mut invite, out);
        self.over = Some(Over::Invite(invite));
    }

    /// `device.add` for the guide in the settings: once the sheet is closed, it
    /// leads back there with [`Effect::Settings`].
    pub fn add_phone_for_guide(&mut self) -> Response {
        let response = self.run("device.add");
        if let Some(Over::Invite(invite)) = &mut self.over {
            invite.for_guide = true;
        }
        response
    }

    pub(super) fn is_for_guide(&self) -> bool {
        matches!(&self.over, Some(Over::Invite(invite)) if invite.for_guide)
    }

    fn ask_invite(&mut self, invite: &mut Invite, out: &mut Vec<Effect>) {
        self.close_invite(invite, out);
        self.requested += 1;
        invite.ask = self.requested;
        invite.ticket = None;
        invite.used = None;
        invite.asks = None;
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
        let asks = invite.asks.is_some();
        let is_enter = key.code == Code::Enter;
        let was_quiet = invite.quiet_since.elapsed() >= PAUSE;
        if is_enter {
            invite.quiet_since = Instant::now();
        }
        let action = match key.code {
            Code::Esc | Code::Enter if invite.app => Some(SheetAction::App),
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
                Some('a') => Some(SheetAction::App),
                // The buttons of these are not on show.
                _ if invite.app => None,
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
            return self.click_ending(action, out);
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
            SheetAction::Close if !invite.for_guide => return self.close_invite(&invite, out),
            SheetAction::Close | SheetAction::Reach => {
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
            SheetAction::App => {
                invite.app = !invite.app && !matches!(invite.state, InviteState::Connected { .. });
            }
            SheetAction::Give => self.give(&mut invite, out),
            SheetAction::NotNow => invite.asks = None,
            SheetAction::Control => {
                // This code has done its work.
                if !matches!(invite.state, InviteState::Connected { .. }) {
                    invite.control = !invite.control;
                    self.ask_invite(&mut invite, out);
                }
            }
            // Of another sheet.
            SheetAction::Answer { .. } => {}
        }
        self.over = Some(Over::Invite(invite));
    }

    pub(super) fn sheet_shown(&self) -> Option<Sheet> {
        let Some(Over::Invite(invite)) = &self.over else {
            return None;
        };
        let mut state = invite.state.clone();
        if let InviteState::Connected { question, .. } = &mut state {
            *question = self.invite_question(invite);
        }
        Some(Sheet::Invite(InviteSheet {
            machine: invite.name.clone(),
            state,
            control: invite.control,
            app: invite.app,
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
            number,
            both,
            own,
            confirmed,
            ..
        } = &mut state
        {
            *number = grouped(number);
            *both &= !*own;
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

    /// The machine is there, and this app has it: its [`Machine::machine_id`],
    /// and what it is called here. With `both` it may control this computer
    /// too. Once it can be given to the user's other devices they are asked.
    pub fn machine_added(&mut self, ask: u32, machine_id: &str, name: &str, both: bool) {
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
        self.offer_soon(machine_id);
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
            Candidate::Link(_) => self.tr("the machine", "マシン").into(),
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
        let other = match (&adding.state, key.text()) {
            (ConnectState::Digits { .. }, Some('b')) => Some(ConnectAnswer::GoBothWays),
            (ConnectState::Digits { .. }, Some('o')) => Some(ConnectAnswer::GoOneWay),
            _ => None,
        };
        if key.is(Code::Enter) || other.is_some() {
            let was_quiet = adding.quiet_since.elapsed() >= PAUSE;
            adding.quiet_since = Instant::now();
            if was_quiet {
                let answer = match adding.chosen {
                    0 => ConnectAnswer::Go,
                    _ => ConnectAnswer::Stop,
                };
                self.connect_button(other.unwrap_or(answer), out);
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
                    both,
                    own,
                    confirmed,
                    ..
                },
                _,
            ) => {
                let how = match answer {
                    ConnectAnswer::Go if *own => Some(Accept::Own),
                    ConnectAnswer::Go => Some(Accept::OneWay),
                    ConnectAnswer::GoOneWay => own.then_some(Accept::OneWay),
                    ConnectAnswer::GoBothWays => both.then_some(Accept::BothWays),
                    ConnectAnswer::Stop => None,
                };
                if let Some(how) = how.filter(|_| !*confirmed) {
                    *confirmed = true;
                    let ask = adding.ask;
                    out.push(Effect::AcceptAsk { ask, how });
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
                "Run ssh {} in a terminal once, then try again. With agents running on this computer, Miniphant opens that terminal itself.",
                "ターミナルで一度 ssh {} を実行してから、もう一度試してください。このパソコンでエージェントを動かしていれば、そのターミナルはMiniphantが開きます。",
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
        let window = self.occupy(window, &machine, None, None).window;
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
        let at = self.joining.iter().position(|(hub, _)| hub == machine);
        match (at, request) {
            (Some(at), Some(request)) => self.joining[at].1 = request,
            (None, Some(request)) => self.joining.push((machine.into(), request)),
            (Some(at), None) => drop(self.joining.remove(at)),
            (None, None) => {}
        }
        self.watch_card();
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
        if is_meant && self.card_was_seen() {
            self.answer_joining(answer, out);
        }
    }

    /// Without its hub a request cannot be answered.
    pub(super) fn drop_joining(&mut self) {
        let machines = &self.machines;
        self.joining.retain(|(hub, _)| {
            let mut machines = machines.iter();
            machines.any(|machine| machine.connected && machine.id == *hub)
        });
        self.watch_card();
    }

    pub(super) fn joining_key(&mut self, key: Key, out: &mut Vec<Effect>) {
        let Some((_, first)) = self.joining.first() else {
            return;
        };
        let numbered = match (first.joins, first.both) {
            (true, _) => &[JoinAnswer::Own, JoinAnswer::Allow, JoinAnswer::Refuse][..],
            (false, true) => &[JoinAnswer::Allow, JoinAnswer::AllowBoth, JoinAnswer::Refuse],
            (false, false) => &[JoinAnswer::Allow, JoinAnswer::Refuse],
        };
        let among = [
            "card.yes",
            "card.no",
            "card.both",
            "card.own",
            "card.half_down",
            "card.half_up",
        ];
        let answer = match self.keymap.means(Scope::Card, key, &among) {
            Some(command @ ("card.half_down" | "card.half_up")) => {
                return out.push(half_a_page(None, command));
            }
            Some("card.own") => Some(JoinAnswer::Own),
            Some("card.yes") => Some(JoinAnswer::Allow),
            Some("card.both") => Some(JoinAnswer::AllowBoth),
            Some(_) => Some(JoinAnswer::Refuse),
            None => {
                let number = self.answer_of(key);
                number.and_then(|at| numbered.get(at as usize)).copied()
            }
        };
        if let Some(answer) = answer {
            self.answer_joining(answer, out);
        } else {
            self.mistyped = Some(Instant::now());
        }
    }

    fn answer_joining(&mut self, answer: JoinAnswer, out: &mut Vec<Effect>) {
        let offers = |request: &JoinRequest| match answer {
            JoinAnswer::Own => request.joins,
            JoinAnswer::AllowBoth => request.both && !request.joins,
            JoinAnswer::Allow | JoinAnswer::Refuse => true,
        };
        if !self.joining.first().is_some_and(|(_, first)| offers(first)) {
            return;
        }
        let (machine, JoinRequest { id, .. }) = self.joining.remove(0);
        self.watch_card();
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
            both: request.both && !request.joins,
            joins: request.joins,
            machine: machine.map_or_else(String::new, |machine| machine.name.clone()),
            more: self.joining.len() as u32 - 1,
            scroll_keys: self.scroll_keys(),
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
