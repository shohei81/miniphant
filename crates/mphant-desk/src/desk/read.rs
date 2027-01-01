//! Reading: a text, a conversation, a frozen shell and the sidebar's list.
//! What each command does is told in [`crate::reader`].

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::run::Where;
use super::{Asks, Content, Desk, Land, label, with_comment};
use crate::clock::Instant;
use crate::command;
use crate::motion::Lines;
use crate::reader::{Reader, Search, Step};
use crate::{
    Effect, LineKind, Machine, Paint, SessionInfo, SessionRef, Span, Target, TextLine, View,
    WindowId,
};

/// How far a page goes in the sidebar, whose height the desk does not know.
const PAGE: i64 = 20;

/// What waits for a terminal's text.
#[derive(Debug, Clone, Copy)]
pub(super) enum Begun {
    Command(&'static str, Option<u32>),
    Copy(Step, Option<u32>),
}

impl Desk {
    pub(super) fn read(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        if command == "read.peek" {
            self.peek(out);
        } else if self.sidebar.focused {
            self.read_sidebar(command, count, out);
        } else if command == "read.link" {
            self.open_link_here(count, out);
        } else if command == "read.quote" {
            self.quote(out);
        } else if self.in_page() {
            self.read_page(command, count, out);
        } else if command == "read.search" && self.is_live() {
            // What a program shows is searched as text, until one goes back.
            self.begin(Begun::Command("read.search", None), out);
        } else if self.rests(self.pane()) {
            self.read_terminal(command, count, out);
        } else if self.reads_text() {
            self.read_text(command, count, out);
        } else if self.talks(self.pane()) {
            self.read_talk(command, count, out);
        } else if command == "read.close" && self.is_free() {
            self.close_text(out);
        } else if self.pane().starting.is_some() {
            let text = self.tr("It is still starting", "まだ開始しています");
            self.say(text, false);
        } else if command == "read.type" && self.is_free() {
            match self.pane().problem.clone() {
                Some(problem) => self.say(&problem, false),
                None => self.offer_session(),
            }
        }
    }

    /// A terminal in Normal mode. It is live until something is to be done with
    /// its text.
    fn read_terminal(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let pane = self.pane();
        let Some(session) = pane.content.session().cloned() else {
            return;
        };
        match command {
            // `viw` typed out of habit is not meant for the shell.
            "read.type" if self.has_selection() => {}
            "read.type" | "read.close" if self.is_gone(&session) => {
                let name = self.pane().agent.clone();
                self.ended(window, false, false, name, out);
            }
            "read.type" | "read.close" => {
                if command == "read.close" {
                    self.left_shell = Some(Instant::now());
                }
                self.thaw();
                self.machine_problem(&session);
            }
            "read.reload" => self.freeze(out),
            _ if pane.text.is_some() => self.read_text(command, count, out),
            _ => {
                if let Some(spec) = command::find(command) {
                    self.begin(Begun::Command(spec.name, count), out);
                }
            }
        }
    }

    /// A terminal that is typed into has the keyboard.
    fn is_live(&self) -> bool {
        let pane = self.pane();
        !self.sidebar.focused
            && matches!(pane.content, Content::Session(_))
            && !self.is_chat(pane)
            && !self.rests(pane)
    }

    fn begin(&mut self, begun: Begun, out: &mut Vec<Effect>) {
        if !self.pane().frozen {
            self.freeze(out);
        }
        self.pane_mut().begun.push(begun);
    }

    /// The text of the terminal here is there: what was begun is done with it.
    pub(super) fn go_on_reading(&mut self, out: &mut Vec<Effect>) {
        for begun in std::mem::take(&mut self.pane_mut().begun) {
            match begun {
                Begun::Command(command, count) => self.read(command, count, out),
                Begun::Copy(step, count) => self.copy_passed(step, count, out),
            }
        }
    }

    /// The window with the keyboard has a cursor in a text.
    pub(super) fn reads_text(&self) -> bool {
        let pane = self.pane();
        !self.sidebar.focused && (self.rests(pane) || pane.content.has_lines())
    }

    pub(super) fn has_selection(&self) -> bool {
        self.sidebar.anchor.is_some()
            || !self.sidebar.focused && self.pane().selected.is_some()
            || self.reads_text()
                && self
                    .pane()
                    .text
                    .as_ref()
                    .is_some_and(|text| text.selection().is_some())
    }

    fn unselect(&mut self) {
        let pane = self.pane_mut();
        pane.selected = None;
        if let Some(text) = &mut pane.text {
            text.unselect();
        }
    }

    /// Sessions are selected, in the sidebar or the overview.
    pub(super) fn selects_sessions(&self) -> bool {
        (self.sidebar.focused || self.in_overview()) && self.has_selection()
    }

    /// `<Esc>` where nobody else reads it.
    pub(super) fn escape(&mut self, out: &mut Vec<Effect>) {
        if self.sidebar.focused {
            if self.sidebar.anchor.take().is_some() {
                return;
            }
            if self.sidebar.filter.is_empty() {
                self.sidebar.focused = false;
            } else {
                self.sidebar.filter.clear();
            }
            return;
        }
        if self.has_selection() {
            self.unselect();
            return;
        }
        if self.in_overview() && self.group.is_some() {
            return self.show_group(None);
        }
        let marked = std::mem::take(&mut self.marks);
        if marked && self.in_page() {
            self.find_in_page(false, false, out);
        }
        if !self.is_vim() {
            return self.step_out(marked, out);
        }
        self.say_what_stops();
        // A shell this device may only watch can be read all the same.
        let pane = self.pane();
        if let Content::Session(session) = &pane.content
            && !pane.frozen
            && !self.is_chat(pane)
            && self.info(session).is_some_and(|info| info.agent.is_none())
        {
            self.leave_shell(out);
        }
    }

    /// `<Esc>` on the standard keyboard goes back by one step: the marks of a
    /// search, then the text.
    fn step_out(&mut self, marked: bool, out: &mut Vec<Effect>) {
        let pane = self.pane();
        if marked {
        } else if pane.frozen {
            self.thaw();
        } else if self.has_composer(pane) {
            self.write_here();
        } else if matches!(pane.content, Content::Text(_)) {
            self.close_text(out);
        }
    }

    /// The keyboard goes from a shell to its text.
    pub(super) fn leave_shell(&mut self, out: &mut Vec<Effect>) {
        if let Some(session) = self.pane().content.session().cloned() {
            self.terminals.entry(session).or_default().normal = true;
        }
        self.freeze(out);
    }

    fn freeze(&mut self, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let pane = self.pane_mut();
        pane.frozen = true;
        pane.text = None;
        out.push(Effect::Freeze { window });
    }

    /// The terminal in the window with the keyboard is live again, and typed
    /// into.
    pub(super) fn thaw(&mut self) {
        let session = self.pane().content.session().cloned();
        if let Some(terminal) = session.and_then(|of| self.terminals.get_mut(&of)) {
            terminal.normal = false;
        }
        let pane = self.pane_mut();
        if pane.frozen {
            pane.frozen = false;
            pane.text = None;
            pane.begun.clear();
        }
    }

    // ── A text ─────────────────────────────────────────────────────────

    fn read_text(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let is_vim = self.is_vim();
        let pane = self.pane_mut();
        let is_list = matches!(pane.content, Content::Text(View::Files { .. }));
        match command {
            "read.close" => return self.close_text(out),
            "read.reload" => {
                if let Content::Text(View::Subagents { session }) = &pane.content {
                    let session = session.clone();
                    self.reload_subagents(&session);
                } else if let Content::Text(view) = &pane.content
                    && pane.content.is_loaded()
                {
                    let view = view.clone();
                    out.push(Effect::Load { window, view });
                }
                return;
            }
            "read.parent" => return self.go_up(out),
            "read.group" => {
                if self.in_overview() {
                    self.next_group();
                }
                return;
            }
            // In a list of files the sides are the folders above and below.
            "read.left" | "read.right" if is_list => {
                return if command == "read.left" {
                    self.go_up(out);
                } else {
                    self.open_target(Where::Here, out);
                };
            }
            _ => {}
        }
        let Some(text) = &mut pane.text else { return };
        if let Some(step) = Step::of(command) {
            // The arrows leave a selection, as in any text field.
            if !is_vim {
                text.unselect();
            }
            return text.go(step, count);
        }
        if let Some(side) = command.strip_prefix("read.extend_")
            && let Some(step) = Step::of(&format!("read.{side}"))
        {
            if text.selection().is_none() {
                text.select(false);
            }
            return text.go(step, count);
        }
        match command {
            "read.search" => self.ask_search(false),
            "read.search_back" => self.ask_search(true),
            "read.next_match" | "read.previous_match" => self.match_again(command, count, out),
            "read.search_word" => {
                if let Some((start, query)) = text.word_here() {
                    text.go_to(start);
                    self.marks = true;
                    self.search = Some(Search::new(query, false, true));
                    self.next_match(false, count.unwrap_or(1), out);
                }
            }
            "read.select" => text.select(false),
            "read.select_lines" => text.select(true),
            "read.copy" | "read.copy_line" => {
                if command == "read.copy_line" && text.selection().is_some_and(|by| !by.lines) {
                    text.select(true);
                }
                let copied = text
                    .take_selected()
                    .unwrap_or_else(|| text.copy_lines(count.unwrap_or(1)));
                self.copy(copied, out);
            }
            "read.copy_code" => self.no_code(),
            "read.copy_all" => {
                let all = match &pane.told[..] {
                    [] => text.whole(),
                    told => told.join("\n"),
                };
                self.copy(all, out);
            }
            "read.open" => self.open_target(Where::Here, out),
            "read.open_right" => self.open_target(Where::Right, out),
            "read.open_below" => self.open_target(Where::Below, out),
            "read.open_tab" => self.open_target(Where::Tab, out),
            _ => {}
        }
    }

    pub(super) fn copy_passed(&mut self, step: Step, count: Option<u32>, out: &mut Vec<Effect>) {
        if self.pane().text.is_none() && self.rests(self.pane()) {
            return self.begin(Begun::Copy(step, count), out);
        }
        let text = self.pane_mut().text.as_mut();
        if let Some(copied) = text.and_then(|text| text.passed(step, count)) {
            self.copy(copied, out);
        }
    }

    pub(super) fn copy(&mut self, text: String, out: &mut Vec<Effect>) {
        let lines = text.lines().count().max(1);
        let said = match (lines, self.japanese) {
            (1, false) => "Copied".into(),
            (1, true) => "コピーしました".into(),
            (_, false) => format!("{lines} lines copied"),
            (_, true) => format!("{lines}行コピーしました"),
        };
        self.say(&said, false);
        out.push(Effect::Copy(text));
    }

    pub(super) fn no_code(&mut self) {
        let text = self.tr("No code block here", "ここにコードブロックはありません");
        self.say(text, false);
    }

    fn open_target(&mut self, place: Where, out: &mut Vec<Effect>) {
        let pane = self.pane();
        let target = pane
            .text
            .as_ref()
            .and_then(|text| text.line()?.target.clone());
        // A line that opens nothing may name a page.
        if target.is_none()
            && let Some(link) = self.link_at_cursor(false)
            && let Some((session, at)) = self.page_of_link(&link)
        {
            return self.open_page(session, at, place, out);
        }
        let (view, land) = match (target, self.pane().content.session().cloned()) {
            (Some(Target::Session { session }), _) => {
                return self.go_to_session(session, place, out);
            }
            (Some(Target::Subagent { id }), _) => return self.open_subagent(id, place, out),
            (Some(Target::Run { line }), _) => return self.obey_line(&line, out),
            (Some(Target::Save { path }), Some(session)) => {
                return out.push(Effect::Save { session, path });
            }
            (Some(Target::Folder { path }), Some(session)) => (View::Files { session, path }, None),
            (Some(Target::File { path, line }), Some(session)) => {
                return self.open_file(session, path, line, place, out);
            }
            _ => return,
        };
        self.open_view(view, land, place, out);
    }

    /// To the folder above, with the cursor on what the user comes from.
    fn go_up(&mut self, out: &mut Vec<Effect>) {
        let (session, path, target) = match &self.pane().content {
            Content::Text(View::Files { session, path }) if !path.is_empty() => {
                let target = Target::Folder { path: path.clone() };
                (session.clone(), path, target)
            }
            Content::Text(View::File { session, path }) => {
                let line = None;
                let path_of = path.clone();
                (
                    session.clone(),
                    path,
                    Target::File {
                        path: path_of,
                        line,
                    },
                )
            }
            _ => return,
        };
        let above = path.rsplit_once('/').map_or("", |(above, _)| above);
        let view = View::Files {
            session,
            path: above.into(),
        };
        if let Content::Text(last) = self.pane().jumps.last().unwrap_or(&Content::Empty)
            && *last == view
        {
            return self.walk(false, 1, out);
        }
        self.open_view(view, Some(Land::On(target)), Where::Here, out);
    }

    // ── Quoting ────────────────────────────────────────────────────────

    /// Asks what the user has to say to the lines that are selected, or to the
    /// line or the message here. Both go into the message to the agent, which
    /// is sent when the user is through.
    /// Of a page the message gets a picture, and the user writes there.
    fn quote(&mut self, out: &mut Vec<Effect>) {
        if self.in_page() {
            if let Some(to) = self.agent_to_tell() {
                self.tell_of_page(to, out);
            }
            return;
        }
        let Some(quote) = self.quoted().filter(|quote| !quote.is_empty()) else {
            return;
        };
        if let Some(to) = self.agent_to_tell() {
            self.prompt(Asks::Comment { to, quote }, String::new());
        }
    }

    /// The agent that gets it, if it can be written to now; else says what helps.
    pub(super) fn agent_to_tell(&mut self) -> Option<SessionRef> {
        match self.agent_near() {
            Some(to) if self.machine_problem(&to) => {}
            Some(to) if !self.info(&to).is_some_and(|info| info.chat) => self.no_conversation(),
            Some(to) => return Some(to),
            None => {
                let text = self.tr(
                    "{keys} starts an agent in this folder, to send it to",
                    "{keys} でこのフォルダにエージェントを起動すると、送れます",
                );
                self.propose("agent.new", text);
            }
        }
        None
    }

    pub(super) fn add_quote(&mut self, to: SessionRef, quote: &str, comment: &str) {
        self.add_to_draft(to.clone(), &with_comment(quote, comment));
        // It is seen and sent there.
        self.chats.insert(to.clone(), true);
        self.unselect();
        let name = self.info(&to).map(label).unwrap_or_default();
        let text = self.tr(
            "Added to your message to {}",
            "{}へのメッセージに追加しました",
        );
        self.say(&text.replace("{}", &name), false);
    }

    /// The agent that what is read here is about: the one of the session, the
    /// one a shell belongs to, or the one of this folder the user was with
    /// last.
    fn agent_near(&self) -> Option<SessionRef> {
        let here = self.session_here()?;
        let folder_of = |session: &SessionRef| {
            let info = self.info(session)?;
            info.agent.as_ref()?;
            info.cwd.as_deref()
        };
        if folder_of(&here).is_some() {
            return Some(here);
        }
        let mut shells = self.shells.iter();
        let parent = shells.find(|(_, shell)| **shell == here);
        if let Some((parent, _)) = parent.filter(|(parent, _)| folder_of(parent).is_some()) {
            return Some(parent.clone());
        }
        let folder = self.info(&here)?.cwd.as_deref()?;
        let mut others = self.recent.iter();
        others
            .find(|other| other.machine == here.machine && folder_of(other) == Some(folder))
            .cloned()
    }

    /// What is selected, or the line or the message here, as one writes it to
    /// an agent: where it stands, and the lines themselves unless they are
    /// many.
    fn quoted(&self) -> Option<String> {
        let pane = self.pane();
        if !self.reads_text() {
            let text = pane.selected.clone().or_else(|| self.said_here())?;
            let lines: Vec<_> = text.lines().map(|line| format!("> {line}")).collect();
            return Some(lines.join("\n"));
        }
        let (first, lines) = pane.text.as_ref()?.lines_here();
        let texts = || lines.iter().map(|line| line.text.as_str());
        match &pane.content {
            Content::Text(View::File { path, .. }) => {
                let first = first + 1;
                let place = place(path, first, first + lines.len() as u32 - 1);
                if lines.len() > QUOTED {
                    return Some(place);
                }
                let ending = path.rsplit_once('.').map_or("", |(_, ending)| ending);
                Some(place + &fenced(ending, texts()))
            }
            Content::Text(View::Diff { .. }) => {
                let targets = || {
                    lines.iter().filter_map(|line| match &line.target {
                        Some(Target::File { path, line }) => Some((path, *line)),
                        _ => None,
                    })
                };
                let (path, _) = targets().next()?;
                let mut numbers = targets().filter(|(other, _)| *other == path);
                let from = numbers.find_map(|(_, line)| line);
                let to = numbers.filter_map(|(_, line)| line).next_back().or(from);
                let place = match (from, to) {
                    (Some(from), Some(to)) => place(path, from.min(to), from.max(to)),
                    _ => format!("`{path}`\n"),
                };
                let marked: Vec<String> = lines
                    .iter()
                    .filter(|line| !matches!(line.kind, LineKind::Heading | LineKind::Quiet))
                    .map(|line| match line.kind {
                        LineKind::Added => format!("+{}", line.text),
                        LineKind::Removed => format!("-{}", line.text),
                        LineKind::Hunk => line.text.clone(),
                        _ => format!(" {}", line.text),
                    })
                    .collect();
                if marked.len() > QUOTED {
                    return Some(place);
                }
                Some(place + &fenced("diff", marked.iter().map(String::as_str)))
            }
            Content::Text(View::Files { .. }) => {
                let paths = lines.iter().filter_map(|line| match line.target.as_ref()? {
                    Target::Folder { path } => Some(format!("`{path}/`")),
                    Target::File { path, .. } => Some(format!("`{path}`")),
                    _ => None,
                });
                Some(paths.collect::<Vec<_>>().join("\n"))
            }
            Content::Session(_) => Some(fenced("", texts())),
            _ => None,
        }
    }

    // ── Searching, in a text and in a conversation ─────────────────────

    pub(super) fn match_again(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let Some(search) = &self.search else { return };
        let back = search.back != (command == "read.previous_match");
        self.marks = true;
        if !self.next_match(back, count.unwrap_or(1), out) {
            self.not_found();
        }
    }

    /// Goes to a match; false when there is none.
    pub(super) fn next_match(&mut self, back: bool, times: u32, out: &mut Vec<Effect>) -> bool {
        let Some(search) = self.search.clone() else {
            return false;
        };
        let mut wrapped = false;
        if self.in_page() {
            for _ in 0..times.clamp(1, 99) {
                self.find_in_page(back, false, out);
            }
            return true;
        }
        for _ in 0..times.clamp(1, 999) {
            let found = if self.reads_text() {
                self.match_in_text(&search, back)
            } else {
                self.match_in_talk(&search, back)
            };
            match found {
                Some(past_end) => wrapped |= past_end,
                None => return false,
            }
        }
        if !self.reads_text()
            && let Some(seq) = self.seq_here()
        {
            let window = self.layout.focus();
            out.push(Effect::Reveal { window, seq });
        }
        if wrapped {
            let text = if back {
                self.tr("Went on from the end", "末尾から検索を続けました")
            } else {
                self.tr("Went on from the start", "先頭から検索を続けました")
            };
            self.say(text, false);
        }
        true
    }

    fn match_in_text(&mut self, search: &Search, back: bool) -> Option<bool> {
        let text = self.pane_mut().text.as_mut()?;
        let (to, wrapped) = text.search(search, text.cursor()?, back)?;
        text.go_to(to);
        Some(wrapped)
    }

    /// Whether the search has a match at all.
    pub(super) fn is_found(&self) -> bool {
        let Some(search) = &self.search else {
            return false;
        };
        if let Some(found) = self.is_in_page() {
            found
        } else if self.reads_text() {
            let text = self.pane().text.as_ref();
            text.is_some_and(|text| text.search(search, Default::default(), false).is_some())
        } else {
            self.is_in_talk(search)
        }
    }

    pub(super) fn not_found(&mut self) {
        let query = self.search.as_ref().map_or("", |search| &search.query);
        let text = if self.japanese {
            format!("「{query}」: 一致なし")
        } else {
            format!("No matches for “{query}”")
        };
        self.say(&text, true);
    }

    // ── The sidebar ────────────────────────────────────────────────────

    pub(super) fn focus_sidebar(&mut self) {
        self.sidebar.cursor = self.session_here();
        self.sidebar.visible = true;
        self.sidebar.focused = true;
        self.keep_sidebar_cursor(0);
    }

    pub(super) fn hide_sidebar(&mut self) {
        self.sidebar.visible = false;
        self.sidebar.focused = false;
    }

    /// The sessions the sidebar lists: those with every word of the filter.
    pub(super) fn listed(&self) -> impl Iterator<Item = (&Machine, &SessionInfo)> {
        let exact = self.sidebar.filter.chars().any(char::is_uppercase);
        let words: Vec<&str> = self.sidebar.filter.split_whitespace().collect();
        self.sessions().filter(move |(machine, info)| {
            if words.is_empty() {
                return true;
            }
            let mut text = [
                Some(info.name.as_str()),
                Some(info.agent.as_deref().unwrap_or("shell")),
                info.title.as_deref(),
                info.cwd.as_deref(),
                info.branch.as_deref(),
                Some(machine.name.as_str()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
            if !exact {
                text = text.to_lowercase();
            }
            words.iter().all(|word| text.contains(word))
        })
    }

    /// The same by their names.
    pub(super) fn listed_refs(&self) -> Vec<SessionRef> {
        let refs = self
            .listed()
            .map(|(machine, info)| SessionRef::of(machine, info));
        refs.collect()
    }

    /// The cursor stands on a session that is listed: when its own is not, on
    /// the one that has this place now.
    pub(super) fn keep_sidebar_cursor(&mut self, place: usize) {
        let mut listed = self.listed_refs();
        if !self
            .sidebar
            .cursor
            .as_ref()
            .is_some_and(|cursor| listed.contains(cursor))
        {
            let place = place.min(listed.len().saturating_sub(1));
            self.sidebar.cursor = (place < listed.len()).then(|| listed.swap_remove(place));
        }
    }

    fn read_sidebar(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let times = i64::from(count.unwrap_or(1));
        let place = match command {
            "read.extend_down" | "read.extend_up" => return,
            "read.down" => return self.move_sidebar(times),
            "read.up" => return self.move_sidebar(-times),
            "read.half_down" => return self.move_sidebar(times * PAGE / 2),
            "read.half_up" => return self.move_sidebar(-times * PAGE / 2),
            "read.page_down" => return self.move_sidebar(times * PAGE),
            "read.page_up" => return self.move_sidebar(-times * PAGE),
            "read.top" | "read.bottom" => {
                let listed = self.listed_refs();
                let last = listed.len().saturating_sub(1);
                let at = match count {
                    Some(number) => (number as usize).saturating_sub(1).min(last),
                    None if command == "read.top" => 0,
                    None => last,
                };
                self.sidebar.cursor = listed.into_iter().nth(at);
                return;
            }
            "read.search" | "read.search_back" => return self.ask_filter(),
            "read.select" | "read.select_lines" => {
                self.sidebar.anchor = match self.sidebar.anchor.take() {
                    Some(_) => None,
                    None => self.sidebar.cursor.clone(),
                };
                return;
            }
            "read.close" => return self.hide_sidebar(),
            "read.type" => {
                self.sidebar.focused = false;
                return;
            }
            "read.open" => Where::Here,
            "read.open_right" => Where::Right,
            "read.open_below" => Where::Below,
            "read.open_tab" => Where::Tab,
            _ => return,
        };
        if let Some(session) = self.sidebar.cursor.clone() {
            self.go_to_session(session, place, out);
        }
    }

    fn move_sidebar(&mut self, by: i64) {
        let listed = self.listed_refs();
        let at = listed
            .iter()
            .position(|session| Some(session) == self.sidebar.cursor.as_ref())
            .unwrap_or(0) as i64;
        let to = (at + by).clamp(0, (listed.len() as i64 - 1).max(0));
        self.sidebar.cursor = listed.into_iter().nth(to as usize);
    }

    // ── What fits ──────────────────────────────────────────────────────

    /// How many cells of a line fit in a window, whichever app draws it.
    pub(super) fn cells(&self, window: WindowId) -> usize {
        let width = self.layout.frame(window).width - 2.0 * EDGE;
        (width / self.layout.space().cell_width).max(0.0) as usize
    }
}

/// What the apps keep free at both sides of a text, in points.
const EDGE: f64 = 16.0;
/// How many lines of a file go along with their place: an agent reads more of
/// them itself.
const QUOTED: usize = 60;

/// `src/main.rs:10-14` on a line of its own.
fn place(path: &str, from: u32, to: u32) -> String {
    if from == to {
        format!("`{path}:{from}`\n")
    } else {
        format!("`{path}:{from}-{to}`\n")
    }
}

/// Lines as a block of code, whatever they have in them.
fn fenced<'a>(ending: &str, lines: impl Iterator<Item = &'a str> + Clone) -> String {
    let ticks = |line: &str| line.len() - line.trim_start_matches('`').len();
    let longest = lines.clone().map(|line| ticks(line.trim_start())).max();
    let fence = "`".repeat(longest.unwrap_or(0).max(2) + 1);
    let mut block = format!("{fence}{ending}\n");
    for line in lines {
        block.push_str(line);
        block.push('\n');
    }
    block + &fence
}

/// A text in pieces of at most so many cells, broken between words.
pub(super) fn wrapped(text: &str, cells: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut width) = (0, 0);
    for (at, word) in text.split_word_bound_indices() {
        let wide = word.width();
        if width + wide > cells && !word.trim().is_empty() && at > start {
            parts.push(text[start..at].trim_end());
            (start, width) = (at, 0);
        }
        width += wide;
    }
    parts.push(&text[start..]);
    parts
}

/// A line of columns: the text of each, how many cells it takes with the
/// space after it, and what it is painted as.
pub(super) fn painted(columns: &[(&str, usize, Option<Paint>)]) -> TextLine {
    let mut line = TextLine::default();
    let mut at = 0;
    for (text, cells, paint) in columns {
        let end = at + text.graphemes(true).count() as u32;
        if let Some(paint) = *paint
            && end > at
        {
            line.spans.push(Span {
                start: at,
                end,
                paint,
            });
        }
        let gap = cells.saturating_sub(text.width());
        line.text.push_str(text);
        line.text.extend(std::iter::repeat_n(' ', gap));
        at = end + gap as u32;
    }
    line
}

/// A place in a text as the status line tells it.
pub(super) fn ruler(text: &Reader) -> String {
    let Some(cursor) = text.cursor() else {
        return String::new();
    };
    let percent = u64::from(cursor.line + 1) * 100 / u64::from(text.count());
    format!("{},{}  {percent}%", cursor.line + 1, cursor.column + 1)
}
