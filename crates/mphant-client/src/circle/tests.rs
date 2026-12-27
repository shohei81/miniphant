use super::*;

const NOW: u64 = 1_800_000_000_000;
/// One that every device has been at.
const MACHINE: Fingerprint = Fingerprint([9; 32]);

/// A device as the tests play it: its keys, and its book once it has one.
struct Dev {
    me: Signer,
    login: Signer,
    name: String,
    book: Book,
}

impl Dev {
    fn new(name: &str) -> Self {
        Self::with(name, Signer::generate(), Signer::generate())
    }

    fn with(name: &str, me: Signer, login: Signer) -> Self {
        let mut dev = Self {
            me,
            login,
            name: name.to_owned(),
            book: Book::default(),
        };
        dev.book = Book::of(&dev.me, dev.card(), NOW);
        dev
    }

    fn id(&self) -> Id {
        self.me.id()
    }

    fn card(&self) -> What {
        card(&self.me, &self.login, &self.name)
    }

    /// What others say who vouch for it.
    fn is_member(&self) -> What {
        let (id, login) = (self.id(), self.login());
        What::Member { id, login }
    }

    /// Its word on itself, as it sends it with a code.
    fn said_card(&self) -> Entry {
        self.me.say(NOW, self.card())
    }

    fn login(&self) -> LoginKey {
        LoginKey(self.login.id().0)
    }

    /// Lets `new` in with a code: both books are in step then.
    fn invites(&mut self, new: &mut Dev) {
        assert!(self.book.let_in(&self.me, &new.said_card(), NOW));
        new.joins(self);
        self.book.take(&new.book.entries(), NOW);
    }

    fn joins(&mut self, from: &Dev) {
        let entries = from.book.entries();
        self.book.join(&self.me, from.id(), &entries, NOW).unwrap();
    }

    fn removes(&mut self, other: Id, keep: &[Id]) -> Taken {
        let machines = BTreeSet::from([MACHINE]);
        self.book.remove(&self.me, other, keep, &machines, NOW)
    }

    fn vouches(&self, other: &Dev) -> Entry {
        let (id, login) = (other.id(), other.login());
        self.me.say(NOW, What::Member { id, login })
    }

    fn says_gone(&self, other: &Dev) -> Entry {
        let (id, login) = (other.id(), Some(other.login()));
        self.me.say(NOW, What::Gone { id, login })
    }
}

fn card(me: &Signer, login: &Signer, name: &str) -> What {
    What::Card {
        login: LoginKey(login.id().0),
        login_sig: STANDARD.encode(login.pair.sign(&of_login(&me.id()))),
        name: name.to_owned(),
        kind: DeviceKind::Phone,
        hub: None,
    }
}

/// Both know what the other knows.
fn sync(one: &mut Book, other: &mut Book) {
    other.take(&one.entries(), NOW);
    one.take(&other.entries(), NOW);
}

/// A hub that trusts the devices of `founder`.
fn hub(founder: &Dev) -> Book {
    let mut hub = Book::default();
    hub.adopt(founder.id(), &founder.book.entries(), NOW)
        .unwrap();
    hub
}

fn names(book: &Book) -> Vec<String> {
    let mut names: Vec<String> = book.members().map(|card| card.name).collect();
    names.sort();
    names
}

/// The Mac let the phone in, and the phone the thief; the hub knows all three.
fn stolen() -> (Dev, Dev, Dev, Book) {
    let (mut mac, mut phone, mut thief) = (Dev::new("mac"), Dev::new("phone"), Dev::new("thief"));
    mac.invites(&mut phone);
    phone.invites(&mut thief);
    sync(&mut mac.book, &mut phone.book);
    let hub = hub(&mac);
    (mac, phone, thief, hub)
}

fn after_restart(book: &Book) -> Book {
    serde_json::from_str(&serde_json::to_string(book).unwrap()).unwrap()
}

#[test]
fn a_removal_stands_whatever_the_thief_dated_ahead() {
    let (mut mac, _, thief, mut hub) = stolen();
    let ahead = NOW + DAY;
    let own = thief.me.say(ahead, thief.card());
    let (id, login) = (thief.id(), thief.login());
    let itself = thief.me.say(ahead, What::Member { id, login });
    hub.take(&[own.clone(), itself.clone()], NOW);
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    for book in [&mut hub, &mut mac.book] {
        assert_eq!(names(book), ["mac", "phone"]);
        *book = after_restart(book);
        book.take(&[own.clone(), itself.clone(), thief.said_card()], NOW + DAY);
        book.take(&thief.book.entries(), NOW + DAY);
        assert_eq!(names(book), ["mac", "phone"]);
    }
    // Nor is an entry of another member about it, which was on its way.
    let late = mac.vouches(&thief);
    hub.take(&[late, thief.said_card()], NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
}

#[test]
fn two_that_a_thief_let_in_do_not_hold_each_other() {
    let (mut mac, _, mut thief, mut hub) = stolen();
    let (mut one, mut two) = (Dev::new("one"), Dev::new("two"));
    thief.invites(&mut one);
    one.invites(&mut two);
    let mut band = one.book.entries();
    band.push(two.vouches(&one));
    band.push(two.vouches(&thief));
    // One hub hears of them before the removal, and the user's Mac does not.
    hub.take(&band, NOW);
    assert_eq!(names(&hub), ["mac", "one", "phone", "thief", "two"]);
    mac.removes(thief.id(), &[]);
    let taken = hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
    assert_eq!(taken.lost.len(), 3);
    // The one who did hear of them sees whom it would keep.
    let (mut mac, _, thief, _) = stolen();
    let mut band = vec![one.said_card(), two.said_card(), thief.vouches(&one)];
    band.extend([one.vouches(&two), two.vouches(&one)]);
    mac.book.take(&band, NOW);
    let mut goes = mac.book.goes_with(&mac.me, thief.id());
    goes.sort();
    let mut both = [one.id(), two.id()];
    both.sort();
    assert_eq!(goes, both);
    mac.removes(thief.id(), &[two.id()]);
    assert_eq!(names(&mac.book), ["mac", "phone", "two"]);
}

#[test]
fn a_thiefs_second_device_does_not_take_its_place() {
    let (mut mac, phone, mut thief, mut hub) = stolen();
    let mut second = Dev::new("second");
    thief.invites(&mut second);
    second.removes(thief.id(), &[mac.id(), phone.id()]);
    hub.take(&second.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone", "second"]);
    mac.removes(thief.id(), &[]);
    // In whichever order the two removals come.
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
    let mut other = self::hub(&mac);
    other.take(&second.book.entries(), NOW);
    assert_eq!(names(&other), ["mac", "phone"]);
}

#[test]
fn who_is_gone_has_no_say_in_who_goes() {
    let (mut mac, _, thief, mut hub) = stolen();
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    let early = thief.me.say(
        NOW - DAY,
        What::Gone {
            id: mac.id(),
            login: None,
        },
    );
    let late = [early, thief.says_gone(&mac)];
    for book in [&mut hub, &mut mac.book] {
        assert!(!book.take(&late, NOW).changed);
        assert_eq!(names(book), ["mac", "phone"]);
    }
}

#[test]
fn two_that_remove_each_other_at_once_are_both_out() {
    let (mac, phone, thief, hub) = stolen();
    let mut second = Dev::new("second");
    let band = [
        second.said_card(),
        thief.vouches(&second),
        mac.says_gone(&thief),
        thief.says_gone(&mac),
        second.says_gone(&mac),
    ];
    for turn in 0..band.len() {
        let mut both = band.to_vec();
        both.rotate_left(turn);
        let mut at_hub = hub.clone();
        at_hub.take(&both, NOW);
        // Whom the Mac let in goes with it: the hub knew them by nobody else.
        assert_eq!(names(&at_hub), [""; 0]);
        let mut at_phone = after_restart(&phone.book);
        at_phone.take(&both, NOW);
        assert_eq!(names(&at_phone), ["phone"]);
    }
    // Else the first that is heard counts.
    let mut first = hub.clone();
    first.take(&[mac.says_gone(&thief)], NOW);
    first.take(&[thief.says_gone(&mac)], NOW);
    assert_eq!(names(&first), ["mac", "phone"]);
    // The machine's own word puts it right, with a new id for the Mac.
    let mut hub = hub;
    hub.take(&band, NOW);
    hub.distrust();
    second = Dev::new("mac again");
    hub.adopt(second.id(), &second.book.entries(), NOW).unwrap();
    assert_eq!(names(&hub), ["mac again"]);
    assert!(hub.adopt(mac.id(), &mac.book.entries(), NOW).is_err());
}

#[test]
fn leaving_takes_nobody_along() {
    let (mut mac, mut phone) = (Dev::new("mac"), Dev::new("phone"));
    mac.invites(&mut phone);
    let mut tablet = Dev::new("tablet");
    phone.invites(&mut tablet);
    let hub_id = Fingerprint([7; 32]);
    let what = What::Machine {
        hub: hub_id,
        name: "studio".into(),
        address: None,
    };
    assert!(phone.book.say(&phone.me, what, NOW));
    let mut hub = hub(&mac);
    let mut of_phone = self::hub(&phone);
    for hub in [&mut hub, &mut of_phone] {
        hub.take(&phone.book.entries(), NOW);
        phone.book.leave(&phone.me, NOW);
        hub.take(&phone.book.entries(), NOW);
        assert_eq!(names(hub), ["mac", "tablet"]);
        assert!(hub.machine(&hub_id).is_some());
    }
    // One that left cannot go on letting others in, unseen.
    let new = Dev::new("new");
    hub.take(&[phone.vouches(&new), new.said_card()], NOW);
    assert_eq!(names(&hub), ["mac", "tablet"]);
    // And it can still be removed with whom it brought.
    mac.book.take(&hub.entries(), NOW);
    assert_eq!(mac.book.goes_with(&mac.me, phone.id()), [tablet.id()]);
    mac.removes(phone.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac"]);
}

#[test]
fn a_hub_that_was_off_for_long_sees_why_the_last_one_may_say_so() {
    let mut founder = Dev::new("founder");
    let hub = hub(&founder);
    let [mut second, mut third, mut fourth] = ["second", "third", "fourth"].map(Dev::new);
    founder.invites(&mut second);
    second.invites(&mut third);
    third.book.take(&second.book.entries(), NOW);
    second.removes(founder.id(), &[]);
    third.book.take(&second.book.entries(), NOW);
    third.removes(second.id(), &[]);
    third.invites(&mut fourth);
    let mut late = after_restart(&hub);
    late.take(&fourth.book.entries(), NOW);
    assert_eq!(names(&late), ["fourth", "third"]);
}

#[test]
fn a_removal_that_comes_before_the_rest_loses_nobody() {
    let (mut mac, mut phone, mut pad) = (Dev::new("mac"), Dev::new("phone"), Dev::new("pad"));
    mac.invites(&mut phone);
    phone.invites(&mut pad);
    let mut hub = hub(&mac);
    let mut before = pad.book.entries();
    let vouches = Slot::Member(phone.id());
    before.retain(|entry| entry.by != pad.id() || Kept::read(entry).unwrap().slot() != vouches);
    hub.take(&before, NOW);
    pad.removes(mac.id(), &[phone.id()]);
    // Without that it keeps the phone, by whose word it is here.
    hub.take(&[pad.says_gone(&mac)], NOW);
    assert_eq!(names(&hub), ["pad"]);
    hub = after_restart(&hub);
    hub.take(&pad.book.entries(), NOW);
    assert_eq!(names(&hub), ["pad", "phone"]);
}

#[test]
fn a_thief_cannot_keep_a_login_key_by_changing_its_card() {
    let (mut mac, _, thief, mut hub) = stolen();
    let other = Signer::generate();
    let changed = thief.me.say(NOW + 1, card(&thief.me, &other, "thief"));
    let taken = hub.take(&[changed], NOW);
    // It is nobody then, and the key it had is told of.
    assert_eq!(names(&hub), ["mac", "phone"]);
    assert!(hub.with_login(&LoginKey(other.id().0)).is_none());
    assert_eq!(taken.lost.len(), 1);
    let taken = mac.removes(thief.id(), &[]);
    assert!(taken.removed[0].logins.contains(&thief.login()));
    let taken = hub.take(&mac.book.entries(), NOW);
    assert!(taken.removed[0].logins.contains(&thief.login()));

    // Nor put another's key on its card.
    let (mac, _, thief, _) = stolen();
    let mut card = thief.card();
    if let What::Card { login, .. } = &mut card {
        *login = mac.login();
    }
    assert_eq!(Card::read(&thief.me.say(NOW, card)), None);
}

#[test]
fn a_device_that_came_twice_goes_with_both_ids() {
    let (mut mac, mut phone, _, mut hub) = stolen();
    let again = Dev::with(
        "phone",
        Signer::generate(),
        Signer::from_seed(phone.login.seed()),
    );
    phone.book.renew(&phone.me, &again.me, again.card(), NOW);
    hub.take(&phone.book.entries(), NOW);
    mac.book.take(&hub.entries(), NOW);
    assert_eq!(names(&mac.book), ["mac", "phone", "thief"]);
    assert!(!hub.is_member(&phone.id()) && hub.is_member(&again.id()));

    // Without a word of the old one, that is a member still.
    let (mut mac, phone, _, mut hub) = stolen();
    let again = Dev::with(
        "phone",
        Signer::generate(),
        Signer::from_seed(phone.login.seed()),
    );
    let mut other = hub.clone();
    let word = mac.vouches(&again);
    mac.book.take(&[word, again.said_card()], NOW);
    hub.take(&mac.book.entries(), NOW);
    mac.removes(again.id(), &[]);
    for hub in [&mut hub, &mut other] {
        hub.take(&mac.book.entries(), NOW);
        assert_eq!(names(hub), ["mac"]);
    }
}

#[test]
fn whom_the_machine_shut_out_nobody_brings_back() {
    let (mut mac, mut phone, thief, mut hub) = stolen();
    let taken = hub.shut_out(phone.login());
    // The thief had come by the phone alone.
    assert_eq!(names(&hub), ["mac"]);
    assert_eq!(taken.lost.len(), 2);
    hub = after_restart(&hub);
    hub.take(&phone.book.entries(), NOW);
    hub.take(&[mac.vouches(&phone), phone.said_card()], NOW);
    // Signed anew as somebody else goes, or by the machine's own app.
    mac.removes(thief.id(), &[phone.id()]);
    hub.take(&mac.book.entries(), NOW);
    hub.adopt(mac.id(), &mac.book.entries(), NOW).unwrap();
    // With another id, that another vouches for.
    let again = Dev::with(
        "phone",
        Signer::generate(),
        Signer::from_seed(phone.login.seed()),
    );
    phone.book.renew(&phone.me, &again.me, again.card(), NOW);
    hub.take(&[mac.vouches(&again), again.said_card()], NOW);
    hub.take(&phone.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac"]);
    // A new code at that machine is its own word again: for a new id.
    assert!(hub.let_back(phone.login()));
    assert_eq!(names(&hub), ["mac", "phone"]);
    assert!(!hub.is_member(&phone.id()));
}

#[test]
fn a_full_book_forgets_no_removal_and_has_room_after_it() {
    let (mut mac, _, mut thief, mut hub) = stolen();
    let mut band = Vec::new();
    for n in 0..34_u8 {
        let puppet = Dev::new("puppet");
        band.extend([thief.vouches(&puppet), puppet.said_card()]);
        for hub in 0..16_u8 {
            let mut id = [n; 32];
            id[0] = hub;
            let hub = Fingerprint(id);
            let name = "x".repeat(60);
            let address = None;
            band.push(puppet.me.say(NOW, What::Machine { hub, name, address }));
            let nobody = Id(id);
            band.push(puppet.me.say(
                NOW,
                What::Gone {
                    id: nobody,
                    login: None,
                },
            ));
        }
    }
    for part in band.chunks(300) {
        hub.take(part, NOW);
        mac.book.take(&hub.entries(), NOW);
    }
    assert_eq!(hub.members().count(), MAX_MEMBERS);
    assert_eq!(hub.machines().len(), MAX_MACHINES);
    assert!(hub.entries().len() < MAX_BATCH);
    let letter = serde_json::to_vec(&hub.vouching()).unwrap();
    assert!(letter.len() < MAX_LETTER - BESIDE, "{}", letter.len());
    let mut late = self::hub(&mac);
    late.take(&hub.vouching(), NOW);
    assert_eq!(late.members().count(), MAX_MEMBERS);

    let new = Dev::new("new");
    assert!(
        !mac.book.let_in(&mac.me, &new.said_card(), NOW),
        "it is full"
    );
    mac.removes(thief.id(), &[]);
    let studio = Fingerprint([200; 32]);
    let what = What::Machine {
        hub: studio,
        name: "studio".into(),
        address: None,
    };
    assert!(mac.book.let_in(&mac.me, &new.said_card(), NOW));
    assert!(mac.book.say(&mac.me, what, NOW));
    hub.take(&mac.book.entries(), NOW);
    for book in [&mac.book, &hub] {
        let mut book = after_restart(book);
        thief.book.take(&band[..300], NOW);
        book.take(&thief.book.entries(), NOW);
        book.take(&band[..300], NOW);
        assert_eq!(names(&book), ["mac", "new", "phone"]);
        assert!(book.machine(&studio).is_some());
        assert!(book.entries().len() < 150, "{}", book.entries().len());
    }
}

/// Ten times as many as fit, and each time removed again.
#[test]
fn a_thief_cannot_make_the_book_too_big_to_tell_of_its_removal() {
    let (mut mac, phone, mut thief, mut hub) = stolen();
    let mut nobody = 0_u32;
    for _ in 0..10 {
        let mut puppet = Dev::new("puppet");
        thief.invites(&mut puppet);
        let mut said = puppet.book.entries();
        for _ in 0..120 {
            nobody += 1;
            let mut id = [7; 32];
            id[..4].copy_from_slice(&nobody.to_be_bytes());
            let (id, login) = (Id(id), LoginKey([7; 32]));
            said.push(puppet.me.say(NOW, What::Member { id, login }));
            let login = Some(login);
            said.push(thief.me.say(NOW, What::Gone { id, login }));
        }
        hub.take(&said, NOW);
        said = vec![thief.says_gone(&puppet)];
        hub.take(&said, NOW);
        thief.book.take(&said, NOW);
        mac.book.take(&hub.entries(), NOW);
        for book in [&hub, &mac.book] {
            assert!(
                book.entries().len() < MAX_BATCH / 4,
                "{}",
                book.entries().len()
            );
        }
    }
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
    let mut other = phone.book;
    other.take(&hub.entries(), NOW);
    assert_eq!(names(&other), ["mac", "phone"]);
    // What nobody ever saw went with whoever spoke of it.
    assert!(
        mac.book.entries().len() < 60,
        "{}",
        mac.book.entries().len()
    );
}

/// Its puppets let in more, and it removes them all, over and over.
#[test]
fn what_a_thief_removed_itself_has_an_end() {
    let (mut mac, phone, mut thief, mut hub) = stolen();
    for _ in 0..12 {
        // Some that it could not remove any more have taken the places.
        if hub.members().count() > MAX_MEMBERS - 2 {
            break;
        }
        let mut puppet = Dev::new("puppet");
        thief.invites(&mut puppet);
        let mut said = puppet.book.entries();
        let mut gone = vec![thief.says_gone(&puppet)];
        for _ in 0..25 {
            let one = Dev::new("one");
            said.extend([puppet.vouches(&one), one.said_card(), one.vouches(&mac)]);
            gone.push(thief.says_gone(&one));
        }
        hub.take(&said, NOW);
        hub.take(&gone, NOW);
        thief.book = hub.clone();
        thief.book.founders = BTreeSet::from([thief.id()]);
        thief.book.count();
        mac.book.take(&hub.entries(), NOW);
        for book in [&hub, &mac.book] {
            let slots = book.entries.keys().map(|(_, slot)| slot);
            let gone = slots.filter(|slot| matches!(slot, Slot::Gone(_))).count();
            let others = book.entries.len() - gone;
            assert!(gone <= MANY_GONE + MAX_GONE_BY_ONE, "{gone}");
            assert!(others <= MAX_BEFORE + 4 * MAX_MEMBERS, "{others}");
        }
    }
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
    // The Mac did not take over what the thief said of its own, and can remove
    // whom it likes.
    let its = |(by, slot): &&(Id, Slot)| *by == mac.id() && matches!(slot, Slot::Gone(_));
    let its = mac.book.entries.keys().filter(its).count();
    assert!(its < MANY_GONE / 4, "{its}");
    assert!(!mac.removes(phone.id(), &[]).removed.is_empty());
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac"]);
}

/// The word of `me`, with as much beside it as an entry has room for, all of
/// which takes twice that in JSON.
fn padded(me: &Signer, what: What) -> Entry {
    let mut said = serde_json::to_string(&Said { at: NOW, what }).unwrap();
    said.extend(std::iter::repeat_n(
        '\t',
        MAX_SAID.saturating_sub(said.len()),
    ));
    let sig = me.pair.sign(&[PURPOSE, said.as_bytes()].concat());
    Entry {
        said,
        by: me.id(),
        sig: STANDARD.encode(sig),
    }
}

/// A hub that a thief filled as far as it goes, with what `say` makes of each
/// word. `leave` of those that helped have left. With the Mac, and the thief.
fn filled(say: fn(&Signer, What) -> Entry, name: &str, leave: usize) -> (Dev, Dev, Book) {
    let (mac, phone, mut thief, mut hub) = stolen();
    let mut seen: Vec<(Id, LoginKey)> = Vec::new();
    // Many that were there and are out, of whom something is kept.
    for _ in 0..9 {
        let mut puppet = Dev::new("puppet");
        thief.invites(&mut puppet);
        let mut said = vec![say(&thief.me, puppet.is_member())];
        said.push(say(&puppet.me, puppet.card()));
        for _ in 0..25 {
            let one = Dev::new("one");
            said.push(say(&puppet.me, one.is_member()));
            said.push(say(&one.me, one.card()));
            seen.push((one.id(), one.login()));
        }
        seen.push((puppet.id(), puppet.login()));
        hub.take(&said, NOW);
        let new = &seen[seen.len() - 26..];
        let gone = |&(id, login)| {
            thief.me.say(
                NOW,
                What::Gone {
                    id,
                    login: Some(login),
                },
            )
        };
        hub.take(&new.iter().map(gone).collect::<Vec<_>>(), NOW);
    }
    // As many as fit, each with all it may say; some leave, and others come.
    let mut last = Vec::new();
    for n in 0..leave + 50 {
        let one = Dev::new("last");
        hub.take(
            &[say(&thief.me, one.is_member()), say(&one.me, one.card())],
            NOW,
        );
        let mut said = Vec::new();
        for (at, &(id, login)) in seen.iter().enumerate() {
            let login = Some(login);
            said.push(match at % 2 {
                0 => one.me.say(NOW, What::Gone { id, login }),
                _ => say(&one.me, What::Gone { id, login }),
            });
        }
        hub.take(&said, NOW);
        if n < leave {
            let (id, login) = (one.id(), Some(one.login()));
            hub.take(&[one.me.say(NOW, What::Gone { id, login })], NOW);
        }
        last.push(one);
    }
    assert_eq!(hub.members().count(), MAX_MEMBERS);
    // The first two have removed some, too, and the Mac can say so of one more.
    for (one, many) in [(&mac, MAX_GONE_BY_ONE - 1), (&phone, MAX_GONE_BY_ONE)] {
        let gone = seen.iter().take(many).map(|&(id, login)| {
            let login = Some(login);
            one.me.say(NOW, What::Gone { id, login })
        });
        hub.take(&gone.collect::<Vec<_>>(), NOW);
    }
    for one in &last {
        let machines = (0..20).map(|hub| {
            let hub = Fingerprint([hub; 32]);
            let (name, address) = (name.to_owned(), None);
            say(&one.me, What::Machine { hub, name, address })
        });
        hub.take(&machines.collect::<Vec<_>>(), NOW);
    }
    (mac, thief, hub)
}

/// More than it was thought to have: a device takes it all, and the thief's
/// removal gets through.
#[test]
fn the_book_with_the_most_entries_is_taken_in_whole() {
    let (mut mac, thief, mut hub) = filled(|me, what| me.say(NOW, what), "m", 85);
    let entries = hub.entries();
    println!("{} entries", entries.len());
    assert!(
        entries.len() > 2048 && entries.len() <= MAX_BATCH,
        "{}",
        entries.len()
    );
    assert!(mac.book.take(&entries, NOW).changed);
    assert_eq!(mac.book.members().count(), MAX_MEMBERS);
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
}

/// As full as a thief can make it, and as long: the removal gets through.
#[test]
fn the_fullest_book_can_be_sent_and_still_hears_of_a_removal() {
    let (mut mac, thief, mut hub) = filled(padded, &"\"".repeat(60), 10);
    let entries = hub.entries();
    let size = serde_json::to_string(&entries).unwrap().len();
    println!("{} entries, {size} bytes", entries.len());
    let left = hub.entries.keys().filter(|(by, slot)| match slot {
        Slot::Gone(id) => id != by && !hub.is_member(by),
        _ => false,
    });
    assert_eq!(left.count(), MAX_GONE_BY_LEFT);
    let before = hub.entries.values().filter(|kept| !hub.stands(&kept.by()));
    let before: usize = before.map(|kept| kept.size).sum();
    assert!(
        before > MAX_BEFORE_BYTES / 2 && before <= MAX_BEFORE_BYTES,
        "{before}"
    );
    assert!(
        entries.len() > 1000 && entries.len() <= MAX_BATCH,
        "{}",
        entries.len()
    );
    assert!(size < mphant_protocol::MAX_MESSAGE_BYTES * 9 / 10, "{size}");
    mac.book.take(&entries, NOW);
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
}

/// As many of everything as there can be, as big as it can be.
#[test]
fn the_biggest_book_fits_into_a_message() {
    let (mut mac, _, _, mut hub) = stolen();
    let long = "\"".repeat(60);
    let mut said = Vec::new();
    let mut all = Vec::new();
    while hub.members().count() < MAX_MEMBERS {
        let one = Dev::new(&long);
        said.extend([mac.vouches(&one), one.said_card()]);
        hub.take(&said, NOW);
        all.push(one);
    }
    for (at, one) in all.iter().enumerate() {
        let mut said = Vec::new();
        for n in 0..120_u8 {
            let id = Id(std::array::from_fn(|i| [n, at as u8][i % 2]));
            let (hub, login) = (Fingerprint(id.0), LoginKey(id.0));
            said.push(one.me.say(
                NOW,
                What::Gone {
                    id,
                    login: Some(login),
                },
            ));
            said.push(one.me.say(NOW, What::Member { id, login }));
            let name = long.clone();
            let address = None;
            said.push(one.me.say(NOW, What::Machine { hub, name, address }));
        }
        hub.take(&said, NOW);
    }
    mac.book.take(&hub.entries(), NOW);
    let taken = hub.entries();
    assert!(
        taken.len() > 400 && taken.len() <= MAX_BATCH,
        "{}",
        taken.len()
    );
    let size = serde_json::to_string(&taken).unwrap().len();
    assert!(size < mphant_protocol::MAX_MESSAGE_BYTES * 9 / 10, "{size}");
    let letter = serde_json::to_vec(&hub.vouching()).unwrap();
    assert!(letter.len() < MAX_LETTER - BESIDE, "{}", letter.len());
    for said in [taken, hub.vouching()] {
        let mut late = self::hub(&mac);
        late.take(&said, NOW);
        assert_eq!(late.members().count(), MAX_MEMBERS);
    }
}

/// At a hub that the thief shared first, nobody else is there without its word.
#[test]
fn whoever_removed_a_thief_removes_what_it_left_at_a_hub() {
    let mut thief = Dev::new("thief");
    let mut mac = Dev::new("mac");
    thief.invites(&mut mac);
    let mut hub = hub(&thief);
    hub.take(&mac.book.entries(), NOW);
    // Two of them, of which the Mac never hears.
    let (mut second, mut third) = (Dev::new("second"), Dev::new("third"));
    thief.invites(&mut second);
    second.invites(&mut third);
    hub.take(&third.book.entries(), NOW);
    second.removes(thief.id(), &[mac.id()]);
    third.book.take(&second.book.entries(), NOW);
    third.removes(second.id(), &[mac.id()]);
    hub.take(&second.book.entries(), NOW);
    hub.take(&third.book.entries(), NOW);
    mac.removes(thief.id(), &[]);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(
        names(&hub),
        ["mac", "third"],
        "nobody can tell them apart there"
    );
    mac.book.take(&hub.entries(), NOW);
    assert!(mac.book.follow(&mac.me, &hub.entries(), NOW));
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac"]);
    // Also the one that its own had removed, and no more after that.
    mac.book.follow(&mac.me, &hub.entries(), NOW);
    hub.take(&mac.book.entries(), NOW);
    assert!(!mac.book.follow(&mac.me, &hub.entries(), NOW));

    // One with another's login key on its card is not taken for that.
    let (guest, liar) = (Dev::new("guest"), Dev::new("liar"));
    let mut card = liar.card();
    if let What::Card { login, .. } = &mut card {
        *login = guest.login();
    }
    let lies = [
        thief.me.say(NOW, liar.is_member()),
        liar.me.say(NOW, card),
        liar.says_gone(&thief),
    ];
    assert!(!mac.book.follow(&mac.me, &lies, NOW));

    // Whom another of the user's vouches for is not one of them, and nobody but
    // the one that removed the thief says so.
    let (mut mac, phone, mut thief, mut hub) = stolen();
    let mut pad = Dev::new("pad");
    thief.invites(&mut pad);
    hub.take(&pad.book.entries(), NOW);
    hub.take(&[phone.vouches(&pad)], NOW);
    mac.removes(thief.id(), &[]);
    let mut other = phone;
    for dev in [&mut mac, &mut other] {
        dev.book.take(&hub.entries(), NOW);
        assert!(!dev.book.follow(&dev.me, &hub.entries(), NOW));
    }
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(names(&hub), ["mac", "pad", "phone"]);
}

/// Each layer of a thief's puppets vouches for all of the next, and all are
/// removed again: the number of ways through them grows with every layer.
#[test]
fn a_maze_of_puppets_puts_nobody_out_and_takes_no_time() {
    for (layers, wide) in [(12, 2), (4, 8), (2, 15), (30, 1)] {
        let (mut mac, _, mut thief, mut hub) = stolen();
        for _ in 0..4 {
            mac.invites(&mut Dev::new("pad"));
        }
        hub.take(&mac.book.entries(), NOW);
        let pads = ["pad"; 4];
        let mut last: Vec<Dev> = Vec::new();
        let mut said = Vec::new();
        let mut gone = Vec::new();
        for _ in 0..layers {
            let next: Vec<Dev> = (0..wide).map(|_| Dev::new("puppet")).collect();
            for one in &next {
                said.push(one.said_card());
                said.extend(last.iter().map(|before| before.vouches(one)));
                if last.is_empty() {
                    said.push(thief.vouches(one));
                }
                gone.push(thief.says_gone(one));
            }
            last = next;
        }
        said.extend(last.iter().map(|one| one.vouches(&mac)));
        let since = std::time::Instant::now();
        hub.take(&said, NOW);
        hub.take(&gone, NOW);
        let all = [&["mac"], &pads[..], &["phone", "thief"]].concat();
        assert_eq!(names(&hub), all, "{layers} × {wide}");
        mac.book.take(&hub.entries(), NOW);
        mac.removes(thief.id(), &[]);
        hub.take(&mac.book.entries(), NOW);
        thief.book.take(&hub.entries(), NOW);
        for book in [&hub, &mac.book, &after_restart(&hub)] {
            assert_eq!(names(book), all[..6], "{layers} × {wide}");
        }
        let took = since.elapsed();
        println!("{layers} × {wide}: {took:?}");
        assert!(took.as_secs() < 10, "{took:?}");
    }
}

#[test]
fn whoever_let_a_device_in_did_so_the_first_time() {
    let (mut mac, mut phone) = (Dev::new("mac"), Dev::new("phone"));
    mac.invites(&mut phone);
    // It scans a second code, later.
    let card = phone.said_card();
    mac.book.let_in(&mac.me, &card, NOW + 1000);
    phone.book.take(&mac.book.entries(), NOW + 1000);
    for book in [&mac.book, &phone.book] {
        assert_eq!(book.let_in_by(&phone.id()), Some((mac.id(), NOW)));
        assert_eq!(book.let_in_by(&mac.id()), None);
    }
}

#[test]
fn a_device_with_another_id_is_let_in_wherever_its_old_one_left_first() {
    let (_, mut phone, _, mut hub) = stolen();
    let login = Signer::from_seed(phone.login.seed());
    let again = Dev::with("phone", Signer::generate(), login);
    let before = phone.book.clone();
    phone.book.renew(&phone.me, &again.me, again.card(), NOW);
    let (left, rest): (Vec<Entry>, Vec<Entry>) = phone
        .book
        .entries()
        .into_iter()
        .filter(|entry| !before.entries().contains(entry))
        .partition(|entry| Kept::read(entry).unwrap().is_gone());
    hub.take(&left, NOW);
    assert_eq!(names(&hub), ["mac", "thief"]);
    hub.take(&rest, NOW);
    assert_eq!(names(&hub), ["mac", "phone", "thief"]);
}

#[test]
fn an_earlier_circle_means_nothing_in_the_next() {
    let (mut stranger, mut phone) = (Dev::new("stranger"), Dev::new("phone"));
    stranger.invites(&mut phone);
    let before = phone.book.entries();
    // It left, and joined its owner's with another id and the same login key.
    let login = Signer::from_seed(phone.login.seed());
    let mut phone = Dev::with("phone", Signer::generate(), login);
    let mut mac = Dev::new("mac");
    mac.invites(&mut phone);
    let mut hub = hub(&mac);
    let taken = hub.take(&before, NOW);
    assert!(!taken.changed);
    phone.book.take(&before, NOW);
    assert_eq!(names(&phone.book), ["mac", "phone"]);
}

#[test]
fn an_id_without_a_card_is_nobody() {
    let (mac, _, _, mut hub) = stolen();
    let nameless = Dev::new("nameless");
    let friend = Dev::new("friend");
    let word = [
        mac.vouches(&nameless),
        nameless.vouches(&friend),
        friend.said_card(),
    ];
    hub.take(&word, NOW);
    assert_eq!(names(&hub), ["mac", "phone", "thief"]);
    let refused = hub.adopt(friend.id(), &[friend.vouches(&nameless)], NOW);
    assert_eq!(refused, Err(NotTaken::Nameless));
    assert_eq!(names(&hub), ["mac", "phone", "thief"]);
    hub.take(&[nameless.said_card()], NOW);
    hub.take(&word, NOW);
    assert_eq!(names(&hub).len(), 5);
}

#[test]
fn a_book_taken_over_twice_brings_nobody_back() {
    let (mac, phone, thief, _) = stolen();
    let mut tablet = Dev::new("tablet");
    tablet.joins(&mac);
    let sealed = mac.book.entries();
    tablet.removes(thief.id(), &[]);
    assert!(tablet.book.join(&tablet.me, mac.id(), &sealed, NOW).is_ok());
    assert_eq!(names(&tablet.book), ["mac", "phone", "tablet"]);
    tablet.removes(mac.id(), &[phone.id()]);
    let again = tablet.book.join(&tablet.me, mac.id(), &sealed, NOW);
    assert!(matches!(again, Err(NotTaken::Out(Some(_)))));
    assert_eq!(names(&tablet.book), ["phone", "tablet"]);
}

#[test]
fn a_hub_can_change_no_letter_and_its_own_word_counts_for_nothing() {
    let (mac, _, _, _) = stolen();
    let new = Dev::new("new");
    let word = mac.vouches(&new);
    let machine = Signer::generate();
    let forged = [
        machine.say(
            NOW,
            What::Member {
                id: new.id(),
                login: new.login(),
            },
        ),
        Entry {
            by: mac.id(),
            ..machine.say(
                NOW,
                What::Gone {
                    id: new.id(),
                    login: None,
                },
            )
        },
        Entry {
            sig: String::new(),
            ..word.clone()
        },
        Entry {
            sig: new.said_card().sig,
            ..word.clone()
        },
        // Signed for something else, as TLS has it.
        Entry {
            sig: STANDARD.encode(mac.me.pair.sign(word.said.as_bytes())),
            ..word.clone()
        },
    ];
    let hub = hub(&mac);
    for (at, entry) in forged.into_iter().enumerate() {
        let mut hub = hub.clone();
        assert!(!hub.take(&[entry, new.said_card()], NOW).changed, "{at}");
    }
    for at in 0..word.said.len() {
        let mut said = word.said.clone().into_bytes();
        said[at] ^= 1;
        let Ok(said) = String::from_utf8(said) else {
            continue;
        };
        let changed = Entry {
            said,
            ..word.clone()
        };
        let mut hub = hub.clone();
        assert!(!hub.take(&[changed, new.said_card()], NOW).changed, "{at}");
    }
    let mut hub = hub;
    assert!(hub.take(&[word, new.said_card()], NOW).changed);
}

#[test]
fn a_part_an_old_book_and_a_strangers_change_nothing_for_the_worse() {
    let (mut mac, mut phone, thief, _) = stolen();
    let old = mac.book.entries();
    mac.removes(thief.id(), &[]);
    phone.book.take(&mac.book.entries(), NOW);
    let digest = phone.book.digest();
    let mut others = Dev::new("other");
    others.invites(&mut Dev::new("theirs"));
    phone.book.take(&old, NOW);
    phone.book.take(&others.book.entries(), NOW);
    for entry in others.book.entries().into_iter().chain(old) {
        phone.book.take(&[entry], NOW);
    }
    assert_eq!(phone.book.digest(), digest);
    // What one hub kept back comes by another.
    let new = Dev::new("new");
    mac.book.let_in(&mac.me, &new.said_card(), NOW);
    let whole = mac.book.entries();
    for entry in &whole[1..] {
        phone.book.take(std::slice::from_ref(entry), NOW);
    }
    phone.book.take(&whole, NOW);
    assert_eq!(names(&phone.book), ["mac", "new", "phone"]);
    assert_eq!(phone.book.digest(), mac.book.digest());
}

#[test]
fn a_flood_is_bounded_and_leaves_nothing() {
    let (mac, _, thief, mut hub) = stolen();
    let digest = hub.digest();
    let machine = |name: &str, at| {
        let mut said = Said {
            at,
            what: What::Machine {
                hub: MACHINE,
                name: String::new(),
                address: None,
            },
        };
        if let What::Machine { name: own, .. } = &mut said.what {
            name.clone_into(own);
        }
        let said = serde_json::to_string(&said).unwrap();
        let sig = thief.me.pair.sign(&[PURPOSE, said.as_bytes()].concat());
        let sig = STANDARD.encode(sig);
        let by = thief.id();
        Entry { said, by, sig }
    };
    // Nor what nobody here can read, when it is that long.
    let said = format!(
        r#"{{"at":{NOW},"type":"later","x":"{}"}}"#,
        "x".repeat(MAX_SAID)
    );
    let sig = thief.me.pair.sign(&[PURPOSE, said.as_bytes()].concat());
    let of_later = Entry {
        said,
        by: thief.id(),
        sig: STANDARD.encode(sig),
    };
    let many: Vec<Entry> = (0..10_000).map(|_| machine("studio", NOW)).collect();
    assert!(!hub.take(&many, NOW).changed);
    for odd in [
        machine(&"x".repeat(10 << 20), NOW),
        machine("stu\u{202e}dio", NOW),
        machine("stu\ndio", NOW),
        machine(&"x".repeat(61), NOW),
        machine("", NOW),
        machine("studio", NOW + DAY + 1),
        machine("studio", u64::MAX),
        of_later,
    ] {
        assert!(!hub.take(&[odd], NOW).changed);
    }
    assert_eq!(hub.digest(), digest);
    // A removal does not fail because of a clock.
    let (id, login) = (thief.id(), None);
    hub.take(&[mac.me.say(u64::MAX, What::Gone { id, login })], NOW);
    assert_eq!(names(&hub), ["mac", "phone"]);
}

#[test]
fn a_machine_dated_ahead_can_be_taken_away_and_said_anew() {
    let (mut mac, _, thief, mut hub) = stolen();
    let studio = MACHINE;
    let what = |name: &str| What::Machine {
        hub: studio,
        name: name.to_owned(),
        address: None,
    };
    hub.take(&[thief.me.say(NOW + DAY, what("studio"))], NOW);
    mac.book.take(&hub.entries(), NOW);
    mac.book
        .say(&mac.me, What::MachineGone { hub: studio }, NOW);
    hub.take(&mac.book.entries(), NOW);
    assert_eq!(hub.machine(&studio), None);
    // What only the removed one said goes on under the name of who removed it.
    let (mut mac, phone, thief, _) = stolen();
    mac.book.take(&[thief.me.say(NOW, what("studio"))], NOW);
    mac.removes(thief.id(), &[]);
    let machine = mac.book.machine(&studio).unwrap();
    assert_eq!((machine.name.as_str(), machine.by), ("studio", mac.id()));
    assert!(mac.book.is_member(&phone.id()));
}

#[test]
fn what_a_later_version_says_is_passed_on() {
    let (mac, phone, _, mut hub) = stolen();
    let said = format!(r#"{{"at":{NOW},"type":"later","of":"it"}}"#);
    let sig = mac.me.pair.sign(&[PURPOSE, said.as_bytes()].concat());
    let entry = Entry {
        said,
        by: mac.id(),
        sig: STANDARD.encode(sig),
    };
    assert!(hub.take(std::slice::from_ref(&entry), NOW).changed);
    assert!(after_restart(&hub).entries().contains(&entry));
    assert!(hub.is_member(&phone.id()));
}

#[test]
fn a_long_name_and_many_addresses_fit_into_an_entry() {
    let mut mac = Dev::new("mac");
    let what = What::Machine {
        hub: MACHINE,
        name: "機械 ".repeat(40),
        address: Some(Address {
            port: 4748,
            name: Some(format!("{}.local", "x".repeat(63))),
            ips: vec!["2001:db8:1111:2222:3333:4444:5555:6666".parse().unwrap(); 4],
        }),
    };
    assert!(mac.book.say(&mac.me, what, NOW));
    assert!(!mac.book.machines()[0].name.is_empty());
}

/// Numbers that are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// Devices and hubs that do what they may in any order. The first device is
/// the user's, and trusted by the first hub.
struct World {
    dice: Dice,
    devs: Vec<Dev>,
    /// Who let each in, but for puppets.
    parents: BTreeMap<usize, usize>,
    hubs: Vec<Book>,
    /// By the place in `devs`.
    stolen: BTreeSet<usize>,
    /// Brought in by a thief alone.
    puppets: BTreeSet<usize>,
    out: BTreeSet<usize>,
    /// Those who removed somebody.
    removers: BTreeSet<usize>,
    log: Vec<String>,
}

impl World {
    fn new(seed: u64, hubs: usize) -> Self {
        let mut world = Self {
            dice: Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1),
            devs: Vec::new(),
            parents: BTreeMap::new(),
            hubs: vec![Book::default(); hubs],
            stolen: BTreeSet::new(),
            puppets: BTreeSet::new(),
            out: BTreeSet::new(),
            removers: BTreeSet::new(),
            log: Vec::new(),
        };
        let first = world.dev();
        world.devs.push(first);
        let first = &world.devs[0];
        for hub in &mut world.hubs {
            hub.adopt(first.id(), &first.book.entries(), NOW).unwrap();
        }
        world
    }

    /// One more, with keys that are the same in every run.
    fn dev(&mut self) -> Dev {
        let mut key = || Signer::from_seed(std::array::from_fn(|_| self.dice.roll(256) as u8));
        let (me, login) = (key(), key());
        Dev::with(&self.devs.len().to_string(), me, login)
    }

    fn honest(&mut self) -> usize {
        loop {
            let one = self.dice.roll(self.devs.len());
            let is_bad = self.stolen.contains(&one) || self.puppets.contains(&one);
            if !is_bad && !self.out.contains(&one) {
                // One that heard of its removal is alone again.
                if !self.devs[one].book.is_member(&self.devs[one].id()) {
                    let dev = &mut self.devs[one];
                    dev.book = Book::of(&dev.me, dev.card(), NOW);
                }
                return one;
            }
        }
    }

    fn index(&self, id: &Id) -> usize {
        self.devs.iter().position(|dev| dev.id() == *id).unwrap()
    }

    fn invite(&mut self) {
        let by = self.honest();
        let mut new = self.dev();
        // An app that was removed and has not heard of it lets nobody in.
        self.devs[by].invites(&mut new);
        self.log.push(format!("{by} lets in {}", self.devs.len()));
        self.parents.insert(self.devs.len(), by);
        self.devs.push(new);
    }

    /// A device and a hub, as far as the connection lasts.
    fn meet(&mut self, dev: usize, hub: usize, whole: bool) {
        let mut said = self.devs[dev].book.entries();
        self.shuffle(&mut said, whole);
        let mut heard = self.hubs[hub].entries();
        self.shuffle(&mut heard, whole);
        self.log.push(format!("{dev} meets hub {hub}: {whole}"));
        self.hubs[hub].take(&said, NOW);
        let Dev { me, book, .. } = &mut self.devs[dev];
        book.take(&heard, NOW);
        book.follow(me, &heard, NOW);
    }

    fn shuffle(&mut self, entries: &mut Vec<Entry>, whole: bool) {
        for at in (1..entries.len()).rev() {
            entries.swap(at, self.dice.roll(at + 1));
        }
        if !whole {
            entries.truncate(self.dice.roll(entries.len() + 1));
        }
    }

    /// Removes `other`, and keeps of those that go with it whom the user knows.
    fn remove(&mut self, by: usize, other: usize) {
        let id = self.devs[other].id();
        if !self.devs[by].book.is_member(&id) {
            return;
        }
        let goes = self.devs[by].book.goes_with(&self.devs[by].me, id);
        let known = goes.into_iter().filter(|id| {
            let one = self.index(id);
            !self.puppets.contains(&one) && !self.stolen.contains(&one)
        });
        let keep: Vec<Id> = known.collect();
        self.devs[by].removes(id, &keep);
        self.out.insert(other);
        self.removers.insert(by);
        self.log
            .push(format!("{by} removes {other}, keeps {}", keep.len()));
    }

    fn members(&self, book: &Book) -> BTreeSet<usize> {
        book.members().map(|card| self.index(&card.id)).collect()
    }

    /// Everybody meets every hub, until nothing is new.
    fn settle(&mut self) {
        let told = self.log.len();
        for _ in 0..4 {
            for hub in 0..self.hubs.len() {
                for dev in 0..self.devs.len() {
                    if !self.out.contains(&dev) && !self.stolen.contains(&dev) {
                        self.meet(dev, hub, true);
                    }
                }
            }
        }
        self.log.truncate(told);
        self.log.push("all meet".to_owned());
    }

    fn told(&self) -> String {
        self.log.join("\n")
    }
}

/// More of them with `SEEDS=2000`.
fn seeds() -> std::ops::RangeInclusive<u64> {
    let many = std::env::var("SEEDS")
        .ok()
        .and_then(|many| many.parse().ok());
    1..=many.unwrap_or(40)
}

/// Honest use alone, one removal after the other is known: everybody has the
/// same devices.
#[test]
fn what_the_user_does_reaches_every_device_and_hub_in_any_order() {
    for seed in seeds() {
        let mut world = World::new(seed, 3);
        for _ in 0..40 {
            match world.dice.roll(12) {
                0..3 if world.devs.len() < 9 => world.invite(),
                3 if world.devs.len() - world.out.len() > 2 => {
                    // The user knows of all devices on the one in their hand.
                    world.settle();
                    let (by, other) = (world.honest(), world.honest());
                    if by != other {
                        world.remove(by, other);
                    }
                }
                4 if world.devs.len() - world.out.len() > 2 => {
                    world.settle();
                    let one = world.honest();
                    let dev = &mut world.devs[one];
                    dev.book.leave(&dev.me, NOW);
                    let hub = world.dice.roll(3);
                    world.meet(one, hub, true);
                    world.log.push(format!("{one} leaves"));
                    world.out.insert(one);
                }
                _ => {
                    let (dev, hub) = (world.honest(), world.dice.roll(3));
                    let whole = world.dice.roll(3) > 0;
                    world.meet(dev, hub, whole);
                }
            }
        }
        world.settle();
        let all: BTreeSet<usize> = (0..world.devs.len()).collect();
        let there: BTreeSet<usize> = all.difference(&world.out).copied().collect();
        for (at, hub) in world.hubs.iter().enumerate() {
            let has = world.members(hub);
            assert_eq!(has, there, "seed {seed}, hub {at}:\n{}", world.told());
        }
        for &dev in &there {
            let has = world.members(&world.devs[dev].book);
            if has != there {
                let book = &world.devs[dev].book;
                for ((by, slot), kept) in &book.entries {
                    let who = |id: &Id| world.index(id);
                    match slot {
                        Slot::Member(id) => println!("{} -> {}", who(by), who(id)),
                        Slot::Gone(id) => println!("{} gone {}", who(by), who(id)),
                        _ => println!("{} {:?}", who(by), matches!(kept.what, What::Card { .. })),
                    }
                }
                for (id, out) in &book.out {
                    println!(
                        "out {} by {:?} left {}",
                        world.index(id),
                        out.by.iter().map(|b| world.index(b)).collect::<Vec<_>>(),
                        out.left
                    );
                }
            }
            assert_eq!(has, there, "seed {seed}, device {dev}:\n{}", world.told());
        }
    }
}

/// The same, but a device is removed, and others are let in, before anybody has
/// heard of the one or the other: whoever comes in by one that was just removed
/// may be out, and everybody else agrees on that.
#[test]
fn what_happens_at_once_is_the_same_everywhere_in_the_end() {
    for seed in seeds() {
        let mut world = World::new(seed, 3);
        for _ in 0..4 {
            let removal = world.dice.roll(8);
            for step in 0..8 {
                let (by, other) = (world.honest(), world.honest());
                if step == removal && by != other {
                    world.remove(by, other);
                } else if world.dice.roll(3) == 0 && world.devs.len() < 12 {
                    world.invite();
                } else {
                    let (hub, whole) = (world.dice.roll(3), world.dice.roll(3) > 0);
                    world.meet(by, hub, whole);
                }
            }
            world.settle();
            let there = world.members(&world.hubs[0]);
            // Whoever fell has to come with a code again.
            let all = 0..world.devs.len();
            world.out.extend(all.filter(|one| !there.contains(one)));
            let books = there.iter().map(|&dev| &world.devs[dev].book);
            for book in world.hubs.iter().chain(books) {
                assert_eq!(world.members(book), there, "seed {seed}:\n{}", world.told());
            }
        }
    }
}

/// A device that is stolen, with its key: it lets others in, has them vouch for
/// each other, removes whom it likes, and hands old entries over again, at any
/// hub that listens.
#[test]
fn no_place_that_heard_a_thief_was_removed_has_it_or_its_puppets() {
    let mut heard = 0;
    for seed in seeds() {
        let mut world = World::new(seed, 3);
        for _ in 0..3 {
            world.invite();
        }
        world.settle();
        let thief = 1 + world.dice.roll(3);
        world.stolen.insert(thief);
        let mut hoard: Vec<Entry> = world.devs[thief].book.entries();
        // It was the first at one of them.
        if world.dice.roll(2) == 0 {
            world.hubs[2] = hub(&world.devs[thief]);
        }
        for _ in 0..50 {
            match world.dice.roll(12) {
                0 if world.devs.len() < 12 => world.invite(),
                1 => {
                    let by = world.honest();
                    world.remove(by, thief);
                }
                2 | 3 if world.puppets.len() < 5 => {
                    let puppet = world.dev();
                    hoard.push(puppet.said_card());
                    let band = world.band();
                    let by = band[world.dice.roll(band.len())];
                    hoard.push(world.devs[by].vouches(&puppet));
                    world.puppets.insert(world.devs.len());
                    world
                        .log
                        .push(format!("puppet {} by {by}", world.devs.len()));
                    world.devs.push(puppet);
                }
                4 => {
                    // Whom nobody ever saw.
                    let band = world.band();
                    let by = band[world.dice.roll(band.len())];
                    for _ in 0..8 {
                        let id = Id(std::array::from_fn(|_| world.dice.roll(256) as u8));
                        let me = &world.devs[by].me;
                        hoard.push(me.say(
                            NOW,
                            What::Member {
                                id,
                                login: LoginKey(id.0),
                            },
                        ));
                        hoard.push(me.say(NOW, What::Gone { id, login: None }));
                    }
                }
                5..7 => {
                    let band = world.band();
                    let by = band[world.dice.roll(band.len())];
                    let whom = world.dice.roll(world.devs.len());
                    let (by, whom) = (&world.devs[by], &world.devs[whom]);
                    let gone = world.dice.roll(3) == 0;
                    let said = match gone {
                        true => by.says_gone(whom),
                        false => by.vouches(whom),
                    };
                    world
                        .log
                        .push(format!("{} says {} {gone}", by.name, whom.name));
                    hoard.push(said);
                }
                7 | 8 => {
                    let hub = world.dice.roll(3);
                    let mut said = hoard.clone();
                    world.shuffle(&mut said, false);
                    world.hubs[hub].take(&said, NOW);
                    hoard.extend(world.hubs[hub].entries());
                    world.log.push(format!("the thief at hub {hub}"));
                }
                _ => {
                    let (dev, hub) = (world.honest(), world.dice.roll(3));
                    let whole = world.dice.roll(3) > 0;
                    world.meet(dev, hub, whole);
                }
            }
            // Where the thief was first, it takes the word of the one that
            // removed it on whom it finds there.
            heard += world.check(thief, seed, false);
        }
        world.settle();
        world.check(thief, seed, true);
    }
    assert!(heard > 0);
}

impl World {
    fn band(&self) -> Vec<usize> {
        self.stolen.union(&self.puppets).copied().collect()
    }

    /// Looks at every place where somebody honest removed the thief.
    fn check(&self, thief: usize, seed: u64, all_met: bool) -> usize {
        let id = self.devs[thief].id();
        let honest = (0..self.devs.len()).filter(|one| !self.puppets.contains(one));
        let devs = honest.filter(|one| *one != thief);
        let books = devs.map(|dev| (dev, &self.devs[dev].book));
        let hubs = self
            .hubs
            .iter()
            .enumerate()
            .map(|(at, hub)| (100 + at, hub));
        let mut heard = 0;
        for (at, book) in books.chain(hubs) {
            let Some(out) = book.out.get(&id) else {
                continue;
            };
            if book.founders.contains(&id) && !all_met {
                continue;
            }
            // Whoever came by the thief alone cannot be told from its puppets.
            let is_apart = |by: &Id| {
                let mut at = self.index(by);
                while let Some(parent) = self.parents.get(&at).filter(|_| at != thief) {
                    at = *parent;
                }
                at == 0
            };
            let is_band = |by: &Id| {
                let by = self.devs.iter().position(|dev| dev.id() == *by);
                by.is_none_or(|by| self.puppets.contains(&by) || by == thief)
            };
            if !out.by.iter().any(is_apart) {
                continue;
            }
            // Where it was first and removed somebody honest, that is so until
            // the machine's own word.
            let taken = |(id, out): (&Id, &Out)| !is_band(id) && out.by.iter().any(is_band);
            if book.out.iter().any(taken) {
                continue;
            }
            let by: BTreeSet<usize> = out.by.iter().map(|by| self.index(by)).collect();
            heard += 1;
            let has = self.members(book);
            let bad: Vec<_> = has.iter().filter(|one| self.band().contains(one)).collect();
            assert!(
                bad.is_empty(),
                "seed {seed}: {bad:?} at {at}, by {by:?}:\n{}",
                self.told()
            );
        }
        heard
    }
}
