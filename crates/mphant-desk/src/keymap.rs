//! Which keys stand for which command, and where.

use crate::command::{self, Spec};
use crate::config::{Bound, Config};
use crate::key::{self, Key, symbols, written};
use crate::{CommandInfo, Hint};

/// Where a key was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Where keys are otherwise text, or a program's.
    Always,
    /// Beside an agent's own Normal mode.
    Normal,
    /// In a text or a conversation; the keys of `Normal` work there too.
    Reading,
    /// In the sidebar and the overview, those of `Reading` too.
    Sidebar,
    /// In the composer's Normal mode, those of `Normal` too.
    Composer,
}

#[derive(Debug)]
struct Bind {
    keys: Vec<Key>,
    command: &'static str,
    own: bool,
}

/// In each list the user's own keys come first.
#[derive(Debug, Default)]
pub(crate) struct Keymap {
    leader: Vec<Key>,
    always: Vec<Bind>,
    normal: Vec<Bind>,
    reading: Vec<Bind>,
    sidebar: Vec<Bind>,
    composer: Vec<Bind>,
    /// The defaults of before, where nothing above has taken them.
    old: Vec<Bind>,
}

/// What keys typed so far lead to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Hit {
    pub command: Option<&'static str>,
    /// Longer ones start with them too.
    pub more: bool,
    /// The user bound the command to them.
    pub own: bool,
}

impl Hit {
    pub fn any(self) -> bool {
        self.command.is_some() || self.more
    }
}

impl Keymap {
    /// The configuration over the defaults. `always` are the keys the app
    /// found in the terminal's configuration.
    pub fn new(config: &Config, always: &[(Key, String)]) -> Self {
        let mut normal = Vec::new();
        let mut reading = Vec::new();
        for spec in command::ALL {
            let binds = if spec.reads() {
                &mut reading
            } else {
                &mut normal
            };
            for keys in spec.keys {
                let mut add = |keys: &str| {
                    let keys = key::read(keys, Some(config.leader));
                    debug_assert!(keys.is_ok(), "{keys:?}");
                    binds.extend(keys.map(|keys| (keys, spec.name)));
                };
                add(keys);
                if let Some(rest) = keys.strip_prefix("<C-w>") {
                    add(&format!("<leader>w{rest}"));
                }
            }
        }
        let more = |keys: &'static [(&'static str, &'static str)]| {
            keys.iter().filter_map(|(keys, command)| {
                let keys = key::read(keys, Some(config.leader));
                debug_assert!(keys.is_ok(), "{keys:?}");
                let keys = keys.ok()?;
                // What the user bound beside an agent holds here too.
                let is_free = config.normal.iter().all(|(taken, _)| *taken != keys);
                is_free.then_some((keys, *command))
            })
        };
        reading.extend(more(command::READING));
        let old = merged(&config.normal, more(command::OLD));
        let always = always.iter().filter_map(|(key, name)| {
            let command = command::find(name)?.name;
            Some((vec![key.canonical()], command))
        });
        Self {
            leader: vec![config.leader],
            always: merged(&config.always, always),
            normal: merged(&config.normal, normal),
            // A key the user gave another meaning in texts has it there too.
            sidebar: merged(&config.reading, more(command::SIDEBAR)),
            composer: merged(&[], more(command::READING))
                .into_iter()
                .filter(|bind| config.reading.iter().all(|(taken, _)| *taken != bind.keys))
                .collect(),
            reading: merged(&config.reading, reading),
            old,
        }
    }

    fn binds(&self, scope: Scope) -> impl Iterator<Item = &Bind> {
        let lists: [&[Bind]; 3] = match scope {
            Scope::Always => [&self.always, &[], &[]],
            Scope::Normal => [&self.normal, &[], &[]],
            Scope::Reading => [&self.reading, &self.normal, &[]],
            Scope::Sidebar => [&self.sidebar, &self.reading, &self.normal],
            Scope::Composer => [&self.composer, &self.normal, &[]],
        };
        lists.into_iter().flatten()
    }

    pub fn look(&self, scope: Scope, keys: &[Key]) -> Hit {
        let mut hit = Hit::default();
        let old = self.old.iter().filter(|_| scope != Scope::Always);
        for bind in self.binds(scope).chain(old) {
            if !bind.keys.starts_with(keys) {
                continue;
            }
            if bind.keys.len() > keys.len() {
                hit.more = true;
            } else if hit.command.is_none() {
                hit.command = Some(bind.command);
                hit.own = bind.own;
            }
        }
        hit
    }

    /// What may follow the keys typed so far.
    pub fn hints(&self, scope: Scope, typed: &[Key], japanese: bool, mac: bool) -> Vec<Hint> {
        struct Next<'a> {
            key: Key,
            binds: Vec<&'a Bind>,
        }
        let mut next: Vec<Next> = Vec::new();
        for bind in self.binds(scope) {
            let Some(rest) = bind.keys.strip_prefix(typed) else {
                continue;
            };
            let Some(&key) = rest.first() else { continue };
            match next.iter_mut().find(|next| next.key == key) {
                Some(next) => next.binds.push(bind),
                None => next.push(Next {
                    key,
                    binds: vec![bind],
                }),
            }
        }
        // Nine lines that differ by a number say no more than one.
        let tabs = |next: &Next| match next.binds[..] {
            [bind] => bind.command.strip_prefix("tab.")?.parse::<u8>().ok(),
            _ => None,
        };
        let all_tabs = next.iter().filter_map(tabs).count() == 9;
        next.iter()
            .filter(|next| !all_tabs || tabs(next).is_none_or(|tab| tab == 1))
            .map(|next| {
                let length = typed.len() + 1;
                if let Some(bind) = next.binds.iter().find(|bind| bind.keys.len() == length) {
                    let title = title(bind.command, japanese);
                    let icon = command::find(bind.command).and_then(Spec::icon);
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
                            shown: symbols(&[next.key], mac),
                            text: title.into(),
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
                    shown: symbols(&[next.key], mac),
                    text: name,
                    group: true,
                    icon: self.group_icon(&keys).map(Into::into),
                }
            })
            .collect()
    }

    /// Keys as the list of commands writes them, with `<leader>`.
    fn general(&self, keys: &[Key]) -> String {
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

    pub fn commands(&self, japanese: bool, mac: bool) -> Vec<CommandInfo> {
        command::ALL
            .iter()
            .map(|spec: &Spec| {
                let keys = self.bound(spec.name);
                CommandInfo {
                    name: spec.name.into(),
                    title: spec.title(japanese).into(),
                    keys: keys.iter().map(|keys| written(keys)).collect(),
                    shown: keys.iter().map(|keys| symbols(keys, mac)).collect(),
                    icon: spec.icon().map(Into::into),
                }
            })
            .collect()
    }

    /// The keys that run a command, the user's own first.
    pub fn bound(&self, command: &str) -> Vec<&[Key]> {
        let mut keys: Vec<&[Key]> = Vec::new();
        for bind in self.binds(Scope::Reading).chain(&self.always) {
            if bind.command == command && !keys.contains(&&bind.keys[..]) {
                keys.push(&bind.keys);
            }
        }
        keys
    }
}

fn title(command: &'static str, japanese: bool) -> &'static str {
    command::find(command).map_or(command, |spec| spec.title(japanese))
}

/// What the user bound, then the defaults for all other keys.
fn merged(
    own: &[Bound],
    defaults: impl IntoIterator<Item = (Vec<Key>, &'static str)>,
) -> Vec<Bind> {
    let mut binds: Vec<Bind> = own
        .iter()
        .filter_map(|(keys, command)| {
            Some(Bind {
                keys: keys.clone(),
                command: (*command)?,
                own: true,
            })
        })
        .collect();
    binds.extend(
        defaults
            .into_iter()
            .filter(|(keys, _)| own.iter().all(|(taken, _)| taken != keys))
            .map(|(keys, command)| Bind {
                keys,
                command,
                own: false,
            }),
    );
    binds
}
