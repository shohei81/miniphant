//! This computer's own hub, as far as the user turns it on and off here: set
//! up, let in, started at login, and the relay it uses.

use std::rc::Rc;

use gtk::glib;

use super::App;
use super::machines::{New, own_name};
use crate::localhub::{self, Choice, Relay};
use crate::model::Machine;

/// What is known of it beside its connection.
#[derive(Debug, Default)]
pub struct Here {
    pub setting_up: bool,
    /// Why it could not be set up or turned off.
    pub problem: Option<String>,
    /// Whether it starts at login; none when nobody looks after that here.
    pub at_login: Option<bool>,
    pub relay: Option<Result<Relay, String>>,
}

impl App {
    /// Runs something slow of [`localhub`] away from the interface.
    fn with_hub<T: Send + 'static>(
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
            self.load_relay();
        }
    }

    pub fn load_relay(self: &Rc<Self>) {
        self.with_hub(localhub::relay, |app, relay| {
            app.state.borrow_mut().here.relay = Some(relay);
        });
    }

    pub fn set_relay(self: &Rc<Self>, choice: Choice, url: String, token: String) {
        self.with_hub(
            move || {
                localhub::set_relay(choice, &url, &token)?;
                localhub::relay()
            },
            |app, relay| app.state.borrow_mut().here.relay = Some(relay),
        );
    }
}
