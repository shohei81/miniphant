//! The commands agents offer under `/`, read from their own menus: only
//! those have the user's own and the skills', and always the right ones.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use mphant_protocol::{AgentCommand, Typing};
use mphant_term::Host;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout, timeout_at};

use super::live::Live;
use super::meant::{To, Typed};
use super::{ESCAPE, Terminal, Terminals};
use crate::typing::{Field, Menu};

/// How old a list may be before it is read again.
const FRESH: Duration = Duration::from_secs(60);
/// How long nobody types before a menu is opened unasked.
const CALM: Duration = Duration::from_secs(1);
/// How long a session is waited for to be at rest.
const RESTS: Duration = Duration::from_secs(600);
/// How long an agent may take to open its menu, and to answer a key in it.
const OPENS: Duration = Duration::from_secs(1);
const TURNS: Duration = Duration::from_millis(400);
/// How long the pages may take that show on the way to the one wanted.
const PASSES: Duration = Duration::from_millis(60);

/// What a list holds for: the harness, and the folder it works in.
pub(super) type Source = (&'static str, String);

/// The lists that were read.
#[derive(Default)]
pub(super) struct Offered {
    known: HashMap<Source, (Arc<[AgentCommand]>, Instant)>,
    /// Those that are read once a session is at rest.
    waiting: HashSet<Source>,
}

/// A menu that is being read, or a question, and what must not be mixed up with
/// that.
pub(super) struct Reading {
    /// The text field as it was, which is what devices go on hearing of.
    pub before: Field,
    /// What was typed meanwhile, each piece on its own.
    pub held: VecDeque<Typed>,
    pub interrupted: Arc<Notify>,
}

impl Live {
    /// Types into the terminal: at once, or right after it was read behind the
    /// devices' backs, which this puts an end to.
    pub fn write(&mut self, host: &Host, id: u64, bytes: Vec<u8>, to: Option<&To>) {
        match &mut self.reading {
            Some(reading) => {
                reading.held.push_back(Typed {
                    bytes,
                    to: to.cloned(),
                });
                reading.interrupted.notify_one();
            }
            None => self.send(host, id, bytes, to),
        }
    }

    pub fn interrupt_reading(&self) {
        if let Some(reading) = &self.reading {
            reading.interrupted.notify_one();
        }
    }
}

impl Terminals {
    /// The commands the session's agent offers. Without `control` only
    /// those that are known already. None is no error: the agent has no menu
    /// the hub can read, or is not where it could open it.
    pub async fn agent_commands(&self, session: &str, control: bool) -> Result<Vec<AgentCommand>> {
        let terminal = self.terminal(session)?;
        let Some(source) = terminal.live().source() else {
            return Ok(Vec::new());
        };
        let known = self.offered().known.get(&source).cloned();
        if !control {
            return Ok(known.map_or_else(Vec::new, |(commands, _)| commands.to_vec()));
        }
        if let Some((commands, at)) = known {
            if at.elapsed() > FRESH {
                self.read_at_rest(terminal, source);
            }
            return Ok(commands.to_vec());
        }
        // On its own, so that a device that goes away leaves no menu open.
        let reads = {
            let (this, terminal, source) = (self.clone(), terminal.clone(), source.clone());
            tokio::spawn(async move { this.read_commands(&terminal, &source).await })
        };
        let commands = reads.await?;
        if commands.is_none() {
            self.read_at_rest(terminal, source);
        }
        Ok(commands.map_or_else(Vec::new, |commands| commands.to_vec()))
    }

    #[cfg(test)]
    pub(super) fn forget_commands(&self) {
        self.offered().known.clear();
    }

    fn offered(&self) -> std::sync::MutexGuard<'_, Offered> {
        self.0.offered.lock().expect("offered lock")
    }

    /// Reads the commands once the session has nothing to do and nobody
    /// types into it.
    fn read_at_rest(&self, terminal: Arc<Terminal>, source: Source) {
        if !self.offered().waiting.insert(source.clone()) {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            let rests = async {
                loop {
                    terminal.shows(RESTS, Live::rests).await;
                    sleep(CALM).await;
                    let live = terminal.live();
                    if live.rests() && live.typed().is_none_or(|at| at.elapsed() >= CALM) {
                        return;
                    }
                }
            };
            if timeout(RESTS, rests).await.is_ok() {
                this.read_commands(&terminal, &source).await;
            }
            this.offered().waiting.remove(&source);
        });
    }

    async fn read_commands(
        &self,
        terminal: &Terminal,
        source: &Source,
    ) -> Option<Arc<[AgentCommand]>> {
        let host = self.host().ok()?;
        let asked = Instant::now();
        let _turn = terminal.submitting.lock().await;
        // Someone else may have asked at the same time.
        if let Some((commands, at)) = self.offered().known.get(source)
            && *at >= asked
        {
            return Some(commands.clone());
        }
        let interrupted = Arc::new(Notify::new());
        let (normal, to) = {
            let mut live = terminal.live();
            if !live.rests() || live.source().as_ref() != Some(source) {
                return None;
            }
            let to = live.addressed(None).ok()?;
            let before = live.field.clone();
            let normal = before.typing == Typing::Normal;
            live.reading = Some(Reading {
                before,
                held: VecDeque::new(),
                interrupted: interrupted.clone(),
            });
            (normal, to)
        };
        let reader = Reader {
            host: &host,
            terminal,
            to,
            written: AtomicUsize::new(0),
        };
        let commands = tokio::select! {
            commands = reader.read(normal) => commands,
            () = interrupted.notified() => None,
        };
        reader.leave(normal).await;
        // What the devices see is the screen again.
        let _ = self.0.look.send(terminal.id);
        let commands: Arc<[AgentCommand]> = commands?.into();
        let known = (commands.clone(), Instant::now());
        self.offered().known.insert(source.clone(), known);
        Some(commands)
    }
}

/// Goes through the menu of the agent in `terminal`.
struct Reader<'a> {
    host: &'a Host,
    terminal: &'a Terminal,
    to: To,
    /// How many characters it wrote into the text field.
    written: AtomicUsize,
}

impl Reader<'_> {
    fn press(&self, name: &str, times: usize) {
        self.types(self.terminal.key(name).repeat(times));
    }

    /// Should the agent end meanwhile, what is left to type goes nowhere.
    fn types(&self, bytes: Vec<u8>) {
        let live = self.terminal.live();
        if live.reaches(&self.to).is_ok() {
            self.host.write(self.terminal.id, bytes);
        }
    }

    fn write(&self, text: &str) {
        self.written
            .fetch_add(text.chars().count(), Ordering::Relaxed);
        self.types(text.as_bytes().to_vec());
    }

    fn erase(&self, characters: usize) {
        let left = self.written.load(Ordering::Relaxed);
        self.written
            .store(left.saturating_sub(characters), Ordering::Relaxed);
        self.press("backspace", characters);
    }

    /// The menu once it is as `wanted`.
    async fn menu(&self, limit: Duration, wanted: impl Fn(&Menu) -> bool) -> Option<Menu> {
        let mut read = self.terminal.read.subscribe();
        let until = tokio::time::Instant::now() + limit;
        loop {
            // Only what was read as a whole counts: not half a drawing.
            timeout_at(until, read.changed()).await.ok()?.ok()?;
            let menu = self.terminal.live().menu();
            if wanted(&menu) {
                return Some(menu);
            }
        }
    }

    async fn read(&self, normal: bool) -> Option<Vec<AgentCommand>> {
        if normal {
            self.press("i", 1);
            let inserts = |live: &Live| live.field.typing == Typing::Insert;
            if !self.terminal.shows(OPENS, inserts).await {
                return None;
            }
        }
        let mut commands = self.list("/", "/").await?;
        // `/skill:` stands for all that begin so.
        let groups: Vec<String> = commands
            .extract_if(.., |command| command.name.ends_with(':'))
            .map(|command| command.name)
            .collect();
        for group in groups {
            let rest = &group[1..];
            commands.extend(self.list(rest, &group).await?);
            self.erase(rest.chars().count());
        }
        for command in &mut commands {
            if command.name.contains('…') {
                let Some(name) = self.whole(&command.name).await else {
                    // What it wrote is taken away at the end.
                    break;
                };
                command.name = name;
            }
        }
        let mut names = HashSet::new();
        commands
            .retain(|command| !command.name.contains('…') && names.insert(command.name.clone()));
        Some(commands)
    }

    /// The whole name of a command the menu had no room for. The part of it
    /// that shows is written: with fewer commands there may be room, or the
    /// agent completes it.
    async fn whole(&self, cut: &str) -> Option<String> {
        let (begin, end) = cut.split_once('…')?;
        let fits = |name: &str| {
            name.len() > begin.len() + end.len() && name.starts_with(begin) && name.ends_with(end)
        };
        let part = if begin == "/" { end } else { &begin[1..] };
        self.write(part);
        let found = |menu: &Menu| menu.commands.first().is_some_and(|first| fits(&first.name));
        let menu = self.menu(OPENS, found).await?;
        let first = menu.commands.into_iter().next()?.name;
        if !first.contains('…') {
            self.erase(part.chars().count());
            return Some(first);
        }
        self.press("tab", 1);
        let written = |live: &Live| {
            live.field
                .text()
                .filter(|text| fits(text))
                .map(str::to_owned)
        };
        let completed = |live: &Live| written(live).is_some();
        self.terminal.shows(OPENS, completed).await;
        let name = written(&self.terminal.live())?;
        // With the blank that follows it.
        self.erase(name.chars().count() + 1);
        self.write("/");
        Some(name)
    }

    /// Writes `text` and reads the menu this opens, whose commands begin
    /// with `prefix`, from its first to its last one.
    async fn list(&self, text: &str, prefix: &str) -> Option<Vec<AgentCommand>> {
        self.write(text);
        let opened = |menu: &Menu| {
            let mut commands = menu.commands.iter();
            !menu.commands.is_empty() && commands.all(|command| command.name.starts_with(prefix))
        };
        let mut first = self.menu(OPENS, opened).await?;
        // It may open before all are in it.
        while let Some(more) = self
            .menu(PASSES, |menu| opened(menu) && *menu != first)
            .await
        {
            first = more;
        }
        if first.commands.len() == 1 {
            return Some(first.commands);
        }
        // The one above the first is the last. Where nothing changes then,
        // and no sign says which one is chosen, all are there already.
        self.press("up", 1);
        let Some(last) = self
            .menu(TURNS, |menu| opened(menu) && *menu != first)
            .await
        else {
            return first.mark.is_none().then_some(first.commands);
        };
        let mut pages = Pages::new(&first);
        self.press("down", 1);
        let mut page = self.menu(TURNS, |menu| pages.fits(menu, 0)).await?;
        let mut at = 0;
        loop {
            if pages.close(&last) {
                return Some(pages.0);
            }
            // The next page must share a command with this one, wherever
            // the agent keeps the chosen one. Commands differ in height.
            let shown = page.commands.len();
            let mut step = match page.mark {
                Some(_) => (shown * 2 / 3).max(1),
                // Only that the page turns tells that the keys arrived: as
                // far as the last row, and on until one row is left of it.
                None => (pages.0.len() - 1 - at) + (shown - 1).max(1),
            };
            page = loop {
                self.press("down", step);
                let fits = |menu: &Menu| pages.fits(menu, at + step);
                let mut next = self.menu(TURNS, |menu| *menu != page).await;
                if next.as_ref().is_some_and(|menu| !fits(menu)) {
                    // It is still on its way there, or went too far.
                    next = self.menu(PASSES, fits).await;
                }
                if let Some(next) = next {
                    break next;
                }
                if step == 1 {
                    return None;
                }
                self.press("up", step);
                self.menu(TURNS, |menu| pages.fits(menu, at)).await?;
                step /= 2;
            };
            at += step;
            pages.add(&page, at);
        }
    }

    /// Puts the text field back as it was, and types what was held back.
    async fn leave(&self, normal: bool) {
        let written = self.written.swap(0, Ordering::Relaxed);
        if written > 0 {
            self.press("backspace", written);
            let empty = |live: &Live| {
                live.field.text() == Some("") && live.field.area.is_some_and(|area| !area.open)
            };
            if !self.terminal.shows(TURNS, empty).await {
                // The agent may have completed what was written.
                let rest = self.terminal.live().field.text().map_or(0, str::len);
                self.press("backspace", rest);
                self.terminal.shows(TURNS, empty).await;
            }
        }
        if normal {
            self.press("esc", 1);
            let left = |live: &Live| live.field.typing == Typing::Normal;
            self.terminal.shows(TURNS, left).await;
        }
        let_go(self.host, self.terminal).await;
    }
}

/// Types what was held back while the terminal was read.
pub(super) async fn let_go(host: &Host, terminal: &Terminal) {
    loop {
        let piece = {
            let mut live = terminal.live();
            let held = live.reading.as_mut().and_then(|r| r.held.pop_front());
            let Some(Typed { bytes, to }) = held else {
                live.reading = None;
                return;
            };
            if to.is_none_or(|to| live.reaches(&to).is_ok()) {
                host.write(terminal.id, bytes.clone());
            }
            bytes
        };
        if piece == b"\x1b" {
            sleep(ESCAPE).await;
        }
    }
}

/// A menu's commands from the first one on, put together from the pages it
/// shows.
struct Pages(Vec<AgentCommand>);

impl Pages {
    fn new(first: &Menu) -> Self {
        Self(first.commands.clone())
    }

    /// Which command is the first of `page`, which shares some with those
    /// that are known.
    fn start(&self, page: &[AgentCommand]) -> Option<usize> {
        (0..self.0.len()).rev().find(|&start| {
            let known = self.0[start..].iter();
            !page.is_empty() && known.zip(page).all(|(a, b)| a.name == b.name)
        })
    }

    /// Whether `menu` goes on from what is known and stands at command `at`.
    fn fits(&self, menu: &Menu, at: usize) -> bool {
        self.start(&menu.commands)
            .is_some_and(|start| match menu.mark {
                Some(mark) => start + mark == at,
                // Without a sign it is known to be on the page.
                None => (start..start + menu.commands.len()).contains(&at),
            })
    }

    fn add(&mut self, menu: &Menu, at: usize) {
        if self.fits(menu, at)
            && let Some(start) = self.start(&menu.commands)
        {
            self.join(start, &menu.commands);
        }
    }

    /// Adds the `last` page if it follows. Returns whether it did.
    fn close(&mut self, last: &Menu) -> bool {
        let start = self.start(&last.commands);
        if let Some(start) = start {
            self.join(start, &last.commands);
        }
        start.is_some()
    }

    fn join(&mut self, start: usize, page: &[AgentCommand]) {
        for (at, command) in page.iter().enumerate() {
            match self.0.get_mut(start + at) {
                // At the edge of a page the words about it may be cut off.
                Some(known) if known.detail.len() < command.detail.len() => {
                    known.detail.clone_from(&command.detail);
                }
                Some(_) => {}
                None => self.0.push(command.clone()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(names: &[&str], mark: Option<usize>) -> Menu {
        let command = |name: &&str| AgentCommand {
            name: (*name).to_owned(),
            detail: String::new(),
        };
        Menu {
            commands: names.iter().map(command).collect(),
            mark,
        }
    }

    #[test]
    fn a_menu_is_put_together_from_its_pages_without_a_gap() {
        let mut pages = Pages::new(&menu(&["/a", "/b", "/c"], Some(0)));
        let last = menu(&["/e", "/f", "/g"], Some(2));
        assert!(!pages.close(&last));
        // The mark is not where the keys take it yet.
        let next = menu(&["/b", "/c", "/d"], Some(1));
        assert!(pages.fits(&next, 2) && !pages.fits(&next, 3));
        // A page further on would leave some out.
        assert!(!pages.fits(&menu(&["/e", "/f", "/g"], Some(0)), 4));
        pages.add(&next, 2);
        assert!(!pages.close(&last));
        pages.add(&menu(&["/c", "/d", "/e"], None), 4);
        assert!(pages.close(&last));
        let names: Vec<&str> = pages
            .0
            .iter()
            .map(|command| command.name.as_str())
            .collect();
        assert_eq!(names, ["/a", "/b", "/c", "/d", "/e", "/f", "/g"]);
    }
}
