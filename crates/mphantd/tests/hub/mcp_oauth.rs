//! Remote MCP OAuth on the loopback listener (#72 phase 3,
//! `docs/remote-mcp.md`): an owner-registered client signs in with PKCE,
//! the user consents on a paired device by matching the code on the page,
//! and the access token it gets calls the client's tools as the bot.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use sha2::{Digest, Sha256};

use super::*;

const REDIRECT: &str = "https://vendor.example/oauth/callback";
const VERIFIER: &str = "a-verifier-of-forty-three-or-more-unreserved-characters";

/// A hub serving MCP on loopback, `laptop` paired with it, and the base
/// URL of the listener with what the laptop sees.
async fn hub_with_mcp(home: &Path) -> (String, Client, mpsc::UnboundedReceiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut config = config(home);
    config.mcp_listen = Some("127.0.0.1:0".parse().unwrap());
    tokio::spawn(async move { mphantd::run(config, listener).await });
    let code = pair(home, "laptop", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let listening = std::fs::read_to_string(home.join("mcp-listen")).unwrap();
    (format!("http://{listening}"), client, seen)
}

fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn encoded(pairs: &[(&str, &str)]) -> String {
    Url::parse_with_params("http://form/", pairs)
        .unwrap()
        .query()
        .unwrap()
        .to_owned()
}

/// Starts a sign-in in the "browser"; returns the page's status and body.
async fn authorize(base: &str, client_id: &str, extra: &[(&str, &str)]) -> (u16, String) {
    let challenge = challenge(VERIFIER);
    let resource = format!("{base}/mcp");
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("state", "s1"),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("scope", "mcp offline_access"),
        ("resource", resource.as_str()),
    ];
    pairs.retain(|(key, _)| !extra.iter().any(|(k, _)| k == key));
    pairs.extend_from_slice(extra);
    let url = format!("{base}/mcp/authorize?{}", encoded(&pairs));
    let page = http().get(url).send().await.unwrap();
    let status = page.status().as_u16();
    (status, page.text().await.unwrap())
}

/// The code and the waiting page's address the sign-in page shows.
fn shown(page: &str) -> (String, String) {
    let code = page
        .split("<p class=\"code\">")
        .nth(1)
        .and_then(|rest| rest.split('<').next())
        .unwrap()
        .to_owned();
    let wait = page
        .split("<a href=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_owned();
    (code, wait)
}

/// Where the waiting page sends the browser, as its query parameters.
async fn sent_back(wait: &str) -> std::collections::HashMap<String, String> {
    let answer = timeout(LONG_WAIT, http().get(wait).send())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.status(), 303);
    let location = answer.headers()["location"].to_str().unwrap();
    assert!(location.starts_with(REDIRECT), "{location}");
    Url::parse(location)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

/// Runs a sign-in to the user's answer; returns where the browser is sent.
async fn sign_in(
    base: &str,
    client_id: &str,
    user: &Client,
    seen: &mut mpsc::UnboundedReceiver<Seen>,
    allow: bool,
) -> std::collections::HashMap<String, String> {
    let (status, page) = authorize(base, client_id, &[]).await;
    assert_eq!(status, 200, "{page}");
    let (code, wait) = shown(&page);
    let approval = waiting_approval(seen).await;
    assert_eq!(approval.title, "mcp: let chatgpt use pal's tools");
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert!(approval.detail.contains(&code), "{}", approval.detail);
    assert!(approval.detail.contains("mail__send_mail"));
    assert_eq!(
        approval.destination.as_deref(),
        Some("https://vendor.example")
    );
    user.call(Command::Decide {
        approval: approval.id,
        allow,
    })
    .await
    .unwrap();
    sent_back(&wait).await
}

/// Posts a form to the token or revocation endpoint.
async fn post_form(base: &str, path: &str, pairs: &[(&str, &str)]) -> (u16, Value) {
    let answer = http()
        .post(format!("{base}/mcp/{path}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(encoded(pairs))
        .send()
        .await
        .unwrap();
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn redeem(base: &str, client_id: &str, code: &str, verifier: &str) -> (u16, Value) {
    let pairs = [
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("redirect_uri", REDIRECT),
        ("code_verifier", verifier),
    ];
    post_form(base, "token", &pairs).await
}

async fn refresh(base: &str, client_id: &str, token: &str) -> (u16, Value) {
    let pairs = [
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", token),
    ];
    post_form(base, "token", &pairs).await
}

/// An MCP request with `token`; its status, and the last JSON-RPC message.
async fn mcp(base: &str, token: &str, message: Value) -> (u16, Value) {
    let answer = http()
        .post(format!("{base}/mcp"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .bearer_auth(token)
        .body(message.to_string())
        .send()
        .await
        .unwrap();
    let status = answer.status().as_u16();
    let body = answer.text().await.unwrap();
    let last = body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .next_back()
        .unwrap_or(&body);
    (status, serde_json::from_str(last).unwrap_or(Value::Null))
}

fn call(tool: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments },
    })
}

fn tools_list() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })
}

/// Rewrites the hub's OAuth store, as time passing or a bug would.
fn alter_grants(home: &Path, change: impl Fn(&mut Value)) {
    let path = home.join("mcp-oauth.json");
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for grant in kept["grants"].as_array_mut().unwrap() {
        change(grant);
    }
    std::fs::write(&path, serde_json::to_vec(&kept).unwrap()).unwrap();
}

async fn ready(home: &Home) -> (String, Client, mpsc::UnboundedReceiver<Seen>, String) {
    install_app(&home.0);
    let (base, user, seen) = hub_with_mcp(&home.0).await;
    create_fake_bot(&user, &home.0).await;
    let tools = ["mail__read_note", "mail__send_mail"].map(str::to_owned);
    let (client_id, secret) = mphantd::mcp::new_oauth_client(
        &home.0,
        "chatgpt",
        "pal",
        &tools,
        &[REDIRECT.to_owned()],
        false,
    )
    .unwrap();
    assert!(secret.is_none());
    (base, user, seen, client_id)
}

#[tokio::test]
async fn oauth_is_off_until_a_client_is_registered() {
    let home = Home::new("oauthoff");
    let (base, _user, _seen) = hub_with_mcp(&home.0).await;
    let metadata = format!("{base}/.well-known/oauth-protected-resource/mcp");
    assert_eq!(http().get(&metadata).send().await.unwrap().status(), 404);
    let token = http()
        .post(format!("{base}/mcp/token"))
        .send()
        .await
        .unwrap();
    assert_eq!(token.status(), 404);
    let refused = http().post(format!("{base}/mcp")).send().await.unwrap();
    assert_eq!(refused.status(), 401);
    assert_eq!(
        refused.headers()["www-authenticate"],
        r#"Bearer realm="miniphant""#
    );
}

#[tokio::test]
async fn a_client_signs_in_with_pkce_after_the_user_consents_and_calls_its_tools() {
    let home = Home::new("oauthflow");
    let (base, user, mut seen, client_id) = ready(&home).await;
    let resource = format!("{base}/mcp");

    // The documents say where to sign in.
    let unauthorized = http().post(&resource).send().await.unwrap();
    assert_eq!(unauthorized.status(), 401);
    let challenge = unauthorized.headers()["www-authenticate"].to_str().unwrap();
    let metadata = format!("{base}/.well-known/oauth-protected-resource/mcp");
    assert!(challenge.contains(&metadata), "{challenge}");
    let document: Value = http()
        .get(&metadata)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(document["resource"], resource.as_str());
    assert_eq!(document["authorization_servers"][0], resource.as_str());
    let server = format!("{base}/.well-known/oauth-authorization-server/mcp");
    let server: Value = http()
        .get(&server)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(server["issuer"], resource.as_str());
    assert_eq!(server["token_endpoint"], format!("{resource}/token"));
    assert_eq!(server["code_challenge_methods_supported"], json!(["S256"]));
    assert!(server.get("registration_endpoint").is_none());

    // The user approves on their device; the browser goes back with a code.
    let back = sign_in(&base, &client_id, &user, &mut seen, true).await;
    assert_eq!(back["state"], "s1");
    assert_eq!(back["iss"], resource);
    let code = back["code"].clone();

    let (status, tokens) = redeem(&base, &client_id, &code, VERIFIER).await;
    assert_eq!(status, 200, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    let access = tokens["access_token"].as_str().unwrap().to_owned();
    let refresh_token = tokens["refresh_token"].as_str().unwrap().to_owned();
    assert!(access.starts_with("mphat_"), "{access}");
    assert!(refresh_token.starts_with("mphrt_"), "{refresh_token}");
    let stored = std::fs::read_to_string(home.0.join("mcp-oauth.json")).unwrap();
    assert!(!stored.contains(&access[6..]) && !stored.contains(&refresh_token[6..]));

    // The access token sees the client's tools only, and reads at once.
    let (status, listed) = mcp(&base, &access, tools_list()).await;
    assert_eq!(status, 200);
    let mut names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["mail__read_note", "mail__send_mail"]);
    let (_, read) = mcp(&base, &access, call("mail__read_note", json!({ "id": 7 }))).await;
    assert_eq!(
        read["result"]["content"][0]["text"],
        "read_note ok token=[hidden]"
    );
    let (_, refused) = mcp(&base, &access, call("remember", json!({}))).await;
    assert_eq!(refused["error"]["message"], "Unknown tool: remember");

    // Sending waits for the user, who is told which client asks.
    let sending = tokio::spawn({
        let (base, access) = (base.clone(), access.clone());
        async move {
            mcp(
                &base,
                &access,
                call("mail__send_mail", json!({ "to": "x" })),
            )
            .await
        }
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: send_mail (for chatgpt, over MCP)");
    assert!(!sending.is_finished());
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");
    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    let (_, sent) = timeout(WAIT, sending).await.unwrap().unwrap();
    assert_eq!(
        sent["result"]["content"][0]["text"],
        "send_mail ok token=[hidden]"
    );

    // Refreshing rotates both tokens; the old access token is gone.
    let (status, renewed) = refresh(&base, &client_id, &refresh_token).await;
    assert_eq!(status, 200, "{renewed}");
    let access2 = renewed["access_token"].as_str().unwrap().to_owned();
    let refresh2 = renewed["refresh_token"].as_str().unwrap().to_owned();
    assert_ne!(refresh2, refresh_token);
    assert_eq!(mcp(&base, &access, tools_list()).await.0, 401);
    assert_eq!(mcp(&base, &access2, tools_list()).await.0, 200);

    // The refresh token it replaced, presented again, ends the grant.
    let (status, reused) = refresh(&base, &client_id, &refresh_token).await;
    assert_eq!(
        (status, reused["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    assert_eq!(mcp(&base, &access2, tools_list()).await.0, 401);
    assert_eq!(refresh(&base, &client_id, &refresh2).await.0, 400);
}

#[tokio::test]
async fn codes_are_bound_to_the_verifier_and_used_once() {
    let home = Home::new("oauthcode");
    let (base, user, mut seen, client_id) = ready(&home).await;

    // A wrong verifier burns the code.
    let back = sign_in(&base, &client_id, &user, &mut seen, true).await;
    let wrong = "another-verifier-of-forty-three-or-more-characters";
    let (status, refused) = redeem(&base, &client_id, &back["code"], wrong).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    let (status, _) = redeem(&base, &client_id, &back["code"], VERIFIER).await;
    assert_eq!(status, 400);

    // A code presented twice revokes the grant it gave.
    let back = sign_in(&base, &client_id, &user, &mut seen, true).await;
    let (status, tokens) = redeem(&base, &client_id, &back["code"], VERIFIER).await;
    assert_eq!(status, 200);
    let access = tokens["access_token"].as_str().unwrap();
    assert_eq!(mcp(&base, access, tools_list()).await.0, 200);
    let (status, reused) = redeem(&base, &client_id, &back["code"], VERIFIER).await;
    assert_eq!(
        (status, reused["error"].as_str()),
        (400, Some("invalid_grant"))
    );
    assert_eq!(mcp(&base, access, tools_list()).await.0, 401);
    let refresh_token = tokens["refresh_token"].as_str().unwrap();
    assert_eq!(refresh(&base, &client_id, refresh_token).await.0, 400);

    // An unknown client cannot redeem anything.
    let (status, refused) = redeem(&base, "mphc_nobody", "x", VERIFIER).await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (401, Some("invalid_client"))
    );
}

#[tokio::test]
async fn tokens_end_when_revoked_expired_or_for_another_resource() {
    let home = Home::new("oauthend");
    let (base, user, mut seen, client_id) = ready(&home).await;
    let mut tokens = Vec::new();
    for _ in 0..3 {
        let back = sign_in(&base, &client_id, &user, &mut seen, true).await;
        let (status, issued) = redeem(&base, &client_id, &back["code"], VERIFIER).await;
        assert_eq!(status, 200);
        let access = issued["access_token"].as_str().unwrap().to_owned();
        assert_eq!(mcp(&base, &access, tools_list()).await.0, 200);
        tokens.push((access, issued["refresh_token"].as_str().unwrap().to_owned()));
    }

    // The client revokes one grant by its refresh token; the others stay.
    let (access, refresh_token) = &tokens[0];
    let pairs = [
        ("client_id", client_id.as_str()),
        ("token", refresh_token.as_str()),
    ];
    assert_eq!(post_form(&base, "revoke", &pairs).await.0, 200);
    assert_eq!(mcp(&base, access, tools_list()).await.0, 401);
    assert_eq!(mcp(&base, &tokens[1].0, tools_list()).await.0, 200);

    // An access token past its hour is refused, saying so.
    let expired = &tokens[1].0;
    let digest = mphant_protocol::hex::encode(&Sha256::digest(expired.as_bytes()));
    alter_grants(&home.0, |grant| {
        if grant["access_sha256"] == digest.as_str() {
            grant["access_expires"] = json!(1);
        }
    });
    let refused = http()
        .post(format!("{base}/mcp"))
        .bearer_auth(expired)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);
    let challenge = refused.headers()["www-authenticate"].to_str().unwrap();
    assert!(
        challenge.contains(r#"error="invalid_token""#),
        "{challenge}"
    );

    // A token issued for another resource is not taken here, and none is
    // issued for one.
    let other = &tokens[2].0;
    alter_grants(&home.0, |grant| {
        grant["resource"] = json!("https://relay.example/mcp/0123abcd");
    });
    assert_eq!(mcp(&base, other, tools_list()).await.0, 401);
    let elsewhere = [("resource", "https://relay.example/mcp/0123abcd")];
    let (status, page) = authorize(&base, &client_id, &elsewhere).await;
    assert_eq!(status, 303, "{page}");

    // The owner removing the client ends everything it had.
    mphantd::mcp::revoke(&home.0, "chatgpt").unwrap();
    let (status, _) = authorize(&base, &client_id, &[]).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn sign_ins_of_unknown_clients_or_denied_by_the_user_give_nothing() {
    let home = Home::new("oauthdeny");
    let (base, user, mut seen, client_id) = ready(&home).await;

    // An unregistered client, or redirect URI, is told on the page; the
    // browser is sent nowhere and the user is not asked.
    let (status, page) = authorize(&base, "mphc_00000000000000000000000000000000", &[]).await;
    assert_eq!(status, 400);
    assert!(page.contains("not registered"), "{page}");
    let elsewhere = [("redirect_uri", "https://evil.example/cb")];
    let (status, page) = authorize(&base, &client_id, &elsewhere).await;
    assert_eq!(status, 400);
    assert!(page.contains("redirect URI"), "{page}");

    // The user says no: the browser goes back denied, with no code.
    let back = sign_in(&base, &client_id, &user, &mut seen, false).await;
    assert_eq!(back["error"], "access_denied");
    assert_eq!(back["state"], "s1");
    assert!(!back.contains_key("code"));
    let stored = std::fs::read_to_string(home.0.join("mcp-oauth.json")).unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored["grants"], json!([]));
}

/// A token client `grok` of `pal`, and a grant to `chatgpt`: the tokens
/// each holds, all working now.
async fn every_kind_of_token(
    home: &Home,
    base: &str,
    client_id: &str,
    user: &Client,
    seen: &mut mpsc::UnboundedReceiver<Seen>,
) -> (String, String, String) {
    let tools = ["mail__read_note"].map(str::to_owned);
    let token = mphantd::mcp::new_token(&home.0, "grok", "pal", &tools).unwrap();
    let back = sign_in(base, client_id, user, seen, true).await;
    let (status, issued) = redeem(base, client_id, &back["code"], VERIFIER).await;
    assert_eq!(status, 200, "{issued}");
    let access = issued["access_token"].as_str().unwrap().to_owned();
    let refresh_token = issued["refresh_token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("mphmcp_") && access.starts_with("mphat_"));
    assert!(refresh_token.starts_with("mphrt_"));
    for held in [&token, &access] {
        assert_eq!(mcp(base, held, tools_list()).await.0, 200);
    }
    (token, access, refresh_token)
}

/// Says that none of a bot's old tokens is taken by the bot of its name now.
async fn refused(
    base: &str,
    client_id: &str,
    (token, access, refresh_token): &(String, String, String),
) {
    for held in [token, access] {
        assert_eq!(mcp(base, held, tools_list()).await.0, 401, "{held}");
    }
    let (status, answer) = refresh(base, client_id, refresh_token).await;
    assert_eq!(
        (status, answer["error"].as_str()),
        (401, Some("invalid_client"))
    );
    let (status, page) = authorize(base, client_id, &[]).await;
    assert_eq!(status, 400);
    assert!(page.contains("not registered"), "{page}");
}

/// A client of another bot keeps OAuth served, so that what is refused is
/// refused for being the old bot's, not for OAuth being off.
fn client_of_another_bot(home: &Home) {
    std::fs::create_dir_all(home.0.join("bots/mate")).unwrap();
    std::fs::copy(
        home.0.join("bots/pal/bot.toml"),
        home.0.join("bots/mate/bot.toml"),
    )
    .unwrap();
    let tools = ["mail__read_note"].map(str::to_owned);
    mphantd::mcp::new_oauth_client(
        &home.0,
        "other",
        "mate",
        &tools,
        &[REDIRECT.to_owned()],
        false,
    )
    .unwrap();
}

fn client_names(home: &Path) -> Vec<String> {
    let tokens = mphantd::mcp::list(home)
        .unwrap()
        .into_iter()
        .map(|c| c.name);
    let oauth = mphantd::mcp::oauth_clients(home).unwrap().into_iter();
    tokens.chain(oauth.map(|(c, _)| c.name)).collect()
}

#[tokio::test]
async fn a_removed_bot_takes_its_clients_along_and_a_new_bot_of_its_name_inherits_none() {
    let home = Home::new("oauthbotgone");
    let (base, user, mut seen, client_id) = ready(&home).await;
    client_of_another_bot(&home);
    let old = every_kind_of_token(&home, &base, &client_id, &user, &mut seen).await;

    let remove = Command::RemoveBot { bot: "pal".into() };
    assert!(matches!(
        user.call(remove).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(client_names(&home.0), ["other"]);
    let stored = std::fs::read_to_string(home.0.join("mcp-oauth.json")).unwrap();
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(stored["grants"], json!([]));

    create_fake_bot(&user, &home.0).await;
    refused(&base, &client_id, &old).await;
}

#[tokio::test]
async fn a_bot_replaced_by_hand_or_by_an_import_refuses_the_clients_of_the_one_before() {
    let home = Home::new("oauthbotswap");
    let (base, user, mut seen, client_id) = ready(&home).await;
    client_of_another_bot(&home);
    let old = every_kind_of_token(&home, &base, &client_id, &user, &mut seen).await;

    // Deleted by hand and made again: its clients are still listed, and
    // refused.
    std::fs::remove_dir_all(home.0.join("bots/pal")).unwrap();
    create_fake_bot(&user, &home.0).await;
    refused(&base, &client_id, &old).await;
    assert_eq!(client_names(&home.0), ["grok", "chatgpt", "other"]);

    // Made again for the bot there now, they work until an import replaces
    // it, which takes them away.
    mphantd::mcp::revoke(&home.0, "grok").unwrap();
    mphantd::mcp::revoke(&home.0, "chatgpt").unwrap();
    let tools = ["mail__read_note", "mail__send_mail"].map(str::to_owned);
    let (client_id, _) = mphantd::mcp::new_oauth_client(
        &home.0,
        "chatgpt",
        "pal",
        &tools,
        &[REDIRECT.to_owned()],
        false,
    )
    .unwrap();
    let new = every_kind_of_token(&home, &base, &client_id, &user, &mut seen).await;
    let archive = home.0.join("pal.zip");
    let mut hub = &user;
    mphant_client::export_bot(&mut hub, "pal", &archive, &mut |_, _| {})
        .await
        .unwrap();
    let replacing = ImportChoices {
        replace: true,
        trust: true,
        ..ImportChoices::default()
    };
    let imported = import(&user, &archive, replacing).await.unwrap();
    assert!(
        matches!(&imported, Imported::Bot { name, .. } if name == "pal"),
        "{imported:?}"
    );
    assert_eq!(client_names(&home.0), ["other"]);
    refused(&base, &client_id, &new).await;
}
