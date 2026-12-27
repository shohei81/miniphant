//! The agents that a session's agent started: their list as a tree, and the way
//! to the conversation of each.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use unicode_width::UnicodeWidthStr;

use super::overview::{GAP, ICON, cut};
use super::read::painted;
use super::run::Where;
use super::{Content, Desk, Land, Pane};
use crate::steps::duration;
use crate::{
    Effect, LineKind, Paint, Response, SessionRef, Status, Step, Subagent, SubagentStatus, Target,
    Text, TextLine, View, WindowId,
};

/// How often the list is asked for while it is on show and somebody works.
const EVERY: Duration = Duration::from_secs(2);
/// The protocol since which a hub tells of them.
const PROTOCOL: u32 = 21;
/// How wide what kind of agent it is may be.
const ROLE: usize = 16;
/// What one does has at least so many cells, or none.
const DOES: usize = 20;
/// What one is to do keeps so many, whatever has to go for it.
const NAME: usize = 18;

/// The subagents of a session, as far as its hub was asked for them.
#[derive(Debug, Default)]
pub(super) struct Crew {
    all: Option<Vec<Subagent>>,
    /// When it was asked last, and how many were at work then.
    asked: Option<(Instant, u32)>,
    /// The answer is on its way.
    awaits: bool,
}

impl Crew {
    /// Its machine has just connected, and is to be asked again.
    pub fn connected(&mut self) {
        self.awaits = false;
        self.asked = None;
    }
}

impl SubagentStatus {
    fn title(self, japanese: bool) -> &'static str {
        let (english, title) = match self {
            Self::Working => ("working", "作業中"),
            Self::Done => ("done", "完了"),
            Self::Failed => ("failed", "失敗"),
            Self::Unknown => ("ended", "終了"),
        };
        if japanese { title } else { english }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Working => "activity",
            Self::Done => "check",
            Self::Failed => "circle-x",
            Self::Unknown => "circle-minus",
        }
    }
}

impl Desk {
    // ── When they are asked for ────────────────────────────────────────

    /// Answers [`Effect::AskSubagents`], with none when they could not be
    /// read.
    pub fn set_subagents(
        &mut self,
        session: &SessionRef,
        subagents: Option<Vec<Subagent>>,
    ) -> Response {
        let crew = self.crews.entry(session.clone()).or_default();
        crew.awaits = false;
        if subagents.is_some() && subagents != crew.all {
            crew.all = subagents;
        }
        for pane in self.panes.values_mut() {
            if lists(pane) == Some(session) {
                pane.cells = None;
            }
        }
        self.respond(true, Vec::new())
    }

    /// The sessions whose list, or the conversation of one in it, is on show.
    fn crews_on_show(&self) -> Vec<&SessionRef> {
        let (windows, _) = self.layout.shown();
        let shown = windows.iter().filter_map(|(id, _)| {
            let content = &self.panes[id].content;
            match content {
                Content::Text(View::Subagents { session } | View::Subagent { session, .. }) => {
                    Some(session)
                }
                _ => None,
            }
        });
        let mut shown: Vec<&SessionRef> = shown.collect();
        shown.sort_unstable_by_key(|session| (&session.machine, &session.session));
        shown.dedup();
        shown.retain(|session| self.is_reached(session) && self.tells_subagents(session));
        shown
    }

    fn tells_subagents(&self, session: &SessionRef) -> bool {
        let machine = self.machine(&session.machine);
        machine.is_some_and(|machine| machine.protocol >= PROTOCOL)
    }

    /// Until when the list of a session is good; none for as long as nothing
    /// is said to change.
    fn crew_until(&self, session: &SessionRef) -> Option<Instant> {
        let works = self.info(session)?.subagents;
        let now = Some(Instant::now());
        let Some(crew) = self.crews.get(session) else {
            return now;
        };
        match crew.asked {
            _ if crew.awaits => None,
            Some((asked, count)) if count == works => (works > 0).then(|| asked + EVERY),
            _ => now,
        }
    }

    pub(super) fn crews_until(&self) -> Option<Instant> {
        let crews = self.crews_on_show().into_iter();
        crews.filter_map(|session| self.crew_until(session)).min()
    }

    pub(super) fn ask_subagents(&mut self, out: &mut Vec<Effect>) {
        let now = Instant::now();
        let shown = self.crews_on_show().into_iter();
        let is_due = |session: &&SessionRef| {
            let until = self.crew_until(session);
            until.is_some_and(|until| until <= Instant::now())
        };
        let due: Vec<SessionRef> = shown.filter(is_due).cloned().collect();
        for session in due {
            let works = self.info(&session).map_or(0, |info| info.subagents);
            let crew = self.crews.entry(session.clone()).or_default();
            crew.awaits = true;
            crew.asked = Some((now, works));
            out.push(Effect::AskSubagents(session));
        }
    }

    pub(super) fn reload_subagents(&mut self, session: &SessionRef) {
        if let Some(crew) = self.crews.get_mut(session) {
            crew.asked = None;
        }
    }

    // ── What is known of them ──────────────────────────────────────────

    fn subagent(&self, session: &SessionRef, id: &str) -> Option<&Subagent> {
        let all = self.crews.get(session)?.all.as_ref()?;
        all.iter().find(|one| one.id == id)
    }

    /// What a subagent is called: what it is to do, else what kind it is.
    pub(super) fn subagent_title(&self, session: &SessionRef, id: &str) -> String {
        self.subagent(session, id)
            .map_or_else(|| self.any_subagent(), |one| self.title_of(one))
    }

    fn any_subagent(&self) -> String {
        self.tr("Subagent", "サブエージェント").into()
    }

    fn title_of(&self, one: &Subagent) -> String {
        let named = [Some(&one.title), one.role.as_ref()];
        let mut named = named.into_iter().flatten().filter(|name| !name.is_empty());
        named.next().cloned().unwrap_or_else(|| self.any_subagent())
    }

    pub(super) fn subagent_icon(&self, session: &SessionRef, id: &str) -> Option<String> {
        Some(self.subagent(session, id)?.status.icon().into())
    }

    /// Whether the agent of a conversation is at work itself, so that its last
    /// turn is not over: a session's, or a subagent's
    /// ([`SessionRef::subagent`]).
    pub fn works(&self, conversation: &SessionRef) -> bool {
        if let Some((main, id)) = conversation.session.split_once('/') {
            let main = SessionRef {
                session: main.into(),
                ..conversation.clone()
            };
            return self
                .subagent(&main, id)
                .is_some_and(|one| one.status == SubagentStatus::Working);
        }
        self.info(conversation)
            .is_some_and(|info| info.status == Status::Working)
            && !self.rests_among_subagents(conversation)
    }

    /// The session counts as working only for its subagents: its own agent has
    /// ended its turn, and there is nothing to stop.
    pub(super) fn rests_among_subagents(&self, session: &SessionRef) -> bool {
        let has_some = self.info(session).is_some_and(|info| info.subagents > 0);
        let agent = || self.terminals.get(session)?.info.agent.as_ref();
        has_some && self.is_heard(session) && agent().is_some_and(|agent| agent.activity.is_none())
    }

    /// `3 subagents at work`, for the foot of a session's conversation.
    pub(super) fn crew_at_work(&self, pane: &Pane) -> Option<String> {
        let session = pane.content.session().filter(|_| self.is_chat(pane))?;
        let count = self.info(session)?.subagents;
        Some(match (count, self.japanese) {
            (0, _) => return None,
            (1, false) => "1 subagent at work".into(),
            (_, false) => format!("{count} subagents at work"),
            (_, true) => format!("サブエージェント {count} 件が作業中"),
        })
    }

    // ── The way to them ────────────────────────────────────────────────

    pub(super) fn show_subagents(&mut self, out: &mut Vec<Effect>) {
        let Some(session) = self.some_session() else {
            return;
        };
        if self.may_ask(&session) && lists(self.pane()) != Some(&session) {
            self.open_view(View::Subagents { session }, None, Where::Here, out);
        }
    }

    /// Says so when the session's hub does not know of any.
    fn may_ask(&mut self, session: &SessionRef) -> bool {
        let tells = self.tells_subagents(session);
        if !tells && self.is_reached(session) {
            let name = self.machine(&session.machine).map(|m| m.name.clone());
            let text = self.tr(
                "Miniphant on {} is too old to tell of subagents",
                "{}のMiniphantは古いため、サブエージェントを表示できません",
            );
            let text = text.replace("{}", &name.unwrap_or_default());
            self.say(&text, true);
        } else if !tells {
            self.machine_problem(session);
        }
        tells
    }

    /// Opens the conversation of a subagent of the session here. In the same
    /// window `q` leads back to where the user comes from.
    pub(super) fn open_subagent(&mut self, id: String, place: Where, out: &mut Vec<Effect>) {
        let Some(session) = self.pane().content.session().cloned() else {
            return;
        };
        if self.subagent(&session, &id).is_some_and(|one| !one.chat) {
            let text = self.tr(
                "This agent writes down no conversation",
                "このエージェントは会話を残しません",
            );
            return self.say(text, false);
        }
        let mut back = Vec::new();
        if place == Where::Here
            && let Content::Text(view) = &self.pane().content
        {
            let view = view.clone();
            back = std::mem::take(&mut self.pane_mut().back);
            let land = Land::On(Target::Subagent { id: id.clone() });
            back.push((view, Some(land)));
        }
        self.open_view(View::Subagent { session, id }, None, place, out);
        self.pane_mut().back = back;
    }

    /// To these subagents, which a step started: the one, or the list with the first of
    /// them under the cursor. False when there are none.
    pub(super) fn follow_step(
        &mut self,
        subagents: &[String],
        place: Where,
        out: &mut Vec<Effect>,
    ) -> bool {
        match subagents {
            [] => return false,
            [one] => self.open_subagent(one.clone(), place, out),
            [first, ..] => {
                if let Some(session) = self.pane().content.session().cloned() {
                    let land = Land::On(Target::Subagent { id: first.clone() });
                    self.open_view(View::Subagents { session }, Some(land), place, out);
                }
            }
        }
        true
    }

    // ── The list ───────────────────────────────────────────────────────

    /// Writes the list into the windows on show, where it is another by now or
    /// they have got another width.
    pub(super) fn fit_subagents(&mut self) {
        let (windows, _) = self.layout.shown();
        for (window, _) in windows {
            self.fit_subagents_in(window);
        }
    }

    fn fit_subagents_in(&mut self, window: WindowId) {
        let pane = &self.panes[&window];
        let Some(session) = lists(pane) else { return };
        let cells = self.cells(window);
        if pane.cells == Some(cells) || !self.may_rewrite(window) {
            return;
        }
        let Some(crew) = self.crews.get(session) else {
            return;
        };
        let text = match &crew.all {
            Some(all) if !all.is_empty() => self.crew_text(all, cells.saturating_sub(ICON)),
            _ if crew.awaits => return,
            Some(_) => self.quiet(
                "This session has started no subagents",
                "このセッションはサブエージェントを起動していません",
            ),
            None => self.quiet(
                "The subagents could not be read",
                "サブエージェントを読み込めませんでした",
            ),
        };
        let Some(pane) = self.panes.get_mut(&window) else {
            return;
        };
        pane.cells = Some(cells);
        let opens = |line: &TextLine| line.target.is_some();
        match &mut pane.text {
            Some(reader) if reader.find_line(opens).is_some() => reader.rewrite(text.lines),
            old => {
                *old = None;
                self.set_text(window, text);
            }
        }
    }

    fn quiet(&self, english: &str, japanese: &str) -> Text {
        let line = TextLine {
            text: self.tr(english, japanese).into(),
            kind: LineKind::Quiet,
            ..TextLine::default()
        };
        Text {
            lines: vec![line],
            line: 0,
        }
    }

    /// A line for each: what it is to do, further in below the one that started
    /// it, how it stands with it, what kind it is, what it does and how long.
    fn crew_text(&self, all: &[Subagent], cells: usize) -> Text {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let took = |one: &Subagent| {
            let until = match one.status {
                SubagentStatus::Working => Some(now),
                _ => one.ended_at,
            };
            let time = until.zip(one.started_at);
            time.map_or_else(String::new, |(until, from)| {
                duration(until.saturating_sub(from) * 1000, self.japanese)
            })
        };
        let title = |depth: usize, one: &Subagent| "  ".repeat(depth) + &self.title_of(one);
        let role = |one: &Subagent| match &one.role {
            Some(role) if !one.title.is_empty() => cut(role, ROLE),
            _ => String::new(),
        };
        let rows = tree(all);
        let widest = |text: &dyn Fn(usize, &Subagent) -> String| {
            let widths = rows.iter().map(|(depth, one)| text(*depth, one).width());
            widths.max().unwrap_or(0)
        };
        let beside = |width: usize| if width > 0 { width + GAP } else { 0 };
        let mut name = widest(&title) + GAP;
        // Its icon says how it stands, too.
        let mut room = cells;
        let mut take = |width: usize| {
            let fits = room >= width + name.min(NAME);
            let width = if fits { width } else { 0 };
            room -= width;
            width
        };
        let status = take(widest(&|_, one| one.status.title(self.japanese).into()) + GAP);
        let time = take(beside(widest(&|_, one| took(one))));
        let kind = take(beside(widest(&|_, one| role(one))));
        let mut does = take(DOES);
        name = name.min(room);
        if does > 0 {
            does += room - name;
        }
        let lines = rows.iter().map(|(depth, one)| {
            let works = one.status == SubagentStatus::Working;
            let quiet = Some(Paint::Command);
            let word = match one.status {
                SubagentStatus::Working => Some(Paint::Key),
                SubagentStatus::Failed => Some(Paint::Removed),
                SubagentStatus::Done | SubagentStatus::Unknown => quiet,
            };
            let step = one.step.as_ref().filter(|_| does > 0);
            let step = step.map_or_else(String::new, |step| cut(&step.said(), does));
            let title = cut(&title(*depth, one), name.saturating_sub(GAP));
            let role = if kind > 0 { role(one) } else { String::new() };
            let stands = one.status.title(self.japanese);
            let stands = if status > 0 { stands } else { "" };
            let mut line = painted(&[
                (&*title, name, None),
                (stands, status, word),
                (&*role, kind, quiet),
                (&*step, 0, quiet.filter(|_| !works)),
            ]);
            line.text.truncate(line.text.trim_end().len());
            TextLine {
                detail: if time > 0 { took(one) } else { String::new() },
                target: Some(Target::Subagent { id: one.id.clone() }),
                ..line
            }
        });
        Text {
            lines: lines.collect(),
            line: 0,
        }
    }
}

/// The session whose subagents a window lists.
fn lists(pane: &Pane) -> Option<&SessionRef> {
    match &pane.content {
        Content::Text(View::Subagents { session }) => Some(session),
        _ => None,
    }
}

/// Each below the one that started it, and how deep: of those beside each
/// other the ones at work first, or with somebody at work below them. One whose
/// starter is not in the list stands at the top.
fn tree(all: &[Subagent]) -> Vec<(usize, &Subagent)> {
    let mut rows = Vec::with_capacity(all.len());
    let is_there = |id: &String| all.iter().any(|one| one.id == *id);
    let tops = all
        .iter()
        .filter(|one| !one.parent.as_ref().is_some_and(is_there));
    add(tops.collect(), 0, all, &mut rows);
    rows
}

/// Adds these with all below them, and says whether any of them works.
fn add<'a>(
    beside: Vec<&'a Subagent>,
    depth: usize,
    all: &'a [Subagent],
    rows: &mut Vec<(usize, &'a Subagent)>,
) -> bool {
    let mut resting = Vec::new();
    let mut works = false;
    for one in beside {
        let mut branch = vec![(depth, one)];
        let below = all.iter();
        let below = below.filter(|other| other.parent.as_ref() == Some(&one.id));
        let works_below = add(below.collect(), depth + 1, all, &mut branch);
        if works_below || one.status == SubagentStatus::Working {
            works = true;
            rows.append(&mut branch);
        } else {
            resting.append(&mut branch);
        }
    }
    rows.append(&mut resting);
    works
}

impl SessionRef {
    /// Names the conversation of a subagent where that of a session is named:
    /// to follow it, and to read its steps.
    pub fn subagent(&self, id: &str) -> Self {
        Self {
            machine: self.machine.clone(),
            session: format!("{}/{id}", self.session),
        }
    }

    /// The session's number, also for the conversation of a subagent.
    pub(super) fn main(&self) -> &str {
        let main = self.session.split_once('/');
        main.map_or(&*self.session, |(main, _)| main)
    }
}

impl Step {
    /// `Bash cargo test`.
    pub(super) fn said(&self) -> String {
        let target = self.target.as_deref().unwrap_or_default();
        format!("{} {target}", self.title).trim_end().into()
    }
}
