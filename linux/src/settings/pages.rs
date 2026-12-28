//! What the pages of the settings and the first start have in common: the
//! rows, from the desk's settings and the app's own, and what they do.

use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use mphant_client::awake::AwakeRow;
use mphant_desk::{Desk, HarnessRow, ImportSheet, Setting, SettingKind, SettingValue, ThemeChoice};
use mphant_protocol::AwakeWhen;

use super::devices;
use crate::app::{App, SettingsPage};
use crate::form::{Act, Control, Form, Row, Section};
use crate::l10n::{japanese, tr};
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
    // The desktop has a monospaced font of the user's choice.
    let is_the_desktops =
        !setting.set && matches!(&*setting.key, "appearance.font" | "appearance.font_size");
    let detail = match (&setting.problem, &setting.kind) {
        (Some(problem), _) => problem.as_str(),
        (None, SettingKind::Sound) => &setting.shown,
        (None, _) if is_the_desktops => tr("From the desktop", "デスクトップの設定"),
        (None, _) => &setting.detail,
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
                "Put the configuration file right to change these",
                "設定ファイルを直すと、ここで変更できます",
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

/// An agent of a machine, with what it needs.
fn agent(machine: &str, agent: &HarnessRow) -> Row {
    let control = match (&agent.action, &agent.account) {
        (Some(action), _) => Control::Button(action.clone()),
        (None, Some(account)) => Control::Says(account.clone()),
        (None, None) => Control::None,
    };
    Row::new(
        &format!("agent:{machine}:{}", agent.name),
        &agent.icon,
        &agent.title,
        &agent.detail,
        control,
    )
}

/// The agents of every machine that can be worked from here, in the desk's
/// groups.
pub fn agents(app: &App) -> Vec<Section> {
    let state = app.state.borrow();
    let mut sections = Vec::new();
    for machine in &state.machines {
        if !machine.connected() || !machine.control {
            continue;
        }
        let name = machine.name();
        let agents = app.harnesses(&machine.id);
        if agents.is_empty() {
            sections.push(Section::new(&name, usual_agents()));
        }
        for group in agents.chunk_by(|a, b| a.group == b.group) {
            sections.push(Section::new(
                &format!("{name} · {}", group[0].group),
                group.iter().map(|one| agent(&machine.id, one)).collect(),
            ));
        }
    }
    sections
}

/// The agents of this computer.
pub fn agents_here(app: &App) -> Vec<Row> {
    let state = app.state.borrow();
    match state.machines.iter().find(|m| m.is_local()) {
        Some(here) => within_reach(&here.id, &app.harnesses(&here.id)),
        None => usual_agents(),
    }
}

/// The agents of a machine that can be used, or be made so from here.
fn within_reach(machine: &str, agents: &[HarnessRow]) -> Vec<Row> {
    if agents.is_empty() {
        return usual_agents();
    }
    let agents = agents.iter().filter(|a| a.ready || a.set_up.is_some());
    agents.map(|one| agent(machine, one)).collect()
}

/// What stands there until a hub has told of its agents, without a word of
/// how they are.
fn usual_agents() -> Vec<Row> {
    [
        ("claude", "Claude Code"),
        ("codex", "Codex"),
        ("omp", "omp"),
        ("pi", "pi"),
        ("opencode", "opencode"),
        ("grok", "Grok Build"),
        ("agy", "Antigravity"),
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
            ConnState::Connected if detail.is_empty() && machine.sessions.is_empty() => {
                (machine.name(), false)
            }
            ConnState::Connected if detail.is_empty() => {
                let sessions = devices::sessions(machine.sessions.len());
                (format!("{} · {sessions}", machine.name()), false)
            }
            ConnState::Connected => (detail.to_owned(), false),
            ConnState::Connecting => (tr("Connecting…", "接続中…").to_owned(), false),
            _ => (
                machine.needs().unwrap_or_else(|| machine.reconnecting()),
                true,
            ),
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

/// When its hub keeps this computer awake, once it has said so.
fn stays_awake(app: &App) -> Option<Row> {
    let state = app.state.borrow();
    let own = state.machines.iter().find(|m| m.is_local())?;
    let awake = own.awake.filter(|_| own.connected())?;
    let row = AwakeRow::of(awake, japanese());
    let choices = row.choices.into_iter();
    let options = choices.map(|(when, title)| (awake_value(when).to_owned(), title));
    Some(Row::new(
        "awake",
        "clock",
        &row.title,
        &row.detail,
        Control::Choice {
            options: options.collect(),
            chosen: awake_value(awake.when).to_owned(),
        },
    ))
}

fn awake_value(when: AwakeWhen) -> &'static str {
    match when {
        AwakeWhen::Agents => "agents",
        AwakeWhen::PluggedIn => "plugged-in",
        AwakeWhen::Never => "never",
        AwakeWhen::Unknown => "",
    }
}

/// The choice after an act, if it is another.
fn chosen_awake(act: &Act, now: AwakeWhen) -> Option<AwakeWhen> {
    let all = [AwakeWhen::Agents, AwakeWhen::PluggedIn, AwakeWhen::Never];
    let at = all.iter().position(|when| *when == now).unwrap_or(0);
    let to = match act {
        Act::Choose(value) => all.into_iter().find(|when| awake_value(*when) == value)?,
        Act::Step(by) if *by < 0 => all[at.saturating_sub(1)],
        Act::Step(_) => all[(at + 1).min(all.len() - 1)],
        Act::Go => all[(at + 1) % all.len()],
        _ => return None,
    };
    (to != now).then_some(to)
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

/// The way to another terminal's look, and back from it.
pub fn import_rows(app: &App) -> Vec<Row> {
    let mut rows = vec![Row::new(
        "run:app.import",
        "download",
        tr(
            "Import from another terminal",
            "ほかのターミナルから取り込む",
        ),
        tr(
            "Colours, font and keys, from Ghostty, kitty, Ptyxis and others",
            "Ghostty、kitty、Ptyxisなどの配色・フォント・キー",
        ),
        Control::Button(tr("Import…", "取り込む…").into()),
    )];
    rows.extend(app.import_to_undo().map(|source| {
        let title = tr("Imported from {}", "{}から取り込みました");
        Row::new(
            "import:undo",
            "undo-2",
            &title.replace("{}", &source),
            "",
            Control::Button(tr("Undo", "元に戻す").into()),
        )
    }));
    rows
}

/// What the first start offers of another terminal's, once one was found.
pub fn import_offer(app: &App) -> Option<Row> {
    let offer = app.import_offer()?;
    Some(Row::new(
        "import:offer",
        "download",
        &offer.title,
        &offer.detail,
        Control::Button(tr("Import…", "取り込む…").into()),
    ))
}

/// The row of an import that does it, which has the keyboard at first.
pub const IMPORT: &str = "import:take";

/// What an import would bring, each with a switch.
pub fn import(sheet: &ImportSheet) -> Vec<Section> {
    let rows = sheet.rows.iter().map(|row| Row {
        swatches: row.swatches.clone(),
        ..Row::new(
            &format!("part:{}", row.id),
            &row.icon,
            &row.title,
            &row.detail,
            Control::Switch(row.on),
        )
    });
    let take = Row::new(
        IMPORT,
        "download",
        &sheet.button,
        "",
        Control::Keys("⏎".into()),
    );
    vec![
        Section {
            note: sheet.stays.clone(),
            ..Section::new(&sheet.from, rows.collect())
        },
        Section::new("", vec![take]),
    ]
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
                "このパソコンの通知の設定です。ほかのデバイスはそれぞれの設定を使います。",
            )
        } else {
            tr(
                "Turn notifications on for this computer in Permissions.",
                "「権限」でこのパソコンの通知をオンにできます。",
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
    here.extend(stays_awake(app));
    here.extend(at_login(app));
    let state = app.state.borrow();
    if let Some(own) = state.machines.iter().find(|machine| machine.is_local()) {
        here.push(Row::new(
            "reach",
            "waypoints",
            super::reach::title(),
            &super::reach::detail(app),
            Control::Leads(String::new()),
        ));
        here.push(devices::diagnostics(&format!("doctor:{}", own.id)));
    }
    here.extend(devices::circle_rows(app.circle_rows(None, None)));
    vec![
        Section::new(tr("This computer", "このパソコン"), here),
        devices::section(&app.known_devices(&state.machines), &state.machines),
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
        "awake" => {
            let now = {
                let state = app.state.borrow();
                let own = state.machines.iter().find(|m| m.is_local());
                own.and_then(|m| m.awake)
            };
            if let Some(when) = now.and_then(|now| chosen_awake(act, now.when)) {
                app.load_awake(Some(when));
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
        "part" => {
            let sheet = app.import_sheet();
            let row = sheet.and_then(|sheet| sheet.rows.into_iter().find(|row| row.id == rest));
            if let Some(on) = row.and_then(|row| wants(act, row.on)) {
                app.turn_import(rest, on);
            }
        }
        "import" if *act == Act::Go => match rest {
            "take" => {
                app.change(Desk::take_import);
                app.close_settings();
            }
            "undo" => app.change(Desk::take_import_back),
            _ => app.change(Desk::take_import_offer),
        },
        "newest" if *act == Act::Go => app.go_on_updating(),
        "check-daily" => {
            let now = !app.state.borrow().updates.off;
            if let Some(on) = wants(act, now) {
                app.check_daily(on);
            }
        }
        "reach" => app.open_settings(SettingsPage::Reach),
        "step" if *act == Act::Go => super::reach::help(app, rest),
        "known" => app.open_settings(SettingsPage::Device(rest.to_owned())),
        "add" => add(app, form),
        "circle" if *act == Act::Go => sheets::for_all(app, &devices::act_of(rest)),
        "doctor" if *act == Act::Go => app.diagnose(rest),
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
    }
}

/// The colours. The whole app wears those the cursor is on, until one is
/// taken or the list left.
fn themes(app: &Rc<App>, at: &gtk::Widget, key: &str, choices: &[ThemeChoice], now: &SettingValue) {
    let dark = adw::StyleManager::default().is_dark();
    let items: Vec<Item> = choices
        .iter()
        .map(|choice| {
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
                apart: choice.apart,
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
            icon: Some("smartphone".into()),
            keys: app.keys_of(commands[0]),
            ..Item::default()
        },
        Item {
            title: tr("Its sessions show here", "セッションをここに表示").into(),
            icon: Some("server".into()),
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

#[cfg(test)]
mod tests {
    use mphant_desk::SetUpStep;

    use super::*;

    #[test]
    fn the_first_start_lists_what_can_be_used_or_set_up() {
        let row = |name: &str, ready, set_up| HarnessRow {
            name: name.into(),
            ready,
            set_up,
            ..HarnessRow::default()
        };
        let agents = [
            row("claude", true, None),
            row("codex", false, Some(SetUpStep::Install)),
            row("gemini", false, None),
        ];
        let ids = |rows: Vec<Row>| rows.into_iter().map(|row| row.id).collect::<Vec<_>>();
        let listed = ids(within_reach("m", &agents));
        assert_eq!(listed, ["agent:m:claude", "agent:m:codex"]);
        // The hub has not said yet.
        assert_eq!(ids(within_reach("m", &[])), ids(usual_agents()));
    }

    #[test]
    fn the_choices_to_stay_awake_are_gone_through_by_the_keys() {
        use AwakeWhen::{Agents, Never, PluggedIn};
        assert_eq!(chosen_awake(&Act::Step(1), Agents), Some(PluggedIn));
        assert_eq!(chosen_awake(&Act::Step(1), Never), None);
        assert_eq!(chosen_awake(&Act::Step(-1), Agents), None);
        assert_eq!(chosen_awake(&Act::Go, Never), Some(Agents));
        let never = Act::Choose("never".into());
        assert_eq!(chosen_awake(&never, Agents), Some(Never));
        assert_eq!(chosen_awake(&never, Never), None);
    }
}
