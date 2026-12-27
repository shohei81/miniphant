//! How much is left of each account's limits, and what is paid by use, at the
//! foot of the sidebar. What counts and in which order, the client core says
//! ([`mphant_client::usage`]); here it gets its words and its look.

use std::cell::RefCell;

use gtk::prelude::*;
use mphant_client::usage::{Quota, QuotaExtra, QuotaWindow, Spent, SpentSum, UsageOverview};
use mphant_client::usage::{UsageSeen, overview};
use mphant_protocol::ExtraKind;

use crate::desk::icon::{self, Icon};
use crate::desk::set_class;
use crate::l10n::{japanese, tr};
use crate::model::{self, Machine};
use crate::widgets;

/// Older numbers are drawn quietly, with their age, in seconds.
const OLD: u64 = 2 * 60 * 60;
/// The windows with a place in a row: the shortest, and the one for a week.
const METERS: usize = 2;

/// A quota, or a provider that is paid by use.
#[derive(Debug, Clone, Default, PartialEq)]
struct Row {
    /// The mark that stands for it.
    icon: String,
    /// Whose it is, where that has to be told.
    account: String,
    /// How old the numbers are, once that matters.
    age: String,
    meters: Vec<Meter>,
    money: Vec<Money>,
    /// All there is to say about it.
    says: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Meter {
    label: String,
    /// From 0 to 100.
    left: u8,
    /// What a screen reader is told of the bar.
    says: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Money {
    text: String,
    /// What is left of its limit, from 0 to 1.
    left: Option<f64>,
}

pub struct Usage {
    pub root: gtk::Box,
    shown: RefCell<Vec<Row>>,
}

impl Usage {
    pub fn new() -> Self {
        let root = widgets::vbox(10);
        root.add_css_class("usage");
        root.set_visible(false);
        widgets::name(&root, tr("Usage", "使用量"));
        Self {
            root,
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, of: &UsageOverview, machines: &[Machine]) {
        let rows = rows(of, machines, model::now());
        if *self.shown.borrow() == rows {
            return;
        }
        widgets::clear(&self.root);
        for row in &rows {
            self.root.append(&draw(row));
        }
        self.root.set_visible(!rows.is_empty());
        self.shown.replace(rows);
    }
}

/// What the machines on show told last, put together.
pub fn count(machines: &[Machine]) -> UsageOverview {
    let told = machines.iter().filter(|machine| machine.shown);
    let told: Vec<_> = told.filter_map(|machine| machine.usage.clone()).collect();
    overview(&told, model::now())
}

fn draw(row: &Row) -> gtk::Box {
    let root = widgets::hbox(8);
    root.set_accessible_role(gtk::AccessibleRole::Group);
    root.set_tooltip_text(Some(&row.says));
    widgets::name(&root, &row.says);
    set_class(&root, "old", !row.age.is_empty());
    let mark = Icon::new(&row.icon, 14);
    mark.set_size_request(icon::LARGE, -1);
    mark.set_valign(gtk::Align::Start);
    root.append(&mark);
    let lines = widgets::vbox(6);
    lines.set_hexpand(true);
    if !row.account.is_empty() || !row.age.is_empty() {
        let head = widgets::hbox(8);
        let account = widgets::label(&row.account, &["quiet"]);
        account.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        account.set_hexpand(true);
        head.append(&account);
        head.append(&widgets::label(&row.age, &["quiet"]));
        lines.append(&head);
    }
    if !row.meters.is_empty() {
        let meters = widgets::hbox(8);
        meters.set_homogeneous(true);
        for meter in &row.meters {
            let share = f64::from(meter.left) / 100.0;
            meters.append(&measure(&meter.label, Some(share), &meter.says));
        }
        lines.append(&meters);
    }
    for money in &row.money {
        lines.append(&measure(&money.text, money.left, &money.text));
    }
    root.append(&lines);
    root
}

/// A line, over a bar where there is a limit.
fn measure(text: &str, left: Option<f64>, says: &str) -> gtk::Box {
    let root = widgets::vbox(4);
    root.set_hexpand(true);
    let line = widgets::label(text, &["quiet"]);
    line.set_wrap(true);
    root.append(&line);
    if let Some(left) = left {
        let bar = gtk::ProgressBar::new();
        bar.set_fraction(left);
        set_class(&bar, "low", left <= 0.2);
        set_class(&bar, "out", left <= 0.05);
        widgets::name(&bar, says);
        root.append(&bar);
    }
    root
}

// ── The words ──────────────────────────────────────────────────────────

fn rows(of: &UsageOverview, machines: &[Machine], now: u64) -> Vec<Row> {
    let quotas = of.quotas.iter().map(|quota| limited(quota, machines, now));
    let spent = of.spent.iter().map(|spent| paid(spent, machines));
    let has_any = |row: &Row| !row.meters.is_empty() || !row.money.is_empty();
    quotas.chain(spent).filter(has_any).collect()
}

fn limited(quota: &Quota, machines: &[Machine], now: u64) -> Row {
    let old = now.saturating_sub(quota.as_of) > OLD;
    let account = quota.account.clone().unwrap_or_default();
    // Those of single models only where nothing else is known.
    let all = quota
        .windows
        .iter()
        .filter(|window| window.models.is_none());
    let mut told: Vec<&QuotaWindow> = all.take(METERS).collect();
    if told.is_empty() {
        told = quota.windows.iter().take(METERS).collect();
    }
    let meters = told.into_iter().map(|window| Meter {
        label: format!("{} · {} %", called(window), window.left_percent),
        left: window.left_percent,
        says: format!("{} {}", quota.name, left_of(window)),
    });
    let money: Vec<Money> = quota.extra.iter().filter_map(extra).collect();
    let title = [Some(&quota.name), quota.plan.as_ref()];
    let title: Vec<&str> = title.into_iter().flatten().map(String::as_str).collect();
    let mut says = vec![title.join(" ")];
    if !account.is_empty() {
        says.push(account.clone());
    }
    says.extend(quota.windows.iter().map(left_of));
    says.extend(money.iter().map(|money| money.text.clone()));
    says.extend(read_by(&quota.seen, machines, now));
    Row {
        icon: mphant_desk::icon::agent(Some(&quota.mark)),
        account,
        age: if old {
            ago(now - quota.as_of)
        } else {
            String::new()
        },
        meters: meters.collect(),
        money,
        says: says.join("\n"),
    }
}

fn paid(spent: &Spent, machines: &[Machine]) -> Row {
    let today = sum(&spent.today).map(|sum| tr(format!("{sum} today"), format!("今日 {sum}")));
    let month = sum(&spent.month).map(|sum| tr(format!("{sum} this month"), format!("今月 {sum}")));
    let sums: Vec<String> = today.into_iter().chain(month).collect();
    let text = format!("{} · {}", spent.name, sums.join(" · "));
    let mut says = vec![text.clone()];
    if spent.month.cost.is_some() {
        says.push(
            tr(
                "Counted by the agents from list prices; the bill may differ",
                "エージェントが定価から計算した目安です。請求額とは異なることがあります",
            )
            .into(),
        );
        if spent.month.unpriced > 0 {
            let tokens = tokens(spent.month.unpriced);
            says.push(tr(
                format!("{tokens} have no price and are not in it"),
                format!("価格のわからない{tokens}は含みません"),
            ));
        }
    }
    let who = spent.seen.iter().map(|seen| who(seen, machines));
    says.push(who.collect::<Vec<_>>().join(tr(", ", "、")));
    Row {
        icon: mphant_desk::icon::agent(Some(&spent.mark)),
        money: match sums.is_empty() {
            true => Vec::new(),
            false => vec![Money { text, left: None }],
        },
        says: says.join("\n"),
        ..Row::default()
    }
}

/// Money that the provider reports beside its limits.
fn extra(extra: &QuotaExtra) -> Option<Money> {
    let money = |amount| amount_of(amount, &extra.unit);
    let text = match (extra.kind, extra.used, extra.limit, extra.left) {
        (ExtraKind::Extra, Some(used), Some(limit), _) => {
            let (used, limit) = (money(used), money(limit));
            tr(
                format!("Extra usage {used} of {limit}"),
                format!("追加利用 {used} / {limit}"),
            )
        }
        (ExtraKind::Extra, Some(used), None, _) => {
            let used = money(used);
            tr(format!("Extra usage {used}"), format!("追加利用 {used}"))
        }
        (ExtraKind::Credits, _, _, Some(left)) => {
            let left = money(left);
            tr(
                format!("Credits {left} left"),
                format!("クレジット 残り{left}"),
            )
        }
        _ => return None,
    };
    let share = |limit: f64| {
        let left = extra.left.or_else(|| Some(limit - extra.used?))?;
        (limit > 0.0).then(|| (left / limit).clamp(0.0, 1.0))
    };
    Some(Money {
        text,
        left: extra.limit.and_then(share),
    })
}

/// `5h`, `Week`, or the models it alone counts with its length: `Opus week`.
fn called(window: &QuotaWindow) -> String {
    let alone = window.models.is_none();
    let length = match window.minutes {
        // 28 to 31 days.
        40320..=44640 => tr(if alone { "Month" } else { "month" }, "月").to_owned(),
        10080 => tr(if alone { "Week" } else { "week" }, "週").to_owned(),
        1440 => tr(if alone { "Day" } else { "day" }, "日").to_owned(),
        minutes if minutes % 60 == 0 => {
            let hours = minutes / 60;
            tr(format!("{hours}h"), format!("{hours}時間"))
        }
        minutes => tr(format!("{minutes}m"), format!("{minutes}分")),
    };
    match &window.models {
        Some(models) => format!("{models} {length}"),
        None => length,
    }
}

/// `5h: 72 % left, starts over 14:05`.
fn left_of(window: &QuotaWindow) -> String {
    let (called, left) = (called(window), window.left_percent);
    let says = tr(
        format!("{called}: {left} % left"),
        format!("{called}: 残り{left}%"),
    );
    match window.resets_at.and_then(starts_over) {
        Some(at) => tr(
            format!("{says}, starts over {at}"),
            format!("{says}（{at}にリセット）"),
        ),
        None => says,
    }
}

/// The time here, with the day when that is not today.
fn starts_over(at: u64) -> Option<String> {
    let at = gtk::glib::DateTime::from_unix_local(at as i64).ok()?;
    let today = gtk::glib::DateTime::now_local().ok()?;
    let is_today = at.ymd() == today.ymd();
    let format = if is_today { "%H:%M" } else { "%m-%d %H:%M" };
    Some(at.format(format).ok()?.into())
}

/// Who read it last, and who else spends it.
fn read_by(seen: &[UsageSeen], machines: &[Machine], now: u64) -> Option<String> {
    let (first, others) = seen.split_first()?;
    let age = ago(now.saturating_sub(first.as_of));
    let first = who(first, machines);
    let mut says = tr(
        format!("Read {age} by {first}"),
        format!("{age}、{first}が確認"),
    );
    if !others.is_empty() {
        let others = others.iter().map(|seen| who(seen, machines));
        let others: Vec<String> = others.collect();
        says += &tr(
            format!(". Also: {}", others.join(", ")),
            format!("。ほかに: {}", others.join("、")),
        );
    }
    Some(says)
}

/// `Claude Code on studio`.
fn who(seen: &UsageSeen, machines: &[Machine]) -> String {
    let harness = match seen.harness.as_str() {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "omp" => "Oh My Pi",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        other => other,
    };
    let machine = machines.iter().find(|machine| machine.id == seen.machine);
    match machine.map(Machine::name) {
        Some(machine) => tr(
            format!("{harness} on {machine}"),
            format!("{machine}の{harness}"),
        ),
        None => harness.to_owned(),
    }
}

fn ago(seconds: u64) -> String {
    match seconds {
        0..60 => tr("just now", "たった今").to_owned(),
        60..3600 => {
            let minutes = seconds / 60;
            tr(format!("{minutes} min ago"), format!("{minutes}分前"))
        }
        3600..86400 => {
            let hours = seconds / 3600;
            tr(format!("{hours} h ago"), format!("{hours}時間前"))
        }
        _ => {
            let days = seconds / 86400;
            tr(format!("{days} d ago"), format!("{days}日前"))
        }
    }
}

/// The money, or the tokens where nothing has a price; none for nothing.
fn sum(sum: &SpentSum) -> Option<String> {
    match sum.cost {
        Some(cost) => Some(amount_of(cost, "USD")),
        None => (sum.tokens > 0).then(|| tokens(sum.tokens)),
    }
}

/// `$12.40`, `$50`, `1,234`.
fn amount_of(amount: f64, unit: &str) -> String {
    let (sign, places, code) = match unit {
        "credits" => ("", 0, ""),
        "USD" => ("$", 2, ""),
        "EUR" => ("€", 2, ""),
        "GBP" => ("£", 2, ""),
        "JPY" => ("¥", 0, ""),
        other => ("", 2, other),
    };
    let text = format!("{:.places$}", amount.max(0.0));
    let (whole, cents) = text.split_once('.').unwrap_or((&text, ""));
    let mut grouped = String::new();
    for (at, digit) in whole.char_indices() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if cents.chars().any(|digit| digit != '0') {
        grouped = format!("{grouped}.{cents}");
    }
    if code.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{grouped} {code}")
    }
}

/// `1.2M tokens`.
fn tokens(count: u64) -> String {
    let units: &[(u64, &str)] = if japanese() {
        &[(100_000_000, "億"), (10_000, "万")]
    } else {
        &[(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")]
    };
    let unit = units.iter().find(|(size, _)| count >= *size);
    let short = match unit {
        Some((size, sign)) => {
            let short = count as f64 / *size as f64;
            // One digit behind the point while there is one before it.
            let short = if short < 10.0 {
                format!("{short:.1}")
            } else {
                format!("{short:.0}")
            };
            format!("{}{sign}", short.trim_end_matches(".0"))
        }
        None => count.to_string(),
    };
    tr(format!("{short} tokens"), format!("{short}トークン"))
}

/// Everything a row can have, for the gallery: two accounts of one provider, of
/// which one is old and has a week that is used up, money with a limit and
/// without one, and what is paid by use, with prices and without.
#[cfg(test)]
pub fn sample() -> gtk::Box {
    let now = model::now();
    let window = |minutes, left_percent| QuotaWindow {
        minutes,
        models: None,
        left_percent,
        resets_at: Some(now + 3600),
        as_of: now,
    };
    let quota = |name: &str, mark: &str, account: Option<&str>, windows, extra, age| Quota {
        id: format!("{name} {account:?}"),
        provider: name.into(),
        name: name.into(),
        mark: mark.into(),
        account: account.map(Into::into),
        plan: Some("Max 5x".into()),
        windows,
        extra,
        seen: Vec::new(),
        as_of: now - age,
    };
    let extra = |kind, used, limit, left, unit: &str| QuotaExtra {
        kind,
        used,
        limit,
        left,
        unit: unit.into(),
    };
    let (more, credits) = (ExtraKind::Extra, ExtraKind::Credits);
    let spent = |name: &str, mark: &str, cost: Option<f64>| Spent {
        provider: name.into(),
        name: name.into(),
        mark: mark.into(),
        today: SpentSum {
            cost: cost.map(|cost| cost / 12.8),
            tokens: 1_200_000,
            unpriced: 0,
        },
        month: SpentSum {
            cost,
            tokens: 34_000_000,
            unpriced: 0,
        },
        seen: Vec::new(),
    };
    let of = UsageOverview {
        quotas: vec![
            quota(
                "Claude",
                "claude",
                Some("ann@example.com"),
                vec![window(300, 72), window(10080, 14)],
                vec![extra(more, Some(12.4), Some(50.0), None, "USD")],
                60,
            ),
            quota(
                "Claude",
                "claude",
                Some("ann.a.very.long.name@work.example.com"),
                vec![window(300, 0), window(10080, 0)],
                vec![extra(more, Some(3.0), None, None, "USD")],
                3 * 3600 + 60,
            ),
            quota(
                "Codex",
                "codex",
                None,
                vec![window(300, 100), window(10080, 88)],
                vec![extra(credits, None, None, Some(1234.0), "credits")],
                60,
            ),
        ],
        spent: vec![
            spent("Anthropic API", "claude", Some(41.0)),
            spent("OpenRouter", "opencode", None),
        ],
    };
    let usage = Usage::new();
    usage.show(&of, &[]);
    usage.root
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn window(minutes: u32, models: Option<&str>, left_percent: u8) -> QuotaWindow {
        QuotaWindow {
            minutes,
            models: models.map(Into::into),
            left_percent,
            resets_at: None,
            as_of: NOW,
        }
    }

    fn seen(machine: &str, harness: &str, age: u64) -> UsageSeen {
        UsageSeen {
            machine: machine.into(),
            harness: harness.into(),
            as_of: NOW - age,
        }
    }

    fn quota(windows: Vec<QuotaWindow>, age: u64) -> Quota {
        Quota {
            id: "a".into(),
            provider: "anthropic".into(),
            name: "Claude".into(),
            mark: "claude".into(),
            account: None,
            plan: Some("Max 5x".into()),
            windows,
            extra: Vec::new(),
            seen: vec![seen("a", "omp", age), seen("b", "claude", age + 60)],
            as_of: NOW - age,
        }
    }

    fn machines() -> [Machine; 2] {
        ["a", "b"].map(|id| Machine::new(id.into(), Some(id.to_uppercase())))
    }

    #[test]
    fn a_row_says_what_is_left_and_who_read_it() {
        let windows = vec![
            window(300, None, 72),
            window(10080, None, 0),
            window(10080, Some("Opus"), 40),
        ];
        let row = limited(&quota(windows, 180), &machines(), NOW);
        let labels: Vec<&str> = row.meters.iter().map(|meter| &*meter.label).collect();
        assert_eq!(labels, ["5h · 72 %", "Week · 0 %"]);
        assert_eq!(row.meters[1].left, 0);
        assert_eq!((&*row.account, &*row.age), ("", ""));
        assert_eq!(
            row.says,
            "Claude Max 5x\n5h: 72 % left\nWeek: 0 % left\nOpus week: 40 % left\n\
             Read 3 min ago by Oh My Pi on A. Also: Claude Code on B"
        );
    }

    #[test]
    fn old_numbers_say_so() {
        let at = |age| limited(&quota(vec![window(300, None, 5)], age), &machines(), NOW).age;
        assert_eq!(at(2 * 3600), "");
        assert_eq!(at(3 * 3600 + 59), "3 h ago");
        assert_eq!(at(50 * 3600), "2 d ago");
    }

    #[test]
    fn what_counts_single_models_shows_where_there_is_nothing_else() {
        let windows = vec![window(43200, Some("Gemini"), 40)];
        let row = limited(&quota(windows, 0), &machines(), NOW);
        assert_eq!(row.meters[0].label, "Gemini month · 40 %");
    }

    #[test]
    fn money_has_a_bar_only_with_a_limit() {
        let of = |kind, used, limit, left, unit: &str| {
            extra(&QuotaExtra {
                kind,
                used,
                limit,
                left,
                unit: unit.into(),
            })
            .map(|money| (money.text, money.left))
        };
        let (more, credits) = (ExtraKind::Extra, ExtraKind::Credits);
        assert_eq!(
            of(more, Some(12.4), Some(50.0), None, "USD"),
            Some(("Extra usage $12.40 of $50".into(), Some(0.752)))
        );
        assert_eq!(
            of(more, Some(12.4), None, None, "CHF"),
            Some(("Extra usage 12.40 CHF".into(), None))
        );
        assert_eq!(
            of(credits, None, None, Some(1234.0), "credits"),
            Some(("Credits 1,234 left".into(), None))
        );
        assert_eq!(of(ExtraKind::Unknown, Some(1.0), None, None, "USD"), None);
        // Spent beyond it.
        assert_eq!(
            of(more, Some(60.0), Some(50.0), None, "USD").unwrap().1,
            Some(0.0)
        );
    }

    #[test]
    fn what_is_paid_by_use_is_money_or_else_tokens() {
        let sum = |cost, tokens, unpriced| SpentSum {
            cost,
            tokens,
            unpriced,
        };
        let spent = |today, month| Spent {
            provider: "anthropic".into(),
            name: "Anthropic API".into(),
            mark: "claude".into(),
            today,
            month,
            seen: vec![seen("a", "omp", 0)],
        };
        let priced = spent(sum(Some(3.2), 9, 0), sum(Some(1041.0), 99, 1_200_000));
        let row = paid(&priced, &machines());
        let text = "Anthropic API · $3.20 today · $1,041 this month";
        assert_eq!(row.money[0].text, text);
        assert_eq!(
            row.says,
            format!(
                "{text}\nCounted by the agents from list prices; the bill may differ\n\
                 1.2M tokens have no price and are not in it\nOh My Pi on A"
            )
        );
        let unpriced = spent(sum(None, 0, 0), sum(None, 34_600, 34_600));
        let row = paid(&unpriced, &machines());
        assert_eq!(row.money[0].text, "Anthropic API · 35K tokens this month");
        assert!(!row.says.contains("prices"));
        let nothing = UsageOverview {
            quotas: Vec::new(),
            spent: vec![spent(sum(None, 0, 0), sum(None, 0, 0))],
        };
        assert_eq!(rows(&nothing, &machines(), NOW), []);
    }
}
