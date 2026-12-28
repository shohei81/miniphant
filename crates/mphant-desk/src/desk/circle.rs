//! The user's devices, which know each other: what is asked and told about
//! them, what the settings say of them, and the cards that come up by
//! themselves.

use super::Desk;
use super::compose::half_a_page;
use super::connect::PAUSE;
use crate::clock::Instant;
use crate::key::Key;
use crate::keymap::Scope;
use crate::{
    AskCard, CardChoice, ChoiceKind, Circle, CircleAct, CircleConfirm, CircleDevice, CircleRow,
    Effect, JoinRequest, Joining, LetIn, Machine, Response, icon,
};

/// What stands over everything and came up by itself.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Card {
    Request(String, JoinRequest),
    Question(Question),
}

/// Something that came up by itself. Nothing answers it before it was on show for
/// a moment, nor a key that was held or typed on since before that.
#[derive(Debug)]
pub(super) struct Seen<T> {
    pub card: T,
    pub since: Instant,
    /// The user has paused since it came up: keys are meant for it.
    armed: bool,
}

impl<T: PartialEq> Seen<T> {
    pub fn new(card: T) -> Self {
        Self {
            card,
            since: Instant::now(),
            armed: false,
        }
    }

    /// `card` is what is on show in `slot` now. True when it was not before.
    fn watch(slot: &mut Option<Self>, card: Option<T>) -> bool {
        let is_other = card.as_ref() != slot.as_ref().map(|seen| &seen.card);
        if is_other {
            *slot = card.map(Self::new);
        }
        is_other
    }

    pub fn was_seen(&self) -> bool {
        self.since.elapsed() >= PAUSE
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Question {
    /// Whether to join the devices of another.
    Join(Joining),
    /// Whether the user's other devices get this machine, too.
    Share { machine_id: String },
    /// This device is none of them any more.
    Removed { by: Option<String> },
    /// One machine alone lets this device in no more.
    ShutOut {
        machine_id: String,
        by: Option<String>,
    },
}

#[derive(Debug)]
pub(super) struct Asked {
    question: Question,
    /// The answer the user went to.
    chosen: Option<u32>,
}

/// Machines that came by themselves, in one message.
#[derive(Debug)]
pub(super) struct Came {
    names: Vec<String>,
    by: Option<String>,
    text: String,
}

impl Desk {
    /// What the user's devices know of each other now.
    pub fn set_circle(&mut self, circle: Circle) -> Response {
        self.circle = circle;
        let offers = &self.circle.offers;
        let is_offered = |id: &String| offers.iter().any(|offer| offer.machine_id == *id);
        self.asked.retain(|asked| match &asked.question {
            Question::Share { machine_id } => is_offered(machine_id),
            _ => true,
        });
        let (now, later) = self.added.drain(..).partition(is_offered);
        self.added = later;
        for machine_id in now {
            self.ask(Question::Share { machine_id });
        }
        self.respond(true, Vec::new())
    }

    /// The user has added this machine: once it can be given to the others they
    /// are asked.
    pub(super) fn offer_soon(&mut self, machine_id: &str) {
        self.added.retain(|added| added != machine_id);
        self.added.push(machine_id.into());
    }

    /// This device came with a code of another: do the devices of both become
    /// one? Answered with [`Effect::Join`] or [`Effect::DeclineJoin`].
    pub fn asks_to_join(&mut self, join: Joining) -> Response {
        self.ask(Question::Join(join));
        self.respond(true, Vec::new())
    }

    /// Another of the user's devices removed this one.
    pub fn removed(&mut self, by: Option<&str>) -> Response {
        self.ask(Question::Removed {
            by: by.map(Into::into),
        });
        self.respond(true, Vec::new())
    }

    /// The same at one machine alone, by its [`Machine::machine_id`].
    pub fn shut_out(&mut self, machine_id: &str, by: Option<&str>) -> Response {
        self.ask(Question::ShutOut {
            machine_id: machine_id.into(),
            by: by.map(Into::into),
        });
        self.respond(true, Vec::new())
    }

    /// `by`, another of the user's devices, shares this machine, which the app
    /// has now. Says so.
    pub fn came(&mut self, name: &str, by: Option<&str>) {
        // Those that come together are said together: a second message would
        // take the place of the first.
        let is_on_show = |came: &Came| {
            let said = self.message.as_ref().map(|(message, _)| &message.text);
            came.by.as_deref() == by && said == Some(&came.text)
        };
        let before = self.came.take().filter(is_on_show);
        let mut names = before.map(|came| came.names).unwrap_or_default();
        names.push(name.into());
        let machines = self.and(&names);
        let text = match by {
            Some(by) if self.japanese => format!("{by}が{machines}を追加しました"),
            None if self.japanese => format!("ほかのデバイスが{machines}を追加しました"),
            _ => format!(
                "{machines} {} added by {}",
                if names.len() == 1 { "was" } else { "were" },
                by.unwrap_or("another of your devices")
            ),
        };
        self.say(&text, false);
        self.came = Some(Came {
            names,
            by: by.map(Into::into),
            text,
        });
    }

    /// The app has dropped these machines, as they are the user's or this
    /// device's no more. Says so.
    pub fn gone(&mut self, names: &[String]) {
        let machines = self.and(names);
        let text = match (names.len(), self.japanese) {
            (0, _) => return,
            (_, true) => format!("{machines}はこのデバイスから外れました"),
            (1, false) => format!("{machines} was taken off this device"),
            (_, false) => format!("{machines} were taken off this device"),
        };
        self.say(&text, false);
    }

    fn ask(&mut self, question: Question) {
        if self.asked.iter().all(|asked| asked.question != question) {
            self.asked.push_back(Asked {
                question,
                chosen: None,
            });
        }
    }

    // ── Cards that come up by themselves ───────────────────────────────

    /// A question waits until nothing else is open; a request does not.
    fn question(&self) -> Option<&Asked> {
        let is_free = self.over.is_none() && self.joining.is_empty();
        self.asked.front().filter(|_| is_free)
    }

    /// Notes when another card has come up: it is to be seen before a key or a
    /// click can answer it.
    pub(super) fn watch_card(&mut self) {
        let card = match self.joining.first() {
            Some((hub, request)) => Some(Card::Request(hub.clone(), request.clone())),
            None => self
                .question()
                .map(|asked| Card::Question(asked.question.clone())),
        };
        if Seen::watch(&mut self.card, card) {
            self.last_key = Some(Instant::now());
        }
    }

    /// The same for what agents ask, in every window, and for the one of them
    /// that has the keyboard.
    pub(super) fn watch_questions(&mut self) {
        let windows = self.layout.windows_of(self.layout.current());
        let shown: Vec<_> = windows
            .into_iter()
            .filter_map(|window| Some((window, self.number_shown(self.panes.get(&window)?)?)))
            .collect();
        self.questions
            .retain(|window, seen| shown.contains(&(*window, seen.card)));
        for (window, number) in shown {
            self.questions
                .entry(window)
                .or_insert_with(|| Seen::new(number));
        }
        let here = self.layout.focus();
        let has_keys = self.over.is_none() && self.in_composer() && !self.keeps_field(self.pane());
        let number = self.number_shown(self.pane()).filter(|_| has_keys);
        if Seen::watch(&mut self.question_here, number.map(|number| (here, number))) {
            // One that stood over a field was seen there.
            let since = self.questions.get(&here).map(|seen| seen.since);
            self.last_key = self.last_key.max(since);
        }
    }

    pub(super) fn card_was_seen(&self) -> bool {
        self.card.as_ref().is_some_and(Seen::was_seen)
    }

    /// A key was pressed: after a pause it is meant for the card.
    pub(super) fn arm_card(&mut self) {
        let last = self.last_key.max(self.typed_at);
        if last.is_none_or(|at| at.elapsed() >= PAUSE) {
            if let Some(card) = &mut self.card {
                card.armed = true;
            }
            if let Some(question) = &mut self.question_here {
                question.armed = true;
            }
        }
        self.last_key = Some(Instant::now());
    }

    pub(super) fn takes_for_card(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        if !self.card.as_ref().is_some_and(Seen::is_armed) || key.cmd {
            return false;
        }
        if self.is_mistyped() {
            return true;
        }
        if self.joining.is_empty() {
            self.question_key_pressed(key, out);
        } else {
            self.joining_key(key, out);
        }
        true
    }

    /// A key while something of the app's own that the desk knows nothing of has
    /// the keyboard, such as the settings: only [`crate::Shown::request`] and
    /// [`crate::Shown::asks`] may take it. None when they do not.
    pub fn card_key(&mut self, key: Key) -> Option<Response> {
        let mut out = Vec::new();
        self.arm_card();
        self.takes_for_card(key.canonical(), &mut out)
            .then(|| self.respond(true, out))
    }

    fn question_key_pressed(&mut self, key: Key, out: &mut Vec<Effect>) {
        let Some(AskCard {
            choices, chosen, ..
        }) = self.question_card()
        else {
            return;
        };
        let last = choices.len() as u32 - 1;
        let among = [
            "card.next",
            "card.previous",
            "card.half_down",
            "card.half_up",
            "card.answer",
            "card.yes",
            "card.no",
            "card.leave",
        ];
        let command = self.keymap.means(Scope::Card, key, &among);
        if let Some(command @ ("card.half_down" | "card.half_up")) = command {
            return out.push(half_a_page(None, command));
        }
        let to = if command == Some("card.next") {
            chosen.map_or(0, |at| (at + 1).min(last))
        } else if command == Some("card.previous") {
            chosen.map_or(last, |at| at.saturating_sub(1))
        } else {
            let answer = match command {
                Some("card.yes") => Some(0),
                // The last one gives nothing away.
                Some("card.no" | "card.leave") => Some(last),
                Some(_) => chosen,
                None => self.answer_of(key).filter(|at| *at <= last),
            };
            if let Some(answer) = answer {
                self.answer_question(answer, out);
            } else if command.is_none() {
                self.mistyped = Some(Instant::now());
            }
            return;
        };
        if let Some(asked) = self.asked.front_mut() {
            asked.chosen = Some(to);
        }
    }

    pub(super) fn click_question(&mut self, index: u32, out: &mut Vec<Effect>) {
        let is_there = self.question().is_some();
        if is_there && self.card_was_seen() {
            self.answer_question(index, out);
        }
    }

    fn answer_question(&mut self, index: u32, out: &mut Vec<Effect>) {
        let Some(Asked { question, .. }) = self.asked.pop_front() else {
            return;
        };
        let is_yes = index == 0;
        match question {
            Question::Join(Joining { number, .. }) if is_yes => out.push(Effect::Join { number }),
            Question::Join(Joining { number, .. }) => out.push(Effect::DeclineJoin { number }),
            Question::Share { machine_id } if is_yes => out.push(Effect::Share { machine_id }),
            Question::Share { machine_id } => out.push(Effect::KeepHere { machine_id }),
            Question::ShutOut { machine_id, .. } => {
                if is_yes && self.is_here(&machine_id) {
                    out.push(Effect::StartOver);
                } else if is_yes {
                    self.pick_machine(out);
                }
            }
            Question::Removed { .. } if is_yes => self.pick_machine(out),
            Question::Removed { .. } => {}
        }
        self.watch_card();
    }

    pub(super) fn question_card(&self) -> Option<AskCard> {
        let asked = self.question()?;
        let choice = |label: &str| CardChoice {
            label: label.into(),
            detail: None,
            kind: ChoiceKind::Pick,
            writes: false,
        };
        let card = |icon: &str, title: String, text: Option<String>, choices, chosen| AskCard {
            title,
            icon: icon.into(),
            text,
            choices,
            chosen: asked.chosen.or(chosen),
            scroll_keys: self.scroll_keys(),
        };
        Some(match &asked.question {
            Question::Join(join) => card(
                "link",
                self.tr(
                    "Join your devices with those of {}?",
                    "{}のデバイスと一緒に使いますか？",
                )
                .replace("{}", &join.from),
                Some(self.joining_means(join)),
                vec![
                    choice(self.tr("Join", "一緒に使う")),
                    choice(&self.only(&self.called(&join.machine_id))),
                ],
                None,
            ),
            Question::Share { machine_id } => {
                let machine = self.called(machine_id);
                let others = self.other_devices().join(self.tr(", ", "、"));
                let mut offers = self.circle.offers.iter();
                let first = offers.any(|offer| offer.machine_id == *machine_id && offer.first);
                let (title, text) = match (first, self.japanese) {
                    (true, false) => (
                        "Are these your devices?".into(),
                        Some(format!(
                            "They open the sessions of {machine} then: {others}"
                        )),
                    ),
                    (true, true) => (
                        "これらは自分のデバイスですか？".into(),
                        Some(format!(
                            "{machine}のセッションを開けるようになります: {others}"
                        )),
                    ),
                    (false, false) => (
                        format!("Give {machine} to your other devices too?"),
                        Some(others),
                    ),
                    (false, true) => (
                        format!("{machine}をほかのデバイス（{others}）でも使えるようにしますか？"),
                        None,
                    ),
                };
                let choices = vec![
                    choice(self.tr("Give", "使えるようにする")),
                    choice(self.tr("Only here", "このデバイスだけ")),
                ];
                card("server", title, text, choices, (!first).then_some(0))
            }
            Question::Removed { by } => card(
                "circle-alert",
                match by {
                    Some(by) => self
                        .tr(
                            "This device was removed by {}",
                            "このデバイスは{}から外されました",
                        )
                        .replace("{}", by),
                    None => self
                        .tr("This device was removed", "このデバイスは外されました")
                        .into(),
                },
                Some(
                    self.tr(
                        "Add a machine with its code to have the others here again: those that came through your other devices went with them.",
                        "マシンをコードで追加すると、ほかのマシンももう一度使えます。ほかのデバイスから届いたマシンは、ここから外れました。",
                    )
                    .into(),
                ),
                vec![
                    choice(self.tr("Add a machine", "マシンを追加")),
                    choice(self.tr("Not now", "今はしない")),
                ],
                Some(0),
            ),
            Question::ShutOut { machine_id, by } => {
                let machine = self.called(machine_id);
                let who = by.clone().unwrap_or_else(|| {
                    self.tr("another of your devices", "ほかのデバイス").into()
                });
                let is_here = self.is_here(machine_id);
                let (title, text, yes) = if is_here {
                    (
                        self.tr(
                            "Have the hub of {} start over?",
                            "{}のハブを最初からやり直しますか？",
                        ),
                        self.tr(
                            "It then trusts this computer and your other devices, and nobody else. {who} removed this computer there.",
                            "このパソコンとほかの自分のデバイスだけを受け付けるようになります。{who}がこのパソコンを外しました。",
                        ),
                        self.tr("Start over", "最初からやり直す"),
                    )
                } else {
                    (
                        self.tr("Add {} again?", "{}をもう一度追加しますか？"),
                        self.tr(
                            "First run mphd distrust on {machine}. {who} removed this computer there.",
                            "先に{machine}で mphd distrust を実行してください。{who}がこのパソコンを外しました。",
                        ),
                        self.tr("Add a machine", "マシンを追加"),
                    )
                };
                let choices = vec![choice(yes), choice(self.tr("Not now", "今はしない"))];
                let title = title.replace("{}", &machine);
                let text = text.replace("{who}", &who).replace("{machine}", &machine);
                card("circle-alert", title, Some(text), choices, (!is_here).then_some(0))
            }
        })
    }

    /// Who gets what when the user joins.
    fn joining_means(&self, join: &Joining) -> String {
        let theirs: Vec<String> = join.devices.iter().chain([&join.from]).cloned().collect();
        let who = self.and(&theirs);
        let open = if theirs.len() == 1 { "opens" } else { "open" };
        let machines = self.and(&join.machines);
        let ours = self.and(&join.our_machines);
        match (ours.is_empty(), machines.is_empty(), self.japanese) {
            (false, false, false) => {
                format!("{who} then {open} the sessions of {ours}, and you those of {machines}.")
            }
            (false, false, true) => format!(
                "{who}から{ours}のセッションを開けるようになり、このデバイスからは{machines}を開けるようになります。"
            ),
            (false, true, false) => format!("{who} then {open} the sessions of {ours}."),
            (false, true, true) => {
                format!("{who}から{ours}のセッションを開けるようになります。")
            }
            (true, false, false) => format!(
                "You then open the sessions of {machines}, and {who} {open} those of the machines you add."
            ),
            (true, false, true) => format!(
                "このデバイスから{machines}のセッションを開けるようになり、今後追加するマシンは{who}からも開けるようになります。"
            ),
            (true, true, false) => {
                format!("{who} then {open} the sessions of the machines you add.")
            }
            (true, true, true) => {
                format!("今後追加するマシンのセッションを{who}からも開けるようになります。")
            }
        }
    }

    // ── What the settings say ──────────────────────────────────────────

    /// What the user can do to a machine of this app, by its
    /// [`Machine::machine_id`], and to one of their other devices, for the page
    /// of either or of a computer that is both; with none of them, to this
    /// device.
    pub fn circle_rows(&self, machine_id: Option<&str>, device: Option<&str>) -> Vec<CircleRow> {
        let others = self.other_devices().join(self.tr(", ", "、"));
        let mut rows = Vec::new();
        let mut row = |act, icon: &str, title: &str, detail: String, button: &str| {
            rows.push(CircleRow {
                danger: !matches!(act, CircleAct::Share { .. }),
                act,
                icon: icon.into(),
                title: title.into(),
                detail,
                button: button.into(),
            });
        };
        if others.is_empty() {
            return rows;
        }
        let remove = self.tr("Remove", "外す");
        if let Some(machine_id) = machine_id {
            let mut offers = self.circle.offers.iter();
            if offers.any(|offer| offer.machine_id == machine_id) {
                row(
                    CircleAct::Share {
                        machine_id: machine_id.into(),
                    },
                    "send",
                    self.tr(
                        "Give it to your other devices",
                        "ほかのデバイスでも使えるようにする",
                    ),
                    others.clone(),
                    self.tr("Give", "使えるようにする"),
                );
            }
            if self.is_shared(machine_id) {
                row(
                    CircleAct::RemoveMachine {
                        machine_id: machine_id.into(),
                    },
                    "unplug",
                    self.tr("Remove from all my devices", "すべてのデバイスから外す"),
                    self.tr(
                        "Its sessions show on none of them any more",
                        "どのデバイスにもセッションが表示されなくなります",
                    )
                    .into(),
                    remove,
                );
            }
        }
        if let Some(device) = device.and_then(|id| self.other_device(id)) {
            row(
                CircleAct::RemoveDevice {
                    id: device.id.clone(),
                },
                "trash-2",
                self.tr("Remove from everywhere", "すべてのマシンから外す"),
                self.tr(
                    "It loses access to all your machines",
                    "どのマシンにも接続できなくなります",
                )
                .into(),
                remove,
            );
        }
        if machine_id.is_none() && device.is_none() {
            row(
                CircleAct::Leave,
                "log-out",
                self.tr("Leave your other devices", "自分のデバイスから抜ける"),
                others,
                self.tr("Leave", "抜ける"),
            );
        }
        rows
    }

    /// What to ask before `act` ends something; none for what does not.
    /// `let_in` are the devices that came in through the one that goes, the
    /// newest first.
    pub fn circle_confirm(
        &self,
        act: &CircleAct,
        let_in: Vec<CircleDevice>,
    ) -> Option<CircleConfirm> {
        let confirm = |title: &str, name: &str, text: String, button: &str| CircleConfirm {
            title: title.replace("{}", name),
            text,
            button: button.into(),
            let_in_title: String::new(),
            let_in: Vec::new(),
            its_machine: None,
        };
        let remove = self.tr("Remove", "外す");
        Some(match act {
            CircleAct::Share { .. } => return None,
            CircleAct::RemoveMachine { machine_id } => confirm(
                self.tr(
                    "Remove “{}” from all your devices?",
                    "「{}」をすべてのデバイスから外しますか？",
                ),
                &self.called(machine_id),
                self.tr(
                    "Its sessions show on none of your devices any more. What runs on it goes on.",
                    "どのデバイスにもセッションが表示されなくなります。実行中のセッションは続きます。",
                )
                .into(),
                remove,
            ),
            CircleAct::RemoveDevice { id } => {
                let device = self.other_device(id)?;
                let text = self.tr(
                    "{} loses access to all your machines at once. One that is off hears of it as soon as one of your devices connects to it.",
                    "{}はすべてのマシンに接続できなくなります。電源が入っていないマシンには、あなたのデバイスのどれかが次に接続したときに伝わります。",
                );
                let mut asked = confirm(
                    self.tr(
                        "Remove “{}” from everywhere?",
                        "「{}」をすべてのマシンから外しますか？",
                    ),
                    &device.name,
                    text.replace("{}", &device.name),
                    remove,
                );
                if !let_in.is_empty() {
                    asked.let_in_title = self
                        .tr(
                            "It let these in. Keep those you know:",
                            "このデバイスが追加したデバイスです。知っているものだけ残してください:",
                        )
                        .into();
                }
                let let_in = let_in.into_iter().map(|device| LetIn {
                    icon: icon::device(device.kind).into(),
                    id: device.id,
                    name: device.name,
                    since: device.since,
                });
                asked.let_in = let_in.collect();
                let has_machine = device
                    .machine
                    .as_deref()
                    .is_some_and(|id| self.is_shared(id));
                asked.its_machine =
                    has_machine.then(|| self.tr("Its machine, too", "このマシンも外す").into());
                asked
            }
            CircleAct::Leave => {
                let is_here = |machine: &Machine| {
                    let id = machine.machine_id.as_deref();
                    machine.here && id.is_some_and(|id| self.is_shared(id))
                };
                let text = if self.machines.iter().any(is_here) {
                    self.tr(
                        "This computer loses the machines it has through them, and they no longer open its sessions.",
                        "ほかのデバイスから届いたマシンはこのパソコンから外れ、ほかのデバイスからはこのパソコンのセッションを開けなくなります。",
                    )
                } else {
                    self.tr(
                        "This computer loses the machines it has through them.",
                        "ほかのデバイスから届いたマシンは、このパソコンから外れます。",
                    )
                };
                confirm(
                    self.tr("Leave your other devices?", "自分のデバイスから抜けますか？"),
                    "",
                    text.into(),
                    self.tr("Leave", "抜ける"),
                )
            }
        })
    }

    // ── Names ──────────────────────────────────────────────────────────

    fn other_device(&self, id: &str) -> Option<&CircleDevice> {
        let mut devices = self.circle.devices.iter();
        devices.find(|device| device.id == id && !device.this)
    }

    fn other_devices(&self) -> Vec<String> {
        let others = self.circle.devices.iter().filter(|device| !device.this);
        others.map(|device| device.name.clone()).collect()
    }

    fn is_shared(&self, machine_id: &str) -> bool {
        let mut machines = self.circle.machines.iter();
        machines.any(|machine| machine.machine_id == machine_id)
    }

    fn by_id(&self, machine_id: &str) -> Option<&Machine> {
        let mut machines = self.machines.iter();
        machines.find(|machine| machine.machine_id.as_deref() == Some(machine_id))
    }

    fn is_here(&self, machine_id: &str) -> bool {
        self.by_id(machine_id).is_some_and(|machine| machine.here)
    }

    /// What this app calls the machine, else the user's other devices.
    fn called(&self, machine_id: &str) -> String {
        let own = self.by_id(machine_id).map(|machine| &machine.name);
        let mut machines = self.circle.machines.iter();
        let shared = || {
            let machine = machines.find(|machine| machine.machine_id == machine_id)?;
            Some(&machine.name)
        };
        let unknown = self.tr("This machine", "このマシン");
        own.or_else(shared)
            .map_or_else(|| unknown.into(), Clone::clone)
    }

    /// That the other side gets, or this one has, no more than that machine.
    pub(super) fn only(&self, machine: &str) -> String {
        self.tr("Only {}", "{}だけ").replace("{}", machine)
    }

    /// `iPhone, iPad and MacBook Air`.
    fn and(&self, names: &[String]) -> String {
        match names {
            [first, last] if self.japanese => format!("{first}と{last}"),
            _ if self.japanese => names.join("、"),
            [first @ .., last] if !first.is_empty() => format!("{} and {last}", first.join(", ")),
            _ => names.concat(),
        }
    }
}
