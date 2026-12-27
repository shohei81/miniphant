use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::agents::named;

fn harness(name: &str, account: AgentAccount) -> Harness {
    let model = |id: &str, efforts: &[&str]| AgentModel {
        id: id.into(),
        title: id.to_uppercase(),
        efforts: efforts.iter().map(|&e| e.into()).collect(),
        ..AgentModel::default()
    };
    Harness {
        name: name.into(),
        title: named(name).unwrap().title.into(),
        installed: true,
        version: None,
        account,
        models: vec![model("big", &["low", "high"]), model("small", &[])],
        default_model: Some("big".into()),
        default_effort: None,
        detail: None,
        why: None,
        steps: Vec::new(),
        resumes: false,
        switches: false,
    }
}

fn signed_in() -> AgentAccount {
    AgentAccount::SignedIn {
        with: String::new(),
    }
}

#[test]
fn only_what_is_listed_is_taken_and_a_refusal_says_what_is() {
    let claude = harness("claude", signed_in());
    let refused = |model, effort| refusal(&claude, model, effort);
    assert_eq!(refused(Some("big"), Some("high")), None);
    assert_eq!(refused(None, Some("low")), None);
    assert_eq!(
        refused(Some("huge"), None),
        Some(Refused(
            Why::NoSuchModel {
                agent: "Claude Code".into(),
                has: vec!["big".into(), "small".into()]
            },
            "Take one of the models of Claude Code, not `huge`. It has big, small.".into()
        ))
    );
    assert_eq!(
        refused(None, Some("max")),
        Some(Refused(
            Why::NoSuchEffort {
                model: "BIG".into(),
                has: vec!["low".into(), "high".into()]
            },
            "Take one of the efforts of BIG, not `max`. It has low, high.".into()
        ))
    );
    assert_eq!(
        refused(Some("small"), Some("low")),
        Some(Refused(
            Why::NoSuchEffort {
                model: "SMALL".into(),
                has: Vec::new()
            },
            "Leave the effort out: SMALL takes none.".into()
        ))
    );
    let unknown = Harness {
        default_model: None,
        ..claude.clone()
    };
    let why = refusal(&unknown, None, Some("low")).unwrap();
    assert!(matches!(why.0, Why::ModelToo { .. }), "{why}");
    let many = (0..20).map(|n| n.to_string()).collect::<Vec<_>>();
    assert!(has(many.iter().map(String::as_str)).ends_with("11 and 8 more."));
}

#[test]
fn grok_is_started_only_when_it_is_surely_signed_in() {
    let refused = |account| refusal(&harness("grok", account), None, None);
    assert_eq!(refused(signed_in()), None);
    let why = |account| refused(account).unwrap().0;
    let agent = || named("grok").unwrap().title.to_owned();
    assert_eq!(
        why(AgentAccount::SignedOut),
        Why::SignedOut { agent: agent() }
    );
    assert_eq!(
        why(AgentAccount::Unknown),
        Why::MaybeSignedOut { agent: agent() }
    );
    let codex = harness("codex", AgentAccount::SignedOut);
    assert_eq!(refusal(&codex, None, None), None);
}

/// A user whose shell is one that finds these programs and nothing else.
fn user(test: &str, programs: &[(&str, &str)]) -> (PathBuf, Offers) {
    let dir = std::env::temp_dir().join(format!("mphd-offers-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).unwrap();
    let write = |path: PathBuf, text: String| {
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    for (name, script) in programs {
        write(dir.join("bin").join(name), format!("#!/bin/sh\n{script}\n"));
    }
    let home = dir.display();
    let shell = write(
        dir.join("sh"),
        format!(
            "#!/bin/sh\necho hello\nHOME={home} PATH={home}/bin:/usr/bin:/bin exec /bin/sh -c \"$4\"\n"
        ),
    );
    let offers = Offers::new(shell.to_str().unwrap().into());
    (dir, offers)
}

async fn until<T>(mut found: impl AsyncFnMut() -> Option<T>) -> T {
    for _ in 0..600 {
        if let Some(found) = found().await {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it never came");
}

#[tokio::test]
async fn an_answer_does_not_wait_for_one_that_hangs() {
    let (dir, offers) = user(
        "hangs",
        &[
            ("omp", "exec sleep 600"),
            (
                "codex",
                "case $1 in --version) echo 1.2;; login) echo Not logged in; exit 1;; esac",
            ),
        ],
    );
    let (harnesses, _, more) = offers.now().await;
    assert_eq!((harnesses.len(), more), (KNOWN.len(), true));
    // What the other one says is there all the same.
    let done = until(async || {
        let (harnesses, _, more) = offers.now().await;
        assert!(more);
        let codex = harnesses.iter().find(|h| h.name == "codex")?;
        (codex.account != AgentAccount::Unknown).then_some(harnesses)
    })
    .await;
    assert_eq!(done.iter().filter(|h| h.installed).count(), 2);
    let codex = done.iter().find(|h| h.name == "codex").unwrap();
    assert_eq!(codex.account, AgentAccount::SignedOut);
    assert_eq!(codex.steps, [SetUpStep::SignIn]);
    let claude = done.iter().find(|h| h.name == "claude").unwrap();
    assert_eq!(claude.steps, [SetUpStep::Install]);
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn one_that_takes_seconds_at_its_first_start_is_heard_all_the_same() {
    const CLAUDE: &str = r#"while [ ! -e "$HOME/looked-into" ]; do sleep 0.05; done
case $1 in
--version) echo '2.1.358 (Claude Code)';;
auth) echo '{"loggedIn":true,"authMethod":"claude.ai","subscriptionType":"max"}';;
-p) cat >/dev/null
echo '{"type":"control_response","response":{"subtype":"success","request_id":"models","response":{"models":[{"value":"default","displayName":"Default"},{"value":"opus","displayName":"Opus 5.6"}]}}}';;
esac"#;
    let (dir, offers) = user("slow", &[("claude", CLAUDE)]);
    let claude = named("claude").unwrap();
    let ask = async || {
        let (harnesses, _, more) = offers.now().await;
        (
            harnesses.into_iter().find(|h| h.name == "claude").unwrap(),
            more,
        )
    };
    // The apps have their answer at once.
    let (unknown, more) = ask().await;
    assert!(more && unknown.installed && unknown.models.is_empty());
    let looks_into = async {
        tokio::time::sleep(Duration::from_secs(4)).await;
        fs::write(dir.join("looked-into"), "").unwrap();
    };
    // And they ask for as long as there is more to come.
    let listed = until(async || {
        let (claude, more) = ask().await;
        (!more).then_some(claude)
    });
    // Whoever starts one meanwhile, waits for the list and no longer.
    let starts = offers.check(claude, Some("opus"), None);
    let (listed, chosen, ()) = tokio::join!(listed, starts, looks_into);
    assert_eq!(chosen.unwrap().model.as_deref(), Some("opus"));
    assert_eq!(listed.version.as_deref(), Some("2.1.358"));
    assert_eq!(listed.models[0].id, "opus");

    // After an update there is what it said before.
    fs::remove_file(dir.join("looked-into")).unwrap();
    offers.ask_again();
    assert_eq!(ask().await, (listed, true));
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn after_a_set_up_the_harnesses_are_asked_again() {
    let (dir, offers) = user("set-up", &[]);
    let grok = named("grok").unwrap();
    let about = async |offers: &Offers| {
        until(async || {
            let (harnesses, _, more) = offers.now().await;
            let grok = harnesses.into_iter().find(|h| h.name == "grok");
            grok.filter(|_| !more)
        })
        .await
    };
    assert!(!about(&offers).await.installed);
    // It ended without the program being there for a new shell.
    drop(offers.setting_up(grok, SetUpStep::Install));
    let missed = about(&offers).await;
    assert!(missed.detail.unwrap().contains("PATH"));

    let program = dir.join("bin/grok");
    let script = "case $1 in whoami) echo '{\"isAuthenticated\":false}';; *) echo You are not authenticated.;; esac";
    fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    drop(offers.setting_up(grok, SetUpStep::Install));
    let there = about(&offers).await;
    assert!(there.installed && there.detail.is_none());
    let why = offers
        .check(grok, None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(why.contains("Grok Build"), "{why}");
    fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn the_environment_is_the_one_of_a_login_shell() {
    // Whatever the profile prints is not taken for it.
    let (dir, offers) = user("env", &[]);
    let env = environment(&offers.0.shell).await;
    let path = env.get("PATH").unwrap();
    assert!(path.starts_with(dir.to_str().unwrap()), "{path}");
    assert!(!environment("/bin/sh").await.path().is_empty());
    fs::remove_dir_all(dir).unwrap();
}
