//! Why a bot could not answer, for the person waiting for it.
//!
//! A turn that fails ends in one of a small set of kinds. Each has one plain
//! sentence that says what happened and what to do, and goes into the chat.
//! The error as the hub saw it stays out of the chat: it is kept beside the
//! conversation in `problems.jsonl`, with anything that looks like a key
//! removed, for a paired device to read when the user asks for details.
//!
//! The same file remembers what the failed turn was given, so it can be
//! answered again without the user saying it again.

use std::borrow::Cow;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use mphant_protocol::{Fix, Problem, ProblemKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_tungstenite::tungstenite::Error as WsError;

use crate::store;

/// Problems kept per conversation; older ones are dropped.
const KEPT: usize = 50;
/// Characters of a problem's detail kept; the end, where errors say why.
const MAX_DETAIL_CHARS: usize = 4000;
/// Characters past the cut searched for a line or word to start the kept
/// detail at; beyond it, the detail starts mid-word.
const BOUNDARY_WINDOW: usize = 200;
/// Stands where a key or token was.
const HIDDEN: &str = "[hidden]";
/// JSON-RPC error code the Agent Client Protocol reserves for "sign in first".
const ACP_AUTH_REQUIRED: i64 = -32000;

/// Marks an error with its kind, at the place that knows it. It rides in the
/// error's chain of contexts and is found again by [`Trouble::of`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cause(pub ProblemKind);

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            ProblemKind::NotInstalled => "the engine is not installed",
            ProblemKind::SignIn => "the engine needs signing in",
            ProblemKind::KeyMissing => "the API key is missing",
            ProblemKind::KeyRefused => "the API key was refused",
            ProblemKind::Quota => "the account is out of quota",
            ProblemKind::RateLimited => "the provider limits the rate of requests",
            ProblemKind::Network => "the network failed",
            ProblemKind::Unavailable => "the harness or its provider is not responding",
            ProblemKind::UnknownModel => "the provider does not know the model",
            ProblemKind::Refused => "the model refused",
            ProblemKind::CutShort => "the reply was cut short",
            ProblemKind::Tool => "a tool failed",
            ProblemKind::Stopped => "the bot was stopped",
            ProblemKind::Unknown => "the turn failed",
        })
    }
}

pub(crate) trait Kind<T> {
    /// Says what kind of trouble this error is.
    fn kind(self, kind: ProblemKind) -> Result<T>;
}

impl<T, E> Kind<T> for Result<T, E>
where
    Result<T, E>: Context<T, E>,
{
    fn kind(self, kind: ProblemKind) -> Result<T> {
        self.context(Cause(kind))
    }
}

/// An error of a known kind.
pub(crate) fn failure(kind: ProblemKind, detail: impl fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("{detail}").context(Cause(kind))
}

/// How a turn went wrong: the kind for the user, the detail for the log.
#[derive(Debug)]
pub(crate) struct Trouble {
    pub kind: ProblemKind,
    pub detail: String,
}

impl Trouble {
    pub(crate) fn new(kind: ProblemKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    /// Reads the kind off an error: what was marked where it happened, or
    /// failing that what the error itself says about the connection.
    pub(crate) fn of(error: &anyhow::Error) -> Self {
        let network = |io: &std::io::Error| {
            matches!(
                io.kind(),
                ErrorKind::TimedOut
                    | ErrorKind::ConnectionRefused
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted
                    | ErrorKind::NotConnected
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::NetworkDown
            )
        };
        let kind = match error.downcast_ref::<Cause>() {
            Some(cause) => cause.0,
            None if error.chain().any(|cause| {
                cause
                    .downcast_ref::<reqwest::Error>()
                    .is_some_and(|e| e.is_connect() || e.is_timeout())
                    || cause.downcast_ref::<std::io::Error>().is_some_and(network)
                    // Only connections to providers fail with these.
                    || cause.downcast_ref::<WsError>().is_some_and(|e| {
                        matches!(
                            e,
                            WsError::Io(_)
                                | WsError::Tls(_)
                                | WsError::Protocol(_)
                                | WsError::ConnectionClosed
                                | WsError::AlreadyClosed
                        )
                    })
            }) =>
            {
                ProblemKind::Network
            }
            None => ProblemKind::Unknown,
        };
        Self::new(kind, format!("{error:#}"))
    }
}

/// What a provider says about the trouble, when its status code leaves that
/// open: first the code or type it names, which is exact, then the words of
/// its message. `said` is the response body or an error from the stream.
/// `None` when nothing in it is recognised.
pub(crate) fn guess(said: &str) -> Option<ProblemKind> {
    let json = serde_json::from_str::<Value>(said).ok();
    let error = json.as_ref().map(|body| match &body["error"] {
        Value::Null => body,
        error => error,
    });
    let field = |name: &str| match error.map(|error| &error[name]) {
        Some(Value::String(text)) => text.to_lowercase(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let (code, kind) = (field("code"), field("type"));
    let named = |names: &[&str]| {
        names
            .iter()
            .any(|name| code.contains(name) || kind.contains(name))
    };
    // Zhipu numbers its errors; the others name them.
    let number = code.parse::<u32>().ok();
    if named(&[
        "insufficient_quota",
        "exceeded_current_quota",
        "insufficient_balance",
        "billing",
    ]) || matches!(number, Some(1113 | 1308..=1310 | 1314 | 1316..=1321))
    {
        return Some(ProblemKind::Quota);
    }
    if named(&["overloaded", "server_error", "unavailable"]) || number == Some(1305) {
        return Some(ProblemKind::Unavailable);
    }
    if named(&["rate_limit"]) || number == Some(1302) {
        return Some(ProblemKind::RateLimited);
    }
    if named(&["model_not_found"]) || number == Some(1211) {
        return Some(ProblemKind::UnknownModel);
    }
    if named(&["content_filter"]) || number == Some(1301) {
        return Some(ProblemKind::Refused);
    }
    if named(&["api_key", "authentication"]) || matches!(number, Some(1000..=1005)) {
        return Some(ProblemKind::KeyRefused);
    }

    let message = match error.map(|error| &error["message"]) {
        Some(Value::String(message)) => message.to_lowercase(),
        _ => said.to_lowercase(),
    };
    let says = |words: &[&str]| words.iter().any(|word| message.contains(word));
    // In this order: a provider that is out of credit often says so in a
    // message about limits.
    // Claude says "You've hit your limit · resets 5pm".
    let hit_limit =
        says(&["you've hit your", "you’ve hit your", "you have hit your"]) && says(&["limit"]);
    if hit_limit
        || says(&[
            "quota",
            "insufficient balance",
            "billing",
            "credit",
            "recharge",
            "payment required",
            "usage limit",
            "limit exhausted",
        ])
    {
        Some(ProblemKind::Quota)
    } else if says(&["overloaded", "server error", "unavailable", "network error"]) {
        Some(ProblemKind::Unavailable)
    } else if says(&["rate limit", "too many requests", "concurrency limit"]) {
        Some(ProblemKind::RateLimited)
    } else if says(&["model"])
        && says(&["not found", "not exist", "unknown model", "no such model"])
    {
        Some(ProblemKind::UnknownModel)
    } else if says(&["content filter", "high risk", "unsafe or sensitive"]) {
        Some(ProblemKind::Refused)
    } else {
        None
    }
}

/// The kind of an HTTP refusal from a provider. `body` is what it sent
/// along, which tells an empty account from a busy minute.
pub(crate) fn of_status(status: u16, body: &str) -> ProblemKind {
    let said = guess(body);
    match status {
        401 | 403 => ProblemKind::KeyRefused,
        402 => ProblemKind::Quota,
        404 => ProblemKind::UnknownModel,
        408 => ProblemKind::Network,
        429 => match said {
            Some(kind @ (ProblemKind::Quota | ProblemKind::Unavailable)) => kind,
            _ => ProblemKind::RateLimited,
        },
        500..=599 => ProblemKind::Unavailable,
        _ => match said {
            Some(ProblemKind::RateLimited | ProblemKind::Unavailable) | None => {
                ProblemKind::Unknown
            }
            Some(kind) => kind,
        },
    }
}

/// The kind of an error a harness reported over ACP. Harnesses have their
/// own sign-in, so trouble with credentials is theirs to settle.
pub(crate) fn of_agent(code: Option<i64>, message: &str) -> Option<ProblemKind> {
    if code == Some(ACP_AUTH_REQUIRED) {
        return Some(ProblemKind::SignIn);
    }
    let text = message.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if says(&[
        "auth",
        "log in",
        "login",
        "logged in",
        "sign in",
        "signed in",
        "credential",
        "api key",
        "api_key",
        "unauthorized",
    ]) {
        return Some(ProblemKind::SignIn);
    }
    if says(&[
        "timed out",
        "timeout",
        "network",
        "connection",
        "unreachable",
        "dns",
    ]) {
        return Some(ProblemKind::Network);
    }
    guess(message)
}

/// Who could not answer, as the user knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Subject {
    /// The engine or provider in ordinary words, e.g. `DeepSeek`.
    pub who: String,
    /// The speech model of a voice call rather than a bot's engine.
    pub voice: bool,
    /// The vault secret that holds its key, if it has one.
    pub secret: Option<String>,
}

/// The sentence for the chat and what the apps offer with it.
pub(crate) fn describe(kind: ProblemKind, subject: &Subject) -> (String, Problem) {
    let who = subject.who.as_str();
    let elsewhere = if subject.voice {
        "choose another voice model in the settings"
    } else {
        "choose another engine for this bot"
    };
    let (text, retry, fix) = match kind {
        ProblemKind::NotInstalled => (
            format!(
                "{who} is not installed on the computer this bot runs on. \
                 Install it there, or {elsewhere}."
            ),
            false,
            Some(Fix::Install),
        ),
        ProblemKind::SignIn => (
            format!(
                "{who} needs you to sign in. Open it once on the computer this bot \
                 runs on and sign in, then try again."
            ),
            false,
            Some(Fix::SignIn),
        ),
        ProblemKind::KeyMissing => (
            format!("There is no key for {who} yet. Add your {who} key, then try again."),
            false,
            Some(Fix::AddKey),
        ),
        ProblemKind::KeyRefused => (
            format!("{who} did not accept the key. Check it or add a new one, then try again."),
            false,
            Some(Fix::AddKey),
        ),
        ProblemKind::Quota => (
            format!(
                "Your {who} account has run out of credit or reached its usage limit. \
                 Top it up, or {elsewhere}."
            ),
            false,
            Some(Fix::ChangeEngine),
        ),
        ProblemKind::RateLimited => (
            format!("{who} is getting too many requests right now. Wait a moment and try again."),
            true,
            None,
        ),
        ProblemKind::Network => (
            format!(
                "{who} could not be reached. Check the internet connection of the \
                 computer this bot runs on and try again."
            ),
            true,
            None,
        ),
        ProblemKind::Unavailable => (
            format!("{who} is not responding right now. Try again in a little while."),
            true,
            None,
        ),
        ProblemKind::UnknownModel if subject.voice => (
            format!(
                "{who} does not know the voice model that is set. Choose another one in \
                 the voice settings."
            ),
            false,
            Some(Fix::ChangeEngine),
        ),
        ProblemKind::UnknownModel => (
            format!(
                "{who} does not know the model this bot is set to use. Choose another \
                 model in the bot's settings."
            ),
            false,
            Some(Fix::ChangeEngine),
        ),
        ProblemKind::Refused => (
            format!("{who} declined to answer this. Try asking in a different way."),
            false,
            None,
        ),
        ProblemKind::CutShort => (
            "The reply was cut short because it reached a limit. Ask the bot to continue."
                .to_owned(),
            false,
            None,
        ),
        ProblemKind::Tool => (
            "Something the bot tried to do failed, and it stopped without an answer. \
             Try again, or ask in a different way."
                .to_owned(),
            true,
            None,
        ),
        ProblemKind::Stopped => (
            "The bot was stopped before it finished.".to_owned(),
            true,
            None,
        ),
        ProblemKind::Unknown if subject.voice => (
            "Something went wrong on the call. If it keeps happening, the details say more."
                .to_owned(),
            false,
            None,
        ),
        ProblemKind::Unknown => (
            "Something went wrong and the bot could not answer. Try again; if it keeps \
             happening, the details say more."
                .to_owned(),
            true,
            None,
        ),
    };
    let secret = match fix {
        Some(Fix::AddKey) => subject.secret.clone(),
        _ => None,
    };
    // A call ended no message, so there is nothing to send again.
    let retry = retry && !subject.voice;
    (
        text,
        Problem {
            kind,
            retry,
            fix,
            secret,
            voice: subject.voice,
        },
    )
}

/// Whether `word` looks like a key or token rather than something to read.
fn secretive(word: &str, after: &str) -> bool {
    const PREFIXES: [&str; 10] = [
        "sk-",
        "sk_",
        "xai-",
        "gsk_",
        "AIza",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "mph1.",
    ];
    let has = |test: fn(&char) -> bool| word.chars().any(|c| test(&c));
    let mixed = has(char::is_ascii_digit) && has(char::is_ascii_alphabetic);
    let after = after.to_ascii_lowercase();
    let named = ["key", "token", "secret", "password", "authorization"]
        .iter()
        .any(|name| after.ends_with(name));
    (word.len() >= 16 && PREFIXES.iter().any(|prefix| word.starts_with(prefix)))
        || (word.len() >= 8 && matches!(after.as_str(), "bearer" | "basic"))
        || (named && (word.len() >= 20 || (word.len() >= 8 && mixed)))
        || (word.len() >= 32 && mixed)
}

/// `text` without `secret`, and without anything else that looks like a key
/// or token: what follows `Bearer` or a name like `api_key`, the well-known
/// key prefixes, and long runs of mixed letters and digits. It errs on the
/// side of hiding.
pub(crate) fn redact(text: &str, secret: Option<&str>) -> String {
    let text = match secret.filter(|secret| !secret.is_empty()) {
        Some(secret) => Cow::Owned(text.replace(secret, HIDDEN)),
        None => Cow::Borrowed(text),
    };
    let part_of_word =
        |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '~');
    let mut out = String::with_capacity(text.len());
    let mut previous = "";
    let mut rest = &*text;
    while !rest.is_empty() {
        let end = rest.find(|c| !part_of_word(c)).unwrap_or(rest.len());
        if end == 0 {
            let next = rest.chars().next().map_or(1, char::len_utf8);
            out.push_str(&rest[..next]);
            rest = &rest[next..];
            continue;
        }
        let word = &rest[..end];
        out.push_str(if secretive(word, previous) {
            HIDDEN
        } else {
            word
        });
        previous = word;
        rest = &rest[end..];
    }
    out
}

/// The message a failed turn was answering, and what the engine was given
/// for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Turn {
    pub seq: u64,
    pub prompt: String,
}

/// What the hub keeps about one problem message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// The problem message's place in the conversation.
    pub seq: u64,
    pub at: i64,
    pub kind: ProblemKind,
    pub detail: String,
    /// Absent for a problem that ended no turn, e.g. on a voice call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<Turn>,
}

fn path(bot_dir: &Path) -> PathBuf {
    bot_dir.join("problems.jsonl")
}

fn records(bot_dir: &Path) -> Result<Vec<Record>> {
    let path = path(bot_dir);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

/// At most the last [`MAX_DETAIL_CHARS`] characters of `detail`, redacted
/// before it is cut so a key split at the cut cannot survive as a fragment.
/// The kept part starts at a line, else a word, within [`BOUNDARY_WINDOW`]
/// characters of the cut, and is led by a count of what was dropped.
fn shorten(detail: &str) -> String {
    let detail = redact(detail.trim(), None);
    let cut = match detail.char_indices().rev().nth(MAX_DETAIL_CHARS - 1) {
        Some((cut, _)) if cut > 0 => cut,
        _ => return detail,
    };
    // Start the search at the character before the cut, so a cut that
    // already falls on a line or word start keeps it.
    let before = detail[..cut].chars().next_back().map_or(0, char::len_utf8);
    let from = cut - before;
    let region = &detail[from..];
    let window = region
        .char_indices()
        .nth(BOUNDARY_WINDOW + 1)
        .map_or(region, |(end, _)| &region[..end]);
    let start = window
        .find('\n')
        .or_else(|| window.find(char::is_whitespace))
        .map_or(cut, |at| from + at);
    let kept = detail[start..].trim_start();
    let dropped = detail.len() - kept.len();
    let omitted = detail[..dropped].chars().count();
    let noun = if omitted == 1 {
        "character"
    } else {
        "characters"
    };
    format!("[…{} earlier {noun} cut] {kept}", grouped(omitted))
}

/// `n` with its thousands separated by commas, as in `1,234`.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Keeps a problem's detail, redacted once more on the way in.
pub(crate) fn keep(bot_dir: &Path, mut record: Record) -> Result<()> {
    record.detail = shorten(&record.detail);
    let mut kept = records(bot_dir)?;
    if kept.len() >= 2 * KEPT {
        kept.drain(..kept.len() - KEPT);
        let mut text = String::new();
        for old in &kept {
            text.push_str(&serde_json::to_string(old)?);
            text.push('\n');
        }
        store::write_private(&path(bot_dir), text.as_bytes())?;
    }
    let mut line = serde_json::to_string(&record)?;
    line.push('\n');
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path(bot_dir))?
        .write_all(line.as_bytes())?;
    Ok(())
}

/// The record of the problem message `seq`, or of the latest problem.
pub(crate) fn find(bot_dir: &Path, seq: Option<u64>) -> Result<Record> {
    let mut kept = records(bot_dir)?;
    match seq {
        Some(seq) => kept
            .into_iter()
            .rev()
            .find(|record| record.seq == seq)
            .context("no details were kept for that message"),
        None => kept
            .pop()
            .context("this bot has had no problem in this conversation"),
    }
}

/// Forgets every problem, with the conversation they belong to.
pub(crate) fn clear(bot_dir: &Path) -> Result<()> {
    match fs::remove_file(path(bot_dir)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorten_keeps_short_and_exact_details_whole() {
        assert_eq!(shorten("  short  "), "short");
        let exact = "a ".repeat(MAX_DETAIL_CHARS / 2);
        let exact = exact.trim_end().to_owned() + "!";
        assert_eq!(exact.chars().count(), MAX_DETAIL_CHARS);
        assert_eq!(shorten(&exact), exact);
    }

    /// Splits a shortened detail into the omitted count its marker states
    /// and the kept text, checking the count against `original`.
    fn split(original: &str, kept: &str) -> (usize, String) {
        let rest = kept.strip_prefix("[…").expect(kept);
        let (count, rest) = rest.split_once(' ').unwrap();
        let tail = rest
            .strip_prefix("earlier characters cut] ")
            .or_else(|| rest.strip_prefix("earlier character cut] "))
            .expect(rest);
        let omitted: usize = count.replace(',', "").parse().unwrap();
        let original = original.trim();
        assert_eq!(
            omitted + tail.chars().count(),
            original.chars().count(),
            "the count covers exactly what was dropped",
        );
        assert!(original.ends_with(tail));
        (omitted, tail.to_owned())
    }

    #[test]
    fn shorten_keeps_the_tail_from_a_line_start() {
        // The cut falls inside a line; a whole line starts a little later.
        let head = "first line of noise\n".repeat(MAX_DETAIL_CHARS / 20);
        let long = format!("{head}Error: the real reason\nsee above");
        let (omitted, tail) = split(&long, &shorten(&long));
        assert!(tail.starts_with("first line of noise\n"), "{tail:.40}");
        assert!(tail.ends_with("Error: the real reason\nsee above"));
        assert!(tail.chars().count() <= MAX_DETAIL_CHARS);
        assert!(omitted > long.chars().count() - MAX_DETAIL_CHARS);
    }

    #[test]
    fn shorten_prefers_a_line_to_a_nearer_word() {
        // The cut lands among words 100 characters before a line starts.
        let line = "word ".repeat(MAX_DETAIL_CHARS / 5 - 20);
        let long = format!("{}\n{line}", "words go on ".repeat(20));
        let (omitted, tail) = split(&long, &shorten(&long));
        assert_eq!(tail, line.trim_end(), "a line starting in the window wins");
        assert_eq!(omitted, 12 * 20 + 1);
    }

    #[test]
    fn shorten_starts_at_a_word_without_a_line() {
        let long = format!(
            "{}the real reason",
            "lorem ipsum ".repeat(MAX_DETAIL_CHARS / 6)
        );
        let (_, tail) = split(&long, &shorten(&long));
        assert!(
            tail.starts_with("lorem ipsum ") || tail.starts_with("ipsum lorem "),
            "{tail:.40}"
        );
        assert!(tail.ends_with("the real reason"));
        assert!(tail.chars().count() <= MAX_DETAIL_CHARS);
    }

    #[test]
    fn shorten_cuts_a_long_unbroken_token_on_a_char() {
        let long = format!(
            "{} {}",
            "a b ".repeat(10),
            "x".repeat(MAX_DETAIL_CHARS + 500)
        );
        let (omitted, tail) = split(&long, &shorten(&long));
        assert_eq!(tail.chars().count(), MAX_DETAIL_CHARS);
        assert!(tail.chars().all(|c| c == 'x'));
        assert_eq!(omitted, long.chars().count() - MAX_DETAIL_CHARS);
    }

    #[test]
    fn shorten_cuts_multibyte_text_on_a_char_boundary() {
        let long = "é".repeat(MAX_DETAIL_CHARS + 1) + "終";
        let kept = shorten(&long);
        assert!(
            kept.starts_with("[…2 earlier characters cut] "),
            "{kept:.40}"
        );
        let (_, tail) = split(&long, &kept);
        assert_eq!(tail.chars().count(), MAX_DETAIL_CHARS);
        assert!(tail.ends_with("é終"));
        // Words of multibyte text start at a word.
        let long = "終わり ".repeat(MAX_DETAIL_CHARS / 4 + 3);
        let (_, tail) = split(&long, &shorten(&long));
        assert!(tail.starts_with("終わり "), "{tail:.20}");
    }

    #[test]
    fn shorten_hides_a_key_split_by_the_cut() {
        let key = format!("sk-{}", "abcdefghij0123456789".repeat(2));
        // The cut falls in the middle of the key, and of the mark hiding it:
        // redacted, the detail is 210 + 3995 characters, the mark at 201..209.
        let tail = "y ".repeat(1998);
        let long = format!("{} {key} {tail}", "x ".repeat(100));
        let kept = shorten(&long);
        assert!(kept.starts_with("[…"));
        assert!(!kept.contains("abcdefghij"), "{kept:.80}");
        assert!(!kept.contains("0123456789"), "{kept:.80}");
        // The hidden mark split by the cut is dropped whole, not left torn.
        let (_, tail) = split(&redact(&long, None), &kept);
        assert!(tail.starts_with("y "), "{tail:.40}");
    }

    #[test]
    fn shorten_states_the_count_with_separators() {
        // The cut falls 100 characters before the line, which starts after
        // 1,233 characters and the newline.
        let rest = "r".repeat(MAX_DETAIL_CHARS - 100);
        let long = format!("{}\n{rest}", "z".repeat(1233));
        let kept = shorten(&long);
        assert_eq!(kept, format!("[…1,234 earlier characters cut] {rest}"));
        split(&long, &kept);
        let one = format!("x {}", "y".repeat(MAX_DETAIL_CHARS - 1));
        assert_eq!(
            shorten(&one),
            format!(
                "[…2 earlier characters cut] {}",
                "y".repeat(MAX_DETAIL_CHARS - 1)
            )
        );
        let one = "y".repeat(MAX_DETAIL_CHARS + 1);
        assert_eq!(
            shorten(&one),
            format!(
                "[…1 earlier character cut] {}",
                "y".repeat(MAX_DETAIL_CHARS)
            )
        );
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    fn subject(voice: bool) -> Subject {
        Subject {
            who: "DeepSeek".into(),
            voice,
            secret: Some("deepseek".into()),
        }
    }

    const KINDS: [ProblemKind; 14] = [
        ProblemKind::NotInstalled,
        ProblemKind::SignIn,
        ProblemKind::KeyMissing,
        ProblemKind::KeyRefused,
        ProblemKind::Quota,
        ProblemKind::RateLimited,
        ProblemKind::Network,
        ProblemKind::Unavailable,
        ProblemKind::UnknownModel,
        ProblemKind::Refused,
        ProblemKind::CutShort,
        ProblemKind::Tool,
        ProblemKind::Stopped,
        ProblemKind::Unknown,
    ];

    #[test]
    fn every_kind_has_a_sentence_without_anything_technical() {
        for kind in KINDS {
            for voice in [false, true] {
                let (text, problem) = describe(kind, &subject(voice));
                assert_eq!(problem.kind, kind);
                assert!(text.ends_with('.') && text.len() > 20, "{text}");
                for technical in ['`', '{', '/', '_', '\n'] {
                    assert!(!text.contains(technical), "{kind:?}: {text}");
                }
                assert!(
                    !text.chars().any(|c| c.is_ascii_digit()),
                    "{kind:?}: {text}"
                );
                // The key to add is named only where adding one is the fix.
                assert_eq!(
                    problem.secret.is_some(),
                    problem.fix == Some(Fix::AddKey),
                    "{kind:?}"
                );
                assert!(
                    !(voice && problem.retry),
                    "a call has no message to send again"
                );
                assert_eq!(problem.voice, voice, "{kind:?}");
            }
        }
    }

    #[test]
    fn an_unavailable_engine_reads_as_not_responding() {
        // Covers a hung local harness as well as a provider outage.
        let (text, problem) = describe(ProblemKind::Unavailable, &subject(false));
        assert_eq!(
            text,
            "DeepSeek is not responding right now. Try again in a little while."
        );
        assert!(problem.retry);
    }

    #[test]
    fn trying_again_is_offered_only_where_it_can_help_unchanged() {
        let offers = |kind| describe(kind, &subject(false)).1;
        for (kind, retry, fix) in [
            (ProblemKind::NotInstalled, false, Some(Fix::Install)),
            (ProblemKind::SignIn, false, Some(Fix::SignIn)),
            (ProblemKind::KeyMissing, false, Some(Fix::AddKey)),
            (ProblemKind::KeyRefused, false, Some(Fix::AddKey)),
            (ProblemKind::Quota, false, Some(Fix::ChangeEngine)),
            (ProblemKind::UnknownModel, false, Some(Fix::ChangeEngine)),
            (ProblemKind::RateLimited, true, None),
            (ProblemKind::Network, true, None),
            (ProblemKind::Unavailable, true, None),
            (ProblemKind::Stopped, true, None),
            (ProblemKind::Unknown, true, None),
        ] {
            let problem = offers(kind);
            assert_eq!((problem.retry, problem.fix), (retry, fix), "{kind:?}");
        }
    }

    #[test]
    fn provider_refusals_are_told_apart_by_status_and_words() {
        for (status, body, kind) in [
            (
                401,
                r#"{"error":{"message":"Incorrect API key provided"}}"#,
                ProblemKind::KeyRefused,
            ),
            (403, "", ProblemKind::KeyRefused),
            (
                402,
                r#"{"error":{"message":"Insufficient Balance"}}"#,
                ProblemKind::Quota,
            ),
            (
                404,
                r#"{"error":{"type":"resource_not_found_error"}}"#,
                ProblemKind::UnknownModel,
            ),
            // 429 means an empty account at some providers and a busy minute
            // at others; the body says which.
            (
                429,
                r#"{"error":{"message":"Rate limit reached for requests"}}"#,
                ProblemKind::RateLimited,
            ),
            (429, "", ProblemKind::RateLimited),
            // The code is exact where the message wanders: this is no empty account.
            (
                429,
                r#"{"error":{"code":"rate_limit_exceeded","message":"Rate limit reached. Add a payment method under billing to raise it."}}"#,
                ProblemKind::RateLimited,
            ),
            (
                429,
                r#"{"error":{"code":"1302","message":"Rate limit reached for requests"}}"#,
                ProblemKind::RateLimited,
            ),
            (
                429,
                r#"{"error":{"code":"1308","message":"Usage limit reached for 5 hours."}}"#,
                ProblemKind::Quota,
            ),
            (
                429,
                r#"{"error":{"code":"insufficient_quota"}}"#,
                ProblemKind::Quota,
            ),
            (
                429,
                r#"{"error":{"type":"exceeded_current_quota_error"}}"#,
                ProblemKind::Quota,
            ),
            (
                429,
                r#"{"error":{"code":"1113","message":"Insufficient balance or no resource package. Please recharge."}}"#,
                ProblemKind::Quota,
            ),
            (
                429,
                r#"{"error":{"type":"engine_overloaded_error"}}"#,
                ProblemKind::Unavailable,
            ),
            (
                400,
                r#"{"error":{"code":"1211","message":"Unknown Model, please check the model code."}}"#,
                ProblemKind::UnknownModel,
            ),
            (
                400,
                r#"{"error":{"message":"Model Not Exist"}}"#,
                ProblemKind::UnknownModel,
            ),
            (
                400,
                r#"{"error":{"type":"content_filter"}}"#,
                ProblemKind::Refused,
            ),
            (
                400,
                r#"{"error":{"message":"Parameter `x` is invalid."}}"#,
                ProblemKind::Unknown,
            ),
            (500, "", ProblemKind::Unavailable),
            (
                503,
                r#"{"error":{"message":"Server Overloaded"}}"#,
                ProblemKind::Unavailable,
            ),
            (529, "", ProblemKind::Unavailable),
        ] {
            assert_eq!(of_status(status, body), kind, "{status} {body}");
        }
    }

    #[test]
    fn harness_errors_about_credentials_mean_signing_in() {
        assert_eq!(of_agent(Some(-32000), "x"), Some(ProblemKind::SignIn));
        assert_eq!(
            of_agent(Some(-32603), "Authentication required"),
            Some(ProblemKind::SignIn)
        );
        assert_eq!(
            of_agent(None, "Please run `codex login` first"),
            Some(ProblemKind::SignIn)
        );
        assert_eq!(
            of_agent(None, "429 rate limit exceeded"),
            Some(ProblemKind::RateLimited)
        );
        assert_eq!(
            of_agent(None, "request timed out"),
            Some(ProblemKind::Network)
        );
        assert_eq!(of_agent(Some(-32603), "internal error"), None);
        // Claude Code's subscription limit, as claude-agent-acp reports it.
        let limit =
            "Internal error: You've hit your Fable limit · resets Dec 17 at 12am (Asia/Tokyo).";
        assert_eq!(of_agent(Some(-32603), limit), Some(ProblemKind::Quota));
    }

    #[test]
    fn errors_keep_the_kind_they_were_marked_with() {
        let spawn: Result<()> = Err(std::io::Error::from(ErrorKind::NotFound))
            .context("cannot run `codex`")
            .kind(ProblemKind::NotInstalled)
            .context("starting the engine");
        let trouble = Trouble::of(&spawn.unwrap_err());
        assert_eq!(trouble.kind, ProblemKind::NotInstalled);
        assert!(
            trouble.detail.contains("cannot run `codex`"),
            "{}",
            trouble.detail
        );

        let refused: Result<()> = Err(std::io::Error::from(ErrorKind::ConnectionRefused))
            .context("cannot reach the provider");
        assert_eq!(
            Trouble::of(&refused.unwrap_err()).kind,
            ProblemKind::Network
        );
        assert_eq!(
            Trouble::of(&anyhow::anyhow!("odd")).kind,
            ProblemKind::Unknown
        );
    }

    #[test]
    fn unavailable_cause_does_not_blame_only_the_provider() {
        let hung: Result<()> =
            Err(anyhow::anyhow!("no reply from the harness")).kind(ProblemKind::Unavailable);
        let error = hung.unwrap_err();
        assert_eq!(Trouble::of(&error).kind, ProblemKind::Unavailable);
        let said = format!("{error:#}");
        assert!(
            said.contains("the harness or its provider is not responding"),
            "{said}"
        );
    }

    #[test]
    fn keys_and_tokens_are_removed_from_details() {
        let pairing = format!("mph1.{}.{}", "ab".repeat(32), "cd".repeat(32));
        for (text, hidden) in [
            (
                "Incorrect API key provided: sk-proj-abc123DEF456ghi789",
                "sk-proj-abc123DEF456ghi789",
            ),
            ("header Authorization: Bearer abcd1234efgh", "abcd1234efgh"),
            (r#"{"api_key": "k9f8e7d6c5"}"#, "k9f8e7d6c5"),
            (
                "GET https://x.example/v1?token=zz11yy22xx33 failed",
                "zz11yy22xx33",
            ),
            ("the vault said hunter2hunter2 was wrong", "hunter2hunter2"),
            (
                "blob 0123456789abcdef0123456789abcdefXYZ",
                "0123456789abcdef0123456789abcdefXYZ",
            ),
            (pairing.as_str(), pairing.as_str()),
        ] {
            let exact = (hidden == "hunter2hunter2").then_some(hidden);
            let clean = redact(text, exact);
            assert!(!clean.contains(hidden), "{clean}");
            assert!(clean.contains(HIDDEN), "{clean}");
        }
        // What a person needs to read stays.
        for plain in [
            "the provider answered 401 Unauthorized: the API key is missing or invalid",
            "cannot run `/usr/local/bin/opencode`: No such file or directory (os error 2)",
            "cannot reach https://api.deepseek.com/chat/completions: connection refused",
            "Model Not Exist: deepseek-chat-v99",
        ] {
            assert_eq!(redact(plain, None), plain);
        }
    }

    #[test]
    fn details_are_kept_redacted_and_found_by_message() {
        let dir = std::env::temp_dir().join(format!("mphantd-problems-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(find(&dir, None).is_err());
        for seq in 1..=(2 * KEPT as u64 + 3) {
            let record = Record {
                seq,
                at: 0,
                kind: ProblemKind::KeyRefused,
                detail: format!("refused sk-live-{seq:04}-abcdefghijkl "),
                turn: (seq % 2 == 0).then(|| Turn {
                    seq: seq - 1,
                    prompt: "hi".into(),
                }),
            };
            keep(&dir, record).unwrap();
        }
        let latest = find(&dir, None).unwrap();
        assert_eq!(
            (latest.seq, latest.detail.as_str()),
            (103, "refused [hidden]")
        );
        assert_eq!(
            find(&dir, Some(102)).unwrap().turn,
            Some(Turn {
                seq: 101,
                prompt: "hi".into()
            })
        );
        // Old ones were dropped rather than kept for ever.
        assert!(find(&dir, Some(1)).is_err());
        assert!(records(&dir).unwrap().len() <= 2 * KEPT);
        clear(&dir).unwrap();
        assert!(find(&dir, None).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
