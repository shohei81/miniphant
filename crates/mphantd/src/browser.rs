//! A browser of each bot's own (docs/computer-use.md, milestone 1). The
//! connector `browser` is Playwright MCP, started per bot and pointed at a
//! Chromium the hub starts on the bot's profile in `<home>/browsers/<bot>/`.
//! Every call passes [`crate::screen`]'s rules first; one that waits for
//! the user shows them the page with the element marked. Devices watch the
//! browser and take it over through the hub's own connection to it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mphant_protocol::{
    ApprovalPicture, BrowserInput, MAX_APPROVAL_PICTURE_BYTES, MAX_MESSAGE_BYTES, PointerAction,
    PointerButton,
};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use crate::apps::{self, App, Fault, Outcome, Rule, Server};
use crate::cdp::{Chrome, Endpoint};
use crate::devices::Device;
use crate::screen::{self, Act, Facts, Judgement, Page, Plan, Target};
use crate::{APPROVAL_TIMEOUT, Denied, Hub, Verdict};

/// The connector that is a bot's browser.
pub(crate) const NAME: &str = "browser";
/// A browser nobody used for this long is closed, like an engine.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// How often idle browsers are looked for.
const IDLE_CHECK: Duration = Duration::from_secs(60);
/// The longest a device holds a bot's browser.
const TAKEOVER: Duration = Duration::from_secs(15 * 60);
/// The widest frame sent to devices.
const FRAME_WIDTH: u32 = 1280;
/// How long the hub asks the page about an element before it judges
/// without the page's word.
const FACTS_TIMEOUT: Duration = Duration::from_secs(5);
/// Elements of the same role and name looked at for one action.
const MAX_MATCHES: usize = 5;
/// The widest picture on an approval.
const PICTURE_WIDTH: f64 = 800.0;
/// How an approval's picture is taken, until one fits in
/// [`MAX_APPROVAL_PICTURE_BYTES`]: a share of [`PICTURE_WIDTH`] and a JPEG
/// quality.
const PICTURE_TRIES: [(f64, u32); 3] = [(1.0, 70), (1.0, 45), (0.6, 40)];
/// How far the mark on an approval's picture reaches around the element,
/// in CSS pixels.
const MARK_MARGIN: f64 = 4.0;

/// What a device watching a bot's browser sees.
#[derive(Clone)]
pub(crate) enum Screen {
    Closed,
    Open(Option<Arc<Shot>>),
}

/// One frame of a bot's browser.
pub(crate) struct Shot {
    pub(crate) seq: u64,
    pub(crate) jpeg: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) url: String,
    pub(crate) title: String,
    /// Page pixels per frame pixel, across and down.
    scale: (f64, f64),
}

/// The Playwright MCP server of one bot, and where it reaches the browser.
struct Run {
    app: App,
    server: Server,
    endpoint: Endpoint,
}

/// Who holds a bot's browser: the connection that took it over, and which
/// take-over that was.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Taken {
    connection: u64,
    take: u64,
}

/// Everything of one bot's browser.
pub(crate) struct Slot {
    bot: String,
    run: tokio::sync::Mutex<Option<Run>>,
    chrome: Mutex<Option<Arc<Chrome>>>,
    /// The page as the bot last saw it.
    page: Mutex<Page>,
    /// The hub's sessions with the browser's tabs, by target.
    sessions: Mutex<HashMap<String, String>>,
    /// The tab the bot or the user last acted in.
    tab: Mutex<Option<String>>,
    screen: watch::Sender<Screen>,
    next_frame: AtomicU64,
    watchers: AtomicUsize,
    /// The tab being sent to watchers, and the task that sends it.
    screencast: Mutex<Option<(String, JoinHandle<()>)>>,
    /// The task telling the browser a screencast is over; the next one
    /// starts after it.
    stopping: Mutex<Option<JoinHandle<()>>>,
    taken: watch::Sender<Option<Taken>>,
    used: Mutex<Instant>,
}

impl Slot {
    fn new(bot: &str) -> Self {
        Self {
            bot: bot.to_owned(),
            run: tokio::sync::Mutex::new(None),
            chrome: Mutex::new(None),
            page: Mutex::new(Page::default()),
            sessions: Mutex::new(HashMap::new()),
            tab: Mutex::new(None),
            screen: watch::Sender::new(Screen::Closed),
            next_frame: AtomicU64::new(1),
            watchers: AtomicUsize::new(0),
            screencast: Mutex::new(None),
            stopping: Mutex::new(None),
            taken: watch::Sender::new(None),
            used: Mutex::new(Instant::now()),
        }
    }

    fn chrome(&self) -> Option<Arc<Chrome>> {
        self.chrome
            .lock()
            .expect("chrome lock")
            .clone()
            .filter(|c| c.alive())
    }

    fn touch(&self) {
        *self.used.lock().expect("used lock") = Instant::now();
    }

    fn stop_screencast(&self) {
        let cast = self.screencast.lock().expect("screencast lock").take();
        self.end_cast(cast);
    }

    /// Ends a screencast: its task stops, and the browser is told so the
    /// tab can be cast again.
    fn end_cast(&self, cast: Option<(String, JoinHandle<()>)>) {
        let Some((target, task)) = cast else {
            return;
        };
        task.abort();
        let tab = self
            .sessions
            .lock()
            .expect("sessions lock")
            .get(&target)
            .cloned();
        let (Some(tab), Some(chrome), Ok(runtime)) =
            (tab, self.chrome(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        let mut stopping = self.stopping.lock().expect("stopping lock");
        let before = stopping.take();
        *stopping = Some(runtime.spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            // A tab that is gone has no screencast left.
            let _ = chrome
                .send(Some(&tab), "Page.stopScreencast", json!({}))
                .await;
        }));
    }

    /// Closes the browser and its server; the profile stays.
    async fn close(&self) {
        *self.run.lock().await = None;
        self.stop_screencast();
        let chrome = self.chrome.lock().expect("chrome lock").take();
        self.sessions.lock().expect("sessions lock").clear();
        *self.tab.lock().expect("tab lock") = None;
        if let Some(chrome) = chrome {
            chrome.close().await;
        }
        self.screen.send_replace(Screen::Closed);
    }
}

/// Every bot's browser.
#[derive(Default)]
pub(crate) struct Browsers {
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    next_take: AtomicU64,
    next_connection: AtomicU64,
}

impl Browsers {
    fn slot(&self, bot: &str) -> Arc<Slot> {
        self.slots
            .lock()
            .expect("browsers lock")
            .entry(bot.to_owned())
            .or_insert_with(|| Arc::new(Slot::new(bot)))
            .clone()
    }

    fn existing(&self, bot: &str) -> Option<Arc<Slot>> {
        self.slots.lock().expect("browsers lock").get(bot).cloned()
    }

    /// Whether the bot's browser is open.
    pub(crate) fn open(&self, bot: &str) -> bool {
        self.existing(bot)
            .is_some_and(|slot| slot.chrome().is_some())
    }

    /// A number for a connection, to tell who took a browser over.
    pub(crate) fn connection(&self) -> u64 {
        self.next_connection.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// A connection's look at a bot's browser. Dropping it stops the frames
/// once nobody watches.
pub(crate) struct Watching {
    pub(crate) bot: String,
    pub(crate) screen: watch::Receiver<Screen>,
    /// The frame sent and not yet seen.
    pub(crate) unseen: Option<u64>,
    /// The last frame sent.
    pub(crate) sent: u64,
    slot: Arc<Slot>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        if self.slot.watchers.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.slot.stop_screencast();
        }
    }
}

/// A connection's hold on a bot's browser it took over. Dropping it hands
/// the browser back.
pub(crate) struct Hold {
    slot: Arc<Slot>,
    taken: Taken,
}

impl Drop for Hold {
    fn drop(&mut self) {
        let taken = self.taken;
        self.slot
            .taken
            .send_if_modified(|held| match *held == Some(taken) {
                true => {
                    *held = None;
                    true
                }
                false => false,
            });
    }
}

/// The browser program bots' browsers run: the configured one, else
/// Chrome, Edge or Chromium where they are usually installed, else the
/// Chromium of Playwright (`npx playwright install chromium`).
pub(crate) fn find(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(program) = configured {
        return program.is_file().then(|| program.to_owned());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        let apps = [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Chromium.app/Contents/MacOS/Chromium",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        ];
        for app in apps {
            candidates.push(Path::new("/Applications").join(app));
            if let Some(home) = &home {
                candidates.push(home.join("Applications").join(app));
            }
        }
    } else {
        let names = [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
        ];
        let path = std::env::var_os("PATH").unwrap_or_default();
        for dir in std::env::split_paths(&path) {
            candidates.extend(names.iter().map(|name| dir.join(name)));
        }
    }
    let cache = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH")
        .map(PathBuf::from)
        .or_else(|| {
            let home = home.as_ref()?;
            Some(match cfg!(target_os = "macos") {
                true => home.join("Library/Caches/ms-playwright"),
                false => home.join(".cache/ms-playwright"),
            })
        });
    if let Some(cache) = cache
        && let Ok(entries) = std::fs::read_dir(&cache)
    {
        let mut builds: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("chromium-"))
            })
            .collect();
        // The newest first.
        builds.sort();
        for build in builds.iter().rev() {
            for inside in [
                "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                "chrome-mac-x64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
                "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
                "chrome-linux64/chrome",
                "chrome-linux/chrome",
            ] {
                candidates.push(build.join(inside));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Width and height of a JPEG, from its frame header.
fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    while at + 9 < data.len() {
        if data[at] != 0xFF {
            return None;
        }
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        let frame = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if frame {
            let height = u16::from_be_bytes([data[at + 5], data[at + 6]]);
            let width = u16::from_be_bytes([data[at + 7], data[at + 8]]);
            return Some((u32::from(width), u32::from(height)));
        }
        at += 2 + length;
    }
    None
}

/// The tab the bot works in: the last one showing the page it last saw,
/// else the one it or the user last acted in, else the first. The user's
/// own navigation leaves the bot's URL behind, and a fresh browser has a
/// blank tab besides the one the bot opens.
async fn current_tab(slot: &Slot, chrome: &Chrome, url: &str) -> Result<String> {
    let targets = chrome
        .send(Some(&chrome.session), "Target.getTargets", json!({}))
        .await?;
    let pages: Vec<&Value> = targets["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "page")
        .collect();
    let last = slot.tab.lock().expect("tab lock").clone();
    let target = pages
        .iter()
        .rev()
        .find(|t| !url.is_empty() && t["url"] == url)
        .or_else(|| {
            pages
                .iter()
                .find(|t| last.as_deref().is_some_and(|l| t["targetId"] == l))
        })
        .or(pages.first())
        .and_then(|t| t["targetId"].as_str())
        .map(str::to_owned)
        .context("the browser has no tab open")?;
    *slot.tab.lock().expect("tab lock") = Some(target.clone());
    Ok(target)
}

/// The hub's session with a tab, attached once.
async fn session(slot: &Slot, chrome: &Chrome, target: &str) -> Result<String> {
    if let Some(session) = slot.sessions.lock().expect("sessions lock").get(target) {
        return Ok(session.clone());
    }
    let attached = chrome
        .send(
            Some(&chrome.session),
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
        )
        .await?;
    let session = attached["sessionId"]
        .as_str()
        .context("the browser gave no session for the tab")?
        .to_owned();
    chrome
        .send(Some(&session), "Page.enable", json!({}))
        .await?;
    slot.sessions
        .lock()
        .expect("sessions lock")
        .insert(target.to_owned(), session.clone());
    Ok(session)
}

/// What the page says about the elements a call acts on, and whether a
/// frame of it comes from a site that takes payments. What cannot be
/// learnt is left out; the rules then go by the snapshot alone.
async fn ask_page(
    slot: &Slot,
    chrome: &Chrome,
    page: &Page,
    plan: &Plan,
) -> (Vec<Vec<Facts>>, bool) {
    let Plan::Acts(acts) = plan else {
        return (Vec::new(), false);
    };
    let looked = timeout(FACTS_TIMEOUT, async {
        let target = current_tab(slot, chrome, &page.url).await?;
        let tab = match session(slot, chrome, &target).await {
            Ok(tab) => tab,
            Err(_) => {
                // The tab went away and another took its place.
                slot.sessions.lock().expect("sessions lock").remove(&target);
                session(slot, chrome, &target).await?
            }
        };
        let frames = chrome.send(Some(&tab), "Page.getFrameTree", json!({})).await?;
        let payment = frame_urls(&frames["frameTree"])
            .iter()
            .any(|url| screen::host(url).is_some_and(screen::payment_host));
        let world = chrome
            .send(
                Some(&tab),
                "Page.createIsolatedWorld",
                json!({ "frameId": frames["frameTree"]["frame"]["id"], "worldName": "miniphant" }),
            )
            .await?;
        let context = world["executionContextId"].clone();
        let mut all = Vec::new();
        for (target, _) in acts {
            let objects = match target {
                Target::Ref(r) => match page.element(r) {
                    Some(element) if !element.name.is_empty() => {
                        by_role_and_name(chrome, &tab, &context, &element.role, &element.name)
                            .await
                            .unwrap_or_default()
                    }
                    _ => Vec::new(),
                },
                Target::Focused => {
                    let focused = chrome
                        .send(
                            Some(&tab),
                            "Runtime.evaluate",
                            json!({ "expression": "document.activeElement", "contextId": context }),
                        )
                        .await?;
                    focused["result"]["objectId"]
                        .as_str()
                        .map(str::to_owned)
                        .into_iter()
                        .collect()
                }
            };
            let mut facts = Vec::new();
            for object in objects {
                let called = chrome
                    .send(
                        Some(&tab),
                        "Runtime.callFunctionOn",
                        json!({ "objectId": object, "functionDeclaration": screen::FACTS_JS, "returnByValue": true }),
                    )
                    .await?;
                if let Ok(found) = serde_json::from_value(called["result"]["value"].clone()) {
                    facts.push(found);
                }
            }
            all.push(facts);
        }
        anyhow::Ok((all, payment))
    })
    .await;
    match looked {
        Ok(Ok(found)) => found,
        Ok(Err(e)) => {
            eprintln!(
                "mphd: cannot ask the page of `{}` about it: {e:#}",
                slot.bot
            );
            (Vec::new(), false)
        }
        Err(_) => (Vec::new(), false),
    }
}

/// The addresses of a frame tree's frames.
fn frame_urls(tree: &Value) -> Vec<String> {
    let mut urls = vec![tree["frame"]["url"].as_str().unwrap_or_default().to_owned()];
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        urls.extend(frame_urls(child));
    }
    urls
}

/// The elements of the tab with that role and accessible name, by their
/// backend node ids, at most [`MAX_MATCHES`].
async fn nodes_by_role_and_name(
    chrome: &Chrome,
    tab: &str,
    role: &str,
    name: &str,
) -> Result<Vec<u64>> {
    let document = chrome
        .send(Some(tab), "DOM.getDocument", json!({ "depth": 0 }))
        .await?;
    let found = chrome
        .send(
            Some(tab),
            "Accessibility.queryAXTree",
            json!({ "backendNodeId": document["root"]["backendNodeId"], "accessibleName": name, "role": role }),
        )
        .await?;
    Ok(found["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| node["backendDOMNodeId"].as_u64())
        .take(MAX_MATCHES)
        .collect())
}

/// The elements of the tab with that role and accessible name, as objects
/// of the hub's world.
async fn by_role_and_name(
    chrome: &Chrome,
    tab: &str,
    context: &Value,
    role: &str,
    name: &str,
) -> Result<Vec<String>> {
    let mut objects = Vec::new();
    for backend in nodes_by_role_and_name(chrome, tab, role, name).await? {
        let resolved = chrome
            .send(
                Some(tab),
                "DOM.resolveNode",
                json!({ "backendNodeId": backend, "executionContextId": context }),
            )
            .await?;
        if let Some(object) = resolved["object"]["objectId"].as_str() {
            objects.push(object.to_owned());
        }
    }
    Ok(objects)
}

/// A rectangle of the viewport in CSS pixels: x, y, width, height.
type Rect = [f64; 4];

/// The part of the page a tab shows, in CSS pixels of the page.
struct Viewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Viewport {
    fn shows(&self, rect: &Rect) -> bool {
        rect[0] < self.width
            && rect[1] < self.height
            && rect[0] + rect[2] > 0.0
            && rect[1] + rect[3] > 0.0
    }
}

async fn viewport(chrome: &Chrome, tab: &str) -> Result<Viewport> {
    let metrics = chrome
        .send(Some(tab), "Page.getLayoutMetrics", json!({}))
        .await?;
    let view = &metrics["cssVisualViewport"];
    let size = |key: &str| view[key].as_f64().filter(|n| *n >= 1.0);
    Ok(Viewport {
        x: view["pageX"].as_f64().unwrap_or_default(),
        y: view["pageY"].as_f64().unwrap_or_default(),
        width: size("clientWidth").context("the page has no viewport")?,
        height: size("clientHeight").context("the page has no viewport")?,
    })
}

/// Where an element is in the viewport: its border box.
async fn node_rect(chrome: &Chrome, tab: &str, node: u64) -> Option<Rect> {
    let model = chrome
        .send(
            Some(tab),
            "DOM.getBoxModel",
            json!({ "backendNodeId": node }),
        )
        .await
        .ok()?;
    let quad: Vec<f64> = model["model"]["border"]
        .as_array()?
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    if quad.len() != 8 {
        return None;
    }
    let span = |from: usize| {
        quad.iter()
            .skip(from)
            .step_by(2)
            .fold((f64::MAX, f64::MIN), |(low, high), &n| {
                (low.min(n), high.max(n))
            })
    };
    let ((left, right), (top, bottom)) = (span(0), span(1));
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

/// The element an approval is about: that of the last click or Enter, the
/// act that sends, else of the last act.
fn deciding(plan: &Plan) -> Option<&Target> {
    let Plan::Acts(acts) = plan else {
        return None;
    };
    acts.iter()
        .rev()
        .find(|(_, act)| matches!(act, Act::Click | Act::Enter))
        .or(acts.last())
        .map(|(target, _)| target)
}

/// The element that has the keyboard focus, by its backend node id, asked
/// in a world of the hub's own.
async fn focused_node(chrome: &Chrome, tab: &str, frame: &Value) -> Result<Option<u64>> {
    let world = chrome
        .send(
            Some(tab),
            "Page.createIsolatedWorld",
            json!({ "frameId": frame, "worldName": "miniphant" }),
        )
        .await?;
    let focused = chrome
        .send(
            Some(tab),
            "Runtime.evaluate",
            json!({ "expression": "document.activeElement", "contextId": world["executionContextId"] }),
        )
        .await?;
    let Some(object) = focused["result"]["objectId"].as_str() else {
        return Ok(None);
    };
    let node = chrome
        .send(Some(tab), "DOM.describeNode", json!({ "objectId": object }))
        .await?;
    Ok(node["node"]["backendNodeId"].as_u64())
}

/// The element to mark on an approval's picture and where it is. Of
/// several with the same role and name, the one nearest where the snapshot
/// put the element, else the first in view.
async fn mark_target(
    chrome: &Chrome,
    tab: &str,
    page: &Page,
    plan: &Plan,
    frame: &Value,
    view: &Viewport,
) -> Result<Option<(u64, Rect)>> {
    let (nodes, hint) = match deciding(plan) {
        None => return Ok(None),
        Some(Target::Ref(r)) => match page.element(r) {
            Some(element) if !element.name.is_empty() => (
                nodes_by_role_and_name(chrome, tab, &element.role, &element.name).await?,
                page.bounds(r),
            ),
            _ => return Ok(None),
        },
        Some(Target::Focused) => (
            focused_node(chrome, tab, frame)
                .await?
                .into_iter()
                .collect(),
            page.active.as_deref().and_then(|r| page.bounds(r)),
        ),
    };
    let mut placed = Vec::new();
    for node in nodes {
        if let Some(rect) = node_rect(chrome, tab, node).await {
            placed.push((node, rect));
        }
    }
    let off = |rect: &Rect, hint: &Rect| -> f64 {
        rect.iter().zip(hint).map(|(a, b)| (a - b).abs()).sum()
    };
    let chosen = match hint {
        Some(hint) => placed
            .iter()
            .min_by(|a, b| off(&a.1, &hint).total_cmp(&off(&b.1, &hint))),
        None => placed
            .iter()
            .find(|(_, rect)| view.shows(rect))
            .or(placed.first()),
    };
    Ok(chosen.copied())
}

/// How an approval's picture is taken, in turn until one fits: the scale
/// from CSS pixels of a viewport that wide to pixels of the picture, and
/// the JPEG quality.
fn picture_tries(view_width: f64) -> impl Iterator<Item = (f64, u32)> {
    let widest = (PICTURE_WIDTH / view_width).min(1.0);
    PICTURE_TRIES
        .into_iter()
        .map(move |(share, quality)| (widest * share, quality))
}

/// The mark around an element on a picture taken at `scale`, in pixels of
/// the picture: x, y, width, height. It is kept inside the viewport, so its
/// outline shows on an element partly out of view; none for an element out
/// of view or without size.
fn mark_rect(rect: &Rect, view: &Viewport, scale: f64) -> Option<[i64; 4]> {
    let [x, y, width, height] = *rect;
    if width <= 0.0 || height <= 0.0 || !view.shows(rect) {
        return None;
    }
    let edge = |n: f64, high: f64| (n.clamp(0.0, high) * scale).round() as i64;
    let left = edge(x - MARK_MARGIN, view.width);
    let top = edge(y - MARK_MARGIN, view.height);
    let right = edge(x + width + MARK_MARGIN, view.width);
    let bottom = edge(y + height + MARK_MARGIN, view.height);
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

/// The first of [`picture_tries`] that `shoot` makes fit in
/// [`MAX_APPROVAL_PICTURE_BYTES`]; none when it never gets that small.
/// `shoot` takes a picture of the viewport at a scale and quality and
/// gives it as base64.
async fn fit<F: Future<Output = Result<String>>>(
    view: &Viewport,
    mut shoot: impl FnMut(f64, u32) -> F,
) -> Result<Option<ApprovalPicture>> {
    for (scale, quality) in picture_tries(view.width) {
        let data = shoot(scale, quality).await?;
        let jpeg = STANDARD.decode(&data)?;
        if jpeg.len() > MAX_APPROVAL_PICTURE_BYTES {
            continue;
        }
        let (width, height) = jpeg_size(&jpeg).context("the browser's picture is no JPEG")?;
        return Ok(Some(ApprovalPicture {
            jpeg: data,
            width,
            height,
        }));
    }
    Ok(None)
}

/// The tab's viewport as a JPEG of at most [`PICTURE_WIDTH`] pixels across
/// and [`MAX_APPROVAL_PICTURE_BYTES`], with the element at `rect` marked;
/// none when it never gets that small. The browser draws the mark over
/// the picture as it is scaled, not over the page, so the mark is placed
/// anew for each scale.
async fn capture(
    chrome: &Chrome,
    tab: &str,
    view: &Viewport,
    rect: Option<Rect>,
) -> Result<Option<ApprovalPicture>> {
    let red = |a: f64| json!({ "r": 255, "g": 59, "b": 48, "a": a });
    fit(view, move |scale, quality| async move {
        if let Some([x, y, width, height]) = rect.and_then(|r| mark_rect(&r, view, scale)) {
            chrome
                .send(
                    Some(tab),
                    "Overlay.highlightRect",
                    json!({
                        "x": x,
                        "y": y,
                        "width": width,
                        "height": height,
                        "color": red(0.25),
                        "outlineColor": red(1.0),
                    }),
                )
                .await?;
        }
        let clip = json!({ "x": view.x, "y": view.y, "width": view.width, "height": view.height, "scale": scale });
        let shot = chrome
            .send(
                Some(tab),
                "Page.captureScreenshot",
                json!({ "format": "jpeg", "quality": quality, "clip": clip }),
            )
            .await?;
        Ok(shot["data"]
            .as_str()
            .context("the browser gave no picture")?
            .to_owned())
    })
    .await
}

/// A picture of the page a call that waits for the user would act on,
/// with its element marked. None when the tab no longer shows the page
/// judged, when a frame of it comes from a site that takes payments, or
/// when it cannot be taken: the approval goes without.
async fn picture(
    slot: &Slot,
    chrome: &Chrome,
    page: &Page,
    plan: &Plan,
) -> Option<ApprovalPicture> {
    // The tab the mark is on, to take it off whatever happens.
    let mut marked = None;
    let taken = timeout(FACTS_TIMEOUT, async {
        let target = current_tab(slot, chrome, &page.url).await?;
        let tab = session(slot, chrome, &target).await?;
        let frames = chrome
            .send(Some(&tab), "Page.getFrameTree", json!({}))
            .await?;
        let tree = &frames["frameTree"];
        let urls = frame_urls(tree);
        if urls[0] != page.url
            || urls
                .iter()
                .any(|url| screen::host(url).is_some_and(screen::payment_host))
        {
            return Ok(None);
        }
        let mut view = viewport(chrome, &tab).await?;
        let found = mark_target(chrome, &tab, page, plan, &tree["frame"]["id"], &view).await?;
        let mut mark = None;
        if let Some((node, mut rect)) = found {
            if !view.shows(&rect) {
                chrome
                    .send(
                        Some(&tab),
                        "DOM.scrollIntoViewIfNeeded",
                        json!({ "backendNodeId": node }),
                    )
                    .await?;
                view = viewport(chrome, &tab).await?;
                rect = node_rect(chrome, &tab, node).await.unwrap_or(rect);
            }
            chrome.send(Some(&tab), "DOM.enable", json!({})).await?;
            chrome.send(Some(&tab), "Overlay.enable", json!({})).await?;
            marked = Some(tab.clone());
            mark = Some(rect);
        }
        capture(chrome, &tab, &view, mark).await
    })
    .await;
    if let Some(tab) = marked {
        let _ = chrome
            .send(Some(&tab), "Overlay.hideHighlight", json!({}))
            .await;
        let _ = chrome.send(Some(&tab), "Overlay.disable", json!({})).await;
    }
    match taken {
        Ok(Ok(picture)) => picture,
        Ok(Err(e)) => {
            eprintln!(
                "mphd: cannot take a picture of the page of `{}`: {e:#}",
                slot.bot
            );
            None
        }
        Err(_) => None,
    }
}

/// Sends the tab's frames to whoever watches, until stopped.
async fn screencast(slot: Arc<Slot>, chrome: Arc<Chrome>, target: String) {
    let mut events = chrome.events();
    let cast = async {
        let stopping = slot.stopping.lock().expect("stopping lock").take();
        if let Some(stopping) = stopping {
            let _ = stopping.await;
        }
        let tab = session(&slot, &chrome, &target).await?;
        // A tab in the background gives no frames.
        let _ = chrome
            .send(
                Some(&chrome.session),
                "Target.activateTarget",
                json!({ "targetId": target }),
            )
            .await;
        // One left running, by a hub that stopped without ending it, would
        // refuse to start again.
        let _ = chrome
            .send(Some(&tab), "Page.stopScreencast", json!({}))
            .await;
        chrome
            .send(
                Some(&tab),
                "Page.startScreencast",
                json!({ "format": "jpeg", "quality": 70, "maxWidth": FRAME_WIDTH, "maxHeight": FRAME_WIDTH }),
            )
            .await?;
        loop {
            let event = match events.recv().await {
                Ok(event) => event,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return anyhow::Ok(()),
            };
            if event["method"] != "Page.screencastFrame" || event["sessionId"] != tab.as_str() {
                continue;
            }
            let params = &event["params"];
            // Acknowledged at once: frames only come when the page changes,
            // and each watcher takes the newest when it is ready.
            let ack = json!({ "sessionId": params["sessionId"] });
            chrome
                .send(Some(&tab), "Page.screencastFrameAck", ack)
                .await?;
            let Ok(jpeg) = STANDARD.decode(params["data"].as_str().unwrap_or_default()) else {
                continue;
            };
            // One a device could not take is left out; the next may fit.
            if jpeg.len() > MAX_MESSAGE_BYTES {
                continue;
            }
            let Some((width, height)) = jpeg_size(&jpeg) else {
                continue;
            };
            let metadata = &params["metadata"];
            let across = metadata["deviceWidth"].as_f64().unwrap_or(f64::from(width));
            let down = metadata["deviceHeight"]
                .as_f64()
                .unwrap_or(f64::from(height));
            let info = chrome
                .send(
                    Some(&chrome.session),
                    "Target.getTargetInfo",
                    json!({ "targetId": target }),
                )
                .await
                .unwrap_or_default();
            let shot = Shot {
                seq: slot.next_frame.fetch_add(1, Ordering::Relaxed),
                jpeg,
                width,
                height,
                url: info["targetInfo"]["url"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                title: info["targetInfo"]["title"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                scale: (across / f64::from(width), down / f64::from(height)),
            };
            slot.screen.send_replace(Screen::Open(Some(Arc::new(shot))));
        }
    };
    if let Err(e) = cast.await {
        eprintln!("mphd: cannot show the browser of `{}`: {e:#}", slot.bot);
    }
}

/// Sends the bot's tab to watchers, moving to another tab when the bot did.
async fn follow_tab(slot: &Arc<Slot>) {
    if slot.watchers.load(Ordering::Relaxed) == 0 {
        return;
    }
    let Some(chrome) = slot.chrome() else {
        return;
    };
    let url = slot.page.lock().expect("page lock").url.clone();
    let Ok(target) = current_tab(slot, &chrome, &url).await else {
        return;
    };
    let mut cast = slot.screencast.lock().expect("screencast lock");
    if cast
        .as_ref()
        .is_some_and(|(t, task)| *t == target && !task.is_finished())
    {
        return;
    }
    slot.end_cast(cast.take());
    let task = tokio::spawn(screencast(slot.clone(), chrome, target.clone()));
    *cast = Some((target, task));
}

/// The key code a key has in the browser's input events.
fn key_code(key: &str) -> (i64, Option<&str>) {
    match key {
        "Enter" => (13, Some("\r")),
        "Backspace" => (8, None),
        "Tab" => (9, None),
        "Escape" => (27, None),
        "Delete" => (46, None),
        "ArrowLeft" => (37, None),
        "ArrowUp" => (38, None),
        "ArrowRight" => (39, None),
        "ArrowDown" => (40, None),
        "Home" => (36, None),
        "End" => (35, None),
        "PageUp" => (33, None),
        "PageDown" => (34, None),
        " " | "Space" => (32, Some(" ")),
        single => {
            let code = single
                .chars()
                .next()
                .filter(|c| c.is_ascii_alphanumeric() && single.len() == 1)
                .map_or(0, |c| i64::from(c.to_ascii_uppercase() as u8));
            (code, (single.chars().count() == 1).then_some(single))
        }
    }
}

impl Hub {
    /// Where the bot's browser keeps its profile and files.
    fn browser_dir(&self, bot: &str) -> PathBuf {
        self.config.home.join("browsers").join(bot)
    }

    fn browser_program(&self) -> Result<PathBuf> {
        find(self.config.browser.as_deref()).ok_or_else(|| Fault::NoBrowser.into())
    }

    /// The Playwright MCP server of `app` as a bot's browser is run: on
    /// `endpoint`, without images (the hub passes text only), without the
    /// tools pages may offer, writing its files into `files`.
    fn browser_app(app: &App, endpoint: &str, files: &Path) -> App {
        let mut app = app.clone();
        let files = files.display().to_string();
        app.command.extend(
            [
                "--cdp-endpoint",
                endpoint,
                "--snapshot-boxes",
                "--image-responses",
                "omit",
                "--no-webmcp",
                "--codegen",
                "none",
                "--output-dir",
                &files,
                "--output-max-size",
                "50000000",
            ]
            .map(str::to_owned),
        );
        app.cwd = Some(files.into());
        app
    }

    /// The bot's browser server, started if it is not running or was
    /// started from another configuration.
    async fn browser_run<'a>(
        &self,
        slot: &Slot,
        app: &App,
        run: &'a mut Option<Run>,
    ) -> Result<&'a mut Server> {
        let now = chrono::Utc::now().timestamp();
        if run
            .as_ref()
            .is_none_or(|r| r.app != *app || r.server.spent(now))
        {
            *run = None;
            let files = self.browser_dir(&slot.bot).join("files");
            crate::store::create_private_dir(&files)?;
            let endpoint = Endpoint::bind().await?;
            endpoint.attach(slot.chrome());
            let started = Self::browser_app(app, &endpoint.url, &files);
            let server = match Server::start(&started, &self.vault(), &self.http).await {
                Ok(server) => {
                    crate::connectors::note(&self.config.home, NAME, None)?;
                    server
                }
                Err(e) => {
                    let sentence = Fault::sentence(&self.app_title(NAME), &e);
                    crate::connectors::note(&self.config.home, NAME, Some(sentence))?;
                    return Err(e.context("the browser"));
                }
            };
            *run = Some(Run {
                app: app.clone(),
                server,
                endpoint,
            });
        }
        Ok(&mut run.as_mut().expect("the server was just started").server)
    }

    /// The bot's browser, started on its profile if it is not open.
    async fn browser_open(self: &Arc<Self>, slot: &Arc<Slot>) -> Result<Arc<Chrome>> {
        if let Some(chrome) = slot.chrome() {
            return Ok(chrome);
        }
        let program = self.browser_program()?;
        let profile = self.browser_dir(&slot.bot).join("profile");
        let chrome = Chrome::start(&program, &profile, true).await?;
        *slot.chrome.lock().expect("chrome lock") = Some(chrome.clone());
        slot.sessions.lock().expect("sessions lock").clear();
        slot.screen.send_replace(Screen::Open(None));
        if let Some(run) = slot.run.try_lock().ok().as_ref().and_then(|r| r.as_ref()) {
            run.endpoint.attach(Some(chrome.clone()));
        }
        self.publish_bots();
        // A browser that closes by itself takes its server along: what that
        // server knew of it is gone.
        let (hub, held, watched) = (self.clone(), slot.clone(), chrome.clone());
        tokio::spawn(async move {
            watched.closed().await;
            let current = held.chrome.lock().expect("chrome lock").clone();
            if current.is_some_and(|c| Arc::ptr_eq(&c, &watched)) {
                held.close().await;
            }
            hub.publish_bots();
        });
        Ok(chrome)
    }

    /// The tools of the bot's browser. Without a bot, the connector is only
    /// checked: a browser program is there and the server starts.
    pub(crate) async fn browser_tools(
        &self,
        bot: Option<&str>,
        app: &App,
    ) -> Result<Vec<apps::Tool>> {
        let tools = match bot {
            None => {
                self.browser_program()?;
                let files = std::env::temp_dir();
                let started = Self::browser_app(app, "ws://127.0.0.1:9/unused", &files);
                Server::start(&started, &self.vault(), &self.http)
                    .await?
                    .tools
            }
            Some(bot) => {
                let slot = self.browsers.slot(bot);
                let mut run = slot.run.lock().await;
                self.browser_run(&slot, app, &mut run).await?.tools.clone()
            }
        };
        Ok(tools
            .into_iter()
            .filter(|t| screen::known(&t.name))
            .collect())
    }

    /// Waits while a device holds the bot's browser.
    async fn browser_free(&self, slot: &Slot) -> Result<()> {
        let mut taken = slot.taken.subscribe();
        timeout(TAKEOVER + IDLE_CHECK, taken.wait_for(Option::is_none))
            .await
            .ok()
            .and_then(Result::ok)
            .context("the user is still using the browser")?;
        Ok(())
    }

    /// Calls a tool of the bot's browser, judged by the rules for screen
    /// actions.
    pub(crate) async fn browser_call(
        self: &Arc<Self>,
        bot: Option<&str>,
        app: &App,
        tool: &str,
        arguments: &Value,
    ) -> Result<String> {
        let bot = bot.context("a browser belongs to a bot; only a bot's own login uses it")?;
        let slot = self.browsers.slot(bot);
        self.browser_free(&slot).await?;
        let rule = app.rule(tool, None);
        if rule == Rule::Refuse {
            bail!("`{tool}` is never done for a bot; ask the user to do it themselves");
        }
        let (judgement, url, picture) = {
            let mut run = slot.run.lock().await;
            let plan = screen::plan(tool, arguments).map_err(anyhow::Error::msg)?;
            let server = self.browser_run(&slot, app, &mut run).await?;
            if !server.tools.iter().any(|t| t.name == tool) {
                bail!("the browser has no tool `{tool}`");
            }
            let chrome = self.browser_open(&slot).await?;
            let page = slot.page.lock().expect("page lock").clone();
            let (facts, payment) = ask_page(&slot, &chrome, &page, &plan).await;
            let judgement = match screen::judge(&plan, &page, &facts, payment) {
                Judgement::Allow if rule == Rule::Ask => Judgement::Ask {
                    title: tool.to_owned(),
                    detail: serde_json::to_string_pretty(arguments)?,
                },
                judgement => judgement,
            };
            // A page that takes payments is never shown.
            let picture = match judgement {
                Judgement::Ask { .. } if !payment && !page.asks_for_card() => {
                    picture(&slot, &chrome, &page, &plan).await
                }
                _ => None,
            };
            (judgement, page.url, picture)
        };
        match judgement {
            Judgement::Allow => {}
            Judgement::Refuse(why) => bail!(why),
            // The browser is not held while the user thinks.
            Judgement::Ask { title, detail } => {
                match self
                    .ask_with_picture(
                        Some(bot),
                        format!("{NAME}: {title}"),
                        detail,
                        Some(url),
                        picture,
                    )
                    .await
                {
                    Verdict::Allowed => {}
                    Verdict::Denied => return Err(Denied.into()),
                    Verdict::Unanswered => bail!(
                        "the user did not answer within {} minutes",
                        APPROVAL_TIMEOUT.as_secs() / 60
                    ),
                }
                self.browser_free(&slot).await?;
            }
        }
        let text = {
            let mut run = slot.run.lock().await;
            let chrome = self.browser_open(&slot).await?;
            self.browser_run(&slot, app, &mut run).await?;
            let run = run.as_mut().expect("the server runs");
            run.endpoint.attach(Some(chrome));
            match run.server.call(tool, arguments, None).await? {
                Outcome::Text(text) => text,
                Outcome::Confirm(_) => bail!("the browser asked something the hub cannot answer"),
            }
        };
        slot.touch();
        let files = self.browser_dir(bot).join("files");
        slot.page.lock().expect("page lock").take(&text, |path| {
            let path = files.join(path);
            let real = path.canonicalize().ok()?;
            let root = files.canonicalize().ok()?;
            real.starts_with(&root)
                .then(|| std::fs::read_to_string(real).ok())
                .flatten()
        });
        follow_tab(&slot).await;
        Ok(text)
    }

    /// Starts sending the bot's browser to a connection.
    pub(crate) fn watch_browser(&self, device: &Device, bot: &str) -> Result<Watching> {
        if device.name.starts_with("bot:") {
            bail!("bots cannot watch a browser");
        }
        let slot = self
            .browsers
            .existing(bot)
            .filter(|slot| slot.chrome().is_some())
            .with_context(|| format!("the browser of `{bot}` is not open"))?;
        let mut screen = slot.screen.subscribe();
        // What is there already is the first frame.
        screen.mark_changed();
        slot.watchers.fetch_add(1, Ordering::Relaxed);
        let watching = Watching {
            bot: bot.to_owned(),
            screen,
            unseen: None,
            sent: 0,
            slot: slot.clone(),
        };
        tokio::spawn(async move { follow_tab(&slot).await });
        Ok(watching)
    }

    /// Gives the bot's browser to the user on `connection`, opening it if
    /// it is closed. The bot's calls wait until the hold is dropped or
    /// [`TAKEOVER`] passes.
    pub(crate) async fn take_over(
        self: &Arc<Self>,
        device: &Device,
        connection: u64,
        bot: &str,
    ) -> Result<Hold> {
        if !device.control {
            bail!("this device is paired read-only");
        }
        if device.name.starts_with("bot:") {
            bail!("bots cannot take over a browser");
        }
        let definition = crate::bots::load(&self.config.home, bot)?;
        let slot = self.browsers.slot(bot);
        let taken = Taken {
            connection,
            take: self.browsers.next_take.fetch_add(1, Ordering::Relaxed) + 1,
        };
        let took = slot.taken.send_if_modified(|held| match held {
            Some(other) if other.connection != connection => false,
            _ => {
                *held = Some(taken);
                true
            }
        });
        if !took {
            bail!("another device has the browser of `{bot}`");
        }
        let hold = Hold {
            slot: slot.clone(),
            taken,
        };
        self.browser_open(&slot).await?;
        slot.touch();
        let held = slot.clone();
        tokio::spawn(async move {
            sleep(TAKEOVER).await;
            drop(Hold { slot: held, taken });
        });
        self.note(
            &definition,
            &format!("{} took over the browser.", device.name),
        )?;
        Ok(hold)
    }

    /// Puts what the user does on a device into the browser they took
    /// over.
    pub(crate) async fn browser_input(&self, hold: &Hold, input: BrowserInput) -> Result<()> {
        let slot = &hold.slot;
        if *slot.taken.borrow() != Some(hold.taken) {
            bail!("the browser was handed back");
        }
        let chrome = slot.chrome().context("the browser is closed")?;
        slot.touch();
        let url = slot.page.lock().expect("page lock").url.clone();
        let tab = session(slot, &chrome, &current_tab(slot, &chrome, &url).await?).await?;
        let scale = match &*slot.screen.borrow() {
            Screen::Open(Some(shot)) => shot.scale,
            _ => (1.0, 1.0),
        };
        let at = |x: i32, y: i32| (f64::from(x) * scale.0, f64::from(y) * scale.1);
        let send = |method: &'static str, params: Value| chrome.send(Some(&tab), method, params);
        match input {
            BrowserInput::Pointer {
                action,
                x,
                y,
                button,
                clicks,
            } => {
                let kind = match action {
                    PointerAction::Down => "mousePressed",
                    PointerAction::Up => "mouseReleased",
                    PointerAction::Move => "mouseMoved",
                };
                let button = match button {
                    PointerButton::Left => "left",
                    PointerButton::Middle => "middle",
                    PointerButton::Right => "right",
                    PointerButton::None => "none",
                };
                let (x, y) = at(x, y);
                send(
                    "Input.dispatchMouseEvent",
                    json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": clicks }),
                )
                .await?;
            }
            BrowserInput::Wheel { x, y, dx, dy } => {
                let (x, y) = at(x, y);
                send(
                    "Input.dispatchMouseEvent",
                    json!({ "type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy }),
                )
                .await?;
            }
            BrowserInput::Key { key } => {
                let (code, text) = key_code(&key);
                let mut down =
                    json!({ "type": "keyDown", "key": key, "windowsVirtualKeyCode": code });
                if let Some(text) = text {
                    down["text"] = text.into();
                }
                send("Input.dispatchKeyEvent", down).await?;
                send(
                    "Input.dispatchKeyEvent",
                    json!({ "type": "keyUp", "key": key, "windowsVirtualKeyCode": code }),
                )
                .await?;
            }
            BrowserInput::Text { text } => {
                send("Input.insertText", json!({ "text": text })).await?;
            }
            BrowserInput::Navigate { url } => {
                let lower = url.to_lowercase();
                if !lower.starts_with("https://") && !lower.starts_with("http://") {
                    bail!("only http and https addresses can be opened");
                }
                send("Page.navigate", json!({ "url": url })).await?;
            }
        }
        Ok(())
    }

    /// Closes the bot's browser and deletes its profile.
    pub(crate) async fn forget_browser(&self, bot: &str) -> Result<()> {
        let slot = self
            .browsers
            .slots
            .lock()
            .expect("browsers lock")
            .remove(bot);
        if let Some(slot) = slot {
            slot.close().await;
        }
        let dir = self.browser_dir(bot);
        match std::fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("cannot delete {}", dir.display()));
            }
            _ => {}
        }
        self.publish_bots();
        Ok(())
    }

    /// Closes every bot's browser, e.g. when the connector is removed.
    pub(crate) async fn close_browsers(&self) {
        let slots: Vec<Arc<Slot>> = self
            .browsers
            .slots
            .lock()
            .expect("browsers lock")
            .values()
            .cloned()
            .collect();
        for slot in slots {
            slot.close().await;
        }
        self.publish_bots();
    }

    /// Closes the browsers nobody used for [`IDLE`], watched or held by
    /// nobody.
    pub(crate) async fn close_idle_browsers(self: &Arc<Self>) {
        loop {
            sleep(IDLE_CHECK).await;
            let idle: Vec<Arc<Slot>> = self
                .browsers
                .slots
                .lock()
                .expect("browsers lock")
                .values()
                .filter(|slot| {
                    slot.used.lock().expect("used lock").elapsed() >= IDLE
                        && slot.watchers.load(Ordering::Relaxed) == 0
                        && slot.taken.borrow().is_none()
                        && (slot.chrome().is_some()
                            || slot.run.try_lock().is_ok_and(|r| r.is_some()))
                })
                .cloned()
                .collect();
            for slot in idle {
                slot.close().await;
            }
            self.publish_bots();
        }
    }
}

impl Watching {
    /// What the screen shows now: `None` once closed, else the latest
    /// frame if there is one yet.
    pub(crate) fn next(&mut self) -> Option<Option<Arc<Shot>>> {
        match &*self.screen.borrow_and_update() {
            Screen::Closed => None,
            Screen::Open(shot) => Some(shot.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jpeg_tells_its_size() {
        // SOI, an APP0 of 4 bytes, then a baseline frame header.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x02,
            0xD0, 0x05, 0x00, 0x03, 0x01, 0x22, 0x00,
        ];
        assert_eq!(jpeg_size(&jpeg), Some((1280, 720)));
        assert_eq!(jpeg_size(b"not a picture"), None);
    }

    /// A JPEG `width` x `height` of `len` bytes, the rest a comment.
    fn jpeg(width: u16, height: u16, len: usize) -> Vec<u8> {
        let [w1, w0] = width.to_be_bytes();
        let [h1, h0] = height.to_be_bytes();
        let mut data = vec![0xFF, 0xD8];
        let mut rest = len.saturating_sub(23);
        while rest > 0 {
            let chunk = rest.clamp(4, 0xFFFF + 2);
            let [l1, l0] = ((chunk - 2) as u16).to_be_bytes();
            data.extend([0xFF, 0xFE, l1, l0]);
            data.resize(data.len() + chunk - 4, 0);
            rest = rest.saturating_sub(chunk);
        }
        data.extend([
            0xFF, 0xC0, 0x00, 0x11, 0x08, h1, h0, w1, w0, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01,
            0x03, 0x11, 0x01, 0xFF, 0xD9,
        ]);
        data
    }

    fn view(width: f64, height: f64) -> Viewport {
        Viewport {
            x: 0.0,
            y: 120.0,
            width,
            height,
        }
    }

    #[test]
    fn the_mark_is_scaled_with_the_picture() {
        let view = view(1280.0, 720.0);
        assert_eq!(
            mark_rect(&[40.0, 200.0, 160.0, 32.0], &view, 1.0),
            Some([36, 196, 168, 40])
        );
        assert_eq!(
            mark_rect(&[40.0, 200.0, 160.0, 32.0], &view, 0.625),
            Some([23, 123, 105, 25])
        );
    }

    #[test]
    fn the_mark_stays_in_view() {
        let view = view(1280.0, 720.0);
        // Partly off each edge: the outline is drawn along the edge.
        assert_eq!(
            mark_rect(&[-50.0, -10.0, 100.0, 30.0], &view, 1.0),
            Some([0, 0, 54, 24])
        );
        assert_eq!(
            mark_rect(&[1200.0, 700.0, 200.0, 100.0], &view, 0.5),
            Some([598, 348, 42, 12])
        );
        // Larger than the viewport: its border.
        assert_eq!(
            mark_rect(&[-10.0, -10.0, 2000.0, 2000.0], &view, 0.625),
            Some([0, 0, 800, 450])
        );
        // Out of view on any side, or with no size: no mark.
        for rect in [
            [-200.0, 100.0, 100.0, 30.0],
            [1280.0, 100.0, 100.0, 30.0],
            [100.0, -40.0, 100.0, 40.0],
            [100.0, 900.0, 100.0, 30.0],
            [100.0, 100.0, 0.0, 30.0],
            [100.0, 100.0, 100.0, 0.0],
            [100.0, 100.0, -5.0, 30.0],
        ] {
            assert_eq!(mark_rect(&rect, &view, 1.0), None, "{rect:?}");
        }
    }

    #[test]
    fn a_picture_is_at_most_so_wide() {
        let tries: Vec<_> = picture_tries(1280.0).collect();
        assert_eq!(tries[0], (0.625, 70));
        assert_eq!(tries[1], (0.625, 45));
        assert!((tries[2].0 - 0.375).abs() < 1e-9 && tries[2].1 == 40);
        // A narrow viewport is not blown up.
        let narrow: Vec<_> = picture_tries(400.0).map(|(scale, _)| scale).collect();
        assert_eq!(narrow, [1.0, 1.0, 0.6]);
    }

    /// What [`fit`] gives when each try's picture is that many bytes, and
    /// the scales and qualities it tried.
    fn fit_with(sizes: &[usize]) -> (Result<Option<ApprovalPicture>>, Vec<(f64, u32)>) {
        let mut tried = Vec::new();
        let mut sizes = sizes.iter();
        let view = view(1280.0, 720.0);
        let got = futures_util::FutureExt::now_or_never(fit(&view, |scale, quality| {
            tried.push((scale, quality));
            let len = *sizes.next().expect("tried once too often");
            let width = (1280.0 * scale).round() as u16;
            let height = (720.0 * scale).round() as u16;
            std::future::ready(Ok(STANDARD.encode(jpeg(width, height, len))))
        }))
        .expect("no waiting");
        (got, tried)
    }

    #[test]
    fn a_picture_is_taken_smaller_until_it_fits() {
        let fits = MAX_APPROVAL_PICTURE_BYTES;
        let (got, tried) = fit_with(&[fits]);
        let got = got.unwrap().unwrap();
        assert_eq!((got.width, got.height), (800, 450));
        assert_eq!(STANDARD.decode(&got.jpeg).unwrap().len(), fits);
        assert_eq!(tried.len(), 1);

        let (got, tried) = fit_with(&[fits + 1, fits + 1, 20_000]);
        let got = got.unwrap().unwrap();
        assert_eq!((got.width, got.height), (480, 270));
        assert_eq!(tried.len(), 3);

        // Never small enough: no picture, and no error.
        let (got, tried) = fit_with(&[fits + 1; 3]);
        assert!(got.unwrap().is_none());
        assert_eq!(tried.len(), 3);
    }

    #[test]
    fn a_picture_the_browser_cannot_give_is_an_error() {
        let view = view(1280.0, 720.0);
        let failed = futures_util::FutureExt::now_or_never(fit(&view, |_, _| {
            std::future::ready(Err(anyhow::anyhow!("Unable to capture screenshot")))
        }))
        .unwrap();
        assert!(failed.is_err());
        let garbled = futures_util::FutureExt::now_or_never(fit(&view, |_, _| {
            std::future::ready(Ok(STANDARD.encode(b"not a picture")))
        }))
        .unwrap();
        assert!(garbled.is_err());
    }
}
