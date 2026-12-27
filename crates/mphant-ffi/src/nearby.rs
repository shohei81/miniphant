//! Machines on the same network: finding those that are visible, and asking
//! one to let this computer in.
//!
//! What an app does, once the user picked a machine: [`Nearby::ask`], then
//! show [`Asking::number`] while [`Asking::answered`] waits for the other
//! machine's user. Once he allowed it and the user here said that both show
//! the same number, [`Asking::accept`] gets the login. Before that anybody
//! may have answered in the machine's place.

use std::fmt;
use std::sync::{Arc, Mutex};

use mphant_client::nearby::{self, Found, Reach};
use mphant_protocol::{DeviceKind, hex};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::desk::DeskNearby;
use crate::device::{Device, Enrolled};
use crate::hub::Hub;
use crate::{RUNTIME, background};

/// `MPHANT_NEARBY_PORT`, as `mphd` has it: for trying an app out, whose
/// machines are then this one alone. Nothing it does reaches the network.
pub(crate) fn port() -> Option<String> {
    std::env::var("MPHANT_NEARBY_PORT").ok()
}

/// Implemented by the app. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait NearbyListener: Send + Sync {
    /// The machines that are visible now, by name. This one is among them
    /// when its hub is visible: leave out the one
    /// [`crate::HubObserver::visible`] named, and the machines the app has
    /// ([`crate::login_machine_id`]).
    fn changed(&self, machines: Vec<DeskNearby>);
}

struct Listener {
    found: Arc<Mutex<Vec<Found>>>,
    listener: Arc<dyn NearbyListener>,
}

impl nearby::NearbyListener for Listener {
    fn changed(&self, machines: Vec<Found>) {
        let shown = machines
            .iter()
            .map(|machine| DeskNearby {
                peer: hex::encode(&machine.id),
                name: machine.name.clone(),
                version: machine.version.clone(),
            })
            .collect();
        *self.found.lock().expect("found lock") = machines;
        self.listener.changed(shown);
    }
}

/// Looks for visible machines on the local network until released.
#[derive(uniffi::Object)]
pub struct Nearby {
    found: Arc<Mutex<Vec<Found>>>,
    _looking: nearby::Nearby,
}

#[uniffi::export]
impl Nearby {
    /// Starts looking. The first time macOS asks the user whether the app may
    /// use the local network; without that nothing is ever found, and nothing
    /// says so.
    #[uniffi::constructor]
    pub fn look(listener: Arc<dyn NearbyListener>) -> Result<Arc<Self>, AskError> {
        let _runtime = RUNTIME.enter();
        let found = Arc::<Mutex<Vec<Found>>>::default();
        let listener = Listener {
            found: found.clone(),
            listener,
        };
        let reach = match port() {
            None => Reach::Network,
            Some(port) => Reach::Machine {
                port: port.parse().map_err(|_| AskError::Unreachable {
                    reason: "MPHANT_NEARBY_PORT is not a port".into(),
                })?,
            },
        };
        let looking = nearby::Nearby::look_on(reach, Arc::new(listener))
            .map_err(|reason| AskError::Unreachable { reason })?;
        Ok(Arc::new(Self {
            found,
            _looking: looking,
        }))
    }

    /// The addresses of the machine `peer` ([`DeskNearby::peer`]); none once
    /// it is not visible any more.
    pub fn addresses(&self, peer: String) -> Vec<String> {
        let machine = self.machine(&peer);
        let addrs = machine.into_iter().flat_map(|machine| machine.addrs);
        addrs.map(|addr| addr.ip().to_string()).collect()
    }

    /// Asks the machine `peer` ([`DeskNearby::peer`]) to let this computer
    /// in, under the name `name`. `own` is the hub on this computer, when the
    /// app controls one: then the other machine's user can let both in to
    /// each other. Comes back once the other machine shows the number.
    pub async fn ask(
        &self,
        peer: String,
        device: Arc<Device>,
        name: String,
        own: Option<Arc<Hub>>,
    ) -> Result<Arc<Asking>, AskError> {
        let machine = self.machine(&peer).ok_or_else(|| AskError::Unreachable {
            reason: "it is not visible any more".into(),
        })?;
        let device = device.0.clone();
        let both = own.is_some();
        let asking = background(async move {
            nearby::ask(&device, &machine, name, DeviceKind::Computer, both).await
        })
        .await?;
        Ok(Arc::new(Asking {
            number: asking.digits().to_owned(),
            own,
            asking: Arc::new(AsyncMutex::new(Some(asking))),
            withdrawn: watch::Sender::new(false),
        }))
    }
}

impl Nearby {
    fn machine(&self, peer: &str) -> Option<Found> {
        let found = self.found.lock().expect("found lock");
        found.iter().find(|m| hex::encode(&m.id) == peer).cloned()
    }
}

/// Why a machine did not let this computer in. Branch on the variant; the
/// `Display` text is English.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum AskError {
    /// It does not answer, or is not visible any more.
    Unreachable { reason: String },
    /// Another machine is asking there: try again in a minute.
    Busy,
    /// Its user said no, now or a short while ago.
    Refused,
    /// Nobody answered there.
    TimedOut,
    /// It did not answer as Miniphant does: somebody may be in between.
    Untrusted,
    /// [`Asking::withdraw`] was called.
    Withdrawn,
}

impl From<nearby::AskError> for AskError {
    fn from(error: nearby::AskError) -> Self {
        use nearby::AskError as E;
        match error {
            E::Unreachable(reason) => Self::Unreachable { reason },
            E::Busy => Self::Busy,
            E::Refused => Self::Refused,
            E::TimedOut => Self::TimedOut,
            E::Untrusted => Self::Untrusted,
        }
    }
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use nearby::AskError as E;
        match self {
            Self::Unreachable { reason } => E::Unreachable(reason.clone()).fmt(f),
            Self::Busy => E::Busy.fmt(f),
            Self::Refused => E::Refused.fmt(f),
            Self::TimedOut => E::TimedOut.fmt(f),
            Self::Untrusted => E::Untrusted.fmt(f),
            Self::Withdrawn => f.write_str("this computer asks no more"),
        }
    }
}

impl std::error::Error for AskError {}

/// A machine that let this computer in.
#[derive(Clone, uniffi::Record)]
pub struct LetIn {
    pub enrolled: Enrolled,
    /// It was let in here too.
    pub both: bool,
    /// Why it was not, though its user wanted that.
    pub problem: Option<String>,
}

/// A request to be let in, under way.
#[derive(uniffi::Object)]
pub struct Asking {
    number: String,
    own: Option<Arc<Hub>>,
    asking: Arc<AsyncMutex<Option<nearby::Asking>>>,
    withdrawn: watch::Sender<bool>,
}

#[uniffi::export]
impl Asking {
    /// The six digits both machines show, to be shown in two groups of
    /// three.
    pub fn number(&self) -> String {
        self.number.clone()
    }

    /// Waits until the other machine's user allowed it, and says whether that
    /// machine wants to be let in here too: the user here is told so and has
    /// the choice. Nothing is kept or given yet: that is for
    /// [`accept`](Self::accept), once he said that the other machine shows
    /// the same number.
    pub async fn answered(&self) -> Result<bool, AskError> {
        let asking = self.asking.clone();
        self.unless_withdrawn(async move {
            let mut asking = asking.lock().await;
            let asking = asking.as_mut().ok_or(AskError::Withdrawn)?;
            Ok(asking.answered().await?)
        })
        .await
    }

    /// Once [`answered`](Self::answered) came back: whether the other machine's
    /// user says that this computer is their own, for
    /// [`accept_own`](Self::accept_own).
    pub async fn is_own(&self) -> bool {
        let asking = self.asking.lock().await;
        asking.as_ref().is_some_and(nearby::Asking::is_own)
    }

    /// The user here says so, too, and that the other machine shows the same
    /// number: takes the login. [`crate::CircleSink::asks_to_join`] asks before
    /// the devices of both are one, once the app is connected there.
    pub async fn accept_own(&self) -> Result<Enrolled, AskError> {
        let asking = self.asking.clone();
        self.unless_withdrawn(async move {
            let asking = asking.lock().await.take().ok_or(AskError::Withdrawn)?;
            Ok(asking.accept_own().await?.into())
        })
        .await
    }

    /// Takes the login. With `both` the other machine is let in here too, which
    /// gives it control of this computer: only when
    /// [`answered`](Self::answered) said it wants that, and the user here
    /// chose it.
    pub async fn accept(&self, both: bool) -> Result<LetIn, AskError> {
        let (asking, own) = (self.asking.clone(), self.own.clone());
        self.unless_withdrawn(async move {
            let asking = asking.lock().await.take().ok_or(AskError::Withdrawn)?;
            let let_in = asking
                .accept(own.as_ref().map(|hub| &*hub.client), both)
                .await?;
            Ok(LetIn {
                enrolled: let_in.enrolled.into(),
                both: matches!(let_in.back, Some(Ok(()))),
                problem: let_in.back.and_then(Result::err),
            })
        })
        .await
    }

    /// Asks no more: the card on the other machine goes away. What waits here
    /// ends with [`AskError::Withdrawn`].
    pub fn withdraw(&self) {
        self.withdrawn.send_replace(true);
        let asking = self.asking.clone();
        RUNTIME.spawn(async move { asking.lock().await.take() });
    }
}

impl Asking {
    async fn unless_withdrawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, AskError>> + Send + 'static,
    ) -> Result<T, AskError> {
        let mut withdrawn = self.withdrawn.subscribe();
        background(async move {
            tokio::select! {
                done = work => done,
                _ = withdrawn.wait_for(|&withdrawn| withdrawn) => Err(AskError::Withdrawn),
            }
        })
        .await
    }
}
