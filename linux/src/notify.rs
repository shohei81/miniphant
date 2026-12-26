//! Notifications, through GApplication: GIO sends them through the
//! notification portal in a Flatpak and to the desktop's notification
//! server otherwise. Each says what it is about, so that clicking it opens
//! that.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_desk::SessionRef;
use serde::{Deserialize, Serialize};

use crate::model::MachineId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Session(SessionRef),
    /// A notice from a hub, by its id there, and the session it is about.
    Notice(MachineId, u64, Option<String>),
}

impl Target {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("strings and numbers")
    }

    pub fn decode(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    /// The session it leads to.
    pub fn session(&self) -> Option<SessionRef> {
        match self {
            Target::Session(session) => Some(session.clone()),
            Target::Notice(machine, _, session) => Some(SessionRef {
                machine: machine.clone(),
                session: session.clone()?,
            }),
        }
    }
}

/// A session has one notification at a time: that it waits, or is done.
pub fn session_id(session: &SessionRef) -> String {
    format!("session-{}-{}", session.machine, session.session)
}

pub fn notice_id(machine: &str, notice: u64) -> String {
    format!("notice-{machine}-{notice}")
}

pub fn post(app: &adw::Application, id: &str, title: &str, body: &str, target: &Target) {
    let notification = gio::Notification::new(title);
    notification.set_body(Some(body));
    notification
        .set_default_action_and_target_value("app.open", Some(&target.encode().to_variant()));
    POSTED.with_borrow_mut(|posted| {
        *posted.entry(id.to_owned()).or_default() += 1;
    });
    app.send_notification(Some(id), &notification);
}

thread_local! {
    /// How many times each notification was posted, for a withdrawal to
    /// tell whether it was posted again since.
    static POSTED: RefCell<HashMap<String, u64>> = RefCell::default();
}

/// How long the desktop may take to answer for a notification just posted.
const SETTLING: Duration = Duration::from_secs(2);

/// Takes a notification away. GLib's backend for the
/// desktop's own notification server learns a notification's number there
/// only when the server answers, and a withdrawal before that finds nothing
/// to close: what was seen at once stayed. So it is withdrawn again once the
/// server has had time to answer, unless it was posted again in between. The
/// portal takes notifications by our id, and a second withdrawal there finds
/// nothing.
pub fn withdraw(app: &adw::Application, id: &str) {
    // Also one from an earlier run, which some desktops keep.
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
