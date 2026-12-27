//! Prompts as an app sends them while the machine is away.

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{WAIT, done, request, send};
use mphant_client::{WaitingPrompt, WantsIn};
use mphant_ffi::{
    Device, DeviceAdded, Hub, HubObserver, Machine, Notice, PromptListener, Route, Status, Unsent,
    generate_device_key,
};
use mphant_protocol::{Command, Introduced, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

struct Deaf;

impl HubObserver for Deaf {
    fn status_changed(&self, _: Status) {}
    fn route_changed(&self, _: Route) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn login_changed(&self, _: String) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn let_back(&self, _: Introduced) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

#[derive(Debug, PartialEq)]
enum Heard {
    /// The keys of those that wait.
    Waiting(Vec<u64>),
    Returned(Vec<u64>, Unsent),
}

struct Listener(mpsc::UnboundedSender<Heard>);

fn keys(prompts: Vec<WaitingPrompt>) -> Vec<u64> {
    prompts.into_iter().map(|prompt| prompt.key).collect()
}

impl PromptListener for Listener {
    fn waiting(&self, prompts: Vec<WaitingPrompt>) {
        let _ = self.0.send(Heard::Waiting(keys(prompts)));
    }
    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent) {
        let _ = self.0.send(Heard::Returned(keys(prompts), why));
    }
}

#[tokio::test]
async fn an_app_hears_of_its_prompts_until_each_is_sent_or_back() {
    let played = common::Hub::start().await;
    let device = Device::new(generate_device_key()).unwrap();
    let hub = Hub::connect(played.login.to_string(), device, Arc::new(Deaf)).unwrap();
    let (events, mut heard) = mpsc::unbounded_channel();
    let listener = Arc::new(Listener(events));
    let prompt = |text: &str| hub.send_prompt("1".into(), text.into(), listener.clone());
    let mut hears = async |wanted: Heard| {
        let found = async { while heard.recv().await.unwrap() != wanted {} };
        let found = timeout(WAIT, found).await;
        assert!(found.is_ok(), "the app never heard {wanted:?}");
    };

    // Nothing answers yet.
    let [wrong, sent, refused] = ["wrong", "sent", "refused"].map(prompt);
    hears(Heard::Waiting(vec![wrong, sent, refused])).await;
    assert!(hub.cancel_prompt(wrong).await);
    hears(Heard::Waiting(vec![sent, refused])).await;

    let mut ws = played.accept().await;
    let mut next = async |answer: fn(u64) -> ServerMessage| {
        let asked = request(&mut ws).await;
        send(&mut ws, &answer(asked.id)).await;
        asked.command
    };
    let command = |text: &str, key| Command::Prompt {
        session: "1".into(),
        text: text.into(),
        key: Some(key),
    };
    assert_eq!(next(done).await, command("sent", sent));
    let no = |id| ServerMessage::Failed {
        id,
        message: "no".into(),
        why: None,
    };
    assert_eq!(next(no).await, command("refused", refused));
    let reason = ":messages has what the machine said.".into();
    hears(Heard::Returned(vec![refused], Unsent::Refused { reason })).await;
    hears(Heard::Waiting(vec![])).await;
}
