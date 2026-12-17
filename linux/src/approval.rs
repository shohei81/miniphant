//! A request that waits for the user's decision, as a card in a bot's
//! chat and in the inbox.

use std::rc::Rc;

use adw::prelude::*;

use crate::app::{self, App};
use crate::browser;
use crate::model::{BotRef, Machine};
use crate::widgets::{self, Pill};

/// Something that waits for the user's decision: what would be done, who
/// asks, the exact input, and the two answers. `opens_chat` leads to the
/// asking bot's chat, for the inbox.
pub fn approval_card(
    app: &Rc<App>,
    state: &app::State,
    machine: &Machine,
    approval: &mphant_protocol::Approval,
    primary: bool,
    opens_chat: bool,
) -> gtk::Box {
    let card = widgets::card();
    let asker = state.asker(machine, approval);
    // In the bot's own chat its machine is already known.
    let asker = if opens_chat && state.machines.len() > 1 {
        format!("{asker} on {}", machine.name())
    } else {
        asker
    };
    let from_browser = browser::is_browser_approval(&approval.title);
    let asked = from_browser
        .then(|| browser::asked(&approval.detail))
        .flatten();
    // Where it would act, unless the browser's page below says so.
    let destination = match (&asked, &approval.destination) {
        (None, Some(destination)) => format!(" · {destination}"),
        _ => String::new(),
    };
    card.append(&widgets::card_title(
        &approval.title,
        &format!("{asker} asks before it does this{destination}"),
    ));
    match asked {
        Some(asked) => card.append(&asked_well(&asked)),
        None if !approval.detail.is_empty() => card.append(&widgets::well(&approval.detail)),
        None => {}
    }
    let actions = widgets::hbox(8);
    if opens_chat && let Some(bot) = &approval.bot {
        let open = widgets::pill("Open chat", Pill::Plain);
        let (weak, to) = (
            Rc::downgrade(app),
            BotRef {
                machine: machine.id.clone(),
                bot: bot.clone(),
            },
        );
        open.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.select_bot(to.clone());
            }
        });
        actions.append(&open);
    }
    // The page the bot is on, while its browser is open.
    if let Some(bot) = approval.bot.as_ref().filter(|_| from_browser)
        && machine.bot(bot).is_some_and(|b| b.browser)
    {
        let to = BotRef {
            machine: machine.id.clone(),
            bot: bot.clone(),
        };
        let watching = state.browser.as_ref().is_some_and(|w| w.bot == to);
        if !watching {
            let watch = widgets::pill("Watch", Pill::Plain);
            widgets::name(&watch, "Watch the browser");
            let weak = Rc::downgrade(app);
            watch.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.select_bot(to.clone());
                    browser::watch(&app, &to);
                }
            });
            actions.append(&watch);
        }
    }
    if !machine.control {
        actions.append(&widgets::label(
            "This device is paired read-only",
            &["detail"],
        ));
    }
    actions.append(&widgets::spacer());
    let deciding = state.deciding.contains(&(machine.id.clone(), approval.id));
    for (text, allow) in [("Deny", false), ("Allow", true)] {
        let button = widgets::pill(
            text,
            if allow && primary {
                Pill::Primary
            } else {
                Pill::Normal
            },
        );
        button.set_sensitive(machine.control && !deciding);
        let (weak, id, approval_id) = (Rc::downgrade(app), machine.id.clone(), approval.id);
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.decide(&id, approval_id, allow);
            }
        });
        actions.append(&button);
    }
    card.append(&actions);
    widgets::name(&card, &format!("Approval: {}", approval.title));
    card
}

/// What a browser approval is about, laid out: the page, the element acted
/// on, and below them what the form holds, each named.
fn asked_well(asked: &browser::Asked) -> gtk::Grid {
    let grid = gtk::Grid::new();
    grid.add_css_class("well");
    grid.set_column_spacing(16);
    grid.set_row_spacing(4);
    let mut rows: Vec<(&str, &str, bool)> = vec![("Page", &asked.page, false)];
    if let Some(element) = &asked.element {
        rows.push(("Element", element, false));
    }
    for (index, (label, value)) in asked.fields.iter().enumerate() {
        rows.push((label, value, index == 0));
    }
    for (row, (name, value, first_field)) in rows.into_iter().enumerate() {
        let name = widgets::label(name, &["detail"]);
        name.set_valign(gtk::Align::Start);
        let value = widgets::text(value, &["mono"]);
        value.set_hexpand(true);
        if first_field {
            name.set_margin_top(8);
            value.set_margin_top(8);
        }
        grid.attach(&name, 0, row as i32, 1, 1);
        grid.attach(&value, 1, row as i32, 1, 1);
    }
    grid
}
