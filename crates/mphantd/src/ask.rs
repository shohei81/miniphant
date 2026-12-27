//! Machines nearby that ask to be let in: one at a time, with six digits a
//! person compares ([`mphant_protocol::ask`]).

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_client::nearby::{receive, send};
use mphant_protocol::ask::{Asked, Asking, Ends, PATIENCE, SESSION_LABEL, shown_name};
use mphant_protocol::{AskAnswer, Introduced, ServerMessage};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_rustls::server::TlsStream;

use crate::{HANDSHAKE_TIMEOUT, Hub};

/// How long a request counts, and a refused key is refused without asking the
/// user again.
const COUNTS_FOR: Duration = Duration::from_secs(10 * 60);
/// Requests within that time that were not allowed, after which nobody is
/// heard until the first is over. Whoever had the turn has had a try, whether
/// they waited for the user or hung up: somebody in between could otherwise
/// ask until chance gives both sides the same digits, or keep everybody else
/// from asking. And a key costs nothing, while the card stands over
/// everything.
const MOST_TRIES: usize = 5;
/// The least time from one request to the next.
const BETWEEN: Duration = Duration::from_secs(2);
/// How long the asking side may take to send its nonce, once it has the turn.
const COMPARE: Duration = Duration::from_secs(2);
/// How long the user of the other machine has to say that the digits are the
/// same, before this one stops waiting for its invitation.
const CONFIRMED_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How long the other machine may take to read the last word.
const GOODBYE: Duration = Duration::from_secs(5);

/// Who asks now, and who did lately.
pub(crate) struct Asks {
    state: Mutex<State>,
    /// The [`ServerMessage::Asks`] of the machine that asks now, and its
    /// number.
    now: watch::Sender<Option<(u64, ServerMessage)>>,
}

#[derive(Default)]
struct State {
    last: u64,
    /// Somebody has the turn, whether or not the user sees it yet.
    taken: bool,
    waiting: Option<Waiting>,
    tries: Vec<Try>,
    /// When the last one was, allowed or not.
    last_try: Option<Instant>,
}

/// A request that had the turn.
struct Try {
    key: [u8; 32],
    at: Instant,
    refused: bool,
}

struct Waiting {
    ask: u64,
    both: bool,
    answer: oneshot::Sender<Answer>,
}

/// What the user says to a machine that asks.
struct Answer {
    answer: AskAnswer,
    /// Of the device it was said on, the digest.
    device: String,
    /// A code of the app on this machine: it is the user's own.
    code: Option<String>,
}

impl Asks {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::default(),
            now: watch::Sender::new(None),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("asks lock")
    }

    /// The machine that asks now, for a connection to pass on.
    pub(crate) fn subscribe(&self) -> watch::Receiver<Option<(u64, ServerMessage)>> {
        self.now.subscribe()
    }

    /// Answers the one that asks, for the user of the device with this
    /// digest.
    pub(crate) fn answer(
        &self,
        ask: u64,
        answer: AskAnswer,
        device: &str,
        code: Option<String>,
    ) -> Result<()> {
        let mut state = self.state();
        let waiting = state
            .waiting
            .take_if(|waiting| waiting.ask == ask)
            .context("that machine does not ask any more")?;
        if answer == AskAnswer::AllowBoth && !waiting.both {
            state.waiting = Some(waiting);
            bail!("that machine cannot let this one in");
        }
        // It may have given up in this moment.
        waiting
            .answer
            .send(Answer {
                answer,
                device: device.to_owned(),
                code,
            })
            .ok()
            .context("that machine does not ask any more")
    }

    /// The turn for the machine with this key, or what it hears instead.
    fn turn(&self, key: [u8; 32]) -> Result<Turn<'_>, Asked> {
        let mut state = self.state();
        state.tries.retain(|one| one.at.elapsed() < COUNTS_FOR);
        if state.tries.iter().any(|one| one.refused && one.key == key) {
            return Err(Asked::Refused);
        }
        if state.taken || state.tries.len() >= MOST_TRIES {
            return Err(Asked::Busy);
        }
        state.taken = true;
        Ok(Turn { asks: self, key })
    }

    /// Hears a machine out: `asking` is the key it showed and `asked` the
    /// fingerprint of the certificate it was shown. When the user allows it, `invite` makes the
    /// invitation it gets, for the device it was allowed on; when they allow both ways, `introduce` gets the
    /// one it gives, with the digest of the device it was allowed on.
    pub(crate) async fn hear<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut stream: TlsStream<S>,
        asking: [u8; 32],
        asked: [u8; 32],
        invite: impl AsyncFnOnce(&str) -> Result<String>,
        introduce: impl FnOnce(&str, Introduced) -> Result<()>,
    ) -> Result<()> {
        let hello: Asking = timeout(HANDSHAKE_TIMEOUT, receive(&mut stream)).await??;
        let Asking::Hello {
            name,
            kind,
            both,
            joins,
        } = hello
        else {
            bail!("it did not say who it is");
        };
        let name = shown_name(&name).context("it has no name")?;
        let mut turn = match self.turn(asking) {
            Ok(turn) => turn,
            Err(why) => return goodbye(stream, &why).await,
        };
        sleep_until(turn.due()).await;
        // Before the other side can know the digits, and also if it never does.
        turn.count();

        let session = stream
            .get_ref()
            .1
            .export_keying_material([0; 32], SESSION_LABEL, None)?;
        let ends = Ends {
            asking,
            asked,
            session,
        };
        let compare = async {
            let mut mine = [0; 32];
            getrandom::fill(&mut mine).context("no system randomness")?;
            let commitment = ends.commitment(&mine);
            send(&mut stream, &Asked::Commitment { commitment }).await?;
            let Asking::Nonce { nonce: theirs } = receive(&mut stream).await? else {
                bail!("it sent no nonce");
            };
            send(&mut stream, &Asked::Nonce { nonce: mine }).await?;
            Ok(ends.digits(&theirs, &mine))
        };
        let number = timeout(COMPARE, compare).await??;

        let answered = turn.show(both, |ask| ServerMessage::Asks {
            ask,
            name: name.clone(),
            kind,
            number,
            both,
            joins,
        });
        let answer = tokio::select! {
            answer = answered => answer.ok(),
            () = sleep(PATIENCE) => None,
            // It has nothing to say now but that it gives up.
            _ = stream.read_u8() => return Ok(()),
        };
        if let Some(answer) = &answer {
            turn.answered(answer.answer);
        }
        drop(turn);
        let Some(Answer {
            answer,
            device,
            code,
        }) = answer
        else {
            return goodbye(stream, &Asked::TimedOut).await;
        };
        let both = match answer {
            AskAnswer::Refuse => return goodbye(stream, &Asked::Refused).await,
            AskAnswer::Allow => false,
            AskAnswer::AllowBoth => true,
        };
        eprintln!("mphd: {name} was let in");
        let own = joins && code.is_some();
        let link = match code.filter(|_| own) {
            Some(code) => code,
            None => invite(&device).await?,
        };
        let allowed = Asked::Allowed { link, both, own };
        if !both {
            return goodbye(stream, &allowed).await;
        }
        send(&mut stream, &allowed).await?;
        // Its user compares the digits, and chooses, before it gives anything.
        let back = timeout(CONFIRMED_WITHIN, receive(&mut stream)).await;
        let Ok(Ok(Asking::Back(Introduced { machine, link }))) = back else {
            return Ok(());
        };
        let machine = shown_name(&machine).unwrap_or(name);
        introduce(&device, Introduced { machine, link })?;
        goodbye(stream, &Asked::Taken).await
    }
}

impl Hub {
    /// Hears the machine nearby with the key `asking`, which connected to ask
    /// to be let in.
    pub(crate) async fn asked<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: TlsStream<S>,
        asking: [u8; 32],
    ) -> Result<()> {
        let invite = async |device: &str| Ok(self.invite(true, device).await?.link);
        // To this machine's own app, wherever its user answered.
        let introduce = |device: &str, back| {
            let app = self.wanted.app(device).context("this machine's app left")?;
            self.let_back.send((app, back))?;
            Ok(())
        };
        let asked = self.fingerprint;
        self.asks
            .hear(stream, asking, asked, invite, introduce)
            .await
            .context("it asked to be let in")
    }
}

/// Says the last word, and waits until it was read: closing a connection
/// drops what is still on its way.
async fn goodbye(mut stream: impl AsyncRead + AsyncWrite + Unpin, word: &Asked) -> Result<()> {
    send(&mut stream, word).await?;
    stream.shutdown().await?;
    let _ = timeout(GOODBYE, stream.read_u8()).await;
    Ok(())
}

/// The turn of the one machine that may ask. Dropped, the next may, and the
/// card is gone.
struct Turn<'a> {
    asks: &'a Asks,
    key: [u8; 32],
}

impl Turn<'_> {
    /// When this request may begin.
    fn due(&self) -> Instant {
        let last = self.asks.state().last_try;
        last.map_or_else(Instant::now, |last| last + BETWEEN)
    }

    /// The request begins.
    fn count(&self) {
        let mut state = self.asks.state();
        let at = Instant::now();
        state.last_try = Some(at);
        state.tries.push(Try {
            key: self.key,
            at,
            refused: false,
        });
    }

    /// The user answered this request, the last one counted.
    fn answered(&self, answer: AskAnswer) {
        let mut state = self.asks.state();
        match answer {
            AskAnswer::Refuse => {
                if let Some(last) = state.tries.last_mut() {
                    last.refused = true;
                }
            }
            AskAnswer::Allow | AskAnswer::AllowBoth => {
                state.tries.pop();
            }
        }
    }

    /// Shows it on every device, and says what the user answers.
    fn show(
        &mut self,
        both: bool,
        message: impl FnOnce(u64) -> ServerMessage,
    ) -> oneshot::Receiver<Answer> {
        let (answer, answered) = oneshot::channel();
        let mut state = self.asks.state();
        state.last += 1;
        let ask = state.last;
        state.waiting = Some(Waiting { ask, both, answer });
        self.asks.now.send_replace(Some((ask, message(ask))));
        answered
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.asks.state();
        state.taken = false;
        state.waiting = None;
        self.asks.now.send_replace(None);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use mphant_client::nearby::{AskError, Talk as Asker};
    use mphant_protocol::{DeviceKind, hex};
    use rustls::{ClientConfig, RootCertStore};
    use tokio::io::{DuplexStream, duplex};
    use tokio::task::JoinHandle;
    use tokio_rustls::client::TlsStream as Near;
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    use super::*;
    use crate::identity::Identity;

    /// Keys of the machines in these tests.
    const LAPTOP: [u8; 32] = [1; 32];
    const STUDIO: [u8; 32] = [2; 32];
    const MIDDLE: [u8; 32] = [3; 32];

    const INVITATION: &str = "mphant://pair/studio";

    /// The asked machine's side of asking.
    struct Studio {
        asks: Arc<Asks>,
        acceptor: TlsAcceptor,
        /// Whom it introduced to which of its devices.
        given: Arc<Mutex<Vec<(String, Introduced)>>>,
        home: PathBuf,
    }

    impl Studio {
        fn new(test: &str) -> Self {
            let home =
                std::env::temp_dir().join(format!("mphantd-ask-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let identity = Identity::load_or_create(&home).unwrap();
            Self {
                asks: Arc::new(Asks::new()),
                acceptor: TlsAcceptor::from(identity.server_config().unwrap()),
                given: Arc::default(),
                home,
            }
        }

        /// A stream from the machine with the key `asking`, served.
        fn reached(&self, asking: [u8; 32]) -> (DuplexStream, JoinHandle<Result<()>>) {
            let (near, far) = duplex(4096);
            let (asks, acceptor) = (self.asks.clone(), self.acceptor.clone());
            let given = self.given.clone();
            let served = tokio::spawn(async move {
                let far = timeout(HANDSHAKE_TIMEOUT, acceptor.accept(far)).await??;
                let invite = async |_: &str| Ok(INVITATION.to_owned());
                let introduce = |device: &str, back: Introduced| {
                    given.lock().unwrap().push((device.to_owned(), back));
                    Ok(())
                };
                asks.hear(far, asking, STUDIO, invite, introduce).await
            });
            (near, served)
        }

        /// The session of whoever reached it by `stream`. That each side has
        /// the other's right key is the port's to see to ([`crate::peer`]).
        async fn session(&self, stream: DuplexStream) -> Near<DuplexStream> {
            let stored = std::fs::read(self.home.join("identity.json")).unwrap();
            let stored: serde_json::Value = serde_json::from_slice(&stored).unwrap();
            let certificate = hex::decode(stored["certificate"].as_str().unwrap()).unwrap();
            let mut roots = RootCertStore::empty();
            roots.add(certificate.into()).unwrap();
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            TlsConnector::from(Arc::new(config))
                .connect("mphantd".try_into().unwrap(), stream)
                .await
                .unwrap()
        }

        async fn asked_by(&self, key: [u8; 32]) -> Result<Asker<DuplexStream>, AskError> {
            let (stream, _) = self.reached(key);
            ask(self.session(stream).await, key, STUDIO).await
        }

        /// The number on the card, and its id.
        async fn card(&self) -> (u64, String) {
            let mut now = self.asks.subscribe();
            let shown = now.wait_for(Option::is_some).await.unwrap().clone();
            let Some((ask, ServerMessage::Asks { number, name, .. })) = shown else {
                panic!("no card");
            };
            assert_eq!(name, "laptop");
            (ask, number)
        }

        async fn no_card(&self) {
            let mut now = self.asks.subscribe();
            now.wait_for(Option::is_none).await.unwrap();
        }
    }

    impl Drop for Studio {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    async fn ask(
        stream: Near<DuplexStream>,
        key: [u8; 32],
        to: [u8; 32],
    ) -> Result<Asker<DuplexStream>, AskError> {
        Asker::start(stream, key, to, hello("laptop\n", true)).await
    }

    fn hello(name: &str, both: bool) -> Asking {
        Asking::Hello {
            name: name.to_owned(),
            kind: DeviceKind::Computer,
            both,
            joins: true,
        }
    }

    fn back() -> Introduced {
        Introduced {
            machine: "laptop".into(),
            link: "mphant://pair/laptop".into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn allowed_one_way_it_gets_an_invitation_and_gives_none() {
        let studio = Studio::new("one-way");
        let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
        let (card, number) = studio.card().await;
        assert_eq!(laptop.digits(), number);

        studio
            .asks
            .answer(card, AskAnswer::Allow, "phone", None)
            .unwrap();
        let allowed = laptop.answered().await.unwrap();
        assert_eq!((&*allowed.link, allowed.both), (INVITATION, false));
        studio.no_card().await;
        assert!(
            studio
                .asks
                .answer(card, AskAnswer::Allow, "tablet", None)
                .is_err()
        );
        assert!(studio.given.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn allowed_both_ways_it_gives_an_invitation_too() {
        let studio = Studio::new("both-ways");
        let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
        let (card, _) = studio.card().await;
        studio
            .asks
            .answer(card, AskAnswer::AllowBoth, "studio", None)
            .unwrap();
        assert!(laptop.answered().await.unwrap().both);
        laptop.give_back(back()).await.unwrap();
        let given = studio.given.lock().unwrap();
        assert!(*given == [("studio".to_owned(), back())]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_machine_without_a_hub_cannot_be_allowed_both_ways() {
        let studio = Studio::new("no-hub");
        let (stream, _) = studio.reached(LAPTOP);
        let stream = studio.session(stream).await;
        let mut laptop = Asker::start(stream, LAPTOP, STUDIO, hello("laptop", false))
            .await
            .unwrap();
        let (card, _) = studio.card().await;
        assert!(
            studio
                .asks
                .answer(card, AskAnswer::AllowBoth, "studio", None)
                .is_err()
        );
        // It still asks.
        studio
            .asks
            .answer(card, AskAnswer::Allow, "studio", None)
            .unwrap();
        assert!(!laptop.answered().await.unwrap().both);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_key_is_not_heard_for_ten_minutes_and_another_is() {
        let studio = Studio::new("refused");
        let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
        let (card, _) = studio.card().await;
        studio
            .asks
            .answer(card, AskAnswer::Refuse, "studio", None)
            .unwrap();
        assert_eq!(laptop.answered().await.err(), Some(AskError::Refused));

        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Refused));
        assert!(studio.asks.subscribe().borrow().is_none());
        drop(studio.asked_by(MIDDLE).await.unwrap());
        studio.no_card().await;

        sleep(COUNTS_FOR).await;
        studio.asked_by(LAPTOP).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn somebody_with_ever_new_keys_is_shown_only_so_often() {
        let studio = Studio::new("flood");
        for n in 0..MOST_TRIES as u8 {
            let _asker = studio.asked_by([100 + n; 32]).await.unwrap();
            let (card, _) = studio.card().await;
            studio
                .asks
                .answer(card, AskAnswer::Refuse, "studio", None)
                .unwrap();
            studio.no_card().await;
        }
        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Busy));
        sleep(COUNTS_FOR).await;
        studio.asked_by(LAPTOP).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_answers_and_it_may_ask_again() {
        let studio = Studio::new("timed-out");
        let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
        let (card, _) = studio.card().await;
        let asked = Instant::now();
        assert_eq!(laptop.answered().await.err(), Some(AskError::TimedOut));
        assert_eq!(asked.elapsed().as_secs(), PATIENCE.as_secs());
        assert!(
            studio
                .asks
                .answer(card, AskAnswer::Allow, "studio", None)
                .is_err()
        );
        studio.asked_by(LAPTOP).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn one_asks_at_a_time_until_it_gives_up() {
        let studio = Studio::new("twice");
        let laptop = studio.asked_by(LAPTOP).await.unwrap();
        let (card, _) = studio.card().await;
        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Busy));
        assert_eq!(studio.asked_by(MIDDLE).await.err(), Some(AskError::Busy));

        drop(laptop);
        studio.no_card().await;
        assert!(
            studio
                .asks
                .answer(card, AskAnswer::Allow, "studio", None)
                .is_err()
        );
        studio.asked_by(MIDDLE).await.unwrap();
        assert_ne!(studio.card().await.0, card);
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_says_nothing_is_dropped_and_holds_up_nobody() {
        let studio = Studio::new("silent");
        let (_silent, served) = studio.reached(MIDDLE);
        studio.asked_by(LAPTOP).await.unwrap();
        assert!(served.await.unwrap().is_err());
    }

    /// Somebody in between who holds the laptop's digits and asks the studio
    /// until it happens to show the same: every look at the digits counts,
    /// though they hang up before anybody could answer.
    #[tokio::test(start_paused = true)]
    async fn digits_cannot_be_had_again_and_again_by_hanging_up() {
        let studio = Studio::new("grinding");
        let begun = Instant::now();
        let mut looks = Vec::new();
        while begun.elapsed() < PATIENCE * 2 {
            let key = [begun.elapsed().as_millis() as u8; 32];
            if let Ok(asker) = studio.asked_by(key).await {
                looks.push(Instant::now());
                drop(asker);
            }
            sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(looks.len(), MOST_TRIES);
        for pair in looks.windows(2) {
            assert!(pair[1] - pair[0] >= BETWEEN);
        }
        // Whoever really wants in has to wait for the first to be over.
        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Busy));
        sleep(COUNTS_FOR).await;
        studio.asked_by(LAPTOP).await.unwrap();
    }

    /// Somebody who takes the turn, and leaves it at that.
    #[tokio::test(start_paused = true)]
    async fn the_turn_is_neither_free_nor_long() {
        let studio = Studio::new("stalling");
        for n in 0..MOST_TRIES as u8 {
            let (near, served) = studio.reached([100 + n; 32]);
            let mut stream = studio.session(near).await;
            let hello = Asking::Hello {
                name: "laptop".into(),
                kind: DeviceKind::Computer,
                both: false,
                joins: false,
            };
            send(&mut stream, &hello).await.unwrap();
            let commitment = receive::<Asked>(&mut stream).await.unwrap();
            assert!(matches!(commitment, Asked::Commitment { .. }));
            let has_turn = Instant::now();
            assert!(served.await.unwrap().is_err());
            assert!(has_turn.elapsed() <= Duration::from_millis(2010));
        }
        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Busy));
    }

    #[tokio::test(start_paused = true)]
    async fn requests_nobody_answers_count_and_allowed_ones_do_not() {
        let studio = Studio::new("counting");
        for _ in 0..MOST_TRIES + 2 {
            let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
            let (card, _) = studio.card().await;
            studio
                .asks
                .answer(card, AskAnswer::Allow, "studio", None)
                .unwrap();
            assert!(laptop.answered().await.is_ok());
            studio.no_card().await;
        }
        for _ in 0..MOST_TRIES {
            let mut laptop = studio.asked_by(LAPTOP).await.unwrap();
            assert_eq!(laptop.answered().await.err(), Some(AskError::TimedOut));
        }
        assert_eq!(studio.asked_by(LAPTOP).await.err(), Some(AskError::Busy));
    }

    /// Somebody who is "studio" to the laptop and "laptop" to the studio, and
    /// passes on what each user answers.
    #[tokio::test(start_paused = true)]
    async fn somebody_in_between_shows_each_side_other_digits() {
        let studio = Studio::new("middle");
        let middle = Studio::new("middle-self");
        // Twice the same digits by chance is one in a million million.
        let mut same = 0;
        for _ in 0..2 {
            let laptop = middle.asked_by(LAPTOP).await.unwrap();
            let towards_studio = studio.asked_by(MIDDLE).await.unwrap();
            let (_, on_studio) = studio.card().await;
            assert_eq!(towards_studio.digits(), on_studio);
            same += usize::from(laptop.digits() == on_studio);
            drop((laptop, towards_studio));
            studio.no_card().await;
            middle.no_card().await;
        }
        assert!(same < 2);
    }

    /// With the machines' keys passed off as right, two TLS sessions still are
    /// not one.
    #[tokio::test(start_paused = true)]
    async fn the_digits_stand_for_the_session_and_not_only_for_the_keys() {
        let studio = Studio::new("session");
        let middle = Studio::new("session-self");
        let mut same = 0;
        for _ in 0..2 {
            let laptop = middle.asked_by(LAPTOP).await.unwrap();
            let towards_studio = studio.asked_by(LAPTOP).await.unwrap();
            same += usize::from(laptop.digits() == towards_studio.digits());
            drop((laptop, towards_studio));
            studio.no_card().await;
            middle.no_card().await;
        }
        assert!(same < 2);
    }

    /// Somebody who changes their nonce after they saw the other's.
    #[tokio::test(start_paused = true)]
    async fn a_commitment_that_does_not_open_is_found_out() {
        let studio = Studio::new("commitment");
        let (near, far) = duplex(4096);
        let cheat = async {
            let mut stream = studio.acceptor.accept(far).await.unwrap();
            let _: Asking = receive(&mut stream).await.unwrap();
            let commitment = [9; 32];
            send(&mut stream, &Asked::Commitment { commitment })
                .await
                .unwrap();
            let _: Asking = receive(&mut stream).await.unwrap();
            send(&mut stream, &Asked::Nonce { nonce: [7; 32] })
                .await
                .unwrap();
        };
        let asking = async { ask(studio.session(near).await, LAPTOP, STUDIO).await };
        let (asked, ()) = tokio::join!(asking, cheat);
        assert_eq!(asked.err(), Some(AskError::Untrusted));
    }
}
