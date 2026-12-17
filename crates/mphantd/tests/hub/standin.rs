//! A stand-in hub for pictures of the apps: a real hub in a temp home with
//! two skills, the bot `shop` that may follow one of them, and its browser
//! waiting for the user to allow a click, the approval carrying a picture of
//! the page (`fixtures/browser/shop.jpg`). It listens on every interface and
//! writes pairing links into `MPH_STANDIN_DIR`: `link` for this computer and
//! `link-docker` for a container on it. It runs until `stop` appears there,
//! or for ten minutes.
//!
//! ```sh
//! MPH_STANDIN_DIR=/tmp/standin cargo test -p mphantd --test hub standin -- --ignored --nocapture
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

#[tokio::test]
#[ignore = "a hub for the apps' pictures; runs until told to stop"]
async fn standin() {
    let Some(out) = std::env::var_os("MPH_STANDIN_DIR").map(PathBuf::from) else {
        return;
    };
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
    for _ in 0..600 {
        if stop.exists() || asking.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    asking.abort();
    // Before its home is removed.
    hub.abort();
    let _ = hub.await;
}
