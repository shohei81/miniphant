//! The picker and the prompt: what their keys do, and what they list.

use std::cmp::Reverse;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::connect::PAUSE;
use super::run::Where;
use super::{Asks, Content, Desk, Land, Over, Prompt, label};
use crate::key::{Code, Key, symbols};
use crate::picker::{Go, Kind, Picker, Row, Start, by_name, clean, completes, short, shorter};
use crate::reader::Search;
use crate::{
    Effect, Found, Harness, PickerRow, Position, Response, SessionRef, StartOptions, Status, View,
    command, fuzzy, icon,
};

impl Desk {
    /// The text of the native field of the prompt or the picker changed.
    pub fn typed(&mut self, text: &str) -> Response {
        let mut out = Vec::new();
        self.last_key = Some(Instant::now());
        self.type_in(text, &mut out);
        self.respond(true, out)
    }

    fn type_in(&mut self, text: &str, out: &mut Vec<Effect>) {
        match self.over.take() {
            Some(Over::Prompt(mut prompt)) => {
                if prompt.text != text {
                    prompt.text = text.into();
                    self.look_ahead(&prompt, out);
                }
                self.over = Some(Over::Prompt(prompt));
            }
            Some(Over::Picker(mut picker)) => {
                if picker.query != text && self.connect_shown(&picker.kind).is_none() {
                    self.query(&mut picker, text.into(), out);
                }
                self.over = Some(Over::Picker(picker));
            }
            over => self.over = over,
        }
    }

    /// A key that was held came out as text for the field.
    pub(super) fn type_on(&mut self, c: char, out: &mut Vec<Effect>) {
        let text = match &self.over {
            Some(Over::Prompt(prompt)) => &prompt.text,
            Some(Over::Picker(picker)) => &picker.query,
            Some(Over::Invite(_)) | None => return,
        };
        self.type_in(&format!("{text}{c}"), out);
    }

    /// The keys that are not text for the field. False for all others.
    pub(super) fn over_key(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        let gives_up = key.is(Code::Esc) || key == Key::ctrl('c');
        match self.over.take() {
            Some(Over::Prompt(prompt)) => {
                if gives_up {
                    self.cancel(prompt, out);
                } else if key.is(Code::Enter) {
                    self.accept(prompt, out);
                } else {
                    self.over = Some(Over::Prompt(prompt));
                    return false;
                }
            }
            Some(Over::Invite(invite)) => return self.invite_key(invite, key, out),
            Some(Over::Picker(picker)) if self.connect_shown(&picker.kind).is_some() => {
                self.over = Some(Over::Picker(picker));
                return self.connect_key(key, gives_up, out);
            }
            Some(Over::Picker(mut picker)) => {
                if gives_up {
                    self.find_since = None;
                    return true;
                }
                if picker.came_at.take_if(|at| at.elapsed() < PAUSE).is_some() {
                    picker.came_at = Some(Instant::now());
                    self.over = Some(Over::Picker(picker));
                    return !key.cmd;
                }
                picker.came_at = None;
                let place = match key.code {
                    Code::Enter if key.is(Code::Enter) => Some(Where::Here),
                    Code::Char('v') if key == Key::ctrl('v') => Some(Where::Right),
                    Code::Char('x') if key == Key::ctrl('x') => Some(Where::Below),
                    Code::Char('t') if key == Key::ctrl('t') => Some(Where::Tab),
                    _ => None,
                };
                if let Some(place) = place {
                    self.pick(picker, place, out);
                    return true;
                }
                let taken = if key.is(Code::Down) || key == Key::ctrl('n') {
                    self.choose(&mut picker, 1);
                    true
                } else if key.is(Code::Up) || key == Key::ctrl('p') {
                    self.choose(&mut picker, -1);
                    true
                } else if key.is(Code::Tab) {
                    self.complete(&mut picker, out);
                    true
                } else if key == Key::ctrl('w') {
                    let home = match &picker.kind {
                        Kind::Start(start) => self.home(&start.machine),
                        _ => "",
                    };
                    let query = shorter(&picker.query, home);
                    self.query(&mut picker, query, out);
                    true
                } else {
                    key.is(Code::Backspace)
                        && picker.query.is_empty()
                        && self.forget_lead(&mut picker, out)
                };
                self.over = Some(Over::Picker(picker));
                return taken;
            }
            None => return false,
        }
        true
    }

    // ── The prompt ─────────────────────────────────────────────────────

    pub(super) fn ask_search(&mut self, back: bool) {
        let pane = self.pane();
        let from = pane.text.as_ref().and_then(|text| text.cursor());
        let asks = Asks::Search {
            back,
            from: from.unwrap_or_default(),
            place: pane.place(),
            before: self.search.clone(),
        };
        self.prompt(asks, String::new());
    }

    pub(super) fn ask_filter(&mut self) {
        let before = self.sidebar.filter.clone();
        self.prompt(
            Asks::Filter {
                before: before.clone(),
            },
            before,
        );
    }

    pub(super) fn ask_name(&mut self, session: SessionRef) {
        let name = self
            .info(&session)
            .map(|info| info.name.clone())
            .unwrap_or_default();
        self.prompt(Asks::Name(session), name);
    }

    fn prompt(&mut self, asks: Asks, text: String) {
        self.over = Some(Over::Prompt(Prompt { asks, text }));
    }

    /// Shows what the text typed so far would find.
    fn look_ahead(&mut self, prompt: &Prompt, out: &mut Vec<Effect>) {
        match &prompt.asks {
            Asks::Search {
                back, from, place, ..
            } => {
                self.back_to(*from, place, out);
                self.marks = true;
                self.search = Some(Search {
                    query: prompt.text.clone(),
                    back: *back,
                    whole: false,
                });
                if !prompt.text.is_empty() {
                    self.next_match(*back, 1, out);
                }
            }
            Asks::Filter { .. } => {
                self.sidebar.filter = prompt.text.clone();
                self.keep_sidebar_cursor();
            }
            Asks::Name(_) => {}
        }
    }

    fn back_to(&mut self, from: Position, place: &super::Place, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let pane = self.pane_mut();
        if let Some(text) = &mut pane.text {
            text.go_to(from);
        } else if pane.place() != *place {
            pane.go_back_to(place.clone());
            if let Some(seq) = self.seq_here() {
                out.push(Effect::Reveal { window, seq });
            }
        }
    }

    pub(super) fn cancel(&mut self, prompt: Prompt, out: &mut Vec<Effect>) {
        match prompt.asks {
            Asks::Search {
                from,
                place,
                before,
                ..
            } => {
                self.back_to(from, &place, out);
                self.marks = false;
                self.search = before;
            }
            Asks::Filter { before } => {
                self.sidebar.filter = before;
                self.keep_sidebar_cursor();
            }
            Asks::Name(_) => {}
        }
    }

    fn accept(&mut self, prompt: Prompt, out: &mut Vec<Effect>) {
        match prompt.asks {
            Asks::Search { back, before, .. } if prompt.text.is_empty() => {
                // As Vim does: the last one again.
                self.search = before.map(|search| Search { back, ..search });
                self.next_match(back, 1, out);
            }
            Asks::Search { .. } => {
                if !self.is_found() {
                    self.not_found();
                }
            }
            Asks::Filter { .. } => {}
            Asks::Name(session) => {
                let name = prompt.text.trim();
                out.push(Effect::Rename {
                    session,
                    name: (!name.is_empty()).then(|| name.into()),
                });
            }
        }
    }

    // ── The picker ─────────────────────────────────────────────────────

    fn open_picker(&mut self, kind: Kind, out: &mut Vec<Effect>) {
        let mut picker = Picker::new(kind);
        self.list(&mut picker, Some(out));
        self.over = Some(Over::Picker(Box::new(picker)));
    }

    pub(super) fn pick_start(&mut self, out: &mut Vec<Effect>) {
        let here = self.session_near();
        let Some(machine) = self.start_machine(here.as_ref()) else {
            return;
        };
        let start = self.start_on(machine, here.as_ref());
        self.open_picker(Kind::Start(start), out);
    }

    pub(super) fn pick_session(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Sessions, out);
    }

    pub(super) fn pick_command(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Commands, out);
    }

    pub(super) fn pick_machine(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Machines, out);
        out.push(Effect::FindMachines);
    }

    /// The system opened the app with a link. It stands in the picker *Add a
    /// machine*, and nothing is done with it before the user says so. What
    /// they were typing elsewhere meanwhile, `<CR>` too, goes nowhere until
    /// they pause for half a second.
    pub fn offer_link(&mut self, link: &str) -> Response {
        let mut out = Vec::new();
        self.interrupt(&mut out);
        self.pick_machine(&mut out);
        self.type_in(link, &mut out);
        if let Some(Over::Picker(picker)) = &mut self.over {
            picker.came_at = Some(Instant::now());
        }
        self.respond(true, out)
    }

    pub(super) fn pick_file(&mut self, session: SessionRef, text: bool, out: &mut Vec<Effect>) {
        let kind = if text {
            Kind::Text(session)
        } else {
            Kind::Files(session)
        };
        self.open_picker(kind, out);
        if !text {
            self.find(out);
        }
    }

    /// The machine a new session starts on: that of `here`, else the first
    /// there is. Says so when there is none.
    pub(super) fn start_machine(&mut self, here: Option<&SessionRef>) -> Option<String> {
        let ready = |id: &str| {
            self.machine(id)
                .is_some_and(|machine| machine.connected && machine.control)
        };
        if let Some(here) = here
            && ready(&here.machine)
        {
            return Some(here.machine.clone());
        }
        let first = self
            .machines
            .iter()
            .find(|machine| ready(&machine.id))
            .map(|machine| machine.id.clone());
        if first.is_none() {
            let problem = self.tr(
                "No machine is connected that this device may start sessions on",
                "セッションを開始できるマシンに接続していません",
            );
            self.say(problem, true);
        }
        first
    }

    fn start_on(&self, machine: String, here: Option<&SessionRef>) -> Start {
        Start {
            harness: self.harness_for(&machine, self.harness.as_deref()),
            here: here
                .filter(|here| here.machine == machine)
                .and_then(|here| self.info(here)?.cwd.clone()),
            machine,
            ..Start::default()
        }
    }

    /// The harness of that name, or the first there is.
    fn harness_for(&self, machine: &str, name: Option<&str>) -> Option<Harness> {
        let harnesses = &self.start_options.get(machine)?.harnesses;
        harnesses
            .iter()
            .find(|harness| Some(harness.name.as_str()) == name)
            .or(harnesses.first())
            .cloned()
    }

    /// `~` until the machine has told.
    pub(super) fn home(&self, machine: &str) -> &str {
        self.start_options
            .get(machine)
            .map_or("~", |options| options.home.as_str())
    }

    pub(super) fn start_options_changed(&mut self, machine: &str) {
        let harness = self.harness_for(machine, self.harness.as_deref());
        let home = self.home(machine).to_string();
        if let Some(Over::Picker(picker)) = &mut self.over
            && let Kind::Start(start) = &mut picker.kind
            && start.machine == machine
        {
            start.harness = start.harness.take().or(harness);
            start.listed = std::mem::take(&mut start.listed)
                .into_iter()
                .map(|(folder, names)| (from_home(&folder, &home), names))
                .collect();
            self.refresh_picker();
        }
    }

    pub(super) fn folders_listed(&mut self, machine: &str, path: &str, folders: Vec<String>) {
        let path = clean(&from_home(path, self.home(machine)));
        if let Some(Over::Picker(picker)) = &mut self.over
            && let Kind::Start(start) = &mut picker.kind
            && start.machine == machine
        {
            start.listed.insert(path, Some(folders));
            self.refresh_picker();
        }
    }

    /// What the picker lists changed. The chosen row stays chosen.
    pub(super) fn refresh_picker(&mut self) {
        let mut picker = match self.over.take() {
            // What is being added stays where it is.
            Some(Over::Picker(picker)) if self.connect_shown(&picker.kind).is_none() => picker,
            over => {
                self.over = over;
                return;
            }
        };
        let chosen = (picker.chosen > 0)
            .then(|| picker.rows.get(picker.chosen).map(|row| row.go.clone()))
            .flatten();
        self.list(&mut picker, None);
        let at = chosen.and_then(|go| picker.rows.iter().position(|row| row.go == go));
        picker.chosen = at.unwrap_or(0);
        self.complete_quietly(&mut picker);
        self.over = Some(Over::Picker(picker));
    }

    fn query(&mut self, picker: &mut Picker, query: String, out: &mut Vec<Effect>) {
        picker.query = query;
        picker.chosen = 0;
        if let Kind::Start(start) = &mut picker.kind {
            picker.query = self.read_lead(start, &picker.query);
        }
        self.list(picker, Some(out));
    }

    /// Fills the rows for the query. Folders not yet looked into are asked
    /// for through `out`.
    fn list(&mut self, picker: &mut Picker, out: Option<&mut Vec<Effect>>) {
        match &mut picker.kind {
            Kind::Start(start) => {
                let unknown = StartOptions {
                    home: "~".into(),
                    ..StartOptions::default()
                };
                let known = self.start_options.get(&start.machine);
                let options = known.unwrap_or(&unknown);
                let folder = start.folder(&picker.query, options);
                if let (Some(folder), Some(out)) = (&folder, out)
                    && !start.listed.contains_key(folder)
                {
                    start.listed.insert(folder.clone(), None);
                    out.push(Effect::ListFolders {
                        machine: start.machine.clone(),
                        path: folder.clone(),
                    });
                }
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |now| now.as_secs());
                picker.rows = start.rows(&picker.query, options, now, self.japanese);
                picker.busy = match &folder {
                    Some(folder) => start.listed.get(folder).is_none_or(Option::is_none),
                    None => known.is_none(),
                };
                self.complete_quietly(picker);
            }
            Kind::Sessions => picker.rows = self.session_rows(&picker.query),
            Kind::Commands => picker.rows = self.command_rows(&picker.query),
            Kind::Machines => picker.rows = self.machine_rows(&picker.query),
            Kind::Files(_) | Kind::Text(_) => {
                if out.is_none() {
                    return;
                }
                // Without a query all files are listed, but no text.
                picker.busy = matches!(picker.kind, Kind::Files(_)) || !picker.query.is_empty();
                self.find_since = picker.busy.then(Instant::now);
                if !picker.busy {
                    picker.rows.clear();
                    // What is still searched for comes too late.
                    self.asks += 1;
                }
            }
        }
    }

    /// The end of the name `<Tab>` would complete.
    fn complete_quietly(&self, picker: &mut Picker) {
        if let Kind::Start(start) = &picker.kind {
            let ghost = self
                .start_options
                .get(&start.machine)
                .map(|options| start.ghost(picker, options));
            picker.ghost = ghost.unwrap_or_default();
        }
    }

    fn choose(&mut self, picker: &mut Picker, by: i32) {
        picker.choose(by);
        self.complete_quietly(picker);
    }

    fn complete(&mut self, picker: &mut Picker, out: &mut Vec<Effect>) {
        if let Kind::Start(start) = &picker.kind
            && let Some(options) = self.start_options.get(&start.machine)
            && let Some(query) = start.complete(picker, options)
        {
            self.query(picker, query, out);
        }
    }

    /// Takes a machine and a harness off the front of the query.
    fn read_lead(&self, start: &mut Start, query: &str) -> String {
        let mut query = query;
        if let Some((name, rest)) = query.split_once(':')
            && !name.is_empty()
            && !name.contains(['/', '~'])
            && let Some(machine) = self.machine_named(name)
        {
            if machine != start.machine {
                let harness = start.harness.take().map(|harness| harness.name);
                *start = self.start_on(machine, self.session_near().as_ref());
                if let Some(harness) = harness {
                    start.harness = self.harness_for(&start.machine, Some(&harness));
                }
            }
            query = rest.trim_start();
        }
        if let Some((word, rest)) = query.split_once(char::is_whitespace)
            && !word.is_empty()
            && let Some(harness) = self.harness_named(&start.machine, word)
        {
            start.harness = Some(harness);
            query = rest.trim_start();
        }
        query.into()
    }

    /// The one machine to start on whose name begins so.
    fn machine_named(&self, name: &str) -> Option<String> {
        let machines = self
            .machines
            .iter()
            .filter(|machine| machine.connected && machine.control);
        only(machines, name.trim(), |machine| {
            [&machine.name, &machine.id]
        })
        .map(|machine| machine.id.clone())
    }

    fn harness_named(&self, machine: &str, word: &str) -> Option<Harness> {
        let harnesses = self.start_options.get(machine)?.harnesses.iter();
        only(harnesses, word, |harness| [&harness.name, &harness.title]).cloned()
    }

    /// `<BS>` in the empty field: what stands before it goes back to what it
    /// was.
    fn forget_lead(&mut self, picker: &mut Picker, out: &mut Vec<Effect>) -> bool {
        let Kind::Start(start) = &mut picker.kind else {
            return false;
        };
        let here = self.session_near();
        let Some(machine) = self.start_machine(here.as_ref()) else {
            return false;
        };
        let first = self.start_on(machine, here.as_ref());
        if first.machine == start.machine && first.harness == start.harness {
            return false;
        }
        *start = first;
        picker.chosen = 0;
        self.list(picker, Some(out));
        true
    }

    // ── What is in the lists ───────────────────────────────────────────

    /// Those that wait, then the ones the user was in last.
    fn session_rows(&self, query: &str) -> Vec<Row> {
        let current = self.pane().content.session();
        let mut rows = Vec::new();
        for machine in &self.machines {
            for info in &machine.sessions {
                let session = SessionRef {
                    machine: machine.id.clone(),
                    session: info.id.clone(),
                };
                let mut text = label(info);
                if let Some(title) = info.title.as_ref().filter(|title| **title != info.name) {
                    text = format!("{text}  {title}");
                }
                let Some(found) = fuzzy::find(query, &text) else {
                    continue;
                };
                let mut detail = info
                    .cwd
                    .as_deref()
                    .map_or_else(String::new, |cwd| short(cwd, self.home(&machine.id)));
                if let Some(mark) = self.mark(&session) {
                    detail = format!("{mark}  {detail}");
                }
                if self.machines.len() > 1 {
                    detail = format!("{detail}  {}", machine.name);
                }
                let last_used = self.recent.iter().position(|other| *other == session);
                let order = (
                    info.status != Status::Blocked,
                    Reverse(found.score),
                    current == Some(&session),
                    last_used.unwrap_or(usize::MAX),
                );
                let row = Row {
                    shown: PickerRow {
                        group: String::new(),
                        text,
                        detail,
                        matched: found.at,
                        status: Some(info.status),
                        icon: Some(icon::agent(info.agent.as_deref())),
                    },
                    go: Go::Session(session),
                };
                rows.push((order, row));
            }
        }
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn command_rows(&self, query: &str) -> Vec<Row> {
        let mut rows: Vec<(i32, Row)> = command::ALL
            .iter()
            .filter(|spec| !spec.reads())
            .filter_map(|spec| {
                let title = spec.title(self.japanese);
                // Also by its name, which is English in every language.
                let by_title = fuzzy::find(query, title);
                let by_name = fuzzy::find(query, spec.name);
                let score = by_title.iter().chain(&by_name).map(|found| found.score);
                let score = score.max()?;
                let row = Row {
                    shown: PickerRow {
                        group: String::new(),
                        text: title.into(),
                        detail: self
                            .keymap
                            .bound(spec.name)
                            .first()
                            .map(|keys| symbols(keys, self.mac))
                            .unwrap_or_default(),
                        matched: by_title.map(|found| found.at).unwrap_or_default(),
                        status: None,
                        icon: spec.icon().map(Into::into),
                    },
                    go: Go::Command(spec.name),
                };
                Some((score, row))
            })
            .collect();
        rows.sort_by_key(|(score, _)| Reverse(*score));
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// Searches the files for the query as it is now.
    pub(super) fn find(&mut self, out: &mut Vec<Effect>) {
        self.find_since = None;
        let Some(Over::Picker(picker)) = &self.over else {
            return self.find_offers(out);
        };
        let (session, text) = match &picker.kind {
            Kind::Files(session) => (session.clone(), false),
            Kind::Text(session) => (session.clone(), true),
            _ => return,
        };
        self.asks += 1;
        out.push(Effect::Find {
            ask: self.asks,
            session,
            text,
            query: picker.query.clone(),
        });
    }

    pub(super) fn found(&mut self, found: Vec<Found>) {
        let Some(Over::Picker(picker)) = &mut self.over else {
            return self.offer_files(found);
        };
        let is_text = match picker.kind {
            Kind::Files(_) => false,
            Kind::Text(_) => true,
            _ => return,
        };
        let search = Search {
            query: picker.query.clone(),
            back: false,
            whole: false,
        };
        picker.rows = found
            .into_iter()
            .map(|Found { path, line, text }| {
                let shown = if is_text {
                    let text = text.trim();
                    PickerRow {
                        group: String::new(),
                        text: text.into(),
                        detail: match line {
                            Some(line) => format!("{path}:{line}"),
                            None => path.clone(),
                        },
                        matched: search
                            .in_line(text)
                            .into_iter()
                            .flat_map(|(from, to)| from..to)
                            .collect(),
                        status: None,
                        icon: Some(icon::file(&path).into()),
                    }
                } else {
                    let matched = fuzzy::find(&picker.query, &path);
                    let matched = matched.map(|found| found.at).unwrap_or_default();
                    let (name, folder, matched) = by_name(&path, matched);
                    PickerRow {
                        group: String::new(),
                        icon: Some(icon::file(&path).into()),
                        text: name.into(),
                        detail: folder.into(),
                        matched,
                        status: None,
                    }
                };
                Row {
                    shown,
                    go: Go::File { path, line },
                }
            })
            .collect();
        picker.chosen = 0;
        // The query may have changed since; its answer is still to come.
        picker.busy = self.find_since.is_some();
    }

    // ── Choosing ───────────────────────────────────────────────────────

    /// On a row of the picker.
    pub(super) fn pick_row(&mut self, index: u32, out: &mut Vec<Effect>) {
        match self.over.take() {
            Some(Over::Picker(mut picker))
                if (index as usize) < picker.rows.len()
                    && picker.came_at.is_none_or(|at| at.elapsed() >= PAUSE) =>
            {
                picker.chosen = index as usize;
                self.pick(picker, Where::Here, out);
            }
            over => self.over = over,
        }
    }

    fn pick(&mut self, picker: Box<Picker>, place: Where, out: &mut Vec<Effect>) {
        let Some(row) = picker.rows.get(picker.chosen) else {
            self.over = Some(Over::Picker(picker));
            return;
        };
        self.find_since = None;
        match (row.go.clone(), &picker.kind) {
            (Go::Folder(cwd), Kind::Start(start)) => {
                let Some(harness) = &start.harness else {
                    let name = self
                        .machine(&start.machine)
                        .map_or("", |machine| &machine.name);
                    let problem = if self.japanese {
                        format!("{name}にはエージェントが入っていません")
                    } else {
                        format!("There is no agent on {name}")
                    };
                    self.say(&problem, true);
                    self.over = Some(Over::Picker(picker));
                    return;
                };
                let harness = harness.name.clone();
                let machine = start.machine.clone();
                if let Some(window) = self.window_for(place) {
                    self.harness = Some(harness.clone());
                    self.start(window, machine, cwd, Some(harness), None, out);
                }
            }
            (Go::Session(session), _) => self.go_to_session(session, place),
            (Go::File { path, line }, Kind::Files(session) | Kind::Text(session)) => {
                let view = View::File {
                    session: session.clone(),
                    path,
                };
                self.open_view(view, line.map(Land::at), place, out);
            }
            (Go::Command(command), _) => self.execute(command, None, out),
            (Go::Add(candidate), _) => {
                self.over = Some(Over::Picker(picker));
                self.add_machine(candidate, out);
            }
            _ => {}
        }
    }

    /// The session whose folder something new starts in: the one here or, in
    /// an empty window, the one the user was in last.
    pub(super) fn session_near(&self) -> Option<SessionRef> {
        self.session_here().or_else(|| {
            let mut recent = self.recent.iter();
            recent.find(|session| self.info(session).is_some()).cloned()
        })
    }

    /// The session the user is in or, in the sidebar, looks at.
    pub(super) fn session_here(&self) -> Option<SessionRef> {
        if self.sidebar.focused {
            return self.sidebar.cursor.clone();
        }
        let pane = self.pane();
        match &pane.content {
            Content::Empty => None,
            content => content.session().or(pane.under.as_ref()).cloned(),
        }
    }
}

/// The one a word means: it is one of its names, or begins one of its names
/// and none of another.
fn only<'a, T>(
    all: impl Iterator<Item = &'a T> + Clone,
    word: &str,
    names: impl Fn(&'a T) -> [&'a String; 2],
) -> Option<&'a T> {
    let word = word.to_lowercase();
    let exact = |item: &&'a T| names(item).iter().any(|name| name.to_lowercase() == word);
    if let Some(item) = all.clone().find(exact) {
        return Some(item);
    }
    let mut begun = all.filter(|item| {
        names(item)
            .iter()
            .any(|name| completes(&word, name).is_some())
    });
    let item = begun.next()?;
    begun.next().is_none().then_some(item)
}

/// `~` written out, once the home folder is known.
fn from_home(path: &str, home: &str) -> String {
    match path.strip_prefix('~') {
        Some(below) if below.is_empty() || below.starts_with('/') => format!("{home}{below}"),
        _ => path.into(),
    }
}
