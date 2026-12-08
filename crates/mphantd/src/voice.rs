//! Voice calls: speech to text and text to speech through any provider that
//! follows OpenAI's audio API, chosen in `<home>/voice.toml`:
//!
//! ```toml
//! [listen]
//! engine = "openai"
//! model = "gpt-4o-mini-transcribe"
//! language = "ja"            # optional
//!
//! [speak]
//! engine = "openai"
//! model = "gpt-4o-mini-tts"
//! voice = "alloy"
//! ```
//!
//! A section left out means the device does that part itself. A provider not
//! known by name takes `base_url` and, if it needs one, `key` (the name of a
//! vault secret), like a bot's engine.
//!
//! The hub makes the calls, so keys stay in its vault and a phone only ever
//! talks to the hub.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_protocol::{Listener, MAX_AUDIO_BYTES, MAX_SPOKEN_CHARS, Speaker, VoiceSettings};
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::vault::Vault;
use crate::{bots, store};

const TIMEOUT: Duration = Duration::from_secs(60);
/// Speech larger than this would not fit in one message to the client.
const MAX_SPEECH_BYTES: usize = 720_000;
/// Recording formats and what a provider is told they are.
const FORMATS: &[(&str, &str)] = &[
    ("m4a", "audio/mp4"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("webm", "audio/webm"),
    ("ogg", "audio/ogg"),
    ("flac", "audio/flac"),
];

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    listen: Option<Section>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    speak: Option<Section>,
}

#[derive(Serialize, Deserialize)]
struct Section {
    engine: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}

impl Section {
    /// Where to call and with which key.
    fn provider(&self, vault: &Vault) -> Result<(String, Option<String>)> {
        let (base_url, key) = bots::provider(&self.engine, self.base_url.as_deref(), self.key.as_deref())?
            .with_context(|| format!("unknown voice provider `{}`", self.engine))?;
        let key = match key {
            Some(name) => Some(vault.get(&name).with_context(|| {
                format!("the API key is missing; store it with `mphantd vault set {name}`")
            })?),
            None => None,
        };
        Ok((base_url, key))
    }

    /// Fails unless the section names a provider and a model.
    fn check(&self) -> Result<()> {
        if self.model.trim().is_empty() {
            bail!("a voice provider needs a model");
        }
        bots::provider(&self.engine, self.base_url.as_deref(), self.key.as_deref())?
            .with_context(|| format!("unknown voice provider `{}`", self.engine))?;
        Ok(())
    }
}

fn path(home: &Path) -> PathBuf {
    home.join("voice.toml")
}

fn load(home: &Path) -> Result<File> {
    let path = path(home);
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(File::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

pub fn settings(home: &Path) -> Result<VoiceSettings> {
    let file = load(home)?;
    Ok(VoiceSettings {
        listen: file.listen.map(|s| Listener {
            engine: s.engine,
            model: s.model,
            language: s.language,
        }),
        speak: file.speak.map(|s| Speaker {
            engine: s.engine,
            model: s.model,
            voice: s.voice.unwrap_or_default(),
        }),
    })
}

/// Replaces the settings. A hand-written address and key stay with a
/// section while its provider's name does.
pub fn set(home: &Path, voice: VoiceSettings) -> Result<()> {
    let old = load(home)?;
    let keep = |old: Option<Section>, engine: &str| match old {
        Some(old) if old.engine == engine => (old.base_url, old.key),
        _ => (None, None),
    };
    let listen = voice.listen.map(|l| {
        let (base_url, key) = keep(old.listen, &l.engine);
        Section {
            engine: l.engine.trim().to_owned(),
            model: l.model.trim().to_owned(),
            language: l.language.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()),
            voice: None,
            base_url,
            key,
        }
    });
    let speak = voice.speak.map(|s| {
        let (base_url, key) = keep(old.speak, &s.engine);
        Section {
            engine: s.engine.trim().to_owned(),
            model: s.model.trim().to_owned(),
            language: None,
            voice: Some(s.voice.trim().to_owned()),
            base_url,
            key,
        }
    });
    for section in listen.iter().chain(&speak) {
        section.check()?;
    }
    if speak.as_ref().is_some_and(|s| s.voice.as_deref() == Some("")) {
        bail!("a speaking voice needs a name, e.g. `alloy`");
    }
    let file = File { listen, speak };
    store::write_private(&path(home), toml::to_string(&file)?.as_bytes())
}

/// What a provider said went wrong, as far as it can be read.
async fn refusal(response: reqwest::Response) -> anyhow::Error {
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(300).collect());
    anyhow::anyhow!("the provider answered {status}: {message}")
}

/// Turns a recording into text.
pub async fn transcribe(
    http: &reqwest::Client,
    home: &Path,
    vault: &Vault,
    audio: Vec<u8>,
    format: &str,
) -> Result<String> {
    let listener = load(home)?
        .listen
        .context("this hub has no listener; the device has to listen itself")?;
    let Some((_, mime)) = FORMATS.iter().find(|(known, _)| *known == format) else {
        let known: Vec<&str> = FORMATS.iter().map(|f| f.0).collect();
        bail!("recordings can be {}", known.join(", "));
    };
    if audio.is_empty() || audio.len() > MAX_AUDIO_BYTES {
        bail!("a recording has 1 to {MAX_AUDIO_BYTES} bytes");
    }
    let (base_url, key) = listener.provider(vault)?;
    let file = Part::bytes(audio)
        .file_name(format!("speech.{format}"))
        .mime_str(mime)?;
    let mut form = Form::new()
        .part("file", file)
        .text("model", listener.model)
        .text("response_format", "json");
    if let Some(language) = listener.language {
        form = form.text("language", language);
    }
    let url = format!("{base_url}/audio/transcriptions");
    let mut request = http.post(&url).multipart(form).timeout(TIMEOUT);
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("cannot reach {url}"))?;
    if !response.status().is_success() {
        return Err(refusal(response).await);
    }
    let reply: Value = response.json().await.context("the provider's answer is not JSON")?;
    let text = reply["text"]
        .as_str()
        .context("the provider returned no text")?;
    Ok(text.trim().to_owned())
}

/// Turns text into speech. Returns the audio and its format.
pub async fn speak(
    http: &reqwest::Client,
    home: &Path,
    vault: &Vault,
    text: &str,
) -> Result<(Vec<u8>, String)> {
    let speaker = load(home)?
        .speak
        .context("this hub has no speaker; the device has to speak itself")?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_SPOKEN_CHARS {
        bail!("speech has 1 to {MAX_SPOKEN_CHARS} characters at a time");
    }
    let (base_url, key) = speaker.provider(vault)?;
    let body = json!({
        "model": speaker.model,
        "voice": speaker.voice,
        "input": text,
        "response_format": "mp3",
    });
    let url = format!("{base_url}/audio/speech");
    let mut request = http.post(&url).json(&body).timeout(TIMEOUT);
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let mut response = request
        .send()
        .await
        .with_context(|| format!("cannot reach {url}"))?;
    if !response.status().is_success() {
        return Err(refusal(response).await);
    }
    // Most providers honour the format asked for; the header tells when one
    // did not.
    let format = match response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or(v).trim().to_owned())
        .as_deref()
    {
        Some("audio/wav" | "audio/x-wav" | "audio/wave") => "wav",
        Some("audio/aac") => "aac",
        Some("audio/ogg" | "audio/opus") => "ogg",
        Some("audio/flac") => "flac",
        _ => "mp3",
    };
    let mut audio = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if audio.len() + chunk.len() > MAX_SPEECH_BYTES {
            bail!("the speech is too long to send at once; speak less text at a time");
        }
        audio.extend_from_slice(&chunk);
    }
    if audio.is_empty() {
        bail!("the provider returned no audio");
    }
    Ok((audio, format.to_owned()))
}
