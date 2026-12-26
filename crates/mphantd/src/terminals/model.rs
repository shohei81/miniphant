//! The model and effort of an agent that runs: what it uses, and another one
//! for it, told in the way a person would.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use super::live::{Agent, Live};
use super::{PASTE, TAKES, Terminal, Terminals, unix_millis};
use crate::agents::{self, Listed, Uses, switches};
use crate::transcript::Reference;
use crate::typing;

/// What the hub says when an agent did not do as it was told.
const NOT_TAKEN: &str = "It did not take that. Its terminal says why.";

impl Terminals {
    /// Has the session's agent go on with another model or effort: see
    /// [`mphant_protocol::Command::SetModel`].
    pub async fn set_model(
        &self,
        session: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> Result<()> {
        if model.is_none() && effort.is_none() {
            bail!("Name a model, an effort or both.");
        }
        let terminal = self.terminal(session)?;
        let running = |live: &Live| {
            let agent = live.agent.as_ref()?;
            Some((agent.known(), agent.using.told.clone()))
        };
        let running = running(&terminal.live());
        let (known, now) = running.context("A shell has no model and no effort to choose.")?;
        let offers = &self.0.offers;
        let title = known.title;
        if !switches(known) {
            bail!("{title} takes no other model while it runs. Choose one when you start it.");
        }
        let listed = |id: &&str| offers.listed(known, |listed, _| listed.model(id).is_some());
        let id = model
            .or(now.model.as_deref().filter(listed))
            .with_context(|| {
                format!("Choose a model of {title} too: which efforts there are depends on it.")
            })?;
        offers.check(known, Some(id), effort).await?;
        // Where a model is named without an effort, some begin with the
        // model's own again.
        let kept = offers.listed(known, |listed, _| {
            let efforts = &listed.model(id)?.efforts;
            now.effort.filter(|now| efforts.contains(now))
        });
        let wanted = Uses {
            model: Some(id.to_owned()),
            effort: effort.map(str::to_owned),
        };
        if let Some(agent) = &mut terminal.live().agent {
            agent.using.asked(Some(id));
        }
        let told = match known.name {
            "opencode" => self.pick(&terminal, model, &wanted).await,
            name => {
                let kept = effort.or(kept.as_deref());
                self.tell(&terminal, &commands(name, model, id, effort, kept), &wanted)
                    .await
            }
        };
        if let Some(agent) = &mut terminal.live().agent {
            agent.using.asked(None);
        }
        told
    }

    /// Sends the commands, each once the one before it was taken.
    async fn tell(&self, terminal: &Terminal, commands: &[String], wanted: &Uses) -> Result<()> {
        let asks = |live: &Live| live.field.has_dialog() || live.asks();
        for (at, command) in commands.iter().enumerate() {
            self.submit(terminal, command).await?;
            let last = at + 1 == commands.len();
            let part = Uses {
                effort: wanted.effort.clone().filter(|_| last),
                ..wanted.clone()
            };
            let done = |live: &Live| asks(live) || live.uses(&part);
            if !terminal.shows(TAKES, done).await {
                self.takes(terminal, &part)?;
            }
            // What it asks back is the user's to answer.
            if asks(&terminal.live()) {
                if last {
                    return Ok(());
                }
                bail!("It asks about the model first. Answer that, then choose the effort.");
            }
        }
        Ok(())
    }

    /// It was told, and its screen may not say what it uses. If it does and
    /// that is something else, it did not do so.
    fn takes(&self, terminal: &Terminal, wanted: &Uses) -> Result<()> {
        let mut live = terminal.live();
        let agent = live.agent.as_mut().context(NOT_TAKEN)?;
        agent.using.takes(wanted, unix_millis());
        self.learn(agent);
        if !agent.using.has(wanted) {
            bail!(NOT_TAKEN);
        }
        drop(live);
        self.publish();
        Ok(())
    }

    /// opencode takes no name behind its commands, only a choice in the lists
    /// they open.
    async fn pick(&self, terminal: &Terminal, model: Option<&str>, wanted: &Uses) -> Result<()> {
        const MODELS: &str = "Select model";
        const EFFORTS: &str = "Select variant";
        let opens = |title: &'static str| {
            move |live: &Live| {
                live.field.has_dialog()
                    && typing::list(&live.screen).is_some_and(|list| list.title == title)
            }
        };
        let field = |live: &Live| !live.field.has_dialog() && live.field.text().is_some();
        let either = |live: &Live| field(live) || opens(EFFORTS)(live);
        let known = agents::named("opencode").expect("it is known");
        if let Some(id) = model {
            let title = self.0.offers.listed(known, |listed, _| {
                listed.model(id).map(|model| model.title.clone())
            });
            let title = title.context(NOT_TAKEN)?;
            self.submit(terminal, "/models").await?;
            let fits = |picked: &str, beside: &str| {
                let ambiguous = |listed: Listed, _| listed.is_ambiguous(id, &title, beside);
                picked == title && !self.0.offers.listed(known, ambiguous)
            };
            self.choose(terminal, opens(MODELS), &title, fits).await?;
            if !terminal.shows(TAKES, either).await {
                bail!(NOT_TAKEN);
            }
        }
        // It asks for the effort of a model that was not used before.
        let asked = opens(EFFORTS)(&terminal.live());
        match &wanted.effort {
            Some(effort) if asked || !terminal.live().uses(wanted) => {
                if !asked {
                    self.submit(terminal, "/variants").await?;
                }
                let fits = |picked: &str, _: &str| picked == effort;
                self.choose(terminal, opens(EFFORTS), effort, fits).await?;
            }
            None if asked => self.type_into(terminal, terminal.key("esc"))?,
            _ => {}
        }
        let done = |live: &Live| field(live) && live.uses(wanted);
        if !terminal.shows(TAKES * 2, done).await {
            bail!(NOT_TAKEN);
        }
        Ok(())
    }

    /// Looks for `name` in the list that `opens`, and picks it when the list
    /// has it marked. What `fits` is told is the marked row, and what stands
    /// at its right.
    async fn choose(
        &self,
        terminal: &Terminal,
        opens: impl Fn(&Live) -> bool,
        name: &str,
        fits: impl Fn(&str, &str) -> bool,
    ) -> Result<()> {
        let _turn = terminal.submitting.lock().await;
        if !terminal.shows(TAKES, &opens).await {
            bail!("Its list did not open. Look at its terminal.");
        }
        self.type_into(terminal, name.as_bytes().to_vec())?;
        let marked = |live: &Live| {
            opens(live)
                && typing::list(&live.screen)
                    .is_some_and(|list| list.search == name && fits(&list.marked, &list.beside))
        };
        // The list may still turn after the first look.
        if terminal.shows(TAKES * 2, marked).await {
            sleep(PASTE).await;
            if marked(&terminal.live()) {
                return self.type_into(terminal, terminal.key("enter"));
            }
        }
        bail!("Its list is open and does not have `{name}` marked for sure. Pick it there.")
    }

    fn type_into(&self, terminal: &Terminal, bytes: Vec<u8>) -> Result<()> {
        let host = self.host()?;
        let mut live = terminal.live();
        live.types(&bytes);
        live.send(&host, terminal.id, bytes);
        Ok(())
    }

    /// Where the conversation of the session's agent is, and what people call
    /// that agent; none where [`Self::transcript`] has none.
    pub fn conversation(&self, session: &str) -> Result<Option<(Reference, &'static str)>> {
        let known = self
            .terminal(session)?
            .live()
            .agent
            .as_ref()
            .map(Agent::known);
        let reference = self.transcript(session)?;
        Ok(reference.zip(known.map(|known| known.title)))
    }

    /// Makes out what the agent uses from what is known of it by now.
    pub(super) fn learn(&self, agent: &mut Agent) {
        let known = agent.known();
        let learn = |listed: Listed, number| agent.using.learn(listed, number);
        self.0.offers.listed(known, learn);
    }

    /// Has every agent's model made out anew when a list changed.
    pub(super) async fn relearn(self) {
        let mut number = 0;
        loop {
            number = self.0.offers.changed(number).await;
            for terminal in self.all() {
                let _ = self.0.look.send(terminal.id);
            }
        }
    }

    /// Reads what the agents wrote down of their model, of those that did
    /// something since.
    pub(super) async fn read_uses(&self) {
        for terminal in self.all() {
            self.read_use(&terminal).await;
        }
    }

    async fn read_use(&self, terminal: &Arc<Terminal>) {
        let Some(mut watch) = terminal.live().watch() else {
            return;
        };
        let roots = self.0.setup.transcripts.clone();
        let read = spawn_blocking(move || {
            watch.read(&roots);
            watch
        });
        let Ok(watch) = read.await else {
            return;
        };
        let mut live = terminal.live();
        let Some(known) = live.agent.as_ref().map(Agent::known) else {
            return;
        };
        let watched = |listed: Listed, _| live.watched(watch, listed);
        if self.0.offers.listed(known, watched) {
            let _ = self.0.look.send(terminal.id);
        }
    }
}

/// What to type for another `model`, the one it then has being `id`, and
/// another `effort`. `kept` is the effort it is to have then, if that is
/// known.
fn commands(
    harness: &str,
    model: Option<&str>,
    id: &str,
    effort: Option<&str>,
    kept: Option<&str>,
) -> Vec<String> {
    match (harness, model, effort) {
        ("claude", ..) => {
            let model = model.map(|model| format!("/model {model}"));
            let effort = effort.map(|effort| format!("/effort {effort}"));
            model.into_iter().chain(effort).collect()
        }
        ("omp", Some(model), Some(effort)) => vec![format!("/switch {model}:{effort}")],
        ("omp", Some(model), None) => vec![format!("/switch {model}")],
        ("codex", ..) => vec![match kept {
            Some(effort) => format!("/model {id} --reasoning={effort}"),
            None => format!("/model {id}"),
        }],
        ("grok", Some(model), _) => vec![match kept {
            Some(effort) => format!("/model {model} {effort}"),
            None => format!("/model {model}"),
        }],
        (_, _, effort) => vec![format!("/effort {}", effort.unwrap_or_default())],
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::tests::{listed, open, sessions, viewport};
    use super::*;
    use crate::agents::{Models, Offers};

    /// Shows its model in its banner and its text field, as Claude Code does,
    /// takes `/model` and `/effort`, asks back before it changes to `haiku`,
    /// and writes down what answers another line.
    const TAKES_COMMANDS: &str = r#"
stty raw -echo
rule=────────────────────────────────────────
text= said= model='Opus 5.6' id=claude-opus-5-6 level=medium
folder="$1"
mkdir -p "$folder"
draw() {
  printf "\033[?2026h\033[H\033[2J ▐▛███▛█   Claude Code v2.1.358\r\n▝▜██████▀  $model with $level effort · API\r\n$said\r\n$rule\r\n❯ $text\r\n$rule\r\n  ? for shortcuts\r\n\033[5;$((3 + ${#text}))H\033[?2026l"
}
draw
while IFS= read -rsn1 key; do
  case $key in
  $'\x7f') text=${text%?} ;;
  $'\r' | '')
    echo "$text" >>typed
    case $text in
    '/model haiku')
      printf "\033[H\033[2J$rule\r\n  Switch model?\r\n\r\n  ❯ 1. Yes\r\n    2. No\r\n\r\n  enter to confirm · esc to cancel"
      IFS= read -rsn1 key ;;
    '/model sonnet') model='Sonnet 5.6' id=claude-sonnet-5-6 ;;
    '/effort '*) level=${text#/effort } ;;
    '/'*) ;;
    *)
      said="⏺ you said $text"
      printf '{"type":"assistant","timestamp":"%s","effort":"%s","message":{"role":"assistant","model":"%s","content":[]}}\n' \
        "$(date -u +%Y-%m-%dT%H:%M:%S.999Z)" low claude-haiku-5-5 >>"$folder/one.jsonl" ;;
    esac
    text= ;;
  *) text=$text$key ;;
  esac
  draw
done
"#;

    fn list(offers: &Offers) {
        let model = |id: &str, efforts: &[&str]| mphant_protocol::AgentModel {
            id: id.to_owned(),
            title: id.to_owned(),
            efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
            ..Default::default()
        };
        let names = ["opus", "sonnet", "haiku"].map(|id| (format!("{id} 5.6"), id.to_owned()));
        let mut names = names.to_vec();
        names.push(("claude-haiku-5-5".to_owned(), "haiku".to_owned()));
        let models = Models {
            list: vec![
                model("opus", &["low", "medium", "high"]),
                model("sonnet", &["low", "medium", "high"]),
                model("haiku", &["low"]),
            ],
            names,
            ..Models::default()
        };
        offers.tell(agents::named("claude").unwrap(), models);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_is_told_to_use_another_model_as_a_person_would() {
        let (terminals, home) = sessions("model").await;
        list(&terminals.0.offers);
        std::fs::write(home.join("claude"), TAKES_COMMANDS).unwrap();
        let id = open(&terminals, &home, viewport(100, 24)).await;
        let refused = |model, effort| {
            let (terminals, id) = (terminals.clone(), id.clone());
            async move {
                let told = terminals.set_model(&id, model, effort).await;
                format!("{:#}", told.unwrap_err())
            }
        };
        assert_eq!(
            refused(Some("opus"), None).await,
            "A shell has no model and no effort to choose."
        );
        let folder = home.join(".claude/projects").join(
            home.join("proj")
                .to_string_lossy()
                .replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
        );
        let mut view = terminals.attach(&id, viewport(100, 24), true).unwrap();
        view.write(format!("bash ../claude '{}'\n", folder.display()).as_bytes())
            .unwrap();
        let uses = |model: &'static str, effort: &'static str| {
            move |s: &mphant_protocol::Session| {
                (s.model.as_deref(), s.effort.as_deref()) == (Some(model), Some(effort))
            }
        };
        listed(&terminals, uses("opus", "medium")).await;

        assert_eq!(
            refused(None, None).await,
            "Name a model, an effort or both."
        );
        terminals
            .set_model(&id, Some("sonnet"), Some("high"))
            .await
            .unwrap();
        assert!(uses("sonnet", "high")(&terminals.sessions().borrow()[0]));
        terminals.set_model(&id, None, Some("low")).await.unwrap();
        listed(&terminals, uses("sonnet", "low")).await;

        // What it asks back stands there, and is not answered.
        let asks = refused(Some("haiku"), Some("low")).await;
        assert_eq!(
            asks,
            "It asks about the model first. Answer that, then choose the effort."
        );
        let asks = refused(None, Some("high")).await;
        assert_eq!(asks, "It is waiting for an answer. Answer it first.");
        terminals.keys(&id, &["2".to_owned()]).unwrap();
        let terminal = terminals.terminal(&id).unwrap();
        let back = |live: &Live| live.field.text() == Some("") && !live.asks();
        assert!(terminal.shows(Duration::from_secs(5), back).await);
        listed(&terminals, uses("sonnet", "low")).await;
        let typed = std::fs::read_to_string(home.join("proj/typed")).unwrap();
        assert_eq!(
            typed.lines().collect::<Vec<_>>(),
            [
                "/model sonnet",
                "/effort high",
                "/effort low",
                "/model haiku"
            ]
        );

        // Its transcript tells of a model that nothing on its screen does.
        terminals.prompt(&id, "hello").await.unwrap();
        listed(&terminals, uses("haiku", "low")).await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn each_harness_has_its_own_words_for_it() {
        for (harness, model, effort, kept, typed) in [
            ("omp", Some("a/b"), Some("high"), None, "/switch a/b:high"),
            ("omp", Some("a/b"), None, Some("low"), "/switch a/b"),
            ("omp", None, Some("high"), None, "/effort high"),
            (
                "codex",
                Some("b"),
                None,
                Some("low"),
                "/model b --reasoning=low",
            ),
            (
                "codex",
                None,
                Some("high"),
                Some("high"),
                "/model b --reasoning=high",
            ),
            ("codex", Some("b"), None, None, "/model b"),
            ("grok", Some("b"), None, Some("low"), "/model b low"),
            ("grok", None, Some("high"), Some("high"), "/effort high"),
        ] {
            let id = model.unwrap_or("b");
            assert_eq!(
                commands(harness, model, id, effort, kept),
                [typed],
                "{harness}"
            );
        }
    }
}
