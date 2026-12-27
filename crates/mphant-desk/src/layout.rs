//! Tabs of windows, side by side and one below the other, and where each
//! stands. What the windows show is not known here.

use serde::{Deserialize, Serialize};

use crate::{Divider, Rect, WindowId};

/// The line between two windows, in points.
const LINE: f64 = 1.0;
/// No window gets smaller, in characters of a terminal, as long as there is
/// room: the hub has to find the text field of the agent in it.
const LEAST_COLUMNS: f64 = 24.0;
const LEAST_ROWS: f64 = 4.0;
/// The line on top of a window that is not alone in its tab.
pub(crate) const HEAD: f64 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Side {
    Left,
    Down,
    Up,
    Right,
}

impl Side {
    /// Windows on this side stand beside each other, not one below the
    /// other.
    fn beside(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn after(self) -> bool {
        matches!(self, Self::Down | Self::Right)
    }
}

/// The room there is, in points.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Space {
    pub width: f64,
    pub height: f64,
    pub cell_width: f64,
    pub cell_height: f64,
}

/// Until the app has laid itself out.
impl Default for Space {
    fn default() -> Self {
        Self {
            width: 1200.0,
            height: 800.0,
            cell_width: 8.0,
            cell_height: 16.0,
        }
    }
}

impl Space {
    fn rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.width,
            height: self.height,
        }
    }

    fn least(&self, wide: bool) -> f64 {
        if wide {
            LEAST_COLUMNS * self.cell_width
        } else {
            LEAST_ROWS * self.cell_height + HEAD
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Part {
    /// Names the line before it.
    id: u32,
    /// Of the space of all parts, which add up to 1.
    share: f64,
    node: Node,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum Node {
    Window(WindowId),
    /// Two parts or more; none of them is split the same way.
    Split {
        beside: bool,
        parts: Vec<Part>,
    },
}

impl Node {
    fn windows(&self, all: &mut Vec<WindowId>) {
        match self {
            Self::Window(id) => all.push(*id),
            Self::Split { parts, .. } => parts.iter().for_each(|part| part.node.windows(all)),
        }
    }

    fn has(&self, window: WindowId) -> bool {
        match self {
            Self::Window(id) => *id == window,
            Self::Split { parts, .. } => parts.iter().any(|part| part.node.has(window)),
        }
    }

    fn renumber(&mut self, window: WindowId, new: WindowId) {
        match self {
            Self::Window(id) if *id == window => *id = new,
            Self::Window(_) => {}
            Self::Split { parts, .. } => {
                let nodes = parts.iter_mut().map(|part| &mut part.node);
                nodes.for_each(|node| node.renumber(window, new));
            }
        }
    }

    /// Moves the windows beside this one, and itself, on by one, the last to
    /// the place of the first, or the other way. False when it stands alone or
    /// when one of them is split.
    fn rotate(&mut self, window: WindowId, back: bool) -> bool {
        let Self::Split { parts, .. } = self else {
            return false;
        };
        let is_it = |part: &Part| matches!(part.node, Self::Window(id) if id == window);
        if !parts.iter().any(is_it) {
            return parts.iter_mut().any(|part| part.node.rotate(window, back));
        }
        let nodes = parts.iter().map(|part| match part.node {
            Self::Window(id) => Some(id),
            Self::Split { .. } => None,
        });
        let Some(mut windows) = nodes.collect::<Option<Vec<_>>>() else {
            return false;
        };
        if back {
            windows.rotate_left(1);
        } else {
            windows.rotate_right(1);
        }
        for (part, window) in parts.iter_mut().zip(windows) {
            part.node = Self::Window(window);
        }
        true
    }

    /// How many windows stand beside each other in it, or one below the
    /// other.
    fn span(&self, across: bool) -> usize {
        match self {
            Self::Window(_) => 1,
            Self::Split { beside, parts } => {
                let spans = parts.iter().map(|part| part.node.span(across));
                if *beside == across {
                    spans.sum()
                } else {
                    spans.max().unwrap_or(1)
                }
            }
        }
    }

    /// The least width, or height, it can do with.
    fn least(&self, wide: bool, space: &Space) -> f64 {
        match self {
            Self::Window(_) => space.least(wide),
            Self::Split { beside, parts } => {
                let each = parts.iter().map(|part| part.node.least(wide, space));
                if *beside == wide {
                    each.sum::<f64>() + LINE * (parts.len() - 1) as f64
                } else {
                    each.fold(0.0, f64::max)
                }
            }
        }
    }

    /// Whether all windows have the size [`even_out`](Self::even_out) gives
    /// them.
    fn is_even(&self) -> bool {
        let Self::Split { beside, parts } = self else {
            return true;
        };
        let all = self.span(*beside) as f64;
        parts.iter().all(|part| {
            let even = part.node.span(*beside) as f64 / all;
            (part.share - even).abs() < 1e-6 && part.node.is_even()
        })
    }

    fn even_out(&mut self) {
        let Self::Split { beside, .. } = self else {
            return;
        };
        let beside = *beside;
        let all = self.span(beside) as f64;
        if let Self::Split { parts, .. } = self {
            for part in parts {
                part.share = part.node.span(beside) as f64 / all;
                part.node.even_out();
            }
        }
    }

    /// Puts `new` beside `window`, with `share` of its space.
    fn insert(&mut self, window: WindowId, side: Side, new: WindowId, id: u32, share: f64) {
        let new = Part {
            id,
            share,
            node: Self::Window(new),
        };
        self.insert_part(window, side, new);
    }

    fn insert_part(&mut self, window: WindowId, side: Side, mut new: Part) {
        match self {
            Self::Window(_) => self.join(side, new),
            Self::Split { beside, parts } => {
                let Some(at) = parts.iter().position(|part| part.node.has(window)) else {
                    return;
                };
                if *beside == side.beside() && matches!(parts[at].node, Self::Window(_)) {
                    let whole = parts[at].share;
                    parts[at].share = whole * (1.0 - new.share);
                    new.share *= whole;
                    parts.insert(at + usize::from(side.after()), new);
                } else {
                    parts[at].node.insert_part(window, side, new);
                }
            }
        }
    }

    /// Puts `new` along the whole of this side.
    fn join(&mut self, side: Side, new: Part) {
        let rest = 1.0 - new.share;
        match self {
            Self::Split { beside, parts } if *beside == side.beside() => {
                parts.iter_mut().for_each(|part| part.share *= rest);
                let at = if side.after() { parts.len() } else { 0 };
                parts.insert(at, new);
            }
            _ => {
                // The line between both has the new part's name, whichever
                // comes second.
                let old = Part {
                    id: new.id,
                    share: rest,
                    node: std::mem::replace(self, Self::Window(0)),
                };
                *self = Self::Split {
                    beside: side.beside(),
                    parts: if side.after() {
                        vec![old, new]
                    } else {
                        vec![new, old]
                    },
                };
            }
        }
    }

    /// Beside which windows this one stands, on which side of them, and its
    /// share of the space. None for the only one.
    fn stands(&self, window: WindowId) -> Option<(Vec<WindowId>, Side, f64)> {
        let Self::Split { beside, parts } = self else {
            return None;
        };
        let at = parts.iter().position(|part| part.node.has(window))?;
        if !matches!(parts[at].node, Self::Window(_)) {
            return parts[at].node.stands(window);
        }
        let (near, side) = match (at, beside) {
            (0, true) => (1, Side::Left),
            (0, false) => (1, Side::Up),
            (at, true) => (at - 1, Side::Right),
            (at, false) => (at - 1, Side::Down),
        };
        let mut windows = Vec::new();
        parts[near].node.windows(&mut windows);
        Some((windows, side, parts[at].share))
    }

    /// Puts a part back beside all of these windows. `spare` may name another
    /// line.
    fn put_back(&mut self, near: &[WindowId], side: Side, new: Part, spare: u32) {
        let Self::Split { beside, parts } = self else {
            return self.join(side, new);
        };
        let holds = |part: &Part| near.iter().any(|window| part.node.has(*window));
        let Some(first) = parts.iter().position(holds) else {
            return self.join(side, new);
        };
        let last = parts.iter().rposition(holds).unwrap_or(first);
        let along = *beside == side.beside();
        if first == last {
            let mut windows = Vec::new();
            parts[first].node.windows(&mut windows);
            let is_whole = windows.iter().all(|window| near.contains(window));
            if !is_whole {
                return parts[first].node.put_back(near, side, new, spare);
            }
            if !along {
                return parts[first].node.join(side, new);
            }
        }
        if along {
            let rest = 1.0 - new.share;
            parts.iter_mut().for_each(|part| part.share *= rest);
            let at = if side.after() { last + 1 } else { first };
            return parts.insert(at, new);
        }
        if last - first + 1 == parts.len() {
            return self.join(side, new);
        }
        // They were a part of their own until the window closed.
        let mut inner: Vec<Part> = parts.drain(first..=last).collect();
        let share: f64 = inner.iter().map(|part| part.share).sum();
        inner.iter_mut().for_each(|part| part.share /= share);
        let id = std::mem::replace(&mut inner[0].id, spare);
        let mut node = Self::Split {
            beside: *beside,
            parts: inner,
        };
        node.join(side, new);
        parts.insert(first, Part { id, share, node });
    }

    /// Takes a window out; the others get its space. Not for the only one.
    fn remove(&mut self, window: WindowId) {
        let Self::Split { beside, parts } = self else {
            return;
        };
        let Some(at) = parts.iter().position(|part| part.node.has(window)) else {
            return;
        };
        if matches!(parts[at].node, Self::Window(_)) {
            let gone = parts.remove(at);
            let rest = 1.0 - gone.share;
            parts.iter_mut().for_each(|part| part.share /= rest);
            if parts.len() == 1 {
                *self = parts.remove(0).node;
            }
            return;
        }
        parts[at].node.remove(window);
        // What is left of it may be split as this one is.
        if matches!(&parts[at].node, Self::Split { beside: inner, .. } if inner == beside) {
            let part = parts.remove(at);
            if let Self::Split { parts: inner, .. } = part.node {
                for (offset, mut moved) in inner.into_iter().enumerate() {
                    moved.share *= part.share;
                    if offset == 0 {
                        moved.id = part.id;
                    }
                    parts.insert(at + offset, moved);
                }
            }
        }
    }

    fn place(
        &self,
        rect: Rect,
        space: &Space,
        windows: &mut Vec<(WindowId, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            Self::Window(id) => windows.push((*id, rect)),
            Self::Split { beside, parts } => {
                let rects = rects(*beside, parts, rect, space);
                for (pair, part) in rects.windows(2).zip(&parts[1..]) {
                    let (first, second) = (pair[0], pair[1]);
                    dividers.push(if *beside {
                        Divider {
                            id: part.id,
                            upright: true,
                            frame: Rect {
                                x: first.x + first.width,
                                width: LINE,
                                ..rect
                            },
                            area: Rect {
                                x: first.x,
                                width: first.width + LINE + second.width,
                                ..rect
                            },
                        }
                    } else {
                        Divider {
                            id: part.id,
                            upright: false,
                            frame: Rect {
                                y: first.y + first.height,
                                height: LINE,
                                ..rect
                            },
                            area: Rect {
                                y: first.y,
                                height: first.height + LINE + second.height,
                                ..rect
                            },
                        }
                    });
                }
                for (part, rect) in parts.iter().zip(rects) {
                    part.node.place(rect, space, windows, dividers);
                }
            }
        }
    }

    /// Makes a window wider, or higher, by so many points.
    fn grow(&mut self, window: WindowId, wide: bool, by: f64, rect: Rect, space: &Space) -> bool {
        let Self::Split { beside, parts } = self else {
            return false;
        };
        let Some(at) = parts.iter().position(|part| part.node.has(window)) else {
            return false;
        };
        let inner = rects(*beside, parts, rect, space)[at];
        if parts[at].node.grow(window, wide, by, inner, space) {
            return true;
        }
        if *beside != wide {
            return false;
        }
        let mut sizes = sizes(*beside, parts, along(rect, wide), space);
        let least = |part: &Part| part.node.least(wide, space);
        let before = sizes[at];
        // As Vim does: first from the windows after it, then from those
        // before it.
        let others = (at + 1..parts.len()).chain((0..at).rev());
        if by > 0.0 {
            let mut wanted = by;
            for other in others {
                let given = wanted.min(sizes[other] - least(&parts[other])).max(0.0);
                sizes[other] -= given;
                sizes[at] += given;
                wanted -= given;
            }
        } else if let Some(other) = others.into_iter().next() {
            let given = (-by).min(sizes[at] - least(&parts[at])).max(0.0);
            sizes[at] -= given;
            sizes[other] += given;
        }
        // Sizes that only a lack of room made are nobody's choice.
        if sizes[at] != before {
            share_out(parts, &sizes);
        }
        true
    }

    /// Moves the line named `id` to `ratio` of the space around it.
    fn divide(&mut self, id: u32, ratio: f64, rect: Rect, space: &Space) -> bool {
        let Self::Split { beside, parts } = self else {
            return false;
        };
        let rects = rects(*beside, parts, rect, space);
        let Some(second) = parts.iter().skip(1).position(|part| part.id == id) else {
            return parts
                .iter_mut()
                .zip(rects)
                .any(|(part, rect)| part.node.divide(id, ratio, rect, space));
        };
        let first = second;
        let second = first + 1;
        let mut sizes = sizes(*beside, parts, along(rect, *beside), space);
        let both = sizes[first] + sizes[second];
        let low = parts[first].node.least(*beside, space);
        let high = both - parts[second].node.least(*beside, space);
        if low <= high {
            sizes[first] = (ratio * (both + LINE) - LINE / 2.0)
                .round()
                .clamp(low, high);
            sizes[second] = both - sizes[first];
            share_out(parts, &sizes);
        }
        true
    }
}

fn along(rect: Rect, wide: bool) -> f64 {
    if wide { rect.width } else { rect.height }
}

fn share_out(parts: &mut [Part], sizes: &[f64]) {
    let room: f64 = sizes.iter().sum();
    if room > 0.0 {
        for (part, size) in parts.iter_mut().zip(sizes) {
            part.share = size / room;
        }
    }
}

/// How the parts share `length` points: by their shares, none smaller than
/// it can be, in whole points.
fn sizes(beside: bool, parts: &[Part], length: f64, space: &Space) -> Vec<f64> {
    let room = (length - LINE * (parts.len() - 1) as f64).max(0.0);
    let least: Vec<f64> = parts
        .iter()
        .map(|part| part.node.least(beside, space))
        .collect();
    let needed: f64 = least.iter().sum();
    let mut sizes: Vec<f64> = if needed >= room {
        least.iter().map(|least| least * room / needed).collect()
    } else {
        let mut sizes: Vec<Option<f64>> = vec![None; parts.len()];
        loop {
            // What the small ones leave, by the shares of the rest.
            let free = room - sizes.iter().flatten().sum::<f64>();
            let shares: f64 = parts
                .iter()
                .zip(&sizes)
                .filter(|(_, size)| size.is_none())
                .map(|(part, _)| part.share)
                .sum();
            let by_share = |part: &Part| free * part.share / shares;
            let small = (0..parts.len())
                .find(|at| sizes[*at].is_none() && by_share(&parts[*at]) < least[*at]);
            match small {
                Some(at) => sizes[at] = Some(least[at]),
                None => {
                    break parts
                        .iter()
                        .zip(&sizes)
                        .map(|(part, size)| size.unwrap_or_else(|| by_share(part)))
                        .collect();
                }
            }
        }
    };
    let mut exact = 0.0;
    let mut start = 0.0;
    let last = sizes.len() - 1;
    for (at, size) in sizes.iter_mut().enumerate() {
        exact += *size;
        let end = if at == last { room } else { exact.round() };
        *size = end - start;
        start = end;
    }
    sizes
}

fn rects(beside: bool, parts: &[Part], rect: Rect, space: &Space) -> Vec<Rect> {
    let mut start = 0.0;
    sizes(beside, parts, along(rect, beside), space)
        .into_iter()
        .map(|size| {
            let place = if beside {
                Rect {
                    x: rect.x + start,
                    width: size,
                    ..rect
                }
            } else {
                Rect {
                    y: rect.y + start,
                    height: size,
                    ..rect
                }
            };
            start += size + LINE;
            place
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tab {
    root: Node,
    /// What the user calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Its windows, the one that had the keyboard last first.
    recent: Vec<WindowId>,
    zoomed: bool,
}

impl Tab {
    fn new(window: WindowId) -> Self {
        Self {
            root: Node::Window(window),
            name: None,
            recent: vec![window],
            zoomed: false,
        }
    }

    fn focus(&self) -> WindowId {
        self.recent[0]
    }

    fn set_focus(&mut self, window: WindowId) {
        if window == self.focus() {
            return;
        }
        self.recent.retain(|other| *other != window);
        self.recent.insert(0, window);
        self.zoomed = false;
    }

    fn windows(&self) -> Vec<WindowId> {
        let mut all = Vec::with_capacity(self.recent.len());
        self.root.windows(&mut all);
        all
    }

    /// Changes the tree and shares the space evenly again if it was, so
    /// that sizes the user chose stay.
    fn change(&mut self, change: impl FnOnce(&mut Node)) {
        let even = self.root.is_even();
        change(&mut self.root);
        if even {
            self.root.even_out();
        }
        self.zoomed = false;
    }

    fn remove(&mut self, window: WindowId) {
        self.change(|root| root.remove(window));
        self.recent.retain(|other| *other != window);
    }
}

/// Where a window stood, to open it there again once it has closed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Berth {
    /// Those it stood beside; none when it was alone in its tab.
    beside: Vec<WindowId>,
    side: Side,
    share: f64,
    /// All windows of its tab had the same size.
    even: bool,
    /// The others of its tab, and which one that was.
    others: Vec<WindowId>,
    tab: usize,
}

impl Berth {
    pub fn renumber(&mut self, window: WindowId, new: WindowId) {
        let known = self.beside.iter_mut().chain(&mut self.others);
        for id in known.filter(|id| **id == window) {
            *id = new;
        }
    }
}

/// All tabs of an app window.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Layout {
    tabs: Vec<Tab>,
    current: usize,
    /// Of windows and lines, in all tabs; none is given twice.
    last_id: u32,
    #[serde(skip)]
    space: Space,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            tabs: vec![Tab::new(1)],
            current: 0,
            last_id: 1,
            space: Space::default(),
        }
    }
}

impl Layout {
    /// Whether what was read from a file hangs together.
    pub fn is_sound(&self) -> bool {
        fn node_is_sound(node: &Node, last_id: u32) -> bool {
            match node {
                Node::Window(id) => (1..=last_id).contains(id),
                Node::Split { beside, parts } => {
                    let shares: f64 = parts.iter().map(|part| part.share).sum();
                    parts.len() >= 2
                        && (shares - 1.0).abs() < 1e-3
                        && parts.iter().all(|part| {
                            part.share > 0.0
                                && part.id <= last_id
                                && !matches!(&part.node, Node::Split { beside: inner, .. } if inner == beside)
                                && node_is_sound(&part.node, last_id)
                        })
                }
            }
        }
        let mut all = Vec::new();
        for tab in &self.tabs {
            let mut windows = tab.windows();
            let mut recent = tab.recent.clone();
            windows.sort_unstable();
            recent.sort_unstable();
            if windows != recent || !node_is_sound(&tab.root, self.last_id) {
                return false;
            }
            all.extend(windows);
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        self.current < self.tabs.len() && all.len() == count
    }

    pub fn set_space(&mut self, space: Space) {
        self.space = space;
    }

    pub fn space(&self) -> &Space {
        &self.space
    }

    fn id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }

    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }

    // ── Tabs ───────────────────────────────────────────────────────────

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// The windows of a tab, from the top left to the bottom right.
    pub fn windows_of(&self, tab: usize) -> Vec<WindowId> {
        self.tabs[tab].windows()
    }

    pub fn focus_of(&self, tab: usize) -> WindowId {
        self.tabs[tab].focus()
    }

    pub fn tab_of(&self, window: WindowId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.root.has(window))
    }

    pub fn select_tab(&mut self, tab: usize) {
        if tab < self.tabs.len() {
            self.current = tab;
        }
    }

    /// A tab after this one, with one window.
    pub fn new_tab(&mut self) -> WindowId {
        let window = self.id();
        self.current += 1;
        self.tabs.insert(self.current, Tab::new(window));
        window
    }

    /// Puts the current tab at this place among all.
    pub fn move_tab(&mut self, to: usize) {
        let tab = self.tabs.remove(self.current);
        self.current = to.min(self.tabs.len());
        self.tabs.insert(self.current, tab);
    }

    pub fn tab_name(&self, tab: usize) -> Option<&str> {
        self.tabs[tab].name.as_deref()
    }

    pub fn name_tab(&mut self, name: Option<String>) {
        self.tab_mut().name = name;
    }

    /// Not for the only one.
    pub fn close_tab(&mut self, tab: usize) {
        if self.tabs.len() > 1 && tab < self.tabs.len() {
            self.tabs.remove(tab);
            if self.current > tab || self.current == self.tabs.len() {
                self.current -= 1;
            }
        }
    }

    // ── Windows ────────────────────────────────────────────────────────

    pub fn focus(&self) -> WindowId {
        self.tab().focus()
    }

    /// The window that had the keyboard before, in this tab.
    pub fn last(&self) -> Option<WindowId> {
        self.tab().recent.get(1).copied()
    }

    pub fn set_focus(&mut self, window: WindowId) {
        if let Some(tab) = self.tab_of(window) {
            self.current = tab;
            self.tab_mut().set_focus(window);
        }
    }

    /// Opens a window beside the focused one and gives it the keyboard.
    /// With `share` it gets that much of its space; else both are the same.
    /// None when there is no room.
    pub fn split(&mut self, side: Side, share: Option<f64>) -> Option<WindowId> {
        let wide = side.beside();
        let focus = self.focus();
        let (windows, _) = self.placed();
        let frame = windows.iter().find(|(id, _)| *id == focus)?.1;
        // The window's own space need not do: when all are the same size,
        // the others make room.
        let fits = along(frame, wide) >= 2.0 * self.space.least(wide) + LINE
            || self.tab().root.is_even() && {
                let root = &self.tab().root;
                let count = root.span(wide) as f64 + 1.0;
                along(self.space.rect(), wide) >= count * (self.space.least(wide) + LINE)
            };
        if !fits {
            return None;
        }
        let window = self.id();
        let line = self.id();
        let tab = self.tab_mut();
        match share {
            Some(share) => {
                tab.root.insert(focus, side, window, line, share);
                tab.zoomed = false;
            }
            None => tab.change(|root| root.insert(focus, side, window, line, 0.5)),
        }
        tab.recent.insert(0, window);
        Some(window)
    }

    /// Closes a window, and its tab with the last one. False when it is the
    /// only window of all, which stays.
    pub fn close(&mut self, window: WindowId) -> bool {
        let Some(tab) = self.tab_of(window) else {
            return true;
        };
        if self.tabs[tab].recent.len() > 1 {
            self.tabs[tab].remove(window);
            return true;
        }
        let closes = self.tabs.len() > 1;
        self.close_tab(tab);
        closes
    }

    pub fn berth(&self, window: WindowId) -> Option<Berth> {
        let at = self.tab_of(window)?;
        let tab = &self.tabs[at];
        let (beside, side, share) =
            tab.root
                .stands(window)
                .unwrap_or((Vec::new(), Side::Right, 0.5));
        let mut others = tab.windows();
        others.retain(|other| *other != window && !beside.contains(other));
        Some(Berth {
            beside,
            side,
            share,
            even: tab.root.is_even(),
            others,
            tab: at,
        })
    }

    /// Opens a window where one has closed, as near as can be, and leaves the
    /// keyboard where it is.
    pub fn reopen(&mut self, berth: &Berth) -> WindowId {
        let window = self.id();
        let (line, spare) = (self.id(), self.id());
        let known = berth.beside.iter().chain(&berth.others);
        let tabs: Vec<usize> = known.filter_map(|id| self.tab_of(*id)).collect();
        let Some(tab) = tabs.first() else {
            let at = berth.tab.min(self.tabs.len());
            self.tabs.insert(at, Tab::new(window));
            if at <= self.current {
                self.current += 1;
            }
            return window;
        };
        let tab = &mut self.tabs[*tab];
        let near = |id: &WindowId| tab.root.has(*id).then_some(*id);
        let near: Vec<WindowId> = berth.beside.iter().filter_map(near).collect();
        let part = Part {
            id: line,
            share: berth.share,
            node: Node::Window(window),
        };
        if near.is_empty() {
            tab.root.join(berth.side, part);
        } else {
            tab.root.put_back(&near, berth.side, part, spare);
        }
        if berth.even {
            tab.root.even_out();
        }
        tab.zoomed = false;
        tab.recent.push(window);
        window
    }

    /// A number for something that is in no window.
    pub fn number(&mut self) -> WindowId {
        self.id()
    }

    /// Gives a window another number, and leaves it where it stands.
    pub fn renumber(&mut self, window: WindowId) -> WindowId {
        let new = self.id();
        if let Some(tab) = self.tab_of(window) {
            let tab = &mut self.tabs[tab];
            tab.root.renumber(window, new);
            let mut recent = tab.recent.iter_mut();
            if let Some(id) = recent.find(|id| **id == window) {
                *id = new;
            }
        }
        new
    }

    /// Moves the focused window along the whole of an edge.
    pub fn move_to(&mut self, side: Side) {
        let line = self.id();
        let tab = self.tab_mut();
        if tab.recent.len() < 2 {
            return;
        }
        let window = tab.focus();
        tab.change(|root| {
            root.remove(window);
            let count = root.span(side.beside()) as f64;
            root.join(
                side,
                Part {
                    id: line,
                    share: 1.0 / (count + 1.0),
                    node: Node::Window(window),
                },
            );
        });
    }

    /// The focused window and another one of its tab take each other's place.
    /// The keyboard stays where it is, in the other one then.
    pub fn exchange(&mut self, other: WindowId) {
        let tab = self.tab_mut();
        let window = tab.focus();
        // No window has this number.
        tab.root.renumber(window, 0);
        tab.root.renumber(other, window);
        tab.root.renumber(0, other);
        tab.set_focus(other);
    }

    /// Moves the focused window and those beside it on by one. False when they
    /// cannot.
    pub fn rotate(&mut self, back: bool) -> bool {
        let tab = self.tab_mut();
        let window = tab.focus();
        tab.zoomed = false;
        tab.root.rotate(window, back)
    }

    /// Makes the focused window so many characters wide, or lines high; as many
    /// as there is room for without a number.
    pub fn resize(&mut self, wide: bool, to: Option<u32>) {
        let (cell, head) = if wide {
            (self.space.cell_width, 0.0)
        } else {
            (self.space.cell_height, HEAD)
        };
        let now = along(self.frame(self.focus()), wide) - head;
        let to = to.map_or(f64::from(u16::MAX), f64::from);
        self.grow(wide, to - now / cell);
    }

    /// The same windows as `before` had, and this one too.
    pub fn is_only_split(&self, before: &Self, window: WindowId) -> bool {
        let all = |layout: &Self| -> Vec<Vec<WindowId>> {
            let tabs = layout.tabs.iter().map(Tab::windows);
            tabs.map(|mut windows| {
                windows.retain(|id| *id != window);
                windows
            })
            .collect()
        };
        all(self) == all(before)
    }

    /// Goes back to how it was before a split. What was given a number since
    /// keeps it for itself.
    pub fn take_back(&mut self, before: Self) {
        *self = Self {
            last_id: self.last_id,
            space: self.space,
            ..before
        };
    }

    /// Moves the focused window to a tab of its own, after this one.
    pub fn move_to_tab(&mut self) {
        if self.tab().recent.len() < 2 {
            return;
        }
        let window = self.focus();
        self.tab_mut().remove(window);
        self.current += 1;
        self.tabs.insert(self.current, Tab::new(window));
    }

    pub fn is_zoomed(&self) -> bool {
        self.tab().zoomed
    }

    pub fn zoom(&mut self) {
        let tab = self.tab_mut();
        tab.zoomed = !tab.zoomed && tab.recent.len() > 1;
    }

    pub fn even_out(&mut self) {
        self.tab_mut().root.even_out();
    }

    /// Makes the focused window wider, or higher, by so many characters.
    pub fn grow(&mut self, wide: bool, by: f64) {
        let space = self.space;
        let cell = if wide {
            space.cell_width
        } else {
            space.cell_height
        };
        let window = self.focus();
        self.tab_mut()
            .root
            .grow(window, wide, by * cell, space.rect(), &space);
    }

    pub fn divide(&mut self, id: u32, ratio: f64) {
        let space = self.space;
        if ratio.is_finite() {
            self.tab_mut().root.divide(id, ratio, space.rect(), &space);
        }
    }

    /// The window on that side of the focused one. Of several that touch
    /// it, the one that had the keyboard last.
    pub fn neighbour(&self, side: Side) -> Option<WindowId> {
        let tab = self.tab();
        let (windows, _) = self.placed();
        let from = windows.iter().find(|(id, _)| *id == tab.focus())?.1;
        let ends = |rect: Rect, wide: bool| {
            if wide {
                (rect.x, rect.x + rect.width)
            } else {
                (rect.y, rect.y + rect.height)
            }
        };
        let touches = |rect: Rect| {
            let (start, end) = ends(from, side.beside());
            let (other_start, other_end) = ends(rect, side.beside());
            let gap = if side.after() {
                other_start - end
            } else {
                start - other_end
            };
            let (start, end) = ends(from, !side.beside());
            let (other_start, other_end) = ends(rect, !side.beside());
            (gap - LINE).abs() < 0.5 && start.max(other_start) < end.min(other_end)
        };
        let near: Vec<WindowId> = windows
            .into_iter()
            .filter(|(_, rect)| touches(*rect))
            .map(|(id, _)| id)
            .collect();
        tab.recent.iter().copied().find(|id| near.contains(id))
    }

    /// Where all windows of this tab stand, also while one is zoomed.
    fn placed(&self) -> (Vec<(WindowId, Rect)>, Vec<Divider>) {
        let mut windows = Vec::new();
        let mut dividers = Vec::new();
        self.tab()
            .root
            .place(self.space.rect(), &self.space, &mut windows, &mut dividers);
        (windows, dividers)
    }

    /// The windows and lines to draw.
    pub fn shown(&self) -> (Vec<(WindowId, Rect)>, Vec<Divider>) {
        if self.is_zoomed() {
            return (vec![(self.focus(), self.space.rect())], Vec::new());
        }
        self.placed()
    }

    /// Whether the windows of this one's tab have heads: there are several.
    pub fn has_heads(&self, window: WindowId) -> bool {
        self.tab_of(window)
            .is_some_and(|tab| self.tabs[tab].recent.len() > 1)
    }

    /// Where a window stands, or would if its tab were the current one.
    pub fn frame(&self, window: WindowId) -> Rect {
        let Some(tab) = self.tab_of(window).map(|tab| &self.tabs[tab]) else {
            return Rect::default();
        };
        if tab.zoomed && tab.focus() == window {
            return self.space.rect();
        }
        let mut windows = Vec::new();
        tab.root.place(
            self.space.rect(),
            &self.space,
            &mut windows,
            &mut Vec::new(),
        );
        windows
            .into_iter()
            .find(|(id, _)| *id == window)
            .map_or_else(Rect::default, |(_, rect)| rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        let mut layout = Layout::default();
        layout.set_space(Space {
            width: 1001.0,
            height: 601.0,
            cell_width: 10.0,
            cell_height: 20.0,
        });
        layout
    }

    fn widths(layout: &Layout) -> Vec<f64> {
        layout
            .shown()
            .0
            .iter()
            .map(|(_, rect)| rect.width)
            .collect()
    }

    #[test]
    fn windows_share_the_space_with_a_line_between() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        let below = layout.split(Side::Down, None).unwrap();
        let (windows, dividers) = layout.shown();
        let at = |x, y, width, height| Rect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            windows,
            [
                (1, at(0.0, 0.0, 500.0, 601.0)),
                (right, at(501.0, 0.0, 500.0, 300.0)),
                (below, at(501.0, 301.0, 500.0, 300.0)),
            ]
        );
        assert_eq!(dividers[0].frame, at(500.0, 0.0, 1.0, 601.0));
        assert_eq!(dividers[0].area, at(0.0, 0.0, 1001.0, 601.0));
        assert_eq!(dividers[1].frame, at(501.0, 300.0, 500.0, 1.0));
        assert!(dividers[0].upright && !dividers[1].upright);
    }

    #[test]
    fn windows_stay_the_same_size_until_the_user_chooses_one() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        assert_eq!(widths(&layout), [500.0, 500.0]);
        layout.grow(true, 5.0);
        assert_eq!(widths(&layout), [450.0, 550.0]);
        layout.split(Side::Left, None).unwrap();
        let after = widths(&layout);
        assert!((after[0] - 450.0).abs() <= 1.0 && (after[1] - after[2]).abs() <= 1.0);
        layout.even_out();
        assert_eq!(widths(&layout), [333.0, 333.0, 333.0]);
        layout.split(Side::Left, None).unwrap();
        assert_eq!(widths(&layout), [250.0, 249.0, 250.0, 249.0]);
    }

    #[test]
    fn going_left_and_back_lands_where_it_started() {
        let mut layout = layout();
        let top = layout.split(Side::Right, None).unwrap();
        let bottom = layout.split(Side::Down, None).unwrap();
        for start in [top, bottom] {
            layout.set_focus(start);
            let left = layout.neighbour(Side::Left).unwrap();
            assert_eq!(left, 1);
            layout.set_focus(left);
            assert_eq!(layout.neighbour(Side::Right), Some(start));
        }
        assert_eq!(layout.neighbour(Side::Left), None);
        assert_eq!(layout.neighbour(Side::Up), None);
    }

    #[test]
    fn a_window_grows_from_the_next_and_leaves_the_least() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        layout.set_focus(1);
        layout.grow(true, 1000.0);
        assert_eq!(widths(&layout), [760.0, 240.0]);
        layout.grow(true, -3.0);
        assert_eq!(widths(&layout), [730.0, 270.0]);
        // Height is not shared here.
        layout.grow(false, 3.0);
        assert_eq!(layout.shown().0[0].1.height, 601.0);
    }

    #[test]
    fn dragging_a_line_moves_only_its_neighbours() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        layout.split(Side::Right, None).unwrap();
        let first = layout.shown().1[0].id;
        layout.divide(first, 0.4);
        assert_eq!(widths(&layout), [266.0, 400.0, 333.0]);
        layout.divide(first, 0.0);
        assert_eq!(widths(&layout), [240.0, 426.0, 333.0]);
        assert_eq!(layout.shown().1[0].id, first);
        layout.divide(first, f64::NAN);
        assert_eq!(widths(&layout), [240.0, 426.0, 333.0]);
    }

    #[test]
    fn small_windows_keep_their_least_size_when_the_app_shrinks() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        layout.grow(true, -20.0);
        assert_eq!(widths(&layout), [700.0, 300.0]);
        layout.set_space(Space {
            width: 601.0,
            ..*layout.space()
        });
        assert_eq!(widths(&layout), [360.0, 240.0]);
        layout.set_space(Space {
            width: 101.0,
            ..*layout.space()
        });
        assert_eq!(widths(&layout), [50.0, 50.0]);
        assert_eq!(layout.split(Side::Right, None), None);
    }

    #[test]
    fn windows_without_room_keep_the_sizes_the_user_chose() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        layout.split(Side::Right, None).unwrap();
        layout.grow(true, 10.0);
        let chosen = (*layout.space(), widths(&layout));
        for width in 1..=300 {
            layout.set_space(Space {
                width: f64::from(width),
                ..chosen.0
            });
            layout.grow(true, 1.0);
            layout.grow(true, -1.0);
            assert!(layout.is_sound(), "{width}");
        }
        layout.set_space(chosen.0);
        assert_eq!(widths(&layout), chosen.1);
    }

    #[test]
    fn a_window_moves_along_a_whole_edge() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        let below = layout.split(Side::Down, None).unwrap();
        layout.move_to(Side::Left);
        assert_eq!(layout.windows_of(0), [below, 1, right]);
        assert_eq!(widths(&layout), [333.0, 333.0, 333.0]);
        layout.move_to(Side::Down);
        let (windows, _) = layout.shown();
        assert_eq!(windows[2].0, below);
        assert_eq!(windows[2].1.width, 1001.0);
        assert!(layout.is_sound());
    }

    #[test]
    fn closing_gives_the_space_back_and_goes_to_the_window_before() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        let below = layout.split(Side::Down, None).unwrap();
        layout.set_focus(1);
        assert!(layout.close(1));
        assert_eq!(layout.focus(), below);
        assert_eq!(layout.windows_of(0), [right, below]);
        assert!(layout.close(below));
        assert_eq!(widths(&layout), [1001.0]);
        assert!(!layout.close(right));
        assert_eq!(layout.focus(), right);
    }

    #[test]
    fn closing_the_middle_joins_what_is_split_alike() {
        // a over (b beside (c over d)): without b, three lie one below the
        // other.
        let mut layout = layout();
        let b = layout.split(Side::Down, None).unwrap();
        let c = layout.split(Side::Right, None).unwrap();
        let d = layout.split(Side::Down, None).unwrap();
        layout.close(b);
        assert!(layout.is_sound());
        let heights: Vec<f64> = layout.shown().0.iter().map(|(_, r)| r.height).collect();
        assert_eq!(layout.windows_of(0), [1, c, d]);
        assert_eq!(heights, [200.0, 199.0, 200.0]);
    }

    #[test]
    fn a_window_that_closed_opens_where_it_stood() {
        for seed in 0..300_u64 {
            let mut state = seed;
            let mut roll = |sides: usize| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (state >> 33) as usize % sides
            };
            let mut layout = layout();
            layout.set_space(Space {
                width: 4001.0,
                height: 3001.0,
                ..*layout.space()
            });
            for _ in 0..1 + roll(7) {
                let windows = layout.windows_of(0);
                layout.set_focus(windows[roll(windows.len())]);
                let side = [Side::Left, Side::Down, Side::Up, Side::Right][roll(4)];
                if layout.split(side, None).is_some() && roll(3) == 0 {
                    layout.grow(side.beside(), 5.0);
                }
            }
            let (before, _) = layout.shown();
            let windows = layout.windows_of(0);
            let closed = windows[roll(windows.len())];
            let berth = layout.berth(closed).unwrap();
            layout.close(closed);
            let focus = layout.focus();
            let new = layout.reopen(&berth);
            assert!(layout.is_sound(), "seed {seed}");
            assert_eq!(layout.focus(), focus);
            let (after, _) = layout.shown();
            for ((id, was), (now, is)) in before.iter().zip(&after) {
                assert_eq!(if *id == closed { new } else { *id }, *now, "seed {seed}");
                let near = |a: f64, b: f64| (a - b).abs() <= 2.0;
                assert!(
                    near(was.x, is.x) && near(was.y, is.y) && near(was.width, is.width),
                    "seed {seed}: {was:?} {is:?}"
                );
            }
        }
    }

    #[test]
    fn a_window_whose_neighbours_or_tab_are_gone_opens_near_there() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        let below = layout.split(Side::Down, None).unwrap();
        let berth = layout.berth(below).unwrap();
        layout.close(below);
        layout.close(right);
        let new = layout.reopen(&berth);
        assert_eq!(layout.windows_of(0), [1, new]);

        let alone = layout.new_tab();
        let berth = layout.berth(alone).unwrap();
        layout.close(alone);
        assert_eq!(layout.tab_count(), 1);
        let new = layout.reopen(&berth);
        assert_eq!((layout.current(), layout.tab_of(new)), (0, Some(1)));
        assert!(layout.is_sound());
    }

    #[test]
    fn tabs_keep_their_windows_and_ids() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        layout.move_to_tab();
        assert_eq!((layout.current(), layout.focus()), (1, right));
        let third = layout.new_tab();
        assert_eq!(layout.tab_of(third), Some(2));
        layout.close(third);
        assert_eq!((layout.current(), layout.focus()), (1, right));
        layout.set_focus(1);
        assert_eq!(layout.current(), 0);
        layout.close_tab(0);
        assert_eq!((layout.tab_count(), layout.focus()), (1, right));
    }

    #[test]
    fn a_zoomed_window_is_alone_until_another_gets_the_keyboard() {
        let mut layout = layout();
        let right = layout.split(Side::Right, None).unwrap();
        layout.zoom();
        assert_eq!(layout.shown().0.len(), 1);
        assert_eq!(layout.shown().0[0].1.width, 1001.0);
        assert_eq!(layout.neighbour(Side::Left), Some(1));
        layout.set_focus(right);
        assert!(layout.is_zoomed());
        layout.set_focus(1);
        assert_eq!(layout.shown().0.len(), 2);
    }

    #[test]
    fn a_layout_that_does_not_hang_together_is_told() {
        let mut layout = layout();
        layout.split(Side::Right, None).unwrap();
        assert!(layout.is_sound());
        let mut broken = layout.clone();
        broken.current = 3;
        assert!(!broken.is_sound());
        let mut broken = layout.clone();
        broken.tabs[0].recent.pop();
        assert!(!broken.is_sound());
        let mut broken = layout;
        broken.tabs[0].root = Node::Split {
            beside: true,
            parts: Vec::new(),
        };
        assert!(!broken.is_sound());
    }
}
