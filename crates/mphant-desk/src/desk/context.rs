//! How full an agent's context is, and the command that shortens it.

use super::{Desk, Pane};
use crate::{ContextShown, ContextUse};

/// From here on it is worth making shorter.
const NEARLY_FULL: u32 = 80;

impl ContextUse {
    /// `42 %`, or the tokens alone.
    pub(super) fn figure(&self) -> String {
        self.percent
            .map_or_else(|| count(self.tokens), |percent| format!("{percent} %"))
    }
}

impl Desk {
    /// Of the agent a window's composer writes to.
    pub(super) fn context_shown(&self, pane: &Pane) -> Option<ContextShown> {
        let context = self.info(pane.content.session()?)?.context.as_ref()?;
        let tokens = count(context.tokens);
        let detail = match (context.window.map(count), self.japanese) {
            (Some(window), false) => format!("{tokens} of {window} tokens"),
            (Some(window), true) => format!("{window} 中 {tokens} トークン"),
            (None, false) => format!("{tokens} tokens"),
            (None, true) => format!("{tokens} トークン"),
        };
        let percent = context.percent.filter(|percent| *percent >= NEARLY_FULL);
        let warning = percent.map(|percent| {
            let full = if self.japanese {
                format!("コンテキスト {percent} %")
            } else {
                format!("Context {percent} % full")
            };
            match &context.compact {
                Some(command) => format!("{full} · {command}"),
                None => full,
            }
        });
        Some(ContextShown {
            figure: context.figure(),
            detail,
            warning,
            key: self.keys_of("agent.compact").unwrap_or_default(),
        })
    }

    /// Writes the command that shortens the context of the agent here into its
    /// composer, for the user to send.
    pub(super) fn write_compact(&mut self) {
        if self.question_shown(self.pane()).is_some() {
            let text = self.tr(
                "Answer the agent's question first",
                "先にエージェントの質問に答えてください",
            );
            return self.say(text, false);
        }
        if self.draft_here().is_none() {
            return self.only_in_conversations();
        }
        let info = self.pane().content.session();
        let info = info.and_then(|session| self.info(session));
        let context = info.and_then(|info| info.context.as_ref());
        let Some(command) = context.and_then(|context| context.compact.clone()) else {
            let text = self.tr(
                "{keys} starts a session with an empty context",
                "{keys} で、空のコンテキストから新しく始められます",
            );
            return self.propose("agent.new", text);
        };
        if let Some(draft) = self.draft_here() {
            if draft.is_empty() {
                draft.editor.write(&command);
            } else if draft.editor.whole() != command || !draft.files.is_empty() {
                let text = self.tr(
                    "Send or clear your message first",
                    "先に入力中のメッセージを送るか消してください",
                );
                return self.say(text, false);
            }
        }
        self.write_here();
    }
}

/// `950`, `84k`, `1.2M`.
fn count(tokens: u64) -> String {
    if tokens < 1000 {
        return tokens.to_string();
    }
    let thousands = (tokens + 500) / 1000;
    if thousands < 1000 {
        return format!("{thousands}k");
    }
    let tenths = (tokens + 50_000) / 100_000;
    match tenths % 10 {
        0 => format!("{}M", tenths / 10),
        tenth => format!("{}.{tenth}M", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_told_in_thousands_and_millions() {
        for (tokens, told) in [
            (950, "950"),
            (1000, "1k"),
            (84_499, "84k"),
            (84_500, "85k"),
            (999_499, "999k"),
            (999_500, "1M"),
            (1_240_000, "1.2M"),
            (2_000_000, "2M"),
        ] {
            assert_eq!(count(tokens), told, "{tokens}");
        }
    }
}
