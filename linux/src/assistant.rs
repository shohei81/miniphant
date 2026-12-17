//! Bots as assistants (docs/assistant.md): a new bot starts from what the
//! user wants help with, the hub's roles, and its first run ends with the
//! bot doing something; each bot has a page saying what it knows, what it
//! does by itself and what it may touch. Engines show only under the
//! page's More, and in the first run when nothing can answer yet.

mod bot_page;
mod first_run;

use adw::prelude::*;
use mphant_protocol::Routine;

use crate::widgets;

pub use bot_page::bot_page;
pub use first_run::new_bot;

const WEEK: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// A routine's schedule as people say it: "Weekdays at 08:00", "Every 2h".
pub fn schedule(routine: &Routine) -> String {
    match (&routine.at, &routine.every) {
        (Some(at), _) => {
            let mut days: Vec<&str> = routine.days.iter().map(String::as_str).collect();
            days.sort_by_key(|d| WEEK.iter().position(|w| w == d));
            days.dedup();
            match days.as_slice() {
                [] => format!("Every day at {at}"),
                d if d == WEEK => format!("Every day at {at}"),
                d if d == &WEEK[..5] => format!("Weekdays at {at}"),
                d if d == &WEEK[5..] => format!("Weekends at {at}"),
                d => format!(
                    "{} at {at}",
                    d.iter()
                        .map(|d| capitalized(d))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }
        }
        (None, Some(every)) => format!("Every {every}"),
        (None, None) => "Not scheduled".to_owned(),
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

// MARK: - The first run

fn group(rows: &[gtk::Widget]) -> gtk::Box {
    let group = widgets::vbox(0);
    group.add_css_class("group");
    for row in rows {
        group.append(row);
    }
    group
}

// MARK: - The bot page

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str, days: &[&str]) -> Routine {
        Routine {
            name: "brief".into(),
            what: String::new(),
            at: Some(time.into()),
            days: days.iter().map(|d| (*d).to_owned()).collect(),
            every: None,
            report: true,
            until: None,
        }
    }

    #[test]
    fn schedules_read_as_people_say_them() {
        assert_eq!(schedule(&at("08:00", &[])), "Every day at 08:00");
        assert_eq!(
            schedule(&at("07:30", &["fri", "mon", "tue", "wed", "thu"])),
            "Weekdays at 07:30"
        );
        assert_eq!(schedule(&at("10:00", &["sun", "sat"])), "Weekends at 10:00");
        assert_eq!(schedule(&at("09:00", &["wed", "mon"])), "Mon, Wed at 09:00");
    }
}
