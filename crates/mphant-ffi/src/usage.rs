//! What is left of each account's limits and what is paid by use, on all
//! machines together.

use mphant_client::usage::{
    MachineUsage, Quota, QuotaExtra, QuotaWindow, Spent, SpentSum, UsageAnswer, UsageOverview,
    UsageSeen,
};
use mphant_protocol::{
    EngineUsage, ExtraKind, UsageAccount, UsageExtra, UsageReading, UsageSpent, UsageSum,
    UsageWindow,
};

use crate::hub::{Hub, HubError, reply};

#[uniffi::export]
impl Hub {
    /// How much of the limits on the machine is used, as the harnesses last
    /// recorded it, and what is paid by use there. Nothing is asked of a
    /// provider. `zone` is the device's time zone, e.g. `Asia/Tokyo`, by which
    /// today and this month began. For [`usage_overview`], with those of the
    /// other machines.
    pub async fn usage_answer(&self, zone: Option<String>) -> Result<UsageAnswer, HubError> {
        reply(self.client.usage(zone).await)
    }
}

/// One entry for each account's limits and for each provider paid by use, from
/// the last answer of every machine, in whatever order. `now` in seconds since
/// the Unix epoch: windows that ended since an answer came are unused again, so
/// ask anew each minute also without a new answer.
#[uniffi::export]
pub fn usage_overview(machines: Vec<MachineUsage>, now: u64) -> UsageOverview {
    mphant_client::usage::overview(&machines, now)
}

/// The last answer of one machine.
#[uniffi::remote(Record)]
pub struct MachineUsage {
    /// What the app knows the machine by; [`UsageSeen::machine`] says it again.
    pub machine: String,
    pub answer: UsageAnswer,
    /// Seconds since the Unix epoch when it came.
    pub received_at: u64,
}

/// What one hub knows. Only [`usage_overview`] needs to look into it.
#[uniffi::remote(Record)]
pub struct UsageAnswer {
    /// Without an account; an older hub has only these.
    #[uniffi(default = [])]
    pub engines: Vec<EngineUsage>,
    #[uniffi(default = [])]
    pub readings: Vec<UsageReading>,
    #[uniffi(default = [])]
    pub spent: Vec<UsageSpent>,
}

#[uniffi::remote(Record)]
pub struct UsageOverview {
    /// One for each account: Claude's, Codex's, then the others by name.
    pub quotas: Vec<Quota>,
    /// One for each provider that is paid by use, in the same order.
    pub spent: Vec<Spent>,
}

/// The limits of one account at one provider.
#[uniffi::remote(Record)]
pub struct Quota {
    /// Tells it from the others of an overview, and stays the same in the next.
    pub id: String,
    /// E.g. `anthropic`, `openai`.
    pub provider: String,
    /// What people call it: `Claude`, `Codex`, …
    pub name: String,
    /// The harness whose mark stands for it ([`crate::agent_icon`]).
    pub mark: String,
    /// Which account, only when the overview has several of the provider and
    /// this one is known: the e-mail address, with the organization when that
    /// alone does not tell them apart.
    #[uniffi(default = None)]
    pub account: Option<String>,
    /// E.g. `Max 5x`.
    #[uniffi(default = None)]
    pub plan: Option<String>,
    /// Those that count all models first, the shortest first.
    pub windows: Vec<QuotaWindow>,
    /// Money the provider reports beside them.
    #[uniffi(default = [])]
    pub extra: Vec<QuotaExtra>,
    /// Who read it, and so who spends it: the latest first, one for each
    /// harness on each machine.
    pub seen: Vec<UsageSeen>,
    /// Seconds since the Unix epoch of the latest reading.
    pub as_of: u64,
}

#[uniffi::remote(Record)]
pub struct QuotaWindow {
    /// How long it runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; none when it counts all.
    #[uniffi(default = None)]
    pub models: Option<String>,
    /// From 0 to 100.
    pub left_percent: u8,
    /// Seconds since the Unix epoch when it starts over, when known.
    #[uniffi(default = None)]
    pub resets_at: Option<u64>,
    /// Seconds since the Unix epoch of the reading it is from.
    pub as_of: u64,
}

/// Money beside a quota's windows. Only with a `limit` is there a share of it to
/// draw.
#[uniffi::remote(Record)]
pub struct QuotaExtra {
    pub kind: ExtraKind,
    #[uniffi(default = None)]
    pub used: Option<f64>,
    #[uniffi(default = None)]
    pub limit: Option<f64>,
    #[uniffi(default = None)]
    pub left: Option<f64>,
    /// A currency as in ISO 4217, e.g. `USD`, or `credits`.
    pub unit: String,
}

#[uniffi::remote(Enum)]
pub enum ExtraKind {
    /// Paid on top of the plan.
    Extra,
    /// Bought beforehand.
    Credits,
    /// A kind added after this version.
    Unknown,
}

/// A harness on a machine that read a quota or paid by use.
#[uniffi::remote(Record)]
pub struct UsageSeen {
    /// As in [`MachineUsage::machine`].
    pub machine: String,
    /// As in [`mphant_protocol::Session::agent`], e.g. `omp`.
    pub harness: String,
    /// Seconds since the Unix epoch when it read it, or when the machine told
    /// what it paid.
    pub as_of: u64,
}

/// What is paid a provider by use, with a key, on all machines together. The
/// harnesses work it out from list prices: the bill may differ.
#[uniffi::remote(Record)]
pub struct Spent {
    pub provider: String,
    /// E.g. `Anthropic API`.
    pub name: String,
    /// The harness whose mark stands for it.
    pub mark: String,
    pub today: SpentSum,
    pub month: SpentSum,
    pub seen: Vec<UsageSeen>,
}

#[uniffi::remote(Record)]
pub struct SpentSum {
    /// In US dollars; none when nothing has a price: show the tokens then.
    #[uniffi(default = None)]
    pub cost: Option<f64>,
    pub tokens: u64,
    /// Those of them without a price.
    #[uniffi(default = 0)]
    pub unpriced: u64,
}

/// What a harness last wrote down of the limits of one account.
#[uniffi::remote(Record)]
pub struct UsageReading {
    pub harness: String,
    pub provider: String,
    #[uniffi(default = None)]
    pub account: Option<UsageAccount>,
    /// Seconds since the Unix epoch when the provider gave these numbers.
    pub as_of: u64,
    pub windows: Vec<UsageWindow>,
    #[uniffi(default = [])]
    pub extra: Vec<UsageExtra>,
}

/// Whose a [`UsageReading`] is, as far as it is known.
#[uniffi::remote(Record)]
pub struct UsageAccount {
    /// Hashes, the same on every machine.
    #[uniffi(default = None)]
    pub user: Option<String>,
    #[uniffi(default = None)]
    pub org: Option<String>,
    #[uniffi(default = None)]
    pub email: Option<String>,
    /// To show; absent without control access.
    #[uniffi(default = None)]
    pub name: Option<String>,
    #[uniffi(default = None)]
    pub organization: Option<String>,
    #[uniffi(default = None)]
    pub plan: Option<String>,
}

/// Money a provider reports beside an account's limits, in millionths of
/// `unit`.
#[uniffi::remote(Record)]
pub struct UsageExtra {
    pub kind: ExtraKind,
    #[uniffi(default = None)]
    pub used: Option<u64>,
    #[uniffi(default = None)]
    pub limit: Option<u64>,
    #[uniffi(default = None)]
    pub left: Option<u64>,
    pub unit: String,
}

/// What a harness used of a provider by key.
#[uniffi::remote(Record)]
pub struct UsageSpent {
    pub harness: String,
    pub provider: String,
    pub today: UsageSum,
    pub month: UsageSum,
}

#[uniffi::remote(Record)]
pub struct UsageSum {
    /// In millionths of a US dollar.
    #[uniffi(default = None)]
    pub cost: Option<u64>,
    pub tokens: u64,
    #[uniffi(default = 0)]
    pub unpriced: u64,
}
