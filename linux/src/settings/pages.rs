//! What the pages of the settings and the first start have in common: the
//! rows, from the desk's settings and the app's own, and what they do.

use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use mphant_desk::{Setting, SettingKind, SettingValue, ThemeChoice};
use mphant_protocol::{AgentAccount, Harness, SetUpStep};

use super::devices;
use crate::app::{App, SettingsPage};
use crate::form::{Act, Control, Form, Row, Section};
use crate::l10n::tr;
use crate::list::{self, Chose, Item};
use crate::model::{ConnState, Machine};
use crate::{config, host, sheets, sound};

/// The desk's groups of a page. GTK cannot blur what is behind a window, so
/// that setting has no row here.
pub fn of_the_desk(app: &App, page: &str) -> Vec<Section> {
    let settings = app.settings();
    let broken = settings.broken.is_some();
    let page = settings.pages.into_iter().find(|known| known.id == page);
    let groups = page.map(|page| page.groups).unwrap_or_default();
    groups
        .into_iter()
        .map(|group| {
            let rows = group.rows.iter();
            let rows = rows.filter(|row| row.key != "appearance.blur");
            Section::new(
                &group.title,
                rows.map(|setting| Row {
                    quiet: broken,
                    ..row(app, setting)
                })
                .collect(),
            )
        })
        .collect()
}

/// One setting of the desk's, wherever its page is.
pub fn setting(app: &App, key: &str) -> Option<Row> {
    let settings = app.settings();
    let mut rows = settings
        .pages
        .iter()
        .flat_map(|page| &page.groups)
        .flat_map(|group| &group.rows);
    rows.find(|row| row.key == key).map(|found| row(app, found))
}

fn row(app: &App, setting: &Setting) -> Row {
    let text = |value: &SettingValue| match value {
        SettingValue::Text(text) => text.clone(),
        _ => String::new(),
    };
    let number = |value: &SettingValue| match value {
        SettingValue::Number(number) => *number,
        _ => 0.0,
    };
    let control = match &setting.kind {
        SettingKind::Switch => Control::Switch(setting.value == SettingValue::Bool(true)),
        SettingKind::Choice { choices } => {
            let options = choices.iter();
            let options = options.map(|c| (c.value.clone(), c.title.clone()));
            Control::Choice {
                options: options.collect(),
                chosen: text(&setting.value),
            }
        }
        SettingKind::Slider { min, max, step } => Control::Slider {
            min: *min,
            max: *max,
            step: *step,
            value: number(&setting.value),
            shown: setting.shown.clone(),
        },
        SettingKind::Number { .. } => Control::Stepper(setting.shown.clone()),
        SettingKind::Font | SettingKind::Theme { .. } => Control::Menu(setting.shown.clone()),
        SettingKind::Key => Control::Key {
            shown: match setting.shown.as_str() {
                "␣" => tr("Space", "スペース").to_owned(),
                shown => shown.to_owned(),
            },
            awaited: app.awaits(&setting.key),
        },
        SettingKind::Sound => Control::Sound(setting.value != SettingValue::Nothing),
    };
    // Without Ghostty's the desktop's monospaced font counts.
    let source = setting.source.as_deref().map(|source| {
        if app.is_the_desktops(&setting.key) {
            tr("From the desktop", "デスクトップの設定")
        } else {
            source
        }
    });
    let detail = match (&setting.problem, &setting.kind) {
        (Some(problem), _) => problem.as_str(),
        (None, SettingKind::Sound) => &setting.shown,
        (None, _) => source.unwrap_or(&setting.detail),
    };
    Row {
        wrong: setting.problem.is_some(),
        reset: Some(setting.set),
        ..Row::new(
            &format!("set:{}", setting.key),
            &setting.icon,
            &setting.title,
            detail,
            control,
        )
    }
}

/// That nothing can be changed, and the way to put it right.
pub fn broken(app: &App) -> Option<Section> {
    let why = app.settings().broken?;
    let row = Row {
        wrong: true,
        ..Row::new(
            "config",
            "circle-alert",
            tr(
                "Until the configuration file is put right, nothing can be changed here",
                "設定ファイルを直すまで、ここでは変更できません",
            ),
            &why,
            Control::Button(tr("Open", "開く").into()),
        )
    };
    Some(Section::new("", vec![row]))
}

pub fn general(app: &App) -> Vec<Section> {
    let mut rows = vec![Row::new(
        "config",
        "file-text",
        tr(
            "Colours, keys, agents and sounds",
            "配色、キー、エージェント、通知音",
        ),
        &config::path().to_string_lossy(),
        Control::Button(tr("Open", "開く").into()),
    )];
    if app.settings().broken.is_none() {
        let state = app.state.borrow();
        rows.extend(state.problems.iter().map(|problem| Row {
            wrong: true,
            ..Row::new("problem", "circle-alert", problem, "", Control::None)
        }));
    }
    vec![Section::new(tr("Configuration file", "設定ファイル"), rows)]
}

/// The agents of a machine, with what each needs.
fn agents_of(machine: &str, agents: &[Harness]) -> Vec<Row> {
    let row = |agent: &Harness| {
        let sign_in = agent.steps.contains(&SetUpStep::SignIn);
        let install = agent.steps.contains(&SetUpStep::Install);
        let version = agent.version.clone().unwrap_or_default();
        let button = |title: &str, can: bool| {
            if can {
                Control::Button(title.into())
            } else {
                Control::None
            }
        };
        let (detail, control) = match &agent.account {
            _ if !agent.installed => (
                tr("Not installed", "未インストール").to_owned(),
                button(tr("Install", "インストール"), install),
            ),
            AgentAccount::SignedOut => {
                let out = tr("Not signed in", "未サインイン");
                let both = [version.as_str(), out];
                let both: Vec<&str> = both.into_iter().filter(|part| !part.is_empty()).collect();
                (
                    both.join(" · "),
                    button(tr("Sign in", "サインイン"), sign_in),
                )
            }
            AgentAccount::SignedIn { with } => (version, Control::Says(with.clone())),
            AgentAccount::Unknown => (version, Control::None),
        };
        Row {
            quiet: agent.installed
                && agent.version.is_none()
                && agent.account == AgentAccount::Unknown,
            ..Row::new(
                &format!("agent:{machine}:{}", agent.name),
                &mphant_desk::icon::agent(Some(&agent.name)),
                &agent.title,
                &detail,
                control,
            )
        }
    };
    agents.iter().map(row).collect()
}

/// The agents of every machine that has told of them.
pub fn agents(machines: &[Machine]) -> Vec<Section> {
    let told = machines.iter().filter(|m| m.connected() && m.control);
    told.filter_map(|machine| {
        let agents = machine.agents.as_ref()?;
        let name = machine.name();
        Some(Section::new(
            &tr(format!("On {name}"), name.clone()),
            agents_of(&machine.id, agents),
        ))
    })
    .collect()
}

/// The agents of this computer. Before its hub runs they stand there without
/// a word of how they are.
pub fn agents_here(machines: &[Machine]) -> Vec<Row> {
    let here = machines.iter().find(|m| m.is_local());
    if let Some((here, agents)) = here.and_then(|m| Some((m, m.agents.as_ref()?))) {
        return agents_of(&here.id, agents);
    }
    [
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("omp", "omp"),
        ("opencode", "opencode"),
        ("grok", "Grok Build"),
    ]
    .map(|(name, title)| Row {
        quiet: true,
        ..Row::new(
            &format!("agent::{name}"),
            &mphant_desk::icon::agent(Some(name)),
            title,
            "",
            Control::None,
        )
    })
    .into()
}

/// Whether agents run on this computer: its hub.
pub fn here(app: &App, detail: &str) -> Row {
    let state = app.state.borrow();
    let machine = state.machines.iter().find(|m| m.is_local());
    let (detail, wrong) = match (&state.here.problem, machine) {
        _ if state.here.setting_up => (tr("Setting up…", "準備中…").to_owned(), false),
        (Some(why), _) => (why.clone(), true),
        (None, Some(machine)) => match &machine.state {
            ConnState::Connected if detail.is_empty() => {
                let sessions = devices::sessions(machine.sessions.len());
                (format!("{} · {sessions}", machine.name()), false)
            }
            ConnState::Connected => (detail.to_owned(), false),
            ConnState::Connecting => (tr("Connecting…", "接続中…").to_owned(), false),
            _ => (machine.no_answer(), true),
        },
        (None, None) => (
            tr(
                "They go on when Miniphant is closed",
                "Miniphantを閉じても動き続けます",
            )
            .to_owned(),
            false,
        ),
    };
    Row {
        wrong,
        ..Row::new(
            "here",
            "laptop",
            tr(
                "Run agents on this computer",
                "このパソコンでエージェントを動かす",
            ),
            &detail,
            Control::Switch(machine.is_some() || state.here.setting_up),
        )
    }
}

fn at_login(app: &App) -> Option<Row> {
    let on = app.state.borrow().here.at_login?;
    Some(Row::new(
        "login",
        "power",
        tr("Start at login", "ログイン時に起動"),
        tr(
            "The sessions are there again after a restart",
            "再起動後もセッションが戻ります",
        ),
        Control::Switch(on),
    ))
}

pub fn notifications_row(app: &App) -> Row {
    Row::new(
        "notify",
        "bell",
        tr("Notifications", "通知"),
        tr(
            "When an agent waits for you or is done",
            "回答待ちと完了をお知らせします",
        ),
        Control::Switch(app.state.borrow().tells.on),
    )
}

pub fn nearby_row(app: &App) -> Row {
    Row::new(
        "nearby",
        "radio",
        tr("Find devices nearby", "近くのデバイスを探す"),
        tr(
            "Computers on the same network see each other and may ask to connect",
            "同じネットワークのパソコンと互いに見つけ、接続を求められます",
        ),
        Control::Switch(!app.state.borrow().hidden),
    )
}

pub fn permissions(app: &App) -> Vec<Section> {
    let rows = [
        Some(notifications_row(app)),
        Some(nearby_row(app)),
        at_login(app),
    ];
    vec![Section::new(
        tr("This computer", "このパソコン"),
        rows.into_iter().flatten().collect(),
    )]
}

/// What the notifications are about; the sounds are the desk's.
pub fn tells(app: &App) -> Section {
    let state = app.state.borrow();
    let tells = &state.tells;
    let row = |id, icon, title, detail, on| Row {
        quiet: !tells.on,
        ..Row::new(id, icon, title, detail, Control::Switch(on && tells.on))
    };
    Section {
        note: if tells.on {
            tr(
                "These switches are for this computer; your other devices keep their own.",
                "この設定はこのパソコンのみに適用されます。他のデバイスの設定は変わりません。",
            )
        } else {
            tr(
                "Notifications are off for this computer, in Permissions.",
                "このパソコンの通知は「権限」でオフになっています。",
            )
        }
        .into(),
        ..Section::new(
            tr("Tell me about", "通知する項目"),
            vec![
                row(
                    "tell:waiting",
                    "bell-ring",
                    tr("Sessions waiting for you", "回答待ちのセッション"),
                    tr(
                        "An agent needs your answer.",
                        "エージェントが回答を待っています。",
                    ),
                    tells.waiting,
                ),
                row(
                    "tell:finished",
                    "circle-check",
                    tr("Sessions that finished", "完了したセッション"),
                    tr(
                        "An agent finished its work.",
                        "エージェントが作業を終えました。",
                    ),
                    tells.finished,
                ),
                row(
                    "tell:notices",
                    "info",
                    tr("Notices", "お知らせ"),
                    tr(
                        "Something an agent or a device wants you to see now.",
                        "エージェントやほかのデバイスが今すぐ伝えたいことです。",
                    ),
                    tells.notices,
                ),
            ],
        )
    }
}

pub fn devices(app: &App) -> Vec<Section> {
    let mut here = vec![self::here(app, "")];
    here.extend(at_login(app));
    let state = app.state.borrow();
    if state.machines.iter().any(Machine::is_local) {
        here.push(Row::new(
            "relay",
            "waypoints",
            tr("How it is reached", "接続方法"),
            &super::relay::detail(state.here.relay.as_ref()),
            Control::Leads(String::new()),
        ));
    }
    vec![
        Section::new(tr("This computer", "このパソコン"), here),
        devices::section(&devices::known(&state.machines), &state.machines),
    ]
}

/// Whether a switch is to be on after an act.
fn wants(act: &Act, now: bool) -> Option<bool> {
    match act {
        Act::Go => Some(!now),
        Act::Step(by) => Some(*by > 0),
        Act::Switch(on) => Some(*on),
        _ => None,
    }
    .filter(|on| *on != now)
}

/// Does what the user did with a row that stands on several pages. `form`
/// shows it.
pub fn act(app: &Rc<App>, form: &Rc<Form>, id: &str, act: &Act) {
    let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
    match kind {
        "set" => change(app, form, rest, act),
        "config" => app.open_config(),
        "agent" => {
            let Some((machine, agent)) = rest.split_once(':') else {
                return;
            };
            if *act == Act::Go {
                app.set_up_agent(machine, agent);
            }
        }
        "here" => {
            let (is_on, sets_up) = {
                let state = app.state.borrow();
                let is_on = state.machines.iter().any(Machine::is_local);
                (is_on, state.here.setting_up)
            };
            match wants(act, is_on) {
                Some(true) if !sets_up => app.set_up_here(),
                Some(false) => {
                    sheets::stop_here(app);
                    // Not off yet.
                    app.changed();
                }
                _ => {}
            }
        }
        "login" => {
            let now = app.state.borrow().here.at_login;
            if let Some(on) = now.and_then(|now| wants(act, now)) {
                app.start_at_login(on);
            }
        }
        "notify" | "tell" => {
            let mut tells = app.state.borrow().tells.clone();
            let which = match rest {
                "waiting" => &mut tells.waiting,
                "finished" => &mut tells.finished,
                "notices" => &mut tells.notices,
                _ => &mut tells.on,
            };
            if let Some(on) = wants(act, *which) {
                *which = on;
                app.set_tells(tells);
            }
        }
        "nearby" => {
            let hidden = app.state.borrow().hidden;
            if let Some(on) = wants(act, !hidden) {
                app.set_hidden(!on);
            }
        }
        "relay" => app.open_settings(SettingsPage::Relay),
        "known" => app.open_settings(SettingsPage::Device(rest.to_owned())),
        "add" => add(app, form),
        "run" if *act == Act::Go => {
            app.close_settings();
            app.run(rest);
        }
        _ => {}
    }
}

fn change(app: &Rc<App>, form: &Rc<Form>, key: &str, act: &Act) {
    let Some(setting) = app.setting(key) else {
        return;
    };
    if app.settings().broken.is_some() {
        return;
    }
    let own = key.to_owned();
    match act {
        Act::Reset => app.change(|desk| desk.reset_setting(&own)),
        Act::Step(by) => app.change(|desk| desk.step_setting(&own, *by)),
        Act::Switch(on) => app.change(|desk| desk.set_setting(&own, SettingValue::Bool(*on))),
        Act::Number(to) => app.change(|desk| desk.set_setting(&own, SettingValue::Number(*to))),
        Act::Choose(to) => {
            app.change(|desk| desk.set_setting(&own, SettingValue::Text(to.clone())));
        }
        Act::Play => {
            if let SettingValue::Text(path) = &setting.value {
                sound::play(path);
            }
        }
        Act::Go => match &setting.kind {
            SettingKind::Switch => {
                let on = setting.value == SettingValue::Bool(true);
                app.change(|desk| desk.set_setting(&own, SettingValue::Bool(!on)));
            }
            SettingKind::Choice { .. } => app.change(|desk| desk.step_setting(&own, 1)),
            SettingKind::Slider { .. } | SettingKind::Number { .. } => {}
            SettingKind::Theme { choices } => {
                if let Some(at) = form.control(&format!("set:{key}")) {
                    themes(app, &at, key, choices, &setting.value);
                }
            }
            SettingKind::Font => {
                if let Some(at) = form.control(&format!("set:{key}")) {
                    fonts(app, &at, key, &setting.value);
                }
            }
            SettingKind::Key => app.await_key(key),
            SettingKind::Sound => choose_sound(app, key),
        },
        Act::Relay(..) => {}
    }
}

/// The colours. The whole app wears those the cursor is on, until one is
/// taken or the list left.
fn themes(app: &Rc<App>, at: &gtk::Widget, key: &str, choices: &[ThemeChoice], now: &SettingValue) {
    let dark = adw::StyleManager::default().is_dark();
    let items: Vec<Item> = choices
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            let (wanted, other) = if dark {
                (&choice.dark, &choice.light)
            } else {
                (&choice.light, &choice.dark)
            };
            Item {
                title: choice.name.clone(),
                detail: match (&choice.light, &choice.dark) {
                    (None, _) => tr("Dark only", "ダークのみ"),
                    (_, None) => tr("Light only", "ライトのみ"),
                    _ => "",
                }
                .into(),
                swatch: wanted.clone().or_else(|| other.clone()),
                // Under the terminal's and the app's own.
                apart: index == 2,
                ..Item::default()
            }
        })
        .collect();
    let values: Vec<String> = choices.iter().map(|choice| choice.value.clone()).collect();
    let chosen = values
        .iter()
        .position(|value| *now == SettingValue::Text(value.clone()));
    app.show_true_colours(true);
    let (weak, key) = (Rc::downgrade(app), key.to_owned());
    list::open(at, &items, chosen.unwrap_or(0), 304, move |chose| {
        let Some(app) = weak.upgrade() else { return };
        let value = |at: usize| SettingValue::Text(values[at].clone());
        match chose {
            Chose::Moved(at) => return app.preview(&key, Some(value(at))),
            Chose::Took(at) => app.change(|desk| desk.set_setting(&key, value(at))),
            Chose::Left => app.preview(&key, None),
        }
        app.show_true_colours(false);
    });
}

fn fonts(app: &Rc<App>, at: &gtk::Widget, key: &str, now: &SettingValue) {
    let families = at.pango_context().list_families();
    let families = families.iter().filter(|family| family.is_monospace());
    let mut names: Vec<String> = families.map(|family| family.name().into()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    let default = Item {
        title: tr("Default", "デフォルト").into(),
        ..Item::default()
    };
    let rows = names.iter().enumerate().map(|(index, name)| Item {
        title: name.clone(),
        apart: index == 0,
        ..Item::default()
    });
    let items: Vec<Item> = std::iter::once(default).chain(rows).collect();
    let chosen = names
        .iter()
        .position(|name| *now == SettingValue::Text(name.clone()));
    let (weak, key) = (Rc::downgrade(app), key.to_owned());
    let at_now = chosen.map_or(0, |at| at + 1);
    list::open(at, &items, at_now, 304, move |chose| {
        if let (Some(app), Chose::Took(at)) = (weak.upgrade(), chose) {
            app.change(|desk| match at.checked_sub(1) {
                Some(at) => desk.set_setting(&key, SettingValue::Text(names[at].clone())),
                None => desk.reset_setting(&key),
            });
        }
    });
}

fn choose_sound(app: &Rc<App>, key: &str) {
    let filter = gtk::FileFilter::new();
    filter.add_mime_type("audio/*");
    let dialog = gtk::FileDialog::builder()
        .title(tr("Choose a sound", "通知音を選択"))
        .accept_label(tr("Choose", "選択"))
        .default_filter(&filter)
        .build();
    let (weak, key) = (Rc::downgrade(app), key.to_owned());
    dialog.open(Some(&app.window), gio::Cancellable::NONE, move |chosen| {
        let path = chosen.ok().and_then(|file| file.path());
        if let (Some(app), Some(path)) = (weak.upgrade(), path) {
            let value = SettingValue::Text(host::shorten(&path));
            app.change(|desk| desk.set_setting(&key, value));
            if let Some(SettingValue::Text(path)) = app.setting(&key).map(|set| set.value) {
                sound::play(&path);
            }
        }
    });
}

/// A device can be added in two ways.
fn add(app: &Rc<App>, form: &Rc<Form>) {
    let Some(at) = form.control("add") else {
        return;
    };
    let commands = ["device.add", "machine.add"];
    let items = [
        Item {
            title: tr("It uses this computer", "このパソコンにつなぐ").into(),
            icon: Some("smartphone"),
            keys: app.keys_of(commands[0]),
            ..Item::default()
        },
        Item {
            title: tr("Its sessions show here", "セッションをここに表示").into(),
            icon: Some("server"),
            keys: app.keys_of(commands[1]),
            ..Item::default()
        },
    ];
    let weak = Rc::downgrade(app);
    list::open(&at, &items, 0, 304, move |chose| {
        if let (Some(app), Chose::Took(at)) = (weak.upgrade(), chose) {
            app.close_settings();
            app.run(commands[at]);
        }
    });
}
