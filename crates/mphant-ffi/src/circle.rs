//! The user's devices and machines: added once, on any one of the devices, and
//! there on all; removed once, and gone from all.
//!
//! An app makes one [`Circle`] when it starts, before it connects anywhere, and
//! hands it every [`Hub`] it connects ([`Circle::attach`]). Everything else is
//! done by itself or because the user said so.

use std::sync::Arc;

use mphant_client::circle::{self, CircleSink as Sink};
use mphant_protocol::DeviceKind;
use mphant_protocol::circle::{Fingerprint, Id};

use crate::device::{Device, Enrolled};
use crate::hub::{Hub, HubError, reply};
use crate::{RUNTIME, background};

/// This device, as the user's others are to see it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OwnDevice {
    /// E.g. `Shohei's iPhone`.
    pub name: String,
    pub kind: DeviceKind,
    /// The hub on this computer, by its [`crate::login_machine_id`]; none on
    /// phones and where no hub runs.
    #[uniffi(default = None)]
    pub machine: Option<String>,
}

impl From<OwnDevice> for circle::OwnDevice {
    fn from(own: OwnDevice) -> Self {
        Self {
            name: own.name,
            kind: own.kind,
            hub: own.machine.and_then(|id| id.parse().ok()),
        }
    }
}

/// One of the user's devices.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CircleDevice {
    /// For [`Circle::goes_with`] and [`Circle::remove_device`].
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    /// It is this one.
    pub this: bool,
    /// The one that let it in, if that is known.
    pub let_in_by: Option<String>,
    /// When, in seconds since the Unix epoch.
    pub since: Option<u64>,
    /// The machine it runs on, by its [`crate::login_machine_id`].
    pub machine: Option<String>,
    /// Its [`mphant_protocol::DeviceInfo::id`] on every machine: there stands
    /// when it was last connected.
    pub info_id: String,
}

impl From<circle::CircleDevice> for CircleDevice {
    fn from(device: circle::CircleDevice) -> Self {
        Self {
            id: device.id.to_string(),
            name: device.name,
            kind: device.kind,
            this: device.this,
            let_in_by: device.let_in_by,
            since: device.since,
            machine: device.hub.map(|hub| hub.to_string()),
            info_id: device.info_id,
        }
    }
}

/// One of the user's machines.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CircleMachine {
    /// Its [`crate::login_machine_id`].
    pub machine_id: String,
    pub name: String,
    /// The device that shares it.
    pub shared_by: Option<String>,
    /// This device has a login for it. Without one it comes by itself, unless
    /// the user took it off this device.
    pub has_login: bool,
}

impl From<circle::CircleMachine> for CircleMachine {
    fn from(machine: circle::CircleMachine) -> Self {
        Self {
            machine_id: machine.hub.to_string(),
            name: machine.name,
            shared_by: machine.shared_by,
            has_login: machine.has_login,
        }
    }
}

/// To whom a machine would be given.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Sharing {
    pub others: Vec<CircleDevice>,
    /// Nobody asked the user yet whether these are their devices: do so with
    /// this, naming all.
    pub first: bool,
}

/// A device that came with a code of this app: *Is it yours?*
#[derive(Debug, Clone, uniffi::Record)]
pub struct Newcomer {
    /// What it calls itself. This is proven, unlike the names a machine tells.
    pub name: String,
    pub kind: DeviceKind,
    /// The machines it would get, by name.
    pub machines: Vec<String>,
}

/// Whether to join the user's devices with those of another.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Joining {
    /// For [`Circle::join`] and [`Circle::decline`].
    pub number: u64,
    /// The machine the code was for, by its [`crate::login_machine_id`]: this
    /// device has it either way.
    pub machine_id: String,
    /// The device whose code it was.
    pub from: String,
    /// The user's other devices as that one knows them, and the machines this
    /// device gets.
    pub devices: Vec<String>,
    pub machines: Vec<String>,
    /// This device's others, and the machines all of theirs get.
    pub our_devices: Vec<String>,
    pub our_machines: Vec<String>,
}

/// Implemented by the app. Called on a background thread; hop to the UI thread
/// and return quickly.
#[uniffi::export(with_foreign)]
pub trait CircleSink: Send + Sync {
    /// Keep this in place of what was there, in the platform's secure storage
    /// beside the logins: it holds a key. For [`Circle::new`].
    fn save(&self, state: String);
    /// [`Circle::devices`], [`Circle::machines`] or [`Circle::sharing`] say
    /// something else now.
    fn changed(&self);
    /// `by`, another of the user's devices, shares this machine: keep the login
    /// and connect, in place of one there may be for the same machine. Tell the
    /// user of it.
    fn came(&self, machine: Enrolled, by: Option<String>);
    /// These machines, by their [`crate::login_machine_id`], are none of the
    /// user's any more, or no more this device's: drop them with their logins.
    fn gone(&self, machine_ids: Vec<String>);
    /// This device is none of the user's others any more, as `by` removed it.
    /// Say so. The machines it had through them are told of with
    /// [`gone`](Self::gone).
    fn removed(&self, by: Option<String>);
    /// This machine alone lets this device in no more, as `by` removed it
    /// there. Say so, and what to do: `mphd distrust` on that machine, or
    /// [`Circle::start_over`] when it is this one, and add it again.
    fn shut_out(&self, machine_id: String, by: Option<String>);
    /// Ask the user, with every device named, and answer with
    /// [`Circle::join`] or [`Circle::decline`].
    fn asks_to_join(&self, join: Joining);
}

struct Bridge(Arc<dyn CircleSink>);

impl Sink for Bridge {
    fn save(&self, state: String) {
        self.0.save(state);
    }

    fn changed(&self) {
        self.0.changed();
    }

    fn came(&self, machine: mphant_client::Enrolled, by: Option<String>) {
        self.0.came(machine.into(), by);
    }

    fn gone(&self, hubs: Vec<Fingerprint>) {
        self.0
            .gone(hubs.iter().map(Fingerprint::to_string).collect());
    }

    fn removed(&self, by: Option<String>) {
        self.0.removed(by);
    }

    fn shut_out(&self, hub: Fingerprint, by: Option<String>) {
        self.0.shut_out(hub.to_string(), by);
    }

    fn asks_to_join(&self, join: circle::Joining) {
        self.0.asks_to_join(Joining {
            number: join.number,
            machine_id: join.hub.to_string(),
            from: join.from,
            devices: join.devices,
            machines: join.machines,
            our_devices: join.our_devices,
            our_machines: join.our_machines,
        });
    }
}

/// The user's devices as this one knows them. One for the whole app.
#[derive(uniffi::Object)]
pub struct Circle(Arc<circle::Circle>);

#[uniffi::export]
impl Circle {
    /// `saved` is what [`CircleSink::save`] gave last, `machine_ids` the
    /// machines the app has a login for ([`crate::login_machine_id`]).
    #[uniffi::constructor]
    pub fn new(
        device: Arc<Device>,
        own: OwnDevice,
        saved: Option<String>,
        machine_ids: Vec<String>,
        sink: Arc<dyn CircleSink>,
    ) -> Arc<Self> {
        let _runtime = RUNTIME.enter();
        let logins = machine_ids.iter().filter_map(|id| id.parse().ok());
        let sink = Arc::new(Bridge(sink));
        let device = device.0.clone();
        let circle = circle::Circle::new(device, own.into(), saved.as_deref(), logins, sink);
        Arc::new(Self(Arc::new(circle)))
    }

    /// This device has another name now, or another hub runs on it.
    pub fn set_own(&self, own: OwnDevice) {
        self.0.set_own(own.into());
    }

    /// Keeps the user's devices in step with this machine from now on. For every
    /// machine the app connects to, right after [`Hub::connect`], this
    /// computer's own too.
    pub fn attach(&self, hub: Arc<Hub>) {
        self.0.attach(&hub.client);
    }

    /// The user's devices, also those that are away, this one first. Empty until
    /// the first joined.
    pub fn devices(&self) -> Vec<CircleDevice> {
        self.0.devices().into_iter().map(Into::into).collect()
    }

    /// The machines all of them have.
    pub fn machines(&self) -> Vec<CircleMachine> {
        self.0.machines().into_iter().map(Into::into).collect()
    }

    /// To whom the machine can be given, for the question after it was added
    /// and the button on its page. None when all have it, this device cannot
    /// give it, or the user has no other device.
    pub fn sharing(&self, machine_id: String) -> Option<Sharing> {
        let sharing = self.0.sharing(machine_id.parse().ok()?)?;
        Some(Sharing {
            others: sharing.others.into_iter().map(Into::into).collect(),
            first: sharing.first,
        })
    }

    /// Gives the machine to the user's other devices, now and later.
    pub async fn share(&self, machine_id: String) -> Result<(), HubError> {
        let circle = self.0.clone();
        reply(
            background(async move {
                match machine_id.parse() {
                    Ok(hub) => circle.share(hub).await,
                    Err(()) => Ok(Err("this is no machine".into())),
                }
            })
            .await,
        )
    }

    /// The user keeps the machine to this device: it is not given to others when
    /// the next one joins, until [`share`](Self::share).
    pub fn keep_here(&self, machine_id: String) {
        if let Ok(hub) = machine_id.parse() {
            self.0.keep_here(hub);
        }
    }

    /// To be called for every [`crate::HubObserver::device_added`] with a
    /// ticket of this app: whether to ask *Is it yours?*, and then
    /// [`joins`](Self::joins). None when there is nothing to ask: it may only
    /// watch, is of an earlier version, or is one of the user's already and gets
    /// what it lacks by itself.
    pub fn asks(&self, hub: Arc<Hub>, ticket: u64) -> Option<Newcomer> {
        let newcomer = self.0.asks(&hub.client, ticket)?;
        Some(Newcomer {
            name: newcomer.name,
            kind: newcomer.kind,
            machines: newcomer.machines,
        })
    }

    /// The user says that the device that used the code `ticket` is theirs.
    pub async fn joins(&self, hub: Arc<Hub>, ticket: u64) -> Result<(), HubError> {
        let circle = self.0.clone();
        reply(background(async move { circle.joins(&hub.client, ticket).await }).await)
    }

    /// The user says that the machine nearby that asks at this computer
    /// ([`crate::WantsIn::joins`]) is theirs: in place of
    /// [`Hub::answer_ask`]. `hub` is the one on this computer.
    pub async fn lets_in(&self, hub: Arc<Hub>, ask: u64) -> Result<(), HubError> {
        let circle = self.0.clone();
        reply(background(async move { circle.lets_in(&hub.client, ask).await }).await)
    }

    /// Joins the devices of the other: [`Joining::number`].
    pub fn join(&self, number: u64) {
        self.0.join(number);
    }

    pub fn decline(&self, number: u64) {
        self.0.decline(number);
    }

    /// The devices that came in through this one alone, the newest first: they
    /// go with it, but for those the user keeps.
    pub fn goes_with(&self, device_id: String) -> Vec<CircleDevice> {
        let Ok(id) = device_id.parse() else {
            return Vec::new();
        };
        self.0.goes_with(id).into_iter().map(Into::into).collect()
    }

    /// Removes a device from every machine, with those that go with it but for
    /// `keep`; with `its_machine` the machine it runs on, too. Fails when the
    /// device is one of them still: the user has to know.
    pub fn remove_device(
        &self,
        device_id: String,
        keep: Vec<String>,
        its_machine: bool,
    ) -> Result<(), HubError> {
        let keep: Vec<Id> = keep.iter().filter_map(|id| id.parse().ok()).collect();
        let removed = match device_id.parse() {
            Ok(id) => self.0.remove_device(id, &keep, its_machine),
            Err(()) => Err("this is no device".into()),
        };
        removed.map_err(|message| HubError::Refused { message })
    }

    /// Takes the machine from all of the user's devices.
    pub fn remove_machine(&self, machine_id: String) {
        if let Ok(hub) = machine_id.parse() {
            self.0.remove_machine(hub);
        }
    }

    /// The user took the machine off this device alone: it does not come back by
    /// itself. To be called whenever the app drops a machine on its user's word.
    pub fn forget_machine(&self, machine_id: String) {
        if let Ok(hub) = machine_id.parse() {
            self.0.forget(hub);
        }
    }

    /// This device is none of the user's others any more. The machines it had
    /// through them are told of with [`CircleSink::gone`].
    pub async fn leave(&self) {
        let circle = self.0.clone();
        let left = background(async move {
            circle.leave().await;
            Ok::<_, std::convert::Infallible>(())
        });
        let Ok(()) = left.await;
    }

    /// For [`CircleSink::shut_out`] at the machine this app runs on: its hub
    /// trusts nobody of the user's any more, and then this device and its others
    /// again.
    pub async fn start_over(&self, hub: Arc<Hub>) -> Result<(), HubError> {
        let circle = self.0.clone();
        reply(background(async move { circle.start_over(&hub.client).await }).await)
    }
}
