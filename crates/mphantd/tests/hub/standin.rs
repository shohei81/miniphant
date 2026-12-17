//! A stand-in hub for pictures of the apps: a real hub in a temp home with
//! two skills, the bot `shop` that may follow one of them, and its browser
//! waiting for the user to allow a click, the approval carrying a picture of
//! the page (`fixtures/browser/shop.jpg`). It listens on every interface and
//! writes pairing links into `MPH_STANDIN_DIR`: `link` for this computer and
//! `link-docker` for a container on it. It runs until `stop` appears there,
//! or for ten minutes; `MPH_STANDIN_MINUTES=<n>` sets another limit, and
//! `MPH_STANDIN_MINUTES=0` keeps it running until `stop` appears.
//!
//! ```sh
//! MPH_STANDIN_DIR=/tmp/standin cargo test -p mphantd --test hub standin -- --ignored --nocapture
//! MPH_STANDIN_DIR=/tmp/standin MPH_STANDIN_MINUTES=0 cargo test -p mphantd --test hub standin -- --ignored --nocapture
//! ```

use super::*;

/// A real picture of a shop's page, its button marked, as the hub marks it.
const SHOP_PICTURE: &[u8] = include_bytes!("../fixtures/browser/shop.jpg");

fn skill(home: &Path, name: &str, description: &str) {
    let dir = home.join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\nThe steps.\n"),
    )
    .unwrap();
}

/// How long the stand-in runs, from `MPH_STANDIN_MINUTES`: unset is ten
/// minutes, `0` is until told to stop (`None`).
fn lifetime(minutes: Option<&str>) -> Result<Option<Duration>, String> {
    let Some(minutes) = minutes else {
        return Ok(Some(Duration::from_secs(600)));
    };
    match minutes.trim().parse::<u64>() {
        Ok(0) => Ok(None),
        Ok(n) => Ok(Some(Duration::from_secs(n * 60))),
        Err(_) => Err(format!(
            "MPH_STANDIN_MINUTES={minutes:?}: not a whole number of minutes"
        )),
    }
}

/// Waits until `stop` exists, `done` says so, or `limit` (if any) passes.
async fn run_until(stop: &Path, limit: Option<Duration>, tick: Duration, done: impl Fn() -> bool) {
    let deadline = limit.map(|limit| tokio::time::Instant::now() + limit);
    while !stop.exists() && !done() && deadline.is_none_or(|d| tokio::time::Instant::now() < d) {
        tokio::time::sleep(tick).await;
    }
}

#[test]
fn standin_lifetime() {
    assert_eq!(lifetime(None), Ok(Some(Duration::from_secs(600))));
    assert_eq!(lifetime(Some("0")), Ok(None));
    assert_eq!(lifetime(Some(" 3 ")), Ok(Some(Duration::from_secs(180))));
    assert!(lifetime(Some("forever")).is_err());
    assert!(lifetime(Some("-1")).is_err());
}

#[tokio::test]
async fn standin_runs_until_stop() {
    let dir = Home::new("standin-stop");
    let stop = dir.0.join("stop");
    let tick = Duration::from_millis(5);
    // A limit ends it.
    let started = std::time::Instant::now();
    run_until(&stop, Some(Duration::from_millis(30)), tick, || false).await;
    assert!(started.elapsed() >= Duration::from_millis(30));
    // Without one, only `stop` does.
    let waiting = tokio::spawn({
        let stop = stop.clone();
        async move { run_until(&stop, None, tick, || false).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    std::fs::write(&stop, "").unwrap();
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
#[ignore = "a hub for the apps' pictures; runs until told to stop"]
async fn standin() {
    let Some(out) = std::env::var_os("MPH_STANDIN_DIR").map(PathBuf::from) else {
        return;
    };
    let minutes = std::env::var("MPH_STANDIN_MINUTES").ok();
    let limit = lifetime(minutes.as_deref()).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let home = Home::new("standin");
    super::browser::install(&home.0, true);
    std::fs::write(home.0.join("picture.jpg"), SHOP_PICTURE).unwrap();
    skill(
        &home.0,
        "weekly-report",
        "How to write the Friday report for the team.",
    );
    skill(
        &home.0,
        "meter-reading",
        "Where the landlord wants the monthly meter reading sent.",
    );

    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = config(&home.0);
    let hub = tokio::spawn(async move { mphantd::run(config, listener).await });
    let local = format!("127.0.0.1:{port}");
    let mut user = Connection::connect(&local, &pair(&home.0, "standin", true))
        .await
        .unwrap();
    for (file, host) in [
        ("link", "127.0.0.1"),
        ("link-docker", "host.docker.internal"),
    ] {
        let link = direct(format!("{host}:{port}"), pair(&home.0, file, true));
        std::fs::write(out.join(file), link.to_string()).unwrap();
    }

    let added = Command::AddConnector {
        connector: "browser".into(),
    };
    assert!(matches!(
        user.call(added).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let shop = Command::CreateBot {
        name: "shop".into(),
        title: "Shopper".into(),
        engine: "opencode".into(),
        model: None,
        cwd: None,
        instructions: "Ask for quotes from shops.".into(),
    };
    user.call(shop).await.unwrap();
    let skills = Command::SetBotSkills {
        bot: "shop".into(),
        skills: Some(vec!["weekly-report".into()]),
    };
    assert!(matches!(
        user.call(skills).await.unwrap(),
        ServerMessage::Done { .. }
    ));

    // The bot reads the page, then asks to submit its form: the user decides.
    let mut bot = Connection::connect(&local, &pair(&home.0, "bot:shop", true))
        .await
        .unwrap();
    let browse = |tool: &str, arguments: Value| Command::AppCall {
        app: "browser".into(),
        tool: tool.into(),
        arguments: arguments.to_string(),
    };
    bot.call(browse(
        "browser_navigate",
        json!({"url": "https://shop.example/"}),
    ))
    .await
    .unwrap();
    let asking = tokio::spawn(async move {
        bot.call(browse(
            "browser_click",
            json!({"element": "Request a quote", "target": "e6"}),
        ))
        .await
    });
    println!(
        "standin: listening on port {port}, links in {}",
        out.display()
    );

    let stop = out.join("stop");
    run_until(&stop, limit, Duration::from_secs(1), || {
        asking.is_finished()
    })
    .await;
    asking.abort();
    // Before its home is removed.
    hub.abort();
    let _ = hub.await;
}
