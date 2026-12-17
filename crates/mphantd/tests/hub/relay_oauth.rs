//! Remote MCP OAuth through the owner's relay (#72 phase 3,
//! `docs/remote-mcp.md`, OAuth through the relay): the relay passes OAuth's
//! routes on with their `path` and `query`, and the hub answers them for
//! its public URL there, a resource of its own, exactly as on loopback.

use std::collections::{BTreeMap, HashMap};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mphant_protocol::hex;
use mphant_protocol::relay::{self as wire, Control};
use reqwest::Url;
use sha2::{Digest, Sha256};

use super::relay_mcp::{Relay, hub_at_relay, json_of};
use super::*;

const REDIRECT: &str = "https://vendor.example/oauth/callback";
const VERIFIER: &str = "a-verifier-of-forty-three-or-more-unreserved-characters";
const FORM: (&str, &str) = ("content-type", "application/x-www-form-urlencoded");
/// MCP requests the hub answers at once, through the relay as on loopback
/// (`mcp::MAX_CONNECTIONS`).
const HUB_AT_ONCE: u32 = 16;

/// The headers of an MCP request a client sends with `bearer`.
fn mcp_headers(bearer: &str) -> [(&'static str, &str); 3] {
    [
        ("authorization", bearer),
        ("content-type", "application/json"),
        ("accept", "application/json, text/event-stream"),
    ]
}

/// Passes on a request to the hub's public URL, `path` naming the OAuth
/// route as the relay does (none for `/mcp` itself).
fn send(
    relay: &Relay,
    r: u32,
    method: &str,
    path: Option<&str>,
    query: Option<&str>,
    headers: &[(&str, &str)],
    body: &str,
) {
    let request = Control::McpRequest {
        r,
        method: method.to_owned(),
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        body: body.to_owned(),
        path: path.map(str::to_owned),
        query: query.map(str::to_owned),
    };
    relay.to_hub.send(request).unwrap();
}

/// [`send`], and the hub's whole answer.
async fn fetch(
    relay: &mut Relay,
    r: u32,
    method: &str,
    path: Option<&str>,
    query: Option<&str>,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, BTreeMap<String, String>, String) {
    send(relay, r, method, path, query, headers, body);
    relay.answer(r).await
}

fn encoded(pairs: &[(&str, &str)]) -> String {
    Url::parse_with_params("http://form/", pairs)
        .unwrap()
        .query()
        .unwrap()
        .to_owned()
}

fn call(tool: &str, arguments: Value) -> String {
    json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments },
    })
    .to_string()
}

/// Where a waiting page sends the browser, as its query parameters.
fn location(headers: &BTreeMap<String, String>) -> HashMap<String, String> {
    let location = &headers["location"];
    assert!(location.starts_with(REDIRECT), "{location}");
    Url::parse(location)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

/// A hub at a relay that carries its MCP, turned on there, with `pal`;
/// the hub's public URL at the relay.
async fn at_relay(home: &Home) -> (Relay, Client, mpsc::UnboundedReceiver<Seen>, String) {
    install_app(&home.0);
    let (mut relay, user, seen) = hub_at_relay(&home.0, true).await;
    create_fake_bot(&user, &home.0).await;
    mphantd::relay::set_mcp(&home.0, true).unwrap();
    assert_eq!(
        relay.next_mcp().await,
        Control::Mcp {
            on: true,
            oauth: true
        }
    );
    let id = hex::encode(&mphantd::fingerprint(&home.0).unwrap());
    let public = wire::mcp_url(&relay.host, &id);
    (relay, user, seen, public)
}

fn register(home: &Home) -> String {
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
    client_id
}

/// The sign-in request a client sends the browser to, for `resource`.
fn sign_in_query(client_id: &str, resource: &str) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER.as_bytes()));
    encoded(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("state", "s1"),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("scope", "mcp offline_access"),
        ("resource", resource),
    ])
}

/// The code and the waiting page's address a sign-in page shows.
fn shown(page: &str) -> (String, String) {
    let between = |start: &str, end: char| {
        page.split(start)
            .nth(1)
            .and_then(|rest| rest.split(end).next())
            .unwrap()
            .to_owned()
    };
    (
        between("<p class=\"code\">", '<'),
        between("<a href=\"", '"'),
    )
}

#[tokio::test]
async fn a_client_signs_in_through_the_relay_and_calls_its_tools() {
    let home = Home::new("relayoauth");
    let (mut relay, user, mut seen, public) = at_relay(&home).await;
    let id = public.rsplit('/').next().unwrap().to_owned();
    let metadata = format!(
        "http://{}/.well-known/oauth-protected-resource/mcp/{id}",
        relay.host
    );

    // Until the owner registers a client, OAuth's routes do not exist and
    // a 401 names no metadata.
    let resource_metadata = Some("/.well-known/oauth-protected-resource");
    let (status, ..) = fetch(&mut relay, 1, "GET", resource_metadata, None, &[], "").await;
    assert_eq!(status, 404);
    let (status, headers, _) = fetch(&mut relay, 2, "POST", None, None, &[], "").await;
    assert_eq!(status, 401);
    assert_eq!(headers["www-authenticate"], r#"Bearer realm="miniphant""#);

    // Registered: the documents name the relay's address, where the
    // client reaches the hub.
    let client_id = register(&home);
    let (status, headers, _) = fetch(&mut relay, 3, "POST", None, None, &[], "").await;
    assert_eq!(status, 401);
    assert!(
        headers["www-authenticate"].contains(&format!("resource_metadata=\"{metadata}\"")),
        "{headers:?}"
    );
    let (status, _, body) = fetch(&mut relay, 4, "GET", resource_metadata, None, &[], "").await;
    assert_eq!(status, 200, "{body}");
    let document: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(document["resource"], public);
    assert_eq!(document["authorization_servers"], json!([public]));
    let server_metadata = Some("/.well-known/oauth-authorization-server");
    let (status, _, body) = fetch(&mut relay, 5, "GET", server_metadata, None, &[], "").await;
    assert_eq!(status, 200, "{body}");
    let document: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(document["issuer"], public);
    assert_eq!(
        document["authorization_endpoint"],
        format!("{public}/authorize")
    );
    assert_eq!(document["token_endpoint"], format!("{public}/token"));
    assert_eq!(document["revocation_endpoint"], format!("{public}/revoke"));

    // The browser opens the sign-in page, with an Origin of its own, which
    // only the sign-in pages take.
    let query = sign_in_query(&client_id, &public);
    let browser = [("origin", "https://vendor.example")];
    let (status, headers, page) = fetch(
        &mut relay,
        6,
        "GET",
        Some("/authorize"),
        Some(&query),
        &browser,
        "",
    )
    .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(headers["x-frame-options"], "DENY");
    assert_eq!(headers["cache-control"], "no-store");
    let (code, wait) = shown(&page);
    let wait_query = wait
        .strip_prefix(&format!("{public}/authorize/wait?"))
        .expect("the waiting page is at the relay too")
        .to_owned();
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mcp: let chatgpt use pal's tools");
    assert!(approval.detail.contains(&code), "{}", approval.detail);
    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    let wait_path = Some("/authorize/wait");
    let (status, headers, _) = fetch(
        &mut relay,
        7,
        "GET",
        wait_path,
        Some(&wait_query),
        &browser,
        "",
    )
    .await;
    assert_eq!(status, 303);
    let sent = location(&headers);
    assert_eq!(sent["state"], "s1");
    assert_eq!(sent["iss"], public);

    // Redeemed at the token endpoint, through the relay.
    let redeem = encoded(&[
        ("grant_type", "authorization_code"),
        ("client_id", &client_id),
        ("code", &sent["code"]),
        ("redirect_uri", REDIRECT),
        ("code_verifier", VERIFIER),
    ]);
    let (status, headers, body) = fetch(
        &mut relay,
        8,
        "POST",
        Some("/token"),
        None,
        &[FORM],
        &redeem,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(headers["pragma"], "no-cache");
    let tokens: Value = serde_json::from_str(&body).unwrap();
    let access = tokens["access_token"].as_str().unwrap().to_owned();
    let refresh = tokens["refresh_token"].as_str().unwrap().to_owned();
    assert!(access.starts_with("mphat_"), "{tokens}");

    // The access token calls the client's tools, as the bot.
    let bearer = format!("Bearer {access}");
    let mcp = mcp_headers(&bearer);
    let read = call("mail__read_note", json!({ "id": 7 }));
    let (status, headers, body) = fetch(&mut relay, 9, "POST", None, None, &mcp, &read).await;
    assert_eq!(status, 200);
    assert_eq!(
        json_of(&headers, &body)["result"]["content"][0]["text"],
        "read_note ok token=[hidden]"
    );
    let off_list = call("remember", json!({ "text": "x" }));
    let (_, headers, body) = fetch(&mut relay, 10, "POST", None, None, &mcp, &off_list).await;
    assert_eq!(
        json_of(&headers, &body)["error"]["message"],
        "Unknown tool: remember"
    );

    // A web page reaches neither the token endpoint nor `/mcp`.
    let page = ("origin", "https://evil.example");
    let (status, ..) = fetch(
        &mut relay,
        11,
        "POST",
        Some("/token"),
        None,
        &[FORM, page],
        &redeem,
    )
    .await;
    assert_eq!(status, 403);
    let with_origin = [mcp[0], mcp[1], page];
    let (status, ..) = fetch(&mut relay, 12, "POST", None, None, &with_origin, &read).await;
    assert_eq!(status, 403);

    // Tokens are bound to the relay's URL: the same grant for the
    // loopback listener's is refused here.
    let store = home.0.join("mcp-oauth.json");
    let kept = std::fs::read_to_string(&store).unwrap();
    std::fs::write(&store, kept.replace(&public, "http://127.0.0.1:4748/mcp")).unwrap();
    let (status, ..) = fetch(&mut relay, 13, "POST", None, None, &mcp, &read).await;
    assert_eq!(status, 401);
    std::fs::write(&store, kept).unwrap();

    // Refreshed through the relay: the old access token ends.
    let renew = encoded(&[
        ("grant_type", "refresh_token"),
        ("client_id", &client_id),
        ("refresh_token", &refresh),
    ]);
    let (status, _, body) = fetch(
        &mut relay,
        14,
        "POST",
        Some("/token"),
        None,
        &[FORM],
        &renew,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let renewed: Value = serde_json::from_str(&body).unwrap();
    let (status, headers, _) = fetch(&mut relay, 15, "POST", None, None, &mcp, &read).await;
    assert_eq!(status, 401);
    assert!(headers["www-authenticate"].contains(r#"error="invalid_token""#));
    let bearer = format!("Bearer {}", renewed["access_token"].as_str().unwrap());
    let mcp = mcp_headers(&bearer);
    let (status, ..) = fetch(&mut relay, 16, "POST", None, None, &mcp, &read).await;
    assert_eq!(status, 200);

    // Revoked by the client through the relay.
    let revoke = encoded(&[
        ("client_id", &client_id),
        ("token", renewed["refresh_token"].as_str().unwrap()),
    ]);
    let (status, ..) = fetch(
        &mut relay,
        17,
        "POST",
        Some("/revoke"),
        None,
        &[FORM],
        &revoke,
    )
    .await;
    assert_eq!(status, 200);
    let (status, ..) = fetch(&mut relay, 18, "POST", None, None, &mcp, &read).await;
    assert_eq!(status, 401);

    // Off: OAuth's routes close with `/mcp`.
    mphantd::relay::set_mcp(&home.0, false).unwrap();
    assert_eq!(
        relay.next_mcp().await,
        Control::Mcp {
            on: false,
            oauth: false
        }
    );
    let (status, ..) = fetch(&mut relay, 19, "GET", resource_metadata, None, &[], "").await;
    assert_eq!(status, 403);
    let (status, ..) = fetch(
        &mut relay,
        20,
        "POST",
        Some("/token"),
        None,
        &[FORM],
        &renew,
    )
    .await;
    assert_eq!(status, 403);
    // Only the two reads that were let through reached the app.
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n".repeat(2));
}

#[tokio::test]
async fn a_sign_in_for_another_resource_is_sent_back_refused() {
    let home = Home::new("relayoauthaud");
    let (mut relay, _user, _seen, public) = at_relay(&home).await;
    let client_id = register(&home);
    // The loopback listener's URL is another resource than the relay's.
    let query = sign_in_query(&client_id, "http://127.0.0.1:4748/mcp");
    let (status, headers, _) = fetch(
        &mut relay,
        1,
        "GET",
        Some("/authorize"),
        Some(&query),
        &[],
        "",
    )
    .await;
    assert_eq!(status, 303);
    let sent = location(&headers);
    assert_eq!(sent["error"], "invalid_target");
    assert_eq!(sent["iss"], public);
}

#[tokio::test]
async fn sign_in_pages_held_through_the_relay_count_against_the_hubs_limit() {
    let home = Home::new("relayoauthheld");
    let (mut relay, _user, mut seen, public) = at_relay(&home).await;
    let client_id = register(&home);
    let query = sign_in_query(&client_id, &public);
    let (status, _, page) = fetch(
        &mut relay,
        1,
        "GET",
        Some("/authorize"),
        Some(&query),
        &[],
        "",
    )
    .await;
    assert_eq!(status, 200, "{page}");
    let (_, wait) = shown(&page);
    let wait_query = wait.split_once('?').unwrap().1.to_owned();
    waiting_approval(&mut seen).await;

    // Each waiting page is held while the user has not answered; the hub
    // answers as many at once as it serves connections, and refuses more.
    let held = 10..10 + HUB_AT_ONCE;
    for r in held.clone() {
        send(
            &relay,
            r,
            "GET",
            Some("/authorize/wait"),
            Some(&wait_query),
            &[],
            "",
        );
    }
    let (status, ..) = fetch(&mut relay, 100, "POST", None, None, &[], "").await;
    assert_eq!(status, 503);

    // Browsers that leave free their places.
    for r in held {
        relay.to_hub.send(Control::McpCancel { r }).unwrap();
    }
    let (status, ..) = fetch(&mut relay, 101, "POST", None, None, &[], "").await;
    assert_eq!(status, 401);
}
