//! Grok Bot's routine webhook (#72): one tool, `start_routine`, that starts
//! a routine the user set up in Grok Bot, one way.
//!
//! Grok Bot has no API to converse with (`docs/other-bots.md`). What xAI
//! documents for other services is a routine's webhook trigger
//! (<https://docs.grok.com/grok-bot/routine-triggers.md>, "Webhooks"): an
//! HTTP POST to the routine's URL with `Authorization: Bearer <key>` and,
//! optionally, a JSON body, which the bot receives with the routine's
//! instruction. A `200` means the routine accepted the request and a run
//! started, unless the routine narrows its webhook and the request did not
//! match; any other answer means no run started. The run's result stays in
//! Grok Bot's chat, so the tool returns only whether it was delivered.
//!
//! The URL and the key are what the user typed for the connector, kept in
//! the vault (`grok-bot.url`, `grok-bot.key`). Starting a run is an outward
//! action: every call waits for the user, whatever the connector's rules
//! say, except that a rule refusing it refuses it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde_json::{Value, json};

use crate::apps::{App, Fault, Rule, Tool};
use crate::bots::encrypted_or_local;
use crate::problem::redact;
use crate::{Denied, Hub, Verdict};

/// The connector's name in the catalogue.
pub(crate) const NAME: &str = "grok-bot";
/// Its one tool.
const TOOL: &str = "start_routine";
/// The names in the connector's `env` of the vault secrets holding the
/// routine's webhook URL and its key.
const URL_SECRET: &str = "GROK_BOT_URL";
const KEY_SECRET: &str = "GROK_BOT_KEY";
const TIMEOUT: Duration = Duration::from_secs(30);
/// Characters of Grok Bot's refusal kept in the error.
const MAX_ERROR_CHARS: usize = 300;

/// The tools the connector offers.
fn tools() -> Vec<Tool> {
    vec![Tool {
        name: TOOL.to_owned(),
        description: Some(
            "Starts the user's Grok Bot routine through its webhook. Grok Bot does the work \
             on its own and answers in its own chat, not here: this only says whether a run \
             started. The user approves every call."
                .to_owned(),
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "message": {
                    "type": "string",
                    "description": "What the routine is given with its instruction, sent as \
                                    `message` in the request's JSON body.",
                },
            },
        }),
        annotations: json!({"destructiveHint": false, "openWorldHint": true}),
    }]
}

/// The routine's webhook address, which has to be encrypted.
fn webhook(app: &App, vault: &crate::vault::Vault) -> Result<Url> {
    let url = app.secret(URL_SECRET, vault)?;
    if !encrypted_or_local(&url) {
        bail!("the Grok Bot webhook URL has to start with https://");
    }
    Url::parse(url.trim()).context("the Grok Bot webhook URL is not a URL")
}

impl Hub {
    /// The connector's tools, once its URL and key are there. Sends
    /// nothing: a request would start a run.
    pub(crate) fn grok_bot_tools(&self, app: &App) -> Result<Vec<Tool>> {
        let vault = self.vault();
        webhook(app, &vault)?;
        app.secret(KEY_SECRET, &vault)?;
        Ok(tools())
    }

    /// Starts the routine once the user allows it, and says whether Grok
    /// Bot took the request.
    pub(crate) async fn grok_bot_call(
        self: &Arc<Self>,
        bot: Option<&str>,
        app: &App,
        tool: &str,
        arguments: &Value,
    ) -> Result<String> {
        if tool != TOOL {
            bail!("`{NAME}` has no tool `{tool}`; see `mph app tools {NAME}`");
        }
        if app.rule(tool, Some(true)) == Rule::Refuse {
            bail!("`{tool}` is never done for a bot; ask the user to do it themselves");
        }
        let message = match &arguments["message"] {
            Value::Null => None,
            Value::String(message) => Some(message.as_str()),
            _ => bail!("`message` has to be text"),
        };
        let vault = self.vault();
        let url = webhook(app, &vault)?;
        let key = app.secret(KEY_SECRET, &vault)?;
        // The routine shows the key alone and as the whole header.
        let key = key.trim().trim_start_matches("Bearer ").trim();
        let host = url.host_str().unwrap_or_default().to_owned();
        let detail = format!(
            "Start the Grok Bot routine at {host}{}.\n\nIts answer stays in Grok Bot.",
            match message {
                Some(message) => format!(" with the message:\n\n{message}"),
                None => " without a message".to_owned(),
            }
        );
        match self
            .ask(bot, format!("{NAME}: {TOOL}"), detail, Some(host))
            .await
        {
            Verdict::Allowed => {}
            Verdict::Denied => return Err(Denied.into()),
            Verdict::Unanswered => bail!("the user did not answer in time"),
        }
        // The key is for the routine's own address and nobody else.
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut request = http.post(url).bearer_auth(key);
        if let Some(message) = message {
            request = request.json(&json!({ "message": message }));
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(e) => {
                let e = e.without_url().to_string();
                return Err(anyhow::Error::new(Fault::Unreachable)
                    .context(format!("Grok Bot could not be reached: {e}")));
            }
        };
        let status = response.status();
        if status == reqwest::StatusCode::OK {
            return Ok(
                "Grok Bot accepted the request: the routine started a run, unless \
                 its webhook only takes some requests and this one did not match. The \
                 run's answer stays in Grok Bot; nothing comes back here."
                    .to_owned(),
            );
        }
        let said: String = response
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(MAX_ERROR_CHARS)
            .collect();
        let said = redact(said.trim(), Some(key));
        let said = match said.is_empty() {
            true => String::new(),
            false => format!(" ({said})"),
        };
        let why = match status.as_u16() {
            401 | 403 => {
                return Err(anyhow::Error::new(Fault::Unauthorized).context(format!(
                    "Grok Bot did not accept the key: {status}{said}. Copy the routine's \
                     current key into the connector again."
                )));
            }
            404 => "there is no routine at that URL any more",
            429 => "the routine is over its hourly limits",
            _ => "the routine may be paused, or Grok Bot could not take it now",
        };
        bail!("Grok Bot answered {status}{said}: no run started; {why}")
    }
}
