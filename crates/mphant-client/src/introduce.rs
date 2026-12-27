//! All of the user's machines at once: a device that was paired with one gets
//! invitations to the others, by way of the hub it knows, and enrolls with
//! each.
//!
//! That hub is not trusted with them. The app that shows a code puts a key
//! into it which the hub never sees ([`Invitation::share`]), and seals the
//! invitations with it. So a hub can neither use them itself, nor hand out
//! any of its own: a device takes only what opens with the key it scanned,
//! from the hub it scanned it for, for ten minutes ([`KEPT`]). Whoever came
//! without that key gets the one machine and no other.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::{constant_time, hmac, rand};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::future::join_all;
use mphant_protocol::ask::shown_name;
use mphant_protocol::circle::{Entry, Id, Joiner, Joining, LoginKey};
use mphant_protocol::login::Invitation;
use mphant_protocol::{DeviceKind, Introduced, hex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::timeout;

use crate::circle::Card;
use crate::replies::{Invited, Reply};
use crate::{Client, Device, Enrolled, Error, LinkFrom, Result};

/// How long [`introduce`] waits for the device to enroll. One that is not in
/// front of its user then can still do so as long as the invitations last.
const ENROLLING: Duration = Duration::from_secs(30);

/// How long after it enrolled a device takes introductions, and how long an
/// app can make them: as long as the invitations in them last, which are made
/// after that.
pub const KEPT: Duration = Duration::from_secs(600);

/// The most machines taken from one list, as many as a hub passes on.
const MOST: usize = 32;

/// What the key is for, before the fingerprint of the hub it goes through: a
/// list of links, or the book of the user's devices with one.
const PURPOSE: &[u8] = b"mphant introduction 1";
const BOOK: &[u8] = b"mphant introduction 2";
/// The same for what a device that came with the code proves with it.
const JOINING: &[u8] = b"mphant member 1\0";

type Share = [u8; 32];

fn key(share: &Share) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, share).expect("as long as a key"))
}

fn about(purpose: &[u8], hub: &[u8; 32]) -> Aad<Vec<u8>> {
    Aad::from([purpose, hub].concat())
}

/// The user's devices and machines, for one that came with a code and is to be
/// one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// The device whose app showed the code.
    pub id: Id,
    pub entries: Vec<Entry>,
    /// Ways to machines whose hubs know nothing of the book.
    #[serde(default)]
    pub machines: Vec<Introduced>,
}

/// What proves that `said` is by a device that read the code with this key, and
/// came to `hub` with `login`.
fn proof(share: &Share, hub: &[u8; 32], login: &LoginKey, said: &str) -> hmac::Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, share);
    let text = [JOINING, hub, &login.0, said.as_bytes()].concat();
    hmac::sign(&key, &text)
}

/// What a device says with its [`mphant_protocol::login::Enroll`], for the app
/// that showed the code.
#[doc(hidden)]
pub fn joining(share: &Share, hub: &[u8; 32], login: &LoginKey, joiner: &Joiner) -> Joining {
    let said = serde_json::to_string(joiner).expect("it is JSON");
    let proof = hex::encode(proof(share, hub, login, &said).as_ref());
    Joining { said, proof }
}

/// Public for tests, which play hubs that seal with keys of their own.
#[doc(hidden)]
pub fn seal(share: &Share, hub: &[u8; 32], links: &[Introduced]) -> String {
    seal_for(PURPOSE, share, hub, links)
}

/// The same for a whole book.
#[doc(hidden)]
pub fn seal_book(share: &Share, hub: &[u8; 32], handed: &Handed) -> String {
    seal_for(BOOK, share, hub, handed)
}

fn seal_for<T: Serialize + ?Sized>(
    purpose: &[u8],
    share: &Share,
    hub: &[u8; 32],
    what: &T,
) -> String {
    let mut nonce = [0; NONCE_LEN];
    rand::fill(&mut nonce).expect("the system has random numbers");
    let mut text = serde_json::to_vec(what).expect("it is JSON");
    key(share)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            about(purpose, hub),
            &mut text,
        )
        .expect("far below the most there may be");
    STANDARD.encode([&nonce[..], &text].concat())
}

fn open<T: DeserializeOwned>(
    purpose: &[u8],
    share: &Share,
    hub: &[u8; 32],
    sealed: &str,
) -> Option<T> {
    let mut sealed = STANDARD.decode(sealed).ok()?;
    let (nonce, text) = sealed.split_at_mut_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let text = key(share)
        .open_in_place(nonce, about(purpose, hub), text)
        .ok()?;
    serde_json::from_slice(text).ok()
}

/// Something for what it belongs to, each for [`KEPT`].
struct Kept<K, V>(Mutex<HashMap<K, (V, Instant)>>);

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + std::hash::Hash, V> Kept<K, V> {
    fn put(&self, of: K, what: Option<V>) {
        self.with(|kept| {
            match what {
                Some(what) => kept.insert(of, (what, Instant::now())),
                // What came before belongs to another code.
                None => kept.remove(&of),
            };
        });
    }

    fn with<T>(&self, look: impl FnOnce(&mut HashMap<K, (V, Instant)>) -> T) -> T {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|_, (_, since)| since.elapsed() < KEPT);
        look(&mut kept)
    }
}

/// The keys this device came with, by the hub it scanned them for, and whether
/// its user is asked before it joins the other's devices.
#[derive(Default)]
pub(crate) struct Shares(Kept<[u8; 32], (Share, bool)>);

impl Shares {
    /// The device enrolled with `invitation`.
    pub(crate) fn keep(&self, invitation: &Invitation, ask: bool) {
        let share = invitation.share.map(|share| (share, ask));
        self.0.put(invitation.fingerprint, share);
    }

    /// The machines the user's app introduces this device to through `hub`;
    /// none when it was not that app, or it is too late.
    pub(crate) fn open(&self, hub: &[u8; 32], sealed: &str) -> Option<Vec<Introduced>> {
        let share = self.0.with(|kept| Some(kept.get(hub)?.0.0))?;
        open(PURPOSE, &share, hub, sealed)
    }

    /// The user's devices, which their app hands this one, and whether to ask
    /// first. Once: a hub hands it out again and again, and it may be out of
    /// date then.
    pub(crate) fn take_book(&self, hub: &[u8; 32], sealed: &str) -> Option<(Handed, bool)> {
        self.0.with(|kept| {
            let (share, ask) = kept.get(hub)?.0;
            let handed = open(BOOK, &share, hub, sealed)?;
            kept.remove(hub);
            Some((handed, ask))
        })
    }
}

/// An invitation another machine wrote, and no code the user scanned: without
/// a key, with which that machine could add others to this device.
pub(crate) fn from_a_machine(link: &str) -> Option<Invitation> {
    let mut invitation: Invitation = link.parse().ok()?;
    invitation.share = None;
    Some(invitation)
}

/// A code this app shows, as it knows it by itself: the hub's word on it does
/// not count.
struct Code {
    share: Option<Share>,
    control: bool,
    /// The one device that proved that it read it.
    joiner: Option<(Card, Entry)>,
}

/// The codes this app shows, by their tickets at one hub.
#[derive(Default)]
pub(crate) struct Shown(Kept<u64, Code>);

/// Prints nothing of the keys.
impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Shown")
    }
}

impl Shown {
    fn share(&self, ticket: u64) -> Option<Share> {
        self.0.with(|codes| codes.get(&ticket)?.0.share)
    }

    /// Notes the device that came to `hub` with the code `ticket`, if it read
    /// the code and may do more than watch: what it says of itself, and the hub
    /// changed nothing of. One device for one code.
    pub(crate) fn came(&self, ticket: u64, hub: &[u8; 32], joining: &Joining) {
        self.0.with(|codes| {
            let Some((code, _)) = codes.get_mut(&ticket) else {
                return;
            };
            let Some(share) = code.share.filter(|_| code.control && code.joiner.is_none()) else {
                return;
            };
            let Ok(joiner) = serde_json::from_str::<Joiner>(&joining.said) else {
                return;
            };
            let Some(mut card) = Card::read(&joiner.card) else {
                return;
            };
            let told = hex::decode(&joining.proof).unwrap_or_default();
            let proof = proof(&share, hub, &card.login, &joining.said);
            if constant_time::verify_slices_are_equal(proof.as_ref(), &told).is_err() {
                return;
            }
            card.name = shown_name(&joiner.name).unwrap_or(card.name);
            card.kind = joiner.kind;
            code.joiner = Some((card, joiner.card));
        });
    }

    /// The device that came with the code `ticket` and proved it, and its card.
    pub(crate) fn joiner(&self, ticket: u64) -> Option<(Card, Entry)> {
        self.0.with(|codes| codes.get(&ticket)?.0.joiner.clone())
    }

    /// `handed`, for the device that came with the code `ticket`.
    pub(crate) fn seal(&self, ticket: u64, hub: &[u8; 32], handed: &Handed) -> Option<String> {
        Some(seal_book(&self.share(ticket)?, hub, handed))
    }
}

impl Client {
    /// Has the hub let one more device in, for ten minutes: a link to show as
    /// a code. With it the device can be introduced to other machines
    /// ([`introduce`]).
    pub async fn invite(&self, control: bool) -> Reply<Invited> {
        let mut share = [0; 32];
        rand::fill(&mut share).expect("the system has random numbers");
        self.invite_with(control, Some(share)).await
    }

    /// The same for a device that gets this machine and no other through it.
    pub(crate) async fn invite_plain(&self, control: bool) -> Reply<Invited> {
        self.invite_with(control, None).await
    }

    async fn invite_with(&self, control: bool, share: Option<Share>) -> Reply<Invited> {
        let mut invited = match self.invitation(control).await? {
            Ok(invited) => invited,
            Err(refused) => return Ok(Err(refused)),
        };
        let leads_here = |link: &Invitation| link.fingerprint == self.hub();
        let Some(mut link) = invited.link.parse().ok().filter(leads_here) else {
            return Err(Error::Protocol("an invitation to another hub".into()));
        };
        // Never one the hub chose.
        link.share = share;
        invited.link = link.to_string();
        let code = Code {
            share,
            control,
            joiner: None,
        };
        self.shown().0.put(invited.ticket, Some(code));
        Ok(Ok(invited))
    }
}

/// Has each of `others`, machines by what they are called, invite the device
/// that was paired with the hub of `to` by the code `ticket` of this app
/// ([`Client::invite`]), and tells it. Only after the user, who sees what
/// came, said so: whoever read the code gets those machines. Comes back once
/// it enrolled with them, or did not in time: which of them it has, in their
/// order.
pub async fn introduce(
    to: &Client,
    ticket: u64,
    control: bool,
    others: &[(String, &Client)],
) -> Reply<Vec<bool>> {
    let Some(share) = to.shown().share(ticket) else {
        return Ok(Err("this code is not one of this app's any more".into()));
    };
    let invited = join_all(others.iter().map(|(_, other)| async move {
        // From before the invitation, so that its use is not missed.
        let used = other.tickets_used();
        let invited = other.invite_plain(control).await.ok()?.ok()?;
        Some((used, invited))
    }))
    .await;
    let links: Vec<Introduced> = others
        .iter()
        .zip(&invited)
        .filter_map(|((machine, _), invited)| {
            Some(Introduced {
                machine: machine.clone(),
                link: invited.as_ref()?.1.link.clone(),
            })
        })
        .collect();
    if links.is_empty() {
        return Ok(Ok(vec![false; others.len()]));
    }
    let sealed = seal(&share, &to.hub(), &links);
    let told = to.hand_over(ticket, sealed).await;
    if !matches!(told, Ok(Ok(()))) {
        join_all(others.iter().zip(&invited).map(|((_, other), invited)| {
            let ticket = invited.as_ref().map(|(_, invited)| invited.ticket);
            async move {
                if let Some(ticket) = ticket {
                    let _ = other.close_invite(ticket).await;
                }
            }
        }))
        .await;
        return told.map(|refused| refused.map(|()| Vec::new()));
    }
    let enrolled = invited.into_iter().map(|invited| async move {
        let Some((mut used, invited)) = invited else {
            return false;
        };
        let enrolled = async {
            loop {
                match used.recv().await {
                    Ok(ticket) if ticket == invited.ticket => return true,
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return false,
                }
            }
        };
        timeout(ENROLLING, enrolled).await.unwrap_or(false)
    });
    Ok(Ok(join_all(enrolled).await))
}

/// What came of one of the machines [`enroll_with_all`] was given.
#[derive(Debug)]
pub struct Came {
    /// What the machine is called.
    pub machine: String,
    pub enrolled: Result<Enrolled>,
}

/// The invitations this process took: a hub hands them out again on every
/// connection for a while.
static TAKEN: Mutex<BTreeSet<[u8; 16]>> = Mutex::new(BTreeSet::new());

/// Enrolls `device` with the machines it was introduced to
/// ([`crate::Observer::introduced`], [`crate::Observer::let_back`]): links
/// other machines wrote, never one the user scanned. At most 32 of
/// them; the app names those that came to its user. Those under way or done already are left
/// out, and so is a failure with a machine of `known`, the fingerprints of the
/// hubs the device has a login for: there it was used before the app last
/// started.
pub async fn enroll_with_all(
    device: &Arc<Device>,
    machines: Vec<Introduced>,
    known: &[[u8; 32]],
    name: &str,
    kind: DeviceKind,
) -> Vec<Came> {
    let few = machines.into_iter().take(MOST);
    let came = join_all(few.map(|one| async move {
        let machine = one.machine;
        let invitation: Invitation = match one.link.parse() {
            Ok(invitation) => invitation,
            Err(e) => {
                let enrolled = Err(Error::Protocol(format!("{e}")));
                return Some(Came { machine, enrolled });
            }
        };
        let taken = || TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
        if !taken().insert(invitation.ticket) {
            return None;
        }
        let enrolled = device
            .enroll(&invitation, LinkFrom::Machine, name, kind)
            .await;
        if let Err(Error::Unreachable(_)) = enrolled {
            // Perhaps the next time.
            taken().remove(&invitation.ticket);
        }
        if enrolled.is_err() && known.contains(&invitation.fingerprint) {
            return None;
        }
        Some(Came { machine, enrolled })
    }))
    .await;
    came.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB: [u8; 32] = [7; 32];

    fn code(share: Option<Share>) -> Invitation {
        Invitation {
            fingerprint: HUB,
            ticket: [2; 16],
            address: Default::default(),
            share,
        }
    }

    fn studio() -> Vec<Introduced> {
        vec![Introduced {
            machine: "studio".into(),
            link: "mphant://pair/x".into(),
        }]
    }

    /// A device that came with a code of the user's app.
    fn phone(share: Option<Share>) -> Shares {
        let shares = Shares::default();
        shares.keep(&code(share), false);
        shares
    }

    #[test]
    fn what_the_users_app_sealed_opens_on_the_phone_that_scanned_its_code() {
        let sealed = seal(&[5; 32], &HUB, &studio());
        assert_eq!(phone(Some([5; 32])).open(&HUB, &sealed), Some(studio()));
    }

    #[test]
    fn a_hub_cannot_make_up_introductions() {
        let phone = phone(Some([5; 32]));
        let made_up = STANDARD.encode(serde_json::to_vec(&studio()).unwrap());
        assert_eq!(phone.open(&HUB, &made_up), None);
        assert_eq!(phone.open(&HUB, &seal(&[6; 32], &HUB, &studio())), None);
        assert_eq!(phone.open(&HUB, ""), None);
        // Nor can another one use what was meant for this one.
        let sealed = seal(&[5; 32], &HUB, &studio());
        assert_eq!(phone.open(&[8; 32], &sealed), None);
        let elsewhere = Shares::default();
        let link = Invitation {
            fingerprint: [8; 32],
            ..code(Some([5; 32]))
        };
        elsewhere.keep(&link, false);
        assert_eq!(elsewhere.open(&[8; 32], &sealed), None);
    }

    #[test]
    fn a_hub_can_neither_read_nor_swap_the_links() {
        let sealed = seal(&[5; 32], &HUB, &studio());
        let bytes = STANDARD.decode(&sealed).unwrap();
        assert!(
            !bytes
                .windows(6)
                .any(|part| part == b"studio" || part == b"mphant")
        );
        let phone = phone(Some([5; 32]));
        for at in 0..bytes.len() {
            let mut swapped = bytes.clone();
            swapped[at] ^= 1;
            assert_eq!(phone.open(&HUB, &STANDARD.encode(swapped)), None, "{at}");
        }
    }

    #[test]
    fn a_device_that_came_without_the_key_gets_one_machine() {
        let sealed = seal(&[5; 32], &HUB, &studio());
        assert_eq!(phone(None).open(&HUB, &sealed), None);
        // One that comes anew with such a code has no use for the key of the
        // one before.
        let phone = phone(Some([5; 32]));
        phone.keep(&code(None), false);
        assert_eq!(phone.open(&HUB, &sealed), None);
    }

    #[tokio::test]
    async fn one_list_brings_no_flood_of_machines() {
        let phone = Device::new(crate::DeviceKey::generate());
        let many = vec![studio().remove(0); 40];
        let came = enroll_with_all(&phone, many, &[], "phone", DeviceKind::Phone).await;
        assert_eq!(came.len(), 32);
    }

    #[test]
    fn after_ten_minutes_nothing_opens_any_more() {
        let phone = phone(Some([5; 32]));
        phone.0.0.lock().unwrap().get_mut(&HUB).unwrap().1 -= KEPT;
        let sealed = seal(&[5; 32], &HUB, &studio());
        assert_eq!(phone.open(&HUB, &sealed), None);
    }
}
