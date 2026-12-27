//! The devices paired with a machine: inviting one, handing it the user's
//! other machines, changing and removing them, and letting in a machine that
//! asks.

use std::sync::Arc;

use mphant_client::introduce::introduce;
use mphant_client::{Client, WantsIn};
use mphant_protocol::{AskAnswer, DeviceInfo, DeviceKind, Introduced};

use crate::background;
use crate::hub::{Hub, HubError, reply};

/// A device paired with a machine.
#[uniffi::remote(Record)]
pub struct DeviceInfo {
    /// Unique on its machine.
    pub name: String,
    pub kind: DeviceKind,
    /// Its system as it said when it was paired, e.g. `iOS 26.2`.
    pub platform: Option<String>,
    /// Whether it may do more than watch and read.
    pub control: bool,
    /// When it was last connected, in seconds since the Unix epoch; absent
    /// when it never was.
    pub last_seen: Option<u64>,
    /// It is connected now.
    pub connected: bool,
    /// It is this one.
    pub this: bool,
    /// The same for one device on every machine it is paired with. Absent for
    /// one that has no key, as it came over SSH or runs there.
    pub id: Option<String>,
    /// The hub on the device's own computer, by its
    /// [`crate::device::login_machine_id`], as the device says
    /// ([`crate::Device::set_machine`]).
    pub machine: Option<String>,
}

pub type DeviceInvited = mphant_client::Invited;

/// An invitation for one device, from [`Hub::invite`].
#[uniffi::remote(Record)]
pub struct DeviceInvited {
    /// Names it in [`Hub::close_invite`] and [`DeviceAdded::ticket`].
    pub ticket: u64,
    /// What the code holds, or the other device's user pastes. Whoever has it
    /// is let in, once.
    pub link: String,
    /// When it is out of date, in seconds since the Unix epoch.
    pub until: u64,
}

pub type DeviceAdded = mphant_client::DeviceAdded;

/// A device was paired with the machine, or paired anew.
#[uniffi::remote(Record)]
pub struct DeviceAdded {
    /// Its [`DeviceInfo::name`].
    pub name: String,
    pub kind: DeviceKind,
    /// The invitation it used, if it used one.
    pub ticket: Option<u64>,
}

/// An invitation to another machine, for [`crate::Device::enroll_with_all`].
#[uniffi::remote(Record)]
pub struct Introduced {
    /// What that machine is called.
    pub machine: String,
    pub link: String,
}

/// Another machine that asks to be let in to this hub's.
#[uniffi::remote(Record)]
pub struct WantsIn {
    /// For [`Hub::answer_ask`].
    pub ask: u64,
    /// What it calls itself. Nothing proves it but the number.
    pub name: String,
    pub kind: DeviceKind,
    /// Six digits, to be shown in two groups of three. The machine is the one
    /// it says it is only if its screen shows the same.
    pub number: String,
    /// It can let the hub's machine in too: [`AskAnswer::AllowBoth`] is
    /// offered.
    pub both: bool,
    /// It can be one of the user's devices, and this app is on the machine it
    /// asks: [`crate::Circle::lets_in`] is offered.
    #[uniffi(default = false)]
    pub joins: bool,
}

/// What the user says to a machine that asks to be let in.
#[uniffi::remote(Enum)]
pub enum AskAnswer {
    /// It is not heard again for ten minutes.
    Refuse,
    /// It gets control of the hub's machine.
    Allow,
    /// And the hub's machine of it; only with [`WantsIn::both`].
    AllowBoth,
}

#[uniffi::export]
impl Hub {
    /// Has the machine let one more device in, for ten minutes: show the link
    /// as a code. [`crate::HubObserver::device_added`] says when it was used.
    /// Without `control` the device may only watch and read.
    pub async fn invite(&self, control: bool) -> Result<DeviceInvited, HubError> {
        reply(self.client.invite(control).await)
    }

    /// Takes an invitation back, e.g. because its code is not on show any
    /// more.
    pub async fn close_invite(&self, ticket: u64) -> Result<(), HubError> {
        reply(self.client.close_invite(ticket).await)
    }

    /// Hands the device that came with the code `ticket` of this app
    /// ([`DeviceAdded::ticket`]) invitations to `others`, the user's other
    /// machines that this app controls, with the same `control` as here.
    /// Only once the user saw which device came and said so: whoever read the
    /// code gets them. Comes back within half a minute or so, and says for
    /// each of `others`, in their order, whether the device has it now.
    pub async fn introduce(
        &self,
        ticket: u64,
        control: bool,
        others: Vec<Arc<Self>>,
    ) -> Result<Vec<bool>, HubError> {
        let here = self.client.clone();
        // Waits with a timer, which only the library's own runtime has.
        let introduced = background(async move {
            let others: Vec<(String, &Client)> = others
                .iter()
                .map(|hub| (hub.machine_name(), &*hub.client))
                .collect();
            introduce(&here, ticket, control, &others).await
        });
        reply(introduced.await)
    }

    /// The devices paired with the machine.
    pub async fn devices(&self) -> Result<Vec<DeviceInfo>, HubError> {
        reply(self.client.devices().await)
    }

    /// Gives a device another name, and returns all of them.
    pub async fn rename_device(
        &self,
        from: String,
        to: String,
    ) -> Result<Vec<DeviceInfo>, HubError> {
        reply(self.client.rename_device(from, to).await)
    }

    /// Ends a device's pairing and its connections, which may be this one, and
    /// returns those that are left.
    pub async fn revoke_device(&self, name: String) -> Result<Vec<DeviceInfo>, HubError> {
        reply(self.client.revoke_device(name).await)
    }

    /// Answers the machine that asks to be let in
    /// ([`crate::HubObserver::asked`]). Refused when it does not ask any more.
    pub async fn answer_ask(&self, ask: u64, answer: AskAnswer) -> Result<(), HubError> {
        reply(self.client.answer_ask(ask, answer).await)
    }

    /// Lets other machines on the local network see this one, or no longer,
    /// for as long as the app runs. Only for the hub on the app's own
    /// computer. [`crate::HubObserver::visible`] says when it is.
    pub fn set_visible(&self, on: bool) {
        self.client.set_visible(on);
    }
}
