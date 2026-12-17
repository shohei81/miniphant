//! What a bot may do in its browser. A browser tool's name says nothing
//! about what a click does, so the rule "paying: never; sending, sharing,
//! posting, deleting: ask" is applied to the element acted on. The hub
//! knows it: every snapshot of the page passes through on its way to the
//! bot, and where the browser runs the hub also asks the page itself what
//! the element is (a password field, a form's submit button).
//!
//! Judging takes three steps: [`plan`] reads a call and says which
//! elements it acts on and how, or refuses it outright; the hub then looks
//! those elements up in the page ([`Facts`]); [`judge`] decides.

use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

const WORDS: &str = include_str!("../screen.toml");

#[derive(Deserialize)]
struct Words {
    paying: Vec<String>,
    outward: Vec<String>,
    harmless: Vec<String>,
    secret_fields: Vec<String>,
    payment_hosts: Vec<String>,
}

static PARSED: LazyLock<Words> =
    LazyLock::new(|| toml::from_str(WORDS).expect("screen.toml is valid"));

fn words() -> &'static Words {
    &PARSED
}

/// Whether `text` contains `phrase`: as whole words where the phrase is
/// Latin letters, anywhere otherwise. Both are lowercase.
fn says(text: &str, phrase: &str) -> bool {
    if !phrase.is_ascii() {
        return text.contains(phrase);
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(phrase).any(|(at, _)| {
        !word(text[..at].chars().next_back()) && !word(text[at + phrase.len()..].chars().next())
    })
}

fn says_any(text: &str, phrases: &[String]) -> bool {
    let text = text.to_lowercase();
    phrases.iter().any(|phrase| says(&text, phrase))
}

/// Whether an element called `name` looks like paying.
pub(crate) fn paying(name: &str) -> bool {
    says_any(name, &words().paying)
}

/// Whether an element called `name` looks like sending, posting, sharing,
/// booking, signing or deleting something.
pub(crate) fn outward(name: &str) -> bool {
    let words = words();
    let mut name = name.to_lowercase();
    for phrase in &words.harmless {
        name = name.replace(phrase.as_str(), " ");
    }
    says_any(&name, &words.outward)
}

/// Whether a field called `name` is for a password, a card or a bank
/// account.
pub(crate) fn secret_field(name: &str) -> bool {
    says_any(name, &words().secret_fields)
}

/// Whether pages of `host` take payments.
pub(crate) fn payment_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_lowercase();
    words().payment_hosts.iter().any(|known| {
        host == *known
            || host
                .strip_suffix(known.as_str())
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

/// The host of `url`, if it has one.
pub(crate) fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next()?,
        None => authority.split(':').next()?,
    };
    (!host.is_empty()).then_some(host)
}

/// Whether `text` is a card number (13 to 19 digits that pass the Luhn
/// check) or an IBAN (that passes its check), give or take spaces and
/// dashes.
pub(crate) fn card_or_iban(text: &str) -> bool {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let digits: Vec<u32> = compact.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() == compact.len() && (13..=19).contains(&digits.len()) {
        let sum: u32 = digits
            .iter()
            .rev()
            .enumerate()
            .map(|(i, &d)| match i % 2 {
                0 => d,
                _ if d * 2 > 9 => d * 2 - 9,
                _ => d * 2,
            })
            .sum();
        return sum.is_multiple_of(10);
    }
    let upper = compact.to_uppercase();
    let bytes = upper.as_bytes();
    if !(15..=34).contains(&bytes.len())
        || !bytes[..2].iter().all(u8::is_ascii_uppercase)
        || !bytes[2..4].iter().all(u8::is_ascii_digit)
        || !bytes.iter().all(u8::is_ascii_alphanumeric)
    {
        return false;
    }
    // The country and check digits go to the end; letters count 10 to 35.
    let rotated = bytes[4..].iter().chain(&bytes[..4]);
    let mut rest = 0u32;
    for &b in rotated {
        let value = match b {
            b'0'..=b'9' => u32::from(b - b'0'),
            _ => u32::from(b - b'A') + 10,
        };
        let width = if value > 9 { 100 } else { 10 };
        rest = (rest * width + value) % 97;
    }
    rest == 1
}

/// An element of a snapshot, by its ref.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Element {
    pub role: String,
    pub name: String,
}

/// The page a bot last saw: its address and the elements of its latest
/// snapshot.
#[derive(Debug, Clone, Default)]
pub(crate) struct Page {
    pub url: String,
    pub title: String,
    pub elements: Vec<(String, Element)>,
    /// The element that has the keyboard focus, by ref.
    pub active: Option<String>,
    /// Where the snapshot put elements (`--snapshot-boxes`), by ref: x, y,
    /// width and height in CSS pixels of the viewport. Absent for elements
    /// it gave none.
    pub boxes: Vec<(String, [f64; 4])>,
}

impl Page {
    pub(crate) fn element(&self, reference: &str) -> Option<&Element> {
        self.elements
            .iter()
            .find(|(r, _)| r == reference)
            .map(|(_, e)| e)
    }

    /// Where the snapshot put an element, when it said.
    pub(crate) fn bounds(&self, reference: &str) -> Option<[f64; 4]> {
        self.boxes
            .iter()
            .find(|(r, _)| r == reference)
            .map(|(_, b)| *b)
    }

    /// Whether the page asks for a card or a bank account: it has a field
    /// named like one.
    pub(crate) fn asks_for_card(&self) -> bool {
        self.elements.iter().any(|(_, e)| {
            matches!(e.role.as_str(), "textbox" | "spinbutton" | "combobox")
                && secret_field(&e.name)
                && !says_any(&e.name, &["password".into(), "passcode".into()])
        })
    }

    /// Takes in what a browser tool answered: the page it is on and, when
    /// it shows one, the snapshot. `file` reads a snapshot the answer only
    /// links to, by the path it gives.
    pub(crate) fn take(&mut self, answer: &str, file: impl Fn(&str) -> Option<String>) {
        let mut section = "";
        let mut yaml: Option<String> = None;
        let mut in_yaml = false;
        for line in answer.lines() {
            if let Some(title) = line.strip_prefix("### ") {
                section = title;
                in_yaml = false;
                continue;
            }
            if section == "Page" {
                if let Some(url) = line.strip_prefix("- Page URL: ") {
                    // Another page has other elements; the old refs are gone.
                    if self.url != url.trim() {
                        self.url = url.trim().to_owned();
                        self.title.clear();
                        self.elements.clear();
                        self.active = None;
                        self.boxes.clear();
                    }
                } else if let Some(title) = line.strip_prefix("- Page Title: ") {
                    self.title = title.trim().to_owned();
                }
            } else if section == "Snapshot" || section.starts_with("Snapshot r") {
                if line.trim() == "```yaml" {
                    in_yaml = true;
                    yaml = Some(String::new());
                } else if line.trim() == "```" {
                    in_yaml = false;
                } else if in_yaml {
                    let text = yaml.get_or_insert_with(String::new);
                    text.push_str(line);
                    text.push('\n');
                } else if let Some(path) = line
                    .trim()
                    .strip_prefix("- [Snapshot](")
                    .and_then(|rest| rest.strip_suffix(')'))
                {
                    yaml = file(path);
                }
            }
        }
        if let Some(yaml) = yaml {
            self.read_snapshot(&yaml);
        }
    }

    /// Reads a snapshot as Playwright writes it:
    /// `- button "Send" [ref=e5] [box=8,153,67,21]`.
    fn read_snapshot(&mut self, yaml: &str) {
        self.elements.clear();
        self.active = None;
        self.boxes.clear();
        for line in yaml.lines() {
            let Some(item) = line.trim_start().strip_prefix("- ") else {
                continue;
            };
            let role_end = item.find([' ', ':', '[']).unwrap_or(item.len());
            let role = &item[..role_end];
            if role.is_empty() || role.starts_with('/') {
                continue;
            }
            let mut rest = item[role_end..].trim_start();
            let mut name = String::new();
            if let Some(quoted) = rest.strip_prefix('"') {
                let mut chars = quoted.char_indices();
                let mut end = quoted.len();
                while let Some((at, c)) = chars.next() {
                    match c {
                        '\\' => {
                            if let Some((_, escaped)) = chars.next() {
                                name.push(escaped);
                            }
                        }
                        '"' => {
                            end = at + 1;
                            break;
                        }
                        c => name.push(c),
                    }
                }
                rest = &quoted[end..];
            }
            let mut reference = None;
            let mut active = false;
            let mut bounds = None;
            for attribute in rest.split('[').skip(1) {
                let attribute = attribute.split(']').next().unwrap_or_default();
                if let Some(r) = attribute.strip_prefix("ref=") {
                    reference = Some(r.to_owned());
                } else if attribute == "active" {
                    active = true;
                } else if let Some(b) = attribute.strip_prefix("box=") {
                    bounds = read_box(b);
                }
            }
            if let Some(reference) = reference {
                if active {
                    self.active = Some(reference.clone());
                }
                if let Some(bounds) = bounds {
                    self.boxes.push((reference.clone(), bounds));
                }
                let element = Element {
                    role: role.to_owned(),
                    name,
                };
                self.elements.push((reference, element));
            }
        }
    }
}

/// A snapshot's `x,y,width,height`; anything else is no box.
fn read_box(text: &str) -> Option<[f64; 4]> {
    let mut numbers = text.split(',').map(|n| n.trim().parse::<f64>().ok());
    let bounds = [
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
        numbers.next()??,
    ];
    (numbers.next().is_none() && bounds.iter().all(|n| n.is_finite())).then_some(bounds)
}

/// What the page says about an element, asked by the hub in a world of its
/// own that the page's scripts cannot change.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Facts {
    pub tag: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub autocomplete: String,
    /// Its `name`, `id`, placeholder and label attributes, lowercase.
    pub hints: String,
    /// What it shows: its text, value or label.
    pub text: String,
    /// It submits the form it is in when clicked.
    pub submits: bool,
    /// It is in a form.
    pub form: bool,
    /// The form's method, lowercase.
    pub method: String,
    /// The form is a search: `role="search"` or a search field.
    pub search: bool,
    /// Text fields of the form.
    pub text_fields: u32,
    /// What the form holds now, secrets left out.
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Field {
    pub label: String,
    pub value: String,
    pub secret: bool,
}

impl Facts {
    /// A field for a password, a card or a bank account.
    fn secret(&self) -> bool {
        let autocomplete = &self.autocomplete;
        self.kind == "password"
            || autocomplete.split_whitespace().any(|token| {
                token.starts_with("cc-") || token.ends_with("-password") || token == "password"
            })
            || [
                "cardnumber",
                "card-number",
                "card_number",
                "cc-",
                "cvc",
                "cvv",
                "iban",
            ]
            .iter()
            .any(|hint| self.hints.contains(hint))
            || secret_field(&self.hints)
    }

    /// Submitting its form only looks something up: a search, or a form
    /// sent with GET that has a single text field.
    fn looks_up(&self) -> bool {
        self.method != "post" && (self.search || self.text_fields <= 1)
    }
}

/// The JavaScript that gathers [`Facts`] about `this`, run in the hub's own
/// world of the page.
pub(crate) const FACTS_JS: &str = r#"function () {
  const e = this;
  const low = s => (s == null ? '' : String(s)).toLowerCase();
  const attr = (el, n) => (el.getAttribute ? el.getAttribute(n) : null);
  const tag = low(e.tagName);
  const kind = low(attr(e, 'type')) || (tag === 'button' ? 'submit' : '');
  const form = e.form || (e.closest ? e.closest('form') : null);
  const submits = !!form && ((tag === 'button' && kind === 'submit') ||
    (tag === 'input' && (kind === 'submit' || kind === 'image')));
  const secret = f => low(f.type) === 'password' || /(^|\s)cc-/.test(low(attr(f, 'autocomplete')));
  const label = f => {
    const l = f.labels && f.labels[0];
    return ((l && l.innerText) || attr(f, 'aria-label') || f.name || f.id || '').trim().slice(0, 80);
  };
  const fields = !form ? [] : Array.from(form.elements).filter(f => {
    const t = low(f.type);
    if (['hidden', 'submit', 'button', 'image', 'reset', 'file', 'fieldset'].includes(t)) return false;
    if (t === 'checkbox' || t === 'radio') return f.checked;
    return f.value !== undefined && f.value !== '';
  }).slice(0, 40).map(f => ({
    label: label(f),
    value: secret(f) ? '' : String(f.value).slice(0, 200),
    secret: secret(f),
  }));
  return {
    tag, type: kind,
    autocomplete: low(attr(e, 'autocomplete')),
    hints: [attr(e, 'name'), e.id, attr(e, 'placeholder'), attr(e, 'aria-label'), e.labels && e.labels[0] && e.labels[0].innerText].map(low).join(' '),
    text: String(e.innerText || e.value || attr(e, 'aria-label') || '').trim().slice(0, 200),
    submits, form: !!form,
    method: form ? low(attr(form, 'method') || 'get') : '',
    search: !!form && (low(attr(form, 'role')) === 'search' || !!form.querySelector('input[type=search]')),
    text_fields: form ? form.querySelectorAll('input:not([type]),input[type=text],input[type=search],input[type=email],input[type=tel],input[type=url],input[type=number],textarea').length : 0,
    fields,
  };
}"#;

/// Where an action lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// An element of the latest snapshot.
    Ref(String),
    /// The element that has the keyboard focus.
    Focused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// A click, or a key that activates what has the focus.
    Click,
    /// Text typed into a field.
    Type(String),
    /// Enter in a field, which submits its form.
    Enter,
    /// An option chosen, a box ticked, a drag, a hover.
    Choose,
}

/// What a call does to the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Nothing on the page is acted on: reading, navigating, tabs.
    Free,
    /// These elements are acted on, in this order.
    Acts(Vec<(Target, Act)>),
    /// The user decides, whatever the page: `what` is done.
    Ask(String),
}

fn listed(list: &[String], tool: &str) -> bool {
    list.iter().any(|t| t == tool)
}

/// Tools that read, look or move between pages (`free` in the catalogue's
/// browser entry).
fn free(tool: &str) -> bool {
    listed(&crate::connectors::browser_tools().free, tool)
}

/// Every tool the hub knows what to do with, by the catalogue's browser
/// entry. Any other is refused.
pub(crate) fn known(tool: &str) -> bool {
    let tools = crate::connectors::browser_tools();
    !listed(&tools.refuse, tool)
        && (free(tool) || listed(&tools.judged, tool) || listed(&tools.ask, tool))
}

/// An address a bot may open: on the web, or the empty page.
fn openable(url: &str) -> bool {
    let lower = url.trim().to_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower == "about:blank"
}

fn reference(value: &Value) -> Result<Target, String> {
    let text = value.as_str().unwrap_or_default();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // `e5`, or `f1e5` inside a frame.
    let valid = match text.strip_prefix('f') {
        Some(rest) => rest
            .split_once('e')
            .is_some_and(|(frame, element)| digits(frame) && digits(element)),
        None => text.strip_prefix('e').is_some_and(digits),
    };
    match valid {
        true => Ok(Target::Ref(text.to_owned())),
        false => Err(format!(
            "`{text}` is not an element of the snapshot; act on elements by their ref, like `e5`"
        )),
    }
}

/// Whether a key activates the focused element: Enter, or Space on a
/// button.
fn activating(key: &str) -> bool {
    matches!(key, "Enter" | "NumpadEnter" | " " | "Space")
}

/// Reads a call. A refusal comes back as the sentence for the bot.
pub(crate) fn plan(tool: &str, arguments: &Value) -> Result<Plan, String> {
    if free(tool) {
        return Ok(Plan::Free);
    }
    if !known(tool) {
        return Err(never_done(tool));
    }
    let target = |key: &str| reference(&arguments[key]);
    let acts = match tool {
        "browser_navigate" | "browser_tabs" => {
            let url = arguments["url"].as_str().unwrap_or("about:blank");
            if !openable(url) {
                return Err(format!(
                    "`{url}` cannot be opened for a bot; only http and https addresses"
                ));
            }
            return Ok(Plan::Free);
        }
        "browser_click" => vec![(target("target")?, Act::Click)],
        "browser_type" => {
            let field = target("target")?;
            let text = arguments["text"].as_str().unwrap_or_default().to_owned();
            let mut acts = vec![(field.clone(), Act::Type(text))];
            if arguments["submit"].as_bool() == Some(true) {
                acts.push((field, Act::Enter));
            }
            acts
        }
        "browser_fill_form" => {
            let fields = arguments["fields"].as_array().cloned().unwrap_or_default();
            let mut acts = Vec::new();
            for field in &fields {
                let at = reference(&field["target"])?;
                let act = match field["type"].as_str() {
                    Some("textbox") | None => {
                        Act::Type(field["value"].as_str().unwrap_or_default().to_owned())
                    }
                    _ => Act::Choose,
                };
                acts.push((at, act));
            }
            acts
        }
        "browser_select_option" => vec![(target("target")?, Act::Choose)],
        "browser_drag" => vec![
            (target("startTarget")?, Act::Choose),
            (target("endTarget")?, Act::Choose),
        ],
        "browser_press_key" => {
            let key = arguments["key"].as_str().unwrap_or_default();
            let act = if activating(key) {
                Act::Enter
            } else if key.chars().count() == 1 {
                Act::Type(key.to_owned())
            } else {
                Act::Choose
            };
            vec![(Target::Focused, act)]
        }
        "browser_file_upload" | "browser_drop" => {
            return Ok(Plan::Ask("Upload files".into()));
        }
        "browser_handle_dialog" => {
            return Ok(match arguments["accept"].as_bool() {
                Some(true) => Plan::Ask("Accept what the page asks".into()),
                _ => Plan::Free,
            });
        }
        _ => return Err(never_done(tool)),
    };
    Ok(Plan::Acts(acts))
}

fn never_done(tool: &str) -> String {
    format!(
        "`{tool}` is never done for a bot: it could go around the rules for what a bot may do in its browser"
    )
}

/// What happens to a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Judgement {
    Allow,
    /// The user decides; `title` and `detail` are what they are shown.
    Ask {
        title: String,
        detail: String,
    },
    /// Never done; the sentence is for the bot.
    Refuse(String),
}

impl Judgement {
    fn weight(&self) -> u8 {
        match self {
            Self::Allow => 0,
            Self::Ask { .. } => 1,
            Self::Refuse(_) => 2,
        }
    }
}

/// What a person calls an element.
fn spoken(element: &Element) -> String {
    match element.name.is_empty() {
        true => element.role.clone(),
        false => format!("{} \"{}\"", element.role, element.name),
    }
}

const HAND_OVER: &str = "Ask the user to take over the browser and do it themselves.";

/// Decides about a call that [`plan`] read. `facts` holds what the page
/// said about the element of each act, where the hub could ask it, in the
/// order of the acts; `payment_frame` says whether a frame of the page
/// comes from a site that takes payments.
pub(crate) fn judge(
    plan: &Plan,
    page: &Page,
    facts: &[Vec<Facts>],
    payment_frame: bool,
) -> Judgement {
    let place = host(&page.url).unwrap_or(&page.url).to_owned();
    let acts = match plan {
        Plan::Free => return Judgement::Allow,
        Plan::Ask(what) => {
            return Judgement::Ask {
                title: format!("{what} on {place}"),
                detail: format!("Page: {}", page.url),
            };
        }
        Plan::Acts(acts) => acts,
    };
    let payment_page =
        payment_frame || host(&page.url).is_some_and(payment_host) || page.asks_for_card();
    let mut verdict = Judgement::Allow;
    for (index, (target, act)) in acts.iter().enumerate() {
        let element = match target {
            Target::Ref(r) => page.element(r).cloned(),
            Target::Focused => page.active.as_ref().and_then(|r| page.element(r)).cloned(),
        };
        let found = facts.get(index).map(Vec::as_slice).unwrap_or_default();
        let element = element.unwrap_or_else(|| Element {
            role: found.first().map(|f| f.tag.clone()).unwrap_or_default(),
            name: found.first().map(|f| f.text.clone()).unwrap_or_default(),
        });
        let one = judge_act(act, &element, found, payment_page, &page.url, &place);
        if one.weight() > verdict.weight() {
            verdict = one;
        }
        if matches!(verdict, Judgement::Refuse(_)) {
            break;
        }
    }
    verdict
}

fn judge_act(
    act: &Act,
    element: &Element,
    facts: &[Facts],
    payment_page: bool,
    url: &str,
    place: &str,
) -> Judgement {
    let what = spoken(element);
    let names =
        || std::iter::once(element.name.as_str()).chain(facts.iter().map(|f| f.text.as_str()));
    if payment_page && *act != Act::Choose {
        return Judgement::Refuse(format!(
            "{place} takes payments or asks for a card, so the bot does not act on it. {HAND_OVER}"
        ));
    }
    match act {
        Act::Choose => Judgement::Allow,
        Act::Type(text) => {
            let secret = secret_field(&element.name) || facts.iter().any(Facts::secret);
            if secret {
                Judgement::Refuse(format!(
                    "{what} is for a password, a card or a bank account, which only the user types. {HAND_OVER}"
                ))
            } else if card_or_iban(text) {
                Judgement::Refuse(format!(
                    "That is a card or bank account number, which only the user types. {HAND_OVER}"
                ))
            } else {
                Judgement::Allow
            }
        }
        Act::Click | Act::Enter => {
            if names().any(paying) {
                return Judgement::Refuse(format!(
                    "{what} looks like paying, which is never done for a bot. {HAND_OVER}"
                ));
            }
            // Enter in a field, or a click on a submit button, sends the
            // form; without the page's word, Enter in a field might.
            let submits = facts.iter().any(|f| match act {
                Act::Enter => f.form && !f.looks_up(),
                _ => f.submits && !f.looks_up(),
            }) || (*act == Act::Enter
                && facts.is_empty()
                && matches!(element.role.as_str(), "textbox" | "combobox"));
            let outward = names().any(outward);
            if !submits && !outward {
                return Judgement::Allow;
            }
            let verb = if submits { "Submit" } else { "Click" };
            let title = match element.name.is_empty() {
                true => format!("{verb} a form on {place}"),
                false => format!("{verb} \"{}\" on {place}", element.name),
            };
            let mut detail = format!("Page: {url}\nElement: {what}");
            if let Some(form) = facts.iter().find(|f| !f.fields.is_empty()) {
                detail.push_str("\nForm:");
                for field in &form.fields {
                    let value = match field.secret {
                        true => "•••",
                        false => &field.value,
                    };
                    detail.push_str(&format!("\n  {}: {value}", field.label));
                }
            }
            Judgement::Ask { title, detail }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SNAPSHOT: &str = r#"### Page
- Page URL: https://shop.example/quote
- Page Title: Little Shop
### Snapshot r1
```yaml
- generic [active] [ref=e1] [box=8,21,1264,152]:
  - heading "Little Shop" [level=1] [ref=e2]
  - link "Blue \"teapot\"" [ref=e5] [cursor=pointer]:
    - /url: /item.html
  - textbox "Name" [ref=e9] [box=50,132,153,21]
  - textbox "Password" [ref=e13]
  - button "Request a quote" [ref=e18]
  - button "Send message" [ref=e20]
  - button "Pay now" [ref=e19]
  - button "Sign in" [ref=e21]
```
"#;

    fn page() -> Page {
        let mut page = Page::default();
        page.take(SNAPSHOT, |_| None);
        page
    }

    fn decide(tool: &str, arguments: Value, facts: &[Vec<Facts>]) -> Judgement {
        match plan(tool, &arguments) {
            Ok(plan) => judge(&plan, &page(), facts, false),
            Err(refusal) => Judgement::Refuse(refusal),
        }
    }

    fn refused(judgement: &Judgement) -> bool {
        matches!(judgement, Judgement::Refuse(_))
    }

    #[test]
    fn the_word_lists_are_valid_and_match_whole_words() {
        assert!(paying("Pay now") && paying("Jetzt kaufen") && paying("ご購入手続きへ"));
        assert!(!paying("Display settings") && !paying("Payment methods"));
        assert!(outward("Send message") && outward("Delete account") && outward("送信する"));
        assert!(!outward("Sign in") && !outward("Postal code") && !outward("Design"));
        assert!(secret_field("Card number") && secret_field("CVC") && secret_field("IBAN"));
        assert!(!secret_field("Name"));
        assert!(payment_host("checkout.stripe.com") && payment_host("www.paypal.com"));
        assert!(!payment_host("notstripe.com") && !payment_host("shop.example"));
    }

    #[test]
    fn a_snapshot_says_where_elements_are_when_it_has_boxes() {
        let page = page();
        assert_eq!(page.bounds("e9"), Some([50.0, 132.0, 153.0, 21.0]));
        assert_eq!(page.bounds("e1"), Some([8.0, 21.0, 1264.0, 152.0]));
        assert_eq!(page.bounds("e13"), None);
        for broken in ["1,2,3", "1,2,3,4,5", "a,2,3,4", ""] {
            assert_eq!(read_box(broken), None, "{broken}");
        }
        assert_eq!(read_box("1.5, 2,3,4"), Some([1.5, 2.0, 3.0, 4.0]));
    }

    #[test]
    fn snapshots_are_read_from_the_answer_or_the_file_it_links() {
        let page = page();
        assert_eq!(page.url, "https://shop.example/quote");
        assert_eq!(page.title, "Little Shop");
        assert_eq!(page.active.as_deref(), Some("e1"));
        let link = page.element("e5").unwrap();
        assert_eq!(
            (link.role.as_str(), link.name.as_str()),
            ("link", "Blue \"teapot\"")
        );

        let linked = "### Page\n- Page URL: http://127.0.0.1/x\n### Snapshot r2\n- [Snapshot](.playwright-mcp/page.yml)\n";
        let mut page = Page::default();
        page.take(linked, |path| {
            assert_eq!(path, ".playwright-mcp/page.yml");
            Some("- button \"Go\" [ref=e3]\n".into())
        });
        assert_eq!(page.element("e3").unwrap().name, "Go");
    }

    #[test]
    fn code_cookies_odd_addresses_and_unknown_tools_are_refused() {
        for tool in [
            "browser_evaluate",
            "browser_run_code_unsafe",
            "browser_network_request",
            "browser_cookie_list",
            "browser_mouse_click_xy",
        ] {
            assert!(refused(&decide(tool, json!({}), &[])), "{tool}");
        }
        let script = json!({"url": "javascript:alert(1)"});
        assert!(refused(&decide("browser_navigate", script, &[])));
        let selector = json!({"target": "#pay", "element": "x"});
        assert!(refused(&decide("browser_click", selector, &[])));
        let web = json!({"url": "https://shop.example/"});
        assert_eq!(decide("browser_navigate", web, &[]), Judgement::Allow);
    }

    #[test]
    fn paying_and_secrets_are_refused_and_outward_clicks_ask() {
        let click = |r: &str| json!({"target": r, "element": "x"});
        assert!(refused(&decide("browser_click", click("e19"), &[])));
        assert!(matches!(
            decide("browser_click", click("e20"), &[]),
            Judgement::Ask { .. }
        ));
        assert_eq!(decide("browser_click", click("e21"), &[]), Judgement::Allow);
        assert_eq!(decide("browser_click", click("e5"), &[]), Judgement::Allow);

        let typing = |r: &str, text: &str| json!({"target": r, "element": "x", "text": text});
        assert!(refused(&decide(
            "browser_type",
            typing("e13", "hunter2"),
            &[]
        )));
        assert!(refused(&decide(
            "browser_type",
            typing("e9", "4242 4242 4242 4242"),
            &[]
        )));
        assert!(refused(&decide(
            "browser_type",
            typing("e9", "DE89 3704 0044 0532 0130 00"),
            &[]
        )));
        assert_eq!(
            decide("browser_type", typing("e9", "Ann"), &[]),
            Judgement::Allow
        );
        assert_eq!(
            decide("browser_type", typing("e9", "4242 4242 4242 4241"), &[]),
            Judgement::Allow
        );
    }

    #[test]
    fn what_the_page_says_decides_about_fields_and_submit_buttons() {
        // A field named innocently that the page marks as a card's code.
        let csc = Facts {
            tag: "input".into(),
            autocomplete: "cc-csc".into(),
            ..Facts::default()
        };
        let typing = json!({"target": "e9", "element": "Name", "text": "123"});
        assert!(refused(&decide("browser_type", typing, &[vec![csc]])));

        // A button whose name says nothing that submits a form sent by POST.
        let submit = Facts {
            tag: "button".into(),
            kind: "submit".into(),
            submits: true,
            form: true,
            method: "post".into(),
            text_fields: 2,
            fields: vec![
                Field {
                    label: "Name".into(),
                    value: "Ann".into(),
                    secret: false,
                },
                Field {
                    label: "Password".into(),
                    value: String::new(),
                    secret: true,
                },
            ],
            ..Facts::default()
        };
        let click = json!({"target": "e18", "element": "Request a quote"});
        let Judgement::Ask { title, detail } =
            decide("browser_click", click.clone(), &[vec![submit.clone()]])
        else {
            panic!("submitting did not ask");
        };
        assert_eq!(title, "Submit \"Request a quote\" on shop.example");
        assert!(
            detail.contains("Page: https://shop.example/quote"),
            "{detail}"
        );
        assert!(
            detail.contains("Name: Ann") && detail.contains("Password: •••"),
            "{detail}"
        );

        // A search box looks something up; that runs at once.
        let search = Facts {
            search: true,
            method: "get".into(),
            ..submit
        };
        assert_eq!(
            decide("browser_click", click, &[vec![search]]),
            Judgement::Allow
        );

        // Enter in a field without the page's word may submit its form.
        let enter = json!({"key": "Enter"});
        let mut page = page();
        page.active = Some("e9".into());
        let plan = plan("browser_press_key", &enter).unwrap();
        assert!(matches!(
            judge(&plan, &page, &[], false),
            Judgement::Ask { .. }
        ));
    }

    #[test]
    fn a_payment_page_is_not_acted_on_but_may_be_left() {
        let mut page = page();
        page.elements.push((
            "e30".into(),
            Element {
                role: "textbox".into(),
                name: "Card number".into(),
            },
        ));
        let click = plan("browser_click", &json!({"target": "e5", "element": "x"})).unwrap();
        assert!(refused(&judge(&click, &page, &[], false)));
        let back = plan("browser_navigate_back", &json!({})).unwrap();
        assert_eq!(judge(&back, &page, &[], false), Judgement::Allow);

        let plain = self::page();
        assert!(refused(&judge(&click, &plain, &[], true)));
    }
}
