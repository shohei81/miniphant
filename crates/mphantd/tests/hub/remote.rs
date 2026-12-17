//! A remote agent (#72): OpenAI's Agents API, with a scripted server
//! (`fixtures/agents.py`) in its place. The conformance suite runs it
//! through the cases every engine goes through; these are what only a
//! remote agent does.

use super::*;

/// The scripted Agents API; see the file.
const FAKE_AGENTS: &str = include_str!("../fixtures/agents.py");

/// Starts the scripted Agents API, which logs what it receives to
/// `agents.log`, and creates the bot `pal` on it with `settings` (its
/// `model` or `agent_id`), its key in the vault. The server stops when
/// the returned child drops.
pub(super) async fn create_agents_bot(
    client: &Client,
    home: &Path,
    settings: &str,
) -> tokio::process::Child {
    std::fs::write(home.join("fake_agents.py"), FAKE_AGENTS).unwrap();
    let mut server = tokio::process::Command::new("python3")
        .arg(home.join("fake_agents.py"))
        .arg(home.join("agents.log"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut stdout = BufReader::new(server.stdout.take().unwrap());
    timeout(WAIT, stdout.read_line(&mut port))
        .await
        .unwrap()
        .unwrap();
    let created = client
        .call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let manifest = format!(
        "title = \"Pal\"\nengine = \"openai-agents\"\n{settings}\nbase_url = \"http://127.0.0.1:{}/v1\"\n",
        port.trim()
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();
    let vault = Vault {
        home: home.to_owned(),
        backend: Backend::File,
    };
    vault.set("openai-agents", "ok-key").unwrap();
    server
}

/// The requests the scripted Agents API received.
pub(super) fn agents_log(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("agents.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The sessions the hub created, by their requests.
pub(super) fn created(home: &Path) -> Vec<Value> {
    agents_log(home)
        .into_iter()
        .filter(|r| r["method"] == "POST" && r["path"] == "/v1/agents/sessions")
        .collect()
}

/// The texts of a session's input, as the hub gave them.
pub(super) fn input_texts(input: &Value) -> Vec<String> {
    input[0]["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| {
            assert_eq!(part["type"], "input_text");
            part["text"].as_str().unwrap().to_owned()
        })
        .collect()
}

fn bot_session(home: &Path) -> String {
    std::fs::read_to_string(home.join("bots/pal/session")).unwrap()
}

#[tokio::test]
async fn a_saved_agent_keeps_its_tools_and_asks_through_the_user() {
    let home = Home::new("remote-saved");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _server = create_agents_bot(&client, &home.0, "agent_id = \"agt_123\"").await;
    let deployed = || home.0.join("deployed").exists();

    client.call(say("deploy it")).await.unwrap();
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "deployer: deploy");
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.destination.as_deref(), Some("deployer"));
    assert!(
        approval.detail.contains("Deploy to production?") && approval.detail.contains("prod"),
        "{}",
        approval.detail
    );
    assert!(!deployed(), "it acted before the user decided");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    client.call(deny).await.unwrap();
    // The agent's own step shows as the user's decision, not as failed
    // (what the user said was seen while waiting for the approval).
    assert_eq!(
        bot_says(&mut seen).await,
        ["Action: You denied deployer: deploy", "Not deployed."]
    );
    assert!(!deployed());
    let answered = agents_log(&home.0)
        .into_iter()
        .find(|r| r["path"] == "/v1/agents/sessions/sess_1/events" && r["method"] == "POST")
        .unwrap();
    let answer = &answered["body"]["events"][0];
    assert_eq!(
        answer["type"],
        "agent.session.input.mcp_approval_request_result"
    );
    assert!(answer["request_id"].as_str().unwrap().starts_with("apr_"));
    assert_eq!(
        answer["response"],
        json!({"type": "mcp_tool_call", "decision": "deny"})
    );

    // The saved agent was named, not replaced: no tools of the hub's, and
    // no environment to run commands or keep files in.
    let session = &created(&home.0)[0]["body"];
    assert_eq!(session["agent_id"], "agt_123");
    assert!(session.get("agent").is_none(), "{session}");
    assert_eq!(session["environment"], json!({"type": "none"}));
    assert_eq!(session["stream"], true);
    let who = &input_texts(&session["input"])[0];
    assert!(who.contains("Miniphant gives you none"), "{who}");

    client.call(say("deploy it again")).await.unwrap();
    let approval = waiting_approval(&mut seen).await;
    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    client.call(allow).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        ["Action: deployer: deploy", "Deployed."]
    );
    assert!(deployed());
    assert_eq!(created(&home.0).len(), 1, "the session was continued");
    for request in agents_log(&home.0) {
        assert_eq!(request["auth"], "Bearer ok-key", "{request}");
        assert_eq!(request["beta"], "agents=v1", "{request}");
    }
}

#[tokio::test]
async fn a_session_the_agent_lost_is_replaced_and_told_the_conversation() {
    let home = Home::new("remote-lost");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _server = create_agents_bot(&client, &home.0, "model = \"gpt-6-astra\"").await;

    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    assert_eq!(bot_session(&home.0), "sess_1");

    // The vendor no longer has it.
    std::fs::write(home.0.join("bots/pal/session"), "sess_404").unwrap();
    client.call(say("and now?")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: and now?", "Hi there"]);
    let sessions = created(&home.0);
    assert_eq!(sessions.len(), 2);
    let told = input_texts(&sessions[1]["body"]["input"]);
    assert!(told[0].starts_with("# Pal"), "{told:?}");
    assert!(told[1].contains("User: hello\n"), "{told:?}");
    assert!(told[1].ends_with("\n)\n\nand now?"), "{told:?}");
    assert_ne!(bot_session(&home.0), "sess_404");

    // A key the API refuses is said as such, without the key.
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("openai-agents", "sk-wrong-5e1f").unwrap();
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::KeyRefused);
    let detail = details(&client, None).await;
    assert!(detail.contains("401"), "{detail}");
    assert!(!detail.contains("sk-wrong-5e1f"), "{detail}");
}
