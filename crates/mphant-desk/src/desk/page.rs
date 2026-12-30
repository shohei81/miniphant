//! Pages: what programs of a session's machine serve, and the HTML files of its
//! folder, each in a window. The desk knows where a page is and whether it is
//! there; the app has the web view, for as long as [`crate::Shown::pages`] names it.

use std::cmp::Reverse;
use std::time::Duration;

use mphant_client::pages::{PageLink, page_link};

use super::run::Where;
use super::{Content, Desk, Pane, called};
use crate::clock::Instant;
use crate::key::symbols;
use crate::picker::{Go, Kind, Pages, Row, by_name};
use crate::{
    Block, Effect, Head, Machine, Page, PageAct, PageAt, PageSaid, PageShown, PageTrouble,
    PickerRow, Response, Scroll, SessionRef, Status, StepKind, View, WindowId, fuzzy, icon, links,
};

/// The first hub that leads to pages.
const SINCE: u32 = 24;
/// How often it is tried again while nothing answers.
const SOON: Duration = Duration::from_secs(2);
/// The same after [`PATIENCE`].
const LATER: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(60);
/// How soon a page from files loads again after it did.
const RELOADS: Duration = Duration::from_secs(1);
/// How wide a conversation is, in points, that a page comes beside. Of less
/// neither would be of use.
const ROOM: f64 = 800.0;

/// What is known of a page beside where it is.
#[derive(Debug, Clone)]
pub(super) struct Shows {
    /// Names its web view.
    number: u64,
    stage: Stage,
    said: PageSaid,
    /// Where the web view was led, up to the port, and what each is at the machine:
    /// empty for files. It can go back to all of them.
    leads: Vec<(String, String)>,
    /// `i` gave it the keys.
    typed: bool,
    /// The files have changed since it was loaded.
    stale: bool,
    loaded: Instant,
    /// The search has no match in it.
    missed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// It is asked for as soon as it is on show and its machine is there.
    Wanted,
    /// It is on its way.
    Asked,
    Here,
    /// Nothing answers there, since then. It is tried again at `next`; without one
    /// it is being tried.
    Silent {
        since: Instant,
        next: Option<Instant>,
    },
    /// It cannot be shown, for this reason.
    Refused(String),
}

impl Shows {
    fn new(number: u64) -> Self {
        Self {
            number,
            stage: Stage::Wanted,
            said: PageSaid::default(),
            leads: Vec::new(),
            typed: false,
            stale: false,
            loaded: Instant::now(),
            missed: false,
        }
    }

    fn is_here(&self) -> bool {
        self.stage == Stage::Here
    }

    /// When it is to be loaded, if there is something to wait for.
    fn due(&self) -> Option<Instant> {
        match self.stage {
            Stage::Silent { next, .. } => next,
            Stage::Here if self.stale => Some(self.loaded + RELOADS),
            _ => None,
        }
    }
}

impl PageAt {
    /// Where a link leads, as far as it is to a page.
    fn of(link: &str, folder: Option<&str>) -> Option<Self> {
        Some(match page_link(link, folder)? {
            PageLink::Page { address } => Self::Address(address),
            PageLink::File { path } => {
                let place = link.rsplit_once('#');
                let place = place.filter(|(before, _)| links::is_file(before));
                Self::File {
                    path,
                    place: place.map_or_else(String::new, |(_, place)| format!("#{place}")),
                }
            }
        })
    }

    /// As one tells it to others: an address whole, a file by its path.
    fn link(&self) -> String {
        match self {
            Self::Address(address) => {
                let port = origin(address);
                let rest = &address[port.len()..];
                if rest == "/" { port } else { address }.into()
            }
            Self::File { path, place } => format!("{path}{place}"),
        }
    }

    /// As one reads it: `http://` says nothing.
    pub fn shown(&self) -> String {
        let link = self.link();
        link.strip_prefix("http://")
            .map_or(link.clone(), Into::into)
    }

    fn is_file(&self) -> bool {
        matches!(self, Self::File { .. })
    }

    /// Whether it is the same page, whichever place of it.
    fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File { path, .. }, Self::File { path: other, .. }) => path == other,
            _ => self == other,
        }
    }
}

/// `http://localhost:5173` of an address there.
fn origin(address: &str) -> &str {
    let host = address.find("://").map_or(0, |at| at + 3);
    let end = address[host..].find(['/', '?', '#']);
    &address[..end.map_or(address.len(), |end| host + end)]
}

/// The file a web view has, by what follows the port of its address.
fn file_at(rest: &str) -> PageAt {
    let (path, place) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
    let path = path.split('?').next().unwrap_or_default();
    let index = if path.is_empty() || path.ends_with('/') {
        "index.html"
    } else {
        ""
    };
    let path = format!("/{}{index}", path.trim_start_matches('/'));
    let decoded = match page_link(&path, Some("/")) {
        Some(PageLink::File { path }) => path,
        _ => path.trim_start_matches('/').into(),
    };
    PageAt::File {
        path: decoded,
        place: place.into(),
    }
}

/// The edits an agent is through with.
fn edits(blocks: &[Block]) -> usize {
    let steps = blocks.iter().flat_map(|block| &block.steps);
    let done = steps.filter(|step| step.kind == StepKind::Edit && !step.running && !step.failed);
    done.count()
}

impl Desk {
    // ── Which pages there are ──────────────────────────────────────────

    /// The page in a window.
    fn page_in(&self, window: WindowId) -> Option<(&SessionRef, &PageAt, &Shows)> {
        let pane = self.panes.get(&window)?;
        let Content::Text(View::Page { session, at }) = &pane.content else {
            return None;
        };
        Some((session, at, pane.page.as_ref()?))
    }

    /// The window with the keyboard has a page in it.
    pub(super) fn in_page(&self) -> bool {
        let content = &self.pane().content;
        !self.sidebar.focused && matches!(content, Content::Text(View::Page { .. }))
    }

    /// The page has the keyboard: what is typed is for it.
    pub(super) fn page_is_typed(&self) -> bool {
        let shows = self.page_in(self.layout.focus());
        let typed =
            |(_, _, shows): (_, _, &Shows)| shows.is_here() && (!self.is_vim() || shows.typed);
        !self.sidebar.focused && shows.is_some_and(typed)
    }

    /// Gives the page here the keys, or takes them back.
    pub(super) fn type_in_page(&mut self, typed: bool) {
        if let Some(shows) = &mut self.pane_mut().page {
            shows.typed = typed;
        }
    }

    /// The page here, or one beside it: rather of the same session.
    fn page_near(&self) -> Option<WindowId> {
        let focus = self.layout.focus();
        if self.in_page() {
            return Some(focus);
        }
        let session = self.session_here();
        let windows = self.layout.windows_of(self.layout.current()).into_iter();
        let mut pages: Vec<_> = windows
            .filter_map(|window| Some((window, self.page_in(window)?.0)))
            .collect();
        pages.sort_by_key(|(_, of)| Some(*of) != session.as_ref());
        pages.first().map(|(window, _)| *window)
    }

    fn page_named(&mut self, number: u64) -> Option<(WindowId, &mut Pane)> {
        let mut panes = self.panes.iter_mut();
        let named = |pane: &Pane| pane.page.as_ref().is_some_and(|one| one.number == number);
        let (window, pane) = panes.find(|(_, pane)| named(pane))?;
        Some((*window, pane))
    }

    fn act(&self, act: PageAct, out: &mut Vec<Effect>) {
        if let Some((.., shows)) = self.page_in(self.layout.focus()) {
            let page = shows.number;
            out.push(Effect::Page { page, act });
        }
    }

    // ── Opening one ────────────────────────────────────────────────────

    /// Whether pages of the session's machine can be shown, as far as is known.
    fn has_pages(&self, session: &SessionRef) -> bool {
        self.machine(&session.machine).is_some_and(|machine| {
            machine.control && (machine.protocol >= SINCE || !machine.connected)
        })
    }

    /// The same, and says what helps when they cannot.
    fn may_page(&mut self, session: &SessionRef) -> bool {
        if self.has_pages(session) {
            return true;
        }
        match self.machine(&session.machine) {
            Some(machine) if machine.control => {
                let text = self.tr(
                    "Update Miniphant on {} to open this page here",
                    "{}のMiniphantを更新すると、このページをここで開けます",
                );
                let text = text.replace("{}", &machine.name);
                self.say(&text, true);
            }
            Some(_) => self.want(&session.machine.clone()),
            None => {}
        }
        false
    }

    /// Opens a page. From a conversation it comes beside it when there is room, and
    /// into the window of this tab that has a page of its session already.
    pub(super) fn open_page(
        &mut self,
        session: SessionRef,
        at: PageAt,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        if !self.may_page(&session) {
            return;
        }
        let is_its = |pane: &Pane| {
            let is_page = matches!(pane.content, Content::Text(View::Page { .. }));
            is_page && pane.content.session() == Some(&session)
        };
        let mut place = place;
        if place == Where::Here && !is_its(self.pane()) {
            let windows = self.layout.windows_of(self.layout.current());
            let open = windows.into_iter().find(|id| is_its(&self.panes[id]));
            let is_talk = matches!(self.pane().content, Content::Session(_));
            if let Some(open) = open {
                self.jump_to(open);
            } else if is_talk && self.layout.frame(self.layout.focus()).width >= ROOM {
                place = Where::Right;
            }
        }
        let Some(window) = self.window_for(place) else {
            return;
        };
        let content = Content::Text(View::Page { session, at });
        if place == Where::Here
            && self.pane().content.session() == content.session()
            && let Some(shows) = &mut self.pane_mut().page
        {
            // The same web view goes on, and can go back to what it had.
            shows.stage = Stage::Wanted;
            self.pane_mut().content = content;
        } else {
            self.go_in(window, content);
        }
        self.reaches_for_page();
        self.load_pages(out);
    }

    /// Its machine is away: it is reached for.
    fn reaches_for_page(&mut self) {
        if let Content::Text(view) = &self.pane().content {
            let view = view.clone();
            self.reaches_for(&view);
        }
    }

    /// Opens a file of the session: an HTML file as the page it is, unless a line of
    /// it is meant.
    pub(super) fn open_file(
        &mut self,
        session: SessionRef,
        path: String,
        line: Option<u32>,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let page = PageAt::of(&path, None).filter(PageAt::is_file);
        if let Some(at) = page
            && line.is_none()
            && self.has_pages(&session)
        {
            return self.open_page(session, at, place, out);
        }
        let view = View::File { session, path };
        self.open_view(view, line.map(super::Land::at), place, out);
    }

    /// Where a link in what this window shows leads: to a page here, or out of the
    /// app.
    pub(super) fn follow_link(&mut self, link: &str, place: Where, out: &mut Vec<Effect>) {
        match self.page_of_link(link) {
            Some((session, at)) => self.open_page(session, at, place, out),
            None => out.push(Effect::OpenLink(link.into())),
        }
    }

    pub(super) fn page_of_link(&self, link: &str) -> Option<(SessionRef, PageAt)> {
        let session = self.session_here()?;
        let folder = self.info(&session)?.cwd.as_deref();
        Some((session.clone(), PageAt::of(link, folder)?))
    }

    // ── Loading ────────────────────────────────────────────────────────

    /// The windows whose pages stay loaded: those of the tabs whose terminals do.
    fn kept_pages(&self) -> Vec<WindowId> {
        let is_page = |pane: &Pane| matches!(pane.content, Content::Text(View::Page { .. }));
        if !self.panes.values().any(is_page) {
            return Vec::new();
        }
        let tabs = self.tabs_used().into_iter();
        let windows = tabs.flat_map(|tab| self.layout.windows_of(tab));
        windows.filter(|id| is_page(&self.panes[id])).collect()
    }

    pub(super) fn pages_shown(&self) -> Vec<u64> {
        let kept = self.kept_pages().into_iter();
        kept.filter_map(|window| Some(self.page_in(window)?.2.number))
            .collect()
    }

    fn pages_on_show(&self) -> impl Iterator<Item = WindowId> {
        let (windows, _) = self.layout.shown();
        let windows = windows.into_iter().map(|(window, _)| window);
        windows.filter(|window| self.page_in(*window).is_some())
    }

    /// Loads what is on show and not there yet, or not any more. A page the app has
    /// let go is a new one when it comes back.
    pub(super) fn load_pages(&mut self, out: &mut Vec<Effect>) {
        let kept = self.kept_pages();
        let before = std::mem::take(&mut self.pages);
        for window in kept {
            let is_kept = |shows: &Shows| before.contains(&shows.number);
            let pane = self.panes.entry(window).or_default();
            if !pane.page.as_ref().is_some_and(is_kept) {
                self.pages_so_far += 1;
                pane.page = Some(Shows::new(self.pages_so_far));
            }
            self.pages
                .extend(pane.page.as_ref().map(|shows| shows.number));
        }
        let now = Instant::now();
        let on_show: Vec<WindowId> = self.pages_on_show().collect();
        for window in on_show {
            let Some((session, at, shows)) = self.page_in(window) else {
                continue;
            };
            let is_due = shows.stage == Stage::Wanted || shows.due().is_some_and(|due| due <= now);
            let machine = self.machine(&session.machine);
            let is_ready = machine.is_some_and(|machine| machine.connected);
            if !is_due || !is_ready || !self.has_pages(session) {
                continue;
            }
            let again = shows.is_here();
            let act = PageAct::Load {
                session: session.clone(),
                at: at.clone(),
                again,
            };
            let page = shows.number;
            out.push(Effect::Page { page, act });
            if let Some(shows) = self.panes.get_mut(&window).and_then(|p| p.page.as_mut()) {
                shows.stale = false;
                shows.loaded = now;
                shows.stage = match shows.stage {
                    Stage::Here => Stage::Here,
                    Stage::Silent { since, .. } => Stage::Silent { since, next: None },
                    _ => Stage::Asked,
                };
            }
        }
    }

    /// When one of them is to be loaded.
    pub(super) fn pages_until(&self) -> Option<Instant> {
        let due = self.pages_on_show().filter_map(|window| {
            let (session, _, shows) = self.page_in(window)?;
            shows.due().filter(|_| self.is_ready(&session.machine))
        });
        due.min()
    }

    /// Loads it once more, as the user wants it.
    fn reload(&mut self, window: WindowId) {
        let Some(shows) = self.panes.get_mut(&window).and_then(|p| p.page.as_mut()) else {
            return;
        };
        let now = Instant::now();
        match &mut shows.stage {
            Stage::Here => {
                shows.stale = true;
                shows.loaded = now.checked_sub(RELOADS).unwrap_or(now);
            }
            Stage::Silent { next, .. } => *next = Some(now),
            stage => *stage = Stage::Wanted,
        }
    }

    /// The machines said something new. What had not loaded when its machine went
    /// away does so now, and an agent that is through with its turn may have changed
    /// what is on show.
    pub(super) fn machines_changed(&mut self, before: &[Machine]) {
        let was = |session: &SessionRef| super::info_in(before, session);
        let was_away = |id: &str| before.iter().any(|one| one.id == id && !one.connected);
        let mut renewed = Vec::new();
        for (window, pane) in &self.panes {
            let Content::Text(View::Page { session, at }) = &pane.content else {
                continue;
            };
            let Some(shows) = &pane.page else { continue };
            if was_away(&session.machine) && self.is_ready(&session.machine) && !shows.is_here() {
                renewed.push((*window, true));
            } else if at.is_file()
                && let (Some(old), Some(new)) = (was(session), self.info(session))
                && (old.changes != new.changes
                    || old.status == Status::Working
                        && new.status != Status::Working
                        && self.may_have_written(session))
            {
                renewed.push((*window, false));
            }
        }
        for (window, anew) in renewed {
            if let Some(shows) = self.panes.get_mut(&window).and_then(|p| p.page.as_mut()) {
                if anew {
                    shows.stage = Stage::Wanted;
                } else {
                    shows.stale = true;
                }
            }
        }
        let ended = |session: &SessionRef| {
            let is_working = |status| status == Status::Working;
            let now = self.info(session).map(|info| info.status);
            was(session).is_some_and(|old| is_working(old.status)) && !now.is_some_and(is_working)
        };
        let looked = self.looked.iter();
        let looked = looked.filter(|of| self.is_ready(&of.machine) && !ended(of));
        self.looked = looked.cloned().collect();
    }

    /// What an agent did in its last turn may have changed files: also where nothing
    /// counts changes. A turn of words alone did not.
    fn may_have_written(&self, session: &SessionRef) -> bool {
        let Some(blocks) = self.blocks.get(session) else {
            return true;
        };
        let turn = blocks.iter().rev().take_while(|block| !block.user);
        let mut steps = turn.flat_map(|block| &block.steps);
        steps.any(|step| {
            matches!(
                step.kind,
                StepKind::Run | StepKind::Edit | StepKind::Tool | StepKind::Agent
            )
        })
    }

    /// The conversation goes on: `old` blocks became `new`.
    pub(super) fn edited(&mut self, session: &SessionRef, old: &[Block], new: &[Block]) {
        if edits(new) <= edits(old) {
            return;
        }
        for pane in self.panes.values_mut() {
            if let Content::Text(View::Page { session: of, at }) = &pane.content
                && of == session
                && at.is_file()
                && let Some(shows) = &mut pane.page
            {
                shows.stale = true;
            }
        }
    }

    // ── What the web view says ─────────────────────────────────────────

    /// The page is at this address of this device, which is loaded next: see
    /// [`PageAct::Load`].
    pub fn page_leads(&mut self, page: u64, address: &str) {
        if let Some((_, pane)) = self.page_named(page) {
            let there = match &pane.content {
                Content::Text(View::Page {
                    at: PageAt::Address(at),
                    ..
                }) => origin(at).into(),
                _ => String::new(),
            };
            if let Some(shows) = &mut pane.page {
                let here = origin(address);
                shows.leads.retain(|(led, _)| led != here);
                shows.leads.push((here.into(), there));
            }
        }
    }

    /// The web view of a page has this now. To be told as soon as something of the
    /// page is there, and whenever this changes.
    pub fn page_said(&mut self, page: u64, said: PageSaid) -> Response {
        if let Some((_, pane)) = self.page_named(page)
            && let Content::Text(View::Page { at, .. }) = &mut pane.content
            && let Some(shows) = &mut pane.page
        {
            let here = origin(&said.address);
            if let Some((_, there)) = shows.leads.iter().find(|(led, _)| led == here) {
                let rest = &said.address[here.len()..];
                *at = match there.as_str() {
                    "" => file_at(rest),
                    there => PageAt::Address(format!("{there}{rest}")),
                };
            }
            shows.stage = Stage::Here;
            shows.said = said;
        }
        self.respond(true, Vec::new())
    }

    /// Answers [`PageAct::Load`], and tells of a page that broke off while it was
    /// loaded: nothing answers there, or it is refused for this reason.
    pub fn page_failed(&mut self, page: u64, why: Option<&str>) -> Response {
        let now = Instant::now();
        let machines = &self.machines;
        let named = |shows: &Shows| shows.number == page;
        let mut panes = self.panes.values_mut();
        if let Some(pane) = panes.find(|pane| pane.page.as_ref().is_some_and(named)) {
            let machine = pane.content.session().map(|of| of.machine.as_str());
            let is_there = |one: &Machine| Some(one.id.as_str()) == machine && one.connected;
            let is_there = machines.iter().any(is_there);
            if let Some(shows) = &mut pane.page {
                shows.typed = false;
                shows.stage = match (why, &shows.stage) {
                    // It loads once the machine is back.
                    _ if !is_there => Stage::Wanted,
                    (Some(why), _) => Stage::Refused(why.into()),
                    (None, Stage::Silent { since, .. }) => {
                        let is_late = since.elapsed() >= PATIENCE;
                        Stage::Silent {
                            since: *since,
                            next: Some(now + if is_late { LATER } else { SOON }),
                        }
                    }
                    (None, _) => Stage::Silent {
                        since: now,
                        next: Some(now + SOON),
                    },
                };
            }
        }
        self.respond(true, Vec::new())
    }

    /// The web view is to go to a link that is not where its page is: another port of
    /// the machine is led to first, and the web is the browser's, when the user meant
    /// it.
    pub fn page_goes(&mut self, page: u64, link: &str, by_user: bool) -> Response {
        let mut out = Vec::new();
        match PageAt::of(link, None).filter(|at| !at.is_file()) {
            Some(to) => {
                if let Some((_, pane)) = self.page_named(page)
                    && let Content::Text(View::Page { at, .. }) = &mut pane.content
                    && let Some(shows) = &mut pane.page
                {
                    *at = to;
                    shows.stage = Stage::Wanted;
                }
            }
            None if by_user => out.push(Effect::OpenLink(link.into())),
            None => {}
        }
        self.respond(true, out)
    }

    /// Answers [`PageAct::Find`].
    pub fn page_found(&mut self, page: u64, found: bool) {
        let Some((window, pane)) = self.page_named(page) else {
            return;
        };
        if let Some(shows) = &mut pane.page {
            shows.missed = !found;
        }
        if !found && self.marks && self.over.is_none() && window == self.layout.focus() {
            self.not_found();
        }
    }

    /// Whether the search has a match in the page here; none when there is no page.
    pub(super) fn is_in_page(&self) -> Option<bool> {
        let (.., shows) = self.page_in(self.layout.focus())?;
        Some(!shows.missed)
    }

    // ── What is served ─────────────────────────────────────────────────

    /// Answers [`Effect::AskPages`]; with none when the machine could not say.
    pub fn set_pages(&mut self, machine: &str, session: Option<&str>, pages: Vec<Page>) {
        let of = |session: &str| SessionRef {
            machine: machine.into(),
            session: session.into(),
        };
        // One that says nothing may be no page: only the list has it, at the end.
        let is_heard = |page: &Page| !page.silent;
        match session {
            Some(session) => {
                let heard = pages.into_iter().filter(is_heard).collect();
                self.served.insert(of(session), heard);
            }
            None => {
                self.served.retain(|of, _| of.machine != machine);
                for page in pages.iter().filter(|page| is_heard(page)) {
                    if let Some(session) = &page.session {
                        let its = self.served.entry(of(session)).or_default();
                        its.push(page.clone());
                    }
                }
                if let Some(super::Over::Picker(picker)) = &mut self.over
                    && let Kind::Pages(list) = &mut picker.kind
                    && list.session.machine == machine
                {
                    list.served = Some(pages);
                    self.refresh_picker();
                }
            }
        }
    }

    /// Asks what is served for the conversations that have come on show, or whose
    /// agent has ended its turn.
    pub(super) fn ask_served(&mut self, out: &mut Vec<Effect>) {
        let (windows, _) = self.layout.shown();
        let talks = windows.iter().filter_map(|(window, _)| {
            let pane = &self.panes[window];
            pane.content.session().filter(|_| self.is_chat(pane))
        });
        let is_served = |of: &&SessionRef| self.is_ready(&of.machine) && self.has_pages(of);
        let talks: Vec<SessionRef> = talks.filter(is_served).cloned().collect();
        self.looked.retain(|session| talks.contains(session));
        for session in talks {
            if self.looked.insert(session.clone()) {
                out.push(Effect::AskPages {
                    machine: session.machine,
                    session: Some(session.session),
                });
            }
        }
    }

    /// What of a conversation's session can be opened beside it.
    fn served_for(&self, pane: &Pane) -> &[Page] {
        let none: &[Page] = &[];
        let Content::Session(session) = &pane.content else {
            return none;
        };
        if !self.is_chat(pane) || !self.has_pages(session) {
            return none;
        }
        let (windows, _) = self.layout.shown();
        let mut contents = windows.iter().map(|(id, _)| &self.panes[id].content);
        let is_on_show = contents.any(|content| {
            matches!(content, Content::Text(View::Page { session: of, .. }) if of == session)
        });
        let served = self.served.get(session).filter(|_| !is_on_show);
        served.map_or(none, Vec::as_slice)
    }

    pub(super) fn served_shown(&self, pane: &Pane) -> Option<String> {
        let (first, others) = self.served_for(pane).split_first()?;
        let address = PageAt::Address(first.address()).shown();
        let name = first.title.clone().unwrap_or(address);
        Some(match others.len() {
            0 => name,
            more => {
                let text = self.tr("{} and {n} more", "{}、ほか{n}件");
                text.replace("{n}", &more.to_string()).replace("{}", &name)
            }
        })
    }

    pub(super) fn click_served(&mut self, out: &mut Vec<Effect>) {
        let address = match self.served_for(self.pane()) {
            [] => return,
            [one] => one.address(),
            _ => return self.pick_page(out),
        };
        if let Some(session) = self.pane().content.session().cloned() {
            self.open_page(session, PageAt::Address(address), Where::Here, out);
        }
    }

    // ── The list ───────────────────────────────────────────────────────

    pub(super) fn pick_page(&mut self, out: &mut Vec<Effect>) {
        let Some(session) = self.some_session() else {
            return;
        };
        if !self.may_page(&session) {
            return;
        }
        if self
            .machine(&session.machine)
            .is_some_and(|one| !one.connected)
        {
            return self.want(&session.machine);
        }
        let machine = session.machine.clone();
        let kind = Kind::Pages(Pages {
            session,
            served: None,
            files: Vec::new(),
        });
        self.open_picker(kind, out);
        out.push(Effect::AskPages {
            machine,
            session: None,
        });
        self.find(out);
    }

    /// What was typed, when it is a page by itself, what is served for the session,
    /// then for others, and HTML files, those the agent changed last first.
    pub(super) fn page_rows(&self, list: &Pages, query: &str) -> Vec<Row> {
        let folder = self.info(&list.session).and_then(|info| info.cwd.clone());
        let row = |group: &str, text: String, detail: String, icon: &str, at| Row {
            shown: PickerRow {
                group: group.into(),
                text,
                detail,
                icon: Some(icon.into()),
                ..PickerRow::default()
            },
            go: Go::Page(list.session.clone(), at),
        };
        let mut rows: Vec<Row> = Vec::new();
        let (own, others) = (
            self.tr("This session", "このセッション"),
            self.tr("Other sessions", "ほかのセッション"),
        );
        let served = list.served.iter().flatten();
        let (silent, heard): (Vec<_>, Vec<_>) = served.partition(|page| page.silent);
        for page in heard.into_iter().chain(silent) {
            let is_own = page.session.as_deref() == Some(list.session.main());
            let of = page
                .session
                .as_ref()
                .filter(|_| !is_own)
                .map(|id| SessionRef {
                    machine: list.session.machine.clone(),
                    session: id.clone(),
                });
            let at = PageAt::Address(page.address());
            let address = at.shown();
            let title = page.title.clone().unwrap_or_else(|| page.program.clone());
            let Some(found) = fuzzy::find(query, &format!("{title}  {address}")) else {
                continue;
            };
            let name = of.as_ref().and_then(|of| self.info(of)).map(called);
            let detail = match name {
                Some(name) => format!("{address} · {name}"),
                None => address,
            };
            let mut row = row(
                if is_own { own } else { others },
                title,
                detail,
                "globe",
                at,
            );
            let length = row.shown.text.chars().count() as u32;
            row.shown.matched = found.at.into_iter().filter(|at| *at < length).collect();
            if let (Some(of), Go::Page(session, _)) = (of, &mut row.go) {
                *session = of;
            }
            rows.push(row);
        }
        rows.sort_by_key(|row| row.shown.group != own);

        let touched = self.touched_files(&list.session, folder.as_deref());
        let place = |path: &String| touched.iter().rposition(|one| one == path);
        let mut files: Vec<&String> = list.files.iter().collect();
        files.sort_by_key(|path| Reverse(place(path)));
        let group = self.tr("HTML files", "HTMLファイル");
        rows.extend(files.into_iter().filter_map(|path| {
            let found = fuzzy::find(query, path)?;
            let (name, folder, matched) = by_name(path, found.at);
            let at = PageAt::File {
                path: path.clone(),
                place: String::new(),
            };
            let mut row = row(group, name.into(), folder.into(), icon::file(path), at);
            row.shown.matched = matched;
            Some(row)
        }));

        let typed = PageAt::of(query, folder.as_deref());
        if let Some(at) = typed {
            let is_it = |row: &Row| matches!(&row.go, Go::Page(_, listed) if listed.is(&at));
            match rows.iter().position(is_it) {
                Some(place) => rows[..=place].rotate_right(1),
                None => rows.insert(0, row("", at.shown(), String::new(), "globe", at)),
            }
        }
        if rows.is_empty() && query.is_empty() && list.served.is_some() {
            let text = self.tr(
                "Ask the agent to show its page: it appears here",
                "エージェントに「ページを表示して」と頼むと、ここに出ます",
            );
            rows.push(Row {
                shown: PickerRow {
                    text: text.into(),
                    quiet: true,
                    ..PickerRow::default()
                },
                go: Go::No(text.into()),
            });
        }
        rows
    }

    /// The HTML files its agent wrote, the last one last.
    fn touched_files(&self, session: &SessionRef, folder: Option<&str>) -> Vec<String> {
        let blocks = self.blocks.get(session).into_iter().flatten();
        let steps = blocks.flat_map(|block| &block.steps);
        let edited = steps.filter(|step| step.kind == StepKind::Edit);
        let paths = edited.filter_map(|step| page_link(step.target.as_deref()?, folder));
        let files = paths.filter_map(|link| match link {
            PageLink::File { path } => Some(path),
            PageLink::Page { .. } => None,
        });
        files.collect()
    }

    // ── Working one ────────────────────────────────────────────────────

    /// `page.*`: the page here, or the one beside.
    pub(super) fn work_page(&mut self, command: &str, out: &mut Vec<Effect>) {
        let Some(window) = self.page_near() else {
            if command == "page.reload" && self.reads_text() {
                return self.read("read.reload", None, out);
            }
            let text = self.tr("{keys} opens a page", "{keys} でページを開けます");
            return self.propose("page.open", text);
        };
        let act = match command {
            "page.reload" => return self.reload(window),
            "page.phone" => {
                if let Some(pane) = self.panes.get_mut(&window) {
                    pane.phone = !pane.phone;
                }
                return;
            }
            "page.back" => PageAct::Back,
            _ => PageAct::Forward,
        };
        if let Some((.., shows)) = self.page_in(window) {
            let page = shows.number;
            out.push(Effect::Page { page, act });
        }
    }

    /// What leads out of a page that takes all other keys, `Esc` too: nothing as long as
    /// one can go back in it. None where there is no such page.
    pub(super) fn leaves_page(&self, window: WindowId) -> Option<&'static str> {
        let (.., shows) = self.page_in(window)?;
        let command = if shows.said.back { "" } else { "jump.back" };
        shows.is_here().then_some(command)
    }

    /// The way back leads through the page first. False when it has none.
    pub(super) fn walks_in_page(&mut self, forward: bool, out: &mut Vec<Effect>) -> bool {
        if !self.in_page() {
            return false;
        }
        let shows = self.page_in(self.layout.focus()).map(|(.., shows)| shows);
        let leads = shows.is_some_and(|shows| {
            let said = &shows.said;
            shows.is_here() && if forward { said.forward } else { said.back }
        });
        if leads {
            self.act(
                if forward {
                    PageAct::Forward
                } else {
                    PageAct::Back
                },
                out,
            );
        }
        leads
    }

    /// The keys of texts, in a page that does not have the keyboard.
    pub(super) fn read_page(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let Some((session, at, shows)) = self.page_in(window) else {
            return;
        };
        let (session, at, is_here) = (session.clone(), at.clone(), shows.is_here());
        let by = count.unwrap_or(1).clamp(1, 9999) as i32;
        let scroll = match command {
            "read.down" => Scroll::Lines(by),
            "read.up" => Scroll::Lines(-by),
            "read.half_down" => Scroll::HalfPages(by),
            "read.half_up" => Scroll::HalfPages(-by),
            "read.page_down" => Scroll::HalfPages(by * 2),
            "read.page_up" => Scroll::HalfPages(-by * 2),
            "read.top" => Scroll::Top,
            "read.bottom" => Scroll::Bottom,
            "read.close" => return self.close_text(out),
            "read.reload" => return self.reload(window),
            "read.type" => return self.type_in_page(is_here),
            "read.search" | "read.search_back" if is_here => {
                return self.ask_search(command == "read.search_back");
            }
            "read.next_match" | "read.previous_match" => {
                return self.match_again(command, count, out);
            }
            "read.copy_line" => return self.copy(at.link(), out),
            "read.open" if self.is_silent(window) => return self.ask_to_start(out),
            "read.open" => {
                if let PageAt::File { path, .. } = at {
                    let view = View::File { session, path };
                    self.open_view(view, None, Where::Here, out);
                }
                return;
            }
            _ => return,
        };
        self.act(PageAct::Scroll(scroll), out);
    }

    /// `gx` in a page: the browser has it from then on.
    pub(super) fn browse(&mut self, out: &mut Vec<Effect>) {
        self.act(PageAct::Browse, out);
    }

    /// Looks for what is searched for now.
    pub(super) fn find_in_page(&mut self, back: bool, ahead: bool, out: &mut Vec<Effect>) {
        let text = match &self.search {
            Some(search) if self.marks => search.query.clone(),
            _ => String::new(),
        };
        self.act(PageAct::Find { text, back, ahead }, out);
    }

    // ── Back to the agent ──────────────────────────────────────────────

    /// Puts what is on show into the message to the agent: where it is, what is
    /// selected there and a picture of it. The user goes on in the text field.
    pub(super) fn tell_of_page(&mut self, to: SessionRef, out: &mut Vec<Effect>) {
        let Some((_, at, shows)) = self.page_in(self.layout.focus()) else {
            return;
        };
        let (page, is_here) = (shows.number, shows.is_here());
        let place = match at {
            PageAt::Address(_) => at.link(),
            PageAt::File { .. } => format!("`{}`", at.link()),
        };
        self.write_of_page(to.clone(), &format!("{place}\n"), out);
        let draft = self.drafts.get(&to);
        self.told_at = draft.map_or(0, |draft| draft.editor.cursor_offset());
        let draft = draft.map(|draft| draft.number);
        if let Some(draft) = draft.filter(|_| is_here) {
            let act = PageAct::Tell { draft, session: to };
            out.push(Effect::Page { page, act });
        }
    }

    /// Writes this into the message to the agent, below what is there, and goes to
    /// its field.
    fn write_of_page(&mut self, to: SessionRef, text: &str, out: &mut Vec<Effect>) {
        self.chats.insert(to.clone(), true);
        self.go_to_session(to.clone(), Where::Here, out);
        self.add_to_draft(to, text);
        self.write_here();
        self.go_to_text();
    }

    /// Answers [`PageAct::Tell`] with what is selected in the page: it stands as a
    /// quote below the page's address.
    pub fn page_quoted(&mut self, draft: u64, quote: &str) {
        let quote = quote.trim();
        let mut drafts = self.drafts.values_mut();
        if let Some(draft) = drafts.find(|one| one.number == draft && !quote.is_empty()) {
            let lines: Vec<String> = quote.lines().map(|line| format!("> {line}")).collect();
            let quote = format!("{}\n\n", lines.join("\n"));
            // The user may have begun to write behind it.
            let (text, cursor) = (draft.editor.whole(), draft.editor.cursor_offset());
            let at = self.told_at.min(cursor);
            let bytes = text.char_indices().nth(at as usize);
            let (before, after) = text.split_at(bytes.map_or(text.len(), |(at, _)| at));
            let added = quote.chars().count() as u32;
            let whole = format!("{before}{quote}{after}");
            draft.editor.written(&whole, cursor + added);
        }
        self.tidy();
    }

    /// The page is not there yet.
    pub(super) fn page_waits(&self, window: WindowId) -> bool {
        self.page_in(window)
            .is_some_and(|(.., shows)| !shows.is_here())
    }

    fn is_silent(&self, window: WindowId) -> bool {
        let shows = self.page_in(window).map(|(.., shows)| &shows.stage);
        matches!(shows, Some(Stage::Silent { .. }))
    }

    /// Writes to the agent that its program is to be started; the user sends it.
    pub(super) fn ask_to_start(&mut self, out: &mut Vec<Effect>) {
        let Some((_, at, _)) = self.page_in(self.layout.focus()) else {
            return;
        };
        let link = at.link();
        let text = self.tr(
            "Start the server for {} again.",
            "{} のサーバーをもう一度起動して。",
        );
        let text = text.replace("{}", origin(&link));
        if let Some(to) = self.agent_to_tell() {
            self.write_of_page(to, &text, out);
        }
    }

    // ── What is drawn ──────────────────────────────────────────────────

    pub(super) fn page_head(&self, pane: &Pane, at: &PageAt) -> Head {
        let address = at.shown();
        let title = pane.page.as_ref().map(|shows| shows.said.title.trim());
        let title = title.filter(|title| !title.is_empty());
        Head {
            name: title.unwrap_or(&address).into(),
            detail: title.map_or_else(String::new, |_| address.clone()),
            ..Head::default()
        }
    }

    pub(super) fn page_shown(&self, pane: &Pane) -> Option<PageShown> {
        let Content::Text(View::Page { session, at }) = &pane.content else {
            return None;
        };
        let shows = pane.page.as_ref()?;
        Some(PageShown {
            number: shows.number,
            title: self.page_head(pane, at).name,
            address: at.shown(),
            link: at.link(),
            back: shows.said.back,
            forward: shows.said.forward,
            phone: pane.phone,
            here: shows.is_here(),
            file: at.is_file(),
            trouble: self.page_trouble(session, at, shows),
        })
    }

    fn page_trouble(
        &self,
        session: &SessionRef,
        at: &PageAt,
        shows: &Shows,
    ) -> Option<PageTrouble> {
        let machine = self.machine(&session.machine)?;
        let mut start = None;
        let text = match &shows.stage {
            _ if shows.is_here() || !machine.connected => return None,
            _ if machine.control && machine.protocol < SINCE => self
                .tr(
                    "Update Miniphant on {} to open this page here.",
                    "{}のMiniphantを更新すると、このページをここで開けます。",
                )
                .replace("{}", &machine.name),
            Stage::Silent { .. } => {
                let text = self.tr("Ask the agent to start it", "エージェントに起動を頼む");
                start = Some(text.to_string());
                let link = at.link();
                let address = origin(&link);
                let address = address.strip_prefix("http://").unwrap_or(address);
                let text = self.tr("Nothing answers at {}.", "{} から応答がありません。");
                text.replace("{}", address)
            }
            Stage::Refused(why) => why.clone(),
            _ => return None,
        };
        let key = |name: &str| {
            let keys = self.keymap.key_of(crate::keymap::Scope::Page, name);
            keys.map_or_else(String::new, |keys| symbols(keys, self.signs()))
        };
        let mut again = [key("read.reload"), key("page.reload")];
        if !self.is_vim() {
            again.reverse();
        }
        Some(PageTrouble {
            text,
            start_key: start
                .as_ref()
                .map_or_else(String::new, |_| key("read.open")),
            start,
            again: self.tr("Try again", "もう一度試す").into(),
            again_key: again
                .into_iter()
                .find(|key| !key.is_empty())
                .unwrap_or_default(),
        })
    }
}
