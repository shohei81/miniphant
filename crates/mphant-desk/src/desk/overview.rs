//! The overview: every session of every machine in a text, in groups by what
//! it does. It changes by itself while it is on show, and costs nothing while
//! it is not.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::read::painted;
use super::run::Where;
use super::{Asks, Content, Desk, Land, Over, Pane, runs};
use crate::clock::Instant;
use crate::{
    Effect, LineKind, Machine, Paint, SessionInfo, SessionRef, Status, Target, Text, TextLine,
    View, WindowId,
};

/// What happens in between is written at once: many agents at work would
/// change it all the time.
const REST: Duration = Duration::from_millis(500);
/// How often it is written when nothing happens, for the ages in it.
const AGES: Duration = Duration::from_secs(30);

/// What the apps draw before a line that has an icon takes more cells than
/// they keep free at the sides.
pub(super) const ICON: usize = 2;
/// The cells between two columns.
pub(super) const GAP: usize = 2;
/// Columns make room until what a session does has so many cells.
const NOTE: usize = 24;

/// What the session does, by which they are told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Waiting,
    Working,
    /// It works, or others do for it.
    Leading,
    Done,
    Resting,
}

/// In the order they stand in; their numbers are their keys.
const GROUPS: [Group; 5] = [
    Group::Waiting,
    Group::Working,
    Group::Leading,
    Group::Done,
    Group::Resting,
];

impl Group {
    fn of(info: &SessionInfo) -> Self {
        match info.status {
            Status::Blocked => Self::Waiting,
            _ if info.subagents > 0 => Self::Leading,
            Status::Working => Self::Working,
            Status::Done => Self::Done,
            Status::Idle | Status::Unknown => Self::Resting,
        }
    }

    /// The one whose key this is.
    pub fn keyed(key: char) -> Option<Self> {
        let number = key.to_digit(10)?.checked_sub(1)?;
        GROUPS.get(number as usize).copied()
    }

    fn title(self) -> (&'static str, &'static str) {
        match self {
            Self::Waiting => ("Waiting for you", "あなたを待っています"),
            Self::Working => ("Working", "作業中"),
            Self::Leading => ("With subagents at work", "サブエージェントが作業中"),
            Self::Done => ("Finished", "完了"),
            Self::Resting => ("At rest", "休止中"),
        }
    }
}

/// What a session is told by before what it does.
struct Column {
    paint: Option<Paint>,
    /// It takes no more cells than this.
    most: usize,
    /// Its texts end below each other.
    right: bool,
    /// Where there is no room for all, those with the highest go first; the
    /// one with none stays.
    rank: u8,
}

const fn column(paint: Option<Paint>, most: usize, right: bool, rank: u8) -> Column {
    Column {
        paint,
        most,
        right,
        rank,
    }
}

/// In the order they stand in, as [`Desk::words`] tells them.
const COLUMNS: [Column; 10] = [
    // Name and number.
    column(None, 28, false, 0),
    column(Some(Paint::Command), 6, true, 1),
    // The agent has its mark as well.
    column(Some(Paint::Command), 12, false, 6),
    column(Some(Paint::Command), 16, false, 2),
    column(Some(Paint::Command), 24, false, 5),
    // Lines added and removed.
    column(Some(Paint::Added), 8, true, 4),
    column(Some(Paint::Removed), 8, true, 4),
    // How full its context is.
    column(Some(Paint::Command), 5, true, 4),
    // Its subagents at work.
    column(None, 18, true, 3),
    // Since when.
    column(Some(Paint::Command), 4, true, 3),
];

struct Row {
    session: SessionRef,
    words: [String; COLUMNS.len()],
    /// What it does now or, quieter, what it is about.
    note: String,
    is_now: bool,
}

/// The lines under one heading.
struct Part {
    key: String,
    title: String,
    rows: Vec<Row>,
}

impl Desk {
    /// Goes to the overview that is open, in whichever tab, or opens it here
    /// with the cursor on the session the user comes from.
    pub(super) fn show_overview(&mut self, out: &mut Vec<Effect>) {
        let open = self
            .windows_from_here()
            .find(|window| is_overview(&self.panes[window]));
        if let Some(open) = open {
            return self.jump_to(open);
        }
        let from = self.session_here();
        self.group = None;
        let land = from.map(|session| Land::On(Target::Session { session }));
        self.open_view(View::Overview, land, Where::Here, out);
    }

    /// The window with the keyboard shows the overview.
    pub(super) fn in_overview(&self) -> bool {
        !self.sidebar.focused && is_overview(self.pane())
    }

    /// Lists only this group, or all again when it was the only one.
    pub(super) fn show_group(&mut self, group: Option<Group>) {
        self.group = group.filter(|group| self.group != Some(*group));
        // Another list starts at its top, but for the session the user is on.
        for pane in self.panes.values_mut().filter(|pane| is_overview(pane)) {
            let text = pane.text.take();
            let target = text.and_then(|text| text.line()?.target.clone());
            pane.land = target.map(Land::On);
        }
    }

    /// `1` to `5` for one alone, `next` for the next.
    pub(super) fn show_group_named(&mut self, name: &str) {
        if !self.in_overview() {
            return;
        }
        match name.chars().next().and_then(Group::keyed) {
            Some(group) => self.show_group(Some(group)),
            None => self.next_group(),
        }
    }

    /// The next group that has sessions, and after the last one all of them.
    pub(super) fn next_group(&mut self) {
        let after = GROUPS.iter().position(|group| self.group == Some(*group));
        let next = GROUPS[after.map_or(0, |at| at + 1)..].iter().find(|group| {
            let mut sessions = self.sessions();
            sessions.any(|(machine, info)| machine.connected && Group::of(info) == **group)
        });
        self.show_group(next.copied());
    }

    /// What a window that shows it is called beside `Overview`.
    pub(super) fn group_title(&self) -> Option<&'static str> {
        let (english, japanese) = self.group?.title();
        Some(if self.japanese { japanese } else { english })
    }

    // ── When it is written ─────────────────────────────────────────────

    /// The windows on show whose overview may change now.
    fn overviews(&self) -> Vec<WindowId> {
        if !self.panes.values().any(is_overview) {
            return Vec::new();
        }
        let (windows, _) = self.layout.shown();
        let windows = windows.into_iter().map(|(window, _)| window);
        windows
            .filter(|window| is_overview(&self.panes[window]) && self.may_rewrite(*window))
            .collect()
    }

    /// Nothing is selected in the window's text, and no search in it typed.
    pub(super) fn may_rewrite(&self, window: WindowId) -> bool {
        let searches = matches!(
            &self.over,
            Some(Over::Prompt(prompt)) if matches!(prompt.asks, Asks::Search { .. })
        );
        let text = self.panes[&window].text.as_ref();
        !(searches && window == self.layout.focus())
            && text.is_none_or(|text| text.selection().is_none())
    }

    fn written_until(&self, pane: &Pane) -> Option<Instant> {
        let written = pane.written?;
        let is_stale = self.changed.is_some_and(|changed| changed > written);
        Some(written + if is_stale { REST } else { AGES })
    }

    /// When one of them is to be written again.
    pub(super) fn overview_until(&self) -> Option<Instant> {
        let windows = self.overviews().into_iter();
        let until = windows.filter_map(|window| self.written_until(&self.panes[&window]));
        until.min()
    }

    /// The next call that ends writes it, however short the time since.
    pub(super) fn renew_overview(&mut self) {
        for pane in self.panes.values_mut().filter(|pane| is_overview(pane)) {
            pane.written = None;
        }
    }

    /// Writes it into the windows on show where it is time, or where they have
    /// got another width.
    pub(super) fn fit_overview(&mut self) {
        let now = Instant::now();
        for window in self.overviews() {
            let cells = self.cells(window);
            let pane = &self.panes[&window];
            let is_due = self.written_until(pane).is_none_or(|until| until <= now);
            if pane.text.is_some() && pane.cells == Some(cells) && !is_due {
                continue;
            }
            let text = self.overview(cells.saturating_sub(ICON));
            let Some(pane) = self.panes.get_mut(&window) else {
                continue;
            };
            pane.cells = Some(cells);
            pane.written = Some(now);
            let opens = |line: &TextLine| line.target.is_some();
            match &mut pane.text {
                Some(reader) if reader.find_line(opens).is_some() => reader.rewrite(text.lines),
                // Its first session gets the cursor.
                old => {
                    *old = None;
                    self.text_came(window, text);
                }
            }
        }
    }

    // ── What is in it ──────────────────────────────────────────────────

    fn overview(&self, cells: usize) -> Text {
        let mut parts = self.listing();
        let widths = widths(&parts, cells);
        let taken: usize = widths.iter().flatten().map(|width| width + GAP).sum();
        let room = cells.saturating_sub(taken);
        let mut lines = Vec::new();
        for part in &mut parts {
            if !lines.is_empty() {
                lines.push(TextLine::default());
            }
            let count = part.rows.len().to_string();
            let key = match &*part.key {
                "" => 0,
                key => key.width() + GAP,
            };
            let title = cut(&part.title, cells.saturating_sub(key + GAP + count.len()));
            let heading = [
                (&*part.key, key, Some(Paint::Key)),
                (&*title, title.width() + GAP, Some(Paint::Heading)),
                (&*count, 0, Some(Paint::Command)),
            ];
            lines.push(TextLine {
                kind: LineKind::Heading,
                ..painted(&heading)
            });
            lines.extend(part.rows.drain(..).map(|row| line(row, &widths, room)));
        }
        if lines.is_empty() {
            let text = self.tr("Start a session", "セッションを始める");
            lines.push(TextLine {
                text: text.into(),
                detail: self.keys_of("agent.new").unwrap_or_default(),
                target: Some(Target::Run {
                    line: "agent.new".into(),
                }),
                ..TextLine::default()
            });
        }
        let first = lines.iter().position(|line| line.target.is_some());
        Text {
            line: first.unwrap_or(0) as u32,
            lines,
        }
    }

    /// The groups that have sessions or, of only one, that one; then the
    /// machines that are away, of whose sessions it is not known what they do.
    fn listing(&self) -> Vec<Part> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let heard: Vec<_> = self.heard().collect();
        let row = |(machine, info): (&Machine, &SessionInfo)| {
            let session = SessionRef::of(machine, info);
            let is_heard = heard.contains(&&session);
            let does = self.note(&session, info, is_heard);
            let does = does.filter(|_| machine.connected);
            let about = || info.title.clone().filter(|title| *title != info.name);
            Row {
                words: self.words(machine, info, now),
                is_now: does.is_some(),
                note: does.or_else(about).unwrap_or_default(),
                session,
            }
        };
        let all: Vec<_> = self.sessions().collect();
        let mut parts = Vec::new();
        for (group, number) in GROUPS.into_iter().zip(1..) {
            if self.group.is_some_and(|only| only != group) {
                continue;
            }
            let rows = all.iter().copied();
            let rows = rows.filter(|(machine, info)| machine.connected && Group::of(info) == group);
            let rows: Vec<Row> = rows.map(row).collect();
            if !rows.is_empty() || self.group.is_some() {
                let (english, japanese) = group.title();
                parts.push(Part {
                    key: self.keys_of(&format!("group.{number}")).unwrap_or_default(),
                    title: self.tr(english, japanese).into(),
                    rows,
                });
            }
        }
        let away = self.machines.iter().filter(|machine| !machine.connected);
        for machine in away.filter(|_| self.group.is_none()) {
            let rows = all.iter().copied();
            let is_there = |(other, _): &(&Machine, &SessionInfo)| other.id == machine.id;
            let title = self.tr("Reconnecting to {}", "{}に再接続中");
            let title = title.replace("{}", &machine.name);
            parts.push(Part {
                key: String::new(),
                title: machine.needs.clone().unwrap_or(title),
                rows: rows.filter(is_there).map(row).collect(),
            });
        }
        parts
    }

    /// What stands in [`COLUMNS`] of a session.
    fn words(&self, machine: &Machine, info: &SessionInfo, now: u64) -> [String; COLUMNS.len()] {
        let several = self.machines.len() > 1;
        let count = |sign: char, count: u32| match count {
            0 => String::new(),
            count => format!("{sign}{count}"),
        };
        let changes = info.changes.unwrap_or_default();
        let subagents = match (info.subagents, self.japanese) {
            (0, _) => String::new(),
            (count, true) => format!("サブエージェント{count}"),
            (1, false) => "1 subagent".into(),
            (count, false) => format!("{count} subagents"),
        };
        let since = info.active_at.map(|at| self.age(now.saturating_sub(at)));
        [
            info.name.clone(),
            self.number_of(&SessionRef::of(machine, info)),
            runs(info).into(),
            if several {
                machine.name.clone()
            } else {
                String::new()
            },
            info.branch.clone().unwrap_or_default(),
            count('+', changes.added),
            count('−', changes.removed),
            info.context
                .as_ref()
                .map_or_else(String::new, |context| context.figure()),
            subagents,
            since.unwrap_or_default(),
        ]
    }

    /// As the sidebar tells it.
    fn age(&self, seconds: u64) -> String {
        let minutes = seconds / 60;
        match minutes {
            0 => self.tr("now", "今").into(),
            1..60 => format!("{minutes}m"),
            _ if minutes < 24 * 60 => format!("{}h", minutes / 60),
            _ if minutes < 7 * 24 * 60 => format!("{}d", minutes / (24 * 60)),
            _ => format!("{}w", minutes / (7 * 24 * 60)),
        }
    }
}

fn is_overview(pane: &Pane) -> bool {
    pane.content == Content::Text(View::Overview)
}

/// How many cells each column gets, the same in all groups; none for one that
/// nobody has something in, or that there is no room for.
fn widths(parts: &[Part], cells: usize) -> [Option<usize>; COLUMNS.len()] {
    let mut widths = [None; COLUMNS.len()];
    for (at, column) in COLUMNS.iter().enumerate() {
        let rows = parts.iter().flat_map(|part| &part.rows);
        let widest = rows.map(|row| row.words[at].width()).max().unwrap_or(0);
        widths[at] = (widest > 0).then_some(widest.min(column.most));
    }
    for rank in (1..COLUMNS.len() as u8).rev() {
        let taken: usize = widths.iter().flatten().map(|width| width + GAP).sum();
        if taken + NOTE <= cells {
            break;
        }
        for (width, column) in widths.iter_mut().zip(&COLUMNS) {
            width.take_if(|_| column.rank == rank);
        }
    }
    let room = cells.saturating_sub(NOTE + GAP).max(NOTE / 2).min(cells);
    widths[0] = widths[0].map(|name| name.min(room));
    widths
}

fn line(row: Row, widths: &[Option<usize>; COLUMNS.len()], room: usize) -> TextLine {
    let mut columns = Vec::with_capacity(COLUMNS.len() + 1);
    for ((word, width), column) in row.words.iter().zip(widths).zip(&COLUMNS) {
        if let Some(width) = *width {
            let mut word = cut(word, width);
            if column.right {
                word.insert_str(0, &" ".repeat(width - word.width()));
            }
            let paint = column.paint.filter(|_| !word.trim().is_empty());
            columns.push((word, width + GAP, paint));
        }
    }
    let quiet = (!row.is_now).then_some(Paint::Command);
    columns.push((cut(&row.note, room), 0, quiet));
    let columns: Vec<_> = columns
        .iter()
        .map(|(word, cells, paint)| (&**word, *cells, *paint))
        .collect();
    let mut line = painted(&columns);
    line.text.truncate(line.text.trim_end().len());
    TextLine {
        target: Some(Target::Session {
            session: row.session,
        }),
        ..line
    }
}

/// A text in at most so many cells, with `…` where it goes on.
pub(super) fn cut(text: &str, cells: usize) -> String {
    let text = text.replace(char::is_control, " ");
    if text.width() <= cells {
        return text;
    }
    let mut left = cells.saturating_sub(1);
    let fits = text.graphemes(true).take_while(|character| {
        let fits = character.width() <= left;
        left = left.saturating_sub(character.width());
        fits
    });
    let end = fits.map(str::len).sum();
    let dots = if cells > 0 { "…" } else { "" };
    format!("{}{dots}", &text[..end])
}
