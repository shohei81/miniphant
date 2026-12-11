//! Signing in to a service in a browser: OAuth 2.1 with PKCE, run by the
//! hub, which also keeps what the sign-in yields.
//!
//! The hub is the OAuth client. Where a service's MCP server says how it is
//! signed in to (MCP authorization: RFC 9728 and RFC 8414), the hub reads
//! it from there; an app can also spell the addresses out. The client the
//! sign-in runs under is one the user registered with the service and
//! typed in, or one the hub registers by itself where the service lets
//! anyone do that (RFC 7591). Miniphant ships none: an open project has no
//! secret to keep.
//!
//! Two ways lead to a sign-in:
//!
//! - **Authorization code.** The browser is sent to the service and comes
//!   back to an address on the hub's own machine
//!   (`http://127.0.0.1:<port>/callback`), where the hub listens while the
//!   sign-in is under way. A browser on another machine cannot reach that
//!   address; the device it runs on hands the address it was sent to back
//!   over its own connection to the hub. Either way the hub checks that
//!   the answer belongs to the sign-in it started (`state`, and `iss`
//!   where the service names itself) and takes each answer once.
//! - **Device code** (RFC 8628), where the app asks for it and the service
//!   has it: the user opens a page anywhere and types a short code.
//!
//! What comes out is kept in the vault as `<app>.oauth` and renewed there.
//! It reaches the service's MCP server with each request, or a command's
//! environment when the command is started, and nothing else.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use reqwest::Url;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::apps::{App, Fault};
use crate::bots::encrypted_or_local;
use crate::vault::Vault;

/// How long the user has to finish in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Time one request to the service gets.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// A sign-in is renewed this many seconds before it runs out.
const RENEW_BEFORE: i64 = 60;
/// The most one answer of the service is read.
const MAX_ANSWER_BYTES: usize = 1 << 20;
/// The most of a request the browser may send to the hub's own address.
const MAX_REDIRECT_BYTES: usize = 16 * 1024;
/// Seconds between two looks whether the user has typed the code, unless
/// the service names another pace.
const DEVICE_INTERVAL: u64 = 5;

/// How an app is signed in to, as `[app.oauth]` in `apps.toml` or
/// `[connector.oauth]` in the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct OAuth {
    /// What is asked for. When empty, what the service says it needs.
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Where the browser is sent and where the sign-in is fetched. Left
    /// out for a `url` whose server says so itself.
    #[serde(default)]
    pub authorize_url: Option<String>,
    #[serde(default)]
    pub token_url: Option<String>,
    /// Where a device code is asked for.
    #[serde(default)]
    pub device_url: Option<String>,
    /// Sign in by typing a code on a page instead of being sent back to
    /// the hub. Only where the service allows it for what is asked.
    #[serde(default)]
    pub device: bool,
    /// The client the sign-in runs under: its id, or `vault:<name>` for
    /// one kept in the vault. Left out, the hub registers itself with the
    /// service, where the service takes that.
    #[serde(default)]
    pub client_id: Option<String>,
    /// The client's secret, the same way. Many clients have none.
    #[serde(default)]
    pub client_secret: Option<String>,
    /// More to put into the address the browser is sent to, e.g.
    /// `access_type = "offline"`.
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    /// For a command: the environment variable that gets the access token.
    #[serde(default)]
    pub env: Option<String>,
}

impl OAuth {
    pub(crate) fn check(&self, app: &App) -> Result<()> {
        match (&self.authorize_url, &self.token_url) {
            (Some(authorize), Some(token)) => {
                for url in [Some(authorize), Some(token), self.device_url.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    if !encrypted_or_local(url) {
                        bail!("`{url}` is not encrypted; use https, or http only for this machine");
                    }
                }
            }
            (None, None) if app.url.is_some() => {}
            (None, None) => bail!("a command needs `authorize_url` and `token_url`"),
            _ => bail!("give both `authorize_url` and `token_url`, or neither"),
        }
        match (&app.url, &self.env) {
            (Some(_), Some(_)) => {
                bail!("`env` is for a command; a url is sent the sign-in by itself")
            }
            (None, None) => {
                bail!("say with `env` which variable gives the command the access token")
            }
            _ => Ok(()),
        }
    }

    /// The vault secrets the client is read from, by name.
    pub(crate) fn secrets(&self) -> impl Iterator<Item = &str> {
        [&self.client_id, &self.client_secret]
            .into_iter()
            .flatten()
            .filter_map(|value| value.strip_prefix("vault:"))
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// The vault secret that holds an app's sign-in.
pub(crate) fn token_name(app: &str) -> String {
    format!("{app}.oauth")
}

/// The vault secret that holds the client the hub registered for an app.
pub(crate) fn client_name(app: &str) -> String {
    format!("{app}.oauth-client")
}

/// What the vault holds of a sign-in.
#[derive(Serialize, Deserialize)]
struct Held {
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    /// Seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<i64>,
    /// What renewing it takes.
    token_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resource: Option<String>,
    client: Client,
}

#[derive(Clone, Serialize, Deserialize)]
struct Client {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    /// The secret goes into the `Authorization` header, not the form.
    #[serde(default)]
    basic: bool,
}

/// A client the hub registered with a service by itself.
#[derive(Serialize, Deserialize)]
struct Registered {
    issuer: String,
    redirect: String,
    client: Client,
}

/// Where a service is signed in to.
#[derive(Clone)]
struct Endpoints {
    /// The service's name for itself, where it gave one.
    issuer: Option<String>,
    authorize: String,
    token: String,
    device: Option<String>,
    register: Option<String>,
    /// The service promises to name itself when it sends the browser back.
    names_itself: bool,
    /// What the sign-in is for (RFC 8707).
    resource: Option<String>,
    scopes: Vec<String>,
    /// How the service lets a client with a secret show it; `None` when it
    /// does not say.
    auth_methods: Option<Vec<String>>,
}

/// Whether two addresses name the same thing, give or take a final `/`.
fn same_address(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Compares without stopping at the first difference.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0, |differ, (x, y)| differ | (x ^ y))
            == 0
}

fn random(bytes: usize) -> Result<String> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer)
        .ok()
        .context("no system randomness")?;
    Ok(URL_SAFE_NO_PAD.encode(buffer))
}

/// `pairs` as an `application/x-www-form-urlencoded` body.
fn form(pairs: &[(&str, &str)]) -> String {
    let mut url = Url::parse("http://form/").expect("a fixed address parses");
    url.query_pairs_mut().extend_pairs(pairs);
    url.query().unwrap_or_default().to_owned()
}

/// The fields of the query in `target`, which is an address or the part of
/// one from the path on.
fn query(target: &str) -> Result<(String, HashMap<String, String>)> {
    let url = match target.starts_with('/') {
        true => Url::parse(&format!("http://127.0.0.1{target}")),
        false => Url::parse(target.trim()),
    }
    .ok()
    .context("that is not an address")?;
    let fields = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    Ok((url.path().to_owned(), fields))
}

/// Reads a JSON answer of bounded size. Its words are the service's and
/// stay here: callers say what was wrong in their own.
async fn read_json(mut response: reqwest::Response) -> Option<Value> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_ANSWER_BYTES {
            return None;
        }
    }
    serde_json::from_slice(&body).ok()
}

async fn get_json(http: &reqwest::Client, url: &str) -> Option<Value> {
    if !encrypted_or_local(url) {
        return None;
    }
    let response = http
        .get(url)
        .header(ACCEPT, "application/json")
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    read_json(response).await
}

/// The well-known addresses for `kinds` of metadata about `about`: with
/// the path of `about` after the well-known part, as RFC 8414 and RFC 9728
/// put it, and for OpenID also before it.
fn well_known(about: &str, kinds: &[&str]) -> Vec<String> {
    let Ok(url) = Url::parse(about) else {
        return Vec::new();
    };
    let origin = url.origin().ascii_serialization();
    let path = url.path().trim_end_matches('/');
    let mut found = Vec::new();
    for kind in kinds {
        found.push(format!(
            "{origin}/.well-known/{kind}{}",
            url.path().strip_suffix('/').map_or(url.path(), |_| path)
        ));
        if !path.is_empty() {
            match *kind {
                "openid-configuration" => found.push(format!("{origin}{path}/.well-known/{kind}")),
                _ => found.push(format!("{origin}/.well-known/{kind}")),
            }
        }
    }
    found.dedup();
    found
}

/// The value of `key="…"` in a `WWW-Authenticate` header.
fn challenge_field(header: &str, key: &str) -> Option<String> {
    let start = header.find(&format!("{key}=\""))? + key.len() + 2;
    let end = header[start..].find('"')?;
    Some(header[start..start + end].to_owned())
}

/// Finds where the app's service is signed in to.
async fn discover(http: &reqwest::Client, app: &App) -> Result<Endpoints> {
    let oauth = app
        .oauth
        .as_ref()
        .context("this app is not signed in to in a browser")?;
    if let (Some(authorize), Some(token)) = (&oauth.authorize_url, &oauth.token_url) {
        return Ok(Endpoints {
            issuer: None,
            authorize: authorize.clone(),
            token: token.clone(),
            device: oauth.device_url.clone(),
            register: None,
            names_itself: false,
            resource: None,
            scopes: oauth.scopes.clone(),
            auth_methods: None,
        });
    }
    let url = app
        .url
        .as_deref()
        .context("the app has no address to ask")?;
    // The server is asked without a sign-in; where it wants one, it says
    // where its description is and what to ask for.
    let probe = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
    let challenge = http
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .timeout(REQUEST_TIMEOUT)
        .body(probe.to_string())
        .send()
        .await
        .map_err(|e| anyhow::Error::new(Fault::Unreachable).context(e.without_url().to_string()))?
        .headers()
        .get(WWW_AUTHENTICATE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default();
    let mut described = Vec::new();
    described.extend(challenge_field(&challenge, "resource_metadata"));
    described.extend(well_known(url, &["oauth-protected-resource"]));
    let mut resource = None;
    for candidate in &described {
        if let Some(found) = get_json(http, candidate).await {
            resource = Some(found);
            break;
        }
    }
    let resource = resource.context("the service does not say how it is signed in to")?;
    let named = resource["resource"].as_str().unwrap_or_default();
    if !same_address(named, url) {
        bail!("the service's sign-in is for another address than the app's");
    }
    let issuer = resource["authorization_servers"][0]
        .as_str()
        .context("the service names nobody to sign in with")?;
    let kinds = ["oauth-authorization-server", "openid-configuration"];
    let mut server = None;
    for candidate in well_known(issuer, &kinds) {
        if let Some(found) = get_json(http, &candidate).await
            && found["issuer"]
                .as_str()
                .is_some_and(|named| same_address(named, issuer))
        {
            server = Some(found);
            break;
        }
    }
    let server = server.context("whoever the service signs in with does not describe itself")?;
    let address = |field: &str| -> Result<Option<String>> {
        match server[field].as_str() {
            Some(url) if encrypted_or_local(url) => Ok(Some(url.to_owned())),
            Some(_) => bail!("the service's `{field}` is not encrypted"),
            None => Ok(None),
        }
    };
    let listed = |field: &str| -> Option<Vec<String>> {
        let items = server[field].as_array()?;
        Some(
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
        )
    };
    // Without PKCE a code that leaks could be used by whoever caught it.
    if !listed("code_challenge_methods_supported")
        .is_some_and(|methods| methods.iter().any(|m| m == "S256"))
    {
        bail!("the service does not protect sign-ins the way Miniphant requires (PKCE)");
    }
    let scopes = if !oauth.scopes.is_empty() {
        oauth.scopes.clone()
    } else if let Some(asked) = challenge_field(&challenge, "scope") {
        asked.split_whitespace().map(str::to_owned).collect()
    } else {
        let supported = resource["scopes_supported"].as_array();
        supported
            .into_iter()
            .flatten()
            .filter_map(|scope| scope.as_str().map(str::to_owned))
            .collect()
    };
    Ok(Endpoints {
        issuer: server["issuer"].as_str().map(str::to_owned),
        authorize: address("authorization_endpoint")?
            .context("the service has no page to sign in on")?,
        token: address("token_endpoint")?.context("the service has nowhere to fetch a sign-in")?,
        device: address("device_authorization_endpoint")?,
        register: address("registration_endpoint")?,
        names_itself: server["authorization_response_iss_parameter_supported"] == true,
        resource: Some(named.to_owned()),
        scopes,
        auth_methods: listed("token_endpoint_auth_methods_supported"),
    })
}

/// A setting that is a value or `vault:<name>`.
fn setting(vault: &Vault, value: &str) -> Result<String> {
    match value.strip_prefix("vault:") {
        Some(name) => vault.get(name).context(Fault::SignIn),
        None => Ok(value.to_owned()),
    }
}

/// The client a sign-in runs under: the one the app names, or one the hub
/// registers with the service, to be sent back to `redirect`.
async fn client(
    http: &reqwest::Client,
    vault: &Vault,
    app: &App,
    endpoints: &Endpoints,
    redirect: Option<&str>,
) -> Result<Client> {
    let oauth = app
        .oauth
        .as_ref()
        .context("this app is not signed in to in a browser")?;
    if let Some(id) = &oauth.client_id {
        let secret = oauth
            .client_secret
            .as_deref()
            .map(|secret| setting(vault, secret))
            .transpose()?;
        // A service that does not say takes the secret in the form.
        let basic = secret.is_some()
            && endpoints
                .auth_methods
                .as_ref()
                .is_some_and(|methods| !methods.iter().any(|m| m == "client_secret_post"));
        return Ok(Client {
            id: setting(vault, id)?,
            secret,
            basic,
        });
    }
    let issuer = endpoints.issuer.clone().unwrap_or_default();
    let name = client_name(&app.name);
    let known = vault
        .get(&name)
        .ok()
        .and_then(|saved| serde_json::from_str::<Registered>(&saved).ok())
        .filter(|saved| {
            saved.issuer == issuer && redirect.is_none_or(|redirect| saved.redirect == redirect)
        });
    if let Some(known) = known {
        return Ok(known.client);
    }
    let register = endpoints.register.as_deref().context(
        "the service does not let Miniphant register itself; the app has to name a client the user registered",
    )?;
    let mut request = json!({
        "client_name": "Miniphant",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if let Some(redirect) = redirect {
        request["redirect_uris"] = json!([redirect]);
    }
    let response = http
        .post(register)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .timeout(REQUEST_TIMEOUT)
        .body(request.to_string())
        .send()
        .await
        .map_err(|e| anyhow::Error::new(Fault::Unreachable).context(e.without_url().to_string()))?;
    let answer = read_json(response).await.unwrap_or_default();
    let client = Client {
        id: answer["client_id"]
            .as_str()
            .context("the service did not register Miniphant")?
            .to_owned(),
        secret: answer["client_secret"].as_str().map(str::to_owned),
        basic: false,
    };
    let saved = Registered {
        issuer,
        redirect: redirect.unwrap_or_default().to_owned(),
        client: client.clone(),
    };
    vault.set(&name, &serde_json::to_string(&saved)?)?;
    Ok(client)
}

/// Why the service gave no sign-in.
enum Denied {
    /// It said so, with a word of the OAuth vocabulary such as
    /// `access_denied` or `authorization_pending`.
    Said(String),
    Other(anyhow::Error),
}

/// A sign-in as the service hands it out.
struct Granted {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
}

/// Asks the service for a sign-in with `fields`. Nothing the service
/// answers is passed on but the one word of an error.
async fn grant(
    http: &reqwest::Client,
    token_url: &str,
    client: &Client,
    fields: &[(&str, &str)],
) -> Result<Granted, Denied> {
    let mut fields = fields.to_vec();
    fields.push(("client_id", &client.id));
    let mut request = http
        .post(token_url)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(ACCEPT, "application/json")
        .timeout(REQUEST_TIMEOUT);
    match (&client.secret, client.basic) {
        (Some(secret), true) => {
            let pair = STANDARD.encode(format!("{}:{secret}", client.id));
            let mut value = reqwest::header::HeaderValue::from_str(&format!("Basic {pair}"))
                .map_err(|_| {
                    Denied::Other(anyhow::anyhow!("the client's secret cannot be sent"))
                })?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        (Some(secret), false) => fields.push(("client_secret", secret)),
        (None, _) => {}
    }
    let response = request.body(form(&fields)).send().await.map_err(|e| {
        Denied::Other(anyhow::Error::new(Fault::Unreachable).context(e.without_url().to_string()))
    })?;
    let Some(answer) = read_json(response).await else {
        return Err(Denied::Other(anyhow::anyhow!(
            "the service's answer was not understood"
        )));
    };
    if let Some(error) = answer["error"].as_str() {
        // The word only, and only if it is one.
        let word: String = error
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .take(40)
            .collect();
        return Err(Denied::Said(word));
    }
    let Some(access_token) = answer["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
    else {
        return Err(Denied::Other(anyhow::anyhow!(
            "the service's answer was not understood"
        )));
    };
    Ok(Granted {
        access_token: access_token.to_owned(),
        refresh_token: answer["refresh_token"].as_str().map(str::to_owned),
        // Some services write the number as text.
        expires_in: answer["expires_in"].as_i64().or_else(|| {
            answer["expires_in"]
                .as_str()
                .and_then(|text| text.parse().ok())
        }),
    })
}

fn keep(
    vault: &Vault,
    app: &str,
    granted: Granted,
    endpoints: &Endpoints,
    client: &Client,
) -> Result<()> {
    let held = Held {
        access_token: granted.access_token,
        refresh_token: granted.refresh_token,
        expires_at: granted.expires_in.map(|seconds| now() + seconds),
        token_url: endpoints.token.clone(),
        resource: endpoints.resource.clone(),
        client: client.clone(),
    };
    vault.set(&token_name(app), &serde_json::to_string(&held)?)
}

fn held(vault: &Vault, app: &str) -> Result<Held> {
    let name = token_name(app);
    if !vault.has(&name) {
        return Err(Fault::SignIn.into());
    }
    serde_json::from_str(&vault.get(&name)?)
        .ok()
        .context(Fault::SignIn)
}

/// Whether the hub holds a sign-in for the app.
pub fn signed_in(vault: &Vault, app: &str) -> bool {
    vault.has(&token_name(app))
}

/// When the access token the hub holds for the app runs out, if it does.
pub(crate) fn expires_at(vault: &Vault, app: &str) -> Option<i64> {
    Some(held(vault, app).ok()?.expires_at? - RENEW_BEFORE)
}

/// Drops the app's sign-in and the client the hub registered for it.
pub(crate) fn forget(vault: &Vault, app: &str) -> Result<()> {
    for name in [token_name(app), client_name(app)] {
        if vault.has(&name) {
            vault.remove(&name)?;
        }
    }
    Ok(())
}

/// The access token for the app, renewed first if it is about to run out.
pub(crate) async fn bearer(http: &reqwest::Client, vault: &Vault, app: &App) -> Result<String> {
    let mut held = held(vault, &app.name)?;
    if held.expires_at.is_none_or(|at| at - RENEW_BEFORE > now()) {
        return Ok(held.access_token);
    }
    // It ran out and nothing renews it: the user signs in again.
    let Some(refresh) = held.refresh_token.clone() else {
        return Err(Fault::SignIn.into());
    };
    let mut fields = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
    ];
    if let Some(resource) = &held.resource {
        fields.push(("resource", resource));
    }
    match grant(http, &held.token_url, &held.client, &fields).await {
        Ok(granted) => {
            held.access_token = granted.access_token;
            held.expires_at = granted.expires_in.map(|seconds| now() + seconds);
            // A service that hands out no new one means the old one stays.
            if granted.refresh_token.is_some() {
                held.refresh_token = granted.refresh_token;
            }
            vault.set(&token_name(&app.name), &serde_json::to_string(&held)?)?;
            Ok(held.access_token)
        }
        // The service took the sign-in back.
        Err(Denied::Said(_)) => {
            vault.remove(&token_name(&app.name))?;
            Err(Fault::SignIn.into())
        }
        Err(Denied::Other(e)) => Err(e),
    }
}

/// What it takes to turn the service's answer into a sign-in.
struct Awaited {
    app: String,
    state: String,
    verifier: String,
    redirect: String,
    endpoints: Endpoints,
    client: Client,
}

/// A sign-in the user is in the middle of.
pub struct Pending {
    /// How it ended, once it has: nothing, or why not in a sentence for
    /// the user.
    outcome: watch::Sender<Option<Result<(), String>>>,
    /// Taken by the first answer that belongs to this sign-in, so no
    /// answer counts twice.
    awaited: Mutex<Option<Awaited>>,
    /// Listens for the browser, or asks whether the code was typed.
    task: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(task) = self.task.lock().expect("sign-in lock").take() {
            task.abort();
        }
    }
}

/// The sign-ins under way or just ended, by app.
pub type SignIns = Mutex<HashMap<String, Arc<Pending>>>;

/// What the device is told to do.
pub struct Started {
    pub url: String,
    pub code: Option<String>,
    pub redirect: Option<String>,
    pub expires: u32,
}

const SIGNED_IN: &str = "Signed in. You can close this window and go back to Miniphant.";
const NOT_SIGNED_IN: &str = "This did not sign you in. Start again from Miniphant.";

impl Pending {
    fn end(&self, outcome: Result<(), String>) {
        self.outcome.send_if_modified(|current| {
            let first = current.is_none();
            if first {
                *current = Some(outcome);
            }
            first
        });
    }

    fn ended(&self) -> bool {
        self.outcome.borrow().is_some()
    }

    /// Takes the answer the service gave the browser: the query of the
    /// address it was sent back to. An answer that is not for this sign-in
    /// changes nothing; the one that is ends it, well or badly.
    async fn redirected(
        &self,
        http: &reqwest::Client,
        vault: &Vault,
        fields: &HashMap<String, String>,
    ) -> Result<()> {
        let awaited = {
            let mut slot = self.awaited.lock().expect("sign-in lock");
            let state = fields.get("state").map(String::as_str).unwrap_or_default();
            match slot.as_ref() {
                Some(awaited) if same_secret(state, &awaited.state) => {}
                Some(_) => bail!("that is not the answer to the sign-in that was started"),
                None => bail!("this sign-in is over; start a new one"),
            }
            slot.take().expect("checked above")
        };
        let done = self.exchange(http, vault, &awaited, fields).await;
        self.end(done.as_ref().map(|_| ()).map_err(|e| e.to_string()));
        done
    }

    async fn exchange(
        &self,
        http: &reqwest::Client,
        vault: &Vault,
        awaited: &Awaited,
        fields: &HashMap<String, String>,
    ) -> Result<()> {
        // An answer from somebody else than was asked is not looked at
        // further (RFC 9207), whatever it says.
        let named = fields.get("iss");
        let expected = awaited.endpoints.issuer.as_ref();
        if named.is_some_and(|named| Some(named) != expected)
            || named.is_none() && awaited.endpoints.names_itself
        {
            bail!("The answer did not come from the service the sign-in was started with.");
        }
        if let Some(error) = fields.get("error") {
            let word: String = error
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(40)
                .collect();
            bail!("The service did not sign you in ({word}).");
        }
        let code = fields
            .get("code")
            .context("The service's answer carried no sign-in.")?;
        let mut asked = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", awaited.redirect.as_str()),
            ("code_verifier", awaited.verifier.as_str()),
        ];
        if let Some(resource) = &awaited.endpoints.resource {
            asked.push(("resource", resource));
        }
        let granted = grant(http, &awaited.endpoints.token, &awaited.client, &asked)
            .await
            .map_err(denied)?;
        keep(
            vault,
            &awaited.app,
            granted,
            &awaited.endpoints,
            &awaited.client,
        )
        .ok()
        .context("The sign-in could not be stored in the vault.")
    }
}

/// Why a sign-in failed, in a sentence for the user.
fn denied(denied: Denied) -> anyhow::Error {
    match denied {
        Denied::Said(word) => anyhow::anyhow!("The service did not sign you in ({word})."),
        Denied::Other(e) if Fault::of(&e) == Some(&Fault::Unreachable) => {
            anyhow::anyhow!("The service could not be reached to finish the sign-in.")
        }
        Denied::Other(_) => {
            anyhow::anyhow!("The service's answer to the sign-in was not understood.")
        }
    }
}

/// Answers the browser on the hub's own address until the sign-in ends.
async fn listen(listener: TcpListener, pending: Arc<Pending>, http: reqwest::Client, vault: Vault) {
    let deadline = Instant::now() + SIGN_IN_TIMEOUT;
    loop {
        let accepted = tokio::select! {
            () = sleep_until(deadline) => {
                pending.end(Err("The sign-in was not finished in time.".to_owned()));
                return;
            }
            accepted = listener.accept() => accepted,
        };
        let Ok((mut stream, _)) = accepted else {
            continue;
        };
        // One small request: `GET /callback?… HTTP/1.1`.
        let read = async {
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n")
                && request.len() < MAX_REDIRECT_BYTES
            {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            String::from_utf8_lossy(&request).into_owned()
        };
        let request = timeout(Duration::from_secs(5), read)
            .await
            .unwrap_or_default();
        let mut words = request.split_whitespace();
        let target = match (words.next(), words.next()) {
            (Some("GET"), Some(target)) => query(target).ok(),
            _ => None,
        };
        // The page says nothing of what was sent: only how it went.
        let (status, page) = match target {
            Some((path, fields)) if path == "/callback" => {
                match pending.redirected(&http, &vault, &fields).await {
                    Ok(()) => ("200 OK", SIGNED_IN),
                    Err(_) => ("400 Bad Request", NOT_SIGNED_IN),
                }
            }
            _ => ("404 Not Found", ""),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if pending.ended() {
            return;
        }
    }
}

/// Asks the service whether the user has typed the code, until it says so
/// or gives up.
#[allow(clippy::too_many_arguments)]
async fn poll(
    pending: Arc<Pending>,
    http: reqwest::Client,
    vault: Vault,
    app: String,
    endpoints: Endpoints,
    client: Client,
    device_code: String,
    mut interval: u64,
    lasts: Duration,
) {
    let deadline = Instant::now() + lasts;
    let fields = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("device_code", device_code.as_str()),
    ];
    let outcome = loop {
        sleep(Duration::from_secs(interval)).await;
        if Instant::now() >= deadline {
            break Err("The sign-in was not finished in time.".to_owned());
        }
        match grant(&http, &endpoints.token, &client, &fields).await {
            Ok(granted) => {
                break keep(&vault, &app, granted, &endpoints, &client)
                    .map_err(|_| "The sign-in could not be stored in the vault.".to_owned());
            }
            Err(Denied::Said(word)) if word == "authorization_pending" => {}
            Err(Denied::Said(word)) if word == "slow_down" => interval += 5,
            Err(Denied::Said(word)) if word == "expired_token" => {
                break Err("The sign-in was not finished in time.".to_owned());
            }
            Err(other) => break Err(denied(other).to_string()),
        }
    };
    pending.end(outcome);
}

/// Starts a sign-in for the app and says what the device has to open.
pub(crate) async fn start(
    http: &reqwest::Client,
    vault: &Vault,
    app: &App,
    signins: &SignIns,
) -> Result<Started> {
    let oauth = app
        .oauth
        .as_ref()
        .context("this app is not signed in to in a browser")?;
    let endpoints = discover(http, app).await?;
    let (outcome, _) = watch::channel(None);
    let pending = Arc::new(Pending {
        outcome,
        awaited: Mutex::new(None),
        task: Mutex::new(None),
    });
    let scope = endpoints.scopes.join(" ");
    let started = if oauth.device {
        let device = endpoints
            .device
            .clone()
            .context("the service has no sign-in by code")?;
        let client = client(http, vault, app, &endpoints, None).await?;
        let mut fields = vec![("client_id", client.id.as_str())];
        if !scope.is_empty() {
            fields.push(("scope", &scope));
        }
        let response = http
            .post(&device)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "application/json")
            .timeout(REQUEST_TIMEOUT)
            .body(form(&fields))
            .send()
            .await
            .map_err(|e| {
                anyhow::Error::new(Fault::Unreachable).context(e.without_url().to_string())
            })?;
        let answer = read_json(response).await.unwrap_or_default();
        let text = |field: &str| answer[field].as_str().map(str::to_owned);
        let device_code =
            text("device_code").context("the service gave no code to sign in with")?;
        let code = text("user_code").context("the service gave no code to sign in with")?;
        // Google calls the page `verification_url`.
        let url = text("verification_uri_complete")
            .or_else(|| text("verification_uri"))
            .or_else(|| text("verification_url"))
            .filter(|url| encrypted_or_local(url))
            .context("the service gave no page to type the code on")?;
        let lasts =
            Duration::from_secs(answer["expires_in"].as_u64().unwrap_or(600)).min(SIGN_IN_TIMEOUT);
        let interval = answer["interval"]
            .as_u64()
            .unwrap_or(DEVICE_INTERVAL)
            .max(1);
        let task = tokio::spawn(poll(
            pending.clone(),
            http.clone(),
            vault.clone(),
            app.name.clone(),
            endpoints,
            client,
            device_code,
            interval,
            lasts,
        ));
        *pending.task.lock().expect("sign-in lock") = Some(task);
        Started {
            url,
            code: Some(code),
            redirect: None,
            expires: lasts.as_secs() as u32,
        }
    } else {
        // A client the hub registered before is tied to the address it
        // named then; that port is taken again where it is free.
        let before = vault
            .get(&client_name(&app.name))
            .ok()
            .and_then(|saved| serde_json::from_str::<Registered>(&saved).ok())
            .and_then(|saved| Url::parse(&saved.redirect).ok()?.port());
        let listener = match before {
            Some(port) => TcpListener::bind(("127.0.0.1", port)).await.ok(),
            None => None,
        };
        let listener = match listener {
            Some(listener) => listener,
            None => TcpListener::bind("127.0.0.1:0")
                .await
                .context("cannot listen for the browser")?,
        };
        let redirect = format!(
            "http://127.0.0.1:{}/callback",
            listener.local_addr()?.port()
        );
        let client = client(http, vault, app, &endpoints, Some(&redirect)).await?;
        let state = random(32)?;
        let verifier = random(32)?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = Url::parse(&endpoints.authorize)
            .ok()
            .context("the service's sign-in page is not an address")?;
        {
            let mut asked = url.query_pairs_mut();
            asked
                .append_pair("response_type", "code")
                .append_pair("client_id", &client.id)
                .append_pair("redirect_uri", &redirect)
                .append_pair("state", &state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256");
            if !scope.is_empty() {
                asked.append_pair("scope", &scope);
            }
            if let Some(resource) = &endpoints.resource {
                asked.append_pair("resource", resource);
            }
            asked.extend_pairs(&oauth.params);
        }
        *pending.awaited.lock().expect("sign-in lock") = Some(Awaited {
            app: app.name.clone(),
            state,
            verifier,
            redirect: redirect.clone(),
            endpoints,
            client,
        });
        let task = tokio::spawn(listen(
            listener,
            pending.clone(),
            http.clone(),
            vault.clone(),
        ));
        *pending.task.lock().expect("sign-in lock") = Some(task);
        Started {
            url: url.into(),
            code: None,
            redirect: Some(redirect),
            expires: SIGN_IN_TIMEOUT.as_secs() as u32,
        }
    };
    // One that was under way for the app ends here: its address closes.
    signins
        .lock()
        .expect("sign-ins lock")
        .insert(app.name.clone(), pending);
    Ok(started)
}

fn under_way(signins: &SignIns, app: &str) -> Option<Arc<Pending>> {
    signins.lock().expect("sign-ins lock").get(app).cloned()
}

/// Takes the address a browser elsewhere was sent back to.
pub(crate) async fn finish(
    http: &reqwest::Client,
    vault: &Vault,
    signins: &SignIns,
    app: &str,
    redirect: &str,
) -> Result<()> {
    let pending = under_way(signins, app).context("no sign-in is under way for this; start one")?;
    let (_, fields) = query(redirect)?;
    pending.redirected(http, vault, &fields).await
}

/// Waits for the sign-in under way for the app to end.
pub(crate) async fn wait(vault: &Vault, signins: &SignIns, app: &str) -> Result<()> {
    let Some(pending) = under_way(signins, app) else {
        if signed_in(vault, app) {
            return Ok(());
        }
        bail!("no sign-in is under way for this; start one");
    };
    let mut outcome = pending.outcome.subscribe();
    let ended = outcome
        .wait_for(Option::is_some)
        .await
        .ok()
        .context("the sign-in was given up")?;
    match ended.clone().expect("waited for an outcome") {
        Ok(()) => Ok(()),
        Err(why) => bail!(why),
    }
}

/// Gives up the sign-in under way for the app, if there is one.
pub(crate) fn cancel(signins: &SignIns, app: &str) {
    signins.lock().expect("sign-ins lock").remove(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_is_looked_for_where_the_rfcs_put_it() {
        assert_eq!(
            well_known("https://mcp.example.com/mcp", &["oauth-protected-resource"]),
            [
                "https://mcp.example.com/.well-known/oauth-protected-resource/mcp",
                "https://mcp.example.com/.well-known/oauth-protected-resource",
            ]
        );
        assert_eq!(
            well_known(
                "https://example.com",
                &["oauth-authorization-server", "openid-configuration"]
            ),
            [
                "https://example.com/.well-known/oauth-authorization-server",
                "https://example.com/.well-known/openid-configuration",
            ]
        );
        assert_eq!(
            well_known(
                "https://example.com/login/oauth",
                &["oauth-authorization-server", "openid-configuration"]
            ),
            [
                "https://example.com/.well-known/oauth-authorization-server/login/oauth",
                "https://example.com/.well-known/oauth-authorization-server",
                "https://example.com/.well-known/openid-configuration/login/oauth",
                "https://example.com/login/oauth/.well-known/openid-configuration",
            ]
        );
    }

    #[test]
    fn a_challenge_says_where_to_look_and_what_to_ask_for() {
        let header = r#"Bearer realm="OAuth", resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource/mcp", scope="read write""#;
        assert_eq!(
            challenge_field(header, "resource_metadata").as_deref(),
            Some("https://mcp.example.com/.well-known/oauth-protected-resource/mcp")
        );
        assert_eq!(
            challenge_field(header, "scope").as_deref(),
            Some("read write")
        );
        assert_eq!(challenge_field("Bearer", "scope"), None);
    }

    #[test]
    fn forms_and_answers_are_encoded_and_read_back() {
        assert_eq!(form(&[("a", "b c"), ("d", "e&f=g")]), "a=b+c&d=e%26f%3Dg");
        let (path, fields) = query("/callback?code=a%2Fb&state=s+1").unwrap();
        assert_eq!(path, "/callback");
        assert_eq!(
            (fields["code"].as_str(), fields["state"].as_str()),
            ("a/b", "s 1")
        );
        let (_, fields) = query(" http://127.0.0.1:9/callback?error=access_denied\n").unwrap();
        assert_eq!(fields["error"], "access_denied");
        assert!(query("not an address").is_err());
    }

    #[test]
    fn states_are_compared_whole() {
        assert!(same_secret("abc", "abc"));
        assert!(!same_secret("abc", "abd"));
        assert!(!same_secret("abc", "abcd"));
        assert!(!same_secret("", "abc"));
        assert!(same_address(
            "https://accounts.google.com/",
            "https://accounts.google.com"
        ));
        assert!(!same_address(
            "https://accounts.google.com",
            "https://accounts.google.com.evil.example"
        ));
    }
}
