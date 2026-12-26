//! What the apps draw.

use super::read::ruler;
use super::{Asks, Content, Desk, Over, Pane};
use crate::key::symbols;
use crate::keymap::Scope;
use crate::layout::HEAD;
use crate::motion::Lines;
use crate::picker::Kind;
use crate::{
    ConnectState, Head, Held, Hint, Listed, Mode, Part, Picker, Prompt, Rect, SessionRef, Shown,
    Sidebar, Status, StatusLine, Tab, Typing, View, Window, icon,
};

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
                let is_headed = self.layout.has_heads(id);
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
                        ..self.head(pane)
                    }),
                    view: self.view(pane),
                    focused: id == focus,
                    part: self.part(pane),
                    starting: pane.starting,
                    problem: pane.problem.clone(),
                    block,
                    step,
                    opened: pane.opened.clone(),
                    whole: pane.whole.clone(),
                    unfolded: pane.unfolded.clone(),
                    frozen: pane.frozen,
                    lines: text.map_or(0, |text| text.count()),
                    top: text.map_or(0, |text| text.top()),
                    cursor: text.and_then(|text| text.cursor()),
                    composer: self.composer(pane),
                    question: self.card(pane),
                    activity: self.activity(pane),
                    live: self.live(pane),
                    popup: self.popup(pane),
                }
            })
            .collect();
        let mode = self.mode();
        Shown {
            mode,
            tabs: self.tabs(),
            windows,
            dividers,
            sidebar: Sidebar {
                visible: self.sidebar.visible,
                focused: self.sidebar.focused,
                cursor: self.session_here(),
                filter: self.sidebar.filter.clone(),
                add_phone: self.wants_phone(),
                listed: self
                    .listed()
                    .into_iter()
                    .map(|session| {
                        let (added, removed) = self.changes(&session);
                        let agent = self.info(&session).and_then(|info| info.agent.as_deref());
                        Listed {
                            mark: self.mark(&session),
                            icon: icon::agent(agent),
                            note: self.note(&session),
                            added,
                            removed,
                            session,
                        }
                    })
                    .collect(),
            },
            status: self.status(mode),
            prompt: self.prompt_shown(),
            picker: self.picker_shown(),
            sheet: self.sheet_shown(),
            request: self.joining_shown(),
            hints: self.hints(),
        }
    }

    /// Lines added and removed in the session's working tree.
    fn changes(&self, session: &SessionRef) -> (Option<u32>, Option<u32>) {
        let changes = self.info(session).and_then(|info| info.changes);
        let some = |count: u32| (count > 0).then_some(count);
        changes.map_or((None, None), |changes| {
            (some(changes.added), some(changes.removed))
        })
    }

    /// The number of a session that others look like.
    pub(super) fn mark(&self, session: &SessionRef) -> Option<String> {
        let info = self.info(session)?;
        let machine = self.machine(&session.machine)?;
        let alike = machine
            .sessions
            .iter()
            .filter(|other| other.name == info.name && other.agent == info.agent);
        (alike.count() > 1).then(|| info.id.clone())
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

    fn part(&self, pane: &Pane) -> Part {
        if self.is_chat(pane) || pane.draft.is_some() {
            return if self.popup(pane).is_some() {
                Part::Terminal
            } else if pane.reading || !self.has_composer(pane) {
                Part::Reading
            } else {
                Part::Composer
            };
        }
        if matches!(pane.content, Content::Session(_)) && !pane.frozen {
            Part::Terminal
        } else {
            Part::Reading
        }
    }

    fn mode(&self) -> Mode {
        match &self.over {
            Some(Over::Prompt(_)) => return Mode::Prompt,
            Some(Over::Picker(_)) => return Mode::Pick,
            // No field has the keyboard.
            Some(Over::Invite(_)) => return Mode::Normal,
            None => {}
        }
        match self.typing_shown() {
            Some(Typing::Shell | Typing::Plain | Typing::Insert) => Mode::Insert,
            Some(Typing::Program) => Mode::Program,
            Some(Typing::Normal) => Mode::Normal,
            None if self.in_composer() => self.composer_mode(),
            None => {
                let selection = if self.reads_text() {
                    self.pane().text.as_ref().and_then(|text| text.selection())
                } else {
                    None
                };
                match selection {
                    Some(selection) if selection.lines => Mode::VisualLine,
                    Some(_) => Mode::Visual,
                    None => Mode::Normal,
                }
            }
        }
    }

    fn tabs(&self) -> Vec<Tab> {
        (0..self.layout.tab_count())
            .map(|tab| {
                let windows = self.layout.windows_of(tab);
                let held: Vec<Held> = windows
                    .into_iter()
                    .filter_map(|window| {
                        let pane = &self.panes[&window];
                        let session = match &pane.content {
                            Content::Session(session) => session,
                            _ => pane.under.as_ref()?,
                        };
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
                Tab {
                    icon: self.head(focused).icon,
                    title: self.tab_title(&self.panes[&self.layout.focus_of(tab)]),
                    current: tab == self.layout.current(),
                    waiting: held.iter().any(waits),
                    held,
                }
            })
            .collect()
    }

    fn tab_title(&self, pane: &Pane) -> String {
        let head = self.head(pane);
        match &pane.content {
            Content::Text(View::File { .. }) => head.detail,
            Content::Text(View::Files { .. }) => head.detail,
            Content::Text(_) if !head.detail.is_empty() => {
                format!("{}  {}", head.detail, head.name)
            }
            _ => head.name,
        }
    }

    /// What a window shows.
    fn head(&self, pane: &Pane) -> Head {
        let named = |name: &str| Head {
            name: name.into(),
            ..Head::default()
        };
        let detail = match &pane.content {
            Content::Empty if pane.starting => {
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
            Content::Text(View::Help) => return named(self.tr("Keys", "キーの一覧")),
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
            Content::Text(View::File { path, .. }) => path.clone(),
            Content::Text(View::Diff { .. }) => self.tr("changes", "変更").into(),
            Content::Text(View::Execution { .. }) => self.tr("steps", "実行内容").into(),
        };
        let Some(session) = pane.content.session() else {
            return named("");
        };
        let info = self.info(session);
        let machine = self.machine(&session.machine);
        let machine = machine.filter(|_| self.machines.len() > 1);
        let detail = match machine {
            Some(machine) if detail.is_empty() => machine.name.clone(),
            Some(machine) => format!("{detail}  {}", machine.name),
            None => detail,
        };
        let agent = info.and_then(|info| info.agent.clone());
        Head {
            icon: info.map(|_| icon::agent(agent.as_deref())),
            agent,
            name: info.map_or_else(|| session.session.clone(), |info| info.name.clone()),
            detail,
            branch: info.and_then(|info| info.branch.clone()),
            ..Head::default()
        }
    }

    fn status(&self, mode: Mode) -> StatusLine {
        let pane = self.pane();
        let waiting = self
            .sessions()
            .filter(|(_, info)| info.status == Status::Blocked)
            .count();
        let head = if self.sidebar.focused {
            Head {
                name: self.tr("Sessions", "セッション").into(),
                ..Head::default()
            }
        } else if pane.content == Content::Empty && !pane.starting {
            Head::default()
        } else {
            self.head(pane)
        };
        let session = pane.content.session().filter(|_| !self.sidebar.focused);
        let (added, removed) = session.map_or((None, None), |session| self.changes(session));
        StatusLine {
            agent: head.agent,
            icon: head.icon,
            name: head.name,
            detail: head.detail,
            branch: head.branch,
            added,
            removed,
            mode: match mode {
                Mode::Normal => "NORMAL",
                Mode::Visual => "VISUAL",
                Mode::VisualLine => "V-LINE",
                Mode::Insert => "INSERT",
                Mode::Program => "PROGRAM",
                Mode::Prompt if self.searches() => "SEARCH",
                Mode::Prompt => "PROMPT",
                Mode::Pick => "PICK",
            }
            .into(),
            pending: self
                .sequence
                .as_ref()
                .map(|sequence| symbols(&sequence.typed, self.mac))
                .or_else(|| self.composer_pending())
                .unwrap_or_default(),
            ruler: self.search_ruler().unwrap_or_else(|| {
                let text = pane.text.as_ref().filter(|_| self.reads_text());
                text.map(ruler).unwrap_or_default()
            }),
            waiting: waiting as u32,
            message: self.message.as_ref().map(|(message, _)| message.clone()),
        }
    }

    /// A search or the sidebar's filter is typed.
    fn searches(&self) -> bool {
        matches!(
            &self.over,
            Some(Over::Prompt(prompt)) if !matches!(prompt.asks, Asks::Name(_))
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
        let (at, all) = if self.reads_text() {
            self.pane().text.as_ref()?.match_here(search)
        } else {
            self.match_here_in_talk(search)
        };
        Some(match (all, self.japanese) {
            (0, false) => "no match".into(),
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
                Asks::Search { .. } | Asks::Filter { .. } => "/",
                Asks::Name(_) => self.tr("Name", "名前"),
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
        let (title, placeholder) = match &picker.kind {
            Kind::Start(start) => {
                let machine = self.machine(&start.machine);
                let machine = machine.map_or("", |machine| &machine.name);
                (
                    self.tr("New session on {}", "{}で新しいセッション")
                        .replace("{}", machine),
                    self.tr("Folder or path", "フォルダの名前かパス"),
                )
            }
            Kind::Sessions => (
                self.tr("Sessions", "セッション").into(),
                self.tr("Name, agent or title", "名前・エージェント・タイトル"),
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
            Kind::Machines => (
                self.tr("Add a machine", "マシンを追加").into(),
                self.tr("Search, or paste a link", "検索、またはリンクを貼り付け"),
            ),
            Kind::Commands => (
                self.tr("Commands", "コマンド").into(),
                self.tr("Command", "コマンド名"),
            ),
        };
        let lead = match &picker.kind {
            Kind::Start(start) => start
                .harness
                .as_ref()
                .map_or_else(String::new, |harness| harness.title.clone()),
            _ => String::new(),
        };
        let lead_icon = match &picker.kind {
            Kind::Start(start) => start.harness.as_ref(),
            _ => None,
        };
        let lead_icon = lead_icon.map(|harness| icon::agent(Some(&harness.name)));
        let connect = self.connect_shown(&picker.kind);
        let mut rows: Vec<_> = picker.rows.iter().map(|row| row.shown.clone()).collect();
        if let Some(connect) = &connect
            && connect.state == ConnectState::Connecting
            && let Some(row) = rows.get_mut(picker.chosen)
        {
            row.detail = self.tr("Connecting…", "接続中…").into();
        }
        Some(Picker {
            title,
            lead,
            lead_icon,
            query: picker.query.clone(),
            ghost: picker.ghost.clone(),
            placeholder: placeholder.into(),
            rows,
            chosen: picker.chosen as u32,
            busy: picker.busy,
            looking: self.looking(picker),
            connect,
        })
    }

    fn hints(&self) -> Vec<Hint> {
        let Some(sequence) = self.sequence.as_ref().filter(|sequence| sequence.hinted) else {
            return Vec::new();
        };
        let mut hints = self
            .keymap
            .hints(sequence.scope, &sequence.keys, self.japanese, self.mac);
        if hints.is_empty()
            && let Some((from, _)) = sequence.motion
        {
            hints = self.keymap.hints(
                Scope::Reading,
                &sequence.keys[from..],
                self.japanese,
                self.mac,
            );
        }
        hints
    }
}
