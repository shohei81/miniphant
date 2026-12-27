//! What the apps say when a hub, a connection or the system does not do what it
//! was asked: a sentence of their own, in their language, that says what helps.
//! What was said in the first place is kept for `:messages`.

use std::collections::VecDeque;
use std::sync::Mutex;

pub use mphant_protocol::trouble::{Trouble, Why};

/// How many are kept.
const KEPT: usize = 50;

/// The last one last.
static SAID: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// The sentence to show for what went wrong; keeps what was `said` of it.
pub fn explain(trouble: &Trouble, said: &str, japanese: bool) -> String {
    let said = said.trim();
    if !said.is_empty() {
        let mut all = SAID.lock().expect("messages lock");
        if all.back().is_none_or(|last| last != said) {
            all.push_back(said.into());
        }
        if all.len() > KEPT {
            all.pop_front();
        }
    }
    trouble.sentence(japanese).unwrap_or_else(|| {
        let sentence = if japanese {
            "マシンからの応答は :messages で確認できます。"
        } else {
            ":messages has what the machine said."
        };
        sentence.into()
    })
}

/// Whether [`explain`] made this of something that is not there.
pub(crate) fn is_missing(sentence: &str) -> bool {
    [false, true]
        .iter()
        .any(|&japanese| Why::Missing.sentence(japanese).as_deref() == Some(sentence))
}

/// What was said, the last one first.
pub(crate) fn said() -> Vec<String> {
    let all = SAID.lock().expect("messages lock");
    all.iter().rev().cloned().collect()
}
