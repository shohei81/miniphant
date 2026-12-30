//! Which keys do what, and where: the defaults of [`crate::command`] by mode,
//! and over them the user's own.

use crate::command::{self, Does, Spec, Table};
use crate::config::{Config, Keyboard};
use crate::key::{self, Code, Key, Signs, symbols, written};
use crate::{CommandInfo, Hint};

/// Where a key was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// In a terminal, where keys are otherwise text or a program's.
    Terminal,
    /// Beside an agent's own Normal mode, which has every key but the leader and
    /// `<C-w>`.
    Agent,
    /// In a text, a conversation or an empty window.
    Reading,
    Selecting,
    /// In a page that does not have the keyboard.
    Page,
    /// In one that has it, on the standard keyboard: every other key is the
    /// page's.
    InPage,
    /// In the sidebar and the overview.
    List,
    ListSelecting,
    /// In the composer's Normal mode.
    Composer,
    ComposerVisual,
    Insert,
    Picker,
    Card,
}

const SCOPES: [Scope; 13] = [
    Scope::Terminal,
    Scope::Agent,
    Scope::Reading,
    Scope::Selecting,
    Scope::Page,
    Scope::InPage,
    Scope::List,
    Scope::ListSelecting,
    Scope::Composer,
    Scope::ComposerVisual,
    Scope::Insert,
    Scope::Picker,
    Scope::Card,
];

/// What the keys for texts do in a page that does not have the keyboard.
const ON_PAGE: [&str; 20] = [
    "read.down",
    "read.up",
    "read.top",
    "read.bottom",
    "read.half_down",
    "read.half_up",
    "read.page_down",
    "read.page_up",
    "read.search",
    "read.search_back",
    "read.next_match",
    "read.previous_match",
    "read.copy_line",
    "read.quote",
    "read.open",
    "read.link",
    "read.reload",
    "read.close",
    "read.type",
    "read.cancel",
];

/// Those of them that count in one that has it.
const IN_PAGE: [&str; 6] = [
    "read.quote",
    "read.reload",
    "read.next_match",
    "read.previous_match",
    "jump.back",
    "jump.forward",
];

impl Scope {
    /// The modes whose keys work there, the nearest first.
    pub fn tables(self) -> &'static [Table] {
        use Table::{Card, Insert, List, Normal, Picker, Terminal, Text, Visual};
        match self {
            Self::Terminal => &[Terminal],
            Self::Agent | Self::Composer => &[Normal, Terminal],
            Self::Reading | Self::Page => &[Text, Normal, Terminal],
            Self::InPage => &[Text, Terminal],
            Self::Selecting => &[Visual, Text, Normal, Terminal],
            Self::List => &[List, Text, Normal, Terminal],
            Self::ListSelecting => &[Visual, List, Text, Normal, Terminal],
            Self::ComposerVisual => &[Visual, Normal, Terminal],
            Self::Insert => &[Insert, Terminal],
            Self::Picker => &[Picker],
            Self::Card => &[Card, Normal, Terminal],
        }
    }

    pub fn is_composer(self) -> bool {
        matches!(self, Self::Composer | Self::ComposerVisual)
    }

    fn is_list(self) -> bool {
        matches!(self, Self::List | Self::ListSelecting)
    }

    /// Whether what a mode's keys do can be done there.
    fn fits(self, table: Table, does: &Does, is_own: bool) -> bool {
        let Does::Command(name) = does else {
            return true;
        };
        match name.split('.').next() {
            _ if self == Self::InPage && table == Table::Text => IN_PAGE.contains(name),
            Some("page") if table == Table::Text => self == Self::Page,
            Some("read") if self == Self::Page && !is_own => ON_PAGE.contains(name),
            Some("edit") => self.is_composer(),
            Some("insert") => self.is_composer() || self == Self::Insert,
            Some("pick") => self == Self::Picker,
            Some("card") => self == Self::Card,
            Some("group") => self.is_list(),
            Some("session") if table == Table::Visual => self == Self::ListSelecting,
            Some("read") if is_own => true,
            Some("read") if self == Self::ComposerVisual => {
                !matches!(*name, "read.search" | "read.search_back")
                    && !matches!(*name, "read.next_match" | "read.previous_match")
            }
            Some("read") => !matches!(self, Self::Agent | Self::Terminal | Self::Insert),
            _ => true,
        }
    }

    /// Whether a default of Normal mode may begin with this key there. On a card
    /// a letter could be of a word that answers it.
    pub fn begins(self, key: Key, leader: Key) -> bool {
        match self {
            Self::Agent => key == leader || key == Key::ctrl('w'),
            Self::Card => key == leader || key.is_chord() || key.is(Code::Char(':')),
            _ => true,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Bind {
    pub keys: Vec<Key>,
    pub does: Does,
    pub from: Origin,
}

/// Who bound a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Default,
    /// It was a default before.
    Before,
    File,
    /// `:map`, for as long as the app runs.
    Line,
}

impl Origin {
    pub fn is_own(self) -> bool {
        matches!(self, Self::File | Self::Line)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Keymap {
    leader: Vec<Key>,
    is_vim: bool,
    /// What works in each of [`SCOPES`]. Of the same keys the first counts.
    places: Vec<Vec<Bind>>,
    /// The keys of each mode, for the lists.
    tables: Vec<(Table, Vec<Bind>)>,
}

/// What keys typed so far lead to.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Hit<'a> {
    pub bind: Option<&'a Bind>,
    /// Longer ones start with them too.
    pub more: bool,
    /// The user took them away.
    pub dead: bool,
}

impl<'a> Hit<'a> {
    pub fn any(self) -> bool {
        self.bind.is_some() || self.more
    }

    pub fn command(self) -> Option<&'static str> {
        match self.bind?.does {
            Does::Command(name) => Some(name),
            _ => None,
        }
    }
}

/// A map of the user's: its mode, keys and what they do.
pub(crate) type Map = (Table, Vec<Key>, Does);

impl Keymap {
    /// The configuration over the defaults, and over it what was mapped since.
    pub fn new(config: &Config, mapped: &[Map], mac: bool) -> Self {
        let leader = config.leader;
        let is_vim = config.options.keyboard == Keyboard::Vim;
        let mut own: Vec<(Table, Bind)> = Vec::new();
        let from_file = config.keys.iter().map(|map| (map, Origin::File));
        for ((table, keys, does), from) in
            from_file.chain(mapped.iter().map(|map| (map, Origin::Line)))
        {
            if table.is_vims() && !is_vim {
                continue;
            }
            own.retain(|(other, bind)| other != table || bind.keys != *keys);
            let bind = Bind {
                keys: keys.clone(),
                does: does.clone(),
                from,
            };
            own.push((*table, bind));
        }
        let defaults = if is_vim {
            defaults(leader, config.options.window_keys, mac)
        } else {
            standard(mac)
        };
        let old = if is_vim { command::OLD } else { &[] };
        let old = binds(old, leader, Origin::Before);
        let is_taken = |table: Table, keys: &[Key]| {
            own.iter()
                .any(|(other, bind)| *other == table && bind.keys == keys)
        };

        let places = SCOPES.into_iter().map(|scope| {
            let tables = scope.tables();
            let mut place: Vec<Bind> = Vec::new();
            // A nearer mode's key hides that of the others.
            let hides = |at: usize, keys: &[Key]| tables[..at].iter().any(|t| is_taken(*t, keys));
            for (at, table) in tables.iter().enumerate() {
                let own = own.iter().filter(|(other, bind)| {
                    other == table
                        && bind.does != Does::Nothing
                        && scope.fits(*table, &bind.does, true)
                        && !hides(at, &bind.keys)
                });
                place.extend(own.map(|(_, bind)| bind.clone()));
            }
            // `d` ends what is selected, and does not wait for `dd`.
            let mut selecting: Vec<Vec<Key>> = Vec::new();
            for (at, table) in tables.iter().enumerate() {
                let taken_away = own
                    .iter()
                    .filter(|(other, bind)| other == table && bind.does == Does::Nothing);
                place.extend(taken_away.map(|(_, bind)| bind.clone()));
                let all = defaults.iter().filter(|(other, _)| other == table);
                let free = all.map(|(_, bind)| bind).filter(|bind| {
                    !selecting.iter().any(|keys| bind.keys.starts_with(keys))
                        && (!is_vim && scope != Scope::InPage
                            || scope.fits(*table, &bind.does, false))
                        && (*table != Table::Normal || scope.begins(bind.keys[0], leader))
                        && !hides(at + 1, &bind.keys)
                });
                place.extend(free.cloned());
                if *table == Table::Visual {
                    selecting = place.iter().map(|bind| bind.keys.clone()).collect();
                }
            }
            if tables.contains(&Table::Normal) {
                let free = old.iter().filter(|bind| !hides(tables.len(), &bind.keys));
                place.extend(free.cloned());
            }
            place
        });
        let places = places.collect();
        let tables = Table::ALL.into_iter().map(|table| {
            let mine = own.iter().filter(|(other, _)| *other == table);
            let mut binds: Vec<Bind> = mine.map(|(_, bind)| bind.clone()).collect();
            let all = defaults.iter().filter(|(other, _)| *other == table);
            let free = all.filter(|(_, bind)| !is_taken(table, &bind.keys));
            binds.extend(free.map(|(_, bind)| bind.clone()));
            (table, binds)
        });
        let tables = tables.collect();
        Self {
            leader: vec![leader],
            is_vim,
            places,
            tables,
        }
    }

    fn binds(&self, scope: Scope) -> &[Bind] {
        let at = SCOPES.iter().position(|other| *other == scope);
        &self.places[at.unwrap_or_default()]
    }

    /// The keys that work in a place, by their modes, without those that others
    /// hide.
    pub fn here(&self, scope: Scope) -> Vec<(Table, Vec<&Bind>)> {
        let tables = scope.tables().iter();
        let mut parts: Vec<(Table, Vec<&Bind>)> =
            tables.map(|table| (*table, Vec::new())).collect();
        let mut seen: Vec<&[Key]> = Vec::new();
        for bind in self.binds(scope) {
            if seen.contains(&&bind.keys[..]) || bind.from == Origin::Before {
                continue;
            }
            seen.push(&bind.keys);
            let is_in = |binds: &[Bind]| {
                let mut same = binds.iter();
                same.any(|other| other.keys == bind.keys && other.does == bind.does)
            };
            let part = parts.iter_mut().find(|(table, _)| {
                let mut tables = self.tables.iter();
                tables.any(|(other, binds)| other == table && is_in(binds))
            });
            if let Some((_, binds)) = part {
                binds.push(bind);
            }
        }
        parts
    }

    /// The keys of each mode, the user's own first.
    pub fn tables(&self) -> &[(Table, Vec<Bind>)] {
        &self.tables
    }

    pub fn look(&self, scope: Scope, keys: &[Key]) -> Hit<'_> {
        let mut hit = Hit::default();
        for bind in self.binds(scope) {
            if !bind.keys.starts_with(keys) {
                continue;
            }
            if bind.keys.len() > keys.len() {
                hit.more |= bind.does != Does::Nothing;
            } else if hit.bind.is_none() && !hit.dead {
                match bind.does {
                    Does::Nothing => hit.dead = true,
                    _ => hit.bind = Some(bind),
                }
            }
        }
        hit
    }

    /// Which of these commands one key is there; several may be bound to it, of
    /// which only one makes sense at a time.
    pub fn means(&self, scope: Scope, key: Key, among: &[&str]) -> Option<&'static str> {
        let binds = self.binds(scope).iter();
        let mut binds = binds.filter(|bind| bind.keys == [key]);
        binds.find_map(|bind| match bind.does {
            Does::Command(name) if among.contains(&name) => Some(Some(name)),
            Does::Command(_) => None,
            _ => Some(None),
        })?
    }

    /// What may follow the keys typed so far.
    pub fn hints(&self, scope: Scope, typed: &[Key], japanese: bool, signs: Signs) -> Vec<Hint> {
        struct Next<'a> {
            key: Key,
            binds: Vec<&'a Bind>,
        }
        let mut next: Vec<Next> = Vec::new();
        let now = self.binds(scope).iter();
        for bind in now.filter(|bind| bind.from != Origin::Before) {
            let Some(rest) = bind.keys.strip_prefix(typed) else {
                continue;
            };
            let Some(&key) = rest.first() else { continue };
            match next.iter_mut().find(|next| next.key == key) {
                Some(next) => {
                    if next.binds.iter().all(|other| other.keys != bind.keys) {
                        next.binds.push(bind);
                    }
                }
                None => next.push(Next {
                    key,
                    binds: vec![bind],
                }),
            }
        }
        for next in &mut next {
            next.binds.retain(|bind| bind.does != Does::Nothing);
        }
        next.retain(|next| !next.binds.is_empty());
        // Nine lines that differ by a number say no more than one.
        let tabs = |next: &Next| match next.binds[..] {
            [
                Bind {
                    does: Does::Command(name),
                    ..
                },
            ] => name.strip_prefix("tab.")?.parse::<u8>().ok(),
            _ => None,
        };
        let all_tabs = next.iter().filter_map(tabs).count() == 9;
        next.iter()
            .filter(|next| !all_tabs || tabs(next).is_none_or(|tab| tab == 1))
            .map(|next| {
                let length = typed.len() + 1;
                if let Some(bind) = next.binds.iter().find(|bind| bind.keys.len() == length) {
                    let title = title(&bind.does, japanese);
                    let icon = match bind.does {
                        Does::Command(name) => command::find(name).and_then(Spec::icon),
                        _ => None,
                    };
                    return match tabs(next) {
                        Some(1) if all_tabs => Hint {
                            keys: "1…9".into(),
                            shown: "1…9".into(),
                            text: title.replace('1', "1…9"),
                            group: false,
                            icon: icon.map(Into::into),
                        },
                        _ => Hint {
                            keys: next.key.to_string(),
                            shown: symbols(&[next.key], signs),
                            text: title,
                            group: false,
                            icon: icon.map(Into::into),
                        },
                    };
                }
                let mut keys = typed.to_vec();
                keys.push(next.key);
                let count = next.binds.len();
                let name = match self.group(&keys, japanese) {
                    Some(name) => name.into(),
                    None if japanese => format!("{count}個"),
                    None => format!("{count} more"),
                };
                Hint {
                    keys: next.key.to_string(),
                    shown: symbols(&[next.key], signs),
                    text: name,
                    group: true,
                    icon: self.group_icon(&keys).map(Into::into),
                }
            })
            .collect()
    }

    /// Keys as the list of commands writes them, with `<leader>`.
    pub fn general(&self, keys: &[Key]) -> String {
        match keys.strip_prefix(&self.leader[..]) {
            Some(rest) => format!("<leader>{}", written(rest)),
            None => written(keys),
        }
    }

    fn group(&self, keys: &[Key], japanese: bool) -> Option<&'static str> {
        command::group(&self.general(keys), japanese)
    }

    fn group_icon(&self, keys: &[Key]) -> Option<&'static str> {
        command::group_icon(&self.general(keys))
    }

    pub fn commands(&self, japanese: bool, signs: Signs) -> Vec<CommandInfo> {
        command::ALL
            .iter()
            .map(|spec: &Spec| {
                let keys = self.bound(spec.name);
                CommandInfo {
                    name: spec.name.into(),
                    title: spec.title(japanese).into(),
                    keys: keys.iter().map(|keys| written(keys)).collect(),
                    shown: keys.iter().map(|keys| symbols(keys, signs)).collect(),
                    icon: spec.icon().map(Into::into),
                }
            })
            .collect()
    }

    /// The keys that run a command, the user's own first. What only works on a
    /// selection is not among them, nor on the standard keyboard what only does
    /// in one place, unless the command does, too.
    pub fn bound(&self, command: &str) -> Vec<&[Key]> {
        let command = known(command);
        let is_local = self.is_vim || command::find(command).is_none_or(Spec::is_local);
        let tables = || {
            self.tables.iter().filter(move |(table, _)| {
                *table != Table::Visual
                    && (is_local || matches!(table, Table::Terminal | Table::Insert))
            })
        };
        let binds = |own: bool| {
            let all = tables().flat_map(|(_, binds)| binds);
            all.filter(move |bind| bind.from.is_own() == own)
        };
        let mut keys: Vec<&[Key]> = Vec::new();
        let does = Does::Command(command);
        for bind in binds(true).chain(binds(false)) {
            if bind.does == does && !keys.contains(&&bind.keys[..]) {
                keys.push(&bind.keys);
            }
        }
        keys
    }

    /// The first key of a command where the keyboard is.
    pub fn key_of(&self, scope: Scope, command: &str) -> Option<&[Key]> {
        let mut binds = self.binds(scope).iter();
        let does = Does::Command(known(command));
        let runs = |bind: &&Bind| {
            bind.from != Origin::Before
                && bind.does == does
                && self
                    .look(scope, &bind.keys)
                    .bind
                    .is_some_and(|first| std::ptr::eq(first, *bind))
        };
        binds.find(runs).map(|bind| &bind.keys[..])
    }
}

fn known(command: &str) -> &'static str {
    command::find(command).map_or("", |spec| spec.name)
}

/// What keys do, in words.
pub(crate) fn title(does: &Does, japanese: bool) -> String {
    match does {
        Does::Command(name) => match command::find(name) {
            Some(spec) => spec.title(japanese).into(),
            None => (*name).into(),
        },
        does => does.written(),
    }
}

/// The defaults of every mode, in the order they are listed.
fn defaults(leader: Key, window_keys: bool, mac: bool) -> Vec<(Table, Bind)> {
    let mut all: Vec<(Table, Bind)> = Vec::new();
    for spec in command::ALL {
        let mut add = |keys: &str| {
            let of = [(keys, spec.name)];
            let bound = binds(&of, leader, Origin::Default);
            // The leader alone moves nothing.
            let bound = bound.into_iter().filter(|bind| bind.keys != [leader]);
            all.extend(bound.map(|bind| (spec.table(), bind)));
        };
        for keys in spec.keys {
            add(keys);
            if let Some(rest) = keys.strip_prefix("<C-w>")
                && spec.table() == Table::Normal
            {
                let other = format!("<leader>w{rest}");
                if !spec.keys.contains(&&*other) {
                    add(&other);
                }
            }
        }
    }
    let mut more = |table: Table, keys: &[(&str, &'static str)]| {
        let bound = binds(keys, leader, Origin::Default);
        all.extend(bound.into_iter().map(|bind| (table, bind)));
    };
    for (table, keys) in command::MORE {
        more(*table, keys);
    }
    if window_keys {
        more(Table::Terminal, command::WINDOW_KEYS);
    }
    if mac {
        more(Table::Terminal, command::MAC);
    }
    all
}

/// Those of the standard keyboard.
fn standard(mac: bool) -> Vec<(Table, Bind)> {
    let mut all = Vec::new();
    for (table, commands) in command::STANDARD {
        for (command, on_a_mac, elsewhere) in *commands {
            let keys = if mac { on_a_mac } else { elsewhere };
            let keys: Vec<_> = keys
                .split_whitespace()
                .map(|keys| (keys, *command))
                .collect();
            let bound = binds(&keys, ' '.into(), Origin::Default);
            all.extend(bound.into_iter().map(|bind| (*table, bind)));
        }
    }
    all
}

fn binds(all: &[(&str, &'static str)], leader: Key, from: Origin) -> Vec<Bind> {
    let read = all.iter().filter_map(|(keys, command)| {
        let keys = key::read(keys, Some(leader));
        debug_assert!(keys.is_ok(), "{keys:?}");
        Some(Bind {
            keys: keys.ok()?,
            does: Does::Command(command),
            from,
        })
    });
    read.collect()
}
