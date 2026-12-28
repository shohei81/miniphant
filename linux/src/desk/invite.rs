//! The sheet that lets a phone or another computer in: a code to scan, what
//! the device may do and which machines it gets, then what came of it.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use mphant_desk::anywhere::{app_page, invited_from};
use mphant_desk::code::{code_module, code_tile};
use mphant_desk::{InviteQuestion, InviteState, InvitedMachine, InvitedState, SheetAction};
use mphant_protocol::login::Invitation;

use super::Callback;
use super::icon::{self, Icon};
use crate::l10n::tr;
use crate::widgets::{self, Pill};

pub struct InviteSheet {
    /// Covers the window; hidden while there is no sheet.
    pub root: gtk::Box,
    body: gtk::Box,
    shown: RefCell<Option<mphant_desk::InviteSheet>>,
    /// The last code, which stays on show, faded, once it is out of date.
    last: RefCell<String>,
    /// The height of the window it is laid out for.
    room: Cell<i32>,
    on_act: std::rc::Rc<Callback<dyn Fn(Option<SheetAction>)>>,
}

impl InviteSheet {
    pub fn new() -> Self {
        let root = widgets::vbox(0);
        root.add_css_class("scrim");
        root.set_visible(false);
        let body = widgets::vbox(0);
        body.add_css_class("invite");
        body.set_accessible_role(gtk::AccessibleRole::Dialog);
        let scroller = gtk::ScrolledWindow::new();
        scroller.add_css_class("invite-sheet");
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_halign(gtk::Align::Center);
        scroller.set_valign(gtk::Align::Center);
        scroller.set_vexpand(true);
        scroller.set_overflow(gtk::Overflow::Hidden);
        scroller.set_child(Some(&body));
        root.append(&scroller);
        let sheet = Self {
            root,
            body,
            shown: RefCell::new(None),
            last: RefCell::default(),
            room: Cell::new(0),
            on_act: std::rc::Rc::default(),
        };
        super::on_ground(&sheet.root, scroller.upcast_ref(), {
            let act = sheet.on_act.clone();
            move || {
                if let Some(act) = &*act.borrow() {
                    act(None);
                }
            }
        });
        sheet
    }

    /// A button was pressed, or none and the click was beside the sheet.
    pub fn on_act(&self, action: impl Fn(Option<SheetAction>) + 'static) {
        *self.on_act.borrow_mut() = Some(Box::new(action));
    }

    /// `is_here`: the code leads to this computer. `room` is the height of the
    /// window.
    pub fn show(&self, sheet: Option<&mphant_desk::InviteSheet>, is_here: bool, room: i32) {
        let before = self.room.replace(room);
        let same_room = sheet.is_none() || height(before) == height(room);
        if same_room && self.shown.borrow().as_ref() == sheet {
            return;
        }
        self.body.set_height_request(height(room));
        self.shown.replace(sheet.cloned());
        self.root.set_visible(sheet.is_some());
        widgets::clear(&self.body);
        let Some(sheet) = sheet else {
            self.last.take();
            return;
        };
        let title = if sheet.app {
            tr(
                "Get Miniphant on the phone",
                "スマートフォンにMiniphantを入れる",
            )
        } else {
            tr("Add a phone or computer", "スマートフォンやパソコンを追加")
        };
        widgets::name(&self.body, title);
        let head = widgets::hbox(8);
        head.add_css_class("invite-head");
        let heading = widgets::label(title, &["title"]);
        heading.set_accessible_role(gtk::AccessibleRole::Heading);
        heading.set_hexpand(true);
        head.append(&heading);
        let close = widgets::icon_button("x", tr("Close", "閉じる"));
        self.acts(&close, SheetAction::Close);
        head.append(&close);
        self.body.append(&head);
        match &sheet.state {
            InviteState::Connected {
                name,
                icon,
                machines,
                question,
                ..
            } => {
                self.connected(sheet.control, name, icon, machines);
                match question {
                    Some(question) => self.asks(question),
                    None => self.done(),
                }
            }
            _ if sheet.app => self.app_page(),
            _ => self.code(sheet, is_here),
        }
    }

    fn acts(&self, button: &gtk::Button, action: SheetAction) {
        button.set_focusable(false);
        let act = self.on_act.clone();
        button.connect_clicked(move |_| {
            // The button may go with it: not while it is still at work.
            let act = act.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(act) = &*act.borrow() {
                    act(Some(action));
                }
            });
        });
    }

    fn code(&self, sheet: &mphant_desk::InviteSheet, is_here: bool) {
        let (words, small) = match &sheet.state {
            InviteState::OutOfDate => (
                tr("Make a new code", "新しいコードを作成").to_owned(),
                tr(
                    "Each one works once, for 10 minutes",
                    "コードは10分間、1回だけ使えます",
                )
                .to_owned(),
            ),
            InviteState::Failed { problem } => (problem.clone(), String::new()),
            _ => (
                tr(
                    "Open Miniphant or the camera\non the phone and point it here.",
                    "スマートフォンのMiniphantかカメラで、\nこのコードを読み取ってください。",
                )
                .to_owned(),
                tr("Works once, for 10 minutes", "10分間、1回だけ使えます").to_owned(),
            ),
        };
        let tile = gtk::Overlay::new();
        tile.add_css_class("invite-code");
        tile.set_overflow(gtk::Overflow::Hidden);
        tile.set_halign(gtk::Align::Center);
        if let InviteState::Waiting { link, .. } = &sheet.state {
            self.last.replace(link.clone());
        }
        let code = self.large_code(&self.last.borrow());
        let is_open = matches!(sheet.state, InviteState::Waiting { .. });
        code.set_opacity(if is_open { 1.0 } else { 0.08 });
        tile.set_child(Some(&code));
        match &sheet.state {
            InviteState::Preparing => {
                let spinner = Icon::spinner();
                spinner.set_halign(gtk::Align::Center);
                spinner.set_valign(gtk::Align::Center);
                tile.add_overlay(&spinner);
            }
            InviteState::OutOfDate | InviteState::Failed { .. } => {
                let new = with_icon("refresh-cw", tr("New code", "新しいコード"));
                new.add_css_class("primary");
                new.set_halign(gtk::Align::Center);
                self.acts(&new, SheetAction::NewCode);
                tile.add_overlay(&new);
            }
            _ => {}
        }
        self.body.append(&tile);

        self.say(&words, &["body", "invite-say"]);
        if !small.is_empty() {
            self.say(&small, &["detail"]);
        }

        let group = widgets::vbox(0);
        group.add_css_class("group");
        group.add_css_class("invite-group");
        let get = widgets::small_pill(tr("Get the app", "アプリを入手"), Pill::Normal);
        self.acts(&get, SheetAction::App);
        group.append(&widgets::settings_row(
            "download",
            tr("No app on the phone yet?", "アプリがない場合"),
            "",
            Some(get.upcast_ref()),
        ));
        let title = tr("In the sessions", "セッションでできること");
        let (may, choices) = widgets::segments(
            title,
            &[tr("May type", "操作"), tr("Only watch", "表示のみ")],
        );
        choices[usize::from(!sheet.control)].set_active(true);
        for choice in &choices {
            choice.set_focusable(false);
        }
        let act = self.on_act.clone();
        // One of the two tells of both.
        choices[0].connect_toggled(move |_| {
            let act = act.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(act) = &*act.borrow() {
                    act(Some(SheetAction::Control));
                }
            });
        });
        group.append(&widgets::settings_row(
            "keyboard",
            title,
            "",
            Some(may.upcast_ref()),
        ));
        self.body.append(&group);

        if is_open {
            let copy = with_icon(
                "link",
                tr("Copy link for a computer", "パソコン用のリンクをコピー"),
            );
            copy.add_css_class("invite-copy");
            self.acts(&copy, SheetAction::CopyLink);
            self.body.append(&copy);
        }
        self.space();
        let foot = widgets::hbox(12);
        foot.add_css_class("invite-foot");
        let elsewhere = (!is_here).then_some(sheet.machine.as_str());
        let line = widgets::label(&way(&self.last.borrow(), elsewhere), &["detail"]);
        widgets::wrap(&line);
        line.set_hexpand(true);
        foot.append(&line);
        // The settings tell it of this computer only.
        if is_here {
            let more = gtk::Button::with_label(tr("Use from anywhere", "どこからでも使う"));
            more.add_css_class("link");
            more.set_valign(gtk::Align::Center);
            self.acts(&more, SheetAction::Reach);
            foot.append(&more);
        }
        self.body.append(&foot);
    }

    /// The page with the app, in the place of the code: there is never more than
    /// one to scan.
    fn app_page(&self) {
        let tile = gtk::Overlay::new();
        tile.add_css_class("invite-code");
        tile.set_overflow(gtk::Overflow::Hidden);
        tile.set_halign(gtk::Align::Center);
        tile.set_child(Some(&self.large_code(app_page(crate::l10n::japanese()))));
        self.body.append(&tile);
        self.say(
            tr(
                "Point the phone's camera here.\nIt opens the page with the app.",
                "スマートフォンのカメラでこのコードを読み取ると、\nアプリのページが開きます。",
            ),
            &["body", "invite-say"],
        );
        self.say(
            tr(
                "Install it there, then connect the phone.",
                "インストールしてから、接続に進みます。",
            ),
            &["detail"],
        );
        self.space();
        let next = tr("Connect the phone", "接続に進む");
        let next = super::connect::keyed(next, "⏎", Pill::Primary);
        self.acts(&next, SheetAction::App);
        self.body.append(&next);
    }

    fn say(&self, text: &str, classes: &[&str]) {
        let line = widgets::label(text, classes);
        widgets::wrap(&line);
        line.set_justify(gtk::Justification::Center);
        line.set_xalign(0.5);
        self.body.append(&line);
    }

    /// A QR code for a camera to read, as large as the window has room for.
    fn large_code(&self, text: &str) -> gtk::DrawingArea {
        let room = f64::from(height(self.room.get()) - BESIDE);
        code_of(text, |modules, scale| {
            code_tile(f64::from(TILE), room, modules, scale) as i32
        })
    }

    fn connected(&self, control: bool, name: &str, icon: &str, machines: &[InvitedMachine]) {
        let badge = super::badge(icon);
        badge.add_css_class("invite-badge");
        self.body.append(&badge);
        let line = |text: &str, classes: &[&str]| {
            let line = widgets::label(text, classes);
            widgets::wrap(&line);
            line.set_justify(gtk::Justification::Center);
            line.set_xalign(0.5);
            self.body.append(&line);
        };
        line(
            &tr(
                format!("{name} is connected"),
                format!("{name}を接続しました"),
            ),
            &["invite-done"],
        );
        line(
            if control {
                tr(
                    "It may type in the sessions of these machines.",
                    "次のマシンのセッションを操作できます。",
                )
            } else {
                tr(
                    "It may watch the sessions of these machines.",
                    "次のマシンのセッションを表示できます。",
                )
            },
            &["body", "detail"],
        );
        let group = widgets::vbox(0);
        group.add_css_class("group");
        group.add_css_class("invite-group");
        group.set_margin_top(14);
        for machine in machines {
            let sign = match machine.state {
                InvitedState::Added => Icon::new("check", icon::SMALL),
                InvitedState::Coming => Icon::spinner(),
                InvitedState::Missed => Icon::new("wifi-off", icon::SMALL),
            };
            super::set_class(&sign, "added", machine.state == InvitedState::Added);
            let detail = match machine.state {
                InvitedState::Missed => tr(
                    "Add it with a code of its own once it is on.",
                    "電源が入ったら、そのマシンのコードで追加できます。",
                ),
                _ if machine.here => tr("This computer", "このパソコン"),
                _ => "",
            };
            let sign = sign.upcast_ref();
            let row = widgets::settings_row(&machine.icon, &machine.name, detail, Some(sign));
            group.append(&row);
        }
        self.body.append(&group);
    }

    /// Whether the device is the user's, or gets the other machines: nothing is
    /// given before the user saw who came.
    fn asks(&self, question: &InviteQuestion) {
        let line = |text: &str, classes: &[&str]| {
            let line = widgets::label(text, classes);
            widgets::wrap(&line);
            line.set_justify(gtk::Justification::Center);
            line.set_xalign(0.5);
            self.body.append(&line);
        };
        self.space();
        line(&question.title, &["invite-question"]);
        line(&question.text, &["detail", "invite-names"]);
        self.buttons(
            (&question.no, SheetAction::NotNow, "esc"),
            (&question.yes, SheetAction::Give, "⏎"),
        );
        let says = format!("{} {}", question.title, question.text);
        widgets::announce(&self.body, &says);
    }

    /// What follows stands at the bottom.
    fn space(&self) {
        let space = widgets::vbox(0);
        space.set_vexpand(true);
        self.body.append(&space);
    }

    fn done(&self) {
        self.space();
        self.buttons(
            (tr("Add another", "続けて追加"), SheetAction::NewCode, ""),
            (tr("Done", "完了"), SheetAction::Close, ""),
        );
    }

    /// Two at the bottom of the sheet, each with its key where it needs one.
    fn buttons(&self, left: (&str, SheetAction, &str), right: (&str, SheetAction, &str)) {
        let buttons = widgets::hbox(8);
        buttons.set_homogeneous(true);
        for ((text, action, key), kind) in [(left, Pill::Normal), (right, Pill::Primary)] {
            let button = super::connect::keyed(text, key, kind);
            self.acts(&button, action);
            buttons.append(&button);
        }
        self.body.append(&buttons);
    }
}

/// From where a device that uses the link reaches the machine, which is this
/// computer unless it is named; nothing before there is one.
fn way(link: &str, elsewhere: Option<&str>) -> String {
    let Ok(link) = link.parse::<Invitation>() else {
        return String::new();
    };
    invited_from(
        link.address.on_tailscale(),
        elsewhere,
        crate::l10n::japanese(),
    )
}

/// A button with an icon before its words.
fn with_icon(name: &str, text: &str) -> gtk::Button {
    let content = widgets::hbox(8);
    content.set_halign(gtk::Align::Center);
    content.append(&Icon::new(name, icon::SMALL));
    content.append(&widgets::label(text, &[]));
    let button = widgets::pill("", Pill::Normal);
    button.set_child(Some(&content));
    widgets::name(&button, text);
    button
}

/// The side of the white tile the code is on, and of a small one.
const TILE: i32 = 280;
const SMALL: i32 = 112;
/// What the sheet has beside the code, from its top to its bottom.
const BESIDE: i32 = 356;

/// How high the sheet is in a window of that height, with some of the window
/// around it.
fn height(room: i32) -> i32 {
    (room - 2 * 12).clamp(0, TILE + BESIDE)
}

/// A small code of an address, on a white tile of its own.
pub fn small_code(address: &str) -> gtk::DrawingArea {
    let code = code_of(address, |_, _| SMALL);
    code.add_css_class("small-code");
    code.set_valign(gtk::Align::Center);
    code
}

/// A QR code on a tile, whose side comes of its modules and the scale of the
/// screen. Dark on light in either theme: not every scanner reads a code that is
/// light on dark.
fn code_of(text: &str, tile: impl Fn(u32, f64) -> i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_accessible_role(gtk::AccessibleRole::Img);
    widgets::name(&area, tr("Code to scan", "読み取るコード"));
    let scale = gtk::gdk::Display::default()
        .and_then(|display| display.monitors().item(0))
        .and_downcast::<gtk::gdk::Monitor>()
        .map_or(1.0, |monitor| monitor.scale());
    let code = Some(text).filter(|text| !text.is_empty()).and_then(|text| {
        qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::L).ok()
    });
    // What most codes take: the tile seldom changes when one comes.
    let width = code.as_ref().map_or(49, qrcode::QrCode::width);
    let tile = tile(width as u32, scale);
    area.set_content_width(tile);
    area.set_content_height(tile);
    let Some(code) = code else {
        return area;
    };
    let dark: Vec<bool> = code
        .to_colors()
        .iter()
        .map(|c| *c == qrcode::Color::Dark)
        .collect();
    area.set_draw_func(move |area, cairo, side, _| {
        let scale = f64::from(area.scale_factor());
        let side = f64::from(side);
        let cell = f64::from(code_module(side, width as u32, scale)) / scale;
        let margin = ((side - cell * width as f64) / 2.0 * scale).round() / scale;
        // Seams between the modules would show otherwise.
        cairo.set_antialias(gtk::cairo::Antialias::None);
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        for (index, on) in dark.iter().enumerate() {
            if *on {
                let (x, y) = ((index % width) as f64, (index / width) as f64);
                cairo.rectangle(margin + x * cell, margin + y * cell, cell, cell);
            }
        }
        cairo.fill().ok();
    });
    area
}

#[cfg(test)]
mod tests {
    use mphant_protocol::login::Address;

    use super::*;

    #[test]
    fn the_sheet_fits_the_window_and_the_code_takes_what_is_left() {
        assert_eq!(height(900), TILE + BESIDE);
        for room in [600, 660] {
            assert!(height(room) < room);
            let left = f64::from(height(room) - BESIDE);
            assert!(code_tile(f64::from(TILE), left, 49, 1.0) <= left, "{room}");
        }
    }

    #[test]
    fn the_sheet_says_from_where_the_code_leads_here() {
        let link = |ips: &[&str]| {
            Invitation {
                fingerprint: [2; 32],
                ticket: [3; 16],
                address: Address {
                    port: 4748,
                    name: None,
                    ips: ips.iter().map(|ip| ip.parse().unwrap()).collect(),
                },
                share: None,
            }
            .to_string()
        };
        let (home, tailscale) = ("192.168.1.20", "100.101.102.103");
        assert!(way(&link(&[home]), None).contains("at home"));
        let studio = way(&link(&[home]), Some("studio"));
        assert!(studio.contains("network of studio"), "{studio}");
        assert!(way(&link(&[home, tailscale]), None).contains("from anywhere"));
        assert_eq!(way("", None), "");
    }
}
