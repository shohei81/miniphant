//! What the commands do, and the mouse.

use super::circle::Seen;
use super::compose::Draft;
use super::end::End;
use super::help::Listing;
use super::past::Ended;
use super::{Asks, Content, Desk, Land, Over, Pane, Start, label};
use crate::clock::Instant;
use crate::command::Table;
use crate::key;
use crate::layout::{Layout, Side};
use crate::picker::{Kind, Picker, Run};
use crate::trouble;
use crate::{
    Click, Effect, Machine, NewWorktree, Part, Position, Response, SessionInfo, SessionRef,
    SettingValue, Status, StripPart, View, WindowId, command,
};

/// Where something opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Where {
    /// In the focused window.
    Here,
    Right,
    Below,
    Tab,
}

/// What starts in a window.
#[derive(Debug, Default)]
pub(super) struct New {
    pub machine: String,
    pub cwd: String,
    /// None for a shell.
    pub run: Option<Run>,
    /// The harness's own for a conversation to go on with.
    pub resume: Option<String>,
    /// The session whose shell it will be.
    pub parent: Option<SessionRef>,
    /// Written for it already.
    pub draft: Option<Draft>,
    /// What it opens again.
    pub ended: Option<Ended>,
    pub worktree: Option<NewWorktree>,
}

/// A file or folder that was named in the line, until its machine has it.
#[derive(Debug, Clone)]
pub(super) struct Tried {
    wanted: String,
    /// Others called nearly so.
    near: Vec<String>,
    /// The windows as they were.
    layout: Layout,
}

/// How much of a session's window its shell gets.
const SHELL_SHARE: f64 = 1.0 / 3.0;

impl Desk {
    /// Runs a command by its name, for menus and buttons.
    pub fn run(&mut self, command: &str) -> Response {
        let mut out = Vec::new();
        if self.run_in_place(command, &mut out) {
            return self.respond(true, out);
        }
        self.interrupt(&mut out);
        match command::find(command) {
            Some(spec) => {
                // What was said may have offered it.
                self.message.take_if(|(said, _)| said.command == spec.name);
                self.execute(spec.name, None, &mut out);
            }
            None => self.say(&self.no_such(command), true),
        }
        self.respond(true, out)
    }

    /// A command of the list, the field or the card that is open does what its
    /// key does there.
    fn run_in_place(&mut self, command: &str, out: &mut Vec<Effect>) -> bool {
        let Some(spec) = command::find(command) else {
            return false;
        };
        match spec.table() {
            Table::Picker => self.does_in_field(spec.name, out),
            Table::Card if self.over.is_none() => {
                let session = self.pane().content.session().cloned();
                session.is_some_and(|session| self.does_on_card(&session, spec.name, out))
            }
            _ => false,
        }
    }

    /// Opens a session, e.g. from a notification: goes to the window that
    /// shows it, in whichever tab, or shows it in the focused one.
    pub fn open(&mut self, session: SessionRef) -> Response {
        let mut out = Vec::new();
        self.interrupt(&mut out);
        self.go_to_session(session, Where::Here, &mut out);
        self.respond(true, out)
    }

    pub fn click(&mut self, click: Click) -> Response {
        let mut out = Vec::new();
        self.forget_error();
        // What stands over the windows stays.
        let is_over = match &click {
            Click::Pick { index } => {
                self.pick_row(*index, &mut out);
                true
            }
            Click::Strip { part } => {
                self.click_strip(*part, &mut out);
                true
            }
            Click::Sheet { action } => {
                self.sheet_click(*action, &mut out);
                true
            }
            Click::Connect { answer } => {
                self.connect_click(*answer, &mut out);
                true
            }
            Click::Request { hub, id, answer } => {
                self.click_joining(hub, *id, *answer, &mut out);
                true
            }
            Click::Answer { index } => {
                self.click_question(*index, &mut out);
                true
            }
            _ => false,
        };
        if is_over {
            return self.respond(true, out);
        }
        let was_over = self.over.is_some();
        let for_guide = self.is_for_guide();
        self.interrupt(&mut out);
        if let Click::Window { window, .. }
        | Click::Text { window, .. }
        | Click::Select { window, .. }
        | Click::Block { window, .. }
        | Click::Step { window, .. }
        | Click::Follow { window, .. }
        | Click::Subagents { window }
        | Click::File { window, .. }
        | Click::Attachment { window, .. }
        | Click::Link { window, .. }
        | Click::Served { window }
        | Click::StartPage { window }
        | Click::TakeBack { window, .. }
        | Click::Split { window }
        | Click::Back { window }
        | Click::Run { window, .. }
        | Click::Compact { window }
        | Click::Screen { window }
        | Click::Compose { window, .. }
        | Click::Offer { window, .. }
        | Click::Choice { window, .. }
        | Click::Send { window }
        | Click::Attach { window }
        | Click::Detach { window, .. } = &click
        {
            // What was meant for one that has closed is for no other.
            if !self.panes.contains_key(window) {
                return self.respond(true, out);
            }
            self.focus(*window);
        }
        if !matches!(click, Click::Divider { .. }) {
            // The user clicked elsewhere.
            self.pane_mut().selected = None;
        }
        match click {
            Click::Select { seq, text, .. } => {
                self.click_step(seq, false, &mut out);
                self.pane_mut().selected = Some(text).filter(|text| !text.is_empty());
            }
            Click::Window { part, .. } => {
                if self.has_composer(self.pane()) {
                    match part {
                        Part::Reading => {
                            self.pane_mut().reading = true;
                        }
                        Part::Composer => self.write_here(),
                        Part::Terminal => {}
                    }
                } else if self.in_page() {
                    self.type_in_page(part == Part::Terminal);
                } else if part == Part::Terminal {
                    self.thaw();
                }
            }
            Click::Text {
                line,
                column,
                extend,
                ..
            } => {
                if let Some(text) = &mut self.pane_mut().text {
                    let place = Position { line, column };
                    if extend {
                        text.extend(place);
                    } else {
                        text.unselect();
                        text.go_to(place);
                    }
                }
            }
            Click::Block { seq, fold, .. } => self.click_block(seq, fold, &mut out),
            Click::Step { seq, open, .. } => self.click_step(seq, open, &mut out),
            Click::Follow { seq, .. } => self.click_follow(seq, &mut out),
            Click::Subagents { .. } => self.show_subagents(&mut out),
            Click::File { path, line, .. } => {
                if let Some(session) = self.pane().content.session().cloned() {
                    self.open_file(session, path, line, Where::Here, &mut out);
                }
            }
            Click::Link { link, .. } => self.follow_link(&link, Where::Here, &mut out),
            Click::Served { .. } => self.click_served(&mut out),
            Click::StartPage { .. } => self.ask_to_start(&mut out),
            Click::Attachment { path, .. } => self.open_beside(path, &mut out),
            Click::TakeBack { key, .. } => self.take_back(Some(key), &mut out),
            Click::CloseWindow { window } => self.leave_window(window, &mut out),
            Click::Split { .. } => self.split_view(Where::Right, &mut out),
            Click::Back { .. } => self.close_text(&mut out),
            Click::Tab { index } => self.select_tab(index as usize),
            Click::CloseTab { index } => self.close_tab(index as usize),
            Click::Session { session, split } => {
                let place = if split { Where::Right } else { Where::Here };
                self.go_to_session(session, place, &mut out);
            }
            Click::End { session } => self.end_all(vec![session], End::default(), &mut out),
            Click::Pin { session } => self.pin(session, &mut out),
            Click::Run { part, .. } => self.pick_change(part, &mut out),
            Click::Compact { .. } => self.write_compact(),
            // The line over the field, which leads to the card while one writes.
            Click::Screen { .. } if self.go_to_card() || self.go_to_text() => {}
            Click::Screen { .. } => self.see_screen(),
            Click::Sidebar => self.focus_sidebar(),
            Click::Divider { id, ratio } => self.layout.divide(id, ratio),
            Click::Equalize => self.layout.even_out(),
            Click::Compose { at, extend, .. } => self.click_composer(at, extend),
            Click::Offer { index, .. } => self.take_offer(Some(index), true, &mut out),
            Click::Choice { window, index } => {
                if self.questions.get(&window).is_some_and(Seen::was_seen) {
                    self.answer(index, &mut out);
                }
            }
            Click::Send { .. } => self.send_or_stop(&mut out),
            Click::Attach { .. } => self.attach(&mut out),
            Click::Detach { index, .. } => self.detach(index),
            Click::Away if !was_over => self.leave_popup(),
            Click::Away if for_guide => out.push(Effect::Settings),
            Click::Pick { .. }
            | Click::Strip { .. }
            | Click::Sheet { .. }
            | Click::Connect { .. }
            | Click::Request { .. }
            | Click::Answer { .. }
            | Click::Away => {}
        }
        self.respond(true, out)
    }

    pub(super) fn execute(
        &mut self,
        command: &'static str,
        count: Option<u32>,
        out: &mut Vec<Effect>,
    ) {
        // Only the same command again confirms what one asked about.
        if !matches!(
            command,
            "session.close" | "session.close_tree" | "terminal.kill"
        ) {
            self.confirm = None;
            self.came_up = None;
        }
        self.forget_error();
        let offered = self.takes_command(command);
        let is_offered = offered.is_some();
        self.meant = offered.or(self.meant.take());
        let before = self.running.replace((command, count));
        self.carry_out(command, count, out);
        self.running = before;
        if is_offered {
            self.meant = None;
        }
    }

    fn carry_out(&mut self, command: &'static str, count: Option<u32>, out: &mut Vec<Effect>) {
        let times = count.unwrap_or(1);
        match command {
            "window.left" => self.go(Side::Left, times),
            "window.down" => self.go(Side::Down, times),
            "window.up" => self.go(Side::Up, times),
            "window.right" => self.go(Side::Right, times),
            "window.next" => self.cycle(true, count),
            "window.previous" => self.cycle(false, count),
            "window.last" => {
                self.sidebar.focused = false;
                if let Some(last) = self.layout.last() {
                    self.layout.set_focus(last);
                }
            }
            "window.split" => self.split_view(Where::Below, out),
            "window.vsplit" => self.split_view(Where::Right, out),
            "window.close" => self.close_here(out),
            "window.quit" => self.quit_here(out),
            "window.only" => {
                let focus = self.layout.focus();
                for window in self.layout.windows_of(self.layout.current()) {
                    if window != focus {
                        self.close_window(window);
                    }
                }
            }
            "window.move_left" => self.layout.move_to(Side::Left),
            "window.move_down" => self.layout.move_to(Side::Down),
            "window.move_up" => self.layout.move_to(Side::Up),
            "window.move_right" => self.layout.move_to(Side::Right),
            "window.top" => self.cycle(true, Some(1)),
            "window.bottom" => self.cycle(true, Some(u32::MAX)),
            "window.exchange" => self.exchange(count),
            "window.rotate_down" | "window.rotate_up" => {
                let back = command == "window.rotate_up";
                if !(0..times.min(99)).all(|_| self.layout.rotate(back)) {
                    let text = self.tr(
                        "Windows side by side take turns: {keys} splits this one",
                        "並んだウィンドウどうしを入れ替えます。{keys} で分割できます",
                    );
                    self.propose("window.vsplit", text);
                }
            }
            "window.tallest" => self.layout.resize(false, count),
            "window.widest" => self.layout.resize(true, count),
            "window.split_alternate" => {
                if let Some(before) = self.alternate_or(count)
                    && self.window_for(Where::Below).is_some()
                {
                    self.go_to_session(before, Where::Here, out);
                }
            }
            "window.new" => {
                if self.window_for(Where::Below).is_some() {
                    self.pane_mut().split = false;
                }
            }
            "tab.first" => self.select_tab(0),
            "tab.last" => self.select_tab(self.layout.tab_count() - 1),
            "tab.only" => {
                let current = self.layout.current();
                let tabs = (0..self.layout.tab_count()).rev();
                tabs.filter(|tab| *tab != current)
                    .for_each(|tab| self.close_tab(tab));
            }
            "tab.rename" => {
                let name = self.layout.tab_name(self.layout.current());
                self.prompt(Asks::Tab, name.unwrap_or_default().into());
            }
            "tab.move" => self.move_tab(count.map_or(usize::MAX, |to| to as usize)),
            "jump.back" | "jump.forward" if self.walks_in_page(command == "jump.forward", out) => {}
            "jump.back" | "jump.forward" => self.walk(command == "jump.forward", times, out),
            "mark.set" | "mark.go" => self.await_mark(command),
            "window.wider" => self.layout.grow(true, f64::from(times)),
            "window.narrower" => self.layout.grow(true, -f64::from(times)),
            "window.taller" => self.layout.grow(false, f64::from(times)),
            "window.shorter" => self.layout.grow(false, -f64::from(times)),
            "window.equal" => self.layout.even_out(),
            "window.zoom" => self.layout.zoom(),
            "window.to_tab" => self.layout.move_to_tab(),
            "tab.new" => {
                self.window_for(Where::Tab);
                self.pane_mut().split = false;
            }
            "tab.close" => self.close_tab(self.layout.current()),
            "tab.next" | "tab.previous" => {
                let tabs = self.layout.tab_count();
                let current = self.layout.current();
                self.select_tab(match count {
                    Some(tab) => return self.go_to_tab(tab),
                    None if command == "tab.next" => (current + 1) % tabs,
                    None => (current + tabs - 1) % tabs,
                });
            }
            "agent.new" => self.pick_start(out),
            "waiting.next" | "waiting.previous" => {
                let by = if command == "waiting.next" { 1 } else { -1 };
                match self.session_beside(by, |info| info.status == Status::Blocked) {
                    Some(session) => self.go_to_session(session, Where::Here, out),
                    None => {
                        let text = self.tr(
                            "No session waits for you",
                            "待っているセッションはありません",
                        );
                        self.say(text, false);
                    }
                }
            }
            "agent.chat" => self.flip_chat(out),
            "agent.stop" => {
                if let Some(session) = self.some_session() {
                    if self.rests_among_subagents(&session) {
                        let text = self.tr(
                            "The agent rests, and its subagents go on",
                            "エージェントは休止中です。サブエージェントは作業を続けます",
                        );
                        return self.say(text, false);
                    }
                    out.push(Effect::Stop(session));
                }
            }
            "agent.interrupt" => self.interrupt_agent(out),
            "agent.next_mode" => self.press_next_mode(out),
            "read.cancel" => self.cancel_begun(out),
            "terminal.leave" => self.leave_terminal(out),
            "agent.commands" => self.offer_commands(out),
            "agent.attach" => self.attach(out),
            "agent.dialog" => self.open_dialog(),
            "agent.steps" => self.show_steps(out),
            "agent.subagents" => self.show_subagents(out),
            "agent.take_back" => self.take_back(None, out),
            "agent.model" => self.pick_change(StripPart::Model, out),
            "agent.compact" => self.write_compact(),
            "session.overview" => self.show_overview(out),
            "session.find" => self.pick_session(out),
            "session.resume" => self.pick_past(out),
            "session.reopen" => self.reopen(out),
            "session.alternate" => {
                if count.is_none() {
                    self.alternate(out);
                } else if let Some(session) = self.alternate_or(count) {
                    self.go_to_session(session, Where::Here, out);
                }
            }
            "session.next" | "session.previous" => {
                let by = if command == "session.next" { 1 } else { -1 };
                if let Some(session) = self.session_beside(by, |_| true) {
                    self.go_to_session(session, Where::Here, out);
                }
            }
            "session.rename" => {
                if let Some(session) = self.some_session() {
                    self.ask_name(session);
                }
            }
            "session.pin" => {
                if let Some(session) = self.some_session() {
                    self.pin(session, out);
                }
            }
            "session.close" => self.end_here(count, End::default(), out),
            "session.close_tree" => {
                let how = End {
                    tree: true,
                    ..End::default()
                };
                self.end_here(count, how, out);
            }
            "session.close_others" => self.end_others(),
            "terminal.new" => self.new_terminal(out),
            "terminal.toggle" => self.toggle_terminal(out),
            "terminal.kill" => {
                if let Some(session) = self.some_session() {
                    // From the agent it is the shell that belongs to it.
                    let is_agent = self.info(&session).is_some_and(|info| info.agent.is_some());
                    match self.shells.get(&session) {
                        Some(shell) => self.end_all(vec![shell.clone()], End::default(), out),
                        None if is_agent => {
                            let text = self.tr(
                                "{keys} opens a terminal for this session",
                                "{keys} でこのセッションのターミナルを開けます",
                            );
                            self.propose("terminal.toggle", text);
                        }
                        None => self.end_all(vec![session], End::default(), out),
                    }
                }
            }
            "file.find" | "file.grep" => {
                if let Some(session) = self.some_session() {
                    self.pick_file(session, command == "file.grep", out);
                }
            }
            "file.tree" => {
                if let Some(session) = self.some_session() {
                    let path = String::new();
                    self.open_view(View::Files { session, path }, None, Where::Here, out);
                }
            }
            "diff.show" => {
                if let Some(session) = self.some_session() {
                    let turn = None;
                    self.open_view(View::Diff { session, turn }, None, Where::Here, out);
                }
            }
            "page.open" => self.pick_page(out),
            "page.reload" | "page.back" | "page.forward" | "page.phone" => {
                self.work_page(command, out);
            }
            "sidebar.toggle" if self.sidebar.visible => self.hide_sidebar(),
            "sidebar.toggle" => self.sidebar.visible = true,
            "sidebar.focus" => self.focus_sidebar(),
            "sidebar.side" => {
                let side = if self.config.options.sidebar_right {
                    "left"
                } else {
                    "right"
                };
                let side = SettingValue::Text(side.into());
                self.write_setting("appearance.sidebar", &side, out);
            }
            "hints.toggle" => self.turn_setting("hints!", out),
            "text.wrap" => self.turn_setting("text.wrap!", out),
            "text.numbers" => self.turn_setting("text.numbers!", out),
            "app.theme" => self.turn_theme(out),
            "help.here" => self.list_keys_here(),
            "help.commands" | "line.open" => self.open_line(command == "help.commands", out),
            "help.keys" => self.list_keys(Listing::All),
            "app.keyboard" => self.change_keyboard(out),
            "app.settings" => out.push(Effect::Settings),
            "app.config" => self.open_config(out),
            "app.import" => self.pick_import(out),
            "app.welcome" => out.push(Effect::Welcome),
            "device.add" => self.open_invite(out),
            "machine.add" => self.pick_machine(out),
            "machine.doctor" => self.diagnose_here(out),
            "app.quit" => out.push(Effect::Quit),
            _ => {
                if command.starts_with("insert.") {
                    self.insert_command(command, out);
                } else if command.starts_with("edit.") {
                    let spec = command::find(command);
                    if let Some(typed) = spec.and_then(|spec| key::parse(spec.typed())) {
                        self.edit_with(count, &typed, out);
                    }
                } else if let Some(group) = command.strip_prefix("group.") {
                    self.show_group_named(group);
                } else if let Some(tab) = command.strip_prefix("tab.") {
                    self.go_to_tab(tab.parse().unwrap_or(1));
                } else {
                    self.read(command, count, out);
                }
            }
        }
    }

    // ── Windows ────────────────────────────────────────────────────────

    pub(super) fn focus(&mut self, window: WindowId) {
        self.layout.set_focus(window);
        self.sidebar.focused = false;
    }

    fn go(&mut self, side: Side, times: u32) {
        let (to_sidebar, from_sidebar) = if self.config.options.sidebar_right {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        for _ in 0..times.min(99) {
            if self.sidebar.focused {
                if side == from_sidebar {
                    self.sidebar.focused = false;
                    continue;
                }
                return;
            }
            if self.is_chat(self.pane())
                && self.has_composer(self.pane())
                && self.popup(self.pane()).is_none()
            {
                let pane = self.pane_mut();
                let up = match side {
                    Side::Up => true,
                    Side::Down => false,
                    _ => pane.reading,
                };
                if up != pane.reading {
                    pane.reading = up;
                    continue;
                }
            }
            match self.layout.neighbour(side) {
                Some(window) => self.layout.set_focus(window),
                None => {
                    if side == to_sidebar && self.sidebar.visible {
                        self.focus_sidebar();
                    }
                    return;
                }
            }
        }
    }

    fn cycle(&mut self, forward: bool, count: Option<u32>) {
        self.sidebar.focused = false;
        let windows = self.layout.windows_of(self.layout.current());
        let focus = self.layout.focus();
        let at = windows.iter().position(|id| *id == focus).unwrap_or(0);
        let to = match count {
            Some(number) => (number.max(1) as usize - 1).min(windows.len() - 1),
            None if forward => (at + 1) % windows.len(),
            None => (at + windows.len() - 1) % windows.len(),
        };
        self.layout.set_focus(windows[to]);
    }

    /// A window for something new. None when there is no room for it.
    pub(super) fn window_for(&mut self, place: Where) -> Option<WindowId> {
        self.sidebar.focused = false;
        let from = self.layout.focus();
        let window = match place {
            Where::Here if self.works_in != Some(from) || self.is_free() => return Some(from),
            Where::Here => Some(self.layout.new_tab()),
            Where::Right => self.split(Side::Right, None),
            Where::Below => self.split(Side::Down, None),
            Where::Tab => Some(self.layout.new_tab()),
        };
        self.new_window(window, from)
    }

    /// Beside the user's window there may be no room: then it is a tab.
    fn split(&mut self, side: Side, share: Option<f64>) -> Option<WindowId> {
        let window = self.layout.split(side, share);
        let is_aside = window.is_none() && self.works_in.is_some();
        window.or_else(|| is_aside.then(|| self.layout.new_tab()))
    }

    /// The way back from a new window is to the one it came from.
    fn new_window(&mut self, window: Option<WindowId>, from: WindowId) -> Option<WindowId> {
        match window {
            Some(window) => {
                let mut pane = Pane {
                    split: true,
                    ..Pane::default()
                };
                pane.came_from(from);
                self.panes.insert(window, pane);
                if let Some(from) = self.panes.get_mut(&from) {
                    from.jumps.turn_off();
                }
            }
            None => {
                let text = self.tr(
                    "Two of them need more room: {keys} opens a tab",
                    "分割するには狭いので、{keys} でタブを開けます",
                );
                self.propose("tab.new", text);
            }
        }
        window
    }

    /// `<C-w>x`: this window and the next one, or the one of that number, take
    /// each other's place.
    fn exchange(&mut self, count: Option<u32>) {
        let windows = self.layout.windows_of(self.layout.current());
        let focus = self.layout.focus();
        let at = windows.iter().position(|id| *id == focus).unwrap_or(0);
        let last = windows.len() - 1;
        let other = match count {
            Some(number) => (number.max(1) as usize - 1).min(last),
            None if at < last => at + 1,
            None => at.saturating_sub(1),
        };
        if other != at {
            self.layout.exchange(windows[other]);
        }
    }

    /// Puts the current tab at this place, from 0.
    pub(super) fn move_tab(&mut self, to: usize) {
        self.layout.move_tab(to);
    }

    /// Names the current tab; without a name it is called after what is in it.
    pub(super) fn name_tab(&mut self, name: &str) {
        let name = name.trim();
        let name = (!name.is_empty()).then(|| name.to_string());
        self.layout.name_tab(name);
    }

    /// The window with the keyboard was split off, and nothing is in it yet.
    pub(super) fn is_split(&self) -> bool {
        self.is_free() && self.pane().split && self.pane().problem.is_none()
    }

    /// A window that was split off goes again when nothing was chosen for it.
    pub(super) fn take_back_split(&mut self) {
        if self.over.is_some() {
            return;
        }
        let before = self.unsplit.take();
        let is_idle = |pane: &Pane| {
            pane.split
                && pane.content == Content::Empty
                && pane.starting.is_none()
                && pane.problem.is_none()
        };
        let idle = self.panes.iter().filter(|(_, pane)| is_idle(pane));
        let idle: Vec<WindowId> = idle.map(|(window, _)| *window).collect();
        for window in idle {
            match &before {
                Some((split, layout))
                    if *split == window
                        && self.layout.focus() == window
                        && self.layout.is_only_split(layout, window) =>
                {
                    self.layout.take_back(layout.clone());
                    self.panes.remove(&window);
                }
                _ => self.close_window(window),
            }
        }
    }

    /// Splits the window: the same text once more, or beside anything else a list
    /// of what can come there.
    pub(super) fn split_view(&mut self, place: Where, out: &mut Vec<Effect>) {
        let pane = self.pane();
        let copy = match &pane.content {
            Content::Text(view) => Some((view.clone(), pane.text.clone(), pane.name.clone())),
            _ => None,
        };
        let phone = pane.phone;
        let before = self.layout.clone();
        let Some(window) = self.window_for(place) else {
            return;
        };
        let Some((view, text, name)) = copy else {
            self.unsplit = Some((window, before));
            return self.pick_session(out);
        };
        let content = Content::Text(view.clone());
        if text.is_none() && content.is_loaded() {
            out.push(Effect::Load { window, view });
        }
        let pane = self.pane_mut();
        (pane.content, pane.text, pane.name) = (content, text, name);
        pane.phone = phone;
    }

    /// `<C-w>c`: closes what has the keyboard.
    pub(super) fn close_here(&mut self, out: &mut Vec<Effect>) {
        if self.sidebar.focused {
            return self.hide_sidebar();
        }
        self.leave_window(self.layout.focus(), out);
    }

    /// `:q`: a step back from what one went to, else closes the window.
    pub(super) fn quit_here(&mut self, out: &mut Vec<Effect>) {
        if !self.sidebar.focused && matches!(self.pane().content, Content::Text(_)) {
            return self.close_text(out);
        }
        self.close_here(out);
    }

    /// The user closes a window, and is told how to get back to the session in
    /// it. The last one of all stays.
    fn leave_window(&mut self, window: WindowId, out: &mut Vec<Effect>) {
        let content = self.panes[&window].content.clone();
        if self.panes.len() == 1 {
            if matches!(content, Content::Text(_)) {
                return self.close_text(out);
            }
            return self.last_stays();
        }
        self.close_window(window);
        let Some(session) = content.session().cloned() else {
            return;
        };
        let name = self.info(&session).map(label);
        if self.pane().content.session() != Some(&session)
            && self.shows(&session).is_none()
            && let Some(name) = name
        {
            let name = self.with_other_machine(&session, &name);
            self.pane_mut().jumps.before = Some(session);
            let text = self.tr(
                "{} goes on. {keys} shows it again",
                "{}は動き続けています。{keys} でまた表示できます",
            );
            self.propose("session.alternate", &text.replace("{}", &name));
        }
    }

    fn last_stays(&mut self) {
        let text = self.tr(
            "This is the last window. :qa quits, and sessions go on",
            "最後のウィンドウです。:qa で終了しても、セッションは動き続けます",
        );
        self.say(text, false);
    }

    /// Closes a window; what it shows goes on. The last one of all stays,
    /// empty.
    pub(super) fn close_window(&mut self, window: WindowId) {
        let berth = self.layout.berth(window);
        if self.layout.close(window) {
            self.panes.remove(&window);
            for ended in &mut self.ended {
                ended.leaves(window, berth.as_ref());
            }
        } else {
            self.clear(window);
        }
    }

    fn clear(&mut self, window: WindowId) {
        let pane = self.panes.entry(window).or_default();
        *pane = Pane {
            rows: pane.rows,
            awaits: pane.awaits,
            jumps: std::mem::take(&mut pane.jumps),
            ..Pane::default()
        };
    }

    /// The window, under another number while something that was asked for
    /// under this one is on its way: it must not end up in what comes there
    /// now.
    fn renewed(&mut self, window: WindowId) -> WindowId {
        let awaits = self.panes.get(&window).is_some_and(|pane| pane.awaits)
            || self.starts.iter().any(|start| start.window == window);
        if !awaits {
            return window;
        }
        let new = self.layout.renumber(window);
        if let Some(pane) = self.panes.remove(&window) {
            let awaits = false;
            self.panes.insert(new, Pane { awaits, ..pane });
        }
        for pane in self.panes.values_mut() {
            pane.jumps.renumber(window, new);
        }
        for ended in &mut self.ended {
            ended.renumber(window, new);
        }
        new
    }

    /// Opens a file or a folder that somebody named. Only its machine can tell
    /// whether it is there: if not, everything is as it was.
    pub(super) fn try_view(
        &mut self,
        view: View,
        land: Option<Land>,
        place: Where,
        near: Vec<String>,
        out: &mut Vec<Effect>,
    ) {
        let wanted = match &view {
            View::File { path, .. } | View::Files { path, .. } => path.clone(),
            _ => String::new(),
        };
        let is_here = place == Where::Here;
        let layout = self.layout.clone();
        let before = is_here.then(|| self.pane().clone());
        let loads = out.len();
        self.open_view(view, land, place, out);
        if out.len() == loads {
            return;
        }
        let pane = self.pane_mut();
        // One that is read anew has been there.
        if before
            .as_ref()
            .is_some_and(|before| before.content == pane.content)
        {
            return;
        }
        pane.before = before.map(Box::new);
        pane.tried = Some(Tried {
            wanted,
            near,
            layout,
        });
    }

    /// What was tried is not there.
    pub(super) fn give_back(
        &mut self,
        window: WindowId,
        tried: Tried,
        problem: &str,
        out: &mut Vec<Effect>,
    ) {
        let from = self.came_from(window);
        let is_here = self.layout.focus() == window;
        let session = self.session_near();
        if let Some(pane) = self.panes.get_mut(&window)
            && let Some(before) = pane.before.take()
        {
            *pane = *before;
        } else if is_here && self.layout.is_only_split(&tried.layout, window) {
            self.layout.take_back(tried.layout);
            self.panes.remove(&window);
        } else {
            self.close_window(window);
            if let Some(from) = from.filter(|_| is_here) {
                self.focus(from);
            }
        }
        // The files whose names are like it.
        if is_here
            && trouble::is_missing(problem)
            && let Some(session) = session
        {
            let name = tried.wanted.trim_end_matches('/');
            let name = name.rsplit('/').next().unwrap_or(name);
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            let query = if stem.is_empty() { name } else { stem };
            let mut picker = Picker::new(Kind::Files(session));
            self.query(&mut picker, query.into(), out);
            self.over = Some(Over::Picker(Box::new(picker)));
            self.find(out);
            let text = self.tr(
                "These are named like “{}”",
                "「{}」に近い名前のファイルです",
            );
            return self.say(&text.replace("{}", name), false);
        }
        let text = self.tr("“{}”: ", "「{}」：").replace("{}", &tried.wanted);
        let near = self.similar(&tried.wanted, tried.near.into_iter());
        let near = near.map_or_else(String::new, |near| format!("{near} "));
        self.say(&format!("{near}{text}{problem}"), true);
    }

    /// By its number, from 1.
    fn go_to_tab(&mut self, number: u32) {
        match (number as usize).max(1) - 1 {
            tab if tab < self.layout.tab_count() => self.select_tab(tab),
            _ => self.say(&self.last_tab(), true),
        }
    }

    /// There is no tab of the number asked for.
    pub(super) fn last_tab(&self) -> String {
        let text = self.tr("The last tab is number {}", "最後のタブは{}番です");
        text.replace("{}", &self.layout.tab_count().to_string())
    }

    fn select_tab(&mut self, tab: usize) {
        self.sidebar.focused = false;
        self.layout.select_tab(tab);
    }

    fn close_tab(&mut self, tab: usize) {
        if tab >= self.layout.tab_count() {
            return;
        }
        if self.layout.tab_count() == 1 {
            return self.last_stays();
        }
        for window in self.layout.windows_of(tab) {
            self.close_window(window);
        }
    }

    /// Shows something else in a window, and returns its number from now on.
    pub(super) fn show(&mut self, window: WindowId, content: Content) -> WindowId {
        // A session takes no text, and its terminal belongs to the number.
        let window = match content {
            Content::Text(_) => self.renewed(window),
            _ => window,
        };
        let was = self.panes.get(&window);
        let was = was.and_then(|pane| pane.content.session()).cloned();
        self.clear(window);
        if let Some(pane) = self.panes.get_mut(&window) {
            if was.is_some() && was.as_ref() != content.session() {
                pane.jumps.before = was;
            }
            pane.content = content;
        }
        window
    }
    // ── Texts ──────────────────────────────────────────────────────────

    /// Opens a text, with the way back to what is here now. What is on show
    /// already is read anew.
    pub(super) fn open_view(
        &mut self,
        view: View,
        land: Option<Land>,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Some(window) = self.window_for(place) else {
            return;
        };
        let content = Content::Text(view.clone());
        let pane = self.pane();
        let again = (pane.content == content).then(|| pane.spot().land());
        let window = self.go_in(window, content);
        let pane = self.pane_mut();
        pane.land = land.or(again.flatten());
        // What is away loads once it is there.
        if pane.content.is_loaded() && !self.reaches_for(&view) {
            out.push(Effect::Load { window, view });
        }
    }

    /// Opens a file in a window beside the conversation: in the one that has
    /// a file of the session already, or a new one.
    pub(super) fn open_beside(&mut self, path: String, out: &mut Vec<Effect>) {
        let Some(session) = self.pane().content.session().cloned() else {
            return;
        };
        let focus = self.layout.focus();
        let open = self
            .layout
            .windows_of(self.layout.current())
            .into_iter()
            .find(|window| {
                let content = &self.panes[window].content;
                *window != focus
                    && matches!(content, Content::Text(View::File { .. }))
                    && content.session() == Some(&session)
            });
        let place = match open {
            Some(window) => {
                self.jump_to(window);
                Where::Here
            }
            None => Where::Right,
        };
        let name = self.file_name(&session, &path);
        let view = View::File { session, path };
        self.open_view(view.clone(), None, place, out);
        // It did not open where there was no room.
        let pane = self.pane_mut();
        if pane.content == Content::Text(view) {
            pane.name = name;
        }
    }

    // ── Sessions ───────────────────────────────────────────────────────

    /// As [`session_here`](Self::session_here), and says so when there is
    /// none.
    pub(super) fn some_session(&mut self) -> Option<SessionRef> {
        let session = self.session_here();
        if session.is_none() {
            self.offer_session();
        }
        session
    }

    /// What needs a session has none here.
    pub(super) fn offer_session(&mut self) {
        if self.sessions().next().is_none() {
            let text = self.tr(
                "{keys} starts the first session",
                "{keys} で最初のセッションを始められます",
            );
            return self.propose("agent.new", text);
        }
        let text = self.tr(
            "Choose a session first: {keys}",
            "先にセッションを選んでください: {keys}",
        );
        self.propose("session.find", text);
    }

    fn pin(&self, session: SessionRef, out: &mut Vec<Effect>) {
        let on = !self.info(&session).is_some_and(|info| info.pinned);
        out.push(Effect::Pin { session, on });
    }

    /// All sessions in the order of the sidebar: by machine, the pinned ones
    /// first.
    pub(super) fn sessions(&self) -> impl Iterator<Item = (&Machine, &SessionInfo)> {
        self.machines.iter().flat_map(|machine| {
            let part = |pinned| {
                let sessions = machine.sessions.iter();
                sessions.filter(move |info| info.pinned == pinned)
            };
            let all = part(true).chain(part(false));
            all.map(move |info| (machine, info))
        })
    }

    /// The next session after this one, or before it, that is so, and round
    /// again.
    fn session_beside(&self, by: i64, is: impl Fn(&SessionInfo) -> bool) -> Option<SessionRef> {
        let all: Vec<_> = self.sessions().collect();
        let count = all.len() as i64;
        let here = self.session_here();
        let is_here = |(machine, info): &(&Machine, &SessionInfo)| {
            here.as_ref()
                .is_some_and(|here| here.machine == machine.id && here.session == info.id)
        };
        let at = all
            .iter()
            .position(is_here)
            .map_or(if by > 0 { -1 } else { count }, |at| at as i64);
        (1..=count)
            .map(|step| &all[(at + step * by).rem_euclid(count) as usize])
            .find(|(_, info)| is(info))
            .map(|(machine, info)| SessionRef::of(machine, info))
    }

    /// Goes to the window that shows the session, or shows it. An empty window,
    /// or one that was just split off, takes it from there. Never starts one.
    pub(super) fn go_to_session(
        &mut self,
        session: SessionRef,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        self.keep_mode_for(&session);
        self.sidebar.focused = false;
        let content = Content::Session(session);
        let focus = self.layout.focus();
        let shows = |window: &WindowId| self.panes[window].content == content;
        let open = match place {
            Where::Here => self.windows_from_here().find(shows),
            // Beside this one is not in another tab.
            Where::Right | Where::Below => {
                let windows = self.layout.windows_of(self.layout.current());
                windows.into_iter().find(shows)
            }
            Where::Tab => None,
        };
        // What is chosen for a window comes there, wherever it was.
        let fills = place == Where::Here && (self.is_free() || self.pane().split);
        if let Some(window) = open.filter(|window| fills && *window != focus) {
            self.give_up(window, out);
            self.go_in(focus, content);
        } else if let Some(window) = open {
            self.jump_to(window);
        } else if let Some(window) = self.window_for(place) {
            self.go_in(window, content);
        }
    }

    pub(super) fn start(&mut self, window: WindowId, new: New, out: &mut Vec<Effect>) {
        // What is typed ahead of a shell is no command.
        self.cut_off = Some(Instant::now());
        let New {
            machine,
            cwd,
            run,
            resume,
            parent,
            draft,
            ended,
            worktree,
        } = new;
        let title = run
            .as_ref()
            .map(|run| self.harness_title(&machine, &run.harness));
        let start = self.occupy(window, &machine, title, draft);
        start.parent = parent;
        let was = ended.as_ref().map(|ended| ended.session().main().into());
        start.ended = ended;
        // One that was there before is nothing to ask for the next session.
        let tree = worktree.clone().filter(|tree| !tree.again);
        start.worktree = tree;
        let window = start.window;
        let vim = run.is_some() && self.is_vim();
        let (harness, model, effort) = run.map_or((None, None, None), |run| {
            (Some(run.harness), run.model, run.effort)
        });
        out.push(Effect::Start {
            window,
            machine,
            cwd,
            harness,
            vim,
            model,
            effort,
            resume,
            worktree,
            was,
        });
    }

    /// A session is on its way to a window: an agent of this title, with what
    /// is written to it already, or a terminal.
    pub(super) fn occupy(
        &mut self,
        window: WindowId,
        machine: &str,
        title: Option<String>,
        mut draft: Option<Draft>,
    ) -> &mut Start {
        let window = self.renewed(window);
        let mut old = self.panes.remove(&window).unwrap_or_default();
        let kept = old.jumps.clone();
        old.leave();
        let mut jumps = std::mem::replace(&mut old.jumps, kept);
        jumps.before = old.content.session().cloned().or(jumps.before);
        if title.is_some() && draft.is_none() {
            // What is written to another one on its way here is for this one
            // now, unless it was sent.
            let mut starts = self.starts.iter_mut();
            let other = starts.find(|start| Some(start.window) == old.starting);
            draft = other.and_then(|other| other.draft.take_if(|draft| !draft.waits));
            if draft.is_none() && self.config.options.chat {
                draft = Some(self.spare.pop().unwrap_or_default());
            }
        }
        if let Some(draft) = &mut draft {
            draft.editor.insert_near();
        }
        let pane = Pane {
            starting: Some(window),
            rows: old.rows,
            harness: title,
            jumps,
            before: if old.starting.is_some() {
                old.before
            } else {
                (old.content != Content::Empty).then(|| Box::new(old))
            },
            ..Pane::default()
        };
        // One that ended out of sight begins there again.
        if self.layout.tab_of(window).is_some() {
            self.panes.insert(window, pane);
        }
        self.starts.push(Start {
            window,
            machine: machine.into(),
            parent: None,
            draft,
            ended: None,
            worktree: None,
            runs: None,
        });
        self.starts.last_mut().expect("one was put there")
    }

    pub(super) fn no_conversation(&mut self) {
        let text = self.tr(
            "Its terminal shows all of this session",
            "このセッションはターミナルですべて表示しています",
        );
        self.say(text, false);
    }

    fn flip_chat(&mut self, out: &mut Vec<Effect>) {
        if !self.is_vim() && self.popup(self.pane()).is_some() {
            return self.leave_terminal(out);
        }
        let Content::Session(session) = &self.pane().content else {
            return self.offer_session();
        };
        let session = session.clone();
        if !self.info(&session).is_some_and(|info| info.chat) {
            return self.no_conversation();
        }
        self.thaw();
        let chat = !self.is_chat(self.pane());
        let pane = self.pane_mut();
        pane.reading = false;
        // What stands in its own field goes along.
        pane.adopted = false;
        self.chats.insert(session, chat);
    }

    // ── Shells ─────────────────────────────────────────────────────────

    fn new_terminal(&mut self, out: &mut Vec<Effect>) {
        if let Some(near) = self.start_near(out) {
            self.new_terminal_on(near.machine, out);
        }
    }

    pub(super) fn new_terminal_on(&mut self, machine: String, out: &mut Vec<Effect>) {
        let cwd = self.folder_of(self.session_near().as_ref(), &machine);
        let place = if self.is_free() {
            Where::Here
        } else {
            Where::Below
        };
        if let Some(window) = self.window_for(place) {
            let new = New {
                machine,
                cwd,
                ..New::default()
            };
            self.start(window, new, out);
        }
    }

    /// Nothing is in the window with the keyboard, nor on its way there.
    pub(super) fn is_free(&self) -> bool {
        let pane = self.pane();
        pane.content == Content::Empty && pane.starting.is_none()
    }

    pub(super) fn folder_of(&self, session: Option<&SessionRef>, machine: &str) -> String {
        session
            .filter(|session| session.machine == machine)
            .and_then(|session| self.info(session)?.cwd.clone())
            .unwrap_or_else(|| self.home(machine).into())
    }

    /// Shows the shell that belongs to the session here, or hides it.
    fn toggle_terminal(&mut self, out: &mut Vec<Effect>) {
        let focus = self.layout.focus();
        // It is still on its way.
        let starting = self.pane().starting;
        let mut starts = self.starts.iter();
        let starts_here =
            starts.any(|start| Some(start.window) == starting && start.parent.is_some());
        if starts_here {
            return self.close_window(focus);
        }
        let Some(here) = self.some_session() else {
            return;
        };
        let shown = |session: &SessionRef| {
            let windows = self.layout.windows_of(self.layout.current());
            windows
                .into_iter()
                .find(|id| self.panes[id].content.session() == Some(session))
        };
        let parent = self
            .shells
            .iter()
            .find(|(_, shell)| **shell == here)
            .map(|(parent, _)| parent.clone());
        if let Some(parent) = parent {
            match shown(&parent) {
                Some(window) => {
                    self.close_window(focus);
                    self.focus(window);
                }
                None => {
                    self.go_in(focus, Content::Session(parent));
                }
            }
            return;
        }
        if let Some(shell) = self.shells.get(&here).cloned() {
            if let Some(window) = shown(&shell) {
                self.close_window(window);
            } else if let Some(window) = self.window_below() {
                self.show(window, Content::Session(shell));
            }
            return;
        }
        if let Some(start) = self
            .starts
            .iter()
            .find(|start| start.parent.as_ref() == Some(&here))
        {
            return self.close_window(start.window);
        }
        if self.machine_problem(&here) {
            return;
        }
        if let Some(window) = self.window_below() {
            let new = New {
                machine: here.machine.clone(),
                cwd: self.folder_of(Some(&here), &here.machine),
                parent: Some(here),
                ..New::default()
            };
            self.start(window, new, out);
        }
    }

    fn window_below(&mut self) -> Option<WindowId> {
        self.sidebar.focused = false;
        let from = self.layout.focus();
        let window = self.split(Side::Down, Some(SHELL_SHARE));
        self.new_window(window, from)
    }

    /// Whether nothing can be started where this session is. Then says what helps.
    pub(super) fn machine_problem(&mut self, session: &SessionRef) -> bool {
        match self.machine(&session.machine) {
            Some(machine) if machine.connected && machine.control => return false,
            Some(_) => self.want(&session.machine.clone()),
            None => {}
        }
        true
    }

    /// The user wants something of a machine that is away, or that only lets
    /// this device watch.
    pub(super) fn want(&mut self, id: &str) {
        let Some(machine) = self.machine(id) else {
            return;
        };
        let text = match &machine.needs {
            _ if machine.connected => self
                .tr(
                    "Add this device to {} again with “May type”: until then it watches",
                    "{}で「操作」を選んで、このデバイスを追加し直してください。今は表示のみです",
                )
                .replace("{}", &machine.name),
            Some(needs) => needs.clone(),
            None => return self.wait_for(id),
        };
        self.say(&text, true);
    }

    /// Something starts on some machine, and none can be used now: the one that
    /// could is connected, and without any the first is added.
    pub(super) fn want_a_machine(&mut self, out: &mut Vec<Effect>) {
        let mut machines = self.machines.iter();
        let away = machines.find(|machine| machine.control && !machine.connected);
        match away.or(self.machines.first()).map(|one| one.id.clone()) {
            Some(machine) => self.want(&machine),
            None => self.pick_machine(out),
        }
    }
}
