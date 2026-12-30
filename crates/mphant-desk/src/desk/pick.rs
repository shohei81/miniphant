//! The picker and the prompt: what their keys do, and what they list.

use std::cmp::Reverse;

use super::connect::PAUSE;
use super::near::Near;
use super::run::Where;
use super::start::{PARTS, part_of};
use super::{Asks, Content, Desk, Over, Prompt, label, with_comment};
use crate::clock::Instant;
use crate::command::{self, Does, Spec};
use crate::key::{Code, Key};
use crate::keymap::Scope;
use crate::links;
use crate::picker::{Go, Kind, Line, Picker, Row, Said, Start, by_name, clean, short, shorter};
use crate::reader::Search;
use crate::{
    Effect, Found, FoundFolders, ListedFolder, PickerRow, Position, Response, SessionRef,
    StartOptions, Status, StripPart, Target, View, fuzzy, icon,
};

/// The hubs that find folders by their names, by their protocol.
const FINDS_FOLDERS: u32 = 23;

impl Desk {
    /// The text of the native field of the prompt or the picker changed.
    pub fn typed(&mut self, text: &str) -> Response {
        let mut out = Vec::new();
        self.last_key = Some(Instant::now());
        self.type_in(text, &mut out);
        self.respond(true, out)
    }

    pub(super) fn type_in(&mut self, text: &str, out: &mut Vec<Effect>) {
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
            Some(Over::Invite(_) | Over::End(_)) | None => return,
        };
        self.type_in(&format!("{text}{c}"), out);
    }

    /// The keys that are not text for the field. False for all others.
    pub(super) fn over_key(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        let ends = ["pick.close", "pick.open"];
        let ends = self.keymap.means(Scope::Picker, key, &ends);
        let gives_up = ends == Some("pick.close");
        match self.over.take() {
            Some(Over::Prompt(prompt)) => match ends {
                Some("pick.close") => self.cancel(prompt, out),
                Some(_) => self.accept(prompt, out),
                None => {
                    self.over = Some(Over::Prompt(prompt));
                    return false;
                }
            },
            Some(Over::Invite(invite)) => return self.invite_key(invite, key, out),
            Some(Over::End(ending)) => return self.ending_key(ending, key, out),
            Some(Over::Picker(picker)) if self.connect_shown(&picker.kind).is_some() => {
                self.over = Some(Over::Picker(picker));
                return self.connect_key(key, gives_up, out);
            }
            Some(Over::Picker(picker)) => return self.picker_key(picker, key, out),
            None => return false,
        }
        true
    }

    fn picker_key(&mut self, mut picker: Box<Picker>, key: Key, out: &mut Vec<Effect>) -> bool {
        let does = self.means_in(&picker, key);
        if does != Some("pick.close") {
            if picker.came_at.take_if(|at| at.elapsed() < PAUSE).is_some() {
                picker.came_at = Some(Instant::now());
                self.over = Some(Over::Picker(picker));
                return !key.cmd;
            }
            picker.came_at = None;
        }
        // As in Vim, there is no line any more.
        let is_line = matches!(&picker.kind, Kind::Line(line) if !line.all);
        if is_line && key.is(Code::Backspace) && picker.query.is_empty() {
            self.leave_line(&picker);
            self.find_since = None;
            return true;
        }
        let Some(does) = does else {
            self.over = Some(Over::Picker(picker));
            return self.runs_from_picker(key, out);
        };
        self.does_in_picker(picker, does, out);
        true
    }

    /// The same by its name, for whatever has a field now. False when nothing
    /// has.
    pub(super) fn does_in_field(&mut self, does: &'static str, out: &mut Vec<Effect>) -> bool {
        match self.over.take() {
            Some(Over::Picker(picker)) if self.connect_shown(&picker.kind).is_none() => {
                self.does_in_picker(picker, does, out);
            }
            Some(Over::Prompt(prompt)) => match does {
                "pick.close" => self.cancel(prompt, out),
                "pick.open" => self.accept(prompt, out),
                _ => self.over = Some(Over::Prompt(prompt)),
            },
            over => {
                self.over = over;
                return false;
            }
        }
        true
    }

    fn does_in_picker(
        &mut self,
        mut picker: Box<Picker>,
        does: &'static str,
        out: &mut Vec<Effect>,
    ) {
        match does {
            "pick.close" => {
                self.find_since = None;
                self.leave_line(&picker);
                if self.leave_choices(&mut picker, out) {
                    self.over = Some(Over::Picker(picker));
                }
                return;
            }
            "pick.open" => {
                self.pick(picker, Where::Here, out);
                return;
            }
            "pick.open_right" => {
                self.pick(picker, Where::Right, out);
                return;
            }
            "pick.open_below" => {
                self.pick(picker, Where::Below, out);
                return;
            }
            "pick.open_tab" => {
                self.pick(picker, Where::Tab, out);
                return;
            }
            "pick.end" => {
                self.over = Some(Over::Picker(picker));
                self.end_chosen(out);
                return;
            }
            "pick.next" | "pick.previous" => {
                let is_next = does == "pick.next";
                if !self.walk_lines(&mut picker, !is_next, out) {
                    self.choose(&mut picker, if is_next { 1 } else { -1 });
                }
            }
            "pick.half_down" | "pick.half_up" => {
                picker.scroll(does == "pick.half_down");
                self.complete_quietly(&mut picker);
            }
            "pick.complete" => self.complete(&mut picker, out),
            "pick.delete_word" => {
                let home = match &picker.kind {
                    Kind::Start(start) => self.home(&start.machine),
                    _ => "",
                };
                let query = shorter(&picker.query, home);
                self.query(&mut picker, query, out);
            }
            part => {
                if let Some(part) = part_of(part) {
                    self.choose_part(&mut picker, part, out);
                }
            }
        }
        self.over = Some(Over::Picker(picker));
    }

    /// What a key does in this picker: some mean something in one kind alone.
    fn means_in(&self, picker: &Picker, key: Key) -> Option<&'static str> {
        let mut among = vec![
            "pick.next",
            "pick.previous",
            "pick.half_down",
            "pick.half_up",
            "pick.open",
            "pick.open_right",
            "pick.open_below",
            "pick.open_tab",
            "pick.complete",
            "pick.delete_word",
            "pick.close",
        ];
        match picker.kind {
            // It comes before the split, which has another key.
            Kind::Sessions => {
                among.push("pick.end");
                let ends = self.keymap.means(Scope::Picker, key, &["pick.end"]);
                if ends.is_some() {
                    return ends;
                }
            }
            Kind::Start(_) => among.extend(PARTS.map(|(name, _)| name)),
            _ => {}
        }
        self.keymap.means(Scope::Picker, key, &among)
    }

    /// Whatever else the user bound for pickers: it leaves this one, unless it
    /// stands for other keys.
    fn runs_from_picker(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        let bind = self.keymap.look(Scope::Picker, &[key]).bind;
        let bind = bind.filter(|bind| match bind.does {
            Does::Command(name) => !name.starts_with("pick."),
            _ => true,
        });
        let Some(bind) = bind.cloned() else {
            return false;
        };
        if !matches!(bind.does, Does::Keys(_)) {
            self.interrupt(out);
        }
        self.run_bind(&bind, None, out);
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

    pub(super) fn prompt(&mut self, asks: Asks, text: String) {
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
                self.search = Some(Search::new(prompt.text.clone(), *back, false));
                if self.in_page() {
                    self.find_in_page(*back, true, out);
                } else if !prompt.text.is_empty() {
                    self.next_match(*back, 1, out);
                }
            }
            Asks::Filter { .. } => {
                self.sidebar.filter = prompt.text.clone();
                self.keep_sidebar_cursor(0);
            }
            Asks::Name(_) | Asks::Tab | Asks::Comment { .. } => {}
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
                if self.in_page() {
                    self.find_in_page(false, false, out);
                }
            }
            Asks::Filter { before } => {
                self.sidebar.filter = before;
                self.keep_sidebar_cursor(0);
            }
            Asks::Name(_) | Asks::Tab | Asks::Comment { .. } => {}
        }
    }

    fn accept(&mut self, prompt: Prompt, out: &mut Vec<Effect>) {
        match prompt.asks {
            Asks::Search { back, before, .. } if prompt.text.is_empty() => {
                // As Vim does: the last one again.
                self.search = before.map(|search| search.turned(back));
                self.next_match(back, 1, out);
            }
            Asks::Search { .. } => {
                if !self.is_found() {
                    self.not_found();
                }
            }
            Asks::Filter { .. } => {}
            Asks::Tab => self.name_tab(&prompt.text),
            Asks::Name(session) => {
                let name = prompt.text.trim();
                out.push(Effect::Rename {
                    session,
                    name: (!name.is_empty()).then(|| name.into()),
                });
            }
            Asks::Comment { to, quote } if self.info(&to).is_none() => {
                out.push(Effect::Copy(with_comment(&quote, prompt.text.trim())));
                let text = self.tr(
                    "Copied, to paste to another agent: the one it was for has ended",
                    "コピーしました。送り先が終了したため、ほかのエージェントに貼り付けてください",
                );
                self.say(text, false);
            }
            Asks::Comment { to, quote } => self.add_quote(to, &quote, prompt.text.trim()),
        }
    }

    // ── The picker ─────────────────────────────────────────────────────

    pub(super) fn open_picker(&mut self, kind: Kind, out: &mut Vec<Effect>) {
        let mut picker = Picker::new(kind);
        self.list(&mut picker, Some(out));
        self.over = Some(Over::Picker(Box::new(picker)));
    }

    pub(super) fn pick_start(&mut self, out: &mut Vec<Effect>) {
        // Another machine is there to choose, and never chosen by itself.
        let near = self.near();
        let is_away = |near: &Near| !self.is_ready(&near.machine) && self.has_other(&near.machine);
        let near = match near.filter(is_away) {
            Some(near) => {
                self.reach(&near.machine);
                near
            }
            None => match self.start_near(out) {
                Some(near) => near,
                None => return,
            },
        };
        let mut start = self.start_on(near.machine, near.session.as_ref());
        let refused = self.refused.take();
        let refused = refused.filter(|(machine, _)| *machine == start.machine);
        start.worktree = refused.map(|(_, worktree)| worktree);
        self.open_picker(Kind::Start(Box::new(start)), out);
    }

    pub(super) fn pick_session(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Sessions, out);
        self.ask_conversations(out);
    }

    pub(super) fn pick_past(&mut self, out: &mut Vec<Effect>) {
        self.open_picker(Kind::Past, out);
        self.ask_conversations(out);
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
        let machine = self.machine(&session.machine);
        if machine.is_some_and(|machine| !machine.connected) {
            return self.want(&session.machine);
        }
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

    pub(super) fn start_on(&self, machine: String, here: Option<&SessionRef>) -> Start {
        Start {
            here: here
                .filter(|here| here.machine == machine)
                .and_then(|here| self.info(here)?.cwd.clone()),
            machine,
            ..Start::default()
        }
    }

    /// `~` until the machine has told.
    pub(super) fn home(&self, machine: &str) -> &str {
        self.start_options
            .get(machine)
            .map_or("~", |options| options.home.as_str())
    }

    pub(super) fn start_options_changed(&mut self, machine: &str) {
        let home = self.home(machine).to_string();
        if let Some(Over::Picker(picker)) = &mut self.over
            && let Kind::Start(start) = &mut picker.kind
            && start.machine == machine
        {
            start.listed = std::mem::take(&mut start.listed)
                .into_iter()
                .map(|(folder, names)| (from_home(&folder, &home), names))
                .collect();
            self.refresh_picker();
        }
    }

    pub(super) fn folders_listed(&mut self, machine: &str, path: &str, folders: Vec<ListedFolder>) {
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
        // `<C-x>` ends the chosen session, so no other one takes its place by
        // itself. After that one is gone the next is chosen.
        let ends = matches!(picker.kind, Kind::Sessions);
        let place = picker.chosen;
        let chosen = picker.rows.get(place).filter(|_| ends || place > 0);
        let chosen = chosen.map(|row| row.go.clone());
        self.list(&mut picker, None);
        let at = chosen.and_then(|go| picker.rows.iter().position(|row| row.go == go));
        let last = picker.rows.len().saturating_sub(1);
        picker.chosen = at.unwrap_or(if ends { place.min(last) } else { 0 });
        self.complete_quietly(&mut picker);
        self.over = Some(Over::Picker(picker));
    }

    pub(super) fn query(&mut self, picker: &mut Picker, mut query: String, out: &mut Vec<Effect>) {
        self.leave_line(picker);
        if let Kind::Line(line) = &mut picker.kind {
            // `:` in the list of commands makes a line of it.
            let is_line = !line.all || query.starts_with(':');
            if line.all && is_line {
                query.remove(0);
            }
            *line = Line {
                all: !is_line,
                ..Line::default()
            };
        }
        picker.query = query;
        picker.chosen = 0;
        self.list(picker, Some(out));
    }

    /// Fills the rows for the query. Folders not yet looked into are asked
    /// for through `out`.
    pub(super) fn list(&mut self, picker: &mut Picker, out: Option<&mut Vec<Effect>>) {
        match &mut picker.kind {
            Kind::Start(start) if start.choosing.is_some() => {
                picker.rows = self.choice_rows(start, &picker.query);
                picker.ghost.clear();
                let options = self.start_options.get(&start.machine);
                let choosing = start.choosing.as_ref();
                let is_branch = choosing.is_some_and(|one| one.part == StripPart::Branch);
                // More than the default one may still come.
                picker.busy = !is_branch && options.is_none_or(|options| options.more);
            }
            Kind::Start(start) if !self.is_ready(&start.machine) => {
                picker.rows = self.away_rows(&start.machine);
                picker.ghost.clear();
                picker.busy = false;
            }
            Kind::Start(start) => {
                let unknown = StartOptions {
                    home: "~".into(),
                    ..StartOptions::default()
                };
                let known = self.start_options.get(&start.machine);
                let options = known.unwrap_or(&unknown);
                let folder = start.folder(&picker.query, options);
                let machine = self.machines.iter().find(|one| one.id == start.machine);
                let finds = machine.is_some_and(|one| one.protocol >= FINDS_FOLDERS);
                let mut out = out;
                if let (Some(folder), Some(out)) = (&folder, &mut out)
                    && !start.listed.contains_key(folder)
                {
                    start.listed.insert(folder.clone(), None);
                    out.push(Effect::ListFolders {
                        machine: start.machine.clone(),
                        path: folder.clone(),
                    });
                }
                if let Some(out) = out {
                    self.find_since = None;
                    // What is still searched for comes too late.
                    self.asks += 1;
                    let words = start.words(&picker.query, options).filter(|_| finds);
                    start.asked = words.is_some();
                    match words {
                        Some(words) => out.push(Effect::FindFolders {
                            ask: self.asks,
                            machine: start.machine.clone(),
                            query: words.into(),
                        }),
                        None => start.found = FoundFolders::default(),
                    }
                }
                picker.rows = start.rows(&picker.query, options, self.japanese);
                picker.busy = match &folder {
                    Some(folder) => start.listed.get(folder).is_none_or(Option::is_none),
                    None => known.is_none() || start.asked || start.found.more,
                };
                self.complete_quietly(picker);
            }
            Kind::Sessions | Kind::Past => {
                if out.is_some() {
                    picker.said = Said::default();
                    // What is still searched for comes too late.
                    self.asks += 1;
                    let finds = self.may_find_said(&picker.query);
                    self.find_since = finds.then(Instant::now);
                }
                let has_sessions = matches!(picker.kind, Kind::Sessions);
                let mut rows = if has_sessions {
                    self.session_rows(&picker.query)
                } else {
                    Vec::new()
                };
                let is_split = has_sessions && self.is_split();
                if is_split {
                    rows.extend(self.rows_for_split(&picker.query));
                }
                let open = rows.len();
                if !is_split || !picker.query.is_empty() {
                    rows.extend(self.conversation_rows(&picker.query, has_sessions));
                }
                let said = self.said_rows(&picker.said, &picker.query, &rows);
                rows.extend(said);
                if rows.len() > open {
                    let group = self.tr("Open", "開いているセッション");
                    for row in &mut rows[..open] {
                        row.shown.group = group.into();
                    }
                }
                if rows.is_empty() && picker.query.is_empty() && !self.lacks_conversations() {
                    rows.push(self.first_conversation());
                }
                picker.rows = rows;
                picker.busy = self.lacks_conversations()
                    || self.find_since.is_some()
                    || !picker.said.asked.is_empty();
            }
            Kind::Line(line) => {
                let Some(out) = out else {
                    return;
                };
                if self.imports_for_line(&picker.query) {
                    out.push(Effect::FindImports);
                }
                if line.all {
                    picker.rows = self.command_rows(&picker.query);
                } else {
                    picker.rows = self.line_rows(&picker.query);
                    self.line_changed(&picker.query);
                }
            }
            Kind::Machines => picker.rows = self.machine_rows(&picker.query),
            Kind::Pages(list) => {
                if out.is_some() {
                    self.find_since = Some(Instant::now());
                }
                picker.busy = list.served.is_none() || self.find_since.is_some();
                picker.rows = self.page_rows(list, &picker.query);
            }
            Kind::Import => {
                picker.rows = self.import_rows(&picker.query);
                picker.busy = self.imports.is_none();
            }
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
    pub(super) fn complete_quietly(&self, picker: &mut Picker) {
        if let Kind::Start(start) = &picker.kind
            && start.choosing.is_none()
        {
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
        if let Kind::Line(_) = &picker.kind {
            return self.complete_line(picker, out);
        }
        if let Kind::Start(start) = &picker.kind
            && start.choosing.is_none()
            && let Some(options) = self.start_options.get(&start.machine)
            && let Some(query) = start.complete(picker, options)
        {
            self.query(picker, query, out);
        }
    }

    // ── What is in the lists ───────────────────────────────────────────

    /// Those that wait, then the ones the user was in last.
    fn session_rows(&self, query: &str) -> Vec<Row> {
        let current = self.pane().content.session();
        let likely = self.is_split().then(|| self.meant_for_split()).flatten();
        let likely = likely.filter(|_| query.is_empty());
        let mut rows = Vec::new();
        for machine in &self.machines {
            for info in &machine.sessions {
                let session = SessionRef::of(machine, info);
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
                if self.machines.len() > 1 {
                    detail = format!("{detail}  {}", machine.name);
                }
                let last_used = self.recent.iter().position(|other| *other == session);
                let order = (
                    likely != Some(&session),
                    info.status != Status::Blocked,
                    Reverse(found.score),
                    current == Some(&session),
                    last_used.unwrap_or(usize::MAX),
                );
                let row = Row {
                    shown: PickerRow {
                        text,
                        number: Some(self.number_of(&session)),
                        detail,
                        matched: found.at,
                        status: Some(info.status),
                        icon: Some(icon::agent(info.agent.as_deref())),
                        ..PickerRow::default()
                    },
                    go: Go::Session(session),
                };
                rows.push((order, row));
            }
        }
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    /// What else can come into a window that was just split off.
    fn rows_for_split(&self, query: &str) -> impl Iterator<Item = Row> {
        let all = [
            ("agent.new", "New session here", "ここで新しいセッション"),
            ("terminal.new", "Shell here", "ここでシェル"),
            ("session.resume", "Earlier conversations", "以前の会話"),
        ];
        all.into_iter()
            .filter_map(move |(name, english, japanese)| {
                let text = self.tr(english, japanese);
                let found = fuzzy::find(query, text).or_else(|| fuzzy::find(query, english))?;
                Some(Row {
                    shown: PickerRow {
                        text: text.into(),
                        keys: self.keys_of(name).unwrap_or_default(),
                        matched: found.at,
                        icon: command::find(name).and_then(Spec::icon).map(Into::into),
                        ..PickerRow::default()
                    },
                    go: Go::Command(name),
                })
            })
    }

    /// Starts what would be listed.
    fn first_conversation(&self) -> Row {
        let name = "agent.new";
        let text = self.tr(
            "Start a session, and its conversation stands here",
            "セッションを始めると、会話がここに並びます",
        );
        Row {
            shown: PickerRow {
                text: text.into(),
                keys: self.keys_of(name).unwrap_or_default(),
                icon: command::find(name).and_then(Spec::icon).map(Into::into),
                ..PickerRow::default()
            },
            go: Go::Command(name),
        }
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
            Kind::Pages(list) => (list.session.clone(), false),
            Kind::Sessions | Kind::Past => return self.find_said(out),
            Kind::Line(_) => return self.find_for_line(out),
            Kind::Start(_) => return self.find_folders(out),
            _ => return,
        };
        self.asks += 1;
        out.push(Effect::Find {
            ask: self.asks,
            session,
            text,
            query: match picker.kind {
                Kind::Pages(_) => format!("{} .htm", picker.query).trim().into(),
                _ => picker.query.clone(),
            },
        });
    }

    /// Asks once more for what the machine was still looking for.
    fn find_folders(&mut self, out: &mut Vec<Effect>) {
        if let Some(Over::Picker(picker)) = &self.over
            && let Kind::Start(start) = &picker.kind
        {
            self.asks += 1;
            out.push(Effect::FindFolders {
                ask: self.asks,
                machine: start.machine.clone(),
                query: picker.query.trim().into(),
            });
        }
    }

    pub(super) fn folders_found(&mut self, found: FoundFolders) {
        if let Some(Over::Picker(picker)) = &mut self.over
            && let Kind::Start(start) = &mut picker.kind
        {
            self.find_since = found.more.then(Instant::now);
            start.asked = false;
            start.found = found;
            self.refresh_picker();
        }
    }

    pub(super) fn found(&mut self, found: Vec<Found>) {
        let Some(Over::Picker(picker)) = &mut self.over else {
            return self.offer_files(found);
        };
        if let Kind::Line(_) = picker.kind {
            let query = picker.query.clone();
            let near = found.iter().take(3).map(|found| found.path.clone());
            if let Kind::Line(line) = &mut picker.kind {
                line.near = near.collect();
            }
            let rows = self.files_for_line(&query, found);
            if let Some(Over::Picker(picker)) = &mut self.over {
                let chosen = picker.rows.get(picker.chosen).map(|row| row.go.clone());
                let at = rows.iter().position(|row| Some(&row.go) == chosen.as_ref());
                picker.chosen = at.unwrap_or(0);
                picker.rows = rows;
            }
            return;
        }
        if let Kind::Pages(list) = &mut picker.kind {
            let paths = found.into_iter().map(|found| found.path);
            list.files = paths.filter(|path| links::is_file(path)).collect();
            return self.refresh_picker();
        }
        let is_text = match picker.kind {
            Kind::Files(_) => false,
            Kind::Text(_) => true,
            _ => return,
        };
        let search = Search::new(picker.query.clone(), false, false);
        picker.rows = found
            .into_iter()
            .map(|Found { path, line, text }| {
                let shown = if is_text {
                    let text = text.trim();
                    PickerRow {
                        text: text.into(),
                        detail: match line {
                            Some(line) => format!("{path}:{line}"),
                            None => path.clone(),
                        },
                        matched: search
                            .in_line(text)
                            .flat_map(|(from, to)| from..to)
                            .collect(),
                        icon: Some(icon::file(&path).into()),
                        ..PickerRow::default()
                    }
                } else {
                    let matched = fuzzy::find(&picker.query, &path);
                    let matched = matched.map(|found| found.at).unwrap_or_default();
                    let (name, folder, matched) = by_name(&path, matched);
                    PickerRow {
                        icon: Some(icon::file(&path).into()),
                        text: name.into(),
                        detail: folder.into(),
                        matched,
                        ..PickerRow::default()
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
                picker.moved();
                self.pick(picker, Where::Here, out);
            }
            over => self.over = over,
        }
    }

    fn pick(&mut self, picker: Box<Picker>, place: Where, out: &mut Vec<Effect>) {
        if let Kind::Line(_) = &picker.kind {
            return self.enter_line(picker, out);
        }
        let Some(row) = picker.rows.get(picker.chosen) else {
            self.over = Some(Over::Picker(picker));
            return;
        };
        self.find_since = None;
        // The list is in the window it is for.
        let place = match place {
            Where::Right | Where::Below if self.is_split() => Where::Here,
            place => place,
        };
        match (row.go.clone(), &picker.kind) {
            (Go::Folder(cwd), Kind::Start(_)) => self.start_in(picker, cwd, place, out),
            (Go::No(text), _) => {
                self.over = Some(Over::Picker(picker));
                self.say(&text, false);
            }
            (Go::Choose(choice), _) => self.take_choice(picker, choice, place, out),
            (Go::Command(command), _) => self.execute(command, None, out),
            (Go::Session(session), _) => self.go_to_session(session, place, out),
            (Go::Conversation(machine, conversation), _) => {
                self.resume(picker, machine, conversation, place, out);
            }
            (Go::File { path, line }, Kind::Files(session) | Kind::Text(session)) => {
                self.open_file(session.clone(), path, line, place, out);
            }
            (Go::Page(session, at), _) => self.open_page(session, at, place, out),
            (Go::Add(candidate), _) => {
                self.over = Some(Over::Picker(picker));
                self.add_machine(candidate, out);
            }
            (Go::Import(at), _) => self.go_import(at, out),
            (Go::ImportFile, _) => out.push(Effect::ChooseImport),
            _ => {}
        }
    }

    /// The session whose folder something new starts in: the one here or, in
    /// an empty window, the one the user was in last.
    pub(super) fn session_near(&self) -> Option<SessionRef> {
        self.session_here().or_else(|| {
            let mut recent = self.recent.iter();
            recent.find(|session| !self.is_gone(session)).cloned()
        })
    }

    /// The session the user is in or, in the sidebar, looks at.
    pub(super) fn session_here(&self) -> Option<SessionRef> {
        if let Some(meant) = &self.meant {
            return meant.session.clone();
        }
        if self.sidebar.focused {
            return self.sidebar.cursor.clone();
        }
        let pane = self.pane();
        match &pane.content {
            Content::Empty => None,
            Content::Text(View::Overview) => match pane.text.as_ref()?.line()?.target.as_ref()? {
                Target::Session { session } => Some(session.clone()),
                _ => None,
            },
            // Keys and the like: the session one came from, as the head says.
            content => {
                let session = content.session().or_else(|| self.under(pane)).cloned();
                session.or_else(|| self.way_back(self.layout.focus())?.session().cloned())
            }
        }
    }
}

/// `~` written out, once the home folder is known.
fn from_home(path: &str, home: &str) -> String {
    match path.strip_prefix('~') {
        Some(below) if below.is_empty() || below.starts_with('/') => format!("{home}{below}"),
        _ => path.into(),
    }
}
