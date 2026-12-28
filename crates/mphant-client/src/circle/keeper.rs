//! What an app does with the [`Book`]: keeps it in step with every hub it is
//! connected to, comes to the machines that are in it, and gives and takes
//! devices and machines as its user says. The app itself only shows and asks.

use std::collections::{BTreeMap, BTreeSet};
use std::future::poll_fn;
use std::mem;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::join_all;
use mphant_protocol::circle::{Entry, Fingerprint, Id, Letter, LoginKey, SINCE};
use mphant_protocol::login::{Address, Enroll, Enrolling};
use mphant_protocol::{DeviceKind, Introduced, hex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::{Book, Card, Machine, NotTaken, Signer, Taken, What, says_gone};
use crate::client::{Here, News};
use crate::introduce::{Handed, enroll_with_all};
use crate::peer::Membership;
use crate::replies::{HubBook, Reply};
use crate::{Client, Device, Enrolled, Error};

/// The least time between two entries about where one machine is found.
const MOVED: Duration = Duration::from_secs(60 * 60);
/// How long a machine that does not answer is left alone, at first and at most.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(30);
/// The same for a hub that has not heard yet who this device is.
const FIRST_UNHEARD: Duration = Duration::from_secs(2);
const SLOWEST_UNHEARD: Duration = Duration::from_secs(5 * 60);
/// How long the hubs have to hear that this device leaves.
const GOODBYE: Duration = Duration::from_secs(5);

/// To somebody who wants to share while this device leaves the others.
const LEFT: &str = "this device is leaving the others";

/// This device, as its user's others are to see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnDevice {
    pub name: String,
    pub kind: DeviceKind,
    /// The hub on this computer.
    pub hub: Option<Fingerprint>,
}

/// Called from background tasks; implementations must not block.
pub trait CircleSink: Send + Sync + 'static {
    /// To be kept in place of what was there, where the logins are: it holds a
    /// key.
    fn save(&self, state: String);
    /// [`Circle::devices`], [`Circle::machines`] or [`Circle::sharing`] say
    /// something else now.
    fn changed(&self);
    /// `by`, another of the user's devices, shares this machine: a login to keep
    /// and connect with, in place of one there may be for the same hub.
    fn came(&self, machine: Enrolled, by: Option<String>);
    /// These are none of the user's machines any more: to be dropped with their
    /// logins.
    fn gone(&self, hubs: Vec<Fingerprint>);
    /// This device is none of them any more. The machines it had through the
    /// others are told of with [`gone`](Self::gone).
    fn removed(&self, by: Option<String>);
    /// This machine alone lets this device in no more, as `by` removed it there.
    fn shut_out(&self, hub: Fingerprint, by: Option<String>);
    /// This device came with a code of the user's app, and has devices or
    /// machines of its own that the others would get: [`Circle::join`] or
    /// [`Circle::decline`].
    fn asks_to_join(&self, join: Joining);
}

/// One of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleDevice {
    pub id: Id,
    pub name: String,
    pub kind: DeviceKind,
    /// It is this one.
    pub this: bool,
    /// The one that let it in, and when, in seconds since the Unix epoch.
    pub let_in_by: Option<String>,
    pub since: Option<u64>,
    /// The machine it runs on.
    pub hub: Option<Fingerprint>,
    /// Its [`mphant_protocol::DeviceInfo::id`] at every hub.
    pub info_id: String,
}

/// One of the user's machines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleMachine {
    pub hub: Fingerprint,
    pub name: String,
    /// The device that said last where it is found.
    pub shared_by: Option<String>,
    /// This device has a login for it.
    pub has_login: bool,
}

/// To whom a machine would be given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sharing {
    pub others: Vec<CircleDevice>,
    /// This device joined them without its user being asked: they are to say
    /// first whether these are their devices.
    pub first: bool,
}

/// A device that came with a code of this app and proved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newcomer {
    pub name: String,
    pub kind: DeviceKind,
    /// The machines it would get.
    pub machines: Vec<String>,
}

/// What joining the devices of another means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joining {
    /// For [`Circle::join`] and [`Circle::decline`].
    pub number: u64,
    /// The machine the code was for: this device has it either way.
    pub hub: Fingerprint,
    /// The device whose code it was.
    pub from: String,
    /// The user's other devices as that one knows them, and the machines this
    /// one would get.
    pub devices: Vec<String>,
    pub machines: Vec<String>,
    /// This device's others, and the machines those would get.
    pub our_devices: Vec<String>,
    pub our_machines: Vec<String>,
}

/// What is kept between two runs of the app.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// The seed of this device's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<LoginKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    book: Option<Book>,
    /// Nobody asked the user whose devices these are.
    unasked: bool,
    /// Taken off this device alone.
    dropped: BTreeSet<Fingerprint>,
    /// Not to be given to the others.
    kept_here: BTreeSet<Fingerprint>,
    /// To be given to them, once they answer.
    to_share: BTreeSet<Fingerprint>,
    /// Keys whose pairing is to end at hubs that know nothing of the book.
    to_revoke: BTreeMap<Fingerprint, BTreeSet<LoginKey>>,
    /// The hub on this computer is to trust nobody any more.
    distrust: bool,
    /// Where this device is out alone.
    out_at: BTreeSet<Fingerprint>,
    /// What it had through the others, while it leaves them.
    leaving: BTreeSet<Fingerprint>,
}

/// A machine the app is connected to, or tries to be.
struct Attached {
    client: Weak<Client>,
    here: Option<Here>,
    /// The hub trusts this device, and may be told to trust its others.
    member: bool,
    may_share: bool,
    /// The hub trusts nobody of the user's, or keeps to itself whom.
    knows_nobody: bool,
    /// Where it is found, as it said to this machine's own app.
    address: Option<Address>,
    /// Where the others said last that it is.
    said: Option<Address>,
    /// The digest with which both were last in step, or this device had handed
    /// over all it knows.
    in_step: Option<String>,
    task: AbortHandle,
}

impl Attached {
    /// A hub that knows the book, where this device may do something.
    fn knows(&self) -> bool {
        let here = self.here.as_ref();
        here.is_some_and(|here| here.control && here.protocol >= SINCE)
    }

    /// Its login is good without this device's key: on the hub's own machine,
    /// or through SSH.
    fn is_keyless(&self) -> bool {
        self.here
            .as_ref()
            .is_some_and(|here| here.address.is_none())
    }

    fn found_at(&self) -> Option<&Address> {
        let here = self.here.as_ref()?;
        here.address.as_ref().or(self.address.as_ref())
    }
}

struct State {
    own: OwnDevice,
    me: Option<Signer>,
    saved: Saved,
    /// As it was saved last.
    last: String,
    /// The hubs this device has a login for.
    logins: BTreeSet<Fingerprint>,
    /// Those of them whose hub refuses it: another is asked for.
    refused: BTreeSet<Fingerprint>,
    attached: BTreeMap<Fingerprint, Attached>,
    entering: BTreeMap<Fingerprint, AbortHandle>,
    asked: BTreeMap<u64, (Fingerprint, Handed)>,
    last_asked: u64,
    /// Codes whose device is the user's own, as they said already.
    expected: BTreeSet<(Fingerprint, u64)>,
    /// Who removed this device just now.
    removed: Option<Option<String>>,
    /// Counts how often it was alone again: what was decided before that does
    /// not hold any more.
    term: u64,
    /// As the app was told of it last.
    shown: Shown,
}

/// What the app shows of the machines that is not saved here.
#[derive(Default, PartialEq)]
struct Shown {
    offered: BTreeSet<Fingerprint>,
    logins: BTreeSet<Fingerprint>,
}

/// The user's devices, as this one knows them. One for the whole app.
pub struct Circle(Arc<Inner>);

struct Inner {
    device: Arc<Device>,
    sink: Arc<dyn CircleSink>,
    state: Mutex<State>,
    /// Held from a change until it is saved, so that the last is the latest.
    saving: Mutex<()>,
    /// Counts the changes.
    version: watch::Sender<u64>,
    runtime: Handle,
}

/// In milliseconds since the Unix epoch.
fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

/// What an app calls a device in its list of those at one hub.
fn info_id(login: &LoginKey) -> String {
    hex::encode(&Sha256::digest(login.to_string()))
}

impl State {
    fn signer(&mut self, device: &Device) -> (&Signer, &mut Book) {
        let me = self.me.get_or_insert_with(Signer::generate);
        self.saved.secret = Some(LoginKey(me.seed()));
        let own = &self.own;
        let book = self
            .saved
            .book
            .get_or_insert_with(|| Book::of(me, card(device, own, &me.id()), now()));
        (me, book)
    }

    /// It says that it is none of the others any more, and is not alone yet.
    fn is_leaving(&self) -> bool {
        let book = self.saved.book.as_ref();
        self.id()
            .is_some_and(|me| book.is_some_and(|book| !book.is_member(&me)))
    }

    fn has_login(&self, hub: &Fingerprint) -> bool {
        self.logins.contains(hub) && !self.refused.contains(hub)
    }

    /// There are others of whom the user never said that they are theirs: until
    /// then no machine is given to them.
    fn is_unasked(&self) -> bool {
        self.saved.unasked && !self.others().is_empty()
    }

    fn digest(&self) -> String {
        let book = self.saved.book.as_ref();
        book.map(Book::digest).unwrap_or_default()
    }

    fn id(&self) -> Option<Id> {
        self.me.as_ref().map(Signer::id)
    }

    fn take(&mut self, entries: &[Entry]) -> Taken {
        let taken = match &mut self.saved.book {
            Some(book) => book.take(entries, now()),
            None => Taken::default(),
        };
        let me = self.id();
        if let Some(removed) = taken.removed.iter().find(|one| Some(one.id) == me) {
            self.removed = Some(removed.by_name.clone());
        }
        taken
    }

    fn machines(&self) -> Vec<Machine> {
        self.saved
            .book
            .as_ref()
            .map(Book::machines)
            .unwrap_or_default()
    }

    fn is_shared(&self, hub: &Fingerprint) -> bool {
        let book = self.saved.book.as_ref();
        book.is_some_and(|book| book.machine(hub).is_some())
    }

    /// The user's other devices, each once: one that joined twice has two ids.
    fn others(&self) -> Vec<Card> {
        let own = self.id().and_then(|id| self.saved.book.as_ref()?.card(&id));
        let mut logins: BTreeSet<LoginKey> = own.iter().map(|card| card.login).collect();
        let members = self.saved.book.iter().flat_map(Book::members);
        members.filter(|card| logins.insert(card.login)).collect()
    }

    fn describe(&self, card: Card) -> CircleDevice {
        let book = self.saved.book.as_ref();
        let let_in = book.and_then(|book| book.let_in_by(&card.id));
        let by = let_in.and_then(|(by, _)| Some(book?.card(&by)?.name));
        CircleDevice {
            this: Some(card.id) == self.id(),
            info_id: info_id(&card.login),
            id: card.id,
            name: card.name,
            kind: card.kind,
            let_in_by: by,
            since: let_in.map(|(_, at)| at / 1000),
            hub: card.hub,
        }
    }

    /// The machines this device can give to the user's others and did not yet,
    /// those that are away among them.
    fn unshared(&self) -> Vec<Fingerprint> {
        let attached = self.had().filter(|(hub, one)| {
            let can = match &one.here {
                Some(_) => one.knows() && (one.may_share || one.member),
                // It says so once it answers.
                None => true,
            };
            let may = !self.saved.kept_here.contains(hub) && !self.saved.out_at.contains(hub);
            can && may && !self.is_shared(hub)
        });
        attached.map(|(hub, _)| *hub).collect()
    }

    /// The machines this device has. One that was taken from it stays attached
    /// until the app is started again.
    fn had(&self) -> impl Iterator<Item = (&Fingerprint, &Attached)> {
        let attached = self.attached.iter();
        attached.filter(|(hub, _)| self.logins.contains(hub))
    }

    /// Whether the machine can be given to the user's others now.
    fn is_offered(&self, hub: &Fingerprint) -> bool {
        let one = self.attached.get(hub).filter(|_| self.logins.contains(hub));
        one.is_some_and(|one| one.knows() && (one.may_share || one.member))
            && !self.is_shared(hub)
            && !self.others().is_empty()
    }

    fn shown(&self) -> Shown {
        let offered = self.attached.keys().filter(|hub| self.is_offered(hub));
        Shown {
            offered: offered.copied().collect(),
            logins: self.logins.difference(&self.refused).copied().collect(),
        }
    }

    fn address_of(&self, hub: &Fingerprint) -> Option<Address> {
        self.saved.book.as_ref()?.machine(hub)?.address
    }

    fn name_of(&self, hub: &Fingerprint) -> Option<String> {
        let here = self.attached.get(hub).and_then(|one| one.here.as_ref());
        let named = here.map(|here| here.machine.clone());
        let named = named.filter(|name| !name.is_empty());
        named.or_else(|| Some(self.saved.book.as_ref()?.machine(hub)?.name))
    }

    /// What the machines are called that another device would get: the user's,
    /// and those only this one has, if the user knows of the others.
    fn would_give(&self) -> Vec<String> {
        if self.is_unasked() {
            return self.machines().into_iter().map(|one| one.name).collect();
        }
        let shared = self.machines().into_iter().map(|machine| machine.hub);
        let old = self.had().filter(|(_, one)| {
            let here = one.here.as_ref();
            here.is_some_and(|here| here.control && here.protocol < SINCE)
        });
        let hubs = shared
            .chain(self.unshared())
            .chain(old.map(|(hub, _)| *hub));
        let hubs: BTreeSet<Fingerprint> = hubs.collect();
        hubs.iter().filter_map(|hub| self.name_of(hub)).collect()
    }

    /// The machines this device came to with its key, as one of the user's. Its
    /// own hub's login and those through SSH are good without the others.
    fn lent(&self) -> Vec<Fingerprint> {
        let machines = self.machines().into_iter().map(|machine| machine.hub);
        let is_keyless = |hub: &Fingerprint| {
            Some(*hub) == self.own.hub || self.attached.get(hub).is_some_and(Attached::is_keyless)
        };
        let lent = machines.filter(|hub| self.logins.contains(hub) && !is_keyless(hub));
        lent.collect()
    }

    /// Forgets the others, as this device is none of them any more, and the
    /// machines it had through them.
    fn alone(&mut self) -> Vec<Fingerprint> {
        let mut gone: Vec<Fingerprint> = mem::take(&mut self.saved.leaving).into_iter().collect();
        if gone.is_empty() {
            gone = self.lent();
        }
        for hub in &gone {
            self.logins.remove(hub);
        }
        self.refused.clear();
        self.term += 1;
        self.me = None;
        self.saved = Saved {
            distrust: self.own.hub.is_some(),
            to_revoke: mem::take(&mut self.saved.to_revoke),
            ..Saved::default()
        };
        gone
    }

    /// The machines that came with the book and this device has no login for.
    fn missing(&self) -> Vec<Machine> {
        let saved = &self.saved;
        let missing = self.machines().into_iter().filter(|machine| {
            let hub = &machine.hub;
            machine.address.is_some()
                && !self.has_login(hub)
                && !saved.dropped.contains(hub)
                && Some(*hub) != self.own.hub
        });
        missing.collect()
    }
}

fn card(device: &Device, own: &OwnDevice, id: &Id) -> What {
    What::Card {
        login: LoginKey(device.id()),
        login_sig: device.sign_for(id),
        name: own.name.clone(),
        kind: own.kind,
        hub: own.hub,
    }
}

/// What the user is told of a change, once it is saved.
#[derive(Default)]
struct Told {
    changed: bool,
    gone: Vec<Fingerprint>,
    removed: Option<Option<String>>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks a hub what `decide` says, unless that is nothing. It is on its way
    /// before anything else changes: whatever follows from a change comes to the
    /// hub after it.
    async fn ask<F: Future>(
        &self,
        decide: impl FnOnce(&mut State) -> Option<F>,
    ) -> Option<F::Output> {
        let mut decide = Some(decide);
        let mut asked = None;
        poll_fn(move |cx| {
            let Some(decide) = decide.take() else {
                let asked: &mut Pin<Box<F>> = asked.as_mut().expect("it was asked");
                return asked.as_mut().poll(cx).map(Some);
            };
            let mut state = self.state();
            let Some(ask) = decide(&mut state) else {
                return Poll::Ready(None);
            };
            // A client hands it on when it is first polled.
            asked.insert(Box::pin(ask)).as_mut().poll(cx).map(Some)
        })
        .await
    }

    /// The same as [`change`](Self::change), if this device was not alone since
    /// `term`.
    fn change_in<T>(
        self: &Arc<Self>,
        term: u64,
        change: impl FnOnce(&mut State) -> T,
    ) -> Option<T> {
        self.change(|state| (state.term == term).then(|| change(state)))
    }

    /// Does `change`, saves what came of it, and tells the app and the hubs.
    fn change<T>(self: &Arc<Self>, change: impl FnOnce(&mut State) -> T) -> T {
        let saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let (done, saved, told) = {
            let mut state = self.state();
            let machines: BTreeSet<Fingerprint> =
                state.machines().into_iter().map(|one| one.hub).collect();
            let mut lent = state.lent();
            let done = change(&mut state);
            let mut told = Told {
                removed: state.removed.take(),
                ..Told::default()
            };
            if told.removed.is_some() {
                // With those that nobody but itself spoke of.
                lent.extend(state.alone());
                lent.sort_unstable();
                lent.dedup();
                told.gone = lent;
            } else {
                // The hub on this computer stays its own.
                let own = state.own.hub;
                let now: BTreeSet<Fingerprint> =
                    state.machines().into_iter().map(|one| one.hub).collect();
                let gone = machines.difference(&now).copied();
                told.gone = gone
                    .filter(|hub| Some(*hub) != own && state.logins.remove(hub))
                    .collect();
                let book = state.saved.book.as_ref();
                if let Some(own) = own.filter(|own| machines.contains(own))
                    && book.is_some_and(|book| book.is_taken(&own))
                {
                    // Else this device would give it to them again.
                    state.saved.kept_here.insert(own);
                }
            }
            let text = serde_json::to_string(&state.saved).expect("it is JSON");
            let is_new = text != state.last;
            if is_new {
                state.last.clone_from(&text);
            }
            told.changed = is_new;
            (done, is_new.then_some(text), told)
        };
        if let Some(saved) = saved {
            self.sink.save(saved);
        }
        drop(saving);
        if !told.gone.is_empty() {
            self.sink.gone(told.gone);
        }
        if let Some(by) = told.removed {
            self.sink.removed(by);
        }
        if told.changed {
            self.version.send_modify(|version| *version += 1);
        }
        self.show(told.changed);
        self.look_after();
        done
    }

    /// Tells the app when it is to show something else.
    fn show(&self, changed: bool) {
        let is_new = {
            let mut state = self.state();
            let shown = state.shown();
            let is_new = shown != state.shown;
            state.shown = shown;
            is_new
        };
        if changed || is_new {
            self.sink.changed();
        }
    }

    /// Comes to every machine this device is to have and has no login for, and
    /// looks for one that is away where the others found it.
    fn look_after(self: &Arc<Self>) {
        let mut state = self.state();
        let hubs: Vec<Fingerprint> = state.attached.keys().copied().collect();
        for hub in hubs {
            let address = state.address_of(&hub);
            let Some(one) = state.attached.get_mut(&hub) else {
                continue;
            };
            if one.said == address {
                continue;
            }
            one.said.clone_from(&address);
            if one.here.is_none()
                && let Some((client, address)) = one.client.upgrade().zip(address)
            {
                client.look_at(address);
            }
        }
        let missing: BTreeSet<Fingerprint> = state
            .missing()
            .into_iter()
            .map(|machine| machine.hub)
            .collect();
        state.entering.retain(|hub, task| {
            let is_missing = missing.contains(hub);
            if !is_missing {
                task.abort();
            }
            is_missing
        });
        for hub in missing {
            state.entering.entry(hub).or_insert_with(|| {
                let coming = enter(Arc::downgrade(self), hub);
                self.runtime.spawn(coming).abort_handle()
            });
        }
    }

    /// A hub says by which entry this device is out. It counts everywhere only
    /// when one of its own others said so.
    fn is_gone(self: &Arc<Self>, hub: Fingerprint, gone: &Entry) {
        let Some(me) = self.state().id() else {
            return;
        };
        if !says_gone(gone, me) {
            return;
        }
        let shut_out = self.change(|state| {
            let book = state.saved.book.as_ref()?;
            if book.is_member(&gone.by) {
                state.take(std::slice::from_ref(gone));
                return None;
            }
            let by = book.card(&gone.by).map(|card| card.name);
            state.saved.out_at.insert(hub).then_some(by)
        });
        if let Some(by) = shut_out {
            self.sink.shut_out(hub, by);
        }
    }

    fn hear(self: &Arc<Self>, hub: Fingerprint, client: &Weak<Client>, news: News) {
        match news {
            News::Here(here) => {
                let mut state = self.state();
                if let Some(one) = state.attached.get_mut(&hub) {
                    if one.here.is_none() {
                        one.in_step = None;
                    }
                    one.here = Some(here);
                }
            }
            News::Address(address) => {
                let mut state = self.state();
                let one = state.attached.get_mut(&hub);
                if let Some(here) = one.and_then(|one| one.here.as_mut()) {
                    here.address = Some(address);
                }
            }
            News::Away => self.away(hub, client),
            News::Rejected => {
                self.away(hub, client);
                // Perhaps it lets one of the user's devices in anew.
                self.change(|state| {
                    if state.is_shared(&hub) && !state.saved.out_at.contains(&hub) {
                        state.refused.insert(hub);
                    }
                });
            }
            News::Book(book) => {
                let term = self.state().term;
                self.answered(hub, term, &book);
            }
            News::Handed(handed, ask) => self.handed(hub, handed, ask),
        }
        self.show(false);
    }

    /// The machine is not connected; `client` is the one that was.
    fn away(&self, hub: Fingerprint, client: &Weak<Client>) {
        let mut state = self.state();
        let one = state.attached.get_mut(&hub);
        if let Some(one) = one.filter(|one| one.client.ptr_eq(client)) {
            one.here = None;
        }
        drop(state);
        self.show(false);
    }

    /// Takes what a hub knows, as it was asked in `term`. Returns the digests of
    /// what this device knew before and after.
    fn answered(
        self: &Arc<Self>,
        hub: Fingerprint,
        term: u64,
        book: &HubBook,
    ) -> Option<(String, String)> {
        let digests = self.change_in(term, |state| {
            let before = state.digest();
            state.take(&book.entries);
            if let (Some(me), Some(known)) = (&state.me, &mut state.saved.book) {
                known.follow(me, &book.entries, now());
            }
            if let Some(one) = state.attached.get_mut(&hub) {
                one.member = book.member;
                one.may_share = book.may_share;
                one.knows_nobody = book.entries.is_empty();
                one.address.clone_from(&book.address);
                one.in_step = None;
            }
            if book.member {
                state.saved.out_at.remove(&hub);
            }
            (before, state.digest())
        })?;
        if let Some(gone) = &book.gone {
            self.is_gone(hub, gone);
        } else if book.out {
            let is_new = self.change(|state| !state.is_leaving() && state.saved.out_at.insert(hub));
            if is_new {
                self.sink.shut_out(hub, None);
            }
        }
        Some(digests)
    }

    /// Keeps the book in step with one hub, and does there what is to be done.
    /// Says when to come again by itself.
    async fn sync(self: &Arc<Self>, hub: Fingerprint, client: &Client) -> Option<Duration> {
        let (knows, revokes) = {
            let state = self.state();
            let one = state.attached.get(&hub)?;
            one.here.as_ref().filter(|here| here.control)?;
            (one.knows(), state.saved.to_revoke.contains_key(&hub))
        };
        if revokes {
            self.revoke(hub, client).await;
        }
        if !knows {
            return None;
        }
        let mut term = 0;
        let distrusted = self.ask(|state| {
            term = state.term;
            let here = state.attached.get(&hub)?.here.as_ref()?;
            let distrusts = state.saved.distrust && state.own.hub == Some(hub) && here.local;
            distrusts.then(|| client.distrust())
        });
        // What a hub could not do now is asked again in a while.
        let mut again = None;
        match distrusted.await {
            Some(Ok(Ok(()))) => {
                self.change_in(term, |state| state.saved.distrust = false);
            }
            Some(Ok(Err(_))) => again = Some(FIRST_UNHEARD),
            Some(Err(_)) | None => {}
        }
        let retry = self.compare(hub, client).await;

        let shared = self.share(hub, client, false, |state| {
            let Some(one) = state.attached.get(&hub) else {
                return false;
            };
            let is_done = one.member && state.is_shared(&hub);
            let is_own = state.own.hub == Some(hub)
                && !state.saved.unasked
                && !state.others().is_empty()
                && !is_done;
            // It was told to forget them, and may be told of them anew.
            let forgot = one.knows_nobody
                && one.may_share
                && !one.member
                && !state.others().is_empty()
                && state.is_shared(&hub);
            let wanted = is_own || forgot || state.saved.to_share.contains(&hub);
            // Where it is out only the user can start over.
            let may = !state.saved.kept_here.contains(&hub) && !state.saved.out_at.contains(&hub);
            wanted && may
        });
        if let Some(Err(_) | Ok(Err(_))) = shared.await {
            let can = self.change(|state| {
                let one = state.attached.get(&hub);
                let can = one.is_none_or(|one| one.here.is_none() || one.may_share || one.member);
                if !can {
                    state.saved.to_share.remove(&hub);
                }
                can
            });
            again = can.then_some(FIRST_UNHEARD).or(again);
        }
        [again, retry, self.found_elsewhere(hub)]
            .into_iter()
            .flatten()
            .min()
    }

    /// Ends the pairing of devices that were removed at a hub that knows nothing
    /// of the book.
    async fn revoke(self: &Arc<Self>, hub: Fingerprint, client: &Client) {
        let Ok(Ok(devices)) = client.devices().await else {
            return;
        };
        let to_revoke = {
            let state = self.state();
            state.saved.to_revoke.get(&hub).cloned().unwrap_or_default()
        };
        for login in to_revoke {
            let id = info_id(&login);
            let theirs = devices
                .iter()
                .find(|device| device.id.as_ref() == Some(&id) && !device.this);
            if let Some(device) = theirs {
                // Perhaps the user let it in again meanwhile.
                let revoked = self.ask(|state| {
                    let to_revoke = state.saved.to_revoke.get(&hub)?;
                    let name = device.name.clone();
                    to_revoke
                        .contains(&login)
                        .then(|| client.revoke_device(name))
                });
                if matches!(revoked.await, Some(Err(_))) {
                    return;
                }
            }
            self.change(|state| {
                if let Some(to_revoke) = state.saved.to_revoke.get_mut(&hub) {
                    to_revoke.remove(&login);
                    if to_revoke.is_empty() {
                        state.saved.to_revoke.remove(&hub);
                    }
                }
            });
        }
    }

    async fn compare(self: &Arc<Self>, hub: Fingerprint, client: &Client) -> Option<Duration> {
        let mut digest = String::new();
        let mut term = 0;
        let compared = self.ask(|state| {
            term = state.term;
            digest = state.digest();
            let is_new = state.attached.get(&hub)?.in_step.as_ref() != Some(&digest);
            is_new.then(|| client.compare(state.id(), digest.clone(), None))
        });
        // What a hub says of itself does not open the book to it.
        let gives = |state: &State| state.is_shared(&hub) || state.own.hub == Some(hub);
        let theirs = match compared.await? {
            Ok(Ok(theirs)) => theirs,
            // It knows more than it can say: who is gone makes room there.
            Ok(Err(_)) => {
                let told = self.ask(|state| {
                    let book = state.saved.book.as_ref();
                    let book = book.filter(|_| state.term == term && gives(state))?;
                    let gone = Some(book.removals());
                    Some(client.compare(state.id(), book.digest(), gone))
                });
                return match told.await? {
                    Ok(Ok(Some(theirs))) => {
                        self.answered(hub, term, &theirs);
                        Some(FIRST_UNHEARD)
                    }
                    _ => Some(SLOWEST_UNHEARD),
                };
            }
            Err(_) => return None,
        };
        let Some(theirs) = theirs else {
            self.in_step(hub, term, true, digest);
            return None;
        };
        let (_, mut told) = self.answered(hub, term, &theirs)?;
        let mut member = theirs.member;
        let mut digest = String::new();
        let handed = self.ask(|state| {
            let book = state.saved.book.as_ref();
            let book = book.filter(|_| state.term == term && gives(state))?;
            let mut lacks = book.entries();
            lacks.retain(|one| !theirs.entries.contains(one));
            digest = book.digest();
            (!lacks.is_empty()).then(|| client.compare(state.id(), digest.clone(), Some(lacks)))
        });
        if let Some(answer) = handed.await {
            told.clone_from(&digest);
            match answer {
                Ok(Ok(Some(theirs))) => {
                    member = theirs.member;
                    let (before, after) = self.answered(hub, term, &theirs)?;
                    // Else more was said meanwhile, which it does not know yet.
                    if before == digest {
                        told = after;
                    }
                }
                Ok(Ok(None)) => member = true,
                _ => return None,
            }
        }
        self.in_step(hub, term, member, told);
        let state = self.state();
        // It may not have heard yet that this device is one of them.
        let is_out = state.saved.out_at.contains(&hub);
        (state.is_shared(&hub) && !member && !is_out).then_some(FIRST_UNHEARD)
    }

    /// The hub knows all that is in the book with this digest.
    fn in_step(&self, hub: Fingerprint, term: u64, member: bool, digest: String) {
        let mut state = self.state();
        let is_so = state.term == term;
        if let Some(one) = state.attached.get_mut(&hub).filter(|_| is_so) {
            one.member = member;
            // Else it is asked again in a while.
            one.in_step = member.then_some(digest);
        }
        drop(state);
        self.show(false);
    }

    /// Says anew where the machine is found, when that is another place than the
    /// others know. Or says how long to wait with that.
    fn found_elsewhere(self: &Arc<Self>, hub: Fingerprint) -> Option<Duration> {
        self.change(|state| {
            let machine = state.saved.book.as_ref()?.machine(&hub)?;
            let one = state.attached.get(&hub).filter(|one| one.member)?;
            let address = one.found_at()?.clone();
            if machine.address.as_ref() == Some(&address) || state.is_leaving() {
                return None;
            }
            let ago = Duration::from_millis(now().saturating_sub(machine.at));
            if machine.address.is_some() && ago < MOVED {
                return Some(MOVED - ago);
            }
            let name = state.name_of(&hub)?;
            let address = Some(address);
            let (me, book) = state.signer(&self.device);
            book.say(me, What::Machine { hub, name, address }, now());
            None
        })
    }

    /// Has the hub trust the user's devices, and tells them of the machine.
    ///
    /// Only if it is `wanted` at the moment it is asked for; none when not, or
    /// when this device leaves the others.
    async fn share(
        self: &Arc<Self>,
        hub: Fingerprint,
        client: &Client,
        start_over: bool,
        wanted: impl FnOnce(&State) -> bool,
    ) -> Option<Reply<()>> {
        let mut term = None;
        let trusted = self.ask(|state| {
            if state.is_leaving() || !wanted(state) {
                return None;
            }
            term = Some(state.term);
            if state.attached.get(&hub).is_some_and(|one| one.member) {
                return None;
            }
            let (me, book) = state.signer(&self.device);
            Some(client.trust(me.id(), book.entries(), start_over))
        });
        let trusted = trusted.await;
        let term = term?;
        match trusted {
            Some(Ok(Ok(Some(book)))) => {
                self.answered(hub, term, &book)?;
                if !book.member {
                    return Some(Ok(Err("that machine does not take this device".into())));
                }
            }
            Some(Ok(Ok(None))) | None => {}
            Some(Ok(Err(refused))) => return Some(Ok(Err(refused))),
            Some(Err(e)) => return Some(Err(e)),
        }
        self.change_in(term, |state| {
            if state.is_leaving() {
                return Ok(Err(LEFT.into()));
            }
            let name = state.name_of(&hub).unwrap_or_default();
            let address = state
                .attached
                .get(&hub)
                .and_then(Attached::found_at)
                .cloned();
            state.saved.to_share.remove(&hub);
            state.saved.kept_here.remove(&hub);
            if let Some(one) = state.attached.get_mut(&hub) {
                one.member = true;
                one.in_step = None;
            }
            let (me, book) = state.signer(&self.device);
            match book.say(me, What::Machine { hub, name, address }, now()) {
                true => Ok(Ok(())),
                false => Ok(Err("there are as many machines as there can be".into())),
            }
        })
    }

    /// The app of the user's that showed the code gives this device its others.
    fn handed(self: &Arc<Self>, hub: Fingerprint, handed: Handed, ask: bool) {
        // What it means, looked at apart: nobody of them is trusted for that.
        let mut theirs = Book::default();
        if theirs.adopt(handed.id, &handed.entries, now()).is_err() {
            return;
        }
        let names = |state: &State| {
            let own = state.own.hub;
            let known = state.saved.book.as_ref();
            let is_known = known.is_some_and(|book| book.is_member(&handed.id));
            let ours: Vec<String> = state.others().into_iter().map(|card| card.name).collect();
            let shared = state.machines().into_iter().map(|machine| machine.hub);
            let hubs: BTreeSet<Fingerprint> = shared.chain(state.unshared()).chain(own).collect();
            let hubs = hubs.iter().filter(|one| **one != hub);
            let machines: Vec<String> = hubs.filter_map(|hub| state.name_of(hub)).collect();
            (is_known, ours, machines)
        };
        let mut state = self.state();
        let (is_known, our_devices, our_machines) = names(&state);
        let has_own = !our_devices.is_empty() || !our_machines.is_empty();
        if is_known || !ask && !has_own {
            drop(state);
            self.joined(hub, handed, false);
            return;
        }
        state.last_asked += 1;
        let number = state.last_asked;
        let from = theirs.card(&handed.id).map(|card| card.name);
        let own = LoginKey(self.device.id());
        let devices = theirs.members();
        let devices = devices.filter(|card| card.id != handed.id && card.login != own);
        let machines = theirs.machines().into_iter().map(|machine| machine.name);
        let links = handed.machines.iter().map(|one| one.machine.clone());
        let join = Joining {
            number,
            hub,
            from: from.unwrap_or_default(),
            devices: devices.map(|card| card.name).collect(),
            machines: machines.chain(links).collect(),
            our_devices,
            our_machines,
        };
        state.asked.insert(number, (hub, handed));
        drop(state);
        self.sink.asks_to_join(join);
    }

    /// Joins the devices of whoever handed them over; `said` when the user was
    /// asked.
    fn joined(self: &Arc<Self>, via: Fingerprint, handed: Handed, said: bool) {
        let Handed {
            id,
            entries,
            machines,
        } = handed;
        let joined = self.change(|state| {
            let was_alone = state.others().is_empty();
            let (me, book) = state.signer(&self.device);
            let joined: Result<Taken, NotTaken> = book.join(me, id, &entries, now());
            if joined.is_err() {
                return false;
            }
            state.saved.unasked = !said && (state.saved.unasked || was_alone);
            if said {
                let hubs = state.unshared().into_iter().filter(|hub| *hub != via);
                let hubs: Vec<Fingerprint> = hubs.collect();
                state.saved.to_share.extend(hubs);
            }
            true
        });
        if joined && !machines.is_empty() {
            let circle = self.clone();
            self.runtime
                .spawn(async move { circle.enroll(machines, id).await });
        }
    }

    /// Comes to machines whose hubs know nothing of the book.
    async fn enroll(self: Arc<Self>, machines: Vec<Introduced>, by: Id) {
        let (term, known, name, kind, by) = {
            let state = self.state();
            let known: Vec<[u8; 32]> = state.logins.iter().map(|hub| hub.0).collect();
            let by = state.saved.book.as_ref().and_then(|book| book.card(&by));
            let OwnDevice { name, kind, .. } = state.own.clone();
            (state.term, known, name, kind, by.map(|card| card.name))
        };
        let came = enroll_with_all(&self.device, machines, &known, &name, kind).await;
        for enrolled in came.into_iter().filter_map(|came| came.enrolled.ok()) {
            let hub = Fingerprint(enrolled.login.fingerprint);
            // They came from the others: nothing to somebody who left them.
            if self
                .change_in(term, |state| state.logins.insert(hub))
                .is_some()
            {
                self.sink.came(enrolled, by.clone());
            }
        }
    }
}

impl Membership for Inner {
    fn card(&self) -> Entry {
        // Saved before anybody hears of it: what only the app knew would be
        // gone with it.
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let (card, saved) = {
            let mut state = self.state();
            let (me, book) = state.signer(&self.device);
            let id = me.id();
            let card = book.card_entry(&id).expect("it says who it is").clone();
            let text = serde_json::to_string(&state.saved).expect("it is JSON");
            state.last.clone_from(&text);
            (card, text)
        };
        self.sink.save(saved);
        card
    }

    fn renew(&self) {
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = {
            let mut state = self.state();
            let new = Signer::generate();
            let card = card(&self.device, &state.own, &new.id());
            if let (Some(me), Some(book)) = (state.me.take(), &mut state.saved.book) {
                book.renew(&me, &new, card, now());
            }
            state.saved.secret = Some(LoginKey(new.seed()));
            state.me = Some(new);
            let text = serde_json::to_string(&state.saved).expect("it is JSON");
            state.last.clone_from(&text);
            text
        };
        self.sink.save(saved);
        self.version.send_modify(|version| *version += 1);
    }
}

/// Keeps one attached machine in step until the app lets go of it.
async fn keep(
    circle: Weak<Inner>,
    hub: Fingerprint,
    client: Weak<Client>,
    mut news: mpsc::UnboundedReceiver<News>,
) {
    let Some(mut version) = circle.upgrade().map(|circle| circle.version.subscribe()) else {
        return;
    };
    let mut again: Option<Instant> = None;
    let mut unheard = FIRST_UNHEARD;
    loop {
        let waits = async {
            match again {
                Some(at) => sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let heard = tokio::select! {
            one = news.recv() => match one {
                Some(one) => Some(one),
                None => {
                    // The app let go of it.
                    if let Some(circle) = circle.upgrade() {
                        circle.away(hub, &client);
                    }
                    return;
                }
            },
            changed = version.changed() => match changed {
                Ok(()) => None,
                Err(_) => return,
            },
            () = waits => None,
        };
        let Some(circle) = circle.upgrade() else {
            return;
        };
        if let Some(one) = heard {
            circle.hear(hub, &client, one);
        }
        // All that is in is heard first.
        while let Ok(one) = news.try_recv() {
            circle.hear(hub, &client, one);
        }
        version.borrow_and_update();
        let Some(client) = client.upgrade() else {
            return;
        };
        again = circle.sync(hub, &client).await.map(|after| {
            let after = if after == FIRST_UNHEARD {
                let after = unheard;
                unheard = (unheard * 2).min(SLOWEST_UNHEARD);
                after
            } else {
                unheard = FIRST_UNHEARD;
                after
            };
            Instant::now() + after
        });
    }
}

/// Comes to a machine that another device shares, however long it is away.
async fn enter(circle: Weak<Inner>, hub: Fingerprint) {
    let (mut pulse, mut version) = match circle.upgrade() {
        Some(circle) => (circle.device.pulse(), circle.version.subscribe()),
        None => return,
    };
    let (mut away, mut unheard) = (FIRST_RETRY, FIRST_UNHEARD);
    loop {
        version.borrow_and_update();
        pulse.borrow_and_update();
        let Some(inner) = circle.upgrade() else {
            return;
        };
        let (address, letter) = {
            let state = inner.state();
            let missing = state
                .missing()
                .into_iter()
                .find(|machine| machine.hub == hub);
            let (Some(address), Some(book), Some(id)) = (
                missing.and_then(|machine| machine.address),
                state.saved.book.as_ref(),
                state.id(),
            ) else {
                return;
            };
            let enroll = Enroll::of(&state.own.name, state.own.kind);
            let entries = book.vouching();
            (
                address,
                Letter {
                    enroll,
                    id,
                    entries,
                },
            )
        };
        let answer = inner.device.enter(hub, &address, &letter).await;
        let wait = match answer {
            Ok(answer @ Enrolling::Enrolled { .. }) => {
                match Enrolled::read(answer, hub.0, &address) {
                    Ok(enrolled) => {
                        let by = inner.change(|state| {
                            // This device may have left, or the user taken the
                            // machine off it.
                            if !state.missing().iter().any(|machine| machine.hub == hub) {
                                return None;
                            }
                            state.logins.insert(hub);
                            state.refused.remove(&hub);
                            state.saved.out_at.remove(&hub);
                            // This task is at its end, and not to be ended here.
                            state.entering.remove(&hub);
                            let book = state.saved.book.as_ref()?;
                            let by = book.machine(&hub)?.by;
                            Some(book.card(&by).map(|card| card.name))
                        });
                        if let Some(by) = by {
                            inner.sink.came(enrolled, by);
                        }
                        return;
                    }
                    Err(_) => SLOWEST_UNHEARD,
                }
            }
            Ok(Enrolling::Refused { gone, .. }) => {
                if let Some(gone) = gone {
                    inner.is_gone(hub, &gone);
                }
                let wait = unheard;
                unheard = (unheard * 2).min(SLOWEST_UNHEARD);
                wait
            }
            Err(Error::Unreachable(_) | Error::Closed(_)) => {
                let wait = away;
                away = (away * 2).min(SLOWEST_RETRY);
                wait
            }
            // A hub that knows nothing of this.
            Err(_) => SLOWEST_UNHEARD,
        };
        drop(inner);
        tokio::select! {
            () = sleep(wait) => {}
            _ = pulse.changed() => away = FIRST_RETRY,
            // Another address, or a word of somebody the hub trusts.
            changed = version.changed() => if changed.is_err() { return },
        }
    }
}

impl Circle {
    /// The user's devices as `saved` has them ([`CircleSink::save`]). `logins`
    /// are the hubs the app has a login for. Must be called inside a Tokio
    /// runtime.
    pub fn new(
        device: Arc<Device>,
        own: OwnDevice,
        saved: Option<&str>,
        logins: impl IntoIterator<Item = Fingerprint>,
        sink: Arc<dyn CircleSink>,
    ) -> Self {
        let last = saved.unwrap_or_default().to_owned();
        let saved: Saved = serde_json::from_str(&last).unwrap_or_default();
        let me = saved.secret.map(|seed| Signer::from_seed(seed.0));
        #[cfg(feature = "demo")]
        let logins = logins
            .into_iter()
            .filter(|hub| !crate::demo::is_its(&hub.0));
        let inner = Arc::new(Inner {
            device,
            sink,
            state: Mutex::new(State {
                own: own.clone(),
                me,
                saved,
                last,
                logins: logins.into_iter().collect(),
                refused: BTreeSet::new(),
                attached: BTreeMap::new(),
                entering: BTreeMap::new(),
                asked: BTreeMap::new(),
                last_asked: 0,
                expected: BTreeSet::new(),
                removed: None,
                term: 0,
                shown: Shown::default(),
            }),
            saving: Mutex::default(),
            version: watch::Sender::new(0),
            runtime: Handle::current(),
        });
        let member: Weak<Inner> = Arc::downgrade(&inner);
        inner.device.be_member(member);
        let circle = Self(inner);
        let gone = circle.0.change(|state| {
            // It said that it leaves, and was ended before it was alone.
            let left = state.id().is_some_and(|me| {
                let book = state.saved.book.as_ref();
                book.is_some_and(|book| !book.is_member(&me))
            });
            if left { state.alone() } else { Vec::new() }
        });
        if !gone.is_empty() {
            let sink = circle.0.sink.clone();
            circle.0.runtime.spawn(async move { sink.gone(gone) });
        }
        circle.set_own(own);
        circle
    }

    /// What this device is called now, and which hub is on it.
    pub fn set_own(&self, own: OwnDevice) {
        let device = &self.0.device;
        self.0.change(|state| {
            state.own = own;
            if state.saved.book.is_none() {
                return;
            }
            let own = state.own.clone();
            let (me, book) = state.signer(device);
            let said = book.card(&me.id());
            let is_so = said.is_some_and(|card| {
                (card.kind, card.hub) == (own.kind, own.hub)
                    && Some(card.name) == super::cleaned(&own.name)
            });
            if !is_so {
                let card = card(device, &own, &me.id());
                book.say(me, card, now());
            }
        });
    }

    /// Keeps the book in step with the hub of `client` from now on. To be called
    /// for every machine the app connects to, its own too.
    pub fn attach(&self, client: &Arc<Client>) {
        let hub = Fingerprint(client.hub());
        #[cfg(feature = "demo")]
        if crate::demo::is_its(&hub.0) {
            // The others have a demo of their own.
            return;
        }
        let news = client.news();
        let keeping = keep(Arc::downgrade(&self.0), hub, Arc::downgrade(client), news);
        self.0.change(|state| {
            // Not before it is in: the first it hears would be of a machine that
            // nobody knows.
            let task = self.0.runtime.spawn(keeping).abort_handle();
            let one = Attached {
                client: Arc::downgrade(client),
                here: None,
                member: false,
                may_share: false,
                knows_nobody: false,
                address: None,
                said: state.address_of(&hub),
                in_step: None,
                task,
            };
            if let Some(before) = state.attached.insert(hub, one) {
                before.task.abort();
            }
            state.logins.insert(hub);
            state.refused.remove(&hub);
            state.saved.dropped.remove(&hub);
        });
    }

    /// The user's devices, this one first. None as long as it has no other.
    pub fn devices(&self) -> Vec<CircleDevice> {
        let state = self.0.state();
        let others = state.others();
        let own = state
            .id()
            .and_then(|id| state.saved.book.as_ref()?.card(&id))
            .filter(|_| !others.is_empty());
        let all = own.into_iter().chain(others);
        all.map(|card| state.describe(card)).collect()
    }

    pub fn machines(&self) -> Vec<CircleMachine> {
        let state = self.0.state();
        let book = state.saved.book.as_ref();
        let machines = state.machines().into_iter().map(|machine| CircleMachine {
            has_login: state.has_login(&machine.hub),
            hub: machine.hub,
            name: machine.name,
            shared_by: book.and_then(|book| Some(book.card(&machine.by)?.name)),
        });
        machines.collect()
    }

    /// To whom the machine could be given now. None when it is given already,
    /// this device cannot do that, or the user has no other.
    pub fn sharing(&self, hub: Fingerprint) -> Option<Sharing> {
        let state = self.0.state();
        let others = state.others().into_iter();
        state.is_offered(&hub).then(|| Sharing {
            others: others.map(|card| state.describe(card)).collect(),
            first: state.saved.unasked,
        })
    }

    /// Gives the machine to the user's other devices, now and later.
    pub async fn share(&self, hub: Fingerprint) -> Reply<()> {
        let client = {
            let mut state = self.0.state();
            state.saved.unasked = false;
            state
                .attached
                .get(&hub)
                .and_then(|one| one.client.upgrade())
        };
        let Some(client) = client else {
            return Err(Error::Closed("try again once it is back".into()));
        };
        let shared = self.0.share(hub, &client, false, |_| true).await;
        shared.unwrap_or_else(|| Ok(Err(LEFT.into())))
    }

    /// The user keeps the machine to this device: it is not given to others with
    /// the next one that joins.
    pub fn keep_here(&self, hub: Fingerprint) {
        self.0.change(|state| {
            state.saved.kept_here.insert(hub);
            state.saved.to_share.remove(&hub);
        });
    }

    /// Whether to ask *Is it yours?* of the device that used the code `ticket`
    /// ([`crate::Observer::device_added`]). None when it did not prove itself,
    /// may only watch, or is one of them already: that one gets by itself what
    /// it lacks.
    pub fn asks(&self, client: &Arc<Client>, ticket: u64) -> Option<Newcomer> {
        let (card, _) = client.shown().joiner(ticket)?;
        let hub = Fingerprint(client.hub());
        let (machines, is_known) = {
            let mut state = self.0.state();
            let book = state.saved.book.as_ref();
            let is_member = book.is_some_and(|book| book.is_member(&card.id));
            let is_known = state.expected.remove(&(hub, ticket)) || is_member;
            (state.would_give(), is_known)
        };
        if is_known {
            let (circle, client) = (self.0.clone(), client.clone());
            self.0
                .runtime
                .spawn(async move { circle.lets_join(&client, ticket).await });
            return None;
        }
        Some(Newcomer {
            name: card.name,
            kind: card.kind,
            machines,
        })
    }

    /// The user says that this device is theirs: it gets all their machines, now
    /// and later, and what it has comes to the others.
    pub async fn joins(&self, client: &Arc<Client>, ticket: u64) -> Reply<()> {
        self.0.lets_join(client, ticket).await
    }

    /// Lets the machine nearby that asks at this computer in
    /// ([`crate::Observer::asked`]), and has it join the user's devices.
    pub async fn lets_in(&self, client: &Arc<Client>, ask: u64) -> Reply<()> {
        let hub = Fingerprint(client.hub());
        let answered = client.answer_ask_own(ask).await?;
        Ok(answered.map(|ticket| {
            self.0.state().expected.insert((hub, ticket));
        }))
    }

    /// The user joins the devices of the other ([`CircleSink::asks_to_join`]).
    pub fn join(&self, number: u64) {
        let asked = self.0.state().asked.remove(&number);
        if let Some((hub, handed)) = asked {
            self.0.joined(hub, handed, true);
        }
    }

    pub fn decline(&self, number: u64) {
        self.0.state().asked.remove(&number);
    }

    /// The devices that came in through this one alone: they go with it, but for
    /// those the user keeps.
    pub fn goes_with(&self, id: Id) -> Vec<CircleDevice> {
        let state = self.0.state();
        let (Some(me), Some(book)) = (&state.me, &state.saved.book) else {
            return Vec::new();
        };
        let ids = book.goes_with(me, id);
        let cards = ids.iter().filter_map(|id| book.card(id));
        let mut devices: Vec<_> = cards.map(|card| state.describe(card)).collect();
        devices.sort_by_key(|device| std::cmp::Reverse(device.since));
        devices
    }

    /// Removes a device everywhere, and those that came in through it but for
    /// `keep`; with `its_machine` the machine it runs on, too. Says why when it
    /// is one of them still.
    pub fn remove_device(&self, id: Id, keep: &[Id], its_machine: bool) -> Result<(), String> {
        let device = &self.0.device;
        self.0.change(|state| {
            let machines = state.logins.clone();
            let (me, book) = state.signer(device);
            if id == me.id() {
                return Err("this device leaves the others instead".into());
            }
            let hub = book.card(&id).and_then(|card| card.hub);
            let taken = book.remove(me, id, keep, &machines, now());
            if book.is_member(&id) {
                return Err(
                    "this device removed too many already; remove it on another one of yours"
                        .into(),
                );
            }
            if let Some(hub) = hub.filter(|_| its_machine) {
                book.say(me, What::MachineGone { hub }, now());
            }
            let logins: BTreeSet<LoginKey> = taken
                .removed
                .into_iter()
                .flat_map(|one| one.logins)
                .collect();
            let elsewhere = state.attached.keys().filter(|hub| !state.is_shared(hub));
            let elsewhere: Vec<Fingerprint> = elsewhere.copied().collect();
            for hub in elsewhere {
                let to_revoke = state.saved.to_revoke.entry(hub).or_default();
                to_revoke.extend(&logins);
            }
            Ok(())
        })
    }

    /// Takes a machine from every device.
    pub fn remove_machine(&self, hub: Fingerprint) {
        let device = &self.0.device;
        self.0.change(|state| {
            let (me, book) = state.signer(device);
            book.say(me, What::MachineGone { hub }, now());
        });
    }

    /// The user took a machine off this device alone: it does not come back by
    /// itself.
    pub fn forget(&self, hub: Fingerprint) {
        self.0.change(|state| {
            state.logins.remove(&hub);
            if state.is_shared(&hub) {
                state.saved.dropped.insert(hub);
            }
            state.saved.kept_here.remove(&hub);
            state.saved.to_share.remove(&hub);
            state.saved.to_revoke.remove(&hub);
            if let Some(one) = state.attached.remove(&hub) {
                one.task.abort();
            }
        });
    }

    /// This device is none of the user's others any more. Comes back once the
    /// hubs that answer have heard it.
    pub async fn leave(&self) {
        let device = &self.0.device;
        let (term, told) = self.0.change(|state| {
            let term = state.term;
            if state.others().is_empty() {
                return (term, Vec::new());
            }
            state.saved.leaving = state.lent().into_iter().collect();
            let (me, book) = state.signer(device);
            book.leave(me, now());
            let (id, digest, entries) = (me.id(), book.digest(), book.entries());
            let hubs = state.attached.iter().filter(|(hub, one)| {
                one.knows() && (state.is_shared(hub) || state.own.hub == Some(**hub))
            });
            let clients = hubs.filter_map(|(_, one)| one.client.upgrade());
            let told = clients.map(|client| (client, id, digest.clone(), entries.clone()));
            (term, told.collect())
        });
        let telling = told
            .into_iter()
            .map(|(client, id, digest, entries)| async move {
                let _ = client.compare(Some(id), digest, Some(entries)).await;
            });
        let _ = timeout(GOODBYE, join_all(telling)).await;
        let gone = self.0.change_in(term, State::alone).unwrap_or_default();
        if !gone.is_empty() {
            self.0.sink.gone(gone);
        }
    }

    /// Has the hub on this machine trust nobody of the user's any more, and then
    /// this device and its others again: when a thief was there first.
    pub async fn start_over(&self, client: &Arc<Client>) -> Reply<()> {
        let hub = Fingerprint(client.hub());
        let mut term = 0;
        let distrusted = self.0.ask(|state| {
            term = state.term;
            (!state.is_leaving()).then(|| client.distrust())
        });
        match distrusted.await {
            Some(Ok(Ok(()))) => {}
            Some(answer) => return answer,
            None => return Ok(Err(LEFT.into())),
        }
        self.0.change_in(term, |state| {
            if let Some(one) = state.attached.get_mut(&hub) {
                one.member = false;
            }
        });
        let shared = self
            .0
            .share(hub, client, true, |state| state.term == term)
            .await;
        shared.unwrap_or_else(|| Ok(Err(LEFT.into())))
    }
}

impl Drop for Circle {
    fn drop(&mut self) {
        let mut state = self.0.state();
        for one in state.attached.values() {
            one.task.abort();
        }
        for task in state.entering.values() {
            task.abort();
        }
        state.attached.clear();
        state.entering.clear();
    }
}

impl Inner {
    async fn lets_join(self: &Arc<Self>, client: &Client, ticket: u64) -> Reply<()> {
        let hub = Fingerprint(client.hub());
        let Some((_, card)) = client.shown().joiner(ticket) else {
            return Ok(Err("this code is not one of this app's any more".into()));
        };
        // First the machines, so that they are in what it is handed.
        let (term, unshared, old) = {
            let mut state = self.state();
            if state.is_leaving() {
                return Ok(Err(LEFT.into()));
            }
            let is_unasked = state.is_unasked();
            state.saved.unasked = is_unasked;
            let one = |hub: &Fingerprint| {
                let one = state.attached.get(hub)?;
                Some((*hub, one.here.is_some(), one.client.upgrade()?))
            };
            let unshared = state.unshared();
            let unshared = unshared.iter().filter(|_| !is_unasked);
            let unshared: Vec<_> = unshared.filter_map(one).collect();
            let old = state.attached.iter().filter(|(_, one)| {
                let here = one.here.as_ref();
                !is_unasked && here.is_some_and(|here| here.control && here.protocol < SINCE)
            });
            let old: Vec<_> = old
                .filter_map(|(hub, one)| Some((state.name_of(hub)?, one.client.upgrade()?)))
                .collect();
            (state.term, unshared, old)
        };
        let sharing = unshared.iter().map(|(hub, is_here, client)| async move {
            let shared = *is_here
                && matches!(
                    self.share(*hub, client, false, |state| state.term == term)
                        .await,
                    Some(Ok(Ok(())))
                );
            (!shared).then_some(*hub)
        });
        let later: Vec<Fingerprint> = join_all(sharing).await.into_iter().flatten().collect();
        let links = old.iter().map(|(machine, client)| async move {
            let link = client.invite_plain(true).await.ok()?.ok()?.link;
            Some(Introduced {
                machine: machine.clone(),
                link,
            })
        });
        let machines = join_all(links).await.into_iter().flatten().collect();
        let handed = self.change_in(term, |state| {
            if state.is_leaving() {
                return Err(LEFT);
            }
            // The user wants it here, whatever was before.
            if let Some(card) = Card::read(&card) {
                state.saved.to_revoke.retain(|_, logins| {
                    logins.remove(&card.login);
                    !logins.is_empty()
                });
            }
            state.saved.to_share.extend(later);
            let (me, book) = state.signer(&self.device);
            let is_in = book.let_in(me, &card, now());
            let handed = is_in.then(|| Handed {
                id: me.id(),
                entries: book.entries(),
                machines,
            });
            handed.ok_or("there are as many devices as there can be")
        });
        let handed = match handed.unwrap_or(Err(LEFT)) {
            Ok(handed) => handed,
            Err(refused) => return Ok(Err(refused.into())),
        };
        let Some(sealed) = client.shown().seal(ticket, &hub.0, &handed) else {
            return Ok(Err("this code is not one of this app's any more".into()));
        };
        client.hand_over(ticket, sealed).await
    }
}
