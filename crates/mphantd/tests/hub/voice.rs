//! Voice calls with a bot.

use super::*;

/// A speech-to-speech provider speaking the Realtime protocol. It records
/// what it is sent and plays a scripted call: audio that reads "hello" is
/// answered with speech and a call to `remember`, "work" with a call to
/// `work`, "oops" with an error, and "bye" by hanging up.
async fn start_voice_provider(log: Arc<std::sync::Mutex<Vec<Value>>>) -> u16 {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let log = log.clone();
            tokio::spawn(async move {
                let note = |entry: Value| log.lock().unwrap().push(entry);
                let dialled = |request: &Request, response: Response| {
                    let key = request
                        .headers()
                        .get("authorization")
                        .and_then(|v| v.to_str().ok());
                    note(json!({"dialled": request.uri().to_string(), "auth": key}));
                    Ok(response)
                };
                let mut socket = tokio_tungstenite::accept_hdr_async(stream, dialled)
                    .await
                    .unwrap();
                let event = |body: Value| Message::text(body.to_string());
                let speech = |bytes: &str| BASE64.encode(bytes);
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    let said = match message["type"].as_str().unwrap() {
                        "input_audio_buffer.append" => {
                            let audio = BASE64.decode(message["audio"].as_str().unwrap()).unwrap();
                            String::from_utf8(audio).unwrap()
                        }
                        kind => {
                            note(message.clone());
                            kind.to_owned()
                        }
                    };
                    let answers = match said.as_str() {
                        "hello" => vec![
                            json!({"type": "input_audio_buffer.speech_started"}),
                            json!({"type": "conversation.item.input_audio_transcription.completed",
                                   "transcript": "what do I like"}),
                            json!({"type": "response.output_audio_transcript.delta", "delta": "You like "}),
                            json!({"type": "response.output_audio.delta", "delta": speech("VOICE1")}),
                            json!({"type": "response.function_call_arguments.done", "call_id": "c1",
                                   "name": "remember", "arguments": "{\"fact\": \"likes hojicha\"}"}),
                        ],
                        "response.create" => vec![
                            json!({"type": "response.output_audio_transcript.delta", "delta": "tea."}),
                            json!({"type": "response.output_audio.delta", "delta": speech("VOICE2")}),
                            json!({"type": "response.output_audio_transcript.done", "transcript": "You like tea."}),
                        ],
                        "work" => vec![
                            json!({"type": "response.function_call_arguments.done", "call_id": "c2",
                                   "name": "work", "arguments": "{\"task\": \"say hi\"}"}),
                        ],
                        "oops" => vec![
                            json!({"type": "error", "error": {"code": "rate_limit_exceeded",
                                   "message": "slow down, sk-voice"}}),
                        ],
                        "bye" => {
                            let _ = socket.close(None).await;
                            break;
                        }
                        _ => vec![],
                    };
                    for answer in answers {
                        socket.send(event(answer)).await.unwrap();
                    }
                }
            });
        }
    });
    port
}

/// The next `count` finished chat messages, as `bot_says` writes them.
async fn chat_lines(seen: &mut mpsc::UnboundedReceiver<Seen>, count: usize) -> Vec<String> {
    let mut lines = Vec::new();
    while lines.len() < count {
        if let Seen::Chat(_, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && message.done
        {
            lines.push(match message.role {
                Role::Bot => message.text,
                role => format!("{role:?}: {}", message.text),
            });
        }
    }
    lines
}

#[tokio::test]
async fn voice_call_connects_the_device_to_a_speech_model_that_acts_as_the_bot() {
    use mphant_protocol::VoiceSettings;

    let home = Home::new("call");
    let (client, mut seen) = observed(&home.0, "phone", true).await;
    create_fake_bot(&client, &home.0).await;
    let start = || Command::StartCall { bot: "pal".into() };
    let voice = |engine: &str| VoiceSettings {
        engine: engine.into(),
        model: "voice-model".into(),
        voice: "marin".into(),
    };

    // No model, no call; and only providers with such a model can be chosen.
    let unset = refusal(&client, start()).await;
    assert!(
        unset.starts_with("no voice model is chosen for this machine"),
        "{unset}"
    );
    let wrong = refusal(
        &client,
        Command::SetVoice {
            voice: Some(voice("groq")),
        },
    )
    .await;
    assert!(
        wrong.starts_with("`groq` has no voice model known here"),
        "{wrong}"
    );
    let chosen = client
        .call(Command::SetVoice {
            voice: Some(voice("openai")),
        })
        .await
        .unwrap();
    assert!(matches!(chosen, ServerMessage::Done { .. }), "{chosen:?}");
    let ServerMessage::Voice { voice: saved, .. } = client.call(Command::Voice).await.unwrap()
    else {
        panic!("the voice settings were not returned");
    };
    assert_eq!(saved, Some(voice("openai")));
    // Without the provider's key nothing is dialled. The caller is told in
    // plain words, and the chat has the same with the key to add.
    let keyless = refusal(&client, start()).await;
    assert_eq!(
        keyless,
        "There is no key for OpenAI yet. Add your OpenAI key, then try again."
    );
    let (message, problem) = last_problem(&client).await;
    assert_eq!(message.text, keyless);
    let add_key = Problem {
        kind: ProblemKind::KeyMissing,
        retry: false,
        fix: Some(Fix::AddKey),
        secret: Some("openai".into()),
        voice: true,
    };
    assert_eq!(problem, add_key);
    // A call ended no message, so there is nothing to send again.
    let again = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    let nothing = refusal(&client, again).await;
    assert!(
        nothing.starts_with("that problem did not end a message"),
        "{nothing}"
    );

    // A provider of the user's own, as `voice.toml` allows.
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = start_voice_provider(log.clone()).await;
    let config = format!(
        "engine = \"mine\"\nmodel = \"voice-model\"\nvoice = \"marin\"\ntranscribe = \"stt-test\"\n\
         base_url = \"http://127.0.0.1:{port}/v1\"\nkey = \"voice-key\"\n"
    );
    std::fs::write(home.0.join("voice.toml"), config).unwrap();
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("voice-key", "sk-voice").unwrap();

    // The bot's engine has its own memory of the chat before the call.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    assert!(matches!(
        client.call(start()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    client.send_audio(b"hello".to_vec());

    // The user cut in, was written down, and the model answered in its own
    // voice, using one of the bot's tools on the way.
    wait_for(&mut seen, |s| matches!(s, Seen::CallInterrupted)).await;
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::CallAudio(audio) if audio == b"VOICE1"),
    )
    .await;
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::CallAudio(audio) if audio == b"VOICE2"),
    )
    .await;
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- likes hojicha\n");
    let kept: Vec<String> = history(&client)
        .await
        .into_iter()
        .map(|m| match m.role {
            Role::Bot => m.text,
            role => format!("{role:?}: {}", m.text),
        })
        .collect();
    assert_eq!(
        kept[kept.len() - 4..],
        [
            "User: what do I like",
            "You like ",
            "Action: Remember a fact",
            "tea."
        ]
    );

    // The session was set up as the bot, with its tools and one that reaches
    // its engine, and the key went only to the provider.
    {
        let log = log.lock().unwrap();
        assert_eq!(
            log[0],
            json!({"dialled": "/v1/realtime?model=voice-model", "auth": "Bearer sk-voice"})
        );
        let session = &log[1]["session"];
        assert_eq!(
            (&log[1]["type"], &session["type"]),
            (&json!("session.update"), &json!("realtime"))
        );
        let told = session["instructions"].as_str().unwrap();
        assert!(
            told.contains("# Pal") && told.contains("This is a voice call"),
            "{told}"
        );
        assert_eq!(session["audio"]["output"]["voice"], "marin");
        assert_eq!(
            session["audio"]["input"]["format"],
            json!({"type": "audio/pcm", "rate": 24000})
        );
        let offered: Vec<&str> = session["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| {
                assert_eq!(tool["type"], "function");
                tool["name"].as_str().unwrap()
            })
            .collect();
        assert!(
            offered.contains(&"remember") && offered.last() == Some(&"work"),
            "{offered:?}"
        );
        assert_eq!(
            log[2]["session"]["audio"]["input"]["transcription"]["model"],
            "stt-test"
        );
        let result =
            json!({"type": "function_call_output", "call_id": "c1", "output": "Remembered."});
        assert_eq!(log[3]["item"], result);
        assert_eq!(log[4]["type"], "response.create");
    }

    // Real work goes to the bot's engine, which is told what was said on the
    // call it did not hear, and its answer goes back to the model.
    client.send_audio(b"work".to_vec());
    let worked = chat_lines(&mut seen, 4).await;
    assert_eq!(
        worked,
        [
            "Action: From the call: say hi",
            "Hello there",
            "Action: look around",
            "You said: say hi"
        ]
        .map(|line| line.replace("You said: say hi", &worked[3]))
    );
    let prompt = agent_log(&home.0).pop().unwrap().pop().unwrap();
    assert!(
        prompt.contains("User: what do I like\nYou: You like tea."),
        "{prompt}"
    );
    assert!(prompt.ends_with("\n\nsay hi"), "{prompt}");
    let deadline = tokio::time::Instant::now() + WAIT;
    let handed_back = loop {
        let found = log
            .lock()
            .unwrap()
            .iter()
            .find(|e| e["item"]["call_id"] == "c2")
            .cloned();
        match found {
            Some(entry) => break entry,
            None => assert!(
                tokio::time::Instant::now() < deadline,
                "the result never went back"
            ),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let output = handed_back["item"]["output"].as_str().unwrap();
    assert!(output.starts_with("Hello thereYou said: "), "{output}");

    // What the provider reports during a call is told the same plain way,
    // without the key it may quote.
    client.send_audio(b"oops".to_vec());
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Chat(_, m) if m.role == Role::Problem),
    )
    .await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        message.text,
        "mine is getting too many requests right now. Wait a moment and try again."
    );
    assert_eq!(
        (problem.kind, problem.retry),
        (ProblemKind::RateLimited, false)
    );
    let detail = details(&client, None).await;
    assert!(
        detail.contains("slow down, [hidden]") && !detail.contains("sk-voice"),
        "{detail}"
    );

    // When the provider hangs up, the device is told why.
    client.send_audio(b"bye".to_vec());
    wait_for(&mut seen, |s| {
        matches!(s, Seen::CallEnded(Some(reason)) if reason == "the voice provider ended the call")
    })
    .await;

    // Calls are for people: not for bots, not for devices that only watch.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    for (device, control, refused) in [
        ("bot:caller", true, "bots cannot place calls"),
        ("tablet", false, "this device is paired read-only"),
    ] {
        let mut other = Connection::connect(&addr, &pair(&home.0, device, control))
            .await
            .unwrap();
        let ServerMessage::Failed { message, .. } = other.call(start()).await.unwrap() else {
            panic!("{device} placed a call");
        };
        assert_eq!(message, refused);
    }
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:x", true))
        .await
        .unwrap();
    let ServerMessage::Failed { message, .. } =
        bot.call(Command::SetVoice { voice: None }).await.unwrap()
    else {
        panic!("a bot changed the voice settings");
    };
    assert_eq!(message, "bots cannot change the voice settings");
}

#[tokio::test]
async fn hanging_up_ends_the_call_at_the_provider() {
    let home = Home::new("hangup");
    let (client, mut seen) = observed(&home.0, "phone", true).await;
    create_fake_bot(&client, &home.0).await;
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = start_voice_provider(log.clone()).await;
    // This one takes its settings the way xAI does and needs no key.
    let config = format!(
        "engine = \"mine\"\nmodel = \"grok voice\"\nvoice = \"eve\"\ndialect = \"xai\"\n\
         base_url = \"http://127.0.0.1:{port}/v1\"\n"
    );
    std::fs::write(home.0.join("voice.toml"), config).unwrap();

    let start = Command::StartCall { bot: "pal".into() };
    assert!(matches!(
        client.call(start).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    client.send_audio(b"hello".to_vec());
    wait_for(&mut seen, |s| matches!(s, Seen::CallAudio(_))).await;
    {
        let log = log.lock().unwrap();
        assert_eq!(
            log[0],
            json!({"dialled": "/v1/realtime?model=grok%20voice", "auth": null})
        );
        let session = &log[1]["session"];
        assert_eq!(
            (&session["voice"], &session["turn_detection"]["type"]),
            (&json!("eve"), &json!("server_vad"))
        );
        assert!(session.get("type").is_none(), "{session}");
    }

    // After hanging up nothing more is played, and the device is not told
    // about an end it asked for itself.
    assert!(matches!(
        client.call(Command::EndCall).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    while seen.try_recv().is_ok() {}
    client.send_audio(b"hello".to_vec());
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(event) = seen.try_recv() {
        assert!(
            !matches!(event, Seen::CallAudio(_) | Seen::CallEnded(_)),
            "{event:?}"
        );
    }
    // What was being written when the call was cut is finished, not left open.
    assert!(history(&client).await.iter().all(|m| m.done));
}
