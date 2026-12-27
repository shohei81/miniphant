//! What the hub knows of the user's devices ([`mphant_client::circle`]): it
//! lets their devices in without a code, and passes on what they say of each
//! other. It adds nothing of its own to that but whom this machine shut out.
//!
//! `circle.json` is changed under the lock of `devices.json` and written before
//! it. When the hub ends in between, it ends the pairings that are ruled out as
//! it starts ([`tidy`]).

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_client::circle::{Book, Card, MAX_BATCH, Taken};
use mphant_protocol::ServerMessage;
use mphant_protocol::circle::{Entry, Fingerprint, Id, Letter, LoginKey};
use mphant_protocol::login::Enrolling;
use tokio::time::timeout;

use crate::devices::{self, Device, How};
use crate::peer::OPENING;
use crate::{Hub, store};

fn path(home: &Path) -> PathBuf {
    home.join("circle.json")
}

/// Changes whenever the book is rewritten.
pub(crate) fn modified(home: &Path) -> Option<SystemTime> {
    fs::metadata(path(home)).and_then(|m| m.modified()).ok()
}

pub fn read(home: &Path) -> Result<Book> {
    let path = path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Book::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn save(home: &Path, book: &Book) -> Result<()> {
    store::write_private(&path(home), &serde_json::to_vec(book)?)
}

/// In milliseconds since the Unix epoch.
fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

fn logins(book: &Book) -> BTreeSet<LoginKey> {
    book.members().map(|card| card.login).collect()
}

/// Changes the book, and ends every pairing that came to its end by that:
/// returns their names, too. The registry is the caller's to hold
/// ([`devices::lock`]).
fn change_held(
    home: &Path,
    change: impl FnOnce(&mut Book) -> Result<Taken>,
) -> Result<(Taken, Vec<String>)> {
    let mut book = read(home)?;
    let before = logins(&book);
    let taken = change(&mut book)?;
    if !taken.changed {
        return Ok((taken, Vec::new()));
    }
    save(home, &book)?;
    let ended = before.difference(&logins(&book)).copied().collect();
    let names = settle(home, &book, &ended)?;
    Ok((taken, names))
}

fn change(home: &Path, change: impl FnOnce(&mut Book) -> Result<Taken>) -> Result<Taken> {
    let _held = devices::lock(home)?;
    Ok(change_held(home, change)?.0)
}

/// Ends the pairings the book rules out, for a hub that was ended before it had
/// done so.
pub(crate) fn tidy(home: &Path) -> Result<()> {
    let _held = devices::lock(home)?;
    settle(home, &read(home)?, &BTreeSet::new())?;
    Ok(())
}

/// Ends the pairings the book rules out, those with one of the login keys
/// `ended`, and those of whom nobody let in who may be here themselves: from
/// the machine and its members on, each stands by the word of one that does.
/// Returns whose pairing ended. The registry is held.
pub(crate) fn settle(home: &Path, book: &Book, ended: &BTreeSet<LoginKey>) -> Result<Vec<String>> {
    let mut stand = logins(book);
    let members = stand.clone();
    let devices = devices::list(home)?;
    let is_good = |device: &Device| {
        device.login().is_none_or(|login| {
            members.contains(&login)
                || !device.member
                    && !ended.contains(&login)
                    && !book.is_shut_out(&login)
                    && book.out_with(&login).is_subset(&device.despite)
        })
    };
    // Whoever left takes nobody along.
    let has_left = |login: &LoginKey| {
        !book.is_shut_out(login)
            && !book.out_with(login).is_empty()
            && book.removed_with(login).is_empty()
    };
    let let_in_by = devices.iter().flat_map(|device| device.let_in_by.iter());
    stand.extend(let_in_by.copied().filter(has_left));
    let guests = || {
        let good = devices.iter().filter(|device| is_good(device));
        good.filter_map(|device| Some((device.login()?, device)))
    };
    loop {
        let more: Vec<LoginKey> = guests()
            .filter(|(login, device)| {
                // Those of an earlier version do not say who let them in.
                let is_the_machines = device.here || device.let_in_by.is_empty();
                !stand.contains(login) && (is_the_machines || !device.let_in_by.is_disjoint(&stand))
            })
            .map(|(login, _)| login)
            .collect();
        if more.is_empty() {
            break;
        }
        stand.extend(more);
    }
    devices::end_unless(home, |device| {
        is_good(device) && device.login().is_none_or(|login| stand.contains(&login))
    })
}

/// Keeps the device with this login key out of this machine for good. Returns
/// who is out with that. The registry is held.
pub(crate) fn shut_out(home: &Path, login: LoginKey) -> Result<Vec<String>> {
    let (taken, mut names) = change_held(home, |book| Ok(book.shut_out(login)))?;
    names.extend(taken.lost.into_iter().map(|card| card.name));
    Ok(names)
}

/// A new code of this machine lets the device with this login key in, whatever
/// was before. Returns the ids by which it is out still. The registry is held.
pub(crate) fn let_back(home: &Path, login: LoginKey) -> Result<BTreeSet<Id>> {
    let mut book = read(home)?;
    if book.let_back(login) {
        save(home, &book)?;
    }
    Ok(book.out_with(&login))
}

/// `mphd distrust`: this machine trusts none of the user's devices any more, and
/// ends the pairing of each it knew. Whom it shut out stays out.
pub fn distrust(home: &Path) -> Result<Vec<String>> {
    let _held = devices::lock(home)?;
    let mut book = read(home)?;
    let names = book.members().map(|card| card.name).collect();
    let known = book.distrust();
    save(home, &book)?;
    settle(home, &book, &known)?;
    Ok(names)
}

/// Who among the user's devices let the one with this card in.
pub fn let_in_by(book: &Book, card: &Card) -> Option<String> {
    let (by, _) = book.let_in_by(&card.id)?;
    Some(book.card(&by)?.name)
}

impl Device {
    /// The key it logs in with, one of the user's devices or not.
    pub fn login(&self) -> Option<LoginKey> {
        self.keys.first()?.parse().ok()
    }

    /// Whoever has its login is at this machine, or came to it through SSH.
    pub(crate) fn is_keyless(&self) -> bool {
        self.keys.is_empty()
    }
}

/// What the hub answers a device about the book.
pub(crate) struct Standing {
    pub member: bool,
    /// It hears what is in the book.
    pub hears: bool,
    may_share: bool,
}

impl Standing {
    pub fn of(book: &Book, device: &Device, id: Option<Id>) -> Self {
        let member = match device.login() {
            Some(login) => book.with_login(&login).is_some(),
            None => id.is_some_and(|id| book.is_member(&id)),
        };
        let keyless = device.is_keyless();
        let is_first = device.by_mphd && book.members().next().is_none();
        Self {
            member,
            hears: device.control && (member || keyless),
            may_share: device.control && (member || keyless || is_first),
        }
    }
}

impl Hub {
    /// Reads the book anew, for whoever hears of it.
    pub(crate) fn refresh_circle(&self) -> Result<()> {
        let book = read(&self.config.home)?;
        self.circle.send_if_modified(|before| {
            let is_new = serde_json::to_vec(&**before).ok() != serde_json::to_vec(&book).ok();
            if is_new {
                *before = Arc::new(book);
            }
            is_new
        });
        Ok(())
    }

    /// What `device`, which is `id` among the user's, is told of the book.
    pub(crate) fn book_for(
        &self,
        book: &Book,
        device: &Device,
        id: Option<Id>,
        reply: Option<u64>,
    ) -> ServerMessage {
        let standing = Standing::of(book, device, id);
        let gone = id.filter(|_| !standing.member);
        ServerMessage::Book {
            id: reply,
            entries: match standing.hears {
                true => book.entries(),
                false => Vec::new(),
            },
            member: standing.member,
            may_share: standing.may_share,
            address: self.peer.address().borrow().clone(),
            gone: gone.and_then(|id| book.gone(&id).cloned()),
            out: device.is_keyless() && gone.is_some_and(|id| book.is_kept_out(&id)),
        }
    }

    /// Whether one of the user's devices is not on this machine, for which the
    /// port for others has to be open.
    pub(crate) fn has_members_elsewhere(&self, book: &Book) -> bool {
        let own = Some(Fingerprint(self.fingerprint));
        book.members().any(|card| card.hub != own)
    }

    fn changed(&self, taken: &Taken) -> Result<()> {
        for one in &taken.removed {
            let name = one
                .name
                .as_deref()
                .unwrap_or("a device that never came here");
            let by = one.by_name.as_deref().unwrap_or("one that is gone");
            eprintln!("mphd: {name} is none of the user's devices any more, by {by}");
        }
        if taken.changed {
            self.refresh_circle()?;
            self.refresh_devices()?;
        }
        Ok(())
    }

    /// Takes in what some device says of the user's: only what they signed
    /// changes anything.
    pub(crate) fn take_in(&self, entries: &[Entry]) -> Result<()> {
        if entries.len() > MAX_BATCH {
            bail!("this device says too much at once");
        }
        // Most say nothing new, which needs no disk.
        let mut book = Book::clone(&self.circle.borrow());
        if !book.take(entries, now()).changed {
            return Ok(());
        }
        let taken = change(&self.config.home, |book| Ok(book.take(entries, now())))?;
        self.changed(&taken)
    }

    /// Trusts `id`, which is `device`, and whom it vouches for. False when it is
    /// the app of this machine and out here: only its user may `start_over`.
    pub(crate) fn trust(
        &self,
        device: &Device,
        id: Id,
        entries: &[Entry],
        start_over: bool,
    ) -> Result<bool> {
        let home = &self.config.home;
        let mut is_out = false;
        let taken = change(home, |book| {
            // Its pairing may be over and its connection open still.
            let is_its = |one: &Device| one.token_sha256 == device.token_sha256;
            if !is_its(&self.own) && !devices::list(home)?.iter().any(is_its) {
                bail!("this device is not paired any more");
            }
            let is_first = device.by_mphd && book.members().next().is_none();
            if !device.is_keyless() && !is_first {
                bail!("only the app on this machine can have it trust other devices");
            }
            let own = entries.iter().filter(|entry| entry.by == id);
            if device.is_keyless()
                && let Some(card) = own.filter_map(Card::read).next()
            {
                if start_over {
                    book.readmit(id, card.login);
                } else if book.is_kept_out(&id) || book.is_shut_out(&card.login) {
                    is_out = true;
                    return Ok(Taken::default());
                }
            }
            book.adopt(id, entries, now())
                .map_err(|e| anyhow::anyhow!("{e}"))
        })?;
        if is_out {
            return Ok(false);
        }
        let book = read(&self.config.home)?;
        if let Some(card) = book.card(&id) {
            eprintln!("mphd: the devices of {} are trusted now", card.name);
        }
        self.changed(&taken)?;
        Ok(true)
    }

    pub(crate) fn distrust(&self, device: &Device) -> Result<()> {
        if !device.is_keyless() {
            bail!("only the app on this machine can say that");
        }
        distrust(&self.config.home)?;
        eprintln!("mphd: none of the user's devices is trusted any more");
        self.refresh_circle()?;
        self.refresh_devices()
    }

    /// Waits until the port for other machines is open, if it is to be.
    pub(crate) async fn reachable(&self) {
        let is_wanted = self.has_members_elsewhere(&self.circle.borrow());
        if is_wanted {
            let mut address = self.peer.address();
            let _ = timeout(OPENING, address.wait_for(Option::is_some)).await;
        }
    }

    /// Lets the device with the key `login` in, if it is one of the user's.
    /// Whoever else comes hears a sentence, and by what it is out.
    pub(crate) fn let_in(&self, login: [u8; 32], letter: &Letter) -> Result<(Enrolling, String)> {
        let login = LoginKey(login);
        self.take_in(&letter.entries)?;
        let home = &self.config.home;
        let refused = |book: &Book, message: &str| {
            let id = letter.id;
            let is_its = book.out_with(&login).contains(&id);
            let gone = book.gone(&id).filter(|_| is_its);
            Enrolling::Refused {
                message: message.to_owned(),
                out: gone.is_some(),
                gone: gone.cloned(),
            }
        };
        // Held until it is stored: nobody removes it in between.
        let held = devices::lock(home)?;
        let book = read(home)?;
        if book.is_shut_out(&login) {
            let message =
                "this device was removed at this machine; it takes a new code to come back";
            return Ok((refused(&book, message), "it was removed here".into()));
        }
        let Some(card) = book.with_login(&login) else {
            let message = "this machine knows of no such device among the user's";
            let why = "it is none of the user's devices as far as this machine heard";
            return Ok((refused(&book, message), why.into()));
        };
        let how = How {
            control: true,
            member: true,
            ..How::default()
        };
        let (device, secret) = devices::enroll_held(home, login.0, &letter.enroll, how)?;
        drop(held);
        let by = let_in_by(&book, &card).map_or_else(String::new, |by| format!(", by {by}"));
        eprintln!(
            "mphd: {} was let in as one of the user's devices{by}",
            device.name
        );
        self.refresh_devices()?;
        let name = device.name.clone();
        let enrolled = Enrolling::Enrolled {
            secret,
            name: device.name,
            machine: self.config.machine.clone(),
            control: true,
            protocol: mphant_protocol::PROTOCOL_VERSION,
        };
        Ok((enrolled, name))
    }

    /// Whether the id on the card a device comes with is out here.
    pub(crate) fn is_out(&self, card: &Entry) -> bool {
        Card::read(card).is_some_and(|card| self.circle.borrow().is_out(&card.id))
    }
}
