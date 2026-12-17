//! Services with MCP servers of their own.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::net::TcpStream;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::http::{self, Gone, Request, form, get, urlencode};
use super::json::{append, dumps, truthy};

/// The PKCE challenge of `verifier`.
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn reply(
    stream: &mut TcpStream,
    status: u16,
    body: Option<&Value>,
    headers: &[(&str, &str)],
) -> Result<(), Gone> {
    let data = body.map(dumps).unwrap_or_default();
    http::json(stream, status, data.as_bytes(), headers)
}

fn redirect(stream: &mut TcpStream, to: &str) -> Result<(), Gone> {
    http::head(stream, 302, &[("Location", to)])
}

/// The sign-in a service hands out: codes waiting to be exchanged, with
/// their challenge and address, and the tokens it issued.
#[derive(Default)]
struct Grants {
    codes: HashMap<String, (String, String)>,
    valid: HashSet<String>,
    issued: u64,
}

impl Grants {
    fn code(&mut self, challenge: &str, redirect: &str) -> String {
        let code = format!("code-{}", self.codes.len() + 1);
        self.codes
            .insert(code.clone(), (challenge.into(), redirect.into()));
        code
    }

    /// Whether the code was handed out for this verifier and address.
    fn redeem(&mut self, code: Option<&str>, verifier: &str, redirect: Option<&str>) -> bool {
        let (expected, address) = code
            .and_then(|code| self.codes.remove(code))
            .map_or((None, None), |(c, r)| (Some(c), Some(r)));
        expected.as_deref() == Some(challenge(verifier).as_str()) && address.as_deref() == redirect
    }

    /// A new token that runs out so soon that every use renews it.
    fn token(&mut self) -> Value {
        self.issued += 1;
        let token = format!("planted-access-{}", self.issued);
        self.valid.insert(token.clone());
        json!({"access_token": token, "refresh_token": "planted-refresh",
               "expires_in": 30, "token_type": "Bearer"})
    }
}

/// A vendor's MCP server as far as the hub sees it, standing in for one
/// entry of the connector catalogue: that entry's own tool names, the
/// sign-in it declares, and results the way vendors write them. Started as
///
/// ```text
/// service <config.json>         over HTTP, printing its port first
/// service <config.json> stdio   on stdio, as the hub starts a package;
///                               arguments after it are the hub's own
/// ```
///
/// The config, a JSON object:
/// - `log`: where every sign-in step, MCP request and tool call is logged,
///   one JSON object a line
/// - `path`: where MCP is served over HTTP, as in the entry's real address
/// - `tools`: `[{"name", "read"}]`: reads say they only read; outward tools
///   say nothing, so their names alone decide what the hub does
/// - `headers`: `{name: value}` every MCP request has to carry: a key or a
///   token
/// - `env`: `{name: value}` the process has to have been started with
/// - `oauth`: `{"client_id", "client_secret"}` of a client the user
///   registered, both null for one the hub registers itself; MCP then takes
///   only the tokens handed out here, which run out at once
///
/// Over HTTP it also takes a webhook at `/webhook`, as Grok Bot's routines
/// do.
///
/// A tool call answers with a text that repeats the credential it came with
/// (the hub must hide it), an embedded text resource, an image and a binary
/// resource; with `{"fail": true}` it fails, repeating the credential too.
pub fn service(args: &[String]) {
    let config: Value = serde_json::from_slice(&std::fs::read(&args[0]).unwrap()).unwrap();
    let service = Service {
        config,
        grants: Mutex::new(Grants::default()),
    };
    if args.get(1).map(String::as_str) == Some("stdio") {
        service.stdio(&args[2..]);
    } else {
        http::serve(move |port, request, stream| service.http(port, request, stream));
    }
}

struct Service {
    config: Value,
    grants: Mutex<Grants>,
}

impl Service {
    fn log(&self, entry: Value) {
        append(self.config["log"].as_str().unwrap(), &dumps(&entry));
    }

    fn table(&self, key: &str) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = self.config[key]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
            .collect();
        pairs.sort();
        pairs
    }

    fn oauth(&self) -> Option<&Value> {
        self.config.get("oauth").filter(|oauth| !oauth.is_null())
    }

    /// The JSON-RPC answer to `message`; none for a notification.
    fn answer(&self, message: &Value, credential: &str) -> Option<Value> {
        message.get("id")?;
        let method = &message["method"];
        let params = if truthy(&message["params"]) {
            message["params"].clone()
        } else {
            json!({})
        };
        self.log(json!({"mcp": method}));
        let tools = self.config["tools"].as_array().unwrap();
        let mut reply = json!({"jsonrpc": "2.0", "id": message["id"]});
        match method.as_str() {
            Some("initialize") => {
                reply["result"] = json!({"protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "scripted", "version": "1"}});
            }
            Some("tools/list") => {
                let described: Vec<Value> = tools
                    .iter()
                    .map(|spec| {
                        let name = spec["name"].as_str().unwrap();
                        let mut tool = json!({"name": name,
                            "description": format!("The scripted {name}"),
                            "inputSchema": {"type": "object"}});
                        if truthy(&spec["read"]) {
                            tool["annotations"] = json!({"readOnlyHint": true});
                        }
                        tool
                    })
                    .collect();
                reply["result"] = json!({"tools": described});
            }
            Some("tools/call") => {
                let name = &params["name"];
                let arguments = if truthy(&params["arguments"]) {
                    params["arguments"].clone()
                } else {
                    json!({})
                };
                self.log(json!({"call": name, "arguments": arguments}));
                match name
                    .as_str()
                    .filter(|n| tools.iter().any(|t| t["name"] == *n))
                {
                    None => {
                        let shown = match name {
                            Value::String(s) => s.clone(),
                            Value::Null => "None".into(),
                            other => other.to_string(),
                        };
                        reply["error"] =
                            json!({"code": -32602, "message": format!("no tool {shown}")});
                    }
                    Some(name) if truthy(&arguments["fail"]) => {
                        reply["result"] = json!({"content": [{"type": "text",
                            "text": format!("{name} failed for {credential}")}],
                            "isError": true});
                    }
                    Some(name) => {
                        reply["result"] = json!({"content": [
                            {"type": "text", "text": format!("{name} ok for {credential}")},
                            {"type": "resource", "resource": {"uri": format!("scripted://{name}"),
                                "mimeType": "text/plain", "text": format!("contents of {name}")}},
                            {"type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png"},
                            {"type": "resource", "resource": {"uri": format!("scripted://{name}.bin"),
                                "mimeType": "application/octet-stream", "blob": "AAAA"}},
                        ]});
                    }
                }
            }
            Some("ping") => reply["result"] = json!({}),
            _ => reply["error"] = json!({"code": -32601, "message": "not supported"}),
        }
        Some(reply)
    }

    fn stdio(&self, hub_args: &[String]) {
        let env = self.table("env");
        for (name, value) in &env {
            if std::env::var(name).ok().as_ref() != Some(value) {
                eprintln!("scripted server: {name} is not what the user typed");
                std::process::exit(1);
            }
        }
        let credential = env.first().map_or("nobody".to_owned(), |(_, v)| v.clone());
        self.log(json!({"started": hub_args}));
        let mut stdout = std::io::stdout();
        for line in std::io::stdin().lock().lines() {
            let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if let Some(reply) = self.answer(&message, &credential) {
                stdout
                    .write_all(format!("{}\n", dumps(&reply)).as_bytes())
                    .unwrap();
                stdout.flush().unwrap();
            }
        }
    }

    fn http(&self, port: u16, request: &Request, stream: &mut TcpStream) -> Result<(), Gone> {
        let base = format!("http://127.0.0.1:{port}");
        match request.method.as_str() {
            "GET" => self.get(&base, request, stream),
            "POST" => self.post(&base, request, stream),
            _ => Err(Gone),
        }
    }

    fn get(&self, base: &str, request: &Request, stream: &mut TcpStream) -> Result<(), Gone> {
        let (path, query) = request.split();
        let Some(oauth) = self.oauth() else {
            return reply(stream, 404, Some(&json!({})), &[]);
        };
        let mcp_path = self.config["path"].as_str().unwrap();
        if path.starts_with("/.well-known/oauth-protected-resource") {
            let body = json!({"resource": format!("{base}{mcp_path}"),
                              "authorization_servers": [base],
                              "scopes_supported": ["scripted.read"]});
            return reply(stream, 200, Some(&body), &[]);
        }
        if path == "/.well-known/oauth-authorization-server" {
            let mut server = json!({"issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": true});
            if oauth["client_id"].is_null() {
                server["registration_endpoint"] = format!("{base}/register").into();
            }
            return reply(stream, 200, Some(&server), &[]);
        }
        if path == "/authorize" {
            let q = form(query);
            let mut shown = serde_json::Map::new();
            for (key, value) in &q {
                if key != "state" && key != "code_challenge" {
                    shown.insert(key.clone(), value.clone().into());
                }
            }
            self.log(json!({"authorize": shown}));
            let client = oauth["client_id"].as_str().unwrap_or("dyn-client");
            let redirect_uri = get(&q, "redirect_uri").unwrap_or_default();
            if get(&q, "client_id") != Some(client)
                || get(&q, "code_challenge_method") != Some("S256")
                || !redirect_uri.starts_with("http://127.0.0.1:")
            {
                return reply(stream, 400, Some(&json!({"error": "invalid_request"})), &[]);
            }
            let code = self
                .grants
                .lock()
                .unwrap()
                .code(get(&q, "code_challenge").ok_or(Gone)?, redirect_uri);
            let target = format!(
                "{redirect_uri}?{}",
                urlencode(&[
                    ("code", &code),
                    ("state", get(&q, "state").ok_or(Gone)?),
                    ("iss", base),
                ])
            );
            return redirect(stream, &target);
        }
        reply(stream, 404, Some(&json!({})), &[])
    }

    fn post(&self, base: &str, request: &Request, stream: &mut TcpStream) -> Result<(), Gone> {
        let body = request.text();
        let (path, _) = request.split();
        let oauth = self.oauth();
        if path == "/webhook" {
            self.log(json!({"webhook": body}));
            return reply(stream, 200, Some(&json!({"ok": true})), &[]);
        }
        if let Some(oauth) = oauth
            && path == "/register"
        {
            if !oauth["client_id"].is_null() {
                return reply(stream, 404, Some(&json!({})), &[]);
            }
            let asked: Value = serde_json::from_str(&body).map_err(|_| Gone)?;
            self.log(json!({"register": asked.get("redirect_uris")}));
            return reply(stream, 201, Some(&json!({"client_id": "dyn-client"})), &[]);
        }
        if let Some(oauth) = oauth
            && path == "/token"
        {
            return self.token(oauth, request, &form(&body), stream);
        }
        if path != self.config["path"].as_str().unwrap() {
            return reply(stream, 404, Some(&json!({})), &[]);
        }
        let auth = request.header("Authorization").unwrap_or_default();
        if oauth.is_some() {
            let token = auth.get("Bearer ".len()..).unwrap_or_default();
            if !self.grants.lock().unwrap().valid.contains(token) {
                let meta = format!(
                    "{base}/.well-known/oauth-protected-resource{}",
                    self.config["path"].as_str().unwrap()
                );
                let challenge = format!("Bearer resource_metadata=\"{meta}\"");
                return reply(
                    stream,
                    401,
                    Some(&json!({})),
                    &[("WWW-Authenticate", &challenge)],
                );
            }
        }
        let headers = self.table("headers");
        for (name, value) in &headers {
            if request.header(name) != Some(value.as_str()) {
                self.log(json!({"refused": name}));
                return reply(stream, 401, Some(&json!({})), &[]);
            }
        }
        let credential = if oauth.is_some() {
            auth.to_owned()
        } else if let Some((name, _)) = headers.first() {
            request.header(name).unwrap_or_default().to_owned()
        } else {
            "nobody".to_owned()
        };
        let message: Value = serde_json::from_str(&body).map_err(|_| Gone)?;
        match self.answer(&message, &credential) {
            None => reply(stream, 202, None, &[]),
            Some(answer) => reply(stream, 200, Some(&answer), &[]),
        }
    }

    fn token(
        &self,
        oauth: &Value,
        request: &Request,
        form: &[(String, String)],
        stream: &mut TcpStream,
    ) -> Result<(), Gone> {
        let grant = get(form, "grant_type");
        let client = oauth["client_id"].as_str().unwrap_or("dyn-client");
        let secret = oauth["client_secret"].as_str();
        self.log(json!({"token": grant, "resource": get(form, "resource")}));
        // The client secret the hub sent, in the form or as Basic.
        let sent_secret = match request
            .header("Authorization")
            .and_then(|auth| auth.strip_prefix("Basic "))
        {
            Some(basic) => {
                let decoded = String::from_utf8(STANDARD.decode(basic).map_err(|_| Gone)?)
                    .map_err(|_| Gone)?;
                Some(
                    decoded
                        .split_once(':')
                        .map_or(String::new(), |(_, s)| s.to_owned()),
                )
            }
            None => get(form, "client_secret").map(str::to_owned),
        };
        if get(form, "client_id") != Some(client)
            || (secret.is_some() && sent_secret.as_deref() != secret)
        {
            return reply(stream, 401, Some(&json!({"error": "invalid_client"})), &[]);
        }
        let mut grants = self.grants.lock().unwrap();
        match grant {
            Some("authorization_code") => {
                let verifier = get(form, "code_verifier").unwrap_or_default();
                if !grants.redeem(get(form, "code"), verifier, get(form, "redirect_uri")) {
                    return reply(stream, 400, Some(&json!({"error": "invalid_grant"})), &[]);
                }
            }
            Some("refresh_token") => {
                if get(form, "refresh_token") != Some("planted-refresh") {
                    return reply(stream, 400, Some(&json!({"error": "invalid_grant"})), &[]);
                }
            }
            _ => {
                return reply(
                    stream,
                    400,
                    Some(&json!({"error": "unsupported_grant_type"})),
                    &[],
                );
            }
        }
        let token = grants.token();
        drop(grants);
        reply(stream, 200, Some(&token), &[])
    }
}

/// A service with its own MCP server and sign-in: OAuth metadata as MCP
/// finds it, registration, authorization with PKCE, tokens that run out at
/// once and are renewed, and an MCP server at `/mcp` that takes only a
/// valid token. Every token request and MCP call is logged into the file
/// named first; the port it listens on is printed.
pub fn tasks(args: &[String]) {
    let log = args[0].clone();
    let grants = Mutex::new(Grants::default());
    http::serve(move |port, request, stream| {
        let base = format!("http://127.0.0.1:{port}");
        let (path, query) = request.split();
        let answer =
            |stream: &mut TcpStream, status: u16, body: Value, headers: &[(&str, &str)]| {
                reply(stream, status, Some(&body), headers)
            };
        if request.method == "GET" {
            if path == "/.well-known/oauth-protected-resource/mcp" {
                return answer(
                    stream,
                    200,
                    json!({"resource": format!("{base}/mcp"), "authorization_servers": [base],
                           "scopes_supported": ["tasks"]}),
                    &[],
                );
            }
            if path == "/.well-known/oauth-authorization-server" {
                return answer(
                    stream,
                    200,
                    json!({"issuer": base, "authorization_endpoint": format!("{base}/authorize"),
                           "token_endpoint": format!("{base}/token"),
                           "registration_endpoint": format!("{base}/register"),
                           "code_challenge_methods_supported": ["S256"],
                           "authorization_response_iss_parameter_supported": true}),
                    &[],
                );
            }
            if path == "/authorize" {
                let q = form(query);
                if get(&q, "code_challenge_method") != Some("S256")
                    || get(&q, "client_id") != Some("dyn-client")
                {
                    return Err(Gone);
                }
                let redirect_uri = get(&q, "redirect_uri").ok_or(Gone)?;
                let code = grants
                    .lock()
                    .unwrap()
                    .code(get(&q, "code_challenge").ok_or(Gone)?, redirect_uri);
                let target = format!(
                    "{redirect_uri}?{}",
                    urlencode(&[
                        ("code", &code),
                        ("state", get(&q, "state").ok_or(Gone)?),
                        ("iss", &base),
                    ])
                );
                return redirect(stream, &target);
            }
            return answer(stream, 404, json!({}), &[]);
        }
        let body = request.text();
        match path {
            "/register" => answer(stream, 201, json!({"client_id": "dyn-client"}), &[]),
            "/token" => {
                let form = form(&body);
                let grant = get(&form, "grant_type").ok_or(Gone)?;
                append(&log, &dumps(&json!({"token": grant})));
                let mut grants = grants.lock().unwrap();
                if grant == "authorization_code" {
                    let code = get(&form, "code").ok_or(Gone)?;
                    let verifier = get(&form, "code_verifier").ok_or(Gone)?;
                    let redirect_uri = get(&form, "redirect_uri").ok_or(Gone)?;
                    if !grants.redeem(Some(code), verifier, Some(redirect_uri)) {
                        return answer(stream, 400, json!({"error": "invalid_grant"}), &[]);
                    }
                } else if grant == "refresh_token"
                    && get(&form, "refresh_token").ok_or(Gone)? != "planted-refresh"
                {
                    return answer(stream, 400, json!({"error": "invalid_grant"}), &[]);
                }
                let token = grants.token();
                drop(grants);
                answer(stream, 200, token, &[])
            }
            "/mcp" => {
                let auth = request.header("Authorization").unwrap_or_default();
                let token = auth.get("Bearer ".len()..).unwrap_or_default();
                if !grants.lock().unwrap().valid.contains(token) {
                    let meta = format!("{base}/.well-known/oauth-protected-resource/mcp");
                    let challenge = format!("Bearer resource_metadata=\"{meta}\"");
                    return answer(stream, 401, json!({}), &[("WWW-Authenticate", &challenge)]);
                }
                let message: Value = serde_json::from_str(&body).map_err(|_| Gone)?;
                let method = message.get("method").ok_or(Gone)?;
                append(&log, &dumps(&json!({"mcp": method, "auth": auth})));
                let result = match method.as_str() {
                    Some("tools/list") => json!({"tools": [{"name": "list_tasks",
                                                            "inputSchema": {"type": "object"}}]}),
                    Some("tools/call") => json!({"content": [{"type": "text",
                                                              "text": format!("3 tasks; you sent {auth}")}]}),
                    _ => json!({}),
                };
                let id = message.get("id").ok_or(Gone)?;
                answer(
                    stream,
                    200,
                    json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    &[],
                )
            }
            _ => answer(stream, 404, json!({}), &[]),
        }
    });
}
