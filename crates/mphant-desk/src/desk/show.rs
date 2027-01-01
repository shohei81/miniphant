//! What the apps draw.

use std::collections::HashMap;

use super::read::ruler;
use super::{Asks, Content, Desk, Over, Pane, called};
use crate::key::{symbols, uncapped};
use crate::layout::HEAD;
use crate::motion::Lines;
use crate::picker::Kind;
use crate::{
    ConnectState, Head, Held, Hint, Listed, Mode, MoreTabs, Part, Picker, Prompt, Rect,
    SessionInfo, SessionRef, Shown, Sidebar, Status, StatusLine, StripPart, Tab, Typing, View,
    WayBack, Window, WindowId, icon,
};

/// How many tabs keep their terminals: the one here and those the user was in
/// last. Each costs a terminal's memory, and as many as one likes may be open.
const HELD: usize = 8;

/// Lines added and removed in the session's working tree.
fn changes(info: &SessionInfo) -> (Option<u32>, Option<u32>) {
    let some = |count: u32| (count > 0).then_some(count);
    info.changes.map_or((None, None), |changes| {
        (some(changes.added), some(changes.removed))
    })
}

/// What a tab is called whose window with the keyboard has this in it, and
/// this head.
fn tab_title(content: &Content, head: Head) -> String {
    match content {
        Content::Text(View::File { .. }) => head.detail,
        Content::Text(View::Files { .. }) => head.detail,
        Content::Text(View::Overview) => head.name,
        Content::Text(_) if !head.detail.is_empty() => {
            format!("{}  {}", head.detail, head.name)
        }
        _ => head.name,
    }
}

impl Desk {
    pub fn shown(&self) -> Shown {
        let (windows, dividers) = self.layout.shown();
        let focus = self.layout.focus();
        let windows = windows
            .into_iter()
            .map(|(id, whole)| {
                let pane = &self.panes[&id];
                let text = pane.text.as_ref();
                let (block, step) = self.cursor_in_talk(pane);
                let waits = self.waits_here(id);
                let problem = waits.as_deref().or(pane.problem.as_deref());
                let problem = problem.map(uncapped);
                let is_headed = self.is_headed(id);
                let height = if is_headed {
                    HEAD.min(whole.height)
                } else {
                    0.0
                };
                Window {
                    id,
                    frame: Rect {
                        y: whole.y + height,
                        height: whole.height - height,
                        ..whole
                    },
                    head: is_headed.then(|| Head {
                        frame: Rect { height, ..whole },
                        back: self.back_shown(id),
                        ..self.head_on_machine(pane)
                    }),
                    view: self.view(pane),
                    focused: id == focus,
                    part: self.part(pane),
                    starting: pane.starting.is_some(),
                    problem: problem.as_ref().map(|(text, _)| text.clone()),
                    problem_keys: problem.map(|(_, keys)| keys).unwrap_or_default(),
                    block,
                    step,
                    marked: self.has_mark(id),
                    opened: pane.opened.clone(),
                    whole: pane.whole.clone(),
                    selects: pane.selected.is_some(),
                    unfolded: pane.unfolded.clone(),
                    frozen: pane.frozen,
                    wrap: self.options().text_wrap && pane.content.has_lines(),
                    lines: text.map_or(0, |text| text.count()),
                    top: text.map_or(0, |text| text.top()),
                    cursor: text.and_then(|text| text.cursor()),
                    outgoing: self.outgoing(pane),
                    composer: self.composer(pane),
                    question: self.card(pane),
                    activity: self.activity(pane),
                    subagents: self.crew_at_work(pane),
                    works: pane
                        .content
                        .conversation()
                        .is_some_and(|of| self.works(&of)),
                    popup: self.popup(pane),
                    follows: !self.is_chat(pane) || self.popup(pane).is_some(),
                    notice: self.notice(pane),
                    page: self.page_shown(pane),
                    served: self.served_shown(pane),
                }
            })
            .collect();
        let mode = self.mode();
        let tabs = self.tabs();
        let count = |tabs: &[Tab]| MoreTabs {
            count: tabs.iter().filter(|tab| !tab.shown).count() as u32,
            waiting: tabs.iter().any(|tab| !tab.shown && tab.waiting),
        };
        let (before, after) = tabs.split_at(self.first_tab.min(tabs.len()));
        let heard: Vec<_> = self.heard().collect();
        let selected = self.selected_in_sidebar();
        let here = self.layout.windows_of(self.layout.current());
        let here = here.iter().map(|window| &self.panes[window]);
        let here: Vec<_> = here
            .filter_map(|pane| pane.content.session().or_else(|| self.under(pane)))
            .collect();
        Shown {
            mode,
            tabs_before: count(before),
            tabs_after: count(after),
            tabs,
            windows,
            dividers,
            sidebar: Sidebar {
                visible: self.sidebar.visible,
                right: self.options().sidebar_right,
                focused: self.sidebar.focused,
                cursor: self.session_here(),
                filter: self.sidebar.filter.clone(),
                add_phone: self.wants_phone(),
                listed: self
                    .listed()
                    .map(|(machine, info)| {
                        let session = SessionRef::of(machine, info);
                        let (added, removed) = changes(info);
                        Listed {
                            number: self.number_of(&session),
                            icon: icon::agent(info.agent.as_deref()),
                            note: self.note(&session, info, heard.contains(&&session)),
                            added,
                            removed,
                            subagents: info.subagents,
                            pinned: info.pinned,
                            selected: selected.contains(&session),
                            on_show: here.contains(&&session),
                            name: called(info),
                            session,
                        }
                    })
                    .collect(),
            },
            status: self.status(mode),
            prompt: self.prompt_shown(),
            picker: self.picker_shown(),
            sheet: self.sheet_shown().or_else(|| self.ending_shown()),
            request: self.joining_shown(),
            asks: self.question_card(),
            hints: self.hints(),
            pages: self.pages_shown(),
        }
    }

    /// Whether the message under the cursor is marked: they have the keyboard,
    /// not the composer, or it was just copied.
    fn has_mark(&self, window: WindowId) -> bool {
        let pane = &self.panes[&window];
        let is_here = window == self.layout.focus() && !self.sidebar.focused;
        // What is selected shows by itself where one is.
        let reads = self.talks(pane) && self.part(pane) == Part::Reading && pane.selected.is_none();
        is_here && reads || self.copied.is_some_and(|(copied, _)| copied == window)
    }

    /// A window has a line on top when it is not alone, or when there is a way
    /// back from what it shows.
    pub(super) fn is_headed(&self, window: WindowId) -> bool {
        let is_text = |pane: &Pane| matches!(pane.content, Content::Text(_));
        self.layout.has_heads(window) || self.panes.get(&window).is_some_and(is_text)
    }

    fn back_shown(&self, window: WindowId) -> Option<WayBack> {
        // From a page that stands beside its conversation there is nothing to go back
        // to: it is there.
        let content = &self.panes[&window].content;
        if matches!(content, Content::Text(View::Page { .. })) && self.stands_beside(window) {
            return None;
        }
        let content = self.way_back(window)?;
        let head = self.head(&Pane::showing(content.clone()));
        let text = match &content {
            Content::Session(session) => {
                format!("{} {}", self.number_of(session), head.name)
            }
            Content::Text(View::Overview) => head.name,
            _ if head.detail.is_empty() => head.name,
            _ => head.detail,
        };
        let command = if self.is_vim() {
            "read.close"
        } else {
            self.leaves_page(window).unwrap_or("read.cancel")
        };
        Some(WayBack {
            text,
            key: self.keys_of(command).unwrap_or_default(),
        })
    }

    pub(super) fn selected_in_sidebar(&self) -> Vec<SessionRef> {
        let (Some(anchor), Some(cursor)) = (&self.sidebar.anchor, &self.sidebar.cursor) else {
            return Vec::new();
        };
        let listed = self.listed_refs();
        let find = |session| listed.iter().position(|other| other == session);
        match find(anchor).zip(find(cursor)) {
            Some((a, b)) => listed[a.min(b)..=a.max(b)].to_vec(),
            None => Vec::new(),
        }
    }

    fn view(&self, pane: &Pane) -> View {
        match &pane.content {
            Content::Empty => View::Empty,
            Content::Session(session) => View::Session {
                session: session.clone(),
                chat: self.is_chat(pane),
            },
            Content::Text(view) => view.clone(),
        }
    }

    pub(super) fn part(&self, pane: &Pane) -> Part {
        if self.is_chat(pane) || self.draft_ahead(pane).is_some() {
            return if self.popup(pane).is_some() {
                Part::Terminal
            } else if pane.reading || !self.has_composer(pane) {
                Part::Reading
            } else {
                Part::Composer
            };
        }
        let is_here = std::ptr::eq(pane, self.pane());
        if matches!(pane.content, Content::Session(_)) && !self.rests(pane)
            || is_here && self.page_is_typed()
        {
            Part::Terminal
        } else {
            Part::Reading
        }
    }

    pub(super) fn mode(&self) -> Mode {
        match &self.over {
            Some(Over::Prompt(_)) => return Mode::Prompt,
            Some(Over::Picker(_)) => return Mode::Pick,
            // No field has the keyboard.
            Some(Over::Invite(_) | Over::End(_)) => return Mode::Normal,
            None => {}
        }
        match self.typing_shown() {
            Some(Typing::Shell | Typing::Plain | Typing::Insert) => Mode::Insert,
            Some(Typing::Program) => Mode::Program,
            Some(Typing::Normal) => Mode::Normal,
            None if self.in_composer() => self.composer_mode(),
            None if self.sidebar.anchor.is_some() => Mode::VisualLine,
            None => {
                let selection = if self.reads_text() {
                    self.pane().text.as_ref().and_then(|text| text.selection())
                } else {
                    None
                };
                match selection {
                    None if self.has_selection() => Mode::Visual,
                    Some(selection) if selection.lines => Mode::VisualLine,
                    Some(_) => Mode::Visual,
                    None => Mode::Normal,
                }
            }
        }
    }

    /// As many tabs stand in the bar as there is room for, the current one
    /// among them. They move no further than they have to.
    pub(super) fn fit_tabs(&mut self) {
        let count = self.layout.tab_count();
        let current = self.layout.current();
        let room = self.tabs_room.unwrap_or(count).min(count);
        self.first_tab = self
            .first_tab
            .clamp((current + 1).saturating_sub(room), current)
            .min(count - room);
    }

    /// The tabs the user was in last, this one first.
    pub(super) fn tabs_used(&self) -> Vec<usize> {
        let mut used = vec![self.layout.current()];
        for tab in self
            .visited
            .iter()
            .filter_map(|window| self.layout.tab_of(*window))
        {
            if used.len() == HELD {
                break;
            }
            if !used.contains(&tab) {
                used.push(tab);
            }
        }
        used
    }

    /// The sessions whose terminals the app keeps, if they were on show yet:
    /// it tells what changes in them.
    pub(super) fn heard(&self) -> impl Iterator<Item = &SessionRef> {
        let tabs = self.tabs_used().into_iter();
        let windows = tabs.flat_map(|tab| self.layout.windows_of(tab));
        windows.filter_map(|window| self.terminal_of(window))
    }

    pub(super) fn is_heard(&self, session: &SessionRef) -> bool {
        self.heard().any(|heard| heard == session)
    }

    /// The session itself is on the screen.
    pub(super) fn is_on_show(&self, session: &SessionRef) -> bool {
        let (windows, _) = self.layout.shown();
        let mut contents = windows.iter().map(|(id, _)| &self.panes[id].content);
        contents.any(|content| matches!(content, Content::Session(shown) if shown == session))
    }

    fn tabs(&self) -> Vec<Tab> {
        let used = self.tabs_used();
        let room = self.tabs_room.unwrap_or(usize::MAX);
        let shown = self.first_tab..self.first_tab.saturating_add(room);
        let mut tabs: Vec<Tab> = (0..self.layout.tab_count())
            .map(|tab| {
                let windows = self.layout.windows_of(tab);
                let held: Vec<Held> = windows
                    .into_iter()
                    .filter_map(|window| {
                        let pane = &self.panes[&window];
                        // Steps, and what a subagent said, stand over no session
                        // where their window was split.
                        let is_talk = pane.content.conversation().is_some();
                        let of = pane.content.session().filter(|_| is_talk);
                        let session = self.terminal_of(window).or(of)?;
                        Some(Held {
                            window,
                            session: session.clone(),
                        })
                    })
                    .collect();
                let waits = |held: &Held| {
                    self.info(&held.session)
                        .is_some_and(|info| info.status == Status::Blocked)
                };
                let focused = &self.panes[&self.layout.focus_of(tab)];
                let head = self.head(focused);
                Tab {
                    icon: head.icon.clone(),
                    number: head.number.clone(),
                    title: match self.layout.tab_name(tab) {
                        Some(name) => name.into(),
                        None => {
                            let title = tab_title(&focused.content, head);
                            let machine = self.machine_of(focused);
                            let machine = machine.and_then(|one| self.machine_elsewhere(one));
                            match machine {
                                Some(machine) => format!("{title}  {machine}"),
                                None => title,
                            }
                        }
                    },
                    current: tab == self.layout.current(),
                    shown: shown.contains(&tab),
                    waiting: held.iter().any(waits),
                    held: if used.contains(&tab) {
                        held
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect();
        let mut titles: HashMap<String, u32> = HashMap::new();
        for tab in &tabs {
            *titles.entry(tab.title.clone()).or_default() += 1;
        }
        for tab in &mut tabs {
            tab.number.take_if(|_| titles[&tab.title] == 1);
        }
        tabs
    }

    /// What a window shows.
    /// The machine of what a window shows, or of what starts there.
    fn machine_of<'a>(&'a self, pane: &'a Pane) -> Option<&'a str> {
        let mut starts = self.starts.iter();
        let start = starts.find(|start| Some(start.window) == pane.starting);
        let start = start.map(|start| start.machine.as_str());
        start.or_else(|| Some(pane.content.session()?.machine.as_str()))
    }

    fn head_on_machine(&self, pane: &Pane) -> Head {
        let machine = self.machine_of(pane);
        let machine = machine.and_then(|machine| self.machine_said(machine));
        Head {
            machine: machine.map(Into::into),
            ..self.head(pane)
        }
    }

    fn head(&self, pane: &Pane) -> Head {
        let named = |name: &str| Head {
            name: name.into(),
            ..Head::default()
        };
        let detail = match &pane.content {
            Content::Empty if pane.starting.is_some() => {
                return Head {
                    detail: self.tr("starting…", "開始しています…").into(),
                    ..named(
                        pane.harness
                            .as_deref()
                            .unwrap_or(self.tr("Terminal", "ターミナル")),
                    )
                };
            }
            Content::Empty | Content::Text(View::Empty | View::Session { .. }) => {
                return named(self.tr("Empty", "空"));
            }
            Content::Text(View::Help) => return named(pane.listing.title(self.japanese)),
            Content::Text(View::Page { at, .. }) => return self.page_head(pane, at),
            Content::Text(View::Diagnosis { machine }) => {
                let name = self.machine(machine).map(|machine| machine.name.clone());
                return Head {
                    detail: name.unwrap_or_default(),
                    ..named(self.tr("Diagnostics", "診断"))
                };
            }
            Content::Text(View::Overview) => {
                return Head {
                    detail: self.group_title().unwrap_or_default().into(),
                    ..named(self.tr("Overview", "一覧"))
                };
            }
            Content::Session(session) => {
                let title = self.info(session).and_then(|info| {
                    let title = info.title.clone()?;
                    (title != info.name).then_some(title)
                });
                title.unwrap_or_default()
            }
            Content::Text(View::Files { path, .. }) if path.is_empty() => {
                self.tr("files", "ファイル").into()
            }
            Content::Text(View::Files { path, .. }) => format!("{path}/"),
            Content::Text(View::File { path, .. }) => pane.name.as_ref().unwrap_or(path).clone(),
            Content::Text(View::Diff { .. }) => self.tr("changes", "変更").into(),
            Content::Text(View::Execution { .. }) => self.tr("steps", "実行内容").into(),
            Content::Text(View::Subagents { .. }) => {
                self.tr("subagents", "サブエージェント").into()
            }
            Content::Text(View::Subagent { session, id }) => self.subagent_title(session, id),
        };
        let Some(session) = pane.content.session() else {
            return named("");
        };
        let info = self.info(session);
        let agent = info.and_then(|info| info.agent.clone());
        Head {
            icon: info.map(|_| icon::agent(agent.as_deref())),
            agent,
            name: info.map_or_else(|| self.number_of(session), called),
            number: self.numbers.of(session).map(|number| number.to_string()),
            detail,
            branch: info.and_then(|info| info.branch.clone()),
            ..Head::default()
        }
    }

    fn status(&self, mode: Mode) -> StatusLine {
        let pane = self.pane();
        let sessions = self.machines.iter().flat_map(|machine| &machine.sessions);
        let waiting = sessions.filter(|info| info.status == Status::Blocked);
        let head = if self.sidebar.focused {
            Head {
                name: self.tr("Sessions", "セッション").into(),
                ..Head::default()
            }
        } else if self.is_free() {
            Head::default()
        } else {
            self.head_on_machine(pane)
        };
        let session = pane.content.session().filter(|_| !self.sidebar.focused);
        let info = session.and_then(|session| self.info(session));
        let (added, removed) = info.map_or((None, None), changes);
        StatusLine {
            agent: head.agent,
            icon: head.icon,
            machine: head.machine,
            name: head.name,
            number: head.number,
            detail: head.detail,
            branch: head.branch,
            added,
            removed,
            mode: match mode {
                // Only Vim's keyboard has modes.
                _ if !self.is_vim() => "",
                Mode::Normal => "NORMAL",
                Mode::Visual => "VISUAL",
                Mode::VisualLine => "V-LINE",
                Mode::Insert => "INSERT",
                Mode::Program => "PROGRAM",
                Mode::Prompt if self.searches() => "SEARCH",
                Mode::Prompt => "PROMPT",
                Mode::Pick if self.in_line() => "COMMAND",
                Mode::Pick => "PICK",
            }
            .into(),
            pending: self
                .sequence
                .as_ref()
                .map(|sequence| symbols(&sequence.typed, self.signs()))
                .or_else(|| self.composer_pending())
                .unwrap_or_default(),
            ruler: self.search_ruler().unwrap_or_else(|| {
                let text = pane.text.as_ref().filter(|_| self.reads_text());
                text.map(ruler).unwrap_or_default()
            }),
            waiting: waiting.count() as u32,
            waiting_key: self.keys_of("waiting.next").unwrap_or_default(),
            moment: self.moment(),
            message: match &self.message {
                Some((message, _)) => Some(message.clone()),
                None => self.wanted_said(),
            },
        }
    }

    /// A search or the sidebar's filter is typed.
    fn searches(&self) -> bool {
        matches!(
            &self.over,
            Some(Over::Prompt(prompt))
                if matches!(prompt.asks, Asks::Search { .. } | Asks::Filter { .. })
        )
    }

    /// Which match a search that is typed stands on, and how many there are.
    fn search_ruler(&self) -> Option<String> {
        let Some(Over::Prompt(prompt)) = &self.over else {
            return None;
        };
        let search = self.search.as_ref()?;
        if !matches!(prompt.asks, Asks::Search { .. }) || prompt.text.is_empty() {
            return None;
        }
        let (at, all) = if let Some(found) = self.is_in_page() {
            // A web view tells no more than that.
            if found {
                return None;
            }
            (0, 0)
        } else if self.reads_text() {
            self.pane().text.as_ref()?.match_here(search)
        } else {
            self.match_here_in_talk(search)
        };
        Some(match (all, self.japanese) {
            (0, false) => "no matches".into(),
            (0, true) => "一致なし".into(),
            (_, false) => format!("{at} of {all}"),
            (_, true) => format!("{all}件中{at}件目"),
        })
    }

    fn prompt_shown(&self) -> Option<Prompt> {
        let Some(Over::Prompt(prompt)) = &self.over else {
            return None;
        };
        Some(Prompt {
            label: match &prompt.asks {
                Asks::Search { back: true, .. } => "?",
                Asks::Search { .. } | Asks::Filter { .. } if !self.is_vim() => {
                    self.tr("Find", "検索")
                }
                Asks::Search { .. } | Asks::Filter { .. } => "/",
                Asks::Name(_) => self.tr("Name", "名前"),
                Asks::Tab => self.tr("Name of the tab", "タブの名前"),
                Asks::Comment { .. } => self.tr("Comment", "コメント"),
            }
            .into(),
            text: prompt.text.clone(),
        })
    }

    fn picker_shown(&self) -> Option<Picker> {
        let Some(Over::Picker(picker)) = &self.over else {
            return None;
        };
        let place = |session: &SessionRef| {
            self.info(session)
                .map_or_else(String::new, |info| info.name.clone())
        };
        let finds_said = self.searchers().next().is_some();
        let (title, placeholder) = match &picker.kind {
            Kind::Start(start) => match &start.choosing {
                Some(choosing) => (
                    self.part_title(start, choosing.part),
                    match choosing.part {
                        StripPart::Branch => {
                            self.tr("Named by itself when empty", "空なら自動で決まります")
                        }
                        _ => self.tr("Search", "検索"),
                    },
                ),
                None => (
                    self.tr("New session", "新しいセッション").into(),
                    self.tr("Search, or type a path", "検索、またはパスを入力"),
                ),
            },
            Kind::Sessions => (
                self.tr("Sessions", "セッション").into(),
                if finds_said {
                    self.tr(
                        "Name, agent, title or what was said",
                        "名前・エージェント・タイトル・会話の内容",
                    )
                } else {
                    self.tr("Name, agent or title", "名前・エージェント・タイトル")
                },
            ),
            Kind::Past => (
                self.tr("Earlier conversations", "以前の会話").into(),
                if finds_said {
                    self.tr(
                        "Title, folder, agent or what was said",
                        "タイトル・フォルダ・エージェント・会話の内容",
                    )
                } else {
                    self.tr("Title, folder or agent", "タイトル・フォルダ・エージェント")
                },
            ),
            Kind::Files(session) => (
                self.tr("Find a file in {}", "{}のファイルを探す")
                    .replace("{}", &place(session)),
                self.tr("File name", "ファイル名"),
            ),
            Kind::Text(session) => (
                self.tr("Find text in {}", "{}の中を検索")
                    .replace("{}", &place(session)),
                self.tr("Text in the files", "ファイルの中の文字列"),
            ),
            Kind::Pages(_) => (
                self.tr("Open a page", "ページを開く").into(),
                self.tr(
                    "Search, or type a port, an address or a path",
                    "検索、またはポート・アドレス・パスを入力",
                ),
            ),
            Kind::Machines => (
                self.tr("Add a machine", "マシンを追加").into(),
                self.tr("Search, or paste a link", "検索、またはリンクを貼り付け"),
            ),
            Kind::Import => (
                self.tr("Import from", "取り込み元").into(),
                self.tr("Name of a terminal", "ターミナルの名前"),
            ),
            Kind::Line(line) => (
                self.tr("Commands", "コマンド").into(),
                if line.all {
                    self.tr("Title of a command", "コマンドのタイトル")
                } else {
                    self.tr("Command", "コマンド名")
                },
            ),
        };
        let connect = self.connect_shown(&picker.kind);
        let mut rows: Vec<_> = picker.rows.iter().map(|row| row.shown.clone()).collect();
        if let Some(connect) = &connect
            && connect.state == ConnectState::Connecting
            && let Some(row) = rows.get_mut(picker.chosen)
        {
            row.detail = self.tr("Connecting…", "接続中…").into();
        }
        Some(Picker {
            window: self.is_split().then(|| self.layout.focus()),
            title,
            prefix: if self.in_line() { ":" } else { "" }.into(),
            query: picker.query.clone(),
            ghost: picker.ghost.clone(),
            placeholder: placeholder.into(),
            rows,
            chosen: picker.chosen as u32,
            busy: picker.busy,
            looking: self.looking(picker),
            connect,
            strip: self.strip(picker),
            tree: self.tree_strip(picker),
            footnote: self.footnote(picker),
        })
    }

    fn hints(&self) -> Vec<Hint> {
        let Some(sequence) = self.sequence.as_ref().filter(|sequence| sequence.hinted) else {
            return Vec::new();
        };
        let mut hints =
            self.keymap
                .hints(sequence.scope, &sequence.keys, self.japanese, self.signs());
        if hints.is_empty()
            && let Some((from, _)) = sequence.motion
        {
            hints = self.keymap.hints(
                sequence.scope,
                &sequence.keys[from..],
                self.japanese,
                self.signs(),
            );
        }
        hints
    }
}
