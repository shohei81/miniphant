//! The state both apps draw, and what changes it.

mod away;
mod circle;
mod compose;
mod connect;
mod context;
mod diagnosis;
mod end;
mod help;
mod import;
mod keys;
mod line;
mod moment;
mod near;
mod numbers;
mod options;
mod outbox;
mod overview;
mod page;
mod past;
mod peek;
mod pick;
mod places;
mod read;
mod run;
mod show;
mod start;
mod subagents;
mod talk;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::Instant;
use crate::config::{Config, Keyboard};
use crate::import::Import;
use crate::key::{Key, Signs, capped, symbols, uncapped};
use crate::keymap::{Keymap, Map};
use crate::layout::{HEAD, Layout, Space};
use crate::palette::UsualFont;
use crate::pending::Commands;
use crate::picker::Picker;
use crate::reader::{Reader, Search};
use crate::themes::Themes;
use crate::{
    AgentCommand, Block, Circle, CommandInfo, Conversation, Effect, Found, FoundFolders,
    JoinRequest, Line, ListedFolder, Machine, Message, Nearby, NewWorktree, Page, Position,
    Question, Response, SessionInfo, SessionRef, SshHost, StartOptions, Status, StepDetail, Target,
    TerminalInfo, Text, Typing, View, WindowId, icon,
};
use away::Wanted;
use circle::{Asked, Came, Card, Seen};
use compose::{Draft, SavedDraft};
use connect::{Adding, Invite};
use end::{Closing, Ending};
use help::Listing;
use import::{Imported, Importing};
use keys::{Hold, Resizing, Sequence};
use numbers::Numbers;
use options::{Preview, Written};
use outbox::Posted;
use overview::Group;
use page::Shows;
use past::Ended;
use places::{InText, Jumps, Spot};
use read::Begun;
use run::Tried;
use start::Memory;
use subagents::Crew;

/// How long an error stays at least, however fast the user types on.
const ERROR_STAYS: Duration = Duration::from_secs(4);
/// How long a command that ends work can be confirmed.
const CONFIRM: Duration = Duration::from_secs(5);

/// One app window's worth of tabs, windows and keys.
pub struct Desk {
    layout: Layout,
    /// What each window of the layout shows.
    panes: HashMap<WindowId, Pane>,
    /// The app never ran here before.
    is_new: bool,
    config: Config,
    written: Written,
    /// Tried out and not in the file.
    preview: Option<Preview>,
    /// Those of the user's own.
    themes: Themes,
    /// What other terminals here are set to; none until it is looked for.
    imports: Option<Vec<Import>>,
    /// To be offered once they are known: its name as it was typed.
    wanted_import: Option<String>,
    importing: Option<Importing>,
    imported: Option<Imported>,
    usual_font: UsualFont,
    /// Where the configuration file is; empty until the app says so.
    config_file: String,
    keymap: Keymap,
    /// What `:map` and `:command` added, for as long as the app runs.
    mapped: Vec<Map>,
    commanded: Vec<(String, String)>,
    /// How many maps and commands stand for each other right now.
    deep: u32,
    /// The day the new key was told to who used one of before, by the old one.
    told: BTreeMap<String, u64>,
    numbers: Numbers,
    /// The machines whose sessions were numbered, as long as none was saved.
    unnumbered: Option<Vec<String>>,
    japanese: bool,
    /// Keys are drawn as on a Mac.
    mac: bool,

    machines: Vec<Machine>,
    start_options: HashMap<String, StartOptions>,
    terminals: HashMap<SessionRef, Terminal>,
    blocks: HashMap<SessionRef, Vec<Block>>,
    /// What was read of single steps.
    details: HashMap<SessionRef, HashMap<u64, StepDetail>>,

    sidebar: Sidebar,
    over: Option<Over>,
    sequence: Option<Sequence>,
    resizing: Option<Resizing>,
    hold: Option<Hold>,
    search: Option<Search>,
    /// What was searched is marked until `<Esc>`.
    marks: bool,
    message: Option<(Message, Instant)>,
    /// It came by itself, so the next key does not clear it at once.
    message_stays: bool,
    /// What the user wants of machines that are away.
    wanted: Vec<Wanted>,
    /// The command that is carried out now, and how often.
    running: Option<(&'static str, Option<u32>)>,
    /// The line that is carried out now.
    running_line: Option<String>,
    /// Where what is done now was asked for earlier.
    meant: Option<near::Near>,
    /// The window of the user while something is done beside him: it is not taken.
    works_in: Option<WindowId>,
    /// What was to open again in a window, and did not.
    lost: Option<(SessionRef, WindowId, Instant)>,
    /// Since when letters typed for a terminal have nobody to go to.
    cut_off: Option<Instant>,
    /// A command that would end work waits to be given again.
    confirm: Option<(SessionRef, Instant)>,
    /// What the keys were about went away by itself, and something else came
    /// there: what is pressed now may be meant for the one before.
    came_up: Option<Instant>,
    /// The number of the last [`Effect::Find`].
    asks: u32,
    /// When the picker's query changed, until it is searched for.
    find_since: Option<Instant>,
    /// The lines typed after `:`, the last one last.
    history: Vec<String>,
    /// Commands for shells that are not listed yet.
    errands: Vec<(SessionRef, String)>,

    /// The only group the overview lists; none for all.
    group: Option<Group>,
    /// When something may have changed that stands in the overview.
    changed: Option<Instant>,
    /// The subagents of the sessions whose list was on show.
    crews: HashMap<SessionRef, Crew>,
    /// The pages whose web views the app has.
    pages: HashSet<u64>,
    /// The number the last one got.
    pages_so_far: u64,
    /// What is served for a session, as its machine said last.
    served: HashMap<SessionRef, Vec<Page>>,
    /// The conversations on show for which that was asked.
    looked: HashSet<SessionRef>,
    /// Where the message to an agent goes on behind the address of the page it was
    /// last told of.
    told_at: u32,

    /// Whether the user wants a session as a conversation.
    chats: HashMap<SessionRef, bool>,
    /// The shell that belongs to a session, for `terminal.toggle`.
    shells: HashMap<SessionRef, SessionRef>,
    /// Sessions on their way.
    starts: Vec<Start>,
    /// The sessions the user was in, the last one first.
    recent: Vec<SessionRef>,
    /// The windows the user was in, the last one first.
    visited: Vec<WindowId>,
    /// A window that was split off for what is chosen now, and how the windows
    /// stood before.
    unsplit: Option<(WindowId, Layout)>,
    /// What the user has marked, by the letter.
    places: BTreeMap<char, Spot>,
    /// How many tabs there is room for, and the first one on show.
    tabs_room: Option<usize>,
    first_tab: usize,
    /// What the harnesses of each machine kept, the one used last first.
    conversations: HashMap<String, Vec<Conversation>>,
    /// What ended, the last one first, to open again.
    ended: VecDeque<Ended>,
    /// The agents there were when the app was closed, until their machine has
    /// said which are left.
    known: Vec<Ended>,
    /// Opened a moment ago; their machine need not list them yet.
    fresh: HashSet<SessionRef>,
    /// Sessions the user ended here, until their machine lists them no more.
    closing: HashMap<SessionRef, Closing>,
    /// The number of the last command that ended some.
    batch: u32,
    /// They are to open again as soon as they have ended.
    undoes: bool,
    /// The machine and the working tree of a session that did not start, for
    /// the next one.
    refused: Option<(String, NewWorktree)>,
    /// The harness started last.
    harness: Option<String>,
    memory: Memory,
    /// The window that had the keyboard when the last call ended.
    focused: WindowId,

    /// What is written to each agent and not sent.
    drafts: HashMap<SessionRef, Draft>,
    /// What was sent to each of them and its conversation does not have yet.
    posted: HashMap<SessionRef, Vec<Posted>>,
    /// Written for sessions that did not start, the last one last, for the
    /// next ones.
    spare: Vec<Draft>,
    agent_commands: HashMap<SessionRef, Vec<AgentCommand>>,
    /// What can be added, as the app found it.
    nearby: Vec<Nearby>,
    ssh_hosts: Vec<SshHost>,
    adding: Option<Adding>,
    /// The number of the last invitation or machine that was asked for.
    requested: u32,
    /// Machines that want in and to where, at most one for each hub, the
    /// first one on show.
    joining: Vec<(String, JoinRequest)>,
    circle: Circle,
    /// The machines the user has just added, until they can be given to the
    /// other devices: by [`Machine::machine_id`].
    added: Vec<String>,
    /// What came with the user's other devices, as the message in the status
    /// line says.
    came: Option<Came>,
    /// What the user is asked and told about the devices, the first one on
    /// show.
    asked: VecDeque<Asked>,
    /// The card about the devices that is on show and came up by itself.
    card: Option<Seen<Card>>,
    /// The questions of agents on show, by the window and their
    /// [`Terminal::number`].
    questions: HashMap<WindowId, Seen<u64>>,
    /// The one of them that has the keyboard.
    question_here: Option<Seen<(WindowId, u64)>>,
    /// The number the last one got.
    questions_so_far: u64,
    last_key: Option<Instant>,
    /// A key that means nothing on the card with the keyboard was typed: until
    /// the user pauses, none does.
    mistyped: Option<Instant>,
    /// Files that are called nearly as what the line that is run names.
    near_files: Vec<String>,
    /// How often `<Esc>` was pressed in a row.
    escapes: u32,
    /// Keys typed in Insert mode that may be the beginning of a map.
    begun: Option<(Vec<Key>, Instant)>,
    /// When `q` led back to a live shell.
    left_shell: Option<Instant>,
    /// When text was last typed in a composer: a question that comes up
    /// meanwhile must not take it for an answer.
    typed_at: Option<Instant>,
    /// The window whose conversation something was just copied from.
    copied: Option<(WindowId, Instant)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Content {
    #[default]
    Empty,
    /// Its terminal, or its conversation too: see [`Desk::is_chat`].
    Session(SessionRef),
    /// Every other view.
    Text(View),
}

impl Content {
    fn session(&self) -> Option<&SessionRef> {
        match self {
            Self::Session(session)
            | Self::Text(
                View::Files { session, .. }
                | View::File { session, .. }
                | View::Diff { session, .. }
                | View::Execution { session }
                | View::Subagents { session }
                | View::Subagent { session, .. }
                | View::Page { session, .. },
            ) => Some(session),
            _ => None,
        }
    }

    /// The session whose steps it shows.
    fn steps_of(&self) -> Option<&SessionRef> {
        match self {
            Self::Text(View::Execution { session }) => Some(session),
            _ => None,
        }
    }

    /// The conversation it shows, or whose steps it shows.
    fn conversation(&self) -> Option<Cow<'_, SessionRef>> {
        match self {
            Self::Session(session) | Self::Text(View::Execution { session }) => {
                Some(Cow::Borrowed(session))
            }
            Self::Text(View::Subagent { session, id }) => Some(Cow::Owned(session.subagent(id))),
            _ => None,
        }
    }

    /// The app hands in its lines, or the desk writes them.
    fn has_lines(&self) -> bool {
        matches!(self, Self::Text(view) if !matches!(view, View::Page { .. }))
            && self.conversation().is_none()
    }

    /// The app hands them in.
    fn is_loaded(&self) -> bool {
        let is_own = matches!(
            self,
            Self::Text(View::Help | View::Overview | View::Subagents { .. })
        );
        self.has_lines() && !is_own
    }
}

/// Where the cursor goes when a text arrives.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Land {
    /// From 0.
    Line(u32),
    /// On the line that opens this: where the user came from.
    On(Target),
    /// Where it was when the user left.
    Back(InText),
}

impl Land {
    /// On a line as people number them.
    fn at(number: u32) -> Self {
        Self::Line(number.saturating_sub(1))
    }

    /// Puts the cursor there in a text that has just come.
    fn put(self, text: &mut Reader, rows: u32) {
        let (line, column) = match self {
            Self::Line(line) => (line, 0),
            Self::On(target) => {
                match text.find_line(|line| line.target.as_ref() == Some(&target)) {
                    Some(line) => (line, 0),
                    None => return,
                }
            }
            Self::Back(InText { cursor, top, on }) => {
                let same = on.and_then(|target| text.nearest(cursor.line, &target));
                let line = same.unwrap_or(cursor.line);
                text.set_view((top + line).saturating_sub(cursor.line), rows);
                (line, cursor.column)
            }
        };
        text.go_to(Position { line, column });
    }
}

/// A window, apart from where it stands.
#[derive(Debug, Clone, Default)]
struct Pane {
    content: Content,
    /// What a file of a message is called, whose path says nothing.
    name: Option<String>,
    jumps: Jumps,
    /// It was just split off, for something that is still to be chosen.
    split: bool,
    /// What the session was called while an agent ran in it, to say what
    /// has ended.
    agent: Option<String>,
    /// A session is on its way here: its [`Start::window`].
    starting: Option<WindowId>,
    /// So is a text the app was asked for.
    awaits: bool,
    problem: Option<String>,
    /// The session that ended here, which `problem` offers to open again.
    was: Option<SessionRef>,
    /// What stood here before a session was started, in case it fails.
    before: Option<Box<Pane>>,
    /// It was named in the line, and goes again if it is not there.
    tried: Option<Tried>,
    /// The messages of a conversation have the keyboard, not the terminal
    /// below them.
    reading: bool,
    /// A terminal's text is on show, for a cursor to move through.
    frozen: bool,
    /// What is to be done with that text once it is here.
    begun: Vec<Begun>,
    text: Option<Reader>,
    /// Which keys a list of them has.
    listing: Listing,
    /// How many cells the list of keys, the overview or the subagents were
    /// written for.
    cells: Option<usize>,
    /// When the overview was written.
    written: Option<Instant>,
    /// When a diagnosis was asked for last.
    asked: Option<Instant>,
    /// The lines of a diagnosis as they came: some are wrapped to be read.
    told: Vec<String>,
    land: Option<Land>,
    /// The cursor's block in a conversation; none for the last one, also
    /// when more follow.
    block: Option<u64>,
    /// The step of it the cursor is on.
    step: Option<u64>,
    /// What the pointer selected in a conversation.
    selected: Option<String>,
    unfolded: Vec<u64>,
    /// Steps whose input and output are on show.
    opened: Vec<u64>,
    /// Those of them that show all lines.
    whole: Vec<u64>,
    /// `j` or `k` scrolled on from the end of some steps: the cursor stays on
    /// that one until the scrolling leaves them.
    leaving: bool,
    /// How many lines fit, once the app said so.
    rows: Option<u32>,
    /// The title of the agent that was started here.
    harness: Option<String>,
    /// The text in the agent's own field was taken into the composer, or
    /// there was none.
    adopted: bool,
    /// The user opened the agent's own screen; and pressed `<Esc>` in it
    /// last.
    dialog: bool,
    escaped: bool,
    /// The user wants the agent's own dialog rather than the question card.
    by_hand: bool,
    /// What there is of a page, with [`View::Page`].
    page: Option<Shows>,
    /// The page is as wide as a phone.
    phone: bool,
}

/// Where the cursor is in a conversation, and what is unfolded there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    block: Option<u64>,
    step: Option<u64>,
    unfolded: Vec<u64>,
}

impl Pane {
    fn place(&self) -> Place {
        Place {
            block: self.block,
            step: self.step,
            unfolded: self.unfolded.clone(),
        }
    }

    fn go_back_to(&mut self, place: Place) {
        self.block = place.block;
        self.step = place.step;
        self.unfolded = place.unfolded;
    }

    fn showing(content: Content) -> Self {
        Self {
            content,
            ..Self::default()
        }
    }
}

/// What is known of a session's terminal beside its content.
#[derive(Debug, Default)]
struct Terminal {
    /// Who reads what is typed, as the hub said last.
    said: Option<Typing>,
    /// A key that leads into Insert mode was passed on; the hub has not
    /// said so yet.
    assumed: Option<Instant>,
    commands: Commands,
    /// The user left it for Normal mode, and finds it so whatever he did
    /// meanwhile: nothing is typed into it until he says so.
    normal: bool,
    info: TerminalInfo,
    /// Since when the agent shows no place to write, though it does not
    /// work; and whether that lasts.
    blank_since: Option<Instant>,
    blank: bool,
    /// The agent wants to know something, as far as its screen tells.
    asks: bool,
    /// The hub says that it waits for an answer, which may come later than
    /// its dialog.
    blocked: bool,
    /// The question was asked for; and when it is to be asked for again.
    asked: bool,
    ask_again: Option<Instant>,
    /// The question answered last, by its `seen`, until it is known what
    /// follows; and how often that was asked for.
    answered: Option<String>,
    tries: u32,
    /// Its answer is on its way.
    awaited: bool,
    /// How often the hub was asked and has not said yet.
    unsaid: u32,
    /// When a question was answered last.
    replied: Option<Instant>,
    /// Since when the agent waits, while its question may still come: until
    /// then nothing is said of its own screen.
    may_ask: Option<Instant>,
    /// The user sent the agent a command, or was in its screen, which may lead
    /// to another one.
    commanded: Option<Instant>,
    /// What the agent shows of its own is what the user wants to see.
    wanted: bool,
    question: Option<Question>,
    /// Tells it from the one before, unless only an answer of a list was ticked.
    number: u64,
    /// The user went from the text he writes to it.
    led: bool,
    chosen: u32,
    /// Where not all of it is here: the offer to show it is chosen, and no
    /// answer.
    whole: bool,
    /// Whether the end of what it is about was on show; none until the app has
    /// laid it out.
    read: Option<bool>,
    /// The user writes his own words for the chosen answer.
    writing: bool,
    /// Those words, also while he looks at the other answers.
    own: Option<Box<Draft>>,
    /// When text was last typed into the terminal itself.
    keyed: Option<Instant>,
    /// A dialog came up meanwhile, and the rest of that text is kept from it;
    /// when the last of it was typed.
    kept: Option<Instant>,
}

/// A session on its way.
#[derive(Debug)]
struct Start {
    /// Where it was started, which no other start has. The window may be gone.
    window: WindowId,
    machine: String,
    /// The session whose shell it will be.
    parent: Option<SessionRef>,
    /// What is written to the agent before it is there.
    draft: Option<Draft>,
    /// What it opens again.
    ended: Option<Ended>,
    /// The working tree it was to get.
    worktree: Option<NewWorktree>,
    /// The command line a shell runs once it is there.
    runs: Option<String>,
}

#[derive(Debug)]
struct Sidebar {
    visible: bool,
    focused: bool,
    cursor: Option<SessionRef>,
    /// The other end of what is selected.
    anchor: Option<SessionRef>,
    filter: String,
}

/// What stands over the windows, with a native field mostly.
#[derive(Debug)]
enum Over {
    Prompt(Prompt),
    Picker(Box<Picker>),
    /// The code for another device; it has no field.
    Invite(Box<Invite>),
    /// What becomes of a session's working tree; it has none either.
    End(Ending),
}

#[derive(Debug)]
struct Prompt {
    asks: Asks,
    text: String,
}

#[derive(Debug)]
enum Asks {
    Search {
        back: bool,
        /// Where the cursor was, in a text or in a conversation.
        from: Position,
        place: Place,
        before: Option<Search>,
    },
    /// The sidebar's filter, with what it was before.
    Filter {
        before: String,
    },
    Name(SessionRef),
    /// The name of the current tab.
    Tab,
    /// What the user says to a quote, both for the message to this agent.
    Comment {
        to: SessionRef,
        quote: String,
    },
}

/// What [`Desk::save`] writes.
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    layout: Layout,
    panes: BTreeMap<WindowId, SavedPane>,
    chats: Vec<(SessionRef, bool)>,
    shells: Vec<(SessionRef, SessionRef)>,
    recent: Vec<SessionRef>,
    harness: Option<String>,
    #[serde(default)]
    memory: Memory,
    sidebar: bool,
    #[serde(default)]
    drafts: Vec<(SessionRef, SavedDraft)>,
    #[serde(default)]
    ended: VecDeque<Ended>,
    #[serde(default)]
    known: Vec<Ended>,
    #[serde(default)]
    places: BTreeMap<char, Spot>,
    #[serde(default)]
    told: BTreeMap<String, u64>,
    /// None of versions before 0.1.13.
    #[serde(default)]
    numbers: Option<Numbers>,
}

#[derive(Default, Serialize, Deserialize)]
struct SavedPane {
    content: Content,
    #[serde(default)]
    name: Option<String>,
    /// The session a text stood over, which was all the way back there was
    /// before there were `jumps`.
    #[serde(default, skip_serializing)]
    under: Option<SessionRef>,
    agent: Option<String>,
    #[serde(default)]
    jumps: Option<Jumps>,
    /// Where it is on show now.
    #[serde(default)]
    place: Option<Spot>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    phone: bool,
}

const SAVED_VERSION: u32 = 1;

impl Desk {
    /// With the tabs and windows [`save`](Self::save) wrote, or one empty
    /// window.
    pub fn new(saved: Option<&str>) -> Self {
        let is_new = saved.is_none();
        let saved = saved
            .and_then(|saved| serde_json::from_str::<Saved>(saved).ok())
            .filter(|saved| saved.version == SAVED_VERSION && saved.layout.is_sound())
            .unwrap_or_else(|| Saved {
                version: SAVED_VERSION,
                layout: Layout::default(),
                panes: BTreeMap::new(),
                chats: Vec::new(),
                shells: Vec::new(),
                recent: Vec::new(),
                harness: None,
                memory: Memory::default(),
                sidebar: true,
                drafts: Vec::new(),
                ended: VecDeque::new(),
                known: Vec::new(),
                places: BTreeMap::new(),
                told: BTreeMap::new(),
                numbers: None,
            });
        let Saved {
            layout, mut panes, ..
        } = saved;
        let panes = (0..layout.tab_count())
            .flat_map(|tab| layout.windows_of(tab))
            .map(|window| {
                let saved = panes.remove(&window).unwrap_or_default();
                let over = || saved.under.map(Jumps::over).unwrap_or_default();
                let pane = Pane {
                    content: saved.content,
                    name: saved.name,
                    jumps: saved.jumps.unwrap_or_else(over),
                    land: saved.place.and_then(Spot::land),
                    agent: saved.agent,
                    phone: saved.phone,
                    ..Pane::default()
                };
                (window, pane)
            })
            .collect();
        let batch = Ended::last_batch(&saved.ended);
        let mut desk = Self {
            focused: layout.focus(),
            layout,
            panes,
            is_new,
            config: Config::default(),
            written: Written::default(),
            preview: None,
            themes: Themes::default(),
            imports: None,
            wanted_import: None,
            importing: None,
            imported: None,
            usual_font: UsualFont::default(),
            config_file: String::new(),
            keymap: Keymap::default(),
            mapped: Vec::new(),
            commanded: Vec::new(),
            deep: 0,
            told: saved.told,
            unnumbered: saved.numbers.is_none().then(Vec::new),
            numbers: saved.numbers.unwrap_or_default(),
            japanese: false,
            machines: Vec::new(),
            start_options: HashMap::new(),
            terminals: HashMap::new(),
            blocks: HashMap::new(),
            details: HashMap::new(),
            mac: cfg!(target_os = "macos"),
            sidebar: Sidebar {
                visible: saved.sidebar,
                focused: false,
                cursor: None,
                anchor: None,
                filter: String::new(),
            },
            over: None,
            sequence: None,
            resizing: None,
            hold: None,
            search: None,
            marks: false,
            message: None,
            message_stays: false,
            wanted: Vec::new(),
            running: None,
            running_line: None,
            meant: None,
            works_in: None,
            lost: None,
            cut_off: None,
            confirm: None,
            came_up: None,
            asks: 0,
            find_since: None,
            history: Vec::new(),
            errands: Vec::new(),
            group: None,
            changed: None,
            crews: HashMap::new(),
            pages: HashSet::new(),
            pages_so_far: 0,
            served: HashMap::new(),
            looked: HashSet::new(),
            told_at: 0,
            chats: saved.chats.into_iter().collect(),
            shells: saved.shells.into_iter().collect(),
            starts: Vec::new(),
            recent: saved.recent,
            visited: Vec::new(),
            unsplit: None,
            places: saved.places,
            tabs_room: None,
            first_tab: 0,
            conversations: HashMap::new(),
            ended: saved.ended,
            known: saved.known,
            fresh: HashSet::new(),
            closing: HashMap::new(),
            batch,
            undoes: false,
            refused: None,
            harness: saved.harness,
            memory: saved.memory,
            drafts: saved
                .drafts
                .into_iter()
                .map(|(session, draft)| (session, draft.into()))
                .collect(),
            posted: HashMap::new(),
            spare: Vec::new(),
            agent_commands: HashMap::new(),
            nearby: Vec::new(),
            ssh_hosts: Vec::new(),
            adding: None,
            requested: 0,
            joining: Vec::new(),
            circle: Circle::default(),
            added: Vec::new(),
            came: None,
            asked: VecDeque::new(),
            card: None,
            questions: HashMap::new(),
            question_here: None,
            questions_so_far: 0,
            last_key: None,
            mistyped: None,
            near_files: Vec::new(),
            escapes: 0,
            begun: None,
            left_shell: None,
            typed_at: None,
            copied: None,
        };
        desk.map_keys();
        desk
    }

    /// The tabs and windows, to open with the next time.
    pub fn save(&self) -> String {
        let panes = self.panes.iter().map(|(window, pane)| {
            // A session that never started leaves what was there before.
            let pane = pane.before.as_deref().unwrap_or(pane);
            let info = pane
                .content
                .session()
                .and_then(|session| self.info(session));
            let saved = SavedPane {
                content: pane.content.clone(),
                name: pane.name.clone(),
                under: None,
                agent: info.map_or_else(|| pane.agent.clone(), agent_label),
                jumps: Some(pane.jumps.clone()),
                place: pane.content.has_lines().then(|| pane.spot()),
                phone: pane.phone,
            };
            (*window, saved)
        });
        let pairs = |pairs: &HashMap<SessionRef, SessionRef>| {
            let mut pairs: Vec<_> = pairs
                .iter()
                .map(|(of, shell)| (of.clone(), shell.clone()))
                .collect();
            pairs.sort_by(|(a, _), (b, _)| (&a.machine, &a.session).cmp(&(&b.machine, &b.session)));
            pairs
        };
        let mut chats: Vec<_> = self
            .chats
            .iter()
            .map(|(session, chat)| (session.clone(), *chat))
            .collect();
        chats.sort_by(|(a, _), (b, _)| (&a.machine, &a.session).cmp(&(&b.machine, &b.session)));
        let written = self.drafts.keys().chain(self.posted.keys());
        let mut written: Vec<&SessionRef> = written.collect();
        written.sort_unstable_by_key(|session| (&session.machine, &session.session));
        written.dedup();
        let drafts = written.into_iter();
        let drafts = drafts.filter_map(|session| Some((session.clone(), self.kept(session)?)));
        let saved = Saved {
            version: SAVED_VERSION,
            layout: self.layout.clone(),
            panes: panes.collect(),
            chats,
            shells: pairs(&self.shells),
            recent: self.recent.clone(),
            harness: self.harness.clone(),
            memory: self.memory.clone(),
            sidebar: self.sidebar.visible,
            drafts: drafts.collect(),
            ended: self.ended.clone(),
            known: self.known(),
            places: self.places.clone(),
            told: self.told.clone(),
            numbers: Some(self.numbers.clone()),
        };
        serde_json::to_string(&saved).expect("the layout is plain data")
    }

    fn map_keys(&mut self) {
        self.keymap = Keymap::new(&self.config, &self.mapped, self.mac);
        self.sequence = None;
        self.write_help();
    }

    /// The keys are Vim's, and not the standard ones.
    fn is_vim(&self) -> bool {
        self.config.options.keyboard == Keyboard::Vim
    }

    fn signs(&self) -> Signs {
        Signs {
            mac: self.mac,
            words: !self.is_vim(),
        }
    }

    /// How keys are drawn: as on a Mac, or as elsewhere.
    pub fn set_symbols(&mut self, mac: bool) {
        self.mac = mac;
        self.map_keys();
    }

    /// Titles and messages in Japanese rather than English.
    pub fn set_japanese(&mut self, japanese: bool) {
        self.japanese = japanese;
        self.write_help();
        self.refresh_picker();
    }

    /// The space for the windows, and a character's size in the terminals,
    /// in points: a window grows and shrinks by characters.
    pub fn set_area(&mut self, width: f64, height: f64, cell_width: f64, cell_height: f64) {
        self.layout.set_space(Space {
            width: width.max(1.0),
            height: height.max(1.0),
            cell_width: cell_width.max(1.0),
            cell_height: cell_height.max(1.0),
        });
        self.tidy();
    }

    // ── What the app knows ─────────────────────────────────────────────

    /// The paired machines and their sessions, whenever something in them
    /// changed. Windows whose session has ended show what was there before,
    /// or become empty; texts of a machine that has just connected are asked
    /// for.
    pub fn set_machines(&mut self, machines: Vec<Machine>) -> Response {
        let mut out = Vec::new();
        let here = self.session_here();
        let in_list = self.sidebar.focused || self.in_overview();
        let listed = self.listed_refs();
        let typed = self.typing_shown().is_some();
        let before = std::mem::replace(&mut self.machines, machines);
        for machine in &before {
            match self.machine(&machine.id).map(|now| now.connected) {
                Some(true) => {}
                Some(false) => self.renumbered(|session| session.machine == machine.id),
                None => self.give_back_all(&machine.id),
            }
        }
        self.machines_changed(&before);
        self.remember_ended(&before);
        self.changed = Some(Instant::now());
        let all = |machines: &[Machine]| {
            let sessions = machines.iter().flat_map(|machine| {
                let sessions = machine.sessions.iter();
                sessions.map(|info| SessionRef::of(machine, info))
            });
            sessions.collect::<Vec<_>>()
        };
        if all(&before) != all(&self.machines) {
            // Nothing leads to a session that is gone.
            self.renew_overview();
        }
        self.fresh
            .retain(|session| info_in(&self.machines, session).is_none());
        for pane in self.panes.values_mut() {
            let Some(session) = pane.content.session() else {
                continue;
            };
            let now = info_in(&self.machines, session);
            if let Some(info) = now.or_else(|| info_in(&before, session)) {
                pane.agent = agent_label(info);
            }
        }
        let gone = |session: &SessionRef| -> bool {
            match self.machines.iter().find(|m| m.id == session.machine) {
                Some(machine) => {
                    machine.connected
                        && !self.fresh.contains(session)
                        && machine.sessions.iter().all(|s| s.id != session.main())
                }
                // It was unpaired, if it was there at all.
                None => before.iter().any(|m| m.id == session.machine),
            }
        };
        self.terminals.retain(|session, _| !gone(session));
        self.blocks.retain(|session, _| !gone(session));
        self.details.retain(|session, _| !gone(session));
        self.crews.retain(|session, _| !gone(session));
        self.served.retain(|session, _| !gone(session));
        self.chats.retain(|session, _| !gone(session));
        // A machine that is switched off here may come back.
        self.drafts.retain(|session, draft| {
            let is_away = self.machines.iter().all(|m| m.id != session.machine);
            !gone(session) || is_away && !draft.is_empty()
        });
        self.posted.retain(|session, _| !gone(session));
        self.agent_commands.retain(|session, _| !gone(session));
        // A window that was opened for the shell of a session goes with it.
        let hung: Vec<SessionRef> = self
            .shells
            .values()
            .filter(|shell| gone(shell))
            .cloned()
            .collect();
        self.shells
            .retain(|session, shell| !gone(session) && !gone(shell));
        self.recent.retain(|session| !gone(session));
        self.confirm.take_if(|(session, _)| gone(session));

        // What can be opened again is waited for.
        let starts = self.starts.iter().filter_map(|start| start.ended.as_ref());
        let ended: Vec<_> = self.ended.iter().chain(starts).collect();
        let stays =
            |session: &SessionRef| !gone(session) || ended.iter().any(|ended| ended.is(session));
        for pane in self.panes.values_mut() {
            pane.jumps.retain(stays);
        }
        self.places
            .retain(|_, spot| spot.content.session().is_none_or(stays));
        // Also those of a machine that is switched off here.
        self.numbers.retain(|session| {
            stays(session) || self.machines.iter().all(|m| m.id != session.machine)
        });

        let mut ended = Vec::new();
        let focus = self.layout.focus();
        let closed: HashSet<SessionRef> =
            self.closing.keys().filter(|s| gone(s)).cloned().collect();
        self.closing.retain(|session, _| !closed.contains(session));
        for (window, pane) in &mut self.panes {
            pane.before
                .take_if(|before| before.content.session().is_some_and(gone));
            let Some(session) = pane.content.session().filter(|session| gone(session)) else {
                continue;
            };
            let by_user = closed.contains(session);
            // A text that was read before its session ended stays, unless the
            // user ended that from here.
            let is_here = *window == focus && by_user;
            if pane.text.is_none() || pane.frozen || is_here {
                let name = info_in(&before, session).map(label);
                ended.push((*window, by_user, name));
            }
        }
        let is_gone = here.as_ref().is_some_and(gone);
        self.number_sessions();
        ended.sort_unstable_by_key(|(window, ..)| *window);
        for (window, by_user, name) in ended {
            let session = self.panes[&window].content.session();
            let is_hung = session.is_some_and(|session| hung.contains(session));
            self.ended(window, by_user, is_hung, name, &mut out);
        }
        // In a list one goes on with the next; elsewhere it came by itself.
        if is_gone && !(in_list && here.is_some_and(|here| closed.contains(&here))) {
            self.came_up = Some(Instant::now());
        }
        let mut listed = listed.iter();
        let cursor = listed.position(|session| Some(session) == self.sidebar.cursor.as_ref());
        self.keep_sidebar_cursor(cursor.unwrap_or(0));

        let connected: Vec<&str> = self
            .machines
            .iter()
            .filter(|machine| machine.connected)
            .filter(|machine| {
                before
                    .iter()
                    .all(|old| old.id != machine.id || !old.connected)
            })
            .map(|machine| machine.id.as_str())
            .collect();
        let mut unread: Vec<_> = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.text.is_none() && pane.content.is_loaded())
            .filter_map(
                |(window, pane)| match (&pane.content, pane.content.session()) {
                    (Content::Text(view), Some(session))
                        if connected.contains(&session.machine.as_str()) =>
                    {
                        Some(Effect::Load {
                            window: *window,
                            view: view.clone(),
                        })
                    }
                    _ => None,
                },
            )
            .collect();
        for effect in &unread {
            if let Effect::Load { window, .. } = effect
                && let Some(pane) = self.panes.get_mut(window)
            {
                pane.problem = None;
            }
        }
        unread.sort_by_key(|effect| match effect {
            Effect::Load { window, .. } => *window,
            _ => 0,
        });
        out.append(&mut unread);
        for (session, terminal) in &mut self.terminals {
            // The answer was lost with the connection.
            if terminal.question.is_none() && connected.contains(&session.machine.as_str()) {
                terminal.asked = false;
            }
        }
        for (session, crew) in &mut self.crews {
            if connected.contains(&session.machine.as_str()) {
                crew.connected();
            }
        }
        self.drop_joining();
        // What they ask is told in the sidebar, whether they are open or not.
        let waiting: Vec<_> = self
            .sessions()
            .filter(|(_, info)| info.status == Status::Blocked && info.agent.is_some())
            .map(|(machine, info)| SessionRef::of(machine, info))
            .collect();
        for session in waiting {
            self.terminals.entry(session).or_default();
        }
        let sessions: Vec<_> = self.terminals.keys().cloned().collect();
        for session in sessions {
            self.watch_agent(&session);
        }
        self.settle_popup(&mut out);
        self.settle_ending();
        self.refresh_picker();
        if self.undoes && !self.is_ending() {
            self.reopen(&mut out);
        }
        self.settle_lost();
        if typed && self.typing_shown().is_none() {
            self.cut_off = Some(Instant::now());
        }
        self.respond(true, out)
    }

    /// The session of a window has ended. What was there before comes back when
    /// the user ended it, or it was a shell; else the window says so.
    fn ended(
        &mut self,
        window: WindowId,
        by_user: bool,
        is_hung: bool,
        name: Option<String>,
        out: &mut Vec<Effect>,
    ) {
        let Some(pane) = self.panes.get(&window) else {
            return;
        };
        let agent = pane.agent.clone();
        let is_own = matches!(pane.content, Content::Session(_));
        let was = pane.content.session().cloned();
        let comes_back = by_user || agent.is_none() || !is_own;
        if comes_back && self.step_back(window, out) {
            return;
        }
        if is_hung || !by_user && (agent.is_none() || !is_own) {
            return self.close_window(window);
        }
        let ended = self.ended.iter().find(|ended| {
            let was = was.as_ref();
            was.is_some_and(|was| ended.is(was))
        });
        let name = name.or(agent).unwrap_or_default();
        let problem = self.has_ended(&name, ended);
        let was = was.filter(|_| ended.is_some());
        if let Some(pane) = self.panes.get_mut(&window) {
            *pane = Pane {
                problem: Some(problem),
                was,
                rows: pane.rows,
                awaits: pane.awaits,
                jumps: std::mem::take(&mut pane.jumps),
                ..Pane::default()
            };
        }
    }

    /// Answers [`crate::Effect::ListConversations`].
    pub fn set_conversations(&mut self, machine: &str, conversations: Vec<Conversation>) {
        self.conversations.insert(machine.into(), conversations);
        self.refresh_picker();
    }

    /// How many tabs the bar has room for, each wide enough to be read, with
    /// what stands at its ends when there are more.
    pub fn set_tabs_room(&mut self, count: u32) {
        self.tabs_room = Some(count.max(1) as usize);
        self.fit_tabs();
    }

    pub fn set_start_options(&mut self, machine: &str, options: StartOptions) {
        self.start_options.insert(machine.into(), options);
        self.start_options_changed(machine);
    }

    /// Answers [`crate::Effect::ListFolders`]: the folders in `path`.
    pub fn set_folders(&mut self, machine: &str, path: &str, folders: Vec<ListedFolder>) {
        self.folders_listed(machine, path, folders);
    }

    /// Answers [`crate::Effect::FindFolders`], with none when it failed.
    pub fn set_found_folders(&mut self, ask: u32, found: Option<FoundFolders>) -> Response {
        if ask == self.asks {
            self.folders_found(found.unwrap_or_default());
        }
        self.respond(true, Vec::new())
    }

    /// Answers [`crate::Effect::Find`].
    pub fn set_found(&mut self, ask: u32, found: Vec<Found>) {
        if ask == self.asks {
            self.found(found);
        }
    }

    /// Where a window's text stands on the screen: the first line on show and
    /// how many whole lines fit. To be told after the window was laid out and
    /// after the wheel scrolled it; the cursor is taken along when it would
    /// leave the view. Until then a line counts as high as a terminal's.
    pub fn set_view(&mut self, window: WindowId, top: u32, rows: u32) {
        if let Some(pane) = self.panes.get_mut(&window) {
            pane.rows = Some(rows);
            if let Some(text) = &mut pane.text {
                text.set_view(top, rows);
            }
        }
    }

    /// What a session's terminal shows changed, or who reads what is typed.
    /// Settles whose the held keys are.
    pub fn set_terminal(&mut self, session: &SessionRef, info: TerminalInfo) -> Response {
        let mut out = Vec::new();
        self.terminal_said(session, info, &mut out);
        self.watch_agent(session);
        self.settle_popup(&mut out);
        self.respond(true, out)
    }

    /// Answers [`crate::Effect::Load`] and [`crate::Effect::Freeze`]. A window
    /// that got another view since has another number too, so that this comes
    /// to nothing then.
    pub fn set_text(&mut self, window: WindowId, text: Text) -> Response {
        let mut out = Vec::new();
        self.text_came(window, text);
        if window == self.layout.focus() {
            self.go_on_reading(&mut out);
        }
        self.respond(true, out)
    }

    fn text_came(&mut self, window: WindowId, text: Text) {
        let rows = self.rows(window);
        let Some(pane) = self.panes.get_mut(&window) else {
            return;
        };
        pane.awaits = false;
        if let Content::Text(View::Diagnosis { .. }) = pane.content {
            return self.diagnosed(window, text);
        }
        match &pane.content {
            Content::Session(_) if pane.frozen => pane.text = Some(Reader::at_end(text, rows)),
            content if content.has_lines() => {
                let mut reader = Reader::new(text, rows);
                if let Some(land) = pane.land.take() {
                    land.put(&mut reader, rows);
                } else if let Some(old) = &pane.text
                    && let Some(cursor) = old.cursor()
                {
                    // It was loaded again: the user stays where he was.
                    reader.set_view(old.top(), rows);
                    reader.go_to(cursor);
                }
                pane.text = Some(reader);
                pane.problem = None;
                (pane.before, pane.tried) = (None, None);
            }
            // The user went on before it came.
            _ => {}
        }
    }

    /// The conversation of a session, whichever windows show it: as
    /// [`View::Session`] with `chat`, or [`View::Execution`]. The first `same`
    /// blocks are as they were handed in last, `blocks` all that follow: of a
    /// long conversation only the end changes.
    pub fn set_blocks(&mut self, session: &SessionRef, same: u32, blocks: Vec<Block>) -> Response {
        let mut out = Vec::new();
        self.blocks_said(session, same as usize, blocks, &mut out);
        self.respond(true, out)
    }

    /// Answers [`crate::Effect::LoadStep`], with none when it could not be
    /// read.
    pub fn set_step_detail(&mut self, session: &SessionRef, seq: u64, detail: Option<StepDetail>) {
        self.step_read(session, seq, detail);
    }

    /// What went into a step and what came out, once it was read; to draw
    /// below the steps in [`crate::Window::opened`].
    pub fn step_detail(&self, session: &SessionRef, seq: u64) -> Option<&StepDetail> {
        self.details.get(session)?.get(&seq)
    }

    /// The block in the middle of the window's conversation, or the step when
    /// its steps are on show, after the wheel scrolled it, or
    /// [`crate::Effect::Scroll`] by lines or pages: the cursor follows. Not
    /// after `Top`, `Bottom` and [`crate::Effect::Reveal`], where the cursor
    /// went ahead.
    pub fn scrolled(&mut self, window: WindowId, seq: u64) {
        self.talk_scrolled(window, seq);
    }

    /// Answers [`crate::Effect::Start`]: the window shows the session now.
    pub fn opened(&mut self, window: WindowId, session: SessionRef) {
        let Some(at) = self.starts.iter().position(|start| start.window == window) else {
            return;
        };
        let Start {
            parent,
            draft,
            runs,
            ended,
            ..
        } = self.starts.remove(at);
        if let Some(ended) = ended {
            self.is_again(&ended, &session);
        }
        if let Some(parent) = parent {
            self.shells.insert(parent, session.clone());
        }
        if let Some(draft) = draft {
            // What is not sent has to be seen, also where agents show their
            // terminals.
            if !draft.is_empty() && !self.config.options.chat {
                self.chats.insert(session.clone(), true);
            }
            self.drafts.insert(session.clone(), draft);
        }
        if let Some(line) = runs {
            self.errands.push((session.clone(), line));
        }
        if self.info(&session).is_none() {
            self.fresh.insert(session.clone());
        }
        self.numbers.give(session.clone());
        // The user may have gone on to something else there.
        if let Some(pane) = self.panes.get_mut(&window)
            && pane.starting.is_some()
        {
            *pane = Pane {
                rows: pane.rows,
                harness: pane.harness.take(),
                jumps: std::mem::take(&mut pane.jumps),
                ..Pane::showing(Content::Session(session))
            };
        }
        self.tidy();
    }

    /// The same when it did not start, and when what
    /// [`crate::Effect::Load`] asked for could not be loaded.
    pub fn failed(&mut self, window: WindowId, problem: &str) -> Response {
        let mut out = Vec::new();
        self.fail(window, problem, &mut out);
        self.respond(true, out)
    }

    fn fail(&mut self, window: WindowId, problem: &str, out: &mut Vec<Effect>) {
        if let Some(at) = self.starts.iter().position(|start| start.window == window) {
            let Start {
                draft,
                ended,
                worktree,
                machine,
                ..
            } = self.starts.remove(at);
            let was = ended.as_ref().map(|ended| ended.session().clone());
            self.keep_unsent(draft, ended);
            self.refused = worktree.map(|tree| (machine, tree));
            if let Some(was) = was {
                if let Some(pane) = self.panes.get_mut(&window) {
                    pane.was = Some(was.clone());
                }
                self.retry_later(was, window);
            }
        }
        if let Some(tried) = self
            .panes
            .get_mut(&window)
            .and_then(|pane| pane.tried.take())
        {
            return self.give_back(window, tried, problem, out);
        }
        if let Some(pane) = self.panes.get_mut(&window) {
            pane.awaits = false;
            if let Some(before) = pane.before.take() {
                *pane = *before;
            } else if pane.starting.is_some() || pane.text.is_none() && pane.content.has_lines() {
                pane.starting = None;
                pane.problem = Some(problem.into());
                pane.stay();
                return;
            }
        }
        self.say(problem, true);
    }

    /// The user goes on: what went wrong before is over.
    fn forget_error(&mut self) {
        self.message.take_if(|(message, _)| message.error);
    }

    /// Says something in the status line, e.g. that a command to the hub
    /// failed.
    pub fn say(&mut self, text: &str, error: bool) {
        let (text, keys) = uncapped(text);
        let message = Message {
            text,
            keys,
            error,
            command: String::new(),
        };
        self.message = Some((message, Instant::now()));
        self.message_stays = false;
    }

    /// Says what a command would do now, with its keys in place of `{keys}`; a
    /// click on it runs the command.
    fn propose(&mut self, command: &str, text: &str) {
        let keys = self.way_to(command);
        self.say(&text.replace("{keys}", &keys), false);
        if let Some((message, _)) = &mut self.message {
            message.command = command.into();
        }
    }

    // ── What the app draws ─────────────────────────────────────────────

    /// `count` lines from `first` of a window's text.
    pub fn lines(&self, window: WindowId, first: u32, count: u32) -> Vec<Line> {
        let search = self.search.as_ref().filter(|_| self.marks);
        let Some(pane) = self.panes.get(&window) else {
            return Vec::new();
        };
        let is_list = matches!(
            pane.content,
            Content::Text(View::Files { .. } | View::Overview | View::Subagents { .. })
        );
        let icon = |target: &Target| match target {
            Target::Folder { .. } => Some(icon::FOLDER.into()),
            Target::File { path, .. } => Some(icon::file(path).into()),
            Target::Session { session } => {
                let info = self.info(session)?;
                Some(icon::agent(info.agent.as_deref()))
            }
            Target::Subagent { id } => self.subagent_icon(pane.content.session()?, id),
            Target::Run { line } => Some(crate::command::find(line)?.icon()?.into()),
            Target::Save { .. } => Some("download".into()),
        };
        pane.text.as_ref().map_or_else(Vec::new, |text| {
            let mut lines = text.drawn(first, count, search, is_list, icon);
            if !self.options().text_numbers {
                for line in &mut lines {
                    // What a change did still stands there.
                    line.gutter.retain(|c| !c.is_ascii_digit() && c != ' ');
                }
            }
            lines
        })
    }

    /// Every command with its keys, for menus and settings.
    pub fn commands(&self) -> Vec<CommandInfo> {
        self.keymap.commands(self.japanese, self.signs())
    }

    /// How one does it, in a sentence: its keys, else its name in the `:` line, or
    /// in the list of all commands.
    fn way_to(&self, command: &str) -> String {
        if let Some(keys) = self.keys_said(command) {
            return keys;
        }
        if self.is_vim() {
            return self.line_for(command);
        }
        let title = crate::command::standard_title(command, self.japanese);
        let quoted = self.tr("“{}”", "「{}」");
        quoted.replace("{}", title.unwrap_or(command))
    }

    /// The same in a sentence.
    fn keys_said(&self, command: &str) -> Option<String> {
        self.keys_of(command).map(|keys| capped(&keys))
    }

    /// The first keys of a command in symbols.
    fn keys_of(&self, command: &str) -> Option<String> {
        let keys = self.keymap.bound(command);
        keys.first().map(|keys| symbols(keys, self.signs()))
    }

    // ── What everything here needs ─────────────────────────────────────

    fn tr<'a>(&self, english: &'a str, japanese: &'a str) -> &'a str {
        if self.japanese { japanese } else { english }
    }

    fn info(&self, session: &SessionRef) -> Option<&SessionInfo> {
        info_in(&self.machines, session)
    }

    fn machine(&self, id: &str) -> Option<&Machine> {
        self.machines.iter().find(|machine| machine.id == id)
    }

    /// The window with the keyboard. Every window of the layout has a pane.
    fn pane(&self) -> &Pane {
        &self.panes[&self.layout.focus()]
    }

    fn pane_mut(&mut self) -> &mut Pane {
        self.panes.entry(self.layout.focus()).or_default()
    }

    /// Whether the window shows its session as a conversation: the user
    /// wants it so, and the hub has one.
    fn is_chat(&self, pane: &Pane) -> bool {
        let Content::Session(session) = &pane.content else {
            return false;
        };
        let has_one = match self.info(session) {
            Some(info) => info.chat,
            // Its machine has not listed it yet.
            None => self.fresh.contains(session) && pane.harness.is_some(),
        };
        !pane.frozen
            && has_one
            && self
                .chats
                .get(session)
                .copied()
                .unwrap_or(self.config.options.chat)
    }

    /// How many lines of text a window has room for.
    fn rows(&self, window: WindowId) -> u32 {
        let by_frame = || {
            let frame = self.layout.frame(window).height;
            let head = if self.is_headed(window) { HEAD } else { 0.0 };
            ((frame - head) / self.layout.space().cell_height) as u32
        };
        self.panes
            .get(&window)
            .and_then(|pane| pane.rows)
            .unwrap_or_else(by_frame)
            .max(1)
    }

    /// Ends every call that may have changed something.
    fn respond(&mut self, consumed: bool, mut effects: Vec<Effect>) -> Response {
        self.ask_questions(&mut effects);
        self.send_waiting(&mut effects);
        self.run_errands(&mut effects);
        self.ask_subagents(&mut effects);
        self.settle_posted();
        self.ask_diagnosis(&mut effects);
        self.ask_served(&mut effects);
        self.do_wanted(&mut effects);
        self.reach_wanted(&mut effects);
        self.try_colors(&mut effects);
        self.take_back_split();
        self.load_pages(&mut effects);
        for effect in &effects {
            if let Effect::Load { window, .. } | Effect::Freeze { window } = effect
                && let Some(pane) = self.panes.get_mut(window)
            {
                pane.awaits = true;
            }
        }
        self.tidy();
        Response {
            consumed,
            effects,
            wait_ms: self.wait(),
        }
    }

    /// What follows from where the keyboard is now.
    fn tidy(&mut self) {
        self.take_back_split();
        self.watch_card();
        self.watch_questions();
        self.tidy_composers();
        if !self.sidebar.focused {
            self.sidebar.anchor = None;
        }
        let focus = self.layout.focus();
        let left = [
            (self.focused != focus).then_some(self.focused),
            self.sidebar.focused.then_some(focus),
        ];
        for window in left.into_iter().flatten() {
            if let Some(pane) = self.panes.get_mut(&window) {
                // What a shell runs is to be seen from elsewhere too.
                if pane.frozen {
                    pane.frozen = false;
                    pane.text = None;
                    pane.begun.clear();
                }
                if let Some(text) = &mut pane.text {
                    text.unselect();
                }
                pane.selected = None;
                pane.split &= window == focus;
            }
        }
        let pane = &self.panes[&focus];
        if pane.selected.is_some() && (!self.talks(pane) || self.part(pane) != crate::Part::Reading)
        {
            self.pane_mut().selected = None;
        }
        self.focused = focus;
        if self.visited.first() != Some(&focus) {
            self.visited
                .retain(|window| *window != focus && self.panes.contains_key(window));
            self.visited.insert(0, focus);
        }
        self.fit_tabs();
        if let Content::Session(session) = &self.panes[&focus].content
            && self.recent.first() != Some(session)
        {
            let session = session.clone();
            self.recent.retain(|other| *other != session);
            self.recent.insert(0, session);
        }
        for window in self.layout.windows_of(self.layout.current()) {
            let rows = self.rows(window);
            if let Some(pane) = self.panes.get_mut(&window)
                && pane.rows.is_none()
                && let Some(text) = &mut pane.text
            {
                text.set_view(text.top(), rows);
            }
        }
        self.fit_help();
        self.fit_overview();
        self.fit_subagents();
        self.fit_diagnosis();
    }
}

impl SessionRef {
    fn of(machine: &Machine, info: &SessionInfo) -> Self {
        Self {
            machine: machine.id.clone(),
            session: info.id.clone(),
        }
    }
}

fn info_in<'a>(machines: &'a [Machine], session: &SessionRef) -> Option<&'a SessionInfo> {
    machines
        .iter()
        .find(|machine| machine.id == session.machine)?
        .sessions
        .iter()
        .find(|info| info.id == session.session)
}

/// What the user says to a quote, below it.
fn with_comment(quote: &str, comment: &str) -> String {
    let gap = if comment.is_empty() { "" } else { "\n" };
    format!("{quote}{gap}{comment}")
}

/// `omp  miniphant`; of a shell what runs in it, or `shell`.
fn label(info: &SessionInfo) -> String {
    format!("{}  {}", runs(info), info.name)
}

fn runs(info: &SessionInfo) -> &str {
    let runs = info.agent.as_deref().or(info.program.as_deref());
    runs.unwrap_or("shell")
}

/// What a session is called beside its icon, which tells the agent.
fn called(info: &SessionInfo) -> String {
    match info.agent {
        Some(_) => info.name.clone(),
        None => label(info),
    }
}

/// The same while an agent runs in it.
fn agent_label(info: &SessionInfo) -> Option<String> {
    info.agent.is_some().then(|| label(info))
}

#[cfg(test)]
mod tests;
