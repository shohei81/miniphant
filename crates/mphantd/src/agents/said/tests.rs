//! Every answer here is one the program gave, with names and keys replaced.

use std::fs;
use std::time::Instant;

use super::*;
use crate::agents::named;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/agents/", $name))
    };
}

fn ids(models: &[AgentModel]) -> Vec<&str> {
    models.iter().map(|model| model.id.as_str()).collect()
}

fn with(account: AgentAccount) -> Option<String> {
    match account {
        AgentAccount::SignedIn { with } => Some(with),
        _ => None,
    }
}

#[test]
fn a_version_is_found_in_what_each_prints() {
    for (said, found) in [
        ("2.1.358 (Claude Code)\n", Some("2.1.358")),
        ("codex-cli 0.178.0\n", Some("0.178.0")),
        ("omp/19.8.14\n", Some("19.8.14")),
        ("1.11.0\n", Some("1.11.0")),
        ("\n  opencode v1.2.3\u{1b}[0m\n", Some("1.2.3")),
        (
            "grok 2.0.25 (d45bc0d81417, public 1.0.116) [unified]",
            Some("2.0.25"),
        ),
        ("no number", None),
    ] {
        assert_eq!(version(said).as_deref(), found, "{said:?}");
    }
}

#[test]
fn claude_says_its_models_and_what_it_uses() {
    let models = claude_models(fixture!("claude-hosted.jsonl").as_bytes()).unwrap();
    // Without the row that means choosing nothing.
    assert_eq!(
        ids(&models.list),
        [
            "opus",
            "claude-opus-5-5",
            "claude-haiku-4-5-20251001",
            "claude-opus-4-6"
        ]
    );
    assert_eq!(models.list[0].title, "Opus 5.6");
    assert_eq!(
        models.list[0].efforts,
        ["low", "medium", "high", "xhigh", "max"]
    );
    assert!(models.list[2].efforts.is_empty());
    assert_eq!(models.default.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(models.default_effort.as_deref(), Some("medium"));
    let called = |name: &str| models.names.iter().any(|(n, id)| n == name && id == "opus");
    assert!(called("claude-opus-5-6") && called("opus 5.6"));
    assert_eq!(claude_name("claude-haiku-4-5-20251001"), "haiku 4.5");
    // An alias is what the list calls the model in use.
    let alias = fixture!("claude-hosted.jsonl").replace(
        r#""applied": {"model": "claude-opus-5-5""#,
        r#""applied": {"model": "claude-opus-5-6""#,
    );
    let models = claude_models(alias.as_bytes()).unwrap();
    assert_eq!(models.default.as_deref(), Some("opus"));
    assert_eq!(claude_models(b"Not logged in"), None);
}

#[test]
fn claudes_catalog_tells_how_much_its_models_take() {
    let config = std::env::temp_dir().join(format!("mphd-catalog-{}", std::process::id()));
    let folder = config.join("cache/model-catalog");
    fs::create_dir_all(&folder).unwrap();
    assert!(claude_catalog(&config.join("none")).is_empty());
    let row = |id: &str, section: &str, most: u64| {
        serde_json::json!({
            "id": id, "section": section, "runtime": { "max_input_tokens": most },
        })
    };
    let rows = [
        row("claude-opus-5-6", "main", 1_000_000),
        row("claude-haiku-4-5-20251001", "main", 200_000),
        row("claude-opus-4-6", "overflow", 1_000_000),
    ];
    let catalog = serde_json::json!({ "version": 2, "catalog": { "config": { "models": rows } } });
    fs::write(folder.join("account.json"), catalog.to_string()).unwrap();
    // Written later, and no catalog, or one without the sizes.
    let badges = r#"{"version":2,"catalog":{"config":{"models":[{"id":"x","section":"main"}]}}}"#;
    for (name, text) in [("badges", badges), ("failed", r#"{"failures":1}"#)] {
        let path = folder.join(format!("account.{name}.json"));
        fs::write(&path, text).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(9);
        fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(later))
            .unwrap();
    }
    let hosted = fixture!("claude-hosted.jsonl").replace(
        r#""claude-opus-5-5", "displayName""#,
        r#""claude-opus-5-5[1m]", "displayName""#,
    );
    let models = claude_models(hosted.as_bytes()).unwrap();
    let windows = claude_windows(&models, &claude_catalog(&config));
    let takes = |model: &str| windows.get(model).copied();
    // As the list calls it, and as the transcript does.
    assert_eq!(takes("opus"), Some(1_000_000));
    assert_eq!(takes("claude-opus-5-6"), Some(1_000_000));
    assert_eq!(takes("claude-haiku-4-5-20251001"), Some(200_000));
    // It takes that only when its name asks for it, as another one's does.
    assert_eq!(takes("claude-opus-4-6"), None);
    assert_eq!(takes("claude-opus-5-5"), Some(1_000_000));
    fs::remove_dir_all(config).unwrap();
}

#[test]
fn claude_tells_the_plan_and_nobodys_name() {
    let status = fixture!("claude-status.json");
    assert_eq!(
        with(claude_account(status.as_bytes())).as_deref(),
        Some("Claude Max")
    );
    let key = r#"{"loggedIn":true,"authMethod":"api_key","apiProvider":"firstParty"}"#;
    assert_eq!(
        with(claude_account(key.as_bytes())).as_deref(),
        Some("API key")
    );
    let out = r#"{"loggedIn":false,"authMethod":"none","apiProvider":"firstParty"}"#;
    assert_eq!(claude_account(out.as_bytes()), AgentAccount::SignedOut);
    // What is no plan is not shown.
    let odd = status.replace("\"max\"", "\"someone@example.com\"");
    assert_eq!(
        with(claude_account(odd.as_bytes())).as_deref(),
        Some("Claude")
    );
    assert_eq!(claude_account(b""), AgentAccount::Unknown);
}

#[test]
fn codex_offers_what_it_lists_in_its_own_order() {
    let models = || codex_models(fixture!("codex-models.json").as_bytes()).unwrap();
    let list = models().list;
    assert_eq!(ids(&list), ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna"]);
    assert_eq!(list[0].title, "GPT-6.3-Astra");
    assert_eq!(list[0].default_effort.as_deref(), Some("low"));
    assert_eq!(list[2].efforts, ["low", "medium", "high", "xhigh", "max"]);

    let unset = codex_default(models(), "");
    assert_eq!(unset.default.as_deref(), Some("gpt-6.3-astra"));
    assert_eq!(unset.default_effort, None);
    // As its rollouts have it, of a model it does not list too.
    assert_eq!(unset.windows["gpt-6.2-sol"], 475_000);
    assert_eq!(unset.windows["gpt-5.6-sol"], 258_400);
    let config = "model = \"gpt-6-luna\"\nmodel_reasoning_effort = \"high\"\n[tui]\n";
    let set = codex_default(models(), config);
    assert_eq!(set.default.as_deref(), Some("gpt-6-luna"));
    assert_eq!(set.default_effort.as_deref(), Some("high"));
    assert_eq!(set.windows.len(), 4);
    let sized = codex_default(models(), "model_context_window = 100000\n");
    assert!(sized.windows.is_empty());
}

#[test]
fn codex_never_shows_a_part_of_the_key() {
    let account = |ok, said: &str| codex_account(ok, said.as_bytes());
    let noise = "WARNING: proceeding, even though we could not create PATH aliases\n";
    assert_eq!(
        with(account(true, &format!("{noise}Logged in using ChatGPT\n"))).as_deref(),
        Some("ChatGPT")
    );
    assert_eq!(
        with(account(true, "API key configured - sk-fake-***00000\n")).as_deref(),
        Some("API key")
    );
    assert_eq!(account(false, "Not logged in\n"), AgentAccount::SignedOut);
    assert_eq!(account(false, "Error: no config"), AgentAccount::Unknown);
}

#[test]
fn omp_lists_the_models_of_its_providers() {
    let listed = || serde_json::from_str(fixture!("omp-models.json")).unwrap();
    let roles = |default: &str| Some(serde_json::json!({ "value": { "default": default } }));
    let level = || Some(serde_json::json!({ "key": "defaultThinkingLevel", "value": "auto" }));

    let set = roles("anthropic/claude-opus-5-6:max");
    let (account, models) = omp_models(listed(), set, level());
    let models = models.unwrap();
    // Not the one that only writes down what is said.
    assert_eq!(with(account).as_deref(), Some("3 providers"));
    assert!(!ids(&models.list).contains(&"local/whisper"));
    let opus = models
        .list
        .iter()
        .find(|m| m.id == "anthropic/claude-opus-5-6");
    assert_eq!(opus.unwrap().title, "Claude Opus 5.6");
    assert_eq!(opus.unwrap().detail.as_deref(), Some("anthropic"));
    assert_eq!(models.default.as_deref(), Some("anthropic/claude-opus-5-6"));
    assert_eq!(models.default_effort.as_deref(), Some("max"));
    // As its status line has it.
    let short = ("Opus 5.6", "anthropic/claude-opus-5-6");
    assert!(
        models
            .names
            .iter()
            .any(|(n, id)| (n.as_str(), id.as_str()) == short)
    );

    let (_, models) = omp_models(listed(), roles("anthropic/claude-opus-5-6"), level());
    let models = models.unwrap();
    assert_eq!(models.default_effort.as_deref(), Some("auto"));
    assert_eq!(models.windows["anthropic/claude-haiku-4-5"], 200_000);
    assert_eq!(models.windows["anthropic/claude-opus-5-6"], 1_000_000);

    let nothing = serde_json::from_str(r#"{"models":[]}"#).unwrap();
    assert_eq!(omp_models(nothing, None, None).0, AgentAccount::SignedOut);
}

#[test]
fn pi_says_what_each_model_can_do_and_lists_those_of_extensions_too() {
    let driven = || Some(fixture!("pi-driven.jsonl").as_bytes().to_vec());
    let listed = || Some(fixture!("pi-models.txt").to_owned());
    let (account, models) = pi_models(driven(), listed(), Value::Null);
    assert_eq!(with(account).as_deref(), Some("3 providers"));
    let models = models.unwrap();
    assert_eq!(
        ids(&models.list),
        [
            "local/scripted",
            "local/thinker",
            "other/thinker",
            "mine/coder"
        ]
    );
    let efforts: Vec<String> = models.list.iter().map(|m| m.efforts.join(" ")).collect();
    assert_eq!(
        efforts,
        [
            "",
            "off minimal low medium high",
            // It always thinks, and more than others.
            "minimal low medium high xhigh",
            "off minimal low medium high",
        ]
    );
    assert_eq!(models.list[2].title, "Other Thinker");
    assert_eq!(models.default.as_deref(), Some("local/thinker"));
    assert_eq!(models.default_effort.as_deref(), Some("low"));
    let short = ("thinker".to_owned(), "other/thinker".to_owned());
    assert!(models.names.contains(&short));
    assert_eq!(models.windows["local/thinker"], 200_000);
    assert_eq!(models.windows["mine/coder"], 128_000);
    assert_eq!(
        (in_short("1M"), in_short("8.2K")),
        (Some(1_000_000), Some(8200))
    );

    // Without its extensions pi begins with another one than it will.
    let set = serde_json::json!({
        "defaultProvider": "mine", "defaultModel": "coder", "defaultThinkingLevel": "high",
    });
    let (_, models) = pi_models(driven(), listed(), set);
    let models = models.unwrap();
    assert_eq!(models.default.as_deref(), Some("mine/coder"));
    assert_eq!(models.default_effort.as_deref(), Some("high"));

    let none = "No models available. Use /login to log into a provider.\n".to_owned();
    let (account, _) = pi_models(None, Some(none), Value::Null);
    assert_eq!(account, AgentAccount::SignedOut);
    assert_eq!(pi_models(None, None, Value::Null).0, AgentAccount::Unknown);
}

#[test]
fn opencode_lists_models_with_their_variants() {
    let Models { list, windows, .. } = opencode_models(fixture!("opencode-models.txt"));
    assert_eq!(windows["anthropic/claude-fable-5"], 1_000_000);
    assert_eq!(windows["openai/gpt-5.2"], 400_000);
    assert_eq!(
        ids(&list),
        [
            "opencode/big-pickle",
            "opencode/deepseek-v4.1-flash-free",
            "anthropic/claude-fable-5",
            "openai/gpt-5.2"
        ]
    );
    assert_eq!(list[0].title, "Big Pickle");
    assert!(list[0].efforts.is_empty());
    assert_eq!(list[1].efforts, ["low", "high", "max"]);
    assert_eq!(list[3].efforts, ["none", "low", "medium", "high", "xhigh"]);

    let account = |list: &[AgentModel], auth| with(opencode_account(list, auth));
    let auth = r#"{"opencode":{"type":"api","key":"sk-fake"}}"#;
    assert_eq!(account(&list, Some(auth)).as_deref(), Some("3 providers"));
    assert_eq!(account(&list, None).as_deref(), Some("2 providers"));
    assert_eq!(
        account(&list[..2], Some("{}")).as_deref(),
        Some("free models")
    );
    assert_eq!(opencode_account(&[], None), AgentAccount::SignedOut);
}

#[test]
fn opencode_uses_what_is_set_else_what_was_used_last() {
    let list = opencode_models(fixture!("opencode-models.txt")).list;
    let state = r#"{"recent":[{"providerID":"gone","modelID":"x"},
        {"providerID":"openai","modelID":"gpt-5.2"}]}"#;
    let default = |configs: &[&str], state| {
        let configs: Vec<String> = configs.iter().map(|&c| c.to_owned()).collect();
        opencode_default(&list, &configs, state)
    };
    assert_eq!(
        default(&["{}"], Some(state)).as_deref(),
        Some("openai/gpt-5.2")
    );
    let written = r#"{
        // mine, see https://example.com
        "model": "anthropic/claude-fable-5", /* the best */
        "url": "http://a//b",
    }"#;
    assert_eq!(
        default(&[written, "{}"], Some(state)).as_deref(),
        Some("anthropic/claude-fable-5")
    );
    assert_eq!(default(&[], None), None);
}

#[test]
fn grok_signed_out_offers_nothing_and_with_a_key_only_what_has_one() {
    let who = |yes: bool| Some(serde_json::json!({ "isAuthenticated": yes }));
    let out = "You are not authenticated.\n\nDefault model: default\n\nAvailable models:\n  * default (default)\n";
    assert_eq!(
        grok_models(Some(out), who(false), ""),
        (AgentAccount::SignedOut, None)
    );

    let config = r#"
[models]
default = "mine"
default_reasoning_effort = "high"
[model.mine]
name = "My Model"
api_key = "sk-fake"
context_window = 128000
reasoning_efforts = [{ value = "low" }, "high"]
[model.other]
model = "x"
"#;
    let listed = |first: &str| {
        format!(
            "{first}\n\nDefault model: mine\n\nAvailable models:\n  * mine (default)\n  - other\n"
        )
    };
    let own = listed("Model 'mine' is using its own API key.");
    let (account, models) = grok_models(Some(&own), who(false), config);
    let models = models.unwrap();
    assert_eq!(with(account).as_deref(), Some("API key"));
    assert_eq!(ids(&models.list), ["mine"]);
    assert_eq!(models.list[0].title, "My Model");
    assert_eq!(models.list[0].efforts, ["low", "high"]);
    assert_eq!(models.default_effort.as_deref(), Some("high"));

    let key = listed("You are using XAI_API_KEY.");
    let (_, models) = grok_models(Some(&key), who(false), config);
    let models = models.unwrap();
    assert_eq!(ids(&models.list), ["mine", "other"]);
    assert_eq!(models.windows.get("mine"), Some(&128_000));
    assert_eq!(models.windows.get("other"), None);
    assert_eq!(grok_models(None, who(false), "").0, AgentAccount::Unknown);
}

#[test]
fn the_environment_is_read_whole() {
    let env = Env::read(b"PATH=/a:/b\0TWO=1\n2=3\0EMPTY=\0odd\0");
    assert_eq!(env.path(), "/a:/b");
    assert_eq!(env.get("TWO"), Some("1\n2=3"));
    assert_eq!((env.get("EMPTY"), env.get("odd")), (None, None));
}

#[test]
fn opencode_goes_on_with_the_effort_it_used_last() {
    let dir = std::env::temp_dir().join(format!("mphd-said-used-{}", std::process::id()));
    fs::create_dir_all(dir.join("opencode")).unwrap();
    let used = r#"{"recent":[],"variant":{"a/b":"high","a/c":"default"}}"#;
    fs::write(dir.join("opencode/model.json"), used).unwrap();
    let env = Env::read(format!("XDG_STATE_HOME={}", dir.display()).as_bytes());
    assert_eq!(opencode_effort(&env, "a/b").as_deref(), Some("high"));
    assert_eq!(opencode_effort(&env, "a/c"), None);
    assert_eq!(opencode_effort(&env, "a/d"), None);
    fs::remove_dir_all(dir).unwrap();
}

/// A program of this name in a folder of its own.
fn stand_in(test: &str, name: &str, script: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mphd-said-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    crate::program::write(&path, format!("#!/bin/sh\n{script}\n"));
    path
}

#[test]
fn antigravity_lists_a_model_once_for_each_effort() {
    let listed = "Fetching available models...\n\
        gemini-4-neon-high\tGemini 4 Neon (High)\n\
        gemini-4-neon-xhigh\tGemini 4 Neon (XHigh)\n\
        gemini-4-neon-low\tGemini 4 Neon (Low)\n\
        other-model-thinking\tOther Model (Thinking)\n\
        plain\tPlain\n";
    let models = agy_models(listed, Some("Gemini 4 Neon (Low)")).unwrap();
    let told: Vec<_> = models
        .list
        .iter()
        .map(|model| (&*model.id, &*model.title, model.efforts.join(" ")))
        .collect();
    assert_eq!(
        told,
        [
            (
                "gemini-4-neon",
                "Gemini 4 Neon",
                "low high xhigh".to_owned()
            ),
            (
                "other-model-thinking",
                "Other Model (Thinking)",
                String::new()
            ),
            ("plain", "Plain", String::new()),
        ]
    );
    assert_eq!(models.default.as_deref(), Some("gemini-4-neon"));
    assert_eq!(models.default_effort.as_deref(), Some("low"));
    let slug = ("gemini-4-neon-xhigh".to_owned(), "gemini-4-neon".to_owned());
    assert!(models.names.contains(&slug));
    assert_eq!(agy_models(listed, None).unwrap().default, None);
    assert_eq!(agy_models("Fetching available models...\n", None), None);
}

#[test]
fn antigravity_says_whether_it_is_signed_in_and_not_as_whom() {
    let with = |said: &str| agy_account(true, said.as_bytes());
    assert_eq!(
        with("Signed in via Gemini API key (GEMINI_API_KEY).\n"),
        signed_in("API key")
    );
    assert_eq!(with("Signed in as me@example.com\n"), signed_in("Google"));
    let refused = |said: &str| agy_account(false, said.as_bytes());
    assert_eq!(
        refused("Error: not signed in; run 'agy login' to sign in\n"),
        AgentAccount::SignedOut
    );
    assert_eq!(refused("Error: no network\n"), AgentAccount::Unknown);
}

#[tokio::test]
async fn a_command_that_hangs_takes_nothing_else_with_it() {
    let program = stand_in(
        "hangs",
        "codex",
        "case $1 in --version) echo codex-cli 1.2.3;; login) sleep 60 & echo $! >\"$0.pid\"; wait;; *) exit 1;; esac",
    );
    let env = Env::own();
    // The first run of a new program is a slow one on macOS.
    let asked = |limit| Asked {
        program: &program,
        env: &env,
        limit: Duration::from_secs(limit),
    };
    assert_eq!(asked(20).version().await.as_deref(), Some("1.2.3"));
    let started = Instant::now();
    let said = asked(5).ask(named("codex").unwrap()).await;
    assert!(started.elapsed() < Duration::from_secs(40));
    assert_eq!(said.version.as_deref(), Some("1.2.3"));
    assert_eq!(said.account, AgentAccount::Unknown);
    // What it had started is gone too.
    let child = fs::read_to_string(program.with_extension("pid")).unwrap();
    let child: i32 = child.trim().parse().unwrap();
    let gone = (0..1500).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        // SAFETY: only asks whether it is there.
        unsafe { libc::kill(child, 0) != 0 }
    });
    assert!(gone);
    fs::remove_dir_all(program.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn the_second_opencode_is_not_asked_for_models() {
    let program = stand_in(
        "second",
        "opencode",
        "case $1 in --version) echo 2.6.7;; *) touch \"$0.asked\";; esac",
    );
    let env = Env::own();
    let asked = Asked {
        program: &program,
        env: &env,
        limit: Duration::from_secs(20),
    };
    let said = asked.ask(named("opencode").unwrap()).await;
    let models = said.models.unwrap();
    assert!(models.list.is_empty() && models.detail.unwrap().contains("opencode 1"));
    assert!(!program.with_extension("asked").exists());
    fs::remove_dir_all(program.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn a_harness_that_an_update_is_writing_is_there() {
    let program = stand_in("updates", "codex", "echo codex-cli 1.2.3");
    let env = Env::own();
    let asked = Asked {
        program: &program,
        env: &env,
        limit: Duration::from_secs(20),
    };
    let update = fs::OpenOptions::new().append(true).open(&program).unwrap();
    let writes = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        drop(update);
    };
    let (version, ()) = tokio::join!(asked.version(), writes);
    assert_eq!(version.as_deref(), Some("1.2.3"));
    fs::remove_dir_all(program.parent().unwrap()).unwrap();
}
