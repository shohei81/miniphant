//! The user's devices and machines, as a device or a hub knows them: signed
//! entries, and whose are believed. Everything about who is let in by them
//! depends on this file, so it does no I/O and has no clock of its own.
//!
//! A device is trusted, a *member*, when one comes to it by the word of
//! members, step by step, from a *founder*: on a device that is itself, on a
//! hub whom somebody at the machine brought. A removal is for good, and with a
//! device goes whoever stands by its word alone. No date decides about any of
//! that: dates come from clocks that are wrong and from thieves. They only tell
//! the latest of several names and addresses.

mod keeper;

pub use keeper::{
    Circle, CircleDevice, CircleMachine, CircleSink, Joining, Newcomer, OwnDevice, Sharing,
};

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use aws_lc_rs::rand;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mphant_protocol::DeviceKind;
use mphant_protocol::ask::shown_name;
use mphant_protocol::circle::{Entry, Fingerprint, Id, LoginKey, MAX_LETTER};
use mphant_protocol::login::Address;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// What stands before the text that is signed. What TLS has the same kind of
/// key sign begins with spaces: neither can be taken for the other.
const PURPOSE: &[u8] = b"mphant circle 1\0";
/// The same for what a login key signs: the id it belongs to.
const LOGIN: &[u8] = b"mphant circle 1 login\0";

/// The longest text of an entry.
const MAX_SAID: usize = 512;
/// The most entries of one author, and of all, removals aside.
const MAX_BY_ONE: usize = 128;
const MAX_ENTRIES: usize = 384;
/// Their size in all, as JSON.
const MAX_BYTES: usize = 192 * 1024;
/// The most removals of ids nobody has heard of, by one author and in all.
const MAX_UNHEARD: usize = 32;
const MAX_UNHEARD_IN_ALL: usize = 128;
/// The most that is kept of what those said who are out, and its size.
const MAX_BEFORE: usize = 256;
const MAX_BEFORE_BYTES: usize = 128 * 1024;
const MAX_MEMBERS: usize = 32;
const MAX_MACHINES: usize = 64;
/// The most removals by one author when there are many, and how many that is.
const MAX_GONE_BY_ONE: usize = 32;
const MANY_GONE: usize = 256;
/// The most that is kept of the removals by those who left.
const MAX_GONE_BY_LEFT: usize = 128;
/// The longest removal, as JSON: one without anything beside is shorter.
const MAX_GONE_SIZE: usize = 400;
/// The most removals by others that one signs anew for whom it came by.
const MAX_ANEW: usize = 16;
/// The most that are remembered as out whom no entry names any more.
const MAX_OUT: usize = 1024;
/// The most that is looked at of what somebody hands over at once: more than
/// a book has.
pub const MAX_BATCH: usize = 4096;

/// The room for what else is in a letter.
const BESIDE: usize = 4 * 1024;

/// The most steps that are gone to find out who is trusted, and for one that
/// several removed.
const MAX_STEPS: usize = 4096;
const MAX_STEPS_ASIDE: usize = 512;

/// In milliseconds.
const DAY: u64 = 24 * 60 * 60 * 1000;

/// What a device says, with when, by its own clock, in milliseconds since the
/// Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    at: u64,
    #[serde(flatten)]
    what: What,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum What {
    /// About the author itself. It gives no trust.
    Card {
        /// The key it logs in with.
        login: LoginKey,
        /// By that key, in base64: nobody has another's on their card.
        login_sig: String,
        name: String,
        kind: DeviceKind,
        /// The machine it runs on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub: Option<Fingerprint>,
    },
    /// Another id, with this login key and no other, is one of the user's
    /// devices.
    Member {
        id: Id,
        login: LoginKey,
    },
    /// It is none any more, for good. By itself: it left.
    Gone {
        id: Id,
        /// The key it logged in with, for hubs that never saw its card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        login: Option<LoginKey>,
    },
    Machine {
        hub: Fingerprint,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<Address>,
    },
    MachineGone {
        hub: Fingerprint,
    },
    /// Of a later version: kept and passed on, never acted on.
    #[serde(other)]
    Unknown,
}

/// What an author has one entry about, the latest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Card,
    Member(Id),
    Gone(Id),
    Machine(Fingerprint),
    Other([u8; 32]),
}

/// When something was said, and its digest for two at once.
type Order = (u64, [u8; 32]);

#[derive(Debug, Clone)]
struct Kept {
    entry: Entry,
    at: u64,
    what: What,
    hash: [u8; 32],
    /// As JSON.
    size: usize,
}

impl Kept {
    /// Reads what is known to be signed by its author; none for what nobody
    /// may say.
    fn read(entry: &Entry) -> Option<Self> {
        let Said { at, what } = serde_json::from_str(&entry.said).ok()?;
        let is_shown = |name: &str| cleaned(name).as_deref() == Some(name);
        let fine = match &what {
            What::Card { name, .. } => is_shown(name),
            What::Machine { name, address, .. } => {
                is_shown(name) && address.as_ref().is_none_or(Address::valid)
            }
            What::Member { id, .. } => *id != entry.by,
            _ => true,
        };
        let size = serde_json::to_string(entry).map_or(0, |json| json.len() + 1);
        let fine = fine && !(matches!(what, What::Gone { .. }) && size > MAX_GONE_SIZE);
        fine.then(|| Self {
            hash: hash(entry),
            size,
            entry: entry.clone(),
            at,
            what,
        })
    }

    /// What it would be about, before it is signed.
    fn unsaid(by: Id, what: What) -> Self {
        Self {
            entry: Entry {
                said: String::new(),
                by,
                sig: String::new(),
            },
            at: 0,
            what,
            hash: [0; 32],
            size: 0,
        }
    }

    fn by(&self) -> Id {
        self.entry.by
    }

    fn slot(&self) -> Slot {
        match &self.what {
            What::Card { .. } => Slot::Card,
            What::Member { id, .. } => Slot::Member(*id),
            What::Gone { id, .. } => Slot::Gone(*id),
            What::Machine { hub, .. } | What::MachineGone { hub } => Slot::Machine(*hub),
            What::Unknown => Slot::Other(self.hash),
        }
    }

    /// The later of two is the one that counts.
    fn order(&self) -> Order {
        (self.at, self.hash)
    }

    /// Whether whoever says so has the login key on its card.
    fn is_its_login(&self) -> bool {
        let What::Card {
            login, login_sig, ..
        } = &self.what
        else {
            return true;
        };
        let sig = STANDARD.decode(login_sig).unwrap_or_default();
        let key = UnparsedPublicKey::new(&ED25519, login.0);
        key.verify(&of_login(&self.by()), &sig).is_ok()
    }

    fn is_gone(&self) -> bool {
        matches!(self.what, What::Gone { .. })
    }
}

/// What the login key of a device signs to be on the card of `id`.
pub fn of_login(id: &Id) -> Vec<u8> {
    [LOGIN, &id.0].concat()
}

fn hash(entry: &Entry) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(entry.by.0);
    hash.update((entry.said.len() as u64).to_be_bytes());
    hash.update(&entry.said);
    hash.update(&entry.sig);
    hash.finalize().into()
}

/// A name as it stands in an entry.
fn cleaned(name: &str) -> Option<String> {
    let name = shown_name(name)?;
    // Where it was cut, there may be a space.
    Some(name.trim_end().to_owned())
}

/// The key of this device's [`Id`]: a secret, wiped from memory when dropped.
pub struct Signer {
    seed: Zeroizing<[u8; 32]>,
    pair: Ed25519KeyPair,
    id: Id,
}

impl Signer {
    pub fn generate() -> Self {
        let mut seed = [0; 32];
        rand::fill(&mut seed).expect("the system has random numbers");
        Self::from_seed(seed)
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).expect("any 32 bytes are a seed");
        let id = pair.public_key().as_ref().try_into();
        Self {
            seed: Zeroizing::new(seed),
            pair,
            id: Id(id.expect("such a key has 32 bytes")),
        }
    }

    pub fn seed(&self) -> [u8; 32] {
        *self.seed
    }

    pub fn id(&self) -> Id {
        self.id
    }

    /// Says `what` at a time, for whoever is to read it on its own.
    pub fn say(&self, at: u64, mut what: What) -> Entry {
        if let What::Card { name, .. } | What::Machine { name, .. } = &mut what {
            *name = cleaned(name).unwrap_or_else(|| "?".to_owned());
        }
        let mut said = Said { at, what };
        let said = loop {
            let text = serde_json::to_string(&said).expect("it is JSON");
            // A long name beside many addresses.
            match &mut said.what {
                What::Card { name, .. } | What::Machine { name, .. } if text.len() > MAX_SAID => {
                    name.pop();
                    let end = name.trim_end().len();
                    name.truncate(end);
                }
                _ => break text,
            }
        };
        let signed = self.pair.sign(&[PURPOSE, said.as_bytes()].concat());
        Entry {
            said,
            by: self.id,
            sig: STANDARD.encode(signed),
        }
    }
}

/// Whether `by` signed the text. To be asked before anything else is done with
/// it.
fn is_signed(entry: &Entry) -> bool {
    let Ok(sig) = STANDARD.decode(&entry.sig) else {
        return false;
    };
    let text = [PURPOSE, entry.said.as_bytes()].concat();
    let key = UnparsedPublicKey::new(&ED25519, entry.by.0);
    key.verify(&text, &sig).is_ok()
}

/// The word of a device on itself, read and proven; not whether it is trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: Id,
    pub login: LoginKey,
    pub name: String,
    pub kind: DeviceKind,
    pub hub: Option<Fingerprint>,
}

impl Card {
    pub fn read(entry: &Entry) -> Option<Self> {
        if entry.said.len() > MAX_SAID || !is_signed(entry) {
            return None;
        }
        Self::of(&Kept::read(entry).filter(Kept::is_its_login)?)
    }

    fn of(kept: &Kept) -> Option<Self> {
        match &kept.what {
            What::Card {
                login,
                name,
                kind,
                hub,
                ..
            } => Some(Self {
                id: kept.by(),
                login: *login,
                name: name.clone(),
                kind: *kind,
                hub: *hub,
            }),
            _ => None,
        }
    }
}

/// Whether `entry` says that `id` was removed, and somebody signed that.
pub fn says_gone(entry: &Entry, id: Id) -> bool {
    entry.said.len() <= MAX_SAID
        && is_signed(entry)
        && matches!(Kept::read(entry), Some(kept) if kept.slot() == Slot::Gone(id))
}

/// A machine of the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub hub: Fingerprint,
    pub name: String,
    pub address: Option<Address>,
    /// Who said so last, and when.
    pub by: Id,
    pub at: u64,
}

/// One that was removed just now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub id: Id,
    /// What it was called, when that was known.
    pub name: Option<String>,
    /// The keys it logged in with.
    pub logins: BTreeSet<LoginKey>,
    pub by: Id,
    /// What that one is called.
    pub by_name: Option<String>,
}

/// What came of a change.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Taken {
    /// The book is another now.
    pub changed: bool,
    pub removed: Vec<Removed>,
    /// Whoever is no member any more, those who fell with one that was
    /// removed among them.
    pub lost: Vec<Card>,
}

/// Why a whole book was not taken over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotTaken {
    /// Whoever brings it is out here, by this entry, or was shut out at this
    /// machine.
    Out(Option<Entry>),
    /// It does not say who it is.
    Nameless,
}

impl fmt::Display for NotTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Out(_) => "this device was removed from the user's devices here",
            Self::Nameless => "this device does not say who it is",
        })
    }
}

/// One that is out for good, or at this machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Out {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    logins: BTreeSet<LoginKey>,
    /// Who removed it. Empty for one that left, or that the machine shut out.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    by: BTreeSet<Id>,
    /// By its own word: what it said before counts on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    left: bool,
    /// At this machine alone, whatever anybody says.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    here: bool,
    /// It said who it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    known: bool,
}

impl Out {
    /// Whether somebody else put it out.
    fn is_removed(&self) -> bool {
        self.here || !self.by.is_empty()
    }
}

/// See the [module](self).
#[derive(Debug, Clone, Default)]
pub struct Book {
    /// Trusted without anybody's word. One that is out stays here for those
    /// who took its place.
    founders: BTreeSet<Id>,
    entries: BTreeMap<(Id, Slot), Kept>,
    /// Never forgotten.
    out: BTreeMap<Id, Out>,
    /// Login keys that are no member's at this machine, by whatever id.
    shut_out: BTreeSet<LoginKey>,
    /// Counted from the above.
    counted: Counted,
}

#[derive(Debug, Clone, Default)]
struct Counted {
    /// Who can be come to, or could if nobody had put them out.
    placed: BTreeSet<Id>,
    members: BTreeSet<Id>,
    /// They would be, but do not say yet who they are.
    awaited: BTreeSet<Id>,
    /// By whose word somebody has a place, whether they have one or not.
    led: BTreeSet<Id>,
}

/// As it is kept on the disk.
#[derive(Serialize, Deserialize)]
struct Stored {
    founders: BTreeSet<Id>,
    entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gone: Vec<Gone>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    shut_out: BTreeSet<LoginKey>,
}

#[derive(Serialize, Deserialize)]
struct Gone {
    id: Id,
    #[serde(flatten)]
    how: Out,
}

impl Serialize for Book {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let gone = self.out.iter();
        let stored = Stored {
            founders: self.founders.clone(),
            entries: self.entries(),
            gone: gone
                .map(|(&id, how)| Gone {
                    id,
                    how: how.clone(),
                })
                .collect(),
            shut_out: self.shut_out.clone(),
        };
        stored.serialize(to)
    }
}

impl<'de> Deserialize<'de> for Book {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let stored = Stored::deserialize(from)?;
        // Each was verified before it was kept.
        let kept = stored.entries.iter().filter_map(Kept::read);
        let mut book = Self {
            founders: stored.founders,
            entries: kept.map(|kept| ((kept.by(), kept.slot()), kept)).collect(),
            out: stored
                .gone
                .into_iter()
                .map(|one| (one.id, one.how))
                .collect(),
            shut_out: stored.shut_out,
            counted: Counted::default(),
        };
        book.count();
        Ok(book)
    }
}

impl Book {
    /// That of a device: it trusts itself.
    pub fn of(me: &Signer, card: What, now: u64) -> Self {
        let mut book = Self::default();
        book.founders.insert(me.id());
        book.count();
        book.say(me, card, now);
        book
    }

    /// Takes in what somebody handed over, whoever that was: only what members
    /// signed changes anything.
    pub fn take(&mut self, entries: &[Entry], now: u64) -> Taken {
        let news = self.verified(entries, now);
        self.merge(news)
    }

    /// Trusts `id` outright, and with it whom it vouches for. Only when
    /// something else than this book proved whose it is.
    pub fn adopt(&mut self, id: Id, entries: &[Entry], now: u64) -> Result<Taken, NotTaken> {
        if self.is_out(&id) {
            return Err(NotTaken::Out(self.gone(&id).cloned()));
        }
        let mut next = self.clone();
        next.founders.insert(id);
        next.count();
        let mut taken = next.take(entries, now);
        if !next.counted.placed.contains(&id) {
            return Err(NotTaken::Nameless);
        }
        taken.changed = true;
        *self = next;
        Ok(taken)
    }

    /// Joins the devices of `id`, whose app let this one in: as
    /// [`adopt`](Self::adopt), and says so in the name of this one, so that
    /// whoever trusts it trusts them too. Of `id` alone: the others stand by the
    /// word of those who let them in, and go with them.
    pub fn join(
        &mut self,
        me: &Signer,
        id: Id,
        entries: &[Entry],
        now: u64,
    ) -> Result<Taken, NotTaken> {
        let taken = self.adopt(id, entries, now)?;
        self.vouch(me, id, now);
        self.founders.remove(&id);
        self.count();
        Ok(taken)
    }

    /// Says that `id` is one of the user's devices. Its card has to be here, or
    /// to come.
    pub fn vouch(&mut self, me: &Signer, id: Id, now: u64) {
        if let Some(login) = self.login(&id) {
            self.vouch_with(me, id, login, now);
        }
    }

    /// Not said again when it is said: it would look as if it came later. After
    /// what the other said of `me`, whichever clock is right.
    fn vouch_with(&mut self, me: &Signer, id: Id, login: LoginKey, now: u64) {
        let what = What::Member { id, login };
        let said = self.entries.get(&(me.id(), Slot::Member(id)));
        if said.is_none_or(|said| said.what != what) {
            let first = self.entries.get(&(id, Slot::Member(me.id())));
            let at = first.map_or(now, |first| now.max(first.at + 1));
            self.say(me, what, at);
        }
    }

    /// Lets in the device with this card.
    pub fn let_in(&mut self, me: &Signer, card: &Entry, now: u64) -> bool {
        let Some(Card { id, login, .. }) = Card::read(card) else {
            return false;
        };
        self.vouch_with(me, id, login, now);
        self.take(std::slice::from_ref(card), now);
        self.is_member(&id)
    }

    /// Says something in the name of this device, later than all that is known
    /// about it. False when there is no room.
    pub fn say(&mut self, me: &Signer, what: What, now: u64) -> bool {
        let slot = Kept::unsaid(me.id(), what.clone()).slot();
        let known = match slot {
            Slot::Machine(hub) => self.latest(&hub),
            slot => self.entries.get(&(me.id(), slot)),
        };
        let at = known.map_or(now, |known| now.max(known.at + 1));
        let kept = Kept::read(&me.say(at, what));
        self.merge(kept.into_iter().collect()).changed
    }

    /// The members that stand by no word of `me`, however many steps away, once
    /// `without` are out. It may be that they stand by themselves here, for
    /// having removed whom they came by: elsewhere they may not.
    fn stands_without(&self, me: &Id, without: &BTreeSet<Id>) -> Vec<Id> {
        let mut reached = BTreeSet::new();
        let mut next = vec![*me];
        while let Some(id) = next.pop() {
            if !self.is_removed(&id) && !without.contains(&id) && reached.insert(id) {
                next.extend(self.vouched_by(id));
            }
        }
        let members = self.counted.members.iter();
        let left = members.filter(|id| !reached.contains(id) && !without.contains(id));
        left.copied().collect()
    }

    /// Every id of the device `id` is one of.
    fn ids(&self, id: Id) -> BTreeSet<Id> {
        let login = self.login(&id);
        let cards = self.entries.values().filter_map(Card::of);
        let same = cards.filter(|card| Some(card.login) == login && self.stands(&card.id));
        same.map(|card| card.id).chain([id]).collect()
    }

    /// Who would have to go with the device of `id`, unless `me` says that they
    /// stay.
    pub fn goes_with(&self, me: &Signer, id: Id) -> Vec<Id> {
        let mut ids = self.ids(id);
        ids.remove(&me.id());
        self.stands_without(&me.id(), &ids)
    }

    /// Removes the device of `id` for good, and those that go with it but for
    /// `keep`. What they alone said of the `machines` this device has been at
    /// stays; of others nobody knows whether there is such a machine.
    pub fn remove(
        &mut self,
        me: &Signer,
        id: Id,
        keep: &[Id],
        machines: &BTreeSet<Fingerprint>,
        now: u64,
    ) -> Taken {
        let with_it = self.goes_with(me, id);
        let mut out = self.ids(id);
        out.remove(&me.id());
        let itself = out.clone();
        for id in with_it {
            if keep.contains(&id) {
                self.vouch(me, id, now);
            } else {
                out.extend(self.ids(id));
            }
        }
        let gone: Vec<Kept> = out
            .into_iter()
            .filter_map(|id| {
                let login = self.login(&id);
                // Itself first: when there is no room for all, the others go
                // with it anyway.
                let at = now + u64::from(!itself.contains(&id));
                Kept::read(&me.say(at, What::Gone { id, login }))
            })
            .collect();
        // What stands by nobody then goes on under this device's name, dated as
        // it was: it says nothing new.
        let mut then = self.clone();
        then.merge(gone.clone());
        let mut anew: Vec<(What, u64)> = Vec::new();
        for hub in self.hubs().intersection(machines) {
            let (now, then) = (self.latest(hub), then.latest(hub));
            let latest = now.filter(|now| then.is_none_or(|then| then.hash != now.hash));
            anew.extend(latest.map(|kept| (kept.what.clone(), kept.at)));
        }
        // Only of whom somebody may still find by the word of one that stays, or
        // because it was there first: the others have no way back.
        let first = self.came_by(&me.id());
        for (id, out) in self.out.iter().filter(|(_, out)| out.known) {
            let said_by_one_of = |book: &Self, slot: Slot| {
                let mut entries = book.entries.keys();
                entries.any(|(by, its)| *its == slot && book.stands(by))
            };
            let says_so = |book: &Self| said_by_one_of(book, Slot::Gone(*id));
            let can_be_found = first.contains(id) || said_by_one_of(&then, Slot::Member(*id));
            if says_so(self) && !says_so(&then) && can_be_found {
                let login = out.logins.first().copied();
                anew.push((What::Gone { id: *id, login }, now));
            }
        }
        let anew = anew.into_iter();
        let anew = anew.filter_map(|(what, at)| Kept::read(&me.say(at, what)));
        self.merge(anew.chain(gone).collect())
    }

    /// By whose word `id` came, and they themselves, however long ago: the first
    /// word first, and no more than [`MAX_ANEW`].
    fn came_by(&self, id: &Id) -> BTreeSet<Id> {
        let mut found = BTreeSet::new();
        let mut next = VecDeque::from([*id]);
        while let Some(id) = next.pop_front() {
            let words = self.entries.values();
            let mut words: Vec<&Kept> = words
                .filter(|kept| kept.slot() == Slot::Member(id))
                .collect();
            words.sort_by_key(|kept| kept.order());
            for by in words.into_iter().map(Kept::by) {
                if found.len() == MAX_ANEW {
                    return found;
                }
                if found.insert(by) {
                    next.push_back(by);
                }
            }
        }
        found
    }

    /// Removes whoever came in through those `me` removed, and through nobody
    /// else: `entries` are a hub's, which may have let in some that this device
    /// never heard of and that took the place of the first. Whom others vouch
    /// for is one of the user's here, once `entries` are taken in.
    pub fn follow(&mut self, me: &Signer, entries: &[Entry], now: u64) -> bool {
        let is_mine = |(by, slot): &(Id, Slot)| match slot {
            Slot::Gone(id) if *by == me.id() => Some(*id),
            _ => None,
        };
        let mut through: BTreeSet<Id> = self.entries.keys().filter_map(is_mine).collect();
        if through.is_empty() || entries.len() > MAX_BATCH {
            return false;
        }
        let mut unread: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.said.len() <= MAX_SAID)
            .collect();
        let mut found: BTreeMap<Id, LoginKey> = BTreeMap::new();
        let mut words: Vec<(Id, Id)> = Vec::new();
        let mut gone: Vec<(Id, Id)> = Vec::new();
        let first = through.clone();
        loop {
            let (theirs, others): (Vec<&Entry>, Vec<&Entry>) = unread
                .into_iter()
                .partition(|entry| through.contains(&entry.by));
            unread = others;
            if theirs.is_empty() {
                break;
            }
            let theirs = theirs.into_iter().filter(|entry| is_signed(entry));
            for kept in theirs.filter_map(Kept::read).filter(Kept::is_its_login) {
                match kept.what {
                    What::Member { id, .. } if !self.is_member(&id) => {
                        through.insert(id);
                        words.push((kept.by(), id));
                    }
                    What::Gone { id, .. } => gone.push((kept.by(), id)),
                    _ => {}
                }
                if let Some(card) = Card::of(&kept) {
                    found.insert(card.id, card.login);
                }
            }
        }
        // Without the first ones only those have a place who removed one of
        // them, and whom these let in.
        let removers = gone.iter().filter(|(_, id)| first.contains(id));
        let mut placed: BTreeSet<Id> = removers.map(|(by, _)| *by).collect();
        loop {
            let more = words.iter().filter(|(by, _)| placed.contains(by));
            let more: BTreeSet<Id> = more.map(|(_, id)| *id).collect();
            if more.is_subset(&placed) {
                break;
            }
            placed.extend(more);
        }
        let gone: BTreeSet<Id> = gone.into_iter().map(|(_, id)| id).collect();
        let is_new = |id: &Id| {
            *id != me.id()
                && placed.contains(id)
                && !gone.contains(id)
                && !self.is_member(id)
                && !self.is_out(id)
        };
        found.retain(|id, _| is_new(id));
        let mut removed = false;
        for (id, login) in found.into_iter().take(MAX_MEMBERS) {
            let login = Some(login);
            removed |= self.say(me, What::Gone { id, login }, now);
            if let Some(out) = self.out.get_mut(&id) {
                out.known = true;
            }
        }
        removed
    }

    /// Goes on with another id, and leaves with the one it had.
    pub fn renew(&mut self, me: &Signer, new: &Signer, card: What, now: u64) {
        let card = new.say(now, card);
        self.let_in(me, &card, now);
        self.founders.insert(new.id());
        self.leave(me, now);
    }

    /// Says that this device is one of them no more. What it said stays.
    pub fn leave(&mut self, me: &Signer, now: u64) {
        let login = self.login(&me.id());
        self.say(me, What::Gone { id: me.id(), login }, now);
    }

    /// Keeps every id with this login key out of this machine, whatever anybody
    /// says of them.
    pub fn shut_out(&mut self, login: LoginKey) -> Taken {
        let before = self.counted.members.clone();
        let cards = self.entries.values().filter_map(Card::of);
        let ids: Vec<Id> = cards
            .filter(|card| card.login == login)
            .map(|card| card.id)
            .collect();
        for id in ids {
            let out = self.out.entry(id).or_default();
            out.logins.insert(login);
            out.here = true;
            out.known = true;
        }
        self.shut_out.insert(login);
        self.count();
        let lost = self.lost(&before);
        self.tidy();
        Taken {
            changed: true,
            removed: Vec::new(),
            lost,
        }
    }

    /// The machine's own app is `id`: what the machine said against it is taken
    /// back, and what others did before it trusted nobody any more.
    pub fn readmit(&mut self, id: Id, login: LoginKey) {
        self.shut_out.remove(&login);
        if self.gone(&id).is_none() {
            self.out.remove(&id);
        } else if let Some(out) = self.out.get_mut(&id) {
            out.here = false;
        }
        self.count();
    }

    /// A new code let the device with this login key in.
    pub fn let_back(&mut self, login: LoginKey) -> bool {
        let was_out = self.shut_out.remove(&login);
        self.count();
        was_out
    }

    pub fn is_shut_out(&self, login: &LoginKey) -> bool {
        self.shut_out.contains(login)
    }

    /// Trusts nobody any more. Who is out stays so. Returns every login key it
    /// knew.
    pub fn distrust(&mut self) -> BTreeSet<LoginKey> {
        let cards = self.entries.values().filter_map(Card::of);
        let mut logins: BTreeSet<LoginKey> = cards.map(|card| card.login).collect();
        for out in self.out.values() {
            logins.extend(&out.logins);
        }
        self.founders.clear();
        self.entries.clear();
        self.count();
        logins
    }

    pub fn is_member(&self, id: &Id) -> bool {
        self.counted.members.contains(id)
    }

    pub fn members(&self) -> impl Iterator<Item = Card> {
        self.counted.members.iter().filter_map(|id| self.card(id))
    }

    /// The member that logs in with this key.
    pub fn with_login(&self, login: &LoginKey) -> Option<Card> {
        self.members().find(|card| card.login == *login)
    }

    /// The word of `id` on itself, as it signed it.
    pub fn card_entry(&self, id: &Id) -> Option<&Entry> {
        Some(&self.entries.get(&(*id, Slot::Card))?.entry)
    }

    pub fn card(&self, id: &Id) -> Option<Card> {
        Card::of(self.entries.get(&(*id, Slot::Card))?)
    }

    /// The login key on its card.
    fn login(&self, id: &Id) -> Option<LoginKey> {
        match self.entries.get(&(*id, Slot::Card))?.what {
            What::Card { login, .. } => Some(login),
            _ => None,
        }
    }

    /// Who let `id` in here, the first by the dates they say, and when. One that
    /// it let in itself stands by it too, but did not let it in.
    pub fn let_in_by(&self, id: &Id) -> Option<(Id, u64)> {
        let words = self.entries.values();
        let words = words.filter(|kept| {
            let by = kept.by();
            let back = self.entries.get(&(*id, Slot::Member(by)));
            kept.slot() == Slot::Member(*id) && back.is_none_or(|back| kept.order() < back.order())
        });
        let first = words.min_by_key(|kept| kept.order())?;
        Some((first.by(), first.at))
    }

    /// Whether `id` can be no member here.
    pub fn is_out(&self, id: &Id) -> bool {
        self.out.contains_key(id)
    }

    /// Whether this machine or another device keeps `id` out, and not its own
    /// word alone.
    pub fn is_kept_out(&self, id: &Id) -> bool {
        let out = self.out.get(id);
        out.is_some_and(|out| out.here || !out.by.is_empty())
    }

    /// The ids that are out and logged in with this key.
    pub fn out_with(&self, login: &LoginKey) -> BTreeSet<Id> {
        let out = self
            .out
            .iter()
            .filter(|(_, out)| out.logins.contains(login));
        out.map(|(id, _)| *id).collect()
    }

    /// The same, without those it left as by itself.
    pub fn removed_with(&self, login: &LoginKey) -> BTreeSet<Id> {
        let mut out = self.out_with(login);
        out.retain(|id| !self.out[id].by.is_empty());
        out
    }

    /// The entry by which `id` is out, for whoever has to be told. None when
    /// only this machine says so.
    pub fn gone(&self, id: &Id) -> Option<&Entry> {
        let all = self.entries.values();
        let all = all.filter(|kept| kept.slot() == Slot::Gone(*id) && kept.by() != *id);
        Some(&all.max_by_key(|kept| kept.order())?.entry)
    }

    /// The user's machines.
    pub fn machines(&self) -> Vec<Machine> {
        let hubs = self.hubs();
        hubs.iter().filter_map(|hub| self.machine(hub)).collect()
    }

    pub fn machine(&self, hub: &Fingerprint) -> Option<Machine> {
        let latest = self.latest(hub)?;
        match &latest.what {
            What::Machine { hub, name, address } => Some(Machine {
                hub: *hub,
                name: name.clone(),
                address: address.clone(),
                by: latest.by(),
                at: latest.at,
            }),
            _ => None,
        }
    }

    /// Whether somebody took the machine from all of the user's devices.
    pub fn is_taken(&self, hub: &Fingerprint) -> bool {
        let latest = self.latest(hub);
        latest.is_some_and(|latest| matches!(latest.what, What::MachineGone { .. }))
    }

    pub fn entries(&self) -> Vec<Entry> {
        let entries = self.entries.values();
        entries.map(|kept| kept.entry.clone()).collect()
    }

    /// Those that say who is gone, with whose word counts.
    pub fn removals(&self) -> Vec<Entry> {
        let entries = self.entries.iter();
        let gone =
            entries.filter(|((by, slot), _)| matches!(slot, Slot::Gone(_)) && self.stands(by));
        gone.map(|(_, kept)| kept.entry.clone()).collect()
    }

    /// Those that say who is trusted, for a hub that has to let this device in:
    /// as many as fit in a [`mphant_protocol::circle::Letter`], what counts
    /// first.
    pub fn vouching(&self) -> Vec<Entry> {
        let is_said = |slot: &Slot| matches!(slot, Slot::Card | Slot::Member(_) | Slot::Gone(_));
        let entries = self.entries.iter().filter(|((_, slot), _)| is_said(slot));
        let (mut counts, others): (Vec<_>, Vec<_>) =
            entries.partition(|((by, _), _)| self.stands(by));
        counts.extend(others);
        let mut room = MAX_LETTER - BESIDE;
        let fits = counts.into_iter().take_while(|(_, kept)| {
            let left = room.checked_sub(kept.size);
            room = left.unwrap_or_default();
            left.is_some()
        });
        fits.map(|(_, kept)| kept.entry.clone()).collect()
    }

    /// The same for two books in which the same is believed.
    pub fn digest(&self) -> String {
        let entries = self.entries.values();
        // What those said who are out is not kept everywhere.
        let counts = entries.filter(|kept| self.stands(&kept.by()));
        let mut hashes: Vec<_> = counts.map(|kept| kept.hash).collect();
        hashes.sort_unstable();
        mphant_protocol::hex::encode(&Sha256::digest(hashes.concat()))
    }

    fn hubs(&self) -> BTreeSet<Fingerprint> {
        let slots = self.entries.keys();
        slots
            .filter_map(|(_, slot)| match slot {
                Slot::Machine(hub) => Some(*hub),
                _ => None,
            })
            .collect()
    }

    /// What counts for a machine, by whomever.
    fn latest(&self, hub: &Fingerprint) -> Option<&Kept> {
        let entries = self.entries.values();
        let about = entries.filter(|kept| kept.slot() == Slot::Machine(*hub));
        about.max_by_key(|kept| kept.order())
    }

    /// Whether what `id` says counts, or did when it left.
    fn stands(&self, id: &Id) -> bool {
        self.counted.placed.contains(id) && !self.is_removed(id)
    }

    /// Whether somebody else than itself put it out, or this machine did, by
    /// its login key.
    fn is_removed(&self, id: &Id) -> bool {
        let is_shut_out = |login| self.shut_out.contains(&login);
        self.out.get(id).is_some_and(Out::is_removed) || self.login(id).is_some_and(is_shut_out)
    }

    /// Whether `id` ever said who it is: whoever only was named by others may
    /// be nobody.
    fn is_known(&self, id: &Id) -> bool {
        self.out.get(id).is_some_and(|out| out.known)
            || self.entries.contains_key(&(*id, Slot::Card))
    }

    /// The members there were `before` and are no more.
    fn lost(&self, before: &BTreeSet<Id>) -> Vec<Card> {
        // Its card may be gone as well: whoever asks for its login key has it
        // from what is out.
        let lost = before.difference(&self.counted.members);
        lost.filter_map(|id| self.card(id)).collect()
    }

    /// What of `entries` is new and signed by somebody who can matter: a member,
    /// one that was, or whom one of these vouches for. No other signature is
    /// looked at, and no text before its signature.
    fn verified(&self, entries: &[Entry], now: u64) -> Vec<Kept> {
        if entries.len() > MAX_BATCH {
            return Vec::new();
        }
        let known: BTreeSet<[u8; 32]> = self.entries.values().map(|kept| kept.hash).collect();
        let mut can_matter = self.counted.placed.clone();
        can_matter.extend(&self.counted.awaited);
        let out = self.out.iter().filter(|(_, out)| out.known);
        can_matter.extend(out.map(|(id, _)| id));
        let mut unread: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.said.len() <= MAX_SAID && !known.contains(&hash(entry)))
            .collect();
        let mut news = Vec::new();
        loop {
            let (theirs, others): (Vec<&Entry>, Vec<&Entry>) = unread
                .into_iter()
                .partition(|entry| can_matter.contains(&entry.by));
            unread = others;
            if theirs.is_empty() {
                return news;
            }
            let theirs = theirs.into_iter().filter(|entry| is_signed(entry));
            for kept in theirs.filter_map(Kept::read).filter(Kept::is_its_login) {
                if let What::Member { id, .. } = kept.what {
                    can_matter.insert(id);
                }
                let ahead = match kept.what {
                    // A removal must not fail because of a clock.
                    What::Gone { .. } => u64::MAX,
                    // One that is dated a day ahead has to be outdone.
                    What::MachineGone { .. } => 2 * DAY,
                    _ => DAY,
                };
                if kept.at <= now.saturating_add(ahead) {
                    news.push(kept);
                }
            }
        }
    }

    fn merge(&mut self, mut news: Vec<Kept>) -> Taken {
        if news.is_empty() {
            return Taken::default();
        }
        let before = self.counted.members.clone();
        let mut taken = Taken::default();
        news.sort_by_key(Kept::order);
        let (gone, mut rest): (Vec<_>, Vec<_>) = news.into_iter().partition(Kept::is_gone);
        // Who is trusted grows by what is taken, and with it what can be.
        let mut added: Vec<((Id, Slot), Option<Kept>)> = Vec::new();
        loop {
            let (now, later) = rest.into_iter().partition(|kept| self.may_say(kept));
            let now: Vec<Kept> = now;
            rest = later;
            let mut grew = false;
            for kept in now {
                let at = (kept.by(), kept.slot());
                let there = self.entries.get(&at);
                if there.is_some_and(|there| there.order() >= kept.order()) {
                    continue;
                }
                if at.1 == Slot::Card
                    && let Some(out) = self.out.get_mut(&at.0)
                {
                    out.known = true;
                }
                added.push((at, self.entries.insert(at, kept)));
                grew = true;
            }
            if !grew {
                break;
            }
            taken.changed = true;
            self.count_roughly();
        }
        if taken.changed {
            self.count();
        }

        // Members first, as that makes room for the others, and all of them at
        // once: two that remove each other are both out.
        let say_so = self.counted.members.clone();
        let (first, then): (Vec<Kept>, Vec<Kept>) =
            gone.into_iter().partition(|kept| match kept.slot() {
                Slot::Gone(id) => say_so.contains(&id),
                _ => false,
            });
        for gone in [first, then] {
            let mut removals: Vec<(Id, Id, Option<LoginKey>)> = Vec::new();
            if gone.is_empty() {
                continue;
            }
            let mut named = self.named();
            for kept in gone {
                let by = kept.by();
                let at = (by, kept.slot());
                let What::Gone { id, login } = kept.what else {
                    continue;
                };
                let there = self.entries.get(&at);
                let is_new = there.is_none_or(|there| there.order() < kept.order());
                let is_known = self.is_known(&id);
                // Whoever leaves can always say so.
                let has_room = by == id || named.has_room(&by, is_known);
                if !say_so.contains(&by) || !is_new || !has_room {
                    continue;
                }
                if self.entries.insert(at, kept).is_none() {
                    named.add(by, is_known);
                }
                removals.push((by, id, login));
            }
            if !removals.is_empty() {
                taken.changed = true;
                taken.removed.extend(self.put_out(&removals));
                taken.lost.extend(self.lost(&before));
                self.tidy();
            }
        }
        if !taken.changed {
            return taken;
        }
        taken.lost.extend(self.lost(&before));
        let mut lost = BTreeSet::new();
        taken.lost.retain(|card| lost.insert(card.id));
        self.tidy();
        // What was removed made room.
        for (at, there) in added.into_iter().rev() {
            if self.entries.contains_key(&at) && !self.has_room(&at) {
                match there {
                    Some(there) => self.entries.insert(at, there),
                    None => self.entries.remove(&at),
                };
                self.count();
            }
        }
        taken
    }

    /// Whether its author has a say in this. One that is out has none, but what
    /// it said of others may be why they stand, for whoever hears late that it
    /// is out.
    fn may_say(&self, kept: &Kept) -> bool {
        let by = kept.by();
        if self.stands(&by) {
            return !self.out.contains_key(&by) || self.is_of_before(kept);
        }
        let is_card = kept.slot() == Slot::Card;
        let is_out = self.out.get(&by).is_some_and(|out| out.known);
        is_card && self.counted.awaited.contains(&by) || is_out && self.is_of_before(kept)
    }

    /// Whether it is worth keeping of one that is out: who that is, and whom it
    /// vouched for. The first it said, or it could change its word for ever.
    fn is_of_before(&self, kept: &Kept) -> bool {
        let is_worth = match kept.slot() {
            Slot::Card => true,
            // One that left still counts: it must bring in nobody new, unseen.
            Slot::Member(id) => {
                // Itself, with another id.
                let is_itself =
                    |login| matches!(kept.what, What::Member { login: its, .. } if its == login);
                self.is_removed(&kept.by())
                    || self.is_member(&id)
                    || self.out.get(&id).is_some_and(|out| out.known)
                    || self.login(&kept.by()).is_some_and(is_itself)
            }
            _ => false,
        };
        let is_new = !self.entries.contains_key(&(kept.by(), kept.slot()));
        let before = || {
            let slots = self.entries.keys();
            slots.filter(|(by, slot)| {
                self.out.contains_key(by) && matches!(slot, Slot::Card | Slot::Member(_))
            })
        };
        let its = before().filter(|(by, _)| *by == kept.by()).count();
        is_worth && is_new && its <= MAX_MEMBERS && before().count() < MAX_BEFORE
    }

    /// The removals there are.
    fn named(&self) -> Named {
        let mut named = Named::default();
        for (by, slot) in self.entries.keys() {
            if let Slot::Gone(id) = slot {
                named.add(*by, self.is_known(id));
            }
        }
        named
    }

    /// Whether there is room for the entry `at`, which is in.
    fn has_room(&self, at: &(Id, Slot)) -> bool {
        match at.1 {
            Slot::Card | Slot::Member(_) if self.counted.members.len() > MAX_MEMBERS => {
                return false;
            }
            Slot::Machine(_) if self.machines().len() > MAX_MACHINES => return false,
            Slot::Card | Slot::Member(_) if self.out.contains_key(&at.0) => return true,
            _ => {}
        }
        let all = || {
            let all = self.entries.iter();
            all.filter(|((by, slot), _)| !matches!(slot, Slot::Gone(_)) && self.stands(by))
        };
        all().filter(|((by, _), _)| *by == at.0).count() <= MAX_BY_ONE
            && all().count() <= MAX_ENTRIES
            && all().map(|(_, kept)| kept.size).sum::<usize>() <= MAX_BYTES
    }

    /// Takes out whom `removals` name: who says so, who is out, and its key.
    fn put_out(&mut self, removals: &[(Id, Id, Option<LoginKey>)]) -> Vec<Removed> {
        let mut removed: BTreeMap<Id, Removed> = BTreeMap::new();
        for (by, id, login) in removals {
            let known = self.is_known(id);
            let card = self.card(id);
            let was_out = self.out.get(id).is_some_and(Out::is_removed);
            let vouched =
                self.entries
                    .iter()
                    .filter_map(|((_, slot), kept)| match (&kept.what, slot) {
                        (What::Member { login, .. }, Slot::Member(of)) if of == id => Some(*login),
                        _ => None,
                    });
            let logins = vouched.chain(card.iter().map(|card| card.login));
            let logins: BTreeSet<LoginKey> = logins.chain(*login).collect();
            let out = self.out.entry(*id).or_default();
            out.logins.extend(&logins);
            out.known |= known;
            if by == id {
                out.left = true;
                continue;
            }
            out.by.insert(*by);
            if !was_out {
                removed.entry(*id).or_insert_with(|| Removed {
                    id: *id,
                    name: card.map(|card| card.name),
                    logins,
                    by: *by,
                    by_name: self.card(by).map(|card| card.name),
                });
            }
        }
        self.count();
        removed.into_values().collect()
    }

    /// Lets go of what counts no more and is of no use to anybody who hears
    /// late.
    fn tidy(&mut self) {
        let counts = &self.counted;
        let mut kept: BTreeSet<(Id, Slot)> = BTreeSet::new();
        // What those said who have no say: whether it is on a way that leads to
        // somebody, when, and what.
        let mut before: Vec<(bool, Order, (Id, Slot))> = Vec::new();
        // One that left is not counted among the members any more, and could
        // go and come for ever.
        let mut by_left: Vec<(Order, (Id, Slot))> = Vec::new();
        for (at @ (by, slot), entry) in &self.entries {
            if self.stands(by) {
                if matches!(slot, Slot::Gone(id) if id != by) && self.out.contains_key(by) {
                    by_left.push((entry.order(), *at));
                } else {
                    kept.insert(*at);
                }
                continue;
            }
            let has_led = counts.led.contains(by);
            let is_out = self.out.contains_key(by) || self.is_removed(by);
            let leads = match slot {
                Slot::Card => has_led,
                Slot::Member(id) if !self.is_known(id) => continue,
                Slot::Member(id) => has_led && counts.led.contains(id),
                // One may have no place itself for now, and another by its word.
                Slot::Gone(_) if has_led && !is_out => true,
                _ => continue,
            };
            if leads || is_out {
                before.push((!leads, entry.order(), *at));
            }
        }
        by_left.sort_unstable();
        kept.extend(by_left.into_iter().take(MAX_GONE_BY_LEFT).map(|(_, at)| at));
        before.sort_unstable();
        let mut by_one: BTreeMap<Id, usize> = BTreeMap::new();
        let (mut in_all, mut bytes) = (0, 0);
        for (_, _, at) in before {
            let its = by_one.entry(at.0).or_default();
            let size = self.entries[&at].size;
            if *its <= MAX_MEMBERS && in_all < MAX_BEFORE && bytes + size <= MAX_BEFORE_BYTES {
                *its += 1;
                in_all += 1;
                bytes += size;
                kept.insert(at);
            }
        }
        self.entries.retain(|at, _| kept.contains(at));
        let named = kept.iter().filter_map(|(_, slot)| match slot {
            Slot::Gone(id) => Some((*id, true)),
            Slot::Member(id) => Some((*id, false)),
            _ => None,
        });
        let named: BTreeSet<(Id, bool)> = named.collect();
        let is_full = self.out.len() > MAX_OUT;
        self.out.retain(|id, out| {
            let is_gone = named.contains(&(*id, true));
            let is_vouched_for = named.contains(&(*id, false));
            // Of whom nobody heard, only while somebody says so.
            out.here || is_gone || out.known && (!is_full || is_vouched_for)
        });
        self.count();
    }

    /// Whom `id` vouches for with the login key on their card, and those who
    /// have no card yet.
    fn vouched_by(&self, id: Id) -> impl Iterator<Item = Id> {
        let from = (id, Slot::Member(Id([0; 32])));
        let to = (id, Slot::Member(Id([0xff; 32])));
        self.entries.range(from..=to).filter_map(|(_, kept)| {
            let What::Member { id, login } = &kept.what else {
                return None;
            };
            let its = self.login(id);
            its.is_none_or(|its| its == *login).then_some(*id)
        })
    }

    /// Whom each removed one that vouched for somebody was removed by: only
    /// about these it matters who may go on from them.
    fn past(&self) -> Vec<(Id, BTreeSet<Id>)> {
        let removed = self.out.iter().filter(|(id, _)| self.is_removed(id));
        let leads = removed.filter(|(id, _)| self.vouched_by(**id).next().is_some());
        let past = leads.map(|(id, out)| (*id, out.by.clone()));
        past.take(Open::MOST).collect()
    }

    /// Counts anew who is trusted.
    fn count(&mut self) {
        let mut past = self.past();
        let mut led = BTreeSet::new();
        // Who removed each that is out, and is not to fall by that. Those who
        // stood by its word only as long as nobody else removed it: a thief's
        // second device could otherwise take the place of the first.
        let by_others: Vec<BTreeSet<Id>> = past
            .iter()
            .map(|(id, by)| match by.len() {
                0 | 1 => BTreeSet::new(),
                _ => &self.places(&past, Some(id), &mut led).0 & by,
            })
            .collect();
        for ((_, by), others) in past.iter_mut().zip(by_others) {
            if !others.is_empty() {
                *by = others;
            }
        }
        self.count_by(&past, led);
    }

    /// The same without that, for in between: whoever is trusted is among those
    /// it finds.
    fn count_roughly(&mut self) {
        let past = self.past();
        self.count_by(&past, BTreeSet::new());
    }

    fn count_by(&mut self, past: &[(Id, BTreeSet<Id>)], mut led: BTreeSet<Id>) {
        let (placed, awaited) = self.places(past, None, &mut led);
        let is_in = |id: &&Id| !self.out.contains_key(id) && !self.is_removed(id);
        self.counted = Counted {
            members: placed.iter().filter(is_in).copied().collect(),
            placed,
            awaited,
            led,
        };
    }

    /// Who can be come to from the founders by the word of others, and who has
    /// no card there. The way may lead past one that is out only if it comes
    /// later to one of those who removed it, as `past` has them: nobody loses
    /// their own place, or that of whom they vouch for, by a removal of theirs.
    /// No way goes on from `without`. Everybody on a way that leads to somebody
    /// comes into `led`.
    fn places(
        &self,
        past: &[(Id, BTreeSet<Id>)],
        without: Option<&Id>,
        led: &mut BTreeSet<Id>,
    ) -> (BTreeSet<Id>, BTreeSet<Id>) {
        let (mut placed, mut awaited) = (BTreeSet::new(), BTreeSet::new());
        // Whom each that is out opens, and whom each that removed somebody
        // closes, by their place in `past`.
        let mut opens: BTreeMap<Id, usize> = BTreeMap::new();
        let mut closes: BTreeMap<Id, Open> = BTreeMap::new();
        for (bit, (id, by)) in past.iter().enumerate() {
            opens.insert(*id, bit);
            for by in by {
                closes.entry(*by).or_default().open(bit);
            }
        }
        // The ones on the way that are still to be made up for. Of two ways to
        // one device the one with fewer is enough.
        let mut ways: BTreeMap<Id, Vec<Open>> = BTreeMap::new();
        // Every step, with the one before it.
        let mut trail: Vec<(Id, Option<usize>)> = Vec::new();
        // Those with the fewest first: whoever makes it hard on purpose comes
        // after those who do not.
        let mut next: BTreeMap<(u32, usize), (Id, Open, Option<usize>)> = BTreeMap::new();
        for (at, id) in self.founders.iter().enumerate() {
            next.insert((0, at), (*id, Open::default(), None));
        }
        let mut last = next.len();
        let most = without.map_or(MAX_STEPS, |_| MAX_STEPS_ASIDE);
        while let Some((_, (id, mut open, before))) = next.pop_first() {
            if let Some(closes) = closes.get(&id) {
                open.close(closes);
            }
            if !self.entries.contains_key(&(id, Slot::Card)) {
                awaited.insert(id);
                continue;
            }
            let known = ways.entry(id).or_default();
            if known.iter().any(|known| known.is_within(&open)) {
                continue;
            }
            known.push(open);
            trail.push((id, before));
            // Only somebody who makes it hard on purpose comes here: whom it
            // concerns is out until the machine's own word.
            if trail.len() > most {
                break;
            }
            let here = Some(trail.len() - 1);
            if open == Open::default() && placed.insert(id) {
                let mut at = here;
                while let Some((id, before)) = at.map(|at| trail[at]) {
                    led.insert(id);
                    at = before;
                }
            }
            if let Some(bit) = opens.get(&id) {
                open.open(*bit);
            }
            if without != Some(&id) {
                for id in self.vouched_by(id) {
                    next.insert((open.count(), last), (id, open, here));
                    last += 1;
                }
            }
        }
        (placed, awaited)
    }
}

/// How many removals there are, in all and by one, and of them those of ids
/// nobody has heard of.
#[derive(Default)]
struct Named {
    all: usize,
    unheard: usize,
    by: BTreeMap<Id, (usize, usize)>,
}

impl Named {
    fn add(&mut self, by: Id, is_known: bool) {
        let its = self.by.entry(by).or_default();
        self.all += 1;
        its.0 += 1;
        if !is_known {
            self.unheard += 1;
            its.1 += 1;
        }
    }

    /// Whether `by` may name one more. Everybody may name some, however many
    /// others are named.
    fn has_room(&self, by: &Id, is_known: bool) -> bool {
        let (its, its_unheard) = self.by.get(by).copied().unwrap_or_default();
        (its < MAX_GONE_BY_ONE || self.all < MANY_GONE)
            && (is_known || its_unheard < MAX_UNHEARD && self.unheard < MAX_UNHEARD_IN_ALL)
    }
}

/// A set of places in a list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Open([u64; 4]);

impl Open {
    /// More than can be out and have led to somebody: [`MAX_BEFORE`].
    const MOST: usize = 256;

    fn open(&mut self, bit: usize) {
        self.0[bit / 64] |= 1 << (bit % 64);
    }

    fn close(&mut self, others: &Self) {
        for (own, other) in self.0.iter_mut().zip(others.0) {
            *own &= !other;
        }
    }

    fn is_within(&self, other: &Self) -> bool {
        let mut both = self.0.iter().zip(other.0);
        both.all(|(own, other)| own & !other == 0)
    }

    fn count(&self) -> u32 {
        self.0.iter().map(|part| part.count_ones()).sum()
    }
}

#[cfg(test)]
#[path = "circle/tests.rs"]
mod tests;
