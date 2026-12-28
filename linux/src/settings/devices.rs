//! The user's devices: each once, computer or phone, whichever way it is
//! connected. The hubs tell which devices may use them; a machine of this
//! app and a device that runs on the same computer are one.

use mphant_client::circle::CircleDevice;
use mphant_desk::{CircleAct, CircleRow};
use mphant_protocol::circle::Fingerprint;
use mphant_protocol::{DeviceInfo, DeviceKind};

use crate::form::{Control, Row, Section};
use crate::l10n::tr;
use crate::model::{self, ConnState, Machine};

/// A device of the user's.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    /// Stays the same while the settings are open.
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    /// The machine it is in this app.
    pub machine: Option<String>,
    /// It is one of the user's other devices, which know each other, by their
    /// [`CircleDevice::id`].
    pub member: Option<String>,
    /// The one of them that let it in, and when.
    let_in: Option<(String, Option<u64>)>,
    /// All of them have the machine it is.
    pub shared: bool,
    /// The machines it may use.
    pub uses: Vec<Use>,
    /// Any of its apps is connected.
    pub connected: bool,
    pub last_seen: Option<u64>,
    /// What the hubs know it by, and the hub that runs on it.
    device: Option<String>,
    hub: Option<String>,
}

/// A machine a device may use.
#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    pub machine: String,
    pub machine_name: String,
    /// It is this computer.
    pub here: bool,
    /// What that machine's hub calls the device.
    pub name: String,
    pub control: bool,
}

/// All devices but this computer: the app's machines first, in their order.
/// `own` are the user's as they know each other, `shared` the machines that all
/// of those have.
pub fn known(machines: &[Machine], own: &[CircleDevice], shared: &[Fingerprint]) -> Vec<Known> {
    let hub = |m: &Machine| m.fingerprint.map(|hub| mphant_protocol::hex::encode(&hub));
    let here = machines.iter().find(|m| m.is_local());
    let own_hub = here.and_then(hub);
    let others = machines.iter().filter(|m| !m.is_local());
    let mut all: Vec<Known> = others
        .map(|m| Known {
            id: m.id.clone(),
            name: m.name(),
            kind: DeviceKind::Computer,
            machine: Some(m.id.clone()),
            member: None,
            let_in: None,
            shared: m
                .fingerprint
                .is_some_and(|hub| shared.contains(&Fingerprint(hub))),
            uses: Vec::new(),
            connected: false,
            last_seen: None,
            device: None,
            hub: hub(m),
        })
        .collect();
    // This computer's own list first, so that it is named first.
    let mut sorted: Vec<&Machine> = machines.iter().collect();
    sorted.sort_by_key(|m| !m.is_local());
    for machine in sorted {
        for device in machine.devices.iter().flatten() {
            // This app, and what else runs on this computer.
            if device.this || device.machine.is_some() && device.machine == own_hub {
                continue;
            }
            let at = all.iter().position(|known| known.is(device, &machine.id));
            let known = match at {
                Some(at) => &mut all[at],
                None => {
                    let id = device.id.as_ref().unwrap_or(&device.name);
                    all.push(Known {
                        id: format!("device:{id}"),
                        name: device.name.clone(),
                        kind: device.kind,
                        machine: None,
                        member: None,
                        let_in: None,
                        shared: false,
                        uses: Vec::new(),
                        connected: false,
                        last_seen: None,
                        device: None,
                        hub: None,
                    });
                    all.last_mut().expect("just added")
                }
            };
            known.device = known.device.take().or_else(|| device.id.clone());
            known.hub = known.hub.take().or_else(|| device.machine.clone());
            known.connected |= device.connected;
            known.last_seen = known.last_seen.max(device.last_seen);
            known.uses.push(Use {
                machine: machine.id.clone(),
                machine_name: machine.name(),
                here: machine.is_local(),
                name: device.name.clone(),
                control: device.control,
            });
        }
    }
    for device in own.iter().filter(|device| !device.this) {
        let is_it = |known: &&mut Known| {
            let same = |one: &Option<String>, other: Option<&str>| {
                one.is_some() && one.as_deref() == other
            };
            let hub = device.hub.map(|hub| hub.to_string());
            known.member.is_none()
                && (same(&known.device, Some(&device.info_id)) || same(&known.hub, hub.as_deref()))
        };
        // Each has a row: what one says of the machine it runs on hides none.
        let id = device.id.to_string();
        let let_in = device.let_in_by.clone().map(|by| (by, device.since));
        match all.iter_mut().find(is_it) {
            Some(known) => {
                known.member = Some(id);
                known.let_in = let_in;
            }
            None => all.push(Known {
                id: format!("member:{id}"),
                name: device.name.clone(),
                kind: device.kind,
                machine: None,
                member: Some(id),
                let_in,
                shared: false,
                uses: Vec::new(),
                connected: false,
                last_seen: None,
                device: Some(device.info_id.clone()),
                hub: None,
            }),
        }
    }
    all
}

/// The id of a row for one of these acts, after `circle:`.
fn act_id(act: &CircleAct) -> String {
    match act {
        CircleAct::Share { machine_id } => format!("circle:share:{machine_id}"),
        CircleAct::RemoveMachine { machine_id } => format!("circle:machine:{machine_id}"),
        CircleAct::RemoveDevice { id } => format!("circle:device:{id}"),
        CircleAct::Leave => "circle:leave".into(),
    }
}

/// The act of such a row.
pub fn act_of(id: &str) -> CircleAct {
    let (kind, of) = id.split_once(':').unwrap_or((id, ""));
    match kind {
        "share" => CircleAct::Share {
            machine_id: of.into(),
        },
        "machine" => CircleAct::RemoveMachine {
            machine_id: of.into(),
        },
        "device" => CircleAct::RemoveDevice { id: of.into() },
        _ => CircleAct::Leave,
    }
}

/// What can be done for all of the user's devices, as rows.
pub fn circle_rows(rows: Vec<CircleRow>) -> impl Iterator<Item = Row> {
    rows.into_iter().map(|row| {
        let control = if row.danger {
            Control::Danger(row.button)
        } else {
            Control::Button(row.button)
        };
        Row::new(
            &act_id(&row.act),
            &row.icon,
            &row.title,
            &row.detail,
            control,
        )
    })
}

impl Known {
    /// Whether what the hub of `machine` lists is this one. A hub of an
    /// earlier version says only what a device is called.
    fn is(&self, device: &DeviceInfo, machine: &str) -> bool {
        let same = |own: &Option<String>, other: &Option<String>| own.is_some() && own == other;
        if same(&self.hub, &device.machine) || same(&self.device, &device.id) {
            return true;
        }
        let named = device.id.is_none() || self.device.is_none();
        named
            && self.machine.is_none()
            && self.name == device.name
            && self.kind == device.kind
            && self.uses.iter().all(|used| used.machine != machine)
    }

    pub fn icon(&self) -> &'static str {
        match self.kind {
            _ if self.machine.is_some() => "server",
            DeviceKind::Phone => "smartphone",
            DeviceKind::Tablet => "tablet",
            DeviceKind::Computer => "laptop",
        }
    }

    /// `studio and office`.
    pub fn machines_it_uses(&self) -> String {
        names(self.uses.iter().map(|used| match used.here {
            true => tr("this computer", "このパソコン").to_owned(),
            false => used.machine_name.clone(),
        }))
    }

    /// `Its sessions show here · May use this computer`.
    fn may(&self, shown: bool) -> String {
        let mut may = Vec::new();
        if shown {
            may.push(tr("Its sessions show here", "セッションをここに表示").to_owned());
        }
        if self.member.is_some() {
            may.push(
                tr(
                    "Opens the sessions of all your machines",
                    "すべてのマシンを操作可能",
                )
                .to_owned(),
            );
            return may.join(" · ");
        }
        let uses = |control: bool| {
            let uses = self.uses.iter().filter(|used| used.control == control);
            names(uses.map(|used| match used.here {
                true => tr("this computer", "このパソコン").to_owned(),
                false => used.machine_name.clone(),
            }))
        };
        let (types, watches) = (uses(true), uses(false));
        if !types.is_empty() {
            may.push(tr(format!("May use {types}"), format!("{types}を操作可能")));
        }
        if !watches.is_empty() {
            may.push(tr(
                format!("May only watch {watches}"),
                format!("{watches}を表示のみ可能"),
            ));
        }
        may.join(" · ")
    }
}

fn names(names: impl Iterator<Item = String>) -> String {
    let names: Vec<String> = names.collect();
    match names.split_last() {
        Some((last, first)) if !first.is_empty() => tr(
            format!("{} and {last}", first.join(", ")),
            format!("{}、{last}", first.join("、")),
        ),
        _ => names.join(""),
    }
}

/// How a machine is reached, or since when it is not.
pub fn state_of(machine: &Machine) -> String {
    match &machine.state {
        _ if !machine.shown => String::new(),
        ConnState::Connected => machine.way().to_owned(),
        ConnState::Connecting => tr("Connecting…", "接続中…").to_owned(),
        ConnState::Retrying => tr("Reconnecting…", "再接続中…").to_owned(),
        ConnState::NoLogin(_) | ConnState::Rejected => {
            tr("Connect it again", "もう一度接続").to_owned()
        }
        ConnState::SignIn => tr("Sign in", "サインイン").to_owned(),
        ConnState::Outdated(_) => tr("Update it", "更新してください").to_owned(),
        ConnState::Untrusted(_) => tr("Check it", "確認してください").to_owned(),
    }
}

/// The devices with a row each, and one that adds.
pub fn section(all: &[Known], machines: &[Machine]) -> Section {
    let mut rows: Vec<Row> = all
        .iter()
        .map(|known| {
            let machine = known.machine(machines);
            let state = match machine.map(state_of).filter(|state| !state.is_empty()) {
                Some(state) => state,
                None if known.connected => tr("Connected", "接続中").to_owned(),
                None => known.last_seen.map(model::day_of).unwrap_or_default(),
            };
            let shown = machine.is_some_and(|machine| machine.shown);
            Row::new(
                &format!("known:{}", known.id),
                known.icon(),
                &known.name,
                &known.may(shown),
                Control::Leads(state),
            )
        })
        .collect();
    rows.push(Row::new(
        "add",
        "plus",
        tr("Add a phone or computer", "スマートフォンやパソコンを追加"),
        "",
        Control::Add,
    ));
    let mut section = Section::new(tr("Your devices", "登録したデバイス"), rows);
    // What cannot be asked now may let more in than is listed.
    let silent = machines
        .iter()
        .filter(|m| m.shown && !m.is_local() && !(m.connected() && m.control));
    let silent = names(silent.map(Machine::name));
    if !silent.is_empty() {
        section.note = tr(
            format!("The devices that may use {silent} show here once it is connected."),
            format!("{silent}を使えるデバイスは、つながるとここに表示されます。"),
        );
    }
    section
}

/// Leads to the text that tells what may be wrong with a machine.
pub fn diagnostics(id: &str) -> Row {
    Row::new(
        id,
        "info",
        tr("Diagnostics", "診断"),
        tr(
            "How things are with it, as a text to copy",
            "状態をまとめたテキスト。コピーできます",
        ),
        Control::Button(tr("Open", "開く").into()),
    )
}

impl Known {
    pub fn machine<'a>(&self, machines: &'a [Machine]) -> Option<&'a Machine> {
        machines
            .iter()
            .find(|machine| Some(&machine.id) == self.machine.as_ref())
    }

    /// It stays one of the user's when it is taken off this computer.
    pub fn stays_with_others(&self) -> bool {
        self.member.is_some() || self.shared
    }

    /// What there is to say and do about it, on a page of its own; `circle` is
    /// what can be done for all of the user's devices.
    pub fn sections(&self, machines: &[Machine], circle: Vec<CircleRow>) -> Vec<Section> {
        let machine = self.machine(machines);
        let mut about = vec![Row::new(
            "rename",
            "pencil",
            tr("Name", "名前"),
            "",
            Control::Button(tr("Rename", "名前を変更").into()),
        )];
        let reached = tr("How it is reached", "接続方法");
        match machine {
            Some(machine) if !machine.shown => {}
            Some(machine) if machine.connected() => about.push(Row::new(
                "reached",
                "waypoints",
                reached,
                "",
                Control::Says(machine.way().into()),
            )),
            Some(machine) => {
                let again = matches!(
                    machine.state,
                    ConnState::NoLogin(_) | ConnState::Rejected | ConnState::SignIn
                );
                let detail = match &machine.state {
                    ConnState::Rejected => tr(
                        "This computer was removed there",
                        "このパソコンは相手のマシンで外されました",
                    )
                    .to_owned(),
                    ConnState::SignIn => state_of(machine),
                    _ => machine.connection_detail(),
                };
                about.push(Row {
                    wrong: matches!(
                        machine.state,
                        ConnState::Untrusted(_) | ConnState::Outdated(_)
                    ),
                    ..Row::new(
                        if again { "again" } else { "check" },
                        "waypoints",
                        reached,
                        &detail,
                        Control::Button(
                            if again {
                                tr("Connect it again", "もう一度接続")
                            } else {
                                tr("Check", "確認")
                            }
                            .into(),
                        ),
                    )
                });
            }
            None => {}
        }
        if machine.is_some_and(|machine| machine.shown) {
            about.push(diagnostics("doctor"));
        }
        if let Some((by, since)) = &self.let_in {
            about.push(Row::new(
                "let-in",
                "link",
                &tr(format!("Added by {by}"), format!("{by}が追加")),
                "",
                Control::Says(since.map(model::day_of).unwrap_or_default()),
            ));
        }
        let mut sections = vec![Section::new("", about)];
        if let Some(machine) = machine {
            let count = machine.sessions.len();
            let detail = if machine.connected() && count > 0 {
                sessions(count)
            } else {
                String::new()
            };
            sections.push(Section::new(
                tr("Here", "このアプリ"),
                vec![Row::new(
                    "shown",
                    "message-square",
                    tr("Its sessions show here", "セッションをここに表示"),
                    &detail,
                    Control::Switch(machine.shown),
                )],
            ));
        }
        let uses = self.uses.iter().map(|used| {
            Row::new(
                &format!("take:{}", used.machine),
                if used.here { "laptop" } else { "server" },
                &used.machine_name,
                if used.control {
                    tr("May type in the sessions", "セッションを操作可能")
                } else {
                    tr("May only watch", "表示のみ")
                },
                Control::Button(tr("Take away", "許可を取り消す").into()),
            )
        });
        let uses: Vec<Row> = uses.collect();
        // The user's own may use all of them.
        if !uses.is_empty() && self.member.is_none() {
            sections.push(Section::new(tr("It may use", "使えるマシン"), uses));
        }
        let (all, one): (Vec<Row>, Vec<Row>) =
            circle_rows(circle).partition(|row| matches!(row.control, Control::Danger(_)));
        if !one.is_empty() {
            sections.push(Section::new("", one));
        }
        let mut ends = Vec::new();
        if self.member.is_none() || self.machine.is_some() {
            let (title, button) = if self.stays_with_others() {
                (
                    tr("Remove from this computer", "このパソコンから外す"),
                    tr("Remove", "外す"),
                )
            } else {
                (tr("Remove", "削除"), tr("Remove", "削除"))
            };
            ends.push(Row::new(
                "remove",
                "trash-2",
                title,
                &self.what_ends(),
                Control::Danger(button.into()),
            ));
        }
        ends.extend(all);
        sections.push(Section::new("", ends));
        sections
    }

    /// Exactly what its removal ends.
    pub fn what_ends(&self) -> String {
        if self.stays_with_others() {
            return tr(
                "Its sessions no longer show here. Your other devices keep it.",
                "セッションはここに表示されなくなります。ほかのデバイスでは引き続き使えます。",
            )
            .to_owned();
        }
        let uses = self.machines_it_uses();
        match (self.machine.is_some(), uses.as_str()) {
            (true, "") => tr(
                "Its sessions no longer show here. What runs on it goes on.",
                "セッションはここに表示されなくなります。実行中のセッションは続きます。",
            )
            .to_owned(),
            (true, uses) => tr(
                format!(
                    "Its sessions no longer show here, and it can no longer use {uses}. What runs on it goes on."
                ),
                format!(
                    "セッションはここに表示されなくなり、{uses}も使えなくなります。実行中のセッションは続きます。"
                ),
            ),
            (false, uses) => tr(
                format!("It can no longer use {uses}."),
                format!("{uses}を使えなくなります。"),
            ),
        }
    }
}

pub fn sessions(count: usize) -> String {
    tr(
        format!("{count} session{}", if count == 1 { "" } else { "s" }),
        format!("{count}セッション"),
    )
}

#[cfg(test)]
mod tests {
    use mphant_protocol::hex;
    use mphant_protocol::login::{Address, Login, Reach};

    use super::*;

    fn device(name: &str, id: Option<&str>, seen: u64) -> DeviceInfo {
        DeviceInfo {
            name: name.into(),
            kind: DeviceKind::Phone,
            platform: None,
            control: true,
            last_seen: Some(seen),
            from_anywhere: None,
            connected: false,
            this: false,
            id: id.map(str::to_owned),
            machine: None,
        }
    }

    /// Its hub has the fingerprint `hub`; `here` runs on this computer.
    fn machine(id: &str, hub: u8, here: bool, devices: Vec<DeviceInfo>) -> Machine {
        let mut machine = Machine::new(id.into(), Some(id.to_uppercase()));
        let addr = "127.0.0.1:4747".parse().unwrap();
        let peer = Reach::Peer(Address::default());
        machine.login = Some(Login {
            reach: if here { Reach::Local(addr) } else { peer },
            fingerprint: [hub; 32],
            secret: [0; 32],
        });
        machine.fingerprint = Some([hub; 32]);
        machine.devices = Some(devices);
        machine
    }

    fn known_of(machines: &[Machine]) -> Vec<Known> {
        known(machines, &[], &[])
    }

    fn own(name: &str, info_id: &str, hub: Option<u8>) -> CircleDevice {
        let id = name.bytes().next().unwrap_or_default();
        CircleDevice {
            id: hex::encode(&[id; 32]).parse().unwrap(),
            name: name.into(),
            kind: DeviceKind::Phone,
            this: false,
            let_in_by: None,
            since: None,
            hub: hub.map(|hub| Fingerprint([hub; 32])),
            info_id: info_id.into(),
        }
    }

    #[test]
    fn each_of_the_users_devices_has_a_row_whatever_it_says_of_itself() {
        let machines = [
            machine("a", 1, true, vec![device("iPhone", Some("p1"), 1)]),
            machine("b", 2, false, vec![]),
        ];
        let devices = [
            own("iPhone", "p1", None),
            own("Air", "x", Some(2)),
            // Two that name a machine that another is, or this computer.
            own("Thief", "t", Some(2)),
            own("Other", "o", Some(1)),
            CircleDevice {
                this: true,
                ..own("laptop", "me", Some(1))
            },
        ];
        let all = known(&machines, &devices, &[Fingerprint([2; 32])]);
        let rows: Vec<(&str, Option<&str>, bool)> = all
            .iter()
            .map(|k| (&*k.name, k.machine.as_deref(), k.member.is_some()))
            .collect();
        assert_eq!(
            rows,
            [
                ("B", Some("b"), true),
                ("iPhone", None, true),
                ("Thief", None, true),
                ("Other", None, true),
            ]
        );
        assert!(all[0].shared);
    }

    #[test]
    fn a_row_knows_what_it_does_for_all_devices() {
        for act in [
            CircleAct::Share {
                machine_id: "a".into(),
            },
            CircleAct::RemoveMachine {
                machine_id: "a".into(),
            },
            CircleAct::RemoveDevice { id: "b".into() },
            CircleAct::Leave,
        ] {
            let id = act_id(&act);
            assert_eq!(act_of(id.strip_prefix("circle:").unwrap()), act);
        }
    }

    fn uses(known: &Known) -> Vec<&str> {
        known.uses.iter().map(|used| &*used.machine).collect()
    }

    #[test]
    fn a_device_is_one_whatever_each_machine_calls_it() {
        let this = DeviceInfo {
            this: true,
            ..device("laptop", Some("me"), 9)
        };
        let all = known_of(&[
            machine("b", 2, false, vec![device("iPhone 2", Some("p1"), 5)]),
            machine(
                "a",
                1,
                true,
                vec![
                    this,
                    device("iPhone", Some("p1"), 1),
                    device("iPhone 2", Some("p2"), 2),
                ],
            ),
        ]);
        let listed: Vec<(&str, Vec<&str>)> = all.iter().map(|k| (&*k.name, uses(k))).collect();
        assert_eq!(
            listed,
            [
                ("B", vec![]),
                ("iPhone", vec!["a", "b"]),
                ("iPhone 2", vec!["a"]),
            ]
        );
        assert_eq!(all[1].last_seen, Some(5));
    }

    #[test]
    fn a_computer_that_works_both_ways_is_one_row() {
        let studio = |name: &str| DeviceInfo {
            kind: DeviceKind::Computer,
            machine: Some(hex::encode(&[2; 32])),
            ..device(name, Some("s"), 1)
        };
        let own = DeviceInfo {
            machine: Some(hex::encode(&[1; 32])),
            ..device("another app here", Some("x"), 1)
        };
        let machines = [
            machine("a", 1, true, vec![studio("studio"), own]),
            machine("b", 2, false, vec![]),
        ];
        let all = known_of(&machines);
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].machine.as_deref(), uses(&all[0])),
            (Some("b"), vec!["a"])
        );
        assert_eq!(
            all[0].may(true),
            "Its sessions show here · May use this computer"
        );
        // Another machine that only has the name is not it.
        let named = [
            machine("a", 1, true, vec![device("B", None, 1)]),
            machine("b", 2, false, vec![]),
        ];
        assert_eq!(known_of(&named).len(), 2);
    }

    #[test]
    fn hubs_that_only_know_names_are_told_apart_by_them() {
        let all = known_of(&[
            machine("a", 1, true, vec![device("iPhone", None, 1)]),
            machine(
                "b",
                2,
                false,
                vec![device("iPhone", None, 5), device("iPad", None, 2)],
            ),
        ]);
        let phones: Vec<(&str, Vec<&str>)> = all[1..].iter().map(|k| (&*k.name, uses(k))).collect();
        assert_eq!(phones, [("iPhone", vec!["a", "b"]), ("iPad", vec!["b"])]);
    }
}
