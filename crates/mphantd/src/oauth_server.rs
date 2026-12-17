//! The hub as OAuth 2.1 authorization server and resource server for remote
//! MCP clients (#72 phase 3, docs/remote-mcp.md).
//!
//! The hub publishes Protected Resource Metadata (RFC 9728) and
//! Authorization Server Metadata (RFC 8414) for its public `/mcp` URL on the
//! owner's relay; that URL is both the resource and the issuer. Clients are
//! registered by the owner on the hub machine, public by default, and run
//! the authorization code flow with PKCE (S256 only). The user consents on a
//! paired device, matching a short code the authorization page shows.
//! Access tokens live an hour, refresh tokens rotate on every use, and the
//! hub keeps only their SHA-256.
//!
//! The documents, request checks, PKCE, the authorization code lifecycle
//! and the token rules are pure functions over `now` (seconds since the
//! Unix epoch). [`Site`] serves them on the loopback MCP listener, with
//! the clients and grants kept in `mcp-oauth.json`; through the relay they
//! are not carried yet (docs/remote-mcp.md has the contract).

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use mphant_protocol::hex;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

use crate::mcp::{self, ENDPOINT, Reply, Request};
use crate::{Hub, Verdict, store, unix_now};

/// How long an access token is good for.
pub(crate) const ACCESS_TOKEN_TTL: u64 = 60 * 60;
/// How long a refresh token is good for when it is not used.
pub(crate) const REFRESH_TOKEN_IDLE: u64 = 30 * 24 * 60 * 60;
/// How long a grant lasts at most, however often it is refreshed; then the
/// user is asked again.
pub(crate) const GRANT_LIFETIME: u64 = 90 * 24 * 60 * 60;
/// How long an authorization code is good for, and how long a redeemed one
/// is remembered so that its reuse revokes what it gave.
pub(crate) const CODE_TTL: u64 = 60;
/// How long the user has to answer on a device.
pub(crate) const PENDING_TTL: u64 = 10 * 60;
/// Authorizations waiting for the user at once, per hub.
pub(crate) const MAX_PENDING: usize = 4;
/// The longest any request parameter may be.
const MAX_PARAM_BYTES: usize = 2048;

pub(crate) const SCOPE_MCP: &str = "mcp";
pub(crate) const SCOPE_OFFLINE: &str = "offline_access";
const SCOPES: [&str; 2] = [SCOPE_MCP, SCOPE_OFFLINE];

const ACCESS_PREFIX: &str = "mphat_";
const REFRESH_PREFIX: &str = "mphrt_";
const CLIENT_ID_PREFIX: &str = "mphc_";
const CLIENT_SECRET_PREFIX: &str = "mphcs_";

/// Letters a user code is made of: no vowels, so no words, and none that
/// look alike (RFC 8628 §6.1).
const USER_CODE_LETTERS: &[u8; 20] = b"BCDFGHJKLMNPQRSTVWXZ";

// ---------------------------------------------------------------- secrets

/// SHA-256 of a secret, in lowercase hex: how every token, code and client
/// secret is kept. They are 256 random bits, so no salt or slow hash is
/// needed.
pub(crate) fn digest(secret: &str) -> String {
    hex::encode(&Sha256::digest(secret.as_bytes()))
}

/// Compares two digests in time that does not depend on where they differ.
/// Lengths are public (always 64 hex digits for a digest).
pub(crate) fn same_digest(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let differ = a.iter().zip(b).fold(0u8, |differ, (x, y)| differ | (x ^ y));
    std::hint::black_box(differ) == 0
}

/// Whether `secret`'s digest is `kept`.
fn matches(secret: &str, kept: &str) -> bool {
    same_digest(&digest(secret), kept)
}

fn random_hex(bytes: usize) -> Result<String> {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer)
        .ok()
        .context("no system randomness")?;
    Ok(hex::encode(&buffer))
}

/// A secret of 256 random bits with `prefix`, so it can be told apart in
/// logs and by secret scanners.
fn secret(prefix: &str) -> Result<String> {
    Ok(format!("{prefix}{}", random_hex(32)?))
}

/// `XXXX-XXXX` of [`USER_CODE_LETTERS`], for the user to match the page in
/// front of them with the request on their device. It is not a secret.
pub(crate) fn user_code() -> Result<String> {
    let mut code = String::with_capacity(9);
    let mut buffer = [0u8; 16];
    while code.len() < 9 {
        getrandom::fill(&mut buffer)
            .ok()
            .context("no system randomness")?;
        // 240 is the largest multiple of 20 a byte holds: no letter is likelier.
        for &byte in buffer.iter().filter(|&&b| b < 240) {
            if code.len() == 4 {
                code.push('-');
            }
            if code.len() == 9 {
                break;
            }
            code.push(USER_CODE_LETTERS[usize::from(byte % 20)] as char);
        }
    }
    Ok(code)
}

// ------------------------------------------------------------------- PKCE

/// A `code_verifier` as RFC 7636 §4.1 has it: 43 to 128 unreserved
/// characters.
pub(crate) fn valid_verifier(verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// A `code_challenge` of method S256: the unpadded base64url of 32 bytes,
/// in its one canonical spelling.
pub(crate) fn valid_challenge(challenge: &str) -> bool {
    challenge.len() == 43
        && URL_SAFE_NO_PAD
            .decode(challenge)
            .is_ok_and(|bytes| bytes.len() == 32)
}

/// The S256 challenge of `verifier`.
pub(crate) fn s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Whether `verifier` is well formed and answers `challenge`.
pub(crate) fn verify_pkce(verifier: &str, challenge: &str) -> bool {
    valid_verifier(verifier) && same_digest(&s256(verifier), challenge)
}

// ------------------------------------------------------------------ errors

/// The error codes of RFC 6749 §4.1.2.1 and §5.2, RFC 6750 §3.1 and
/// RFC 8707 §2 that the hub answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErrorCode {
    InvalidRequest,
    InvalidClient,
    InvalidGrant,
    UnsupportedGrantType,
    UnsupportedResponseType,
    InvalidScope,
    InvalidTarget,
    AccessDenied,
    TemporarilyUnavailable,
    InvalidToken,
}

impl ErrorCode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::InvalidClient => "invalid_client",
            Self::InvalidGrant => "invalid_grant",
            Self::UnsupportedGrantType => "unsupported_grant_type",
            Self::UnsupportedResponseType => "unsupported_response_type",
            Self::InvalidScope => "invalid_scope",
            Self::InvalidTarget => "invalid_target",
            Self::AccessDenied => "access_denied",
            Self::TemporarilyUnavailable => "temporarily_unavailable",
            Self::InvalidToken => "invalid_token",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OAuthError {
    pub code: ErrorCode,
    pub description: &'static str,
}

fn refuse<T>(code: ErrorCode, description: &'static str) -> Result<T, OAuthError> {
    Err(OAuthError { code, description })
}

impl OAuthError {
    /// The token or revocation endpoint's status: `401` for a client that
    /// failed to authenticate, `400` otherwise (RFC 6749 §5.2).
    pub(crate) fn status(&self) -> u16 {
        match self.code {
            ErrorCode::InvalidClient => 401,
            _ => 400,
        }
    }

    /// The JSON body the token and revocation endpoints answer with.
    pub(crate) fn body(&self) -> Value {
        json!({"error": self.code.as_str(), "error_description": self.description})
    }
}

// --------------------------------------------------------------- endpoints

/// Where everything is, derived from the public `/mcp` URL on the relay
/// (`https://<relay>/mcp/<hub id>`), which is both resource and issuer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Endpoints {
    pub resource: String,
    /// RFC 9728 §3.1: the well-known name inserted before the path.
    pub resource_metadata: String,
    /// RFC 8414 §3.1: likewise.
    pub authorization_server_metadata: String,
    pub authorize: String,
    /// Where the authorization page waits for the user's answer.
    pub authorize_wait: String,
    pub token: String,
    pub revoke: String,
}

impl Endpoints {
    pub(crate) fn new(public: &str) -> Result<Self> {
        let url = Url::parse(public).with_context(|| format!("{public} is not a URL"))?;
        // Plain HTTP only where it never leaves the machine: the loopback
        // listener.
        let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
        let fine = match url.scheme() {
            "https" => url.host_str().is_some(),
            "http" => loopback,
            _ => false,
        };
        if !fine {
            bail!("{public} is neither https nor http to a loopback address");
        }
        if url.query().is_some() || url.fragment().is_some() || !url.username().is_empty() {
            bail!("{public} has a query, fragment or user");
        }
        let origin = url.origin().ascii_serialization();
        let path = url.path().trim_end_matches('/');
        let resource = format!("{origin}{path}");
        Ok(Self {
            resource_metadata: format!("{origin}/.well-known/oauth-protected-resource{path}"),
            authorization_server_metadata: format!(
                "{origin}/.well-known/oauth-authorization-server{path}"
            ),
            authorize: format!("{resource}/authorize"),
            authorize_wait: format!("{resource}/authorize/wait"),
            token: format!("{resource}/token"),
            revoke: format!("{resource}/revoke"),
            resource,
        })
    }

    pub(crate) fn issuer(&self) -> &str {
        &self.resource
    }

    /// `WWW-Authenticate` for a `/mcp` request without a good token
    /// (RFC 9728 §5.1, RFC 6750 §3).
    pub(crate) fn challenge(&self, error: Option<ErrorCode>) -> String {
        let mut header = format!(
            "Bearer resource_metadata=\"{}\", scope=\"{SCOPE_MCP}\"",
            self.resource_metadata
        );
        if let Some(error) = error {
            header.push_str(&format!(", error=\"{}\"", error.as_str()));
        }
        header
    }
}

// --------------------------------------------------------------- metadata

/// RFC 9728 §2, the fields the hub uses. Others are ignored when read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProtectedResourceMetadata {
    pub resource: String,
    pub authorization_servers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes_supported: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bearer_methods_supported: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_name: Option<String>,
}

impl ProtectedResourceMetadata {
    pub(crate) fn for_hub(endpoints: &Endpoints) -> Self {
        Self {
            resource: endpoints.resource.clone(),
            authorization_servers: vec![endpoints.issuer().to_owned()],
            scopes_supported: SCOPES.map(str::to_owned).to_vec(),
            bearer_methods_supported: vec!["header".to_owned()],
            resource_name: Some("Miniphant".to_owned()),
        }
    }

    /// Reads a document, refusing one for another resource than the one
    /// it was fetched for (RFC 9728 §3.3).
    #[cfg(test)]
    pub(crate) fn parse(bytes: &[u8], resource: &str) -> Result<Self> {
        let metadata: Self =
            serde_json::from_slice(bytes).context("not protected resource metadata")?;
        if metadata.resource != resource {
            bail!("the metadata is for {}, not {resource}", metadata.resource);
        }
        if metadata.authorization_servers.is_empty() {
            bail!("the metadata names no authorization server");
        }
        Ok(metadata)
    }
}

/// RFC 8414 §2, the fields the hub uses. It has no `registration_endpoint`:
/// clients are registered by the owner, not by anyone who asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AuthorizationServerMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revocation_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration_endpoint: Option<String>,
    pub response_types_supported: Vec<String>,
    #[serde(default)]
    pub grant_types_supported: Vec<String>,
    #[serde(default)]
    pub code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    pub token_endpoint_auth_methods_supported: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revocation_endpoint_auth_methods_supported: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes_supported: Vec<String>,
    /// RFC 9207: the authorization response names the issuer.
    #[serde(default)]
    pub authorization_response_iss_parameter_supported: bool,
}

/// How a client authenticates at the token and revocation endpoints: not
/// at all (a public client, held to PKCE), or with the secret it was given.
const CLIENT_AUTH_METHODS: [&str; 3] = ["none", "client_secret_basic", "client_secret_post"];

impl AuthorizationServerMetadata {
    pub(crate) fn for_hub(endpoints: &Endpoints) -> Self {
        let strings = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        Self {
            issuer: endpoints.issuer().to_owned(),
            authorization_endpoint: endpoints.authorize.clone(),
            token_endpoint: endpoints.token.clone(),
            revocation_endpoint: Some(endpoints.revoke.clone()),
            registration_endpoint: None,
            response_types_supported: strings(&["code"]),
            grant_types_supported: strings(&["authorization_code", "refresh_token"]),
            code_challenge_methods_supported: strings(&["S256"]),
            token_endpoint_auth_methods_supported: strings(&CLIENT_AUTH_METHODS),
            revocation_endpoint_auth_methods_supported: strings(&CLIENT_AUTH_METHODS),
            scopes_supported: strings(&SCOPES),
            authorization_response_iss_parameter_supported: true,
        }
    }

    /// Reads a document, refusing one whose issuer is not `issuer`
    /// (RFC 8414 §3.3) or that lacks the code flow with S256, without
    /// which the MCP authorization spec has clients refuse to proceed.
    #[cfg(test)]
    pub(crate) fn parse(bytes: &[u8], issuer: &str) -> Result<Self> {
        let metadata: Self =
            serde_json::from_slice(bytes).context("not authorization server metadata")?;
        if metadata.issuer != issuer {
            bail!(
                "the metadata is for issuer {}, not {issuer}",
                metadata.issuer
            );
        }
        if !metadata
            .response_types_supported
            .iter()
            .any(|t| t == "code")
        {
            bail!("the server has no authorization code flow");
        }
        if !metadata
            .code_challenge_methods_supported
            .iter()
            .any(|m| m == "S256")
        {
            bail!("the server does not offer PKCE with S256");
        }
        Ok(metadata)
    }
}

// ----------------------------------------------------------------- clients

/// A client the owner registered with `mphd` on the hub machine: one remote
/// agent acting as one bot with an allow-list of tools, as a phase 1 client
/// is, reached by OAuth instead of a fixed token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthClient {
    pub name: String,
    pub client_id: String,
    pub bot: String,
    /// The incarnation of the bot it was registered for, as a token
    /// client's (`mcp::Client`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_incarnation: Option<String>,
    pub tools: Vec<String>,
    /// Matched exactly, as the vendor's settings show them.
    pub redirect_uris: Vec<String>,
    /// Absent for a public client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_sha256: Option<String>,
    pub created: u64,
}

impl OAuthClient {
    /// A new client, and its secret when one is asked for, shown once.
    pub(crate) fn register(
        name: &str,
        bot: &str,
        bot_incarnation: &str,
        tools: &[String],
        redirect_uris: &[String],
        with_secret: bool,
        now: u64,
    ) -> Result<(Self, Option<String>)> {
        if redirect_uris.is_empty() {
            bail!("a client needs a redirect URI");
        }
        for uri in redirect_uris {
            check_redirect_uri(uri)?;
        }
        let secret = with_secret
            .then(|| secret(CLIENT_SECRET_PREFIX))
            .transpose()?;
        let client = Self {
            name: name.to_owned(),
            client_id: format!("{CLIENT_ID_PREFIX}{}", random_hex(16)?),
            bot: bot.to_owned(),
            bot_incarnation: Some(bot_incarnation.to_owned()),
            tools: tools.to_vec(),
            redirect_uris: redirect_uris.to_vec(),
            secret_sha256: secret.as_deref().map(digest),
            created: now,
        };
        Ok((client, secret))
    }

    /// Whether its bot is still the one it was registered for; the hub's
    /// log says when not. A client whose bot was replaced can neither sign
    /// in, nor redeem or refresh, nor call with a token it holds.
    pub(crate) fn bound(&self, home: &Path) -> bool {
        let incarnation = self.bot_incarnation.as_deref();
        mcp::bound(
            home,
            "oauth",
            &self.name,
            &self.bot,
            incarnation,
            self.created,
        )
    }

    /// Checks the secret a client presented, if it was given one; a public
    /// client must present none.
    pub(crate) fn authenticate(&self, secret: Option<&str>) -> Result<(), OAuthError> {
        match (&self.secret_sha256, secret) {
            (None, None) => Ok(()),
            (Some(kept), Some(secret)) if matches(secret, kept) => Ok(()),
            _ => refuse(ErrorCode::InvalidClient, "client authentication failed"),
        }
    }

    /// What the user's devices are asked: title, detail and destination
    /// of the approval request, which names the code the page shows.
    pub(crate) fn consent(&self, user_code: &str, redirect_uri: &str) -> (String, String, String) {
        let destination = Url::parse(redirect_uri)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_else(|_| redirect_uri.to_owned());
        (
            format!("mcp: let {} use {}'s tools", self.name, self.bot),
            format!(
                "Code {user_code}: approve only if the sign-in page in front of you shows it.\n\
                 Tools: {}.\nIt keeps them until you revoke {} (90 days at most).",
                self.tools.join(", "),
                self.name,
            ),
            destination,
        )
    }
}

/// A redirect URI a client may be registered with: https, or http to a
/// loopback address (RFC 8252 §7.3), without a fragment or user.
pub(crate) fn check_redirect_uri(uri: &str) -> Result<()> {
    let url = Url::parse(uri).with_context(|| format!("{uri} is not a URL"))?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" if url.host_str().is_some() => {}
        "http" if loopback => {}
        _ => bail!("{uri} is neither https nor http to a loopback address"),
    }
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        bail!("{uri} has a fragment or user");
    }
    Ok(())
}

/// The client id and secret a token or revocation request presents, by
/// `Authorization: Basic` or in the form, never both (RFC 6749 §2.3).
pub(crate) fn client_credentials(
    authorization: Option<&str>,
    form: &HashMap<String, String>,
) -> Result<(String, Option<String>), OAuthError> {
    let posted_id = form.get("client_id");
    let posted_secret = form.get("client_secret");
    let Some(basic) = authorization else {
        let Some(id) = posted_id else {
            return refuse(ErrorCode::InvalidClient, "no client_id");
        };
        return Ok((id.clone(), posted_secret.cloned()));
    };
    let decoded = basic
        .strip_prefix("Basic ")
        .and_then(|b| STANDARD.decode(b.trim()).ok())
        .and_then(|b| String::from_utf8(b).ok());
    let Some((id, secret)) = decoded.as_deref().and_then(|d| d.split_once(':')) else {
        return refuse(ErrorCode::InvalidClient, "malformed Basic credentials");
    };
    if posted_secret.is_some() || posted_id.is_some_and(|posted| posted != id) {
        return refuse(
            ErrorCode::InvalidRequest,
            "more than one client authentication",
        );
    }
    Ok((id.to_owned(), Some(secret.to_owned())))
}

// -------------------------------------------------------------- parameters

/// Request parameters, refusing one given twice (RFC 6749 §3.1) or longer
/// than [`MAX_PARAM_BYTES`]. A parameter without a value counts as absent.
pub(crate) fn params(
    pairs: impl IntoIterator<Item = (String, String)>,
) -> Result<HashMap<String, String>, OAuthError> {
    let mut params = HashMap::new();
    for (key, value) in pairs {
        if value.len() > MAX_PARAM_BYTES {
            return refuse(ErrorCode::InvalidRequest, "a parameter is too long");
        }
        if params.contains_key(&key) {
            return refuse(ErrorCode::InvalidRequest, "a parameter is repeated");
        }
        if !value.is_empty() {
            params.insert(key, value);
        }
    }
    Ok(params)
}

/// An `application/x-www-form-urlencoded` body or a query string, read as
/// [`params`].
pub(crate) fn form(encoded: &str) -> Result<HashMap<String, String>, OAuthError> {
    let mut url = Url::parse("http://form/").expect("a fixed address parses");
    url.set_query(Some(encoded));
    params(url.query_pairs().into_owned())
}

/// The scopes asked for, in [`SCOPES`] order, `mcp` when none are named;
/// `None` for one the hub does not have.
fn scope(asked: Option<&str>) -> Option<String> {
    let Some(asked) = asked else {
        return Some(SCOPE_MCP.to_owned());
    };
    let words: Vec<&str> = asked.split(' ').filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| !SCOPES.contains(w)) {
        return None;
    }
    let granted: Vec<&str> = SCOPES.into_iter().filter(|s| words.contains(s)).collect();
    Some(if granted.is_empty() {
        SCOPE_MCP.to_owned()
    } else {
        granted.join(" ")
    })
}

/// Whether every scope in `asked` is in `granted`.
fn within(asked: &str, granted: &str) -> bool {
    asked
        .split(' ')
        .filter(|w| !w.is_empty())
        .all(|w| granted.split(' ').any(|g| g == w))
}

/// `uri` with `pairs` added to its query.
fn redirect(uri: &str, pairs: &[(&str, &str)]) -> String {
    let mut url = Url::parse(uri).expect("registered redirect URIs parse");
    url.query_pairs_mut().extend_pairs(pairs);
    url.into()
}

// ----------------------------------------------------------- authorization

/// A checked `/authorize` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuthorizationRequest {
    pub client: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub state: Option<String>,
    pub challenge: String,
    pub scope: String,
    pub resource: String,
}

/// Why `/authorize` refused a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Shown on the page: the client or redirect URI is not known, so the
    /// browser must not be sent anywhere (RFC 6749 §4.1.2.1).
    Page(&'static str),
    /// The client's redirect URI with `error`, `state` and `iss`.
    Redirect(String),
}

impl AuthorizationRequest {
    /// Checks an authorization request against the registered clients.
    pub(crate) fn parse(
        params: &HashMap<String, String>,
        clients: &[OAuthClient],
        endpoints: &Endpoints,
    ) -> Result<Self, Refusal> {
        let get = |key: &str| params.get(key).map(String::as_str);
        let Some(client) =
            get("client_id").and_then(|id| clients.iter().find(|c| c.client_id == id))
        else {
            return Err(Refusal::Page("This client is not registered with the hub."));
        };
        let redirect_uri = match (get("redirect_uri"), client.redirect_uris.as_slice()) {
            (Some(uri), registered) if registered.iter().any(|r| r == uri) => uri,
            (None, [only]) => only,
            _ => {
                return Err(Refusal::Page(
                    "This redirect URI is not registered for the client.",
                ));
            }
        };
        let state = get("state");
        let refused = |code: ErrorCode, description: &str| {
            let mut pairs = vec![("error", code.as_str()), ("error_description", description)];
            pairs.extend(state.map(|s| ("state", s)));
            pairs.push(("iss", endpoints.issuer()));
            Refusal::Redirect(redirect(redirect_uri, &pairs))
        };
        if get("response_type") != Some("code") {
            return Err(refused(ErrorCode::UnsupportedResponseType, "only code"));
        }
        if get("code_challenge_method") != Some("S256") {
            return Err(refused(
                ErrorCode::InvalidRequest,
                "PKCE with S256 is required",
            ));
        }
        let Some(challenge) = get("code_challenge").filter(|c| valid_challenge(c)) else {
            return Err(refused(
                ErrorCode::InvalidRequest,
                "no valid code_challenge",
            ));
        };
        let Some(scope) = scope(get("scope")) else {
            return Err(refused(ErrorCode::InvalidScope, "unknown scope"));
        };
        if get("resource").is_some_and(|r| r != endpoints.resource) {
            return Err(refused(ErrorCode::InvalidTarget, "not this resource"));
        }
        Ok(Self {
            client: client.name.clone(),
            client_id: client.client_id.clone(),
            redirect_uri: redirect_uri.to_owned(),
            state: state.map(str::to_owned),
            challenge: challenge.to_owned(),
            scope,
            resource: endpoints.resource.clone(),
        })
    }

    fn answer(&self, issuer: &str, pairs: &[(&str, &str)]) -> String {
        let mut all = pairs.to_vec();
        all.extend(self.state.as_deref().map(|s| ("state", s)));
        all.push(("iss", issuer));
        redirect(&self.redirect_uri, &all)
    }
}

struct Pending {
    request: AuthorizationRequest,
    user_code: String,
    expires: u64,
    /// Where the browser goes once the user answered.
    outcome: Option<String>,
}

struct Code {
    digest: String,
    request: AuthorizationRequest,
    expires: u64,
    /// The grant it gave, once redeemed.
    grant: Option<String>,
}

/// A new authorization waiting for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Begun {
    /// The page's handle on it. Not a credential: the code it leads to is
    /// worthless without the client's PKCE verifier.
    pub id: String,
    pub user_code: String,
    /// An older authorization of the same client it replaced, whose
    /// approval request is withdrawn.
    pub replaced: Option<String>,
}

/// What the waiting page does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Poll {
    Waiting {
        user_code: String,
    },
    /// Send the browser here, once.
    Redirect(String),
    Unknown,
}

/// A redeemed code: what the grant is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Redeemed {
    pub grant: String,
    pub request: AuthorizationRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RedeemError {
    Refused(OAuthError),
    /// The code was redeemed before: revoke the grant it gave (RFC 6749
    /// §4.1.2), and answer `invalid_grant`.
    Reused {
        grant: String,
    },
}

/// Authorizations under way and codes not yet expired. Kept in memory only:
/// a hub that restarts drops them, and the client starts again.
#[derive(Default)]
pub(crate) struct Authorizations {
    pending: HashMap<String, Pending>,
    codes: Vec<Code>,
}

impl Authorizations {
    /// Forgets what ran out, returning the ids of authorizations whose
    /// approval requests are to be withdrawn.
    pub(crate) fn purge(&mut self, now: u64) -> Vec<String> {
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, p)| p.outcome.is_none() && p.expires <= now)
            .map(|(id, _)| id.clone())
            .collect();
        // An answered one is kept as long as its code could be redeemed.
        self.pending.retain(|_, p| p.expires > now);
        self.codes.retain(|c| c.expires > now);
        expired
    }

    /// Starts waiting for the user's answer to `request`.
    pub(crate) fn begin(
        &mut self,
        request: AuthorizationRequest,
        now: u64,
    ) -> Result<Begun, OAuthError> {
        self.purge(now);
        // A newer attempt of the same client replaces an older one, so an
        // abandoned page never locks the owner out.
        let replaced = self
            .pending
            .iter()
            .find(|(_, p)| p.outcome.is_none() && p.request.client_id == request.client_id)
            .map(|(id, _)| id.clone());
        if let Some(id) = &replaced {
            self.pending.remove(id);
        }
        if self.pending.len() >= MAX_PENDING {
            return refuse(
                ErrorCode::TemporarilyUnavailable,
                "too many sign-ins at once",
            );
        }
        let id = random_hex(32).map_err(|_| unavailable())?;
        let user_code = user_code().map_err(|_| unavailable())?;
        self.pending.insert(
            id.clone(),
            Pending {
                request,
                user_code: user_code.clone(),
                expires: now + PENDING_TTL,
                outcome: None,
            },
        );
        Ok(Begun {
            id,
            user_code,
            replaced,
        })
    }

    /// The request the user is asked about, while they can still answer.
    #[cfg(test)]
    pub(crate) fn request(&self, id: &str, now: u64) -> Option<&AuthorizationRequest> {
        self.pending
            .get(id)
            .filter(|p| p.outcome.is_none() && p.expires > now)
            .map(|p| &p.request)
    }

    /// Records the user's answer from a device. On approval a single-use
    /// code is made. `false` when there is nothing to answer any more.
    pub(crate) fn decide(&mut self, id: &str, approved: bool, issuer: &str, now: u64) -> bool {
        let Some(pending) = self
            .pending
            .get_mut(id)
            .filter(|p| p.outcome.is_none() && p.expires > now)
        else {
            return false;
        };
        let outcome = if approved {
            let Ok(code) = random_hex(32) else {
                return false;
            };
            self.codes.push(Code {
                digest: digest(&code),
                request: pending.request.clone(),
                expires: now + CODE_TTL,
                grant: None,
            });
            pending.request.answer(issuer, &[("code", &code)])
        } else {
            pending.request.answer(
                issuer,
                &[
                    ("error", ErrorCode::AccessDenied.as_str()),
                    ("error_description", "the user said no"),
                ],
            )
        };
        pending.outcome = Some(outcome);
        // The code is handed out once, within its lifetime.
        pending.expires = now + CODE_TTL;
        true
    }

    /// What the waiting page shows or where it sends the browser. A
    /// redirect is given once; an authorization that ran out unanswered
    /// sends the browser back with `access_denied`.
    pub(crate) fn poll(&mut self, id: &str, issuer: &str, now: u64) -> Poll {
        let Some(pending) = self.pending.get(id) else {
            return Poll::Unknown;
        };
        if pending.outcome.is_none() && pending.expires > now {
            return Poll::Waiting {
                user_code: pending.user_code.clone(),
            };
        }
        let pending = self.pending.remove(id).expect("it was just found");
        match pending.outcome {
            Some(outcome) if pending.expires > now => Poll::Redirect(outcome),
            Some(_) => Poll::Unknown,
            None => Poll::Redirect(pending.request.answer(
                issuer,
                &[
                    ("error", ErrorCode::AccessDenied.as_str()),
                    ("error_description", "no answer in time"),
                ],
            )),
        }
    }

    /// Takes a code at the token endpoint. Any failed check burns it; one
    /// redeemed before reports the grant it gave.
    pub(crate) fn redeem(
        &mut self,
        code: &str,
        client_id: &str,
        redirect_uri: Option<&str>,
        verifier: &str,
        resource: Option<&str>,
        now: u64,
    ) -> Result<Redeemed, RedeemError> {
        let invalid = |description| {
            RedeemError::Refused(OAuthError {
                code: ErrorCode::InvalidGrant,
                description,
            })
        };
        let wanted = digest(code);
        let Some(index) = self
            .codes
            .iter()
            .position(|c| same_digest(&c.digest, &wanted))
        else {
            return Err(invalid("unknown or expired code"));
        };
        if let Some(grant) = &self.codes[index].grant {
            return Err(RedeemError::Reused {
                grant: grant.clone(),
            });
        }
        let entry = &self.codes[index];
        let refusal = if entry.expires <= now {
            Some(invalid("expired code"))
        } else if entry.request.client_id != client_id {
            Some(invalid("code of another client"))
        } else if redirect_uri.is_some_and(|uri| uri != entry.request.redirect_uri) {
            Some(invalid("redirect_uri differs"))
        } else if resource.is_some_and(|r| r != entry.request.resource) {
            Some(RedeemError::Refused(OAuthError {
                code: ErrorCode::InvalidTarget,
                description: "not this resource",
            }))
        } else if !valid_verifier(verifier) {
            Some(RedeemError::Refused(OAuthError {
                code: ErrorCode::InvalidRequest,
                description: "malformed code_verifier",
            }))
        } else if !verify_pkce(verifier, &entry.request.challenge) {
            Some(invalid("code_verifier does not match"))
        } else {
            None
        };
        if let Some(refusal) = refusal {
            self.codes.remove(index);
            return Err(refusal);
        }
        let grant = random_hex(16).map_err(|_| RedeemError::Refused(unavailable()))?;
        let entry = &mut self.codes[index];
        entry.grant = Some(grant.clone());
        Ok(Redeemed {
            grant,
            request: entry.request.clone(),
        })
    }
}

fn unavailable() -> OAuthError {
    OAuthError {
        code: ErrorCode::TemporarilyUnavailable,
        description: "no system randomness",
    }
}

// ------------------------------------------------------------------ tokens

/// One consent of the user: a client's access to the hub, renewed by
/// refresh tokens until it runs out or is revoked. Kept in the hub's store
/// (owner-only), with digests of its tokens only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    pub id: String,
    /// The client's name, as `mphd mcp token list` shows it.
    pub client: String,
    pub client_id: String,
    pub resource: String,
    pub scope: String,
    pub created: u64,
    /// When it ends however often it is refreshed.
    pub expires: u64,
    pub access_sha256: String,
    pub access_expires: u64,
    pub refresh_sha256: String,
    pub refresh_expires: u64,
    /// The refresh token this one replaced: presenting it again means one
    /// of the two was copied, and ends the grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_refresh_sha256: Option<String>,
    pub refreshed: u64,
}

/// Tokens handed to a client, once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_in: u64,
    pub scope: String,
}

impl Tokens {
    /// The token endpoint's answer (RFC 6749 §5.1), sent with
    /// `Cache-Control: no-store`.
    pub(crate) fn response(&self) -> Value {
        json!({
            "access_token": self.access,
            "token_type": "Bearer",
            "expires_in": self.expires_in,
            "refresh_token": self.refresh,
            "scope": self.scope,
        })
    }
}

impl Grant {
    /// The grant a redeemed code gives, and its first tokens.
    pub(crate) fn new(redeemed: &Redeemed, now: u64) -> Result<(Self, Tokens)> {
        let request = &redeemed.request;
        let mut grant = Self {
            id: redeemed.grant.clone(),
            client: request.client.clone(),
            client_id: request.client_id.clone(),
            resource: request.resource.clone(),
            scope: request.scope.clone(),
            created: now,
            expires: now + GRANT_LIFETIME,
            access_sha256: String::new(),
            access_expires: 0,
            refresh_sha256: String::new(),
            refresh_expires: 0,
            previous_refresh_sha256: None,
            refreshed: now,
        };
        let tokens = grant.issue(now)?;
        grant.previous_refresh_sha256 = None;
        Ok((grant, tokens))
    }

    /// New access and refresh tokens, replacing the current ones.
    fn issue(&mut self, now: u64) -> Result<Tokens> {
        let access = secret(ACCESS_PREFIX)?;
        let refresh = secret(REFRESH_PREFIX)?;
        self.access_sha256 = digest(&access);
        self.access_expires = self.expires.min(now + ACCESS_TOKEN_TTL);
        self.previous_refresh_sha256 = Some(std::mem::replace(
            &mut self.refresh_sha256,
            digest(&refresh),
        ));
        self.refresh_expires = self.expires.min(now + REFRESH_TOKEN_IDLE);
        self.refreshed = now;
        Ok(Tokens {
            access,
            refresh,
            expires_in: self.access_expires - now,
            scope: self.scope.clone(),
        })
    }

    /// Whether `token` is this grant's access token, still good, for
    /// `resource`.
    fn admits(&self, token: &str, resource: &str, now: u64) -> bool {
        self.access_expires > now
            && self.expires > now
            && self.resource == resource
            && matches(token, &self.access_sha256)
    }

    /// Whether `token` is, or was, one of this grant's tokens.
    fn holds(&self, token: &str) -> bool {
        let wanted = digest(token);
        same_digest(&wanted, &self.access_sha256)
            || same_digest(&wanted, &self.refresh_sha256)
            || self
                .previous_refresh_sha256
                .as_deref()
                .is_some_and(|previous| same_digest(&wanted, previous))
    }
}

/// The grant whose access token `/mcp` was called with
/// (`Authorization: Bearer mphat_…`), if it is good for `resource`.
pub(crate) fn authenticate<'a>(
    grants: &'a [Grant],
    token: &str,
    resource: &str,
    now: u64,
) -> Option<&'a Grant> {
    if !token.starts_with(ACCESS_PREFIX) {
        return None;
    }
    grants.iter().find(|g| g.admits(token, resource, now))
}

/// The `refresh_token` grant: rotates the refresh token and issues a new
/// access token. A refresh token used before ends its grant; so does one
/// that ran out.
pub(crate) fn refresh(
    grants: &mut Vec<Grant>,
    token: &str,
    client_id: &str,
    resource: Option<&str>,
    asked_scope: Option<&str>,
    now: u64,
) -> Result<Tokens, OAuthError> {
    let invalid = |description| refuse(ErrorCode::InvalidGrant, description);
    let wanted = digest(token);
    let current = grants
        .iter()
        .position(|g| same_digest(&wanted, &g.refresh_sha256));
    let Some(index) = current else {
        let reused = grants.iter().position(|g| {
            g.previous_refresh_sha256
                .as_deref()
                .is_some_and(|previous| same_digest(&wanted, previous))
        });
        if let Some(index) = reused {
            grants.remove(index);
            return invalid("refresh token used before; the grant is revoked");
        }
        return invalid("unknown refresh token");
    };
    let grant = &grants[index];
    if grant.client_id != client_id {
        return invalid("refresh token of another client");
    }
    if grant.refresh_expires <= now || grant.expires <= now {
        grants.remove(index);
        return invalid("the grant ran out");
    }
    if resource.is_some_and(|r| r != grant.resource) {
        return refuse(ErrorCode::InvalidTarget, "not this resource");
    }
    if asked_scope.is_some_and(|s| !within(s, &grant.scope)) {
        return refuse(ErrorCode::InvalidScope, "more than was granted");
    }
    grants[index].issue(now).map_err(|_| unavailable())
}

/// RFC 7009: ends the grant `token` (an access or refresh token) belongs
/// to, when it was issued to `client_id`. Whether or not anything was
/// revoked, the endpoint answers `200`, so it tells nobody which tokens
/// exist.
pub(crate) fn revoke(grants: &mut Vec<Grant>, token: &str, client_id: &str) -> bool {
    let before = grants.len();
    grants.retain(|g| !(g.client_id == client_id && g.holds(token)));
    grants.len() != before
}

/// Drops grants that ran out, so the store does not grow.
pub(crate) fn expire(grants: &mut Vec<Grant>, now: u64) {
    grants.retain(|g| g.expires > now && g.refresh_expires > now);
}

// ------------------------------------------------------------------- store

/// What the hub keeps of OAuth: the clients the owner registered and the
/// grants the user gave, digests only, in `mcp-oauth.json` (owner-only,
/// locked for each change).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    #[serde(default)]
    pub clients: Vec<OAuthClient>,
    #[serde(default)]
    pub grants: Vec<Grant>,
}

fn store_path(home: &Path) -> PathBuf {
    home.join("mcp-oauth.json")
}

pub(crate) fn load(home: &Path) -> Result<Kept> {
    let path = store_path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Kept::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

pub(crate) fn save(home: &Path, kept: &Kept) -> Result<()> {
    store::write_private(&store_path(home), &serde_json::to_vec_pretty(kept)?)
}

pub(crate) fn lock(home: &Path) -> Result<fs::File> {
    store::lock(&home.join("mcp-oauth.lock"))
}

/// Whether an OAuth client is registered under `name`.
pub(crate) fn named(home: &Path, name: &str) -> Result<bool> {
    Ok(load(home)?.clients.iter().any(|c| c.name == name))
}

/// Whether OAuth is offered at all: only once the owner registered a
/// client. Until then its paths do not exist.
pub(crate) fn active(home: &Path) -> bool {
    load(home).is_ok_and(|kept| !kept.clients.is_empty())
}

// ------------------------------------------------------------------ serving

/// How long the waiting page holds one request for the user's answer.
const WAIT_HOLD: Duration = Duration::from_secs(20);

/// What sign-in pages may do: nothing but show themselves.
const PAGE_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'";

#[derive(Clone, Copy)]
enum Route {
    ResourceMetadata,
    ServerMetadata,
    Authorize,
    Wait,
    Token,
    Revoke,
}

/// OAuth as served for one resource: the endpoints' paths, the sign-ins
/// under way and the approval requests asking the user about them. One
/// site per resource: the loopback listener's, and the relay's public URL.
pub(crate) struct Site {
    pub endpoints: Endpoints,
    routes: Vec<(String, Route)>,
    authorizations: Mutex<Authorizations>,
    /// Asking the user, by authorization; aborting one withdraws its
    /// approval request.
    asking: Mutex<HashMap<String, AbortHandle>>,
    /// Told whenever an authorization was answered or ran out.
    changed: Notify,
}

impl Site {
    pub(crate) fn new(resource: &str) -> Result<Self> {
        let endpoints = Endpoints::new(resource)?;
        // Requests name the paths as the loopback listener serves them,
        // whatever the public URL: `Request::relayed` puts what the relay
        // passes on in the same place.
        let routes = vec![
            (
                format!("/.well-known/oauth-protected-resource{ENDPOINT}"),
                Route::ResourceMetadata,
            ),
            (
                format!("/.well-known/oauth-authorization-server{ENDPOINT}"),
                Route::ServerMetadata,
            ),
            (format!("{ENDPOINT}/authorize"), Route::Authorize),
            (format!("{ENDPOINT}/authorize/wait"), Route::Wait),
            (format!("{ENDPOINT}/token"), Route::Token),
            (format!("{ENDPOINT}/revoke"), Route::Revoke),
        ];
        Ok(Self {
            endpoints,
            routes,
            authorizations: Mutex::default(),
            asking: Mutex::default(),
            changed: Notify::new(),
        })
    }

    pub(crate) fn resource(&self) -> &str {
        &self.endpoints.resource
    }

    /// Answers a request to one of OAuth's paths; `None` for any other
    /// path, or while no client is registered.
    pub(crate) async fn route(
        self: &Arc<Self>,
        hub: &Arc<Hub>,
        request: &Request,
    ) -> Option<Reply> {
        let route = self
            .routes
            .iter()
            .find(|(path, _)| *path == request.path)
            .map(|(_, route)| *route)?;
        let home = &hub.config.home;
        let kept = match load(home) {
            Ok(kept) => kept,
            Err(e) => {
                eprintln!("mphd: MCP OAuth: {e:#}");
                return Some(plain("500 Internal Server Error"));
            }
        };
        if kept.clients.is_empty() {
            return None;
        }
        let wanted = match route {
            Route::Token | Route::Revoke => "POST",
            _ => "GET",
        };
        if request.method != wanted {
            return Some(Reply::Whole {
                status: "405 Method Not Allowed",
                headers: vec![("Allow", wanted.to_owned())],
                body: None,
            });
        }
        Some(match route {
            Route::ResourceMetadata => {
                document(json!(ProtectedResourceMetadata::for_hub(&self.endpoints)))
            }
            Route::ServerMetadata => {
                document(json!(AuthorizationServerMetadata::for_hub(&self.endpoints)))
            }
            Route::Authorize => {
                // A client whose bot was replaced is no longer registered
                // for any bot.
                let clients: Vec<OAuthClient> =
                    kept.clients.into_iter().filter(|c| c.bound(home)).collect();
                self.authorize(hub, &clients, &request.query)
            }
            Route::Wait => self.wait(&request.query).await,
            Route::Token => self.token(home, request).unwrap_or_else(refused),
            Route::Revoke => self.revoke(home, request).unwrap_or_else(refused),
        })
    }

    /// `/authorize`: checks the request, shows the code, and asks the user
    /// on their devices.
    fn authorize(self: &Arc<Self>, hub: &Arc<Hub>, clients: &[OAuthClient], query: &str) -> Reply {
        let Ok(params) = form(query) else {
            return page("400 Bad Request", "This sign-in request is malformed.");
        };
        let request = match AuthorizationRequest::parse(&params, clients, &self.endpoints) {
            Ok(request) => request,
            Err(Refusal::Page(why)) => return page("400 Bad Request", why),
            Err(Refusal::Redirect(to)) => return see_other(to),
        };
        let Some(client) = clients
            .iter()
            .find(|c| c.client_id == request.client_id)
            .cloned()
        else {
            return page(
                "400 Bad Request",
                "This client is not registered with the hub.",
            );
        };
        let redirect_uri = request.redirect_uri.clone();
        let begun = self
            .authorizations
            .lock()
            .expect("authorizations lock")
            .begin(request, unix_now());
        let begun = match begun {
            Ok(begun) => begun,
            Err(e) => return page("503 Service Unavailable", e.description),
        };
        let (title, detail, destination) = client.consent(&begun.user_code, &redirect_uri);
        eprintln!(
            "mphd: MCP OAuth: `{}` asks to sign in; asking on your devices",
            client.name
        );
        let mut asking = self.asking.lock().expect("asking lock");
        if let Some(older) = begun.replaced.as_ref().and_then(|id| asking.remove(id)) {
            older.abort();
        }
        let site = Arc::downgrade(self);
        let id = begun.id.clone();
        let hub = hub.clone();
        let task = tokio::spawn(async move {
            let asked = hub.ask(Some(&client.bot), title, detail, Some(destination));
            let verdict = tokio::time::timeout(Duration::from_secs(PENDING_TTL), asked).await;
            let Some(site) = site.upgrade() else { return };
            if let Ok(verdict) = verdict {
                let approved = matches!(verdict, Verdict::Allowed);
                let issuer = site.endpoints.issuer().to_owned();
                site.authorizations
                    .lock()
                    .expect("authorizations lock")
                    .decide(&id, approved, &issuer, unix_now());
            }
            site.asking.lock().expect("asking lock").remove(&id);
            site.changed.notify_waiters();
        });
        // Held while the task is spawned, so it cannot remove itself first.
        asking.insert(begun.id.clone(), task.abort_handle());
        drop(asking);
        waiting_page(&self.endpoints, &begun.id, &begun.user_code)
    }

    /// `/authorize/wait`: holds the page up to [`WAIT_HOLD`] for the
    /// user's answer, then sends the browser on or shows the code again.
    async fn wait(&self, query: &str) -> Reply {
        let id = form(query)
            .ok()
            .and_then(|mut params| params.remove("id"))
            .unwrap_or_default();
        let deadline = tokio::time::Instant::now() + WAIT_HOLD;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let poll = self
                .authorizations
                .lock()
                .expect("authorizations lock")
                .poll(&id, self.endpoints.issuer(), unix_now());
            let user_code = match poll {
                Poll::Redirect(to) => return see_other(to),
                Poll::Unknown => {
                    return page(
                        "400 Bad Request",
                        "This sign-in is over. Start again from the app that sent you here.",
                    );
                }
                Poll::Waiting { user_code } => user_code,
            };
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return waiting_page(&self.endpoints, &id, &user_code);
            }
            // Woken by an answer; a sign-in may also run out unseen, so
            // look again every few seconds.
            let next = deadline.min(now + Duration::from_secs(5));
            let _ = tokio::time::timeout_at(next, changed).await;
        }
    }

    /// `/token`: the authorization code and refresh token grants.
    fn token(&self, home: &Path, request: &Request) -> Result<Reply, OAuthError> {
        let form = posted(request)?;
        let (client_id, secret) = client_credentials(request.header("authorization"), &form)?;
        let get = |key: &str| form.get(key).map(String::as_str);
        let _held = lock(home).map_err(|_| unavailable())?;
        let mut kept = load(home).map_err(|_| unavailable())?;
        let name = known_client(home, &kept, &client_id, secret.as_deref())?;
        let now = unix_now();
        expire(&mut kept.grants, now);
        let tokens = match get("grant_type") {
            Some("authorization_code") => {
                let Some(code) = get("code") else {
                    return refuse(ErrorCode::InvalidRequest, "no code");
                };
                let redeemed = self
                    .authorizations
                    .lock()
                    .expect("authorizations lock")
                    .redeem(
                        code,
                        &client_id,
                        get("redirect_uri"),
                        get("code_verifier").unwrap_or_default(),
                        get("resource"),
                        now,
                    );
                match redeemed {
                    Ok(redeemed) => {
                        let (grant, tokens) =
                            Grant::new(&redeemed, now).map_err(|_| unavailable())?;
                        kept.grants.push(grant);
                        eprintln!("mphd: MCP OAuth: `{name}` signed in");
                        Ok(tokens)
                    }
                    Err(RedeemError::Reused { grant }) => {
                        eprintln!(
                            "mphd: MCP OAuth: a code of `{name}` was used twice; its grant is revoked"
                        );
                        kept.grants.retain(|g| g.id != grant);
                        refuse(
                            ErrorCode::InvalidGrant,
                            "code used before; its grant is revoked",
                        )
                    }
                    Err(RedeemError::Refused(e)) => Err(e),
                }
            }
            Some("refresh_token") => {
                let Some(token) = get("refresh_token") else {
                    return refuse(ErrorCode::InvalidRequest, "no refresh_token");
                };
                refresh(
                    &mut kept.grants,
                    token,
                    &client_id,
                    get("resource"),
                    get("scope"),
                    now,
                )
            }
            Some(_) => refuse(
                ErrorCode::UnsupportedGrantType,
                "only authorization_code and refresh_token",
            ),
            None => refuse(ErrorCode::InvalidRequest, "no grant_type"),
        };
        // A refusal may have revoked a grant, which is kept too.
        save(home, &kept).map_err(|_| unavailable())?;
        Ok(Reply::Whole {
            status: "200 OK",
            headers: vec![("Pragma", "no-cache".to_owned())],
            body: Some(tokens?.response()),
        })
    }

    /// `/revoke` (RFC 7009): ends the grant of the token, if the client's.
    fn revoke(&self, home: &Path, request: &Request) -> Result<Reply, OAuthError> {
        let form = posted(request)?;
        let (client_id, secret) = client_credentials(request.header("authorization"), &form)?;
        let Some(token) = form.get("token") else {
            return refuse(ErrorCode::InvalidRequest, "no token");
        };
        let _held = lock(home).map_err(|_| unavailable())?;
        let mut kept = load(home).map_err(|_| unavailable())?;
        let name = known_client(home, &kept, &client_id, secret.as_deref())?;
        if revoke(&mut kept.grants, token, &client_id) {
            save(home, &kept).map_err(|_| unavailable())?;
            eprintln!("mphd: MCP OAuth: `{name}` revoked its grant");
        }
        Ok(plain("200 OK"))
    }
}

/// The name of the client `client_id`, once it authenticated, while its
/// bot is the one it was registered for.
fn known_client(
    home: &Path,
    kept: &Kept,
    client_id: &str,
    secret: Option<&str>,
) -> Result<String, OAuthError> {
    let Some(client) = kept.clients.iter().find(|c| c.client_id == client_id) else {
        return refuse(ErrorCode::InvalidClient, "unknown client");
    };
    client.authenticate(secret)?;
    if !client.bound(home) {
        return refuse(ErrorCode::InvalidClient, "unknown client");
    }
    Ok(client.name.clone())
}

/// A token or revocation request's form.
fn posted(request: &Request) -> Result<HashMap<String, String>, OAuthError> {
    let form_type = request
        .header("content-type")
        .is_some_and(|t| t.starts_with("application/x-www-form-urlencoded"));
    let Ok(body) = std::str::from_utf8(&request.body) else {
        return refuse(ErrorCode::InvalidRequest, "the body is not text");
    };
    if !form_type {
        return refuse(ErrorCode::InvalidRequest, "the body is not a form");
    }
    form(body)
}

fn plain(status: &'static str) -> Reply {
    Reply::Whole {
        status,
        headers: Vec::new(),
        body: None,
    }
}

fn document(body: Value) -> Reply {
    Reply::Whole {
        status: "200 OK",
        headers: Vec::new(),
        body: Some(body),
    }
}

fn refused(e: OAuthError) -> Reply {
    let status = match e.status() {
        401 => "401 Unauthorized",
        _ => "400 Bad Request",
    };
    Reply::Whole {
        status,
        headers: vec![("Pragma", "no-cache".to_owned())],
        body: Some(e.body()),
    }
}

fn page_headers() -> Vec<(&'static str, String)> {
    vec![
        ("Content-Security-Policy", PAGE_POLICY.to_owned()),
        ("X-Frame-Options", "DENY".to_owned()),
        ("Referrer-Policy", "no-referrer".to_owned()),
    ]
}

fn see_other(to: String) -> Reply {
    let mut headers = page_headers();
    headers.push(("Location", to));
    Reply::Whole {
        status: "303 See Other",
        headers,
        body: None,
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn html(status: &'static str, body: &str, refresh: Option<&str>) -> Reply {
    let refresh = refresh
        .map(|to| {
            format!(
                "<meta http-equiv=\"refresh\" content=\"1;url={}\">",
                escape(to)
            )
        })
        .unwrap_or_default();
    Reply::Page {
        status,
        headers: page_headers(),
        content_type: "text/html; charset=utf-8",
        body: format!(
            "<!doctype html><html><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\">{refresh}\
             <title>Miniphant sign-in</title>\
             <style>body{{font:16px system-ui;max-width:32em;margin:3em auto;padding:0 1em}}\
             .code{{font:600 2em ui-monospace,monospace;letter-spacing:.1em}}</style>\
             </head><body>{body}</body></html>"
        ),
    }
}

fn page(status: &'static str, message: &str) -> Reply {
    html(
        status,
        &format!("<h1>Miniphant</h1><p>{}</p>", escape(message)),
        None,
    )
}

/// Shows the code to match on a device, and comes back to wait.
fn waiting_page(endpoints: &Endpoints, id: &str, user_code: &str) -> Reply {
    let wait = format!("{}?id={id}", endpoints.authorize_wait);
    let body = format!(
        "<h1>Miniphant</h1><p>Look at one of your devices: approve the request there only if \
         it shows this code.</p><p class=\"code\">{}</p>\
         <p>This page goes on by itself once you answered. <a href=\"{}\">Check now</a></p>",
        escape(user_code),
        escape(&wait),
    );
    html("200 OK", &body, Some(&wait))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUBLIC: &str = "https://relay.example/mcp/0123abcd";
    const REDIRECT: &str = "https://vendor.example/oauth/callback";
    /// RFC 7636 Appendix B.
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    const NOW: u64 = 1_800_000_000;

    fn endpoints() -> Endpoints {
        Endpoints::new(PUBLIC).unwrap()
    }

    fn client() -> OAuthClient {
        OAuthClient::register(
            "vendor",
            "pal",
            "0123",
            &["remember".to_owned()],
            &[REDIRECT.to_owned()],
            false,
            NOW,
        )
        .unwrap()
        .0
    }

    fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        params(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        )
        .unwrap()
    }

    fn asked(client: &OAuthClient) -> HashMap<String, String> {
        query(&[
            ("response_type", "code"),
            ("client_id", &client.client_id),
            ("redirect_uri", REDIRECT),
            ("state", "xyz"),
            ("code_challenge", CHALLENGE),
            ("code_challenge_method", "S256"),
            ("scope", "offline_access mcp"),
            ("resource", PUBLIC),
        ])
    }

    fn fields(url: &str) -> HashMap<String, String> {
        let url = Url::parse(url).unwrap();
        url.query_pairs().into_owned().collect()
    }

    /// Runs the flow up to an approved code, returning it.
    fn approved(auth: &mut Authorizations, client: &OAuthClient) -> String {
        let request =
            AuthorizationRequest::parse(&asked(client), std::slice::from_ref(client), &endpoints())
                .unwrap();
        let begun = auth.begin(request, NOW).unwrap();
        assert!(auth.decide(&begun.id, true, endpoints().issuer(), NOW));
        let Poll::Redirect(url) = auth.poll(&begun.id, endpoints().issuer(), NOW) else {
            panic!("approved, so the browser is sent on");
        };
        fields(&url)["code"].clone()
    }

    fn granted(auth: &mut Authorizations, client: &OAuthClient) -> (Grant, Tokens) {
        let code = approved(auth, client);
        let redeemed = auth
            .redeem(
                &code,
                &client.client_id,
                Some(REDIRECT),
                VERIFIER,
                Some(PUBLIC),
                NOW,
            )
            .unwrap();
        Grant::new(&redeemed, NOW).unwrap()
    }

    #[test]
    fn digests_are_compared_whole() {
        let kept = digest("secret");
        assert!(same_digest(&kept, &digest("secret")));
        assert!(!same_digest(&kept, &digest("secreT")));
        assert!(!same_digest(&kept, &kept[..63]));
        assert!(!same_digest("", "a"));
        assert!(matches("secret", &kept));
    }

    #[test]
    fn user_codes_are_two_groups_of_unambiguous_letters() {
        for _ in 0..50 {
            let code = user_code().unwrap();
            assert_eq!(code.len(), 9, "{code}");
            assert_eq!(&code[4..5], "-");
            assert!(
                code.bytes()
                    .filter(|&b| b != b'-')
                    .all(|b| USER_CODE_LETTERS.contains(&b))
            );
        }
    }

    #[test]
    fn endpoints_put_the_well_known_names_before_the_path() {
        let e = endpoints();
        assert_eq!(e.resource, PUBLIC);
        assert_eq!(e.issuer(), PUBLIC);
        assert_eq!(
            e.resource_metadata,
            "https://relay.example/.well-known/oauth-protected-resource/mcp/0123abcd"
        );
        assert_eq!(
            e.authorization_server_metadata,
            "https://relay.example/.well-known/oauth-authorization-server/mcp/0123abcd"
        );
        assert_eq!(e.token, format!("{PUBLIC}/token"));
        assert_eq!(Endpoints::new(&format!("{PUBLIC}/")).unwrap(), e);
        assert_eq!(
            e.challenge(Some(ErrorCode::InvalidToken)),
            format!(
                "Bearer resource_metadata=\"{}\", scope=\"mcp\", error=\"invalid_token\"",
                e.resource_metadata
            )
        );
        for bad in [
            "http://relay.example/mcp/x",
            "http://localhost:4748/mcp",
            "https://relay.example/mcp?x=1",
            "https://u@relay.example/mcp",
            "mcp",
        ] {
            assert!(Endpoints::new(bad).is_err(), "{bad}");
        }
        let local = Endpoints::new("http://127.0.0.1:4748/mcp").unwrap();
        assert_eq!(
            local.resource_metadata,
            "http://127.0.0.1:4748/.well-known/oauth-protected-resource/mcp"
        );
        assert_eq!(
            local.authorize_wait,
            "http://127.0.0.1:4748/mcp/authorize/wait"
        );
    }

    #[test]
    fn metadata_documents_read_back_and_name_their_own_url() {
        let e = endpoints();
        let resource = ProtectedResourceMetadata::for_hub(&e);
        let bytes = serde_json::to_vec(&resource).unwrap();
        assert_eq!(
            ProtectedResourceMetadata::parse(&bytes, PUBLIC).unwrap(),
            resource
        );
        assert!(
            ProtectedResourceMetadata::parse(&bytes, "https://relay.example/mcp/other").is_err()
        );
        assert!(
            ProtectedResourceMetadata::parse(
                br#"{"resource":"x","authorization_servers":[]}"#,
                "x"
            )
            .is_err()
        );

        let server = AuthorizationServerMetadata::for_hub(&e);
        let document = serde_json::to_value(&server).unwrap();
        assert_eq!(
            document["code_challenge_methods_supported"],
            json!(["S256"])
        );
        assert_eq!(
            document["authorization_response_iss_parameter_supported"],
            json!(true)
        );
        assert!(document.get("registration_endpoint").is_none());
        let bytes = serde_json::to_vec(&document).unwrap();
        assert_eq!(
            AuthorizationServerMetadata::parse(&bytes, PUBLIC).unwrap(),
            server
        );
        assert!(AuthorizationServerMetadata::parse(&bytes, "https://evil.example").is_err());

        let mut plain = document.clone();
        plain["code_challenge_methods_supported"] = json!(["plain"]);
        plain["something_new"] = json!(true);
        assert!(
            AuthorizationServerMetadata::parse(&serde_json::to_vec(&plain).unwrap(), PUBLIC)
                .is_err()
        );
    }

    #[test]
    fn pkce_takes_only_well_formed_s256() {
        assert_eq!(s256(VERIFIER), CHALLENGE);
        assert!(valid_challenge(CHALLENGE));
        assert!(verify_pkce(VERIFIER, CHALLENGE));
        assert!(!verify_pkce(
            VERIFIER,
            &s256("another-verifier-that-is-long-enough-to-count")
        ));
        // Same bits, but the last character's unused bits set: not canonical.
        assert!(!valid_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cN"
        ));
        assert!(!valid_challenge(&CHALLENGE[..42]));
        assert!(!valid_challenge(
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw+cM"
        ));

        assert!(valid_verifier(&"a".repeat(43)));
        assert!(valid_verifier(&"~._-Az9".repeat(19)[..128]));
        assert!(!valid_verifier(&"a".repeat(42)));
        assert!(!valid_verifier(&"a".repeat(129)));
        assert!(!valid_verifier(&format!("{}+", "a".repeat(43))));
        assert!(!valid_verifier(&format!("{}é", "a".repeat(43))));
        // A short verifier never passes, even if its challenge matches.
        assert!(!verify_pkce("short", &s256("short")));
    }

    #[test]
    fn redirect_uris_are_https_or_loopback() {
        for good in [REDIRECT, "http://127.0.0.1:8123/cb", "http://[::1]/cb"] {
            assert!(check_redirect_uri(good).is_ok(), "{good}");
        }
        for bad in [
            "http://vendor.example/cb",
            "https://vendor.example/cb#x",
            "https://u:p@vendor.example/",
            "javascript:alert(1)",
            "http://localhost/cb",
        ] {
            assert!(check_redirect_uri(bad).is_err(), "{bad}");
        }
        assert!(OAuthClient::register("a", "pal", "0123", &[], &[], false, NOW).is_err());
    }

    #[test]
    fn clients_authenticate_one_way_with_their_secret_or_none() {
        let public = client();
        assert!(public.client_id.starts_with(CLIENT_ID_PREFIX));
        assert_eq!(public.authenticate(None), Ok(()));
        assert!(public.authenticate(Some("anything")).is_err());

        let (confidential, secret) =
            OAuthClient::register("b", "pal", "0123", &[], &[REDIRECT.to_owned()], true, NOW)
                .unwrap();
        let secret = secret.unwrap();
        assert!(
            !serde_json::to_string(&confidential)
                .unwrap()
                .contains(&secret)
        );
        assert_eq!(confidential.authenticate(Some(&secret)), Ok(()));
        assert!(confidential.authenticate(None).is_err());
        assert!(confidential.authenticate(Some("mphcs_00")).is_err());

        let basic = format!(
            "Basic {}",
            STANDARD.encode(format!("{}:{secret}", confidential.client_id))
        );
        let id = confidential.client_id.as_str();
        assert_eq!(
            client_credentials(Some(&basic), &query(&[("client_id", id)])),
            Ok((id.to_owned(), Some(secret.clone())))
        );
        assert_eq!(
            client_credentials(
                None,
                &query(&[("client_id", id), ("client_secret", &secret)])
            ),
            Ok((id.to_owned(), Some(secret.clone())))
        );
        let both = client_credentials(Some(&basic), &query(&[("client_secret", &secret)]));
        assert_eq!(both.unwrap_err().code, ErrorCode::InvalidRequest);
        let other = client_credentials(Some(&basic), &query(&[("client_id", "mphc_other")]));
        assert_eq!(other.unwrap_err().code, ErrorCode::InvalidRequest);
        let none = client_credentials(None, &HashMap::new()).unwrap_err();
        assert_eq!((none.code, none.status()), (ErrorCode::InvalidClient, 401));
    }

    #[test]
    fn parameters_are_given_once_and_empty_ones_are_absent() {
        assert_eq!(
            form("a=1&b=&c=x%20y").unwrap(),
            query(&[("a", "1"), ("c", "x y")])
        );
        assert_eq!(form("a=1&a=2").unwrap_err().code, ErrorCode::InvalidRequest);
        assert!(form(&format!("a={}", "x".repeat(MAX_PARAM_BYTES + 1))).is_err());
        assert_eq!(scope(None).as_deref(), Some("mcp"));
        assert_eq!(
            scope(Some("offline_access  mcp")).as_deref(),
            Some("mcp offline_access")
        );
        assert_eq!(scope(Some("")).as_deref(), Some("mcp"));
        assert_eq!(scope(Some("mcp admin")), None);
        assert!(within("mcp", "mcp offline_access"));
        assert!(!within("offline_access", "mcp"));
    }

    #[test]
    fn an_authorization_request_is_checked_before_the_browser_is_sent_back() {
        let client = client();
        let clients = [client.clone()];
        let e = endpoints();
        let request = AuthorizationRequest::parse(&asked(&client), &clients, &e).unwrap();
        assert_eq!(request.scope, "mcp offline_access");
        assert_eq!(request.state.as_deref(), Some("xyz"));

        let with = |key: &str, value: Option<&str>| {
            let mut params = asked(&client);
            match value {
                Some(value) => params.insert(key.to_owned(), value.to_owned()),
                None => params.remove(key),
            };
            AuthorizationRequest::parse(&params, &clients, &e)
        };
        assert!(matches!(
            with("client_id", Some("mphc_unknown")),
            Err(Refusal::Page(_))
        ));
        assert!(matches!(
            with("redirect_uri", Some("https://evil.example/cb")),
            Err(Refusal::Page(_))
        ));
        // The one registered redirect URI is used when none is named.
        assert_eq!(with("redirect_uri", None).unwrap().redirect_uri, REDIRECT);
        assert_eq!(with("resource", None).unwrap().resource, PUBLIC);

        for (key, value, error) in [
            ("code_challenge_method", Some("plain"), "invalid_request"),
            ("code_challenge_method", None, "invalid_request"),
            ("code_challenge", Some("short"), "invalid_request"),
            ("response_type", Some("token"), "unsupported_response_type"),
            ("scope", Some("mcp root"), "invalid_scope"),
            (
                "resource",
                Some("https://relay.example/mcp/other"),
                "invalid_target",
            ),
        ] {
            let Err(Refusal::Redirect(url)) = with(key, value) else {
                panic!("{key}={value:?} is refused back to the client");
            };
            assert!(url.starts_with(REDIRECT), "{url}");
            let fields = fields(&url);
            assert_eq!(fields["error"], error, "{key}={value:?}");
            assert_eq!(fields["state"], "xyz");
            assert_eq!(fields["iss"], PUBLIC);
        }
    }

    #[test]
    fn the_consent_names_the_client_bot_tools_code_and_destination() {
        let (title, detail, destination) = client().consent("BCDF-GHJK", REDIRECT);
        assert_eq!(title, "mcp: let vendor use pal's tools");
        assert!(
            detail.contains("BCDF-GHJK") && detail.contains("remember"),
            "{detail}"
        );
        assert_eq!(destination, "https://vendor.example");
    }

    #[test]
    fn an_approved_code_is_taken_once_and_its_reuse_names_the_grant() {
        let client = client();
        let mut auth = Authorizations::default();
        let request = AuthorizationRequest::parse(
            &asked(&client),
            std::slice::from_ref(&client),
            &endpoints(),
        )
        .unwrap();
        let begun = auth.begin(request, NOW).unwrap();
        assert_eq!(
            auth.poll(&begun.id, PUBLIC, NOW),
            Poll::Waiting {
                user_code: begun.user_code.clone()
            }
        );
        assert!(auth.request(&begun.id, NOW).is_some());
        assert!(auth.decide(&begun.id, true, PUBLIC, NOW + 5));
        assert!(
            !auth.decide(&begun.id, false, PUBLIC, NOW + 6),
            "answered already"
        );
        let Poll::Redirect(url) = auth.poll(&begun.id, PUBLIC, NOW + 6) else {
            panic!("approved");
        };
        assert_eq!(
            auth.poll(&begun.id, PUBLIC, NOW + 7),
            Poll::Unknown,
            "sent on once"
        );
        let fields = fields(&url);
        assert_eq!(
            (fields["state"].as_str(), fields["iss"].as_str()),
            ("xyz", PUBLIC)
        );
        let code = &fields["code"];

        let redeemed = auth
            .redeem(code, &client.client_id, None, VERIFIER, None, NOW + 10)
            .unwrap();
        assert_eq!(redeemed.request.client, "vendor");
        assert_eq!(
            auth.redeem(code, &client.client_id, None, VERIFIER, None, NOW + 11),
            Err(RedeemError::Reused {
                grant: redeemed.grant.clone()
            })
        );
        auth.purge(NOW + 10 + CODE_TTL);
        assert!(matches!(
            auth.redeem(code, &client.client_id, None, VERIFIER, None, NOW + 70),
            Err(RedeemError::Refused(OAuthError {
                code: ErrorCode::InvalidGrant,
                ..
            }))
        ));
    }

    #[test]
    fn a_code_that_fails_a_check_is_burnt() {
        let client = client();
        let id = client.client_id.clone();
        let refused = |result: Result<Redeemed, RedeemError>| match result {
            Err(RedeemError::Refused(error)) => error.code,
            other => panic!("refused, not {other:?}"),
        };
        // Client id, redirect URI, verifier, resource, when, and the error.
        type Case<'a> = (
            &'a str,
            Option<&'a str>,
            &'a str,
            Option<&'a str>,
            u64,
            ErrorCode,
        );
        let cases: [Case; 6] = [
            (
                "mphc_other",
                None,
                VERIFIER,
                None,
                NOW,
                ErrorCode::InvalidGrant,
            ),
            (
                &id,
                Some("https://vendor.example/other"),
                VERIFIER,
                None,
                NOW,
                ErrorCode::InvalidGrant,
            ),
            (
                &id,
                None,
                VERIFIER,
                Some("https://relay.example/mcp/other"),
                NOW,
                ErrorCode::InvalidTarget,
            ),
            (&id, None, "short", None, NOW, ErrorCode::InvalidRequest),
            (
                &id,
                None,
                &"a".repeat(43),
                None,
                NOW,
                ErrorCode::InvalidGrant,
            ),
            (
                &id,
                None,
                VERIFIER,
                None,
                NOW + CODE_TTL,
                ErrorCode::InvalidGrant,
            ),
        ];
        for (client_id, redirect_uri, verifier, resource, at, error) in cases {
            let mut auth = Authorizations::default();
            let code = approved(&mut auth, &client);
            assert_eq!(
                refused(auth.redeem(&code, client_id, redirect_uri, verifier, resource, at)),
                error
            );
            // Burnt: even the right client with the right verifier fails now.
            assert_eq!(
                refused(auth.redeem(&code, &id, None, VERIFIER, None, NOW)),
                ErrorCode::InvalidGrant
            );
        }
    }

    #[test]
    fn a_denied_or_unanswered_authorization_sends_the_browser_back_denied() {
        let client = client();
        let request = AuthorizationRequest::parse(
            &asked(&client),
            std::slice::from_ref(&client),
            &endpoints(),
        )
        .unwrap();
        let mut auth = Authorizations::default();

        let begun = auth.begin(request.clone(), NOW).unwrap();
        assert!(auth.decide(&begun.id, false, PUBLIC, NOW));
        let Poll::Redirect(url) = auth.poll(&begun.id, PUBLIC, NOW) else {
            panic!()
        };
        assert_eq!(fields(&url)["error"], "access_denied");
        assert!(!fields(&url).contains_key("code"));

        let begun = auth.begin(request, NOW).unwrap();
        let late = NOW + PENDING_TTL;
        assert!(auth.request(&begun.id, late).is_none());
        assert!(!auth.decide(&begun.id, true, PUBLIC, late));
        let Poll::Redirect(url) = auth.poll(&begun.id, PUBLIC, late) else {
            panic!()
        };
        assert_eq!(fields(&url)["error"], "access_denied");
        assert_eq!(auth.poll("nothing", PUBLIC, NOW), Poll::Unknown);
    }

    #[test]
    fn authorizations_waiting_at_once_are_bounded() {
        let e = endpoints();
        let mut auth = Authorizations::default();
        let clients: Vec<OAuthClient> = (0..=MAX_PENDING).map(|_| client()).collect();
        let request =
            |c: &OAuthClient| AuthorizationRequest::parse(&asked(c), &clients, &e).unwrap();

        let first = auth.begin(request(&clients[0]), NOW).unwrap();
        // The same client again replaces its older attempt.
        let again = auth.begin(request(&clients[0]), NOW).unwrap();
        assert_eq!(again.replaced.as_deref(), Some(first.id.as_str()));
        assert_eq!(auth.poll(&first.id, PUBLIC, NOW), Poll::Unknown);
        for c in &clients[1..MAX_PENDING] {
            assert_eq!(auth.begin(request(c), NOW).unwrap().replaced, None);
        }
        let full = auth.begin(request(&clients[MAX_PENDING]), NOW).unwrap_err();
        assert_eq!(full.code, ErrorCode::TemporarilyUnavailable);
        // Once they run out, the waiting ones are named for withdrawal.
        let mut expired = auth.purge(NOW + PENDING_TTL);
        expired.sort();
        assert_eq!(expired.len(), MAX_PENDING);
        assert!(
            auth.begin(request(&clients[MAX_PENDING]), NOW + PENDING_TTL)
                .is_ok()
        );
    }

    #[test]
    fn access_tokens_are_good_for_an_hour_and_this_resource_only() {
        let client = client();
        let mut auth = Authorizations::default();
        let (grant, tokens) = granted(&mut auth, &client);
        assert!(
            tokens.access.starts_with(ACCESS_PREFIX) && tokens.refresh.starts_with(REFRESH_PREFIX)
        );
        assert_eq!(tokens.expires_in, ACCESS_TOKEN_TTL);
        assert_eq!(tokens.response()["token_type"], "Bearer");
        let stored = serde_json::to_string(&grant).unwrap();
        assert!(!stored.contains(&tokens.access) && !stored.contains(&tokens.refresh));
        assert_eq!(serde_json::from_str::<Grant>(&stored).unwrap(), grant);
        assert_eq!(grant.previous_refresh_sha256, None);

        let grants = vec![grant];
        assert!(authenticate(&grants, &tokens.access, PUBLIC, NOW).is_some());
        assert!(authenticate(&grants, &tokens.access, PUBLIC, NOW + ACCESS_TOKEN_TTL).is_none());
        assert!(
            authenticate(
                &grants,
                &tokens.access,
                "https://relay.example/mcp/other",
                NOW
            )
            .is_none()
        );
        assert!(authenticate(&grants, &tokens.refresh, PUBLIC, NOW).is_none());
        assert!(authenticate(&grants, &format!("{ACCESS_PREFIX}00"), PUBLIC, NOW).is_none());
    }

    #[test]
    fn refresh_tokens_rotate_and_a_reused_one_ends_the_grant() {
        let client = client();
        let mut auth = Authorizations::default();
        let (grant, first) = granted(&mut auth, &client);
        let mut grants = vec![grant];
        let id = client.client_id.as_str();

        let later = NOW + ACCESS_TOKEN_TTL;
        assert_eq!(
            refresh(&mut grants, &first.refresh, "mphc_other", None, None, later)
                .unwrap_err()
                .code,
            ErrorCode::InvalidGrant
        );
        assert_eq!(
            refresh(
                &mut grants,
                &first.refresh,
                id,
                None,
                Some("mcp root"),
                later
            )
            .unwrap_err()
            .code,
            ErrorCode::InvalidScope
        );
        let second = refresh(
            &mut grants,
            &first.refresh,
            id,
            Some(PUBLIC),
            Some("mcp"),
            later,
        )
        .unwrap();
        assert_ne!(second.refresh, first.refresh);
        assert_eq!(second.scope, "mcp offline_access");
        assert!(authenticate(&grants, &second.access, PUBLIC, later).is_some());
        assert!(
            authenticate(&grants, &first.access, PUBLIC, NOW).is_none(),
            "replaced"
        );
        assert_eq!(grants[0].refreshed, later);

        // The old refresh token again: someone holds a copy. The grant ends.
        let reused = refresh(&mut grants, &first.refresh, id, None, None, later + 1).unwrap_err();
        assert_eq!(reused.code, ErrorCode::InvalidGrant);
        assert!(grants.is_empty());
        assert!(refresh(&mut grants, &second.refresh, id, None, None, later + 2).is_err());
    }

    #[test]
    fn grants_run_out_when_idle_and_after_their_lifetime() {
        let client = client();
        let id = client.client_id.as_str();
        let mut auth = Authorizations::default();

        let (grant, tokens) = granted(&mut auth, &client);
        let mut grants = vec![grant];
        assert!(
            refresh(
                &mut grants,
                &tokens.refresh,
                id,
                None,
                None,
                NOW + REFRESH_TOKEN_IDLE
            )
            .is_err()
        );
        assert!(grants.is_empty(), "an idle grant is dropped");

        let (grant, mut tokens) = granted(&mut auth, &client);
        let mut grants = vec![grant];
        let mut at = NOW;
        while at + REFRESH_TOKEN_IDLE / 2 < NOW + GRANT_LIFETIME {
            at += REFRESH_TOKEN_IDLE / 2;
            tokens = refresh(&mut grants, &tokens.refresh, id, None, None, at).unwrap();
            assert!(grants[0].refresh_expires <= NOW + GRANT_LIFETIME);
            assert!(grants[0].access_expires <= NOW + GRANT_LIFETIME);
        }
        assert!(tokens.expires_in <= ACCESS_TOKEN_TTL);
        expire(&mut grants, NOW + GRANT_LIFETIME - 1);
        assert_eq!(grants.len(), 1);
        expire(&mut grants, NOW + GRANT_LIFETIME);
        assert!(grants.is_empty());
    }

    #[test]
    fn revoking_any_token_of_a_grant_ends_it_for_its_own_client_only() {
        let client = client();
        let mut auth = Authorizations::default();
        let (a, a_tokens) = granted(&mut auth, &client);
        let (b, b_tokens) = granted(&mut auth, &client);
        let mut grants = vec![a, b];

        assert!(!revoke(&mut grants, &a_tokens.access, "mphc_other"));
        assert!(!revoke(&mut grants, "mphat_unknown", &client.client_id));
        assert!(revoke(&mut grants, &a_tokens.access, &client.client_id));
        assert_eq!(grants.len(), 1);
        assert!(revoke(&mut grants, &b_tokens.refresh, &client.client_id));
        assert!(grants.is_empty());
    }
}
