//! The settings: a sheet over the window, on a scrim, with the pages at the
//! left and the chosen page at the right. The close button, Esc and Ctrl+W
//! close it; the window under it stays as it was, and the settings open
//! again on the page they were left on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Command, EngineChoice, EngineKind, ServerMessage, VoiceSettings};

use crate::app::{App, SettingsPage};
use crate::model::{ConnState, MachineId, Theme};
use crate::widgets::{self, Pill};
use crate::{localhub, sheets};

pub struct Settings {
    pub root: gtk::Box,
    close: gtk::Button,
    nav: Vec<(SettingsPage, gtk::Button)>,
    title: gtk::Label,
    content: gtk::Box,
    shown: Cell<Option<SettingsPage>>,
    voice: RefCell<Option<(MachineId, Rc<VoiceForm>)>>,
}

impl Settings {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("scrim");
        root.set_hexpand(true);
        root.set_vexpand(true);
        let sheet = widgets::vbox(0);
        sheet.add_css_class("settings-sheet");
        sheet.set_hexpand(true);
        sheet.set_vexpand(true);
        let tall = adw::Clamp::new();
        tall.set_orientation(gtk::Orientation::Vertical);
        tall.set_maximum_size(660);
        tall.set_tightening_threshold(660);
        tall.set_child(Some(&sheet));
        let wide = adw::Clamp::new();
        wide.set_maximum_size(840);
        wide.set_tightening_threshold(840);
        wide.set_child(Some(&tall));
        wide.set_margin_top(24);
        wide.set_margin_bottom(24);
        wide.set_margin_start(24);
        wide.set_margin_end(24);
        wide.set_vexpand(true);
        root.append(&wide);

        let header = widgets::hbox(8);
        header.add_css_class("settings-header");
        let heading = widgets::label("Settings", &["settings-heading"]);
        heading.set_accessible_role(gtk::AccessibleRole::Heading);
        heading.set_hexpand(true);
        header.append(&heading);
        let close = widgets::icon_button("mph-close-symbolic", "Close settings");
        close.set_action_name(Some("win.close-settings"));
        header.append(&close);
        sheet.append(&header);
        let body = widgets::hbox(0);
        body.set_vexpand(true);
        sheet.append(&body);

        let list = widgets::vbox(2);
        list.add_css_class("settings-list");
        list.set_size_request(208, -1);
        let mut nav = Vec::new();
        for page in SettingsPage::ALL {
            let button = gtk::Button::with_label(page.title());
            button.add_css_class("row");
            if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                label.set_xalign(0.0);
                label.add_css_class("body");
            }
            let weak = Rc::downgrade(app);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_settings(page);
                }
            });
            list.append(&button);
            nav.push((page, button));
        }
        body.append(&list);

        let right = widgets::vbox(0);
        right.set_hexpand(true);
        let column = widgets::vbox(20);
        column.set_margin_start(20);
        column.set_margin_end(24);
        column.set_margin_bottom(24);
        let title = widgets::label("", &["title"]);
        title.set_margin_start(4);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        column.append(&title);
        let content = widgets::vbox(24);
        column.append(&content);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&column));
        right.append(&scroller);
        body.append(&right);
        // Esc closes the settings, wherever in them the keyboard is.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(app);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(app) = weak.upgrade()
            {
                app.close_settings();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        root.add_controller(keys);
        Rc::new(Self {
            root,
            close,
            nav,
            title,
            content,
            shown: Cell::new(None),
            voice: RefCell::new(None),
        })
    }

    pub fn focus_close(&self) {
        self.close.grab_focus();
    }

    pub fn update(&self, app: &Rc<App>) {
        let Some(page) = app.state.borrow().settings else {
            return;
        };
        for (item, button) in &self.nav {
            if *item == page {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
        }
        self.title.set_text(page.title());
        let switched = self.shown.replace(Some(page)) != Some(page);
        match page {
            SettingsPage::General => {
                widgets::clear(&self.content);
                self.general(app);
            }
            SettingsPage::Devices => {
                widgets::clear(&self.content);
                self.devices(app);
            }
            SettingsPage::Voice => self.voice_page(app, switched),
        }
    }

    fn general(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        self.content.append(&widgets::settings_section(
            "Appearance",
            &[theme_tiles(app, state.theme).upcast()],
        ));

        let mut rows: Vec<gtk::Widget> = Vec::new();
        for machine in &state.machines {
            let place = if machine.is_local() {
                "This computer".to_owned()
            } else {
                machine
                    .address
                    .clone()
                    .unwrap_or_else(|| "No pairing link".to_owned())
            };
            let detail = match &machine.state {
                ConnState::Connected if machine.control => place,
                ConnState::Connected => format!("{place} · read-only"),
                ConnState::Connecting | ConnState::Retrying(_) => format!("{place} · offline"),
                ConnState::Rejected | ConnState::LinkMissing(_) => {
                    format!("{place} · must be paired again")
                }
                ConnState::Untrusted(_) => format!("{place} · not the hub it was paired with"),
            };
            let remove = widgets::small_pill("Remove", Pill::Normal);
            remove.set_action_name(Some("win.remove-machine"));
            remove.set_action_target_value(Some(&machine.id.to_variant()));
            let controls = widgets::hbox(8);
            // Not for this computer's own hub, which is reached directly.
            if !machine.is_local() {
                let check = widgets::small_pill("Check", Pill::Normal);
                check.set_action_name(Some("win.check-machine"));
                check.set_action_target_value(Some(&machine.id.to_variant()));
                widgets::name(
                    &check,
                    &format!("Check the connection to {}", machine.name()),
                );
                controls.append(&check);
                let relay = widgets::small_pill("Relay", Pill::Normal);
                relay.set_action_name(Some("win.machine-relay"));
                relay.set_action_target_value(Some(&machine.id.to_variant()));
                widgets::name(&relay, &format!("Relay for {}", machine.name()));
                controls.append(&relay);
            }
            controls.append(&remove);
            let detail = match machine.relay.as_deref().or(machine.hub_relay.as_deref()) {
                Some(relay) => format!("{detail} · relay {relay}"),
                None => detail,
            };
            rows.push(widgets::settings_row(
                &machine.name(),
                &detail,
                Some(controls.upcast_ref()),
            ));
        }
        let add = widgets::small_pill("Add", Pill::Normal);
        add.set_action_name(Some("win.add-machine"));
        rows.push(widgets::settings_row(
            "Add a machine",
            "With the pairing link that “mphd pair” prints on it",
            Some(add.upcast_ref()),
        ));
        self.content
            .append(&widgets::settings_section("Machines", &rows));
    }

    fn devices(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let rows: Vec<gtk::Widget> = state
            .machines
            .iter()
            .map(|machine| {
                let pairing = match &machine.state {
                    ConnState::Connected if machine.control => "Can control",
                    ConnState::Connected => "Read-only",
                    ConnState::Connecting | ConnState::Retrying(_) => "Not connected",
                    ConnState::Rejected => "The hub no longer knows this device",
                    ConnState::LinkMissing(_) => "The pairing link is missing from the keyring",
                    ConnState::Untrusted(_) => "Not the hub it was paired with",
                };
                let again = widgets::small_pill("Pair again", Pill::Normal);
                again.set_action_name(Some("win.pair-again"));
                again.set_action_target_value(Some(&machine.id.to_variant()));
                widgets::settings_row(&machine.name(), pairing, Some(again.upcast_ref()))
            })
            .collect();
        if !rows.is_empty() {
            self.content.append(&widgets::settings_section(
                "This computer is paired with",
                &rows,
            ));
        }
        drop(state);
        if localhub::mphd().is_some() {
            self.content.append(&hub_devices(app));
        }
        let note = widgets::text(
            "The devices of a hub on another machine are managed there: “mphd pair <name>” prints a pairing link for a new device, “mphd devices” lists the paired ones, and “mphd revoke <name>” removes one.",
            &["detail"],
        );
        note.set_margin_start(4);
        self.content.append(&note);
    }

    fn voice_page(&self, app: &Rc<App>, switched: bool) {
        let state = app.state.borrow();
        // The machine asked for, else the one in front of the user, else
        // the first whose voice this device may change.
        let machine = state
            .voice_machine
            .as_deref()
            .and_then(|id| state.machine(id))
            .or_else(|| state.selected_machine())
            .or_else(|| state.machines.iter().find(|m| m.can_change_voice()))
            .or_else(|| state.machines.first());
        let Some(machine) = machine else {
            drop(state);
            widgets::clear(&self.content);
            self.content
                .append(&widgets::label("No machines yet", &["detail"]));
            *self.voice.borrow_mut() = None;
            return;
        };
        let id = machine.id.clone();
        let same = self.voice.borrow().as_ref().is_some_and(|(m, _)| *m == id);
        let machines: Vec<(String, String)> = state
            .machines
            .iter()
            .map(|m| (m.id.clone(), m.name()))
            .collect();
        let for_call = state.voice_for_call;
        drop(state);
        if same && !switched {
            let form = self
                .voice
                .borrow()
                .as_ref()
                .map(|(_, f)| f.clone())
                .expect("checked");
            form.update(app);
            return;
        }
        widgets::clear(&self.content);
        if machines.len() > 1 {
            let names: Vec<String> = machines.iter().map(|(_, n)| n.clone()).collect();
            let chosen = machines.iter().position(|(m, _)| *m == id).unwrap_or(0);
            let select = widgets::select(&names, chosen);
            let weak = Rc::downgrade(app);
            select.connect_selected_notify(move |dropdown| {
                if let Some(app) = weak.upgrade()
                    && let Some((machine, _)) = machines.get(dropdown.selected() as usize)
                {
                    app.show_voice_settings(machine, false);
                }
            });
            self.content.append(&widgets::settings_section(
                "Machine",
                &[widgets::settings_row(
                    "Voice calls with bots on",
                    "",
                    Some(select.upcast_ref()),
                )],
            ));
        }
        let form = VoiceForm::new(app, &id, for_call);
        self.content.append(&form.root);
        *self.voice.borrow_mut() = Some((id, form));
    }
}

/// The devices paired with the hub on this computer, pairing a phone with
/// it, and revoking one.
fn hub_devices(app: &Rc<App>) -> gtk::Box {
    let section = widgets::vbox(8);
    let heading = widgets::label("The hub on this computer", &["label"]);
    heading.set_margin_start(4);
    section.append(&heading);
    let group = widgets::vbox(0);
    group.add_css_class("group");
    let pair = widgets::small_pill("Pair", Pill::Normal);
    let weak = Rc::downgrade(app);
    pair.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            sheets::pair_phone(&app);
        }
    });
    group.append(&widgets::settings_row(
        "Pair a phone",
        "Shows a code for the Android app. The phone must reach this computer, for example over Tailscale.",
        Some(pair.upcast_ref()),
    ));
    section.append(&group);
    let task = app.rt.spawn_blocking(localhub::devices);
    let (weak, group) = (Rc::downgrade(app), group.clone());
    glib::spawn_future_local(async move {
        let devices = task.await.unwrap_or_else(|e| Err(e.to_string()));
        let Some(app) = weak.upgrade() else { return };
        match devices {
            Ok(devices) => {
                for device in devices.into_iter().filter(|d| !d.name.starts_with("bot:")) {
                    let revoke = widgets::small_pill("Revoke", Pill::Normal);
                    let (weak, name) = (Rc::downgrade(&app), device.name.clone());
                    revoke.connect_clicked(move |_| {
                        if let Some(app) = weak.upgrade() {
                            sheets::revoke_device(&app, &name);
                        }
                    });
                    let access = if device.control {
                        "Can control"
                    } else {
                        "Read-only"
                    };
                    group.append(&widgets::settings_row(
                        &device.name,
                        access,
                        Some(revoke.upcast_ref()),
                    ));
                }
            }
            Err(why) => group.append(&widgets::settings_row("Devices", &why, None)),
        }
    });
    section
}

/// The providers a hub knows by name, each with a model and a voice of its
/// own to start from.
const KNOWN: [(&str, &str, &str); 2] = [
    ("xai", "grok-voice-latest", "eve"),
    ("openai", "gpt-realtime-2.1", "marin"),
];

/// The speech-to-speech model a machine's hub uses for voice calls.
pub struct VoiceForm {
    pub root: gtk::Box,
    machine: MachineId,
    for_call: bool,
    provider: gtk::DropDown,
    providers: RefCell<Vec<String>>,
    model: gtk::Entry,
    voice: gtk::Entry,
    key_row: gtk::Widget,
    key: gtk::PasswordEntry,
    notes: gtk::Box,
    spinner: gtk::Spinner,
    turn_off: gtk::Button,
    save: gtk::Button,
    saved: RefCell<Option<VoiceSettings>>,
    engines: RefCell<Vec<EngineChoice>>,
    loading: Cell<bool>,
    busy: Cell<bool>,
    failure: RefCell<Option<String>>,
}

impl VoiceForm {
    fn new(app: &Rc<App>, machine: &str, for_call: bool) -> Rc<Self> {
        let root = widgets::vbox(12);
        let provider = widgets::select(&[], 0);
        let model = widgets::entry("The provider's name for it");
        model.set_width_chars(28);
        let voice = widgets::entry("The provider's name for it");
        voice.set_width_chars(28);
        let key = gtk::PasswordEntry::new();
        key.set_show_peek_icon(true);
        key.set_width_request(260);
        let key_row = widgets::settings_row(
            "API key",
            "Goes to the hub's vault, not kept on this computer",
            Some(key.upcast_ref()),
        );
        let rows = [
            widgets::settings_row("Provider", "", Some(provider.upcast_ref())),
            widgets::settings_row("Model", "", Some(model.upcast_ref())),
            widgets::settings_row("Voice", "", Some(voice.upcast_ref())),
            key_row.clone(),
        ];
        root.append(&widgets::settings_section("Speech-to-speech model", &rows));
        let notes = widgets::vbox(6);
        notes.set_margin_start(4);
        root.append(&notes);
        let buttons = widgets::hbox(8);
        let spinner = widgets::spinner();
        buttons.append(&spinner);
        buttons.append(&widgets::spacer());
        let turn_off = widgets::pill("Turn off", Pill::Normal);
        turn_off.set_tooltip_text(Some("Choose no voice model; calls cannot be placed then"));
        let save = widgets::pill("Save", Pill::Primary);
        buttons.append(&turn_off);
        buttons.append(&save);
        root.append(&buttons);
        let form = Rc::new(Self {
            root,
            machine: machine.to_owned(),
            for_call,
            provider,
            providers: RefCell::new(Vec::new()),
            model,
            voice,
            key_row,
            key,
            notes,
            spinner,
            turn_off,
            save,
            saved: RefCell::new(None),
            engines: RefCell::new(Vec::new()),
            loading: Cell::new(true),
            busy: Cell::new(false),
            failure: RefCell::new(None),
        });
        // A provider's models and voices are its own.
        let weak = Rc::downgrade(&form);
        let app_weak = Rc::downgrade(app);
        form.provider.connect_selected_notify(move |_| {
            if let (Some(form), Some(app)) = (weak.upgrade(), app_weak.upgrade())
                && !form.loading.get()
            {
                form.suggest();
                form.update(&app);
            }
        });
        for entry in [&form.model, &form.voice] {
            let (weak, app_weak) = (Rc::downgrade(&form), Rc::downgrade(app));
            entry.connect_changed(move |_| {
                if let (Some(form), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    form.update(&app);
                }
            });
        }
        let (weak, app_weak) = (Rc::downgrade(&form), Rc::downgrade(app));
        form.key.connect_changed(move |_| {
            if let (Some(form), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                form.update(&app);
            }
        });
        let (weak, app_weak) = (Rc::downgrade(&form), Rc::downgrade(app));
        form.save.connect_clicked(move |_| {
            if let (Some(form), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                let edited = form.edited();
                form.store(&app, Some(edited));
            }
        });
        let (weak, app_weak) = (Rc::downgrade(&form), Rc::downgrade(app));
        form.turn_off.connect_clicked(move |_| {
            if let (Some(form), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                form.store(&app, None);
            }
        });
        form.load(app);
        form
    }

    fn engine(&self) -> String {
        self.providers
            .borrow()
            .get(self.provider.selected() as usize)
            .cloned()
            .unwrap_or_default()
    }

    /// What the hub has, when it is a provider it does not know by name.
    fn custom(&self) -> Option<VoiceSettings> {
        self.saved
            .borrow()
            .clone()
            .filter(|s| !KNOWN.iter().any(|(e, _, _)| *e == s.engine))
    }

    fn is_ready(&self) -> Option<bool> {
        let engine = self.engine();
        self.engines
            .borrow()
            .iter()
            .find(|e| e.name == engine)
            .map(|e| e.ready)
    }

    fn edited(&self) -> VoiceSettings {
        if let Some(custom) = self.custom()
            && custom.engine == self.engine()
        {
            return custom;
        }
        VoiceSettings {
            engine: self.engine(),
            model: self.model.text().trim().to_owned(),
            voice: self.voice.text().trim().to_owned(),
        }
    }

    fn suggest(&self) {
        let engine = self.engine();
        let saved = self.saved.borrow().clone().filter(|s| s.engine == engine);
        let fitting = saved.map(|s| (s.model, s.voice)).or_else(|| {
            KNOWN
                .iter()
                .find(|(e, _, _)| *e == engine)
                .map(|(_, m, v)| (m.to_string(), v.to_string()))
        });
        if let Some((model, voice)) = fitting {
            self.model.set_text(&model);
            self.voice.set_text(&voice);
        }
        self.key.set_text("");
    }

    fn fill_providers(&self) {
        let mut names: Vec<String> = KNOWN.iter().map(|(e, _, _)| e.to_string()).collect();
        if let Some(custom) = self.custom() {
            names.push(custom.engine);
        }
        let labels: Vec<String> = names
            .iter()
            .map(|n| {
                let ready = self
                    .engines
                    .borrow()
                    .iter()
                    .find(|e| &e.name == n)
                    .map(|e| e.ready);
                if ready == Some(false) {
                    format!("{n} — needs an API key")
                } else {
                    n.clone()
                }
            })
            .collect();
        let strings: Vec<&str> = labels.iter().map(String::as_str).collect();
        let chosen = self
            .saved
            .borrow()
            .as_ref()
            .and_then(|s| names.iter().position(|n| *n == s.engine))
            .unwrap_or(0);
        *self.providers.borrow_mut() = names;
        self.provider
            .set_model(Some(&gtk::StringList::new(&strings)));
        self.provider.set_selected(chosen as u32);
    }

    fn load(self: &Rc<Self>, app: &Rc<App>) {
        let can = app
            .state
            .borrow()
            .machine(&self.machine)
            .is_some_and(|m| m.can_change_voice());
        if !can {
            self.loading.set(false);
            self.update(app);
            return;
        }
        self.loading.set(true);
        self.update(app);
        let weak = Rc::downgrade(self);
        app.call(&self.machine, Command::Engines, move |app, answer| {
            let Some(form) = weak.upgrade() else { return };
            match answer {
                Ok(ServerMessage::Engines { engines, .. }) => {
                    *form.engines.borrow_mut() = engines
                        .into_iter()
                        .filter(|e| e.kind == EngineKind::Provider)
                        .collect();
                }
                Ok(_) => {}
                Err(why) => *form.failure.borrow_mut() = Some(why),
            }
            let weak = Rc::downgrade(&form);
            app.call(&form.machine, Command::Voice, move |app, answer| {
                let Some(form) = weak.upgrade() else { return };
                match answer {
                    Ok(ServerMessage::Voice { voice, .. }) => {
                        *form.saved.borrow_mut() = voice.clone();
                        form.fill_providers();
                        match voice {
                            Some(voice) => {
                                form.model.set_text(&voice.model);
                                form.voice.set_text(&voice.voice);
                            }
                            None => form.suggest(),
                        }
                    }
                    Ok(_) => {}
                    Err(why) => *form.failure.borrow_mut() = Some(why),
                }
                form.loading.set(false);
                form.update(app);
            });
        });
    }

    /// Stores a key typed here, then the choice; `None` turns voice off.
    fn store(self: &Rc<Self>, app: &Rc<App>, choice: Option<VoiceSettings>) {
        self.busy.set(true);
        self.update(app);
        let typed = self.key.text().trim().to_owned();
        let weak = Rc::downgrade(self);
        let set_voice = move |app: &Rc<App>, choice: Option<VoiceSettings>| {
            let Some(form) = weak.upgrade() else { return };
            let back = Rc::downgrade(&form);
            app.call(
                &form.machine,
                Command::SetVoice { voice: choice },
                move |app, answer| {
                    let Some(form) = back.upgrade() else { return };
                    form.busy.set(false);
                    match answer {
                        Ok(_) => {
                            *form.failure.borrow_mut() = None;
                            // What the hub has now, and whether its providers have keys.
                            form.load(app);
                        }
                        Err(why) => {
                            *form.failure.borrow_mut() = Some(why);
                            form.update(app);
                        }
                    }
                },
            );
        };
        match choice {
            Some(choice) if self.is_ready() == Some(false) && !typed.is_empty() => {
                // The provider's key is the vault secret named like it.
                let weak = Rc::downgrade(self);
                let command = Command::SetSecret {
                    name: choice.engine.clone(),
                    secret: typed,
                };
                app.call(&self.machine, command, move |app, answer| {
                    let Some(form) = weak.upgrade() else { return };
                    match answer {
                        Ok(_) => {
                            form.key.set_text("");
                            set_voice(app, Some(choice));
                        }
                        Err(why) => {
                            form.busy.set(false);
                            *form.failure.borrow_mut() = Some(why);
                            form.update(app);
                        }
                    }
                });
            }
            choice => set_voice(app, choice),
        }
    }

    fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let Some(machine) = state.machine(&self.machine) else {
            return;
        };
        let can = machine.can_change_voice();
        let custom = self.custom().filter(|c| c.engine == self.engine());
        let enabled = can && !self.loading.get() && !self.busy.get();
        self.provider.set_sensitive(enabled);
        self.model.set_sensitive(enabled && custom.is_none());
        self.voice.set_sensitive(enabled && custom.is_none());
        self.key_row
            .set_visible(custom.is_none() && self.is_ready() == Some(false));
        self.spinner
            .set_visible(can && (self.loading.get() || self.busy.get()));
        let edited = self.edited();
        let complete = !edited.model.is_empty() && !edited.voice.is_empty();
        // Nothing is sent to the hub unless something here differs from what it has.
        let changed =
            Some(&edited) != self.saved.borrow().as_ref() || !self.key.text().trim().is_empty();
        self.save.set_sensitive(enabled && complete && changed);
        self.turn_off
            .set_sensitive(enabled && self.saved.borrow().is_some());

        widgets::clear(&self.notes);
        if !can {
            let why = if machine.connected() {
                "This device is paired read-only".to_owned()
            } else {
                format!("“{}” is not connected", machine.name())
            };
            self.notes.append(&widgets::label(&why, &["detail"]));
        } else if self.for_call && self.saved.borrow().is_none() && !self.loading.get() {
            self.notes.append(&widgets::text(
                "No voice model is chosen for this machine yet. Choose one to call its bots.",
                &["body"],
            ));
        }
        self.notes.append(&widgets::text(
            "A voice call connects this computer's microphone and speaker to a speech-to-speech model. The hub holds the connection to the provider and keeps its key.",
            &["detail"],
        ));
        if let Some(custom) = custom {
            self.notes.append(&widgets::text(
                &format!("“{}” was set up in the hub's voice.toml. Choosing another provider here replaces it.", custom.engine),
                &["detail"],
            ));
        }
        if let Some(why) = self.failure.borrow().as_deref() {
            self.notes.append(&widgets::error_line(why));
        }
    }
}

/// Light, Dark and System as tiles, each with a small picture of the window
/// in that theme; the chosen one pressed and outlined in ink.
fn theme_tiles(app: &Rc<App>, chosen: Theme) -> gtk::Box {
    let tiles = widgets::hbox(8);
    tiles.add_css_class("theme-tiles");
    tiles.set_homogeneous(true);
    for (theme, title) in [
        (Theme::Light, "Light"),
        (Theme::Dark, "Dark"),
        (Theme::System, "System"),
    ] {
        let face = widgets::vbox(8);
        let picture = widgets::hbox(0);
        picture.add_css_class("theme-preview");
        picture.set_halign(gtk::Align::Center);
        match theme {
            Theme::System => {
                picture.append(&window_picture("light"));
                picture.append(&window_picture("dark"));
                picture.add_css_class("halves");
            }
            Theme::Light => picture.append(&window_picture("light")),
            Theme::Dark => picture.append(&window_picture("dark")),
        }
        face.append(&picture);
        let name = widgets::label(title, &["body"]);
        name.set_xalign(0.5);
        face.append(&name);
        let tile = gtk::Button::new();
        tile.set_child(Some(&face));
        tile.add_css_class("theme-tile");
        tile.set_hexpand(true);
        widgets::name(&tile, title);
        if theme == chosen {
            tile.add_css_class("selected");
            tile.update_state(&[gtk::accessible::State::Selected(Some(true))]);
        }
        let weak = Rc::downgrade(app);
        tile.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade()
                && app.state.borrow().theme != theme
            {
                app.set_theme(theme);
            }
        });
        tiles.append(&tile);
    }
    tiles
}

/// A window drawn small in `scheme` (`light` or `dark`): the sidebar, a
/// message and the composer.
fn window_picture(scheme: &str) -> gtk::Box {
    let window = widgets::hbox(0);
    window.add_css_class("mini-window");
    window.add_css_class(scheme);
    window.set_hexpand(true);
    let sidebar = widgets::vbox(3);
    sidebar.add_css_class("mini-sidebar");
    for class in ["mini-row-on", "mini-row", "mini-row"] {
        let row = widgets::vbox(0);
        row.add_css_class(class);
        sidebar.append(&row);
    }
    window.append(&sidebar);
    let centre = widgets::vbox(4);
    centre.set_hexpand(true);
    centre.set_valign(gtk::Align::End);
    centre.add_css_class("mini-centre");
    let bubble = widgets::vbox(0);
    bubble.add_css_class("mini-bubble");
    bubble.set_halign(gtk::Align::End);
    centre.append(&bubble);
    let composer = widgets::vbox(0);
    composer.add_css_class("mini-composer");
    centre.append(&composer);
    window.append(&centre);
    window
}
