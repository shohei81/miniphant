//! A bot's browser (#37): the rules for screen actions, the endpoint
//! Playwright MCP reaches the browser through, and watching and taking it
//! over. A scripted Playwright MCP and a scripted Chromium stand in for the
//! real ones; [`real`] runs the real ones against a local page:
//!
//! ```sh
//! cargo test -p mphantd --test hub browser::real -- --ignored --nocapture
//! ```
//!
//! That needs Node.js (`npx`, which downloads `@playwright/mcp` the first
//! time) and Chrome, Edge or Chromium on this machine, else the one in
//! `MPHANT_TEST_BROWSER`, such as a Chromium of Playwright installed apart:
//!
//! ```sh
//! PLAYWRIGHT_BROWSERS_PATH=/tmp/pw npx playwright install chromium
//! MPHANT_TEST_BROWSER="/tmp/pw/chromium-<build>/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" \
//!   cargo test -p mphantd --test hub browser::real -- --ignored --nocapture
//! ```
//!
//! The approval's picture is left in the temporary directory as
//! `mphant-browser-real-approval.jpg`, to look at.

use std::os::unix::fs::PermissionsExt;

use futures_util::{SinkExt, StreamExt};
use mphant_client::Received;
use mphant_protocol::{BrowserInput, PointerAction, PointerButton};
use tokio_tungstenite::tungstenite::Message;

use super::*;

/// A scripted Chromium; see the file.
const FAKE_CHROME: &str = include_str!("../fixtures/browser/chrome.py");

/// A scripted Playwright MCP; see the file.
const FAKE_PLAYWRIGHT: &str = include_str!("../fixtures/browser/playwright.py");

/// Puts the scripted browser and server in `home` and adds the connector,
/// as the bot `shop` may use it.
pub(super) fn install(home: &Path, with_chrome: bool) {
    if with_chrome {
        let chrome = home.join("fake-chrome");
        std::fs::write(&chrome, FAKE_CHROME).unwrap();
        std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(home.join("fake_playwright.py"), FAKE_PLAYWRIGHT).unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"browser\"\ntitle = \"Browser\"\ndescription = \"A browser\"\nkind = \"browser\"\ncommand = [\"python3\", {:?}, {:?}]\nask = [\"browser_file_upload\"]\nallow = [\"browser_*\"]\n",
        home.join("fake_playwright.py"),
        home,
    );
    std::fs::write(home.join("connectors.toml"), catalogue).unwrap();
}

fn browser_call(tool: &str, arguments: Value) -> Command {
    Command::AppCall {
        app: "browser".into(),
        tool: tool.into(),
        arguments: arguments.to_string(),
    }
}

fn calls(home: &Path) -> String {
    std::fs::read_to_string(home.join("playwright-calls.log")).unwrap_or_default()
}

fn chrome_log(home: &Path) -> String {
    std::fs::read_to_string(home.join("chrome.log")).unwrap_or_default()
}

/// How often the hub has told the browser to stop a screencast.
fn stops(home: &Path) -> usize {
    chrome_log(home).matches("Page.stopScreencast").count()
}

/// Waits until the hub has told the browser to stop a screencast again
/// since it had `before` times: it heard the last watcher leave.
async fn stopped_since(home: &Path, before: usize) {
    timeout(LONG_WAIT, async {
        while stops(home) == before {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the hub never ended the screencast");
}

async fn text(connection: &mut Connection, command: Command) -> String {
    match connection.call(command).await.unwrap() {
        ServerMessage::Text { text, .. } => text,
        other => panic!("expected text, got {other:?}"),
    }
}

async fn refused(connection: &mut Connection, command: Command) -> String {
    match connection.call(command).await.unwrap() {
        ServerMessage::Failed { message, .. } => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A hub with the connector added and the bot `shop`, the user's client,
/// and the bot's own connection.
async fn shop(
    test: &str,
) -> (
    Home,
    Client,
    mpsc::UnboundedReceiver<Seen>,
    Connection,
    String,
) {
    let home = Home::new(test);
    install(&home.0, true);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let added = Command::AddConnector {
        connector: "browser".into(),
    };
    assert!(matches!(
        user.call(added).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    user.call(create_bot("shop", "opencode", None))
        .await
        .unwrap();
    let bot = Connection::connect(&addr, &pair(&home.0, "bot:shop", true))
        .await
        .unwrap();
    (home, user, seen, bot, addr)
}

#[tokio::test]
async fn a_bots_browser_is_judged_by_the_element_acted_on() {
    let (home, user, mut seen, mut bot, _) = shop("browser-rules").await;

    // Reading runs at once, in a browser the hub started on the bot's own
    // profile, which only the user can read.
    let read = text(
        &mut bot,
        browser_call("browser_navigate", json!({"url": "https://shop.example/"})),
    )
    .await;
    assert!(read.contains("Little Shop"), "{read}");
    let profile = home.0.join("browsers/shop/profile");
    assert!(chrome_log(&home.0).contains(&format!("--user-data-dir={}", profile.display())));
    assert!(chrome_log(&home.0).contains("--remote-debugging-pipe"));
    assert_eq!(
        std::fs::metadata(&profile).unwrap().permissions().mode() & 0o777,
        0o700
    );
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(b) if b.iter().any(|b| b.name == "shop" && b.browser)),
    )
    .await;
    // Playwright MCP works in the bot's browser directory, without images
    // and without the tools a page may offer.
    let args: Value = serde_json::from_str(
        &std::fs::read_to_string(home.0.join("playwright-args.json")).unwrap(),
    )
    .unwrap();
    let argv = args["argv"].to_string();
    for flag in [
        "--cdp-endpoint",
        "--image-responses",
        "omit",
        "--no-webmcp",
        "--snapshot-boxes",
    ] {
        assert!(argv.contains(flag), "{argv}");
    }
    let files = home.0.join("browsers/shop/files").canonicalize().unwrap();
    assert_eq!(
        Path::new(args["cwd"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        files
    );

    // Running code, paying and the page's card field are refused, whatever
    // the tool's name says; nothing reaches the browser.
    let code = refused(
        &mut bot,
        browser_call(
            "browser_evaluate",
            json!({"function": "() => document.cookie"}),
        ),
    )
    .await;
    assert!(code.contains("never done for a bot"), "{code}");
    let pay = refused(
        &mut bot,
        browser_call("browser_click", json!({"element": "Pay", "target": "e7"})),
    )
    .await;
    assert!(pay.contains("paying") && pay.contains("take over"), "{pay}");
    // "Reference" says nothing; the page says it is a card's security code.
    let card = refused(
        &mut bot,
        browser_call(
            "browser_type",
            json!({"element": "Reference", "target": "e5", "text": "123"}),
        ),
    )
    .await;
    assert!(card.contains("only the user types"), "{card}");
    let selector = refused(
        &mut bot,
        browser_call("browser_click", json!({"element": "x", "target": "#buy"})),
    )
    .await;
    assert!(selector.contains("by their ref"), "{selector}");
    assert!(
        !calls(&home.0).contains("browser_evaluate")
            && !calls(&home.0).contains("e7")
            && !calls(&home.0).contains("e5")
    );

    // Typing a name runs at once.
    text(
        &mut bot,
        browser_call(
            "browser_type",
            json!({"element": "Name", "target": "e4", "text": "Ann"}),
        ),
    )
    .await;
    assert!(
        calls(&home.0).contains(
            "browser_type {\"element\": \"Name\", \"target\": \"e4\", \"text\": \"Ann\"}"
        )
    );

    // A button named "Request a quote" submits the form: the user decides,
    // shown the page, the element and what the form holds.
    let submitting = tokio::spawn(async move {
        let answer = bot
            .call(browser_call(
                "browser_click",
                json!({"element": "Request a quote", "target": "e6"}),
            ))
            .await;
        (bot, answer)
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("shop"));
    assert_eq!(
        approval.title,
        "browser: Submit \"Request a quote\" on shop.example"
    );
    for shown in [
        "Page: https://shop.example/",
        "button \"Request a quote\"",
        "Name: Ann",
        "Password: •••",
    ] {
        assert!(approval.detail.contains(shown), "{}", approval.detail);
    }
    assert!(!calls(&home.0).contains("e6"));
    // With a picture of the page, the button marked in it before it was
    // taken and unmarked after, at most 800 pixels across. The browser
    // draws the mark over the picture as scaled, so the mark is scaled too.
    let picture = approval.picture.clone().expect("a picture of the page");
    use base64::Engine as _;
    let jpeg = base64::engine::general_purpose::STANDARD
        .decode(&picture.jpeg)
        .unwrap();
    assert!(jpeg.starts_with(&[0xFF, 0xD8]));
    assert!(jpeg.len() <= mphant_protocol::MAX_APPROVAL_PICTURE_BYTES);
    assert_eq!((picture.width, picture.height), (800, 450));
    let log = chrome_log(&home.0);
    let mark = log
        .find("Overlay.highlightRect")
        .expect("the element marked");
    let shot = log.find("Page.captureScreenshot").expect("a screenshot");
    let unmark = log
        .find("Overlay.hideHighlight")
        .expect("the mark taken off");
    assert!(mark < shot && shot < unmark, "{log}");
    let marked: Value = log
        .lines()
        .find(|l| l.contains("Overlay.highlightRect"))
        .map(|l| serde_json::from_str(l).unwrap())
        .unwrap();
    assert_eq!(
        [
            &marked["params"]["x"],
            &marked["params"]["y"],
            &marked["params"]["width"],
            &marked["params"]["height"]
        ],
        [&json!(23), &json!(123), &json!(105), &json!(25)]
    );
    let shot: Value = log
        .lines()
        .find(|l| l.contains("Page.captureScreenshot"))
        .map(|l| serde_json::from_str(l).unwrap())
        .unwrap();
    assert_eq!(shot["params"]["format"], "jpeg");
    assert_eq!(shot["params"]["clip"]["scale"], json!(0.625));
    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(matches!(
        user.call(allow).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let (mut bot, answer) = timeout(WAIT, submitting).await.unwrap().unwrap();
    assert!(matches!(answer.unwrap(), ServerMessage::Text { .. }));
    assert!(calls(&home.0).contains("\"target\": \"e6\""));

    // The page it led to came as a file; its elements are judged too. A
    // picture that cannot be taken leaves the approval without one.
    std::fs::write(home.0.join("no-screenshots"), "").unwrap();
    let deleting = tokio::spawn(async move {
        bot.call(browser_call(
            "browser_click",
            json!({"element": "Delete account", "target": "e11"}),
        ))
        .await
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(
        approval.title,
        "browser: Click \"Delete account\" on shop.example"
    );
    assert_eq!(approval.picture, None);
    assert_eq!(
        chrome_log(&home.0)
            .matches("Page.captureScreenshot")
            .count(),
        2
    );
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    user.call(deny).await.unwrap();
    let denied = timeout(WAIT, deleting).await.unwrap().unwrap().unwrap();
    assert!(matches!(denied, ServerMessage::Failed { .. }), "{denied:?}");
    assert!(!calls(&home.0).contains("e11"));
}

/// The `Overlay.highlightRect` and `Page.captureScreenshot` commands the
/// browser got, in order, as the mark's x, y, width and height, and the
/// screenshot's scale and quality.
fn marks_and_shots(home: &Path) -> Vec<Value> {
    chrome_log(home)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|m| {
            let p = &m["params"];
            match m["method"].as_str()? {
                "Overlay.highlightRect" => {
                    Some(json!(["mark", p["x"], p["y"], p["width"], p["height"]]))
                }
                "Page.captureScreenshot" => Some(json!(["shot", p["clip"]["scale"], p["quality"]])),
                _ => None,
            }
        })
        .collect()
}

/// The next approval, waiting longer than [`waiting_approval`] does, for
/// one held back by a picture that never comes.
async fn slow_approval(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Approval {
    timeout(LONG_WAIT, async {
        loop {
            if let Some(Seen::Approvals(mut approvals)) = seen.recv().await
                && let Some(approval) = approvals.pop()
            {
                return approval;
            }
        }
    })
    .await
    .expect("no approval")
}

#[tokio::test]
async fn an_approvals_picture_shrinks_to_fit_and_is_left_out_when_it_never_comes() {
    let (home, user, mut seen, mut bot, _) = shop("browser-picture").await;
    text(
        &mut bot,
        browser_call("browser_navigate", json!({"url": "https://shop.example/"})),
    )
    .await;
    let submit = || {
        browser_call(
            "browser_click",
            json!({"element": "Request a quote", "target": "e6"}),
        )
    };

    // Too big at the first two qualities, the picture is taken smaller, and
    // the mark placed anew for the smaller scale before it.
    std::fs::write(home.0.join("big-screenshots"), "").unwrap();
    let mut asking = tokio::spawn(async move { (bot.call(submit()).await, bot) });
    let approval = waiting_approval(&mut seen).await;
    let picture = approval.picture.clone().expect("a picture of the page");
    use base64::Engine as _;
    let jpeg = base64::engine::general_purpose::STANDARD
        .decode(&picture.jpeg)
        .unwrap();
    assert!(jpeg.len() <= mphant_protocol::MAX_APPROVAL_PICTURE_BYTES);
    assert_eq!(
        marks_and_shots(&home.0),
        [
            json!(["mark", 23, 123, 105, 25]),
            json!(["shot", 0.625, 70]),
            json!(["mark", 23, 123, 105, 25]),
            json!(["shot", 0.625, 45]),
            json!(["mark", 14, 74, 63, 15]),
            json!(["shot", 0.375, 40]),
        ]
    );
    user.call(Command::Decide {
        approval: approval.id,
        allow: false,
    })
    .await
    .unwrap();
    let (denied, mut bot) = timeout(WAIT, &mut asking).await.unwrap().unwrap();
    assert!(matches!(denied.unwrap(), ServerMessage::Failed { .. }));

    // A browser that never answers holds the approval back a while, then
    // it goes without a picture, and the mark is taken off all the same.
    std::fs::remove_file(home.0.join("big-screenshots")).unwrap();
    std::fs::write(home.0.join("hung-screenshots"), "").unwrap();
    let unmarked = chrome_log(&home.0).matches("Overlay.hideHighlight").count();
    let asking = tokio::spawn(async move { bot.call(submit()).await });
    let approval = slow_approval(&mut seen).await;
    assert_eq!(
        approval.title,
        "browser: Submit \"Request a quote\" on shop.example"
    );
    assert_eq!(approval.picture, None);
    assert_eq!(
        chrome_log(&home.0).matches("Overlay.hideHighlight").count(),
        unmarked + 1
    );
    user.call(Command::Decide {
        approval: approval.id,
        allow: false,
    })
    .await
    .unwrap();
    let denied = timeout(WAIT, asking).await.unwrap().unwrap().unwrap();
    assert!(matches!(denied, ServerMessage::Failed { .. }), "{denied:?}");
    assert!(!calls(&home.0).contains("e6"));
}

/// A scripted text-only model; see the file.
const SHOPPER: &str = include_str!("../fixtures/browser/shopper.py");

#[tokio::test]
async fn a_text_only_model_fills_in_a_form_and_waits_at_the_submit() {
    let (home, user, mut seen, _, _) = shop("browser-model").await;
    std::fs::write(home.0.join("shopper.py"), SHOPPER).unwrap();
    let mut model = tokio::process::Command::new("python3")
        .arg(home.0.join("shopper.py"))
        .arg(home.0.join("model.log"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut stdout = BufReader::new(model.stdout.take().unwrap());
    timeout(WAIT, stdout.read_line(&mut port))
        .await
        .unwrap()
        .unwrap();
    let manifest = format!(
        "title = \"Shop\"\nengine = \"mine\"\nmodel = \"text-only\"\nkey = \"llm\"\nbase_url = \"http://127.0.0.1:{}/v1\"\n",
        port.trim()
    );
    std::fs::write(home.0.join("bots/shop/bot.toml"), manifest).unwrap();
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("llm", "sk-test").unwrap();

    let say = Command::Say {
        bot: "shop".into(),
        text: "Ask for a quote for the teapot.".into(),
    };
    user.call(say).await.unwrap();
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(
        approval.title,
        "browser: Submit \"Request a quote\" on shop.example"
    );
    assert!(approval.detail.contains("Name: Ann"), "{}", approval.detail);
    // It read the page and typed the name; the form is not sent yet.
    assert!(
        calls(&home.0).contains("browser_snapshot") && calls(&home.0).contains("\"text\": \"Ann\"")
    );
    assert!(!calls(&home.0).contains("browser_click"));

    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    wait_for(&mut seen, |s| matches!(s, Seen::Chat(b, m) if b == "shop" && m.role == Role::Bot && m.done && m.text.starts_with("Asked for a quote"))).await;
    assert!(
        calls(&home.0)
            .contains("browser_click {\"element\": \"Request a quote\", \"target\": \"e6\"}")
    );
    // The model was offered the browser's tools and given only text.
    let requests = std::fs::read_to_string(home.0.join("model.log")).unwrap();
    let first: Value = serde_json::from_str(requests.lines().next().unwrap()).unwrap();
    let offered = first["tools"].as_array().unwrap();
    assert!(
        offered
            .iter()
            .any(|t| t["function"]["name"] == "browser__browser_click")
    );
    for request in requests.lines() {
        let request: Value = serde_json::from_str(request).unwrap();
        for message in request["messages"].as_array().unwrap() {
            assert!(
                message["content"].is_string() || message["content"].is_null(),
                "{message}"
            );
        }
    }
}

#[tokio::test]
async fn a_harness_bot_gets_the_browser_as_its_own_tools() {
    let (_home, _user, _seen, mut bot, _) = shop("browser-mcp").await;
    let listed = text(&mut bot, Command::BotTools).await;
    let tools: Vec<Value> = serde_json::from_str(&listed).unwrap();
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(
        names.contains(&"browser__browser_click") && names.contains(&"browser__browser_snapshot"),
        "{names:?}"
    );
    // What would go around the rules is not offered at all.
    assert!(
        !names
            .iter()
            .any(|n| n.contains("evaluate") || n.contains("run_code")),
        "{names:?}"
    );

    // A call through the tools is judged like any other.
    let pay = Command::BotTool {
        name: "browser__browser_click".into(),
        arguments: json!({"element": "Pay now", "target": "e7"}).to_string(),
    };
    text(
        &mut bot,
        Command::BotTool {
            name: "browser__browser_snapshot".into(),
            arguments: "{}".into(),
        },
    )
    .await;
    assert!(refused(&mut bot, pay).await.contains("paying"));
}

#[tokio::test]
async fn the_browser_endpoint_takes_only_its_token() {
    let (home, _user, _seen, mut bot, _) = shop("browser-endpoint").await;
    text(&mut bot, browser_call("browser_snapshot", json!({}))).await;
    let args: Value = serde_json::from_str(
        &std::fs::read_to_string(home.0.join("playwright-args.json")).unwrap(),
    )
    .unwrap();
    let argv: Vec<String> = serde_json::from_value(args["argv"].clone()).unwrap();
    let at = argv.iter().position(|a| a == "--cdp-endpoint").unwrap();
    let endpoint = &argv[at + 1];
    let (base, token) = endpoint.rsplit_once('/').unwrap();
    assert!(base.starts_with("ws://127.0.0.1:"), "{endpoint}");
    assert_eq!(token.len(), 64);

    for wrong in [
        format!("{base}/"),
        format!("{base}/{}", "0".repeat(64)),
        format!("{base}/json/version"),
    ] {
        assert!(
            tokio_tungstenite::connect_async(wrong.as_str())
                .await
                .is_err(),
            "{wrong}"
        );
    }
    let (mut socket, _) = tokio_tungstenite::connect_async(endpoint.as_str())
        .await
        .unwrap();
    // The client's own numbers come back on the browser's answers…
    socket
        .send(Message::text(
            r#"{"id": 41, "method": "Browser.getVersion"}"#,
        ))
        .await
        .unwrap();
    // …and the hub's own session is not the client's to use.
    socket
        .send(Message::text(
            r#"{"id": 42, "method": "Runtime.evaluate", "sessionId": "HUB"}"#,
        ))
        .await
        .unwrap();
    let mut answers = Vec::new();
    while answers.len() < 2 {
        let Message::Text(answer) = timeout(WAIT, socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
        else {
            continue;
        };
        answers.push(serde_json::from_str::<Value>(&answer).unwrap());
    }
    answers.sort_by_key(|a| a["id"].as_u64());
    assert_eq!(answers[0]["id"], 41);
    assert!(answers[0]["result"].is_object(), "{:?}", answers[0]);
    assert_eq!(answers[1]["id"], 42);
    assert!(answers[1]["error"].is_object(), "{:?}", answers[1]);
    assert!(!chrome_log(&home.0).contains("Runtime.evaluate"));
}

/// The next frame on `connection`, skipping everything else.
async fn frame(connection: &mut Connection) -> (mphant_protocol::BrowserFrame, Vec<u8>) {
    let next = async {
        loop {
            if let Received::Frame { frame, jpeg } = connection.receive().await.unwrap() {
                return (frame, jpeg);
            }
        }
    };
    timeout(LONG_WAIT, next).await.expect("no frame came")
}

#[tokio::test]
async fn devices_watch_take_over_and_forget_a_bots_browser() {
    let (home, user, mut seen, mut bot, addr) = shop("browser-watch").await;
    let watch = || Command::WatchBrowser { bot: "shop".into() };
    let mut phone = Connection::connect(&addr, &pair(&home.0, "phone", false))
        .await
        .unwrap();
    assert!(refused(&mut phone, watch()).await.contains("not open"));
    text(
        &mut bot,
        browser_call("browser_navigate", json!({"url": "https://shop.example/"})),
    )
    .await;

    // A read-only device watches.
    assert!(matches!(
        phone.call(watch()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let (first, jpeg) = frame(&mut phone).await;
    assert_eq!((first.width, first.height), (640, 360));
    assert_eq!(
        (first.bot.as_str(), first.url.as_str(), first.title.as_str()),
        ("shop", "https://shop.example/", "Little Shop")
    );
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);

    // It cannot take over, nor can the bot watch.
    let take = || Command::TakeOver { bot: "shop".into() };
    assert!(refused(&mut phone, take()).await.contains("read-only"));
    assert!(refused(&mut bot, watch()).await.contains("bots cannot"));
    assert!(refused(&mut bot, take()).await.contains("bots"));

    // The user takes over: the chat says so, the bot's calls wait, and the
    // user's input lands in the page, scaled from the frame's pixels.
    let mut laptop = Connection::connect(&addr, &pair(&home.0, "laptop2", true))
        .await
        .unwrap();
    assert!(matches!(
        laptop.call(take()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Chat(b, m) if b == "shop" && m.text == "laptop2 took over the browser."),
    )
    .await;
    let waiting = tokio::spawn(async move {
        let answer = bot.call(browser_call("browser_snapshot", json!({}))).await;
        (bot, answer)
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !waiting.is_finished(),
        "the bot acted while the user had the browser"
    );
    let click = Command::BrowserInput {
        bot: "shop".into(),
        input: BrowserInput::Pointer {
            action: PointerAction::Down,
            x: 100,
            y: 50,
            button: PointerButton::Left,
            clicks: 1,
        },
    };
    assert!(
        refused(&mut phone, click.clone())
            .await
            .contains("has not taken over")
    );
    assert!(matches!(
        laptop.call(click).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let typed = Command::BrowserInput {
        bot: "shop".into(),
        input: BrowserInput::Text {
            text: "4242".into(),
        },
    };
    assert!(matches!(
        laptop.call(typed).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let log = chrome_log(&home.0);
    assert!(
        log.contains("\"type\": \"mousePressed\", \"x\": 200.0, \"y\": 100.0"),
        "{log}"
    );
    assert!(log.contains("Input.insertText"), "{log}");

    // The click changed the page twice. The watcher hears of neither until
    // it saw the frame it has, and then of the newest only.
    let early = timeout(Duration::from_millis(300), frame(&mut phone)).await;
    assert!(early.is_err(), "a frame came before the last was seen");
    phone
        .send(Command::FrameSeen {
            bot: "shop".into(),
            seq: first.seq,
        })
        .await
        .unwrap();
    let (newest, _) = frame(&mut phone).await;
    assert_eq!(
        newest.seq,
        first.seq + 2,
        "the frame in between was skipped"
    );

    // Handing back lets the bot go on.
    assert!(matches!(
        laptop
            .call(Command::HandBack { bot: "shop".into() })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
    let (mut bot, answer) = timeout(WAIT, waiting).await.unwrap().unwrap();
    assert!(matches!(answer.unwrap(), ServerMessage::Text { .. }));

    // Forgetting closes the browser for whoever watches and deletes its
    // profile; bots cannot.
    let forget = || Command::ForgetBrowser { bot: "shop".into() };
    assert!(refused(&mut bot, forget()).await.contains("bots cannot"));
    assert!(matches!(
        user.call(forget()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    loop {
        match timeout(WAIT, phone.receive()).await.unwrap().unwrap() {
            Received::Message(ServerMessage::BrowserClosed { bot }) => {
                assert_eq!(bot, "shop");
                break;
            }
            _ => continue,
        }
    }
    assert!(!home.0.join("browsers/shop").exists());
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(b) if b.iter().any(|b| b.name == "shop" && !b.browser)),
    )
    .await;
}

/// The first frame on `connection` newer than `after`, past the one the
/// hub had already; each is marked seen.
async fn shown_after(connection: &mut Connection, after: u64) -> mphant_protocol::BrowserFrame {
    loop {
        let (shown, _) = frame(connection).await;
        connection
            .send(Command::FrameSeen {
                bot: shown.bot.clone(),
                seq: shown.seq,
            })
            .await
            .unwrap();
        if shown.seq > after {
            return shown;
        }
    }
}

async fn frame_after(connection: &mut Connection, after: u64) -> u64 {
    shown_after(connection, after).await.seq
}

#[tokio::test]
async fn watching_again_after_everyone_left_gets_fresh_frames() {
    let (home, user, _seen, mut bot, addr) = shop("browser-rewatch").await;
    let go = |url: &str| browser_call("browser_navigate", json!({ "url": url }));
    let watch = || Command::WatchBrowser { bot: "shop".into() };
    let done = |answer: ServerMessage| assert!(matches!(answer, ServerMessage::Done { .. }));
    text(&mut bot, go("https://shop.example/")).await;
    let code = pair(&home.0, "phone", false);

    // The bot moves to another tab, which is in the background, and back
    // while a device watches; the device leaves and watches again. Each
    // tab is brought forward and cast afresh.
    let mut phone = Connection::connect(&addr, &code).await.unwrap();
    done(phone.call(watch()).await.unwrap());
    let mut seq = frame_after(&mut phone, 0).await;
    for url in ["https://shop.example/sent", "https://shop.example/"] {
        text(&mut bot, go(url)).await;
        seq = frame_after(&mut phone, seq).await;
    }
    let leave = || Command::LeaveBrowser { bot: "shop".into() };
    done(phone.call(leave()).await.unwrap());
    done(phone.call(watch()).await.unwrap());
    frame_after(&mut phone, seq).await;

    // A forgotten browser opens afresh on its first tab when the user takes
    // it over; once handed back the bot's tab is the one shown.
    done(phone.call(leave()).await.unwrap());
    done(
        user.call(Command::ForgetBrowser { bot: "shop".into() })
            .await
            .unwrap(),
    );
    let mut laptop = Connection::connect(&addr, &pair(&home.0, "laptop2", true))
        .await
        .unwrap();
    done(
        laptop
            .call(Command::TakeOver { bot: "shop".into() })
            .await
            .unwrap(),
    );
    done(laptop.call(watch()).await.unwrap());
    // A fresh browser counts its frames afresh.
    seq = frame_after(&mut laptop, 0).await;
    done(
        laptop
            .call(Command::HandBack { bot: "shop".into() })
            .await
            .unwrap(),
    );
    text(&mut bot, go("https://shop.example/sent")).await;
    let shown = shown_after(&mut laptop, seq).await;
    assert_eq!(shown.url, "https://shop.example/sent");
    seq = shown.seq;
    // Until the hub hears the laptop leave, a device that watches joins
    // its screencast, which has nothing new to send.
    let before = stops(&home.0);
    drop(laptop);
    drop(phone);
    stopped_since(&home.0, before).await;

    for _ in 0..3 {
        let mut phone = Connection::connect(&addr, &code).await.unwrap();
        assert!(matches!(
            phone
                .call(Command::WatchBrowser { bot: "shop".into() })
                .await
                .unwrap(),
            ServerMessage::Done { .. }
        ));
        seq = frame_after(&mut phone, seq).await;
        // The hub hears the watcher left and ends the screencast.
        let before = stops(&home.0);
        drop(phone);
        stopped_since(&home.0, before).await;
    }
}

#[tokio::test]
async fn a_missing_browser_is_said_plainly() {
    let home = Home::new("browser-missing");
    install(&home.0, false);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    user.call(Command::AddConnector {
        connector: "browser".into(),
    })
    .await
    .unwrap();
    let check = Command::CheckConnector {
        connector: "browser".into(),
    };
    let message = refusal(&user, check).await;
    assert!(
        message.contains("needs Chrome, Edge or Chromium")
            && message.contains("npx playwright install chromium"),
        "{message}"
    );
}

/// A page of the local test site, by path.
fn site(path: &str) -> (&'static str, &'static str) {
    match path {
        "/" => (
            "200 OK",
            r#"<!doctype html><title>Little Shop</title>
<h1>Little Shop</h1><ul><li><a href="/pay">Blue teapot</a>, 20 €</li></ul>
<form action="/sent" method="post">
<label>Name <input name="name"></label>
<label>Reference <input name="ref" autocomplete="cc-csc"></label>
<button>Request a quote</button></form>"#,
        ),
        "/sent" => (
            "200 OK",
            "<!doctype html><title>Sent</title><p>Thanks, we will send a quote.</p>",
        ),
        "/pay" => (
            "200 OK",
            r#"<!doctype html><title>Checkout</title>
<label>Card number <input name="cc" autocomplete="cc-number"></label><button>Pay now</button>"#,
        ),
        _ => ("404 Not Found", "no such page"),
    }
}

/// Serves [`site`] on a loopback port and returns its address.
async fn serve_site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                let Ok(Some(request)) = lines.next_line().await else {
                    return;
                };
                let path = request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/")
                    .to_owned();
                let (status, body) = site(&path);
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = write.write_all(answer.as_bytes()).await;
            });
        }
    });
    format!("http://{addr}")
}

/// The ref of the element of `role` and `name` in a snapshot.
fn find_ref(snapshot: &str, role: &str, name: &str) -> String {
    let wanted = format!("{role} \"{name}\"");
    let line = snapshot
        .lines()
        .find(|l| l.contains(&wanted))
        .unwrap_or_else(|| panic!("no {wanted} in\n{snapshot}"));
    line.split("[ref=")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap()
        .to_owned()
}

/// The real Playwright MCP and a headless Chrome, Edge or Chromium found on
/// this machine, against [`site`].
#[tokio::test]
#[ignore = "needs npx and a Chromium; run by hand"]
async fn real() {
    let home = Home::new("browser-real");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut config = config(&home.0);
    config.browser = std::env::var_os("MPHANT_TEST_BROWSER").map(PathBuf::from);
    tokio::spawn(async move { mphantd::run(config, listener).await });
    let code = pair(&home.0, "laptop", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let user = Client::start(direct(addr.clone(), code), Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    user.call(Command::AddConnector {
        connector: "browser".into(),
    })
    .await
    .unwrap();
    user.call(create_bot("shop", "opencode", None))
        .await
        .unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:shop", true))
        .await
        .unwrap();
    let site = serve_site().await;
    let slow = Duration::from_secs(180);
    let call = |tool: &str, arguments: Value| browser_call(tool, arguments);

    // A read.
    let opened = timeout(
        slow,
        bot.call(call("browser_navigate", json!({"url": format!("{site}/")}))),
    )
    .await
    .unwrap()
    .unwrap();
    eprintln!("navigate: {opened:?}");
    let snapshot = text(&mut bot, call("browser_snapshot", json!({}))).await;
    eprintln!("--- snapshot ---\n{snapshot}");
    assert!(snapshot.contains("Little Shop") && snapshot.contains("Request a quote"));

    // A device watches.
    let phone_code = pair(&home.0, "phone", false);
    let mut phone = Connection::connect(&addr, &phone_code).await.unwrap();
    assert!(matches!(
        phone
            .call(Command::WatchBrowser { bot: "shop".into() })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
    let (shown, jpeg) = timeout(Duration::from_secs(10), frame(&mut phone))
        .await
        .unwrap();
    eprintln!("frame: {shown:?}, {} bytes", jpeg.len());
    std::fs::write(home.0.join("frame.jpg"), &jpeg).unwrap();
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);

    // Leaving and watching again brings fresh frames.
    drop(phone);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut phone = Connection::connect(&addr, &phone_code).await.unwrap();
    assert!(matches!(
        phone
            .call(Command::WatchBrowser { bot: "shop".into() })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
    let again = timeout(Duration::from_secs(10), frame_after(&mut phone, shown.seq))
        .await
        .unwrap();
    eprintln!("frame after watching again: {again}");

    // A refusal on a card field whose label says nothing.
    let reference = find_ref(&snapshot, "textbox", "Reference");
    let card = refused(
        &mut bot,
        call(
            "browser_type",
            json!({"element": "Reference", "target": reference, "text": "123"}),
        ),
    )
    .await;
    eprintln!("type into Reference: refused: {card}");
    assert!(card.contains("only the user types"));

    // Typing a name runs; submitting waits for approval.
    let name = find_ref(&snapshot, "textbox", "Name");
    text(
        &mut bot,
        call(
            "browser_type",
            json!({"element": "Name", "target": name, "text": "Ann"}),
        ),
    )
    .await;
    let quote = find_ref(&snapshot, "button", "Request a quote");
    let submitting = tokio::spawn(async move {
        let answer = bot
            .call(browser_call(
                "browser_click",
                json!({"element": "Request a quote", "target": quote}),
            ))
            .await;
        (bot, answer)
    });
    let approval = timeout(Duration::from_secs(30), waiting_approval(&mut seen))
        .await
        .unwrap();
    eprintln!("approval: {}\n{}", approval.title, approval.detail);
    assert!(
        approval.title.contains("Submit \"Request a quote\""),
        "{}",
        approval.title
    );
    assert!(approval.detail.contains("Name: Ann"), "{}", approval.detail);
    let picture = approval.picture.clone().expect("a picture of the page");
    use base64::Engine as _;
    let jpeg = base64::engine::general_purpose::STANDARD
        .decode(&picture.jpeg)
        .unwrap();
    assert!(jpeg.starts_with(&[0xFF, 0xD8]));
    assert!(jpeg.len() <= mphant_protocol::MAX_APPROVAL_PICTURE_BYTES);
    assert!(picture.width <= 800, "{picture:?}");
    let kept = std::env::temp_dir().join("mphant-browser-real-approval.jpg");
    std::fs::write(&kept, &jpeg).unwrap();
    eprintln!(
        "approval picture: {} x {}, {} bytes, in {}",
        picture.width,
        picture.height,
        jpeg.len(),
        kept.display()
    );
    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    let (mut bot, submitted) = timeout(slow, submitting).await.unwrap().unwrap();
    eprintln!("submitted: {submitted:?}");
    let after = text(&mut bot, call("browser_snapshot", json!({}))).await;
    eprintln!("--- after ---\n{after}");
    assert!(after.contains("Thanks"));

    // A refusal on a card field and a pay button.
    text(
        &mut bot,
        call("browser_navigate", json!({"url": format!("{site}/pay")})),
    )
    .await;
    let pay = text(&mut bot, call("browser_snapshot", json!({}))).await;
    let field = find_ref(&pay, "textbox", "Card number");
    let typed = refused(
        &mut bot,
        call(
            "browser_type",
            json!({"element": "Card number", "target": field, "text": "4242424242424242"}),
        ),
    )
    .await;
    eprintln!("type a card number: refused: {typed}");
    let button = find_ref(&pay, "button", "Pay now");
    let paid = refused(
        &mut bot,
        call(
            "browser_click",
            json!({"element": "Pay now", "target": button}),
        ),
    )
    .await;
    eprintln!("click Pay now: refused: {paid}");
    let evaluated = refused(
        &mut bot,
        call("browser_evaluate", json!({"function": "() => 1"})),
    )
    .await;
    eprintln!("evaluate: refused: {evaluated}");
    assert!(home.0.join("browsers/shop/profile").is_dir());

    // The user takes over, opens the shop and types a name into the page;
    // the bot sees it once the browser is handed back.
    let laptop_code = pair(&home.0, "laptop2", true);
    let mut laptop = Connection::connect(&addr, &laptop_code).await.unwrap();
    assert!(matches!(
        laptop
            .call(Command::TakeOver { bot: "shop".into() })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
    let input = |input| Command::BrowserInput {
        bot: "shop".into(),
        input,
    };
    let open = input(BrowserInput::Navigate {
        url: format!("{site}/"),
    });
    assert!(matches!(
        laptop.call(open).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    tokio::time::sleep(Duration::from_millis(500)).await;
    // The Name field's box in the first snapshot, in a frame as wide as the page.
    let (x, y) = (126, 124);
    for action in [PointerAction::Down, PointerAction::Up] {
        let click = input(BrowserInput::Pointer {
            action,
            x,
            y,
            button: PointerButton::Left,
            clicks: 1,
        });
        assert!(matches!(
            laptop.call(click).await.unwrap(),
            ServerMessage::Done { .. }
        ));
    }
    let typed = input(BrowserInput::Text { text: "Bea".into() });
    assert!(matches!(
        laptop.call(typed).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert!(matches!(
        laptop
            .call(Command::HandBack { bot: "shop".into() })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
    let seen_by_bot = text(&mut bot, call("browser_snapshot", json!({}))).await;
    eprintln!("--- after the take-over ---\n{seen_by_bot}");
    assert!(
        seen_by_bot.contains("textbox \"Name\"") && seen_by_bot.contains("Bea"),
        "{seen_by_bot}"
    );

    // A forgotten browser opens afresh when the user takes it over; once
    // handed back, watchers see the tab the bot works in.
    let done = |answer: ServerMessage| assert!(matches!(answer, ServerMessage::Done { .. }));
    let shop = || "shop".to_owned();
    done(
        user.call(Command::ForgetBrowser { bot: shop() })
            .await
            .unwrap(),
    );
    let mut laptop = Connection::connect(&addr, &laptop_code).await.unwrap();
    done(
        timeout(slow, laptop.call(Command::TakeOver { bot: shop() }))
            .await
            .unwrap()
            .unwrap(),
    );
    done(
        laptop
            .call(Command::WatchBrowser { bot: shop() })
            .await
            .unwrap(),
    );
    let blank = timeout(Duration::from_secs(10), shown_after(&mut laptop, 0))
        .await
        .unwrap();
    eprintln!("taken over afresh: {blank:?}");
    done(
        laptop
            .call(Command::HandBack { bot: shop() })
            .await
            .unwrap(),
    );
    timeout(
        slow,
        bot.call(call(
            "browser_navigate",
            json!({"url": format!("{site}/pay")}),
        )),
    )
    .await
    .unwrap()
    .unwrap();
    let paying = timeout(Duration::from_secs(20), async {
        loop {
            let shown = shown_after(&mut laptop, 0).await;
            if shown.url.ends_with("/pay") {
                return shown;
            }
        }
    })
    .await
    .unwrap();
    eprintln!("the bot's tab: {paying:?}");
}
