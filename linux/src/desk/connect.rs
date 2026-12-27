//! Connecting to another machine: what the picker shows while one is added,
//! and the card of one that wants in here.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use mphant_desk::{ConnectAnswer, ConnectState, JoinAnswer, Scroll};

use super::asked::{Asked, Over};
use super::icon::{self, Icon};
use super::{Callback, badge, keys};
use crate::l10n::tr;
use crate::widgets::{self, Pill};

/// How far adding a machine has got, in place of the picker's field and rows.
/// `go` answers it.
pub fn view(connect: &mphant_desk::Connect, go: &Rc<dyn Fn(ConnectAnswer)>) -> gtk::Box {
    let root = widgets::vbox(10);
    root.add_css_class("desk-connect");
    let name = &connect.name;
    let answers = |yes: &str, no: &str| {
        let list = widgets::vbox(0);
        list.add_css_class("desk-answers");
        for (at, text) in [yes, no].into_iter().enumerate() {
            let go = go.clone();
            let row = answer(at as u32 + 1, text, "", false, move || {
                go(if at == 0 {
                    ConnectAnswer::Go
                } else {
                    ConnectAnswer::Stop
                });
            });
            super::set_class(&row, "chosen", at as u32 == connect.chosen);
            list.append(&row);
        }
        root.append(&list);
    };
    let line = |line: &str| {
        root.append(&widgets::text(line, &["desk-question-code"]));
    };
    match &connect.state {
        // The picker shows it in the row of the machine.
        ConnectState::Connecting => {}
        // Linux lets every app onto the network.
        ConnectState::NetworkAsked | ConnectState::NetworkDenied => {}
        ConnectState::Digits {
            number,
            allowed,
            both,
            own,
            confirmed,
        } => {
            root.append(&badge(&connect.icon));
            let is_mine = *allowed && !confirmed;
            root.append(&middle(
                &if is_mine {
                    tr(
                        format!("{name} allowed it. Does it show {number}?"),
                        format!("{name}が許可しました。相手の画面にも{number}と出ていますか？"),
                    )
                } else {
                    tr(
                        format!("{name} shows the same number"),
                        format!("{name}にも同じ数字が出ています"),
                    )
                },
                &["desk-connect-title"],
            ));
            root.append(&digits(number));
            if is_mine {
                if *own {
                    root.append(&middle(of_both(), &["desk-connect-words"]));
                }
                if *both {
                    root.append(&middle(
                        &tr(
                            format!("{name} also wants to type in the sessions of this computer."),
                            format!("{name}は、このパソコンのセッションの操作も求めています。"),
                        ),
                        &["desk-connect-words"],
                    ));
                }
                // Its words need a line each.
                let buttons = if *own {
                    widgets::vbox(8)
                } else {
                    widgets::hbox(8)
                };
                buttons.set_homogeneous(true);
                buttons.set_margin_top(8);
                if *own {
                    let mine = tr("It is mine: same digits", "自分のデバイスです（同じ数字）");
                    buttons.append(&choice(mine, "⏎", go, ConnectAnswer::Go));
                    let opens = tr(
                        "Only open its sessions: same digits",
                        "セッションを開くだけ（同じ数字）",
                    );
                    buttons.append(&choice(opens, "o", go, ConnectAnswer::GoOneWay));
                }
                let stop = tr("Stop", "中止");
                buttons.append(&choice(stop, "esc", go, ConnectAnswer::Stop));
                if *both {
                    let both = tr("Connect both ways", "双方向で接続");
                    buttons.append(&choice(both, "b", go, ConnectAnswer::GoBothWays));
                }
                if !*own {
                    let connect = tr("Connect", "接続");
                    buttons.append(&choice(connect, "⏎", go, ConnectAnswer::Go));
                }
                root.append(&buttons);
            } else {
                let status = if *confirmed {
                    tr("Connecting…", "接続中…")
                } else {
                    tr("Waiting for its answer", "相手の返事を待っています")
                };
                root.append(&middle(
                    tr(
                        "If it does, choose Allow there. If not, stop here.",
                        "同じなら、相手の画面で許可してください。違うときは中止してください。",
                    ),
                    &["desk-connect-words"],
                ));
                root.append(&foot(status, go));
            }
        }
        ConnectState::NeedsTerminal { line: said } => {
            root.append(&title(
                "square-terminal",
                &tr(
                    format!("Sign in to {name}?"),
                    format!("{name}にサインインしますか？"),
                ),
                "",
            ));
            root.append(&words(tr(
                "Its password or a new host key has to be answered in a terminal. Miniphant goes on by itself afterwards.",
                "パスワードやホスト鍵の確認は、ターミナルで行います。終わると自動で接続を続けます。",
            )));
            line(said);
            answers(
                tr("Open a terminal", "ターミナルを開く"),
                tr("Not now", "あとで"),
            );
        }
        ConnectState::NotInstalled { line: command } => {
            root.append(&title(
                "download",
                &tr(
                    format!("Install Miniphant on {name}?"),
                    format!("{name}にMiniphantをインストールしますか？"),
                ),
                "",
            ));
            root.append(&words(tr(
                "This line runs in a terminal, where you can watch it.",
                "次のコマンドをターミナルで実行します。",
            )));
            line(command);
            answers(tr("Install", "インストール"), tr("Not now", "あとで"));
        }
        ConnectState::Failed { problem } => {
            root.append(&title(
                "circle-alert",
                &tr(
                    format!("Connect to {name} again?"),
                    format!("{name}にもう一度接続しますか？"),
                ),
                "error",
            ));
            root.append(&words(problem));
            let buttons = widgets::hbox(8);
            buttons.set_homogeneous(true);
            buttons.append(&choice(tr("Back", "戻る"), "esc", go, ConnectAnswer::Stop));
            buttons.append(&choice(
                tr("Try again", "もう一度試す"),
                "⏎",
                go,
                ConnectAnswer::Go,
            ));
            root.append(&buttons);
        }
    }
    root
}

pub(super) fn title(icon: &str, text: &str, class: &str) -> gtk::Box {
    let line = widgets::hbox(8);
    let icon = Icon::new(icon, icon::LARGE);
    if !class.is_empty() {
        icon.add_css_class(class);
    }
    icon.set_valign(gtk::Align::Start);
    line.append(&icon);
    line.append(&wrapped(text, &["desk-connect-title"]));
    line
}

/// Words that are never cut.
pub(super) fn wrapped(text: &str, classes: &[&str]) -> gtk::Label {
    let text = widgets::text(text, classes);
    text.set_selectable(false);
    text
}

/// What it means that the other machine is the user's own.
fn of_both() -> &'static str {
    tr(
        "Then each of your devices opens the sessions of both.",
        "お互いのマシンを、すべての自分のデバイスから開けるようになります。",
    )
}

pub(super) fn words(text: &str) -> gtk::Label {
    widgets::text(text, &["desk-connect-words"])
}

fn middle(text: &str, classes: &[&str]) -> gtk::Label {
    let line = wrapped(text, classes);
    line.set_xalign(0.5);
    line.set_justify(gtk::Justification::Center);
    line
}

/// Six digits, as they stand on two screens.
fn digits(number: &str) -> gtk::Label {
    let line = middle(number, &["desk-digits"]);
    // Read one by one, not as thousands.
    let each: Vec<String> = number
        .chars()
        .filter(|c| *c != ' ')
        .map(String::from)
        .collect();
    widgets::name(&line, &each.join(" "));
    line
}

/// What goes on, and the way out of it.
fn foot(status: &str, go: &Rc<dyn Fn(ConnectAnswer)>) -> gtk::Box {
    let foot = widgets::hbox(12);
    foot.add_css_class("desk-connect-foot");
    let now = widgets::hbox(8);
    now.set_hexpand(true);
    now.append(&Icon::spinner());
    now.append(&widgets::label(status, &[]));
    foot.append(&now);
    let content = widgets::hbox(6);
    content.append(&keys("esc"));
    let stop = tr("Stop", "中止");
    content.append(&widgets::label(stop, &[]));
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("desk-connect-button");
    foot.append(&says(button, stop, go, ConnectAnswer::Stop));
    foot
}

/// One of the buttons side by side, with its key.
fn choice(
    text: &str,
    key: &str,
    go: &Rc<dyn Fn(ConnectAnswer)>,
    answer: ConnectAnswer,
) -> gtk::Button {
    let kind = if answer == ConnectAnswer::Go {
        Pill::Primary
    } else {
        Pill::Normal
    };
    says(keyed(text, key, kind), text, go, answer)
}

/// A button with its key behind its words, if it has one.
pub(super) fn keyed(text: &str, key: &str, kind: Pill) -> gtk::Button {
    let content = widgets::hbox(8);
    content.set_halign(gtk::Align::Center);
    content.append(&widgets::label(text, &[]));
    if !key.is_empty() {
        content.append(&keys(key));
    }
    let button = widgets::pill("", kind);
    button.set_child(Some(&content));
    widgets::name(&button, text);
    button
}

fn says(
    button: gtk::Button,
    text: &str,
    go: &Rc<dyn Fn(ConnectAnswer)>,
    answer: ConnectAnswer,
) -> gtk::Button {
    button.set_focusable(false);
    widgets::name(&button, text);
    let go = go.clone();
    button.connect_clicked(move |_| go(answer));
    button
}

/// An answer to choose, with its number.
pub(super) fn answer(
    number: u32,
    text: &str,
    detail: &str,
    danger: bool,
    chosen: impl Fn() + 'static,
) -> gtk::Button {
    let content = widgets::hbox(10);
    let cap = keys(&number.to_string());
    cap.set_valign(gtk::Align::Start);
    content.append(&cap);
    let lines = widgets::vbox(0);
    lines.append(&wrapped(text, &["desk-row-text"]));
    if !detail.is_empty() {
        lines.append(&wrapped(detail, &["desk-row-detail"]));
    }
    content.append(&lines);
    let row = gtk::Button::builder().child(&content).build();
    row.add_css_class("desk-answer");
    row.add_css_class("desk-row");
    super::set_class(&row, "danger", danger);
    row.set_focusable(false);
    widgets::name(&row, text);
    row.update_property(&[gtk::accessible::Property::Description(detail)]);
    row.connect_clicked(move |_| chosen());
    row
}

/// Takes the hub that told of a request, its number there, and the answer.
type Answered = dyn Fn(String, u64, JoinAnswer);

/// Another machine wants in: over everything, for whoever is at the screen.
pub struct RequestCard {
    /// Covers the window; hidden while nobody asks.
    pub root: Over,
    card: Asked,
    /// Who it is, and the number.
    about: gtk::Box,
    list: gtk::Box,
    shown: RefCell<Option<mphant_desk::RequestCard>>,
    on_answer: Rc<Callback<Answered>>,
}

impl RequestCard {
    pub fn new() -> Self {
        let about = widgets::vbox(12);
        let list = widgets::vbox(0);
        let card = Asked::new(&about, &list, [16, 20, 14]);
        card.add_css_class("desk-panel");
        card.add_css_class("floats");
        card.set_accessible_role(gtk::AccessibleRole::AlertDialog);
        let root = Over::new(&card);
        root.set_visible(false);
        Self {
            root,
            card,
            about,
            list,
            shown: RefCell::new(None),
            on_answer: Rc::default(),
        }
    }

    /// Which request was answered, by its hub and number, and how.
    pub fn on_answer(&self, action: impl Fn(String, u64, JoinAnswer) + 'static) {
        *self.on_answer.borrow_mut() = Some(Box::new(action));
    }

    pub fn show(&self, request: Option<&mphant_desk::RequestCard>) {
        if self.shown.borrow().as_ref() == request {
            return;
        }
        self.shown.replace(request.cloned());
        self.root.set_visible(request.is_some());
        widgets::clear(&self.about);
        widgets::clear(&self.list);
        let Some(request) = request else { return };
        let (name, machine) = (&request.name, &request.machine);
        let title = tr(
            format!("{name} wants to connect"),
            format!("{name}が接続を求めています"),
        );
        widgets::name(&self.card, &title);
        self.card.set_keys(&request.scroll_keys);
        self.card.begin();
        self.about.append(&badge(&request.icon));
        self.about.append(&middle(&title, &["invite-done"]));
        self.about.append(&digits(&request.number));
        self.about.append(&middle(
            tr(
                "Is this number on its screen?",
                "相手の画面にも同じ数字が出ていますか？",
            ),
            &["desk-connect-words"],
        ));
        let row = |number: u32, text: &str, detail: &str, answers: JoinAnswer| {
            let (hub, id) = (request.hub.clone(), request.id);
            let on_answer = self.on_answer.clone();
            let danger = answers == JoinAnswer::Refuse;
            self.list
                .append(&answer(number, text, detail, danger, move || {
                    // The row goes with its answer: not while it is at work.
                    let (on_answer, hub) = (on_answer.clone(), hub.clone());
                    gtk::glib::idle_add_local_once(move || {
                        if let Some(say) = &*on_answer.borrow() {
                            say(hub, id, answers);
                        }
                    });
                }));
        };
        let first = 1 + u32::from(request.joins);
        if request.joins {
            row(
                1,
                tr("It is mine", "自分のデバイスです"),
                of_both(),
                JoinAnswer::Own,
            );
        }
        row(
            first,
            if request.joins {
                tr("Only let it in", "接続だけ許可")
            } else {
                tr("Allow", "許可")
            },
            &tr(
                format!("{name} may type in the sessions of {machine}"),
                format!("{name}から{machine}のセッションを操作できます"),
            ),
            JoinAnswer::Allow,
        );
        if request.both {
            row(
                first + 1,
                tr("Allow both ways", "双方向で許可"),
                &tr(
                    format!("{machine} may also type in the sessions of {name}"),
                    format!("{machine}からも{name}のセッションを操作できます"),
                ),
                JoinAnswer::AllowBoth,
            );
        }
        row(
            first + 1 + u32::from(request.both),
            tr("Refuse", "拒否"),
            "",
            JoinAnswer::Refuse,
        );
        widgets::announce(&self.card, &title);
        let more = request.more;
        let waiting = (more > 0).then(|| {
            let waiting = tr(
                format!("{more} more waiting"),
                format!("ほかに{more}件待っています"),
            );
            middle(&waiting, &["detail"])
        });
        self.card
            .set_ends(None, waiting.as_ref().map(|line| line.upcast_ref()));
    }

    pub fn scroll(&self, by: Scroll) {
        self.card.scroll(by);
    }
}
