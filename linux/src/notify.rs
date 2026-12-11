//! Notifications, through GApplication: GIO sends them through the
//! notification portal in a Flatpak and to the desktop's notification
//! server otherwise. Each says what it is about, so that clicking it opens
//! that; an approval's carries Allow and Deny.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::app::{self, App};
use crate::model::{BotRef, MachineId, SessionRef};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Session(SessionRef),
    Bot(BotRef),
    Approval(MachineId, u64),
    /// A notice from a hub, by its id there, and the bot that sent it.
    Notice(MachineId, u64, Option<String>),
}

impl Target {
    pub fn encode(&self) -> String {
        match self {
            Target::Session(r) => app::target(&["session", &r.machine, &r.session]),
            Target::Bot(r) => app::target(&["bot", &r.machine, &r.bot]),
            Target::Approval(machine, id) => app::target(&["approval", machine, &id.to_string()]),
            Target::Notice(machine, id, bot) => app::target(&[
                "notice",
                machine,
                &id.to_string(),
                bot.as_deref().unwrap_or(""),
            ]),
        }
    }

    pub fn decode(text: &str) -> Option<Self> {
        let parts = app::parts(text);
        if let [kind, machine, id, bot] = parts.as_slice()
            && kind == "notice"
        {
            return Some(Target::Notice(
                machine.clone(),
                id.parse().ok()?,
                (!bot.is_empty()).then(|| bot.clone()),
            ));
        }
        let [kind, machine, what] = parts.as_slice() else {
            return None;
        };
        Some(match kind.as_str() {
            "session" => Target::Session(SessionRef {
                machine: machine.clone(),
                session: what.clone(),
            }),
            "bot" => Target::Bot(BotRef {
                machine: machine.clone(),
                bot: what.clone(),
            }),
            "approval" => Target::Approval(machine.clone(), what.parse().ok()?),
            _ => return None,
        })
    }
}

pub fn blocked_id(machine: &str, session: &str) -> String {
    format!("blocked-{machine}-{session}")
}

pub fn approval_id(machine: &str, approval: u64) -> String {
    format!("approval-{machine}-{approval}")
}

pub fn reply_id(machine: &str, bot: &str) -> String {
    format!("reply-{machine}-{bot}")
}

/// Notices never replace one another. One with an id can be withdrawn
/// when it is seen on another device; 0 is from a hub that does not say.
pub fn notice_id(machine: &str, notice: u64) -> String {
    if notice == 0 {
        format!("notice-{}", crate::store::new_id())
    } else {
        format!("notice-{machine}-{notice}")
    }
}

pub fn post(
    app: &Rc<App>,
    id: &str,
    title: &str,
    subtitle: &str,
    body: &str,
    target: Option<Target>,
    decidable: bool,
) {
    // What is on screen in the focused window needs no notification.
    if target.as_ref().is_some_and(|t| app.is_in_front(t)) {
        return;
    }
    let notification = gio::Notification::new(title);
    let body = [subtitle, body]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    notification.set_body(Some(&body));
    if let Some(target) = &target {
        notification
            .set_default_action_and_target_value("app.open", Some(&target.encode().to_variant()));
        if let (true, Target::Approval(machine, approval)) = (decidable, target) {
            let deny = app::target(&[machine, &approval.to_string(), "deny"]);
            let allow = app::target(&[machine, &approval.to_string(), "allow"]);
            notification.add_button_with_target_value(
                "Deny",
                "app.decide",
                Some(&deny.to_variant()),
            );
            notification.add_button_with_target_value(
                "Allow",
                "app.decide",
                Some(&allow.to_variant()),
            );
        }
    }
    POSTED.with_borrow_mut(|posted| {
        *posted.entry(id.to_owned()).or_default() += 1;
    });
    app.app.send_notification(Some(id), &notification);
}

thread_local! {
    /// How many times each notification was posted, for a withdrawal to
    /// tell whether it was posted again since.
    static POSTED: RefCell<HashMap<String, u64>> = RefCell::default();
}

/// How long the desktop may take to answer for a notification just posted.
const SETTLING: Duration = Duration::from_secs(2);

/// Takes a notification away. GLib's backend for the desktop's own
/// notification server learns a notification's number there only when
/// the server answers, and a withdrawal before that finds nothing to close:
/// what another device saw at once, such as a reply in a chat open there,
/// stayed. So it is withdrawn again once the server has had time to answer,
/// unless it was posted again in between. The portal takes notifications by
/// our id, and a second withdrawal there finds nothing.
pub fn withdraw(app: &adw::Application, id: &str) {
    app.withdraw_notification(id);
    let Some(posted) = POSTED.with_borrow(|posted| posted.get(id).copied()) else {
        return;
    };
    let app = app.downgrade();
    let id = id.to_owned();
    glib::timeout_add_local_once(SETTLING, move || {
        let current = POSTED.with_borrow_mut(|all| {
            let current = all.get(&id).copied();
            if current == Some(posted) {
                all.remove(&id);
            }
            current
        });
        if let (Some(app), Some(current)) = (app.upgrade(), current)
            && current == posted
        {
            app.withdraw_notification(&id);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_survive_the_trip_through_a_notification() {
        for target in [
            Target::Session(SessionRef {
                machine: "m".into(),
                session: "w1:p2".into(),
            }),
            Target::Bot(BotRef {
                machine: "m".into(),
                bot: "mail".into(),
            }),
            Target::Approval("m".into(), 7),
        ] {
            assert_eq!(Target::decode(&target.encode()), Some(target));
        }
    }
}
