//! How much is left of each account's limits, and what is paid by use, put
//! together from what every machine answers ([`overview`]).
//!
//! A quota belongs to a provider and an account: Claude Code and Oh My Pi on
//! two computers read the same one four times. Percentages are never added
//! up, the newest reading counts. Money is the other way round.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use mphant_protocol::{
    EngineUsage, ExtraKind, UsageAccount, UsageExtra, UsageReading, UsageSpent, UsageSum,
    UsageWindow,
};

/// What one hub knows, from [`crate::Client::usage`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageAnswer {
    /// Without an account; a hub before protocol 22 has only these.
    pub engines: Vec<EngineUsage>,
    pub readings: Vec<UsageReading>,
    pub spent: Vec<UsageSpent>,
}

/// The last answer of one machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineUsage {
    /// What the app knows the machine by; [`UsageSeen::machine`] says it again.
    pub machine: String,
    pub answer: UsageAnswer,
    /// Unix seconds when it came.
    pub received_at: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageOverview {
    /// One for each account: Claude's, Codex's, then the others by name.
    pub quotas: Vec<Quota>,
    /// One for each provider that is paid by use, in the same order.
    pub spent: Vec<Spent>,
}

/// The limits of one account at one provider.
#[derive(Debug, Clone, PartialEq)]
pub struct Quota {
    /// Tells it from the others of an overview, and stays the same in the next.
    pub id: String,
    pub provider: String,
    /// What people call it: `Claude`, `Codex`, …
    pub name: String,
    /// The harness whose mark stands for it.
    pub mark: String,
    /// Which account, when the overview has several of the provider and it is
    /// known: the e-mail address, with the organization when that alone does not
    /// tell them apart.
    pub account: Option<String>,
    /// E.g. `Max 5x`.
    pub plan: Option<String>,
    /// Those that count all models first, the shortest first.
    pub windows: Vec<QuotaWindow>,
    /// Money the provider reports beside them.
    pub extra: Vec<QuotaExtra>,
    /// Who read it, and so who spends it: the latest first, one for each
    /// harness on each machine.
    pub seen: Vec<UsageSeen>,
    /// Unix seconds of the latest reading.
    pub as_of: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaWindow {
    /// How long it runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; none when it counts all.
    pub models: Option<String>,
    pub left_percent: u8,
    /// Unix seconds when it starts over, when known.
    pub resets_at: Option<u64>,
    /// Unix seconds of the reading it is from.
    pub as_of: u64,
}

/// Money beside a quota's windows. Only with a `limit` is there a share of it to
/// draw.
#[derive(Debug, Clone, PartialEq)]
pub struct QuotaExtra {
    pub kind: ExtraKind,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub left: Option<f64>,
    /// A currency as in ISO 4217, e.g. `USD`, or `credits`.
    pub unit: String,
}

/// A harness on a machine that read a quota or paid by use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageSeen {
    /// As in [`MachineUsage::machine`].
    pub machine: String,
    pub harness: String,
    /// Unix seconds when it read it, or when the machine told what it paid.
    pub as_of: u64,
}

/// What is paid a provider by use, with a key, on all machines together. The
/// harnesses work it out from list prices: the bill may differ.
#[derive(Debug, Clone, PartialEq)]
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

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpentSum {
    /// In US dollars; none when nothing has a price.
    pub cost: Option<f64>,
    pub tokens: u64,
    /// Those of them without a price.
    pub unpriced: u64,
}

/// Windows that end this close to each other are the same one, in seconds:
/// programs round the time, and clocks differ.
const SAME_END: u64 = 10 * 60;
/// The shortest window whose end tells accounts apart that nothing else does.
const TELLING: u32 = 24 * 60;

/// One entry for each quota and for each provider paid by use, whatever order
/// the machines and their readings come in. `now` in Unix seconds.
pub fn overview(machines: &[MachineUsage], now: u64) -> UsageOverview {
    let mut readings: Vec<Reading> = machines.iter().flat_map(readings).collect();
    readings.sort_by(|a, b| a.place().cmp(&b.place()));
    let mut quotas: Vec<(Quota, Names)> = readings
        .chunk_by(|a, b| a.provider == b.provider)
        .flat_map(|provider| accounts(provider, now))
        .map(|readings| quota(&readings, now))
        .collect();
    tell_apart(&mut quotas);
    UsageOverview {
        quotas: quotas.into_iter().map(|(quota, _)| quota).collect(),
        spent: spent(machines),
    }
}

// ── Whose a reading is ─────────────────────────────────────────────────

#[derive(Clone, Copy)]
struct Reading<'a> {
    machine: &'a str,
    harness: &'a str,
    provider: &'a str,
    account: Option<&'a UsageAccount>,
    as_of: u64,
    windows: &'a [UsageWindow],
    extra: &'a [UsageExtra],
}

impl<'a> Reading<'a> {
    fn ids(&self) -> [Option<&'a str>; 3] {
        self.account.map_or([None; 3], |account| {
            [&account.user, &account.org, &account.email].map(|id| id.as_deref())
        })
    }

    /// The order readings are looked at in, whichever they came in.
    fn place(&self) -> impl Ord + use<'a> {
        let latest = Reverse(self.as_of);
        (
            self.provider,
            self.machine,
            self.harness,
            self.ids(),
            latest,
        )
    }

    fn seen(&self) -> UsageSeen {
        UsageSeen {
            machine: self.machine.to_owned(),
            harness: self.harness.to_owned(),
            as_of: self.as_of,
        }
    }
}

fn readings(of: &MachineUsage) -> Vec<Reading<'_>> {
    // A clock that is ahead must not win for ever.
    let made = |as_of: u64| as_of.min(of.received_at);
    if of.answer.readings.is_empty() {
        let nameless = of.answer.engines.iter().map(|usage| Reading {
            machine: &of.machine,
            harness: &usage.engine,
            provider: match usage.engine.as_str() {
                "claude" => "anthropic",
                "codex" => "openai",
                other => other,
            },
            account: None,
            as_of: made(usage.as_of),
            windows: &usage.windows,
            extra: &[],
        });
        return nameless.collect();
    }
    let known = of.answer.readings.iter().map(|reading| Reading {
        machine: &of.machine,
        harness: &reading.harness,
        provider: &reading.provider,
        account: reading.account.as_ref(),
        as_of: made(reading.as_of),
        windows: &reading.windows,
        extra: &reading.extra,
    });
    known.collect()
}

/// What tells whether two readings are of one account, from the least to the
/// most certain.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kin {
    /// They are of two.
    Apart,
    /// Nothing tells.
    Unknown,
    /// Nothing but a long window that ends in the same minute.
    SameEnd,
    /// All that both know of the account is the same.
    SameIds,
    /// The same user of the same organization.
    Same,
}

fn kin(a: &Reading, b: &Reading, now: u64) -> Kin {
    let ([user_a, org_a, email_a], [user_b, org_b, email_b]) = (a.ids(), b.ids());
    let same = |a: Option<&str>, b: Option<&str>| Some(a? == b?);
    let user = same(user_a, user_b);
    let org = same(org_a, org_b);
    // Another address of the same user says nothing.
    let email = same(email_a, email_b).filter(|_| user.is_none());
    let ids = [user, org, email];
    if ids.contains(&Some(false)) {
        Kin::Apart
    } else if user.is_some() && org.is_some() {
        Kin::Same
    } else if contradict(a, b) {
        Kin::Apart
    } else if ids.contains(&Some(true)) {
        Kin::SameIds
    } else if same_end(a, b, now) {
        Kin::SameEnd
    } else {
        Kin::Unknown
    }
}

/// The windows that both readings have, that of `a` first.
fn shared<'a>(
    a: &Reading<'a>,
    b: &Reading<'a>,
) -> impl Iterator<Item = (&'a UsageWindow, &'a UsageWindow)> {
    let b = b.windows;
    a.windows.iter().filter_map(move |one| {
        let other = b.iter().find(|other| key(other) == key(one))?;
        Some((one, other))
    })
}

/// Which of a quota's windows it is.
fn key(window: &UsageWindow) -> (bool, u32, Option<String>) {
    let models = window.models.as_ref().map(|models| models.to_lowercase());
    (models.is_some(), window.minutes, models)
}

/// Whether the window had run for a while at `at`. Until it is used, the one a
/// provider reports begins at the moment it is asked.
fn ran(window: &UsageWindow, at: u64) -> bool {
    window
        .resets_at
        .is_some_and(|end| end + SAME_END < at + u64::from(window.minutes) * 60)
}

/// Whether the older of two readings was made when both had a window of the same
/// kind running, but not the same one. One that began later says nothing: a
/// provider starts windows over before their time, too.
fn contradict(a: &Reading, b: &Reading) -> bool {
    let (old, new) = if a.as_of <= b.as_of { (a, b) } else { (b, a) };
    shared(old, new).any(|(before, after)| {
        let ends = before.resets_at.zip(after.resets_at);
        ends.is_some_and(|(a, b)| a > old.as_of && a.abs_diff(b) > SAME_END)
            && ran(after, old.as_of)
    })
}

/// Whether a window of a day or longer that runs in both ends in the same
/// minute, which two accounts share once in ten thousand times.
fn same_end(a: &Reading, b: &Reading, now: u64) -> bool {
    shared(a, b).any(|(one, other)| {
        let running = |end: &u64| *end > now;
        one.minutes >= TELLING
            && ran(one, a.as_of)
            && ran(other, b.as_of)
            && one
                .resets_at
                .filter(running)
                .zip(other.resets_at.filter(running))
                .is_some_and(|(a, b)| (a / 60).abs_diff(b / 60) <= 1)
    })
}

/// The readings of one provider by account. What is most certain joins first.
/// A reading that could belong to either of two accounts belongs to neither.
fn accounts<'a>(readings: &[Reading<'a>], now: u64) -> Vec<Vec<Reading<'a>>> {
    let mut groups: Vec<Vec<Reading>> = readings.iter().map(|&reading| vec![reading]).collect();
    for wanted in [Kin::Same, Kin::SameIds, Kin::SameEnd] {
        let kin: Vec<Vec<Kin>> = groups
            .iter()
            .map(|a| groups.iter().map(|b| groups_kin(a, b, now)).collect())
            .collect();
        let all = 0..groups.len();
        let joins = |a: usize, b: usize| {
            let torn = |third| {
                (kin[a][third] >= wanted && kin[b][third] == Kin::Apart)
                    || (kin[b][third] >= wanted && kin[a][third] == Kin::Apart)
            };
            a != b && kin[a][b] >= wanted && !all.clone().any(torn)
        };
        let mut placed = vec![false; groups.len()];
        let mut joined: Vec<Vec<usize>> = Vec::new();
        for first in all.clone() {
            if placed[first] {
                continue;
            }
            placed[first] = true;
            let mut chain = vec![first];
            let mut next = 0;
            while let Some(&one) = chain.get(next) {
                next += 1;
                for other in all.clone() {
                    if !placed[other] && joins(one, other) {
                        placed[other] = true;
                        chain.push(other);
                    }
                }
            }
            let apart = |&a: &usize| chain.iter().any(|&b| kin[a][b] == Kin::Apart);
            if chain.iter().any(apart) {
                joined.extend(chain.into_iter().map(|one| vec![one]));
            } else {
                joined.push(chain);
            }
        }
        groups = joined
            .into_iter()
            .map(|chain| chain.into_iter().flat_map(|at| groups[at].clone()))
            .map(Iterator::collect)
            .collect();
    }
    groups
}

fn groups_kin(a: &[Reading], b: &[Reading], now: u64) -> Kin {
    let pairs = a.iter().flat_map(|a| b.iter().map(move |b| kin(a, b, now)));
    let mut most = Kin::Unknown;
    for kin in pairs {
        if kin == Kin::Apart {
            return kin;
        }
        most = most.max(kin);
    }
    most
}

// ── What an account has left ───────────────────────────────────────────

/// What is known of an account to show, beside what [`Quota`] already has.
struct Names {
    email: Option<String>,
    organization: Option<String>,
    /// Where it was read, for one that nothing else tells from another.
    place: String,
}

fn quota(readings: &[Reading], now: u64) -> (Quota, Names) {
    let mut latest: Vec<&Reading> = readings.iter().collect();
    latest.sort_by_key(|reading| (Reverse(reading.as_of), reading.place()));
    let newest = latest[0];

    let mut windows = BTreeMap::new();
    for reading in &latest {
        for window in reading.windows {
            let resets_at = window.resets_at.filter(|&at| at > now);
            // What the newest reading does not have any more is gone once it
            // is over.
            if reading.as_of < newest.as_of && resets_at.is_none() {
                continue;
            }
            let over = window.resets_at.is_some() && resets_at.is_none();
            let used = if over { 0 } else { window.used_percent };
            windows.entry(key(window)).or_insert_with(|| QuotaWindow {
                minutes: window.minutes,
                models: window.models.clone(),
                left_percent: 100u8.saturating_sub(used),
                resets_at,
                as_of: reading.as_of,
            });
        }
    }
    let mut windows: Vec<QuotaWindow> = windows.into_values().collect();
    use_up(&mut windows);

    let mut seen: Vec<UsageSeen> = Vec::new();
    for reading in &latest {
        let known = |seen: &UsageSeen| {
            (seen.machine.as_str(), seen.harness.as_str()) == (reading.machine, reading.harness)
        };
        if !seen.iter().any(known) {
            seen.push(reading.seen());
        }
    }

    let said = |name: fn(&UsageAccount) -> &Option<String>| {
        let mut accounts = latest.iter().filter_map(|reading| reading.account);
        accounts.find_map(|account| name(account).clone())
    };
    let ids: Vec<&str> = (0..3)
        .filter_map(|id| {
            readings
                .iter()
                .filter_map(|reading| reading.ids()[id])
                .min()
        })
        .collect();
    let first = readings.iter().map(|r| (r.machine, r.harness)).min();
    let (machine, harness) = first.expect("a quota was read somewhere");
    let extra = latest.iter().find(|reading| !reading.extra.is_empty());
    let known = known(newest.provider);
    let quota = Quota {
        id: format!("{}/{}", newest.provider, ids.join("/")),
        provider: newest.provider.to_owned(),
        name: known.map_or_else(|| title(newest.provider), |known| known.quota.to_owned()),
        mark: known
            .and_then(|known| known.mark)
            .unwrap_or(harness)
            .to_owned(),
        account: None,
        plan: said(|account| &account.plan),
        windows,
        extra: extra.map_or_else(Vec::new, |reading| {
            reading.extra.iter().map(QuotaExtra::from).collect()
        }),
        seen,
        as_of: newest.as_of,
    };
    let names = Names {
        email: said(|account| &account.name),
        organization: said(|account| &account.organization),
        place: format!("{machine}/{harness}"),
    };
    (quota, names)
}

/// While a longer window over all models is used up, nothing is left of the
/// shorter ones either.
fn use_up(windows: &mut [QuotaWindow]) {
    let spent: Vec<(u32, Option<u64>)> = windows
        .iter()
        .filter(|window| window.models.is_none() && window.left_percent == 0)
        .map(|window| (window.minutes, window.resets_at))
        .collect();
    for window in windows {
        for &(minutes, resets_at) in &spent {
            if minutes > window.minutes {
                let own = window.resets_at.filter(|_| window.left_percent == 0);
                window.left_percent = 0;
                window.resets_at = own.max(resets_at);
            }
        }
    }
}

impl From<&UsageExtra> for QuotaExtra {
    fn from(extra: &UsageExtra) -> Self {
        Self {
            kind: extra.kind,
            used: extra.used.map(amount),
            limit: extra.limit.map(amount),
            left: extra.left.map(amount),
            unit: extra.unit.clone(),
        }
    }
}

/// From the millionths of the protocol.
fn amount(millionths: u64) -> f64 {
    millionths as f64 / 1e6
}

/// Names the accounts of a provider that has several, and puts all in an order
/// that no number changes.
fn tell_apart(quotas: &mut [(Quota, Names)]) {
    let others = |quotas: &[(Quota, Names)], at: usize, same: &dyn Fn(&(Quota, Names)) -> bool| {
        let of = &quotas[at].0.provider;
        let mut all = quotas.iter().enumerate();
        all.any(|(other, quota)| other != at && quota.0.provider == *of && same(quota))
    };
    let told: Vec<(Option<String>, bool)> = (0..quotas.len())
        .map(|at| {
            let (quota, names) = &quotas[at];
            let several = others(quotas, at, &|_| true);
            let twins = others(quotas, at, &|(_, other)| other.email == names.email);
            let account = match (&names.email, &names.organization) {
                (Some(email), Some(organization)) if twins => {
                    Some(format!("{email} ({organization})"))
                }
                (Some(email), _) => Some(email.clone()),
                (None, organization) => organization.clone(),
            };
            let nameless =
                quota.id.ends_with('/') || others(quotas, at, &|(o, _)| o.id == quota.id);
            (account.filter(|_| several), nameless)
        })
        .collect();
    for ((quota, names), (account, nameless)) in quotas.iter_mut().zip(told) {
        quota.account = account;
        if nameless {
            quota.id = format!("{}{}", quota.id, names.place);
        }
    }
    quotas.sort_by_cached_key(|(quota, _)| {
        let account = quota.account.as_ref().map(|account| account.to_lowercase());
        let unnamed = account.is_none();
        (
            place(&quota.provider, &quota.name),
            unnamed,
            account,
            quota.id.clone(),
        )
    });
}

// ── What is paid by use ────────────────────────────────────────────────

fn spent(machines: &[MachineUsage]) -> Vec<Spent> {
    let mut all: Vec<(&MachineUsage, &UsageSpent)> = machines
        .iter()
        .flat_map(|of| of.answer.spent.iter().map(move |spent| (of, spent)))
        .collect();
    all.sort_by_key(|(of, spent)| (&spent.provider, &of.machine, &spent.harness));
    let mut spent: Vec<Spent> = all
        .chunk_by(|(_, a), (_, b)| a.provider == b.provider)
        .map(|parts| {
            let provider = &parts[0].1.provider;
            let known = known(provider);
            let name = known.map_or_else(|| title(provider), |known| known.company.to_owned());
            let sum =
                |of: fn(&UsageSpent) -> &UsageSum| add(parts.iter().map(|(_, part)| of(part)));
            Spent {
                provider: provider.clone(),
                name: format!("{name} API"),
                mark: known
                    .and_then(|known| known.mark)
                    .unwrap_or(&parts[0].1.harness)
                    .to_owned(),
                today: sum(|spent| &spent.today),
                month: sum(|spent| &spent.month),
                seen: parts
                    .iter()
                    .map(|(of, spent)| UsageSeen {
                        machine: of.machine.clone(),
                        harness: spent.harness.clone(),
                        as_of: of.received_at,
                    })
                    .collect(),
            }
        })
        .collect();
    spent.sort_by_cached_key(|spent| place(&spent.provider, &spent.name));
    spent
}

fn add<'a>(sums: impl Iterator<Item = &'a UsageSum>) -> SpentSum {
    let mut all = UsageSum::default();
    for sum in sums {
        if let Some(cost) = sum.cost {
            *all.cost.get_or_insert(0) += cost;
        }
        all.tokens += sum.tokens;
        all.unpriced += sum.unpriced;
    }
    SpentSum {
        cost: all.cost.map(amount),
        tokens: all.tokens,
        unpriced: all.unpriced,
    }
}

// ── What people call a provider ────────────────────────────────────────

struct Provider {
    id: &'static str,
    /// Its subscription.
    quota: &'static str,
    /// Itself, which has an API.
    company: &'static str,
    /// The harness that is its own.
    mark: Option<&'static str>,
}

/// Those whose names cannot be made out from what programs call them.
const PROVIDERS: &[Provider] = &[
    provider("anthropic", "Claude", "Anthropic", Some("claude")),
    provider("openai", "Codex", "OpenAI", Some("codex")),
    provider("antigravity-cli", "Antigravity", "Antigravity", Some("agy")),
    provider(
        "google-antigravity",
        "Antigravity",
        "Antigravity",
        Some("agy"),
    ),
    provider("deepseek", "DeepSeek", "DeepSeek", None),
    provider("github-copilot", "GitHub Copilot", "GitHub Copilot", None),
    provider("google-ai-ultra", "Google AI Ultra", "Google", None),
    provider("kimi-code", "Kimi", "Kimi", None),
    provider("minimax", "MiniMax", "MiniMax", None),
    provider("minimax-code", "MiniMax", "MiniMax", None),
    provider(
        "opencode-go",
        "OpenCode Go",
        "OpenCode Go",
        Some("opencode"),
    ),
    provider(
        "opencode-zen",
        "OpenCode Zen",
        "OpenCode Zen",
        Some("opencode"),
    ),
    provider("openrouter", "OpenRouter", "OpenRouter", None),
    provider("xai", "Grok", "xAI", Some("grok")),
    provider("xai-oauth", "Grok", "xAI", Some("grok")),
    provider("zai", "Z.ai", "Z.ai", None),
];

const fn provider(
    id: &'static str,
    quota: &'static str,
    company: &'static str,
    mark: Option<&'static str>,
) -> Provider {
    Provider {
        id,
        quota,
        company,
        mark,
    }
}

fn known(provider: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|known| known.id == provider)
}

/// `some-provider` as `Some Provider`.
fn title(provider: &str) -> String {
    let word = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().map(char::to_uppercase);
        first.into_iter().flatten().chain(letters).collect()
    };
    let words: Vec<String> = provider.split(['-', '_']).map(word).collect();
    words.join(" ")
}

/// Where a provider stands among the others: Claude, Codex, then by name.
fn place(provider: &str, name: &str) -> (u8, String) {
    let rank = match provider {
        "anthropic" => 0,
        "openai" => 1,
        _ => 2,
    };
    (rank, name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Monday, 12:00.
    const NOW: u64 = 1_800_014_400;
    const HOUR: u64 = 3600;
    const DAY: u64 = 24 * HOUR;

    fn window(minutes: u32, used_percent: u8, resets_at: u64) -> UsageWindow {
        UsageWindow {
            minutes,
            models: None,
            used_percent,
            resets_at: Some(resets_at),
        }
    }

    /// Five hours that end in two, and a week that ends in three days.
    fn windows(five_hours: u8, week: u8) -> Vec<UsageWindow> {
        vec![
            window(300, five_hours, NOW + 2 * HOUR),
            window(10_080, week, NOW + 3 * DAY),
        ]
    }

    fn account(user: &str, org: &str, email: &str) -> Option<UsageAccount> {
        let known = |id: &str| Some(id.to_owned()).filter(|id| !id.is_empty());
        Some(UsageAccount {
            user: known(user),
            org: known(org),
            email: known(email),
            name: known(email).map(|email| format!("{email}@example.com")),
            organization: known(org).map(|org| org.to_uppercase()),
            plan: None,
        })
    }

    fn read(
        harness: &str,
        account: Option<UsageAccount>,
        ago: u64,
        windows: Vec<UsageWindow>,
    ) -> UsageReading {
        UsageReading {
            harness: harness.into(),
            provider: if harness == "codex" {
                "openai"
            } else {
                "anthropic"
            }
            .into(),
            account,
            as_of: NOW - ago,
            windows,
            extra: Vec::new(),
        }
    }

    fn openai(reading: UsageReading) -> UsageReading {
        UsageReading {
            provider: "openai".into(),
            ..reading
        }
    }

    fn machine(name: &str, readings: Vec<UsageReading>) -> MachineUsage {
        MachineUsage {
            machine: name.into(),
            answer: UsageAnswer {
                readings,
                ..UsageAnswer::default()
            },
            received_at: NOW,
        }
    }

    /// A hub from before protocol 22.
    fn older(name: &str, engine: &str, ago: u64, windows: Vec<UsageWindow>) -> MachineUsage {
        let mut machine = machine(name, Vec::new());
        machine.answer.engines = vec![EngineUsage {
            engine: engine.into(),
            as_of: NOW - ago,
            windows,
        }];
        machine
    }

    /// The overview, which is the same whatever order all comes in.
    fn seen(machines: &[MachineUsage]) -> UsageOverview {
        let told = overview(machines, NOW);
        let mut turned = machines.to_vec();
        for _ in 0..machines.len() {
            turned.rotate_left(1);
            assert_eq!(overview(&turned, NOW), told);
            for machine in &mut turned {
                machine.answer.readings.reverse();
            }
            assert_eq!(overview(&turned, NOW), told);
        }
        turned.reverse();
        assert_eq!(overview(&turned, NOW), told);
        told
    }

    fn left(quota: &Quota) -> Vec<(u32, u8)> {
        let windows = quota.windows.iter();
        windows.map(|w| (w.minutes, w.left_percent)).collect()
    }

    /// For each quota, who read it, the latest first.
    fn who(told: &UsageOverview) -> Vec<Vec<String>> {
        let who = |seen: &UsageSeen| format!("{} on {}", seen.harness, seen.machine);
        let quotas = told.quotas.iter();
        quotas
            .map(|quota| quota.seen.iter().map(who).collect())
            .collect()
    }

    #[test]
    fn two_programs_on_two_machines_read_one_quota() {
        let max = || account("ann", "home", "ann");
        let told = seen(&[
            machine(
                "air",
                vec![
                    read("claude", max(), 5 * HOUR, windows(4, 26)),
                    read("omp", max(), 60, windows(41, 59)),
                ],
            ),
            machine(
                "mini",
                vec![
                    read("claude", max(), 3 * HOUR, windows(20, 50)),
                    read("omp", max(), 2 * HOUR, windows(30, 55)),
                ],
            ),
        ]);
        assert_eq!(
            who(&told),
            [[
                "omp on air",
                "omp on mini",
                "claude on mini",
                "claude on air"
            ]]
        );
        let quota = &told.quotas[0];
        assert_eq!(
            (quota.name.as_str(), quota.mark.as_str()),
            ("Claude", "claude")
        );
        assert_eq!(left(quota), [(300, 59), (10_080, 41)]);
        assert_eq!(quota.as_of, NOW - 60);
        // Nobody needs to be told whose it is.
        assert_eq!(quota.account, None);
    }

    #[test]
    fn each_window_is_as_the_latest_reading_that_has_it_says() {
        let max = || account("ann", "home", "ann");
        let fable = |used, resets_at| UsageWindow {
            models: Some("Fable".into()),
            ..window(10_080, used, resets_at)
        };
        let mut with_models = windows(4, 26);
        with_models.push(fable(70, NOW + 3 * DAY));
        // Over, and gone from what is read now.
        with_models.push(window(1440, 90, NOW - HOUR));
        let told = seen(&[
            machine("air", vec![read("claude", max(), 6 * HOUR, with_models)]),
            machine("mini", vec![read("omp", max(), 60, windows(41, 59))]),
        ]);
        let windows = &told.quotas[0].windows;
        let read: Vec<_> = windows
            .iter()
            .map(|w| {
                (
                    w.minutes,
                    w.models.as_deref(),
                    w.left_percent,
                    NOW - w.as_of,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (300, None, 59, 60),
                (10_080, None, 41, 60),
                (10_080, Some("Fable"), 30, 6 * HOUR),
            ]
        );
    }

    #[test]
    fn a_teams_and_a_personal_plan_with_one_address_are_two() {
        let told = seen(&[machine(
            "air",
            vec![
                read("claude", account("ann", "acme", "ann"), 60, windows(1, 2)),
                read("omp", account("ann", "home", "ann"), 60, windows(3, 4)),
            ],
        )]);
        let accounts: Vec<_> = told.quotas.iter().map(|q| q.account.as_deref()).collect();
        assert_eq!(
            accounts,
            [
                Some("ann@example.com (ACME)"),
                Some("ann@example.com (HOME)")
            ]
        );
        assert_ne!(told.quotas[0].id, told.quotas[1].id);
    }

    #[test]
    fn a_login_without_an_organization_is_the_same_unless_its_windows_differ() {
        let team = read("claude", account("ann", "acme", "ann"), HOUR, windows(1, 2));
        let omp = |windows| read("omp", account("ann", "", "ann"), 60, windows);
        let one = seen(&[machine("air", vec![team.clone(), omp(windows(3, 4))])]);
        assert_eq!(who(&one), [["omp on air", "claude on air"]]);

        // Both weeks ran when the older one was read, and end on two days.
        let personal = omp(vec![window(10_080, 4, NOW + 5 * DAY)]);
        let two = seen(&[machine("air", vec![team, personal])]);
        assert_eq!(two.quotas.len(), 2);
    }

    #[test]
    fn a_window_that_was_started_over_early_is_no_other_account() {
        // Codex and omp both know the workspace, and of the user each another id.
        let codex = |ago, windows| read("codex", account("u1", "work", ""), ago, windows);
        let omp = |windows| openai(read("omp", account("", "work", "ann"), 60, windows));
        let before = codex(5 * DAY, vec![window(10_080, 30, NOW + DAY)]);
        let after = omp(vec![window(10_080, 0, NOW + 7 * DAY - 3 * HOUR)]);
        let told = seen(&[machine("air", vec![before, after])]);
        assert_eq!(who(&told), [["omp on air", "codex on air"]]);
        assert_eq!(left(&told.quotas[0]), [(10_080, 100)]);

        // Until it is used, a window begins whenever it is asked for.
        let earlier = codex(HOUR, vec![window(300, 0, NOW + 4 * HOUR)]);
        let later = omp(vec![window(300, 0, NOW + 5 * HOUR - 60)]);
        let told = seen(&[machine("air", vec![earlier, later])]);
        assert_eq!(told.quotas.len(), 1);
    }

    #[test]
    fn two_people_of_one_workspace_are_two() {
        let codex = |user, windows| read("codex", account(user, "work", ""), 60, windows);
        let told = seen(&[
            machine("air", vec![codex("u1", windows(1, 2))]),
            machine("mini", vec![codex("u2", windows(3, 4))]),
        ]);
        assert_eq!(told.quotas.len(), 2);

        // Of the second only the address is known, but another week.
        let omp = openai(read(
            "omp",
            account("", "work", "bob"),
            60,
            vec![window(10_080, 4, NOW + 5 * DAY)],
        ));
        let told = seen(&[
            machine("air", vec![codex("u1", windows(1, 2))]),
            machine("mini", vec![omp]),
        ]);
        assert_eq!(told.quotas.len(), 2);
    }

    #[test]
    fn whoever_changed_their_address_has_one_quota() {
        let told = seen(&[
            machine(
                "air",
                vec![read(
                    "claude",
                    account("ann", "home", "ann"),
                    60,
                    windows(1, 2),
                )],
            ),
            machine(
                "mini",
                vec![read(
                    "omp",
                    account("ann", "home", "old"),
                    90,
                    windows(1, 2),
                )],
            ),
        ]);
        assert_eq!(told.quotas.len(), 1);
    }

    #[test]
    fn an_older_hub_joins_by_the_end_of_the_week() {
        let max = || account("ann", "home", "ann");
        let new = || machine("air", vec![read("omp", max(), 60, windows(41, 59))]);
        let same = vec![
            window(300, 10, NOW + 2 * HOUR),
            window(10_080, 20, NOW + 3 * DAY + 60),
        ];
        let told = seen(&[new(), older("mini", "claude", 3 * HOUR, same)]);
        assert_eq!(who(&told), [["omp on air", "claude on mini"]]);
        assert_eq!(left(&told.quotas[0]), [(300, 59), (10_080, 41)]);

        // Five hours alone say too little, and so does another week.
        let short = vec![window(300, 10, NOW + 2 * HOUR)];
        let told = seen(&[new(), older("mini", "claude", 60, short)]);
        assert_eq!(told.quotas.len(), 2);
        let other = vec![window(10_080, 20, NOW + 3 * DAY + 5 * 60)];
        let told = seen(&[new(), older("mini", "claude", 60, other)]);
        assert_eq!(told.quotas.len(), 2);
    }

    #[test]
    fn two_unused_weeks_read_at_once_are_two() {
        // They would begin now, whoever asks.
        let unused = || vec![window(10_080, 0, NOW - 60 + 7 * DAY)];
        let told = seen(&[
            older("air", "codex", 60, unused()),
            older("mini", "codex", 60, unused()),
        ]);
        assert_eq!(told.quotas.len(), 2);
        assert_ne!(told.quotas[0].id, told.quotas[1].id);
    }

    #[test]
    fn what_could_be_either_of_two_accounts_is_neither() {
        let team = || read("claude", account("ann", "acme", "ann"), 60, windows(1, 2));
        let personal = || {
            let windows = vec![window(10_080, 4, NOW + 5 * DAY)];
            read("claude", account("ann", "home", "ann"), 60, windows)
        };
        let old = |ago, windows| read("omp", account("ann", "", "ann"), ago, windows);
        // Its windows were over before those of the others began.
        let stale = old(9 * DAY, vec![window(10_080, 80, NOW - 8 * DAY)]);
        let told = seen(&[
            machine("air", vec![team()]),
            machine("mini", vec![personal()]),
            machine("old", vec![stale.clone()]),
            machine("older", vec![stale]),
        ]);
        let mut who = who(&told);
        who.sort();
        assert_eq!(
            who,
            [
                vec!["claude on air"],
                vec!["claude on mini"],
                vec!["omp on old", "omp on older"],
            ]
        );

        // Its running week says which.
        let told = seen(&[
            machine("air", vec![team()]),
            machine("mini", vec![personal()]),
            machine("old", vec![old(HOUR, windows(1, 1))]),
        ]);
        assert_eq!(told.quotas.len(), 2);
        assert!(told.quotas.iter().any(|quota| quota.seen.len() == 2));
    }

    #[test]
    fn a_machine_that_slept_for_a_week_does_not_win() {
        let max = || account("ann", "home", "ann");
        // Its hub says that the windows started over.
        let over = |minutes| UsageWindow {
            resets_at: None,
            ..window(minutes, 0, 0)
        };
        let told = seen(&[
            machine("air", vec![read("omp", max(), 60, windows(41, 59))]),
            machine(
                "mini",
                vec![read(
                    "claude",
                    max(),
                    8 * DAY,
                    vec![over(300), over(10_080)],
                )],
            ),
        ]);
        assert_eq!(left(&told.quotas[0]), [(300, 59), (10_080, 41)]);

        // Alone, it has all of them again, also when its answer is older.
        let told = seen(&[machine(
            "mini",
            vec![read(
                "claude",
                max(),
                8 * DAY,
                vec![window(300, 80, NOW - DAY)],
            )],
        )]);
        assert_eq!(left(&told.quotas[0]), [(300, 100)]);
        assert_eq!(told.quotas[0].windows[0].resets_at, None);
    }

    #[test]
    fn a_clock_that_is_ahead_does_not_win_for_ever() {
        let max = || account("ann", "home", "ann");
        let ahead = || UsageReading {
            as_of: NOW + HOUR,
            ..read("claude", max(), 0, windows(1, 2))
        };
        // Its machine answered last ten minutes ago.
        let fast = MachineUsage {
            received_at: NOW - 600,
            ..machine("fast", vec![ahead()])
        };
        let told = seen(&[
            fast,
            machine("air", vec![read("omp", max(), 60, windows(41, 59))]),
        ]);
        assert_eq!(left(&told.quotas[0]), [(300, 59), (10_080, 41)]);
        assert_eq!(told.quotas[0].seen[1].as_of, NOW - 600);
    }

    #[test]
    fn nothing_is_left_of_the_day_when_the_week_is_used_up() {
        let max = || account("ann", "home", "ann");
        let told = seen(&[machine(
            "air",
            vec![read("omp", max(), 60, windows(10, 100))],
        )]);
        let ends: Vec<_> = told.quotas[0]
            .windows
            .iter()
            .map(|w| (w.left_percent, w.resets_at))
            .collect();
        let week = Some(NOW + 3 * DAY);
        assert_eq!(ends, [(0, week), (0, week)]);

        // Once the week starts over, the five hours go on for as long as they do.
        let both = vec![
            window(300, 100, NOW + 4 * HOUR),
            window(10_080, 100, NOW + HOUR),
        ];
        let told = seen(&[machine("air", vec![read("omp", max(), 60, both)])]);
        let five_hours = &told.quotas[0].windows[0];
        assert_eq!(five_hours.resets_at, Some(NOW + 4 * HOUR));
    }

    #[test]
    fn money_beside_the_windows_is_that_of_the_latest_reading_with_any() {
        let max = || account("ann", "home", "ann");
        let paid = |ago, used| UsageReading {
            extra: vec![UsageExtra {
                kind: ExtraKind::Extra,
                used: Some(used),
                limit: Some(50_000_000),
                left: None,
                unit: "USD".into(),
            }],
            ..read("claude", max(), ago, windows(1, 2))
        };
        let told = seen(&[
            machine(
                "air",
                vec![
                    paid(HOUR, 12_400_000),
                    read("omp", max(), 60, windows(1, 2)),
                ],
            ),
            machine("mini", vec![paid(2 * HOUR, 9_000_000)]),
        ]);
        let extra = &told.quotas[0].extra;
        assert_eq!(extra.len(), 1);
        assert_eq!((extra[0].used, extra[0].limit), (Some(12.4), Some(50.0)));
    }

    #[test]
    fn numbers_do_not_change_the_order() {
        let other = |provider: &str, account| UsageReading {
            provider: provider.into(),
            ..read("omp", account, 30, windows(9, 9))
        };
        let of = |first, second| {
            seen(&[machine(
                "air",
                vec![
                    other("zai", None),
                    other("github-copilot", None),
                    other("some-provider", None),
                    read("codex", account("u1", "work", ""), 90, windows(5, 5)),
                    read("claude", account("bob", "b", "bob"), first, windows(5, 5)),
                    read(
                        "claude",
                        account("ann", "a", "ann"),
                        second,
                        windows(90, 90),
                    ),
                ],
            )])
        };
        let names = |told: &UsageOverview| -> Vec<(String, Option<String>, String)> {
            let quotas = told.quotas.iter();
            quotas
                .map(|q| (q.name.clone(), q.account.clone(), q.id.clone()))
                .collect()
        };
        let told = of(60, 3600);
        assert_eq!(names(&told), names(&of(3600, 60)));
        let shown: Vec<_> = told.quotas.iter().map(|q| q.name.as_str()).collect();
        assert_eq!(
            shown,
            [
                "Claude",
                "Claude",
                "Codex",
                "GitHub Copilot",
                "Some Provider",
                "Z.ai"
            ]
        );
        assert_eq!(told.quotas[0].account.as_deref(), Some("ann@example.com"));
        assert_eq!(told.quotas[3].mark, "omp");
    }

    #[test]
    fn what_is_paid_by_use_adds_up() {
        let sum = |cost, tokens, unpriced| UsageSum {
            cost,
            tokens,
            unpriced,
        };
        let paid = |harness: &str, provider: &str, today, month| UsageSpent {
            harness: harness.into(),
            provider: provider.into(),
            today,
            month,
        };
        let mut air = machine("air", Vec::new());
        air.answer.spent = vec![
            paid("omp", "opencode-zen", sum(None, 0, 0), sum(None, 500, 500)),
            paid(
                "omp",
                "anthropic",
                sum(Some(3_000_000), 100, 0),
                sum(Some(40_000_000), 900, 0),
            ),
        ];
        let mut mini = machine("mini", Vec::new());
        mini.answer.spent = vec![paid(
            "opencode",
            "anthropic",
            sum(Some(200_000), 10, 0),
            sum(Some(1_000_000), 60, 50),
        )];
        let told = seen(&[air, mini]);
        let names: Vec<_> = told.spent.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Anthropic API", "OpenCode Zen API"]);
        let anthropic = &told.spent[0];
        assert_eq!(
            (anthropic.today.cost, anthropic.today.tokens),
            (Some(3.2), 110)
        );
        assert_eq!(
            anthropic.month,
            SpentSum {
                cost: Some(41.0),
                tokens: 960,
                unpriced: 50
            }
        );
        assert_eq!(anthropic.seen.len(), 2);
        // Nothing has a price there, which is not the same as nothing to pay.
        assert_eq!(told.spent[1].month.cost, None);
        assert!(told.quotas.is_empty());
    }
}
