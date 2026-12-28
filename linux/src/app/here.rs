//! This computer's own hub, as far as the user turns it on and off here: set
//! up, let in, started at login; and where other machines find it.

use std::rc::Rc;

use gtk::glib;

use super::App;
use super::machines::{New, own_name};
use crate::host;
use crate::localhub::{self, Reach};
use crate::model::Machine;

/// What is known of it beside its connection.
#[derive(Debug, Default)]
pub struct Here {
    pub setting_up: bool,
    /// Why it could not be set up or turned off.
    pub problem: Option<String>,
    /// Whether it starts at login; none when nobody looks after that here.
    pub at_login: Option<bool>,
    pub reach: Option<Result<Reach, String>>,
    /// Tailscale is on it.
    pub tailscale: bool,
}

impl App {
    /// Runs something slow, as of [`localhub`], away from the interface.
    pub(super) fn with_hub<T: Send + 'static>(
        self: &Rc<Self>,
        run: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<App>, T) + 'static,
    ) {
        let task = self.rt.spawn_blocking(run);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let (Ok(result), Some(app)) = (task.await, weak.upgrade()) {
                done(&app, result);
                app.changed();
            }
        });
    }

    /// Installs the hub when there is none, has it run from now on, and is
    /// let in by it.
    pub fn set_up_here(self: &Rc<Self>) {
        {
            let mut state = self.state.borrow_mut();
            state.here.setting_up = true;
            state.here.problem = None;
        }
        self.changed();
        let name = own_name();
        self.with_hub(
            move || localhub::set_up(&name),
            |app, joined| {
                let kept = joined.and_then(|(login, machine)| {
                    let lost = {
                        let state = app.state.borrow();
                        let mut machines = state.machines.iter();
                        let lost = machines.find(|m| m.is_lost_local(&machine));
                        lost.map(|m| m.id.clone())
                    };
                    let new = New {
                        login,
                        machine,
                        ssh: None,
                    };
                    app.keep(new, lost.as_deref())
                });
                let mut state = app.state.borrow_mut();
                state.here.setting_up = false;
                state.here.problem = kept.err();
                drop(state);
                app.look_here();
            },
        );
    }

    /// Ends the hub and takes this computer off the app. Its sessions go on
    /// and are there again when it is turned on.
    pub fn stop_here(self: &Rc<Self>) {
        self.with_hub(localhub::stop, |app, stopped| {
            app.state.borrow_mut().here.problem = stopped.err();
            let local = {
                let state = app.state.borrow();
                let mut machines = state.machines.iter();
                machines.find(|m| m.is_local()).map(|m| m.id.clone())
            };
            if let Some(id) = local {
                app.remove_machine(&id);
            }
            app.look_here();
        });
    }

    pub fn start_at_login(self: &Rc<Self>, on: bool) {
        self.with_hub(
            move || localhub::start_at_login(on),
            |app, done| {
                if let Err(why) = done {
                    app.say(&why, true);
                }
                app.look_here();
            },
        );
    }

    /// Asks how it is started and reached.
    pub fn look_here(self: &Rc<Self>) {
        self.with_hub(localhub::at_login, |app, at_login| {
            app.state.borrow_mut().here.at_login = at_login;
        });
        if self.state.borrow().machines.iter().any(Machine::is_local) {
            self.load_reach();
        }
    }

    pub fn load_reach(self: &Rc<Self>) {
        let look = || (localhub::reach(), host::find("tailscale").is_some());
        self.with_hub(look, |app, (reach, tailscale)| {
            let here = &mut app.state.borrow_mut().here;
            here.reach = Some(reach);
            here.tailscale = tailscale;
        });
    }

    /// Lets a phone in; the sheet leads back to the guide.
    pub fn add_phone_for_guide(self: &Rc<Self>) {
        let response = self.desk.borrow_mut().add_phone_for_guide();
        self.respond(response);
    }

    /// Runs `command` in a new shell on this computer, if one can be had.
    pub fn run_here(self: &Rc<Self>, command: String) -> bool {
        let response = self.desk.borrow_mut().run_here(command);
        response.map(|response| self.respond(response)).is_some()
    }
}
