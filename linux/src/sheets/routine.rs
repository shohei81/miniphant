//! A new routine for a bot.

use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, Routine};

use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};

/// A routine: its name, what to do, at a time of day (on some weekdays) or
/// on an interval, whether to only report, and until when.
pub fn new_routine(app: &Rc<App>, bot: BotRef, title: String) {
    let sheet = Rc::new(Sheet::new("New routine", &format!("For {title}"), 520));
    let name = widgets::entry("a-z, 0-9 and -");
    sheet.content.append(&widgets::field("Name", &name, None));
    let (what_box, what) = widgets::text_area("", 72);
    sheet
        .content
        .append(&widgets::field("What", &what_box, None));
    let timing = widgets::select(
        &["At a time of day".to_owned(), "On an interval".to_owned()],
        0,
    );
    sheet.content.append(&widgets::field("Runs", &timing, None));
    let time = widgets::entry("HH:MM");
    time.set_text("08:00");
    let time_field = widgets::field("Time", &time, None);
    sheet.content.append(&time_field);
    let days = widgets::hbox(6);
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let toggles: Vec<gtk::ToggleButton> = DAYS
        .iter()
        .map(|day| {
            let toggle = gtk::ToggleButton::with_label(
                &day[..1]
                    .to_uppercase()
                    .chars()
                    .chain(day[1..].chars())
                    .collect::<String>(),
            );
            toggle.add_css_class("pill");
            toggle.add_css_class("small");
            days.append(&toggle);
            toggle
        })
        .collect();
    let days_field = widgets::field("Days", &days, Some("Every day when none is chosen"));
    sheet.content.append(&days_field);
    let every_row = widgets::hbox(8);
    let every = gtk::SpinButton::with_range(1.0, 999.0, 1.0);
    every.set_value(30.0);
    let unit = widgets::select(&["minutes".to_owned(), "hours".to_owned()], 0);
    every_row.append(&every);
    every_row.append(&unit);
    let every_field = widgets::field("Every", &every_row, None);
    every_field.set_visible(false);
    sheet.content.append(&every_field);
    let report = gtk::Switch::new();
    let until = widgets::entry("YYYY-MM-DD");
    let group = widgets::vbox(0);
    group.add_css_class("group");
    group.append(&widgets::settings_row(
        "Report only",
        "Change nothing; only tell me what it found",
        Some(report.upcast_ref()),
    ));
    group.append(&widgets::settings_row(
        "Last day",
        "Optional",
        Some(until.upcast_ref()),
    ));
    sheet.content.append(&group);
    let (time_field_held, days_held, every_held) =
        (time_field.clone(), days_field.clone(), every_field.clone());
    timing.connect_selected_notify(move |timing| {
        let interval = timing.selected() == 1;
        time_field_held.set_visible(!interval);
        days_held.set_visible(!interval);
        every_held.set_visible(interval);
    });
    sheet.cancel("Cancel");
    let add = widgets::pill("Add", Pill::Primary);
    sheet.actions.append(&add);
    widgets::submits(
        &add,
        &[name.upcast_ref(), time.upcast_ref(), until.upcast_ref()],
    );
    let (weak, held) = (Rc::downgrade(app), sheet.clone());
    add.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        let interval = timing.selected() == 1;
        let routine = Routine {
            name: name.text().trim().to_owned(),
            what: widgets::text_of(&what).trim().to_owned(),
            at: (!interval).then(|| time.text().trim().to_owned()),
            days: if interval {
                Vec::new()
            } else {
                DAYS.iter()
                    .zip(&toggles)
                    .filter(|(_, t)| t.is_active())
                    .map(|(d, _)| d.to_string())
                    .collect()
            },
            every: interval.then(|| {
                format!(
                    "{}{}",
                    every.value() as u32,
                    if unit.selected() == 1 { "h" } else { "m" }
                )
            }),
            report: report.is_active(),
            until: Some(until.text().trim().to_owned()).filter(|u| !u.is_empty()),
        };
        button.set_sensitive(false);
        let (sheet, button) = (held.clone(), button.clone());
        app.call(
            &bot.machine,
            Command::SetRoutine {
                bot: bot.bot.clone(),
                routine,
            },
            move |_, answer| match answer {
                Ok(_) => {
                    sheet.dialog.close();
                }
                Err(why) => {
                    sheet.fail(&why);
                    button.set_sensitive(true);
                }
            },
        );
    });
    sheet.present(&app.window);
}
