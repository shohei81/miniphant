//! The model and effort of an agent that runs: what it uses, and another one
//! for it, told in the way a person would.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use mphant_protocol::{MeantFor, Typing, Why};
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use super::live::{Agent, Live};
use super::meant::{To, Typist};
use super::{PASTE, SETTLES, SOON, TAKES, Terminal, Terminals, fill, insert, unix_millis};
use crate::agents::{self, Listed, Uses, switches};
use crate::refusal::{Refused, refuse};
use crate::transcript::Reference;
use crate::typing;

/// What the hub says when an agent did not do as it was told.
fn not_taken() -> Refused {
    let said = "Its terminal says why it did not take that.";
    Refused(Why::Screen, said.into())
}
/// How long the user may take to answer what an agent asks back, for what stood
/// in its text field to be put back after that.
const ANSWERS: Duration = Duration::from_secs(600);

/// What stood in an agent's text field before the hub typed there.
struct Before {
    text: String,
    normal: bool,
}

impl Before {
    fn of(live: &Live) -> Result<Self> {
        let text = live.field.text().unwrap_or_default().to_owned();
        if !typing::is_whole(&text, live.screen.size()) {
            refuse!(
                Why::Screen,
                "Send what stands in its text field or take it out first: it could not be put back after that."
            );
        }
        Ok(Self {
            text,
            normal: live.field.typing == Typing::Normal,
        })
    }
}

/// The agent has something in the place of its text field, for the user.
fn asks(live: &Live) -> bool {
    live.field.has_dialog() || live.asks()
}

/// Whether the harness `name` runs in `terminal`.
fn runs_in(terminal: &Terminal, name: &str) -> bool {
    let live = terminal.live();
    live.agent
        .as_ref()
        .is_some_and(|agent| agent.name() == name)
}

/// The agent's text field can be read.
fn shows_text(live: &Live) -> bool {
    !asks(live) && live.field.text().is_some()
}

impl Terminals {
    /// Has the session's agent go on with another model or effort: see
    /// [`mphant_protocol::Command::SetModel`].
    pub async fn set_model(
        &self,
        session: &str,
        model: Option<&str>,
        effort: Option<&str>,
        meant: Option<&MeantFor>,
    ) -> Result<()> {
        if model.is_none() && effort.is_none() {
            bail!("Name a model, an effort or both.");
        }
        let terminal = self.terminal(session)?;
        let (this, model) = (self.clone(), model.map(str::to_owned));
        let (effort, meant) = (effort.map(str::to_owned), meant.cloned());
        let (tells, told) = oneshot::channel();
        // On its own, so that a device that goes away leaves no half of it.
        tokio::spawn(async move {
            terminal.live().interrupt_reading();
            // Until all of it is done: what is sent next is for the new model.
            let turn = terminal.submitting.lock().await;
            if let Err(e) = this.until_back(&terminal).await {
                let _ = tells.send(Err(e));
                return;
            }
            let to = match terminal.live().addressed(meant.as_ref()) {
                Ok(To::Agent(meant)) => meant,
                Ok(To::Shell) => {
                    let said = "A shell has no model and no effort to choose.";
                    let _ = tells.send(Err(anyhow!(said)));
                    return;
                }
                Err(e) => {
                    let _ = tells.send(Err(e));
                    return;
                }
            };
            let mut before = None;
            let told = this
                .change(
                    &terminal,
                    model.as_deref(),
                    effort.as_deref(),
                    &to,
                    &mut before,
                )
                .await;
            let before = before.filter(|before| before.normal || !before.text.is_empty());
            let Some(before) = before else {
                let _ = tells.send(told);
                return;
            };
            let either = |live: &Live| asks(live) || shows_text(live);
            terminal.shows(TAKES, either).await;
            if !asks(&terminal.live()) {
                let back = this.put_back(&terminal, &before, &to).await;
                let _ = tells.send(told.and(back));
                return;
            }
            let _ = tells.send(told);
            drop(turn);
            let answered = |live: &Live| live.agent.is_none() || shows_text(live);
            if !terminal.shows(ANSWERS, answered).await {
                return;
            }
            let _turn = terminal.submitting.lock().await;
            if terminal.live().field.text() == Some("") {
                // Whoever asked for the change has heard of it already.
                let _ = this.put_back(&terminal, &before, &to).await;
            }
        });
        told.await?
    }

    /// Does it, for one who holds [`Terminal::submitting`]. What stood in the
    /// text field is in `before` as soon as that may be gone.
    async fn change(
        &self,
        terminal: &Terminal,
        model: Option<&str>,
        effort: Option<&str>,
        to: &MeantFor,
        before: &mut Option<Before>,
    ) -> Result<()> {
        let running = |live: &Live| {
            let agent = live.agent.as_ref()?;
            Some((agent.known(), agent.using.told.clone()))
        };
        let running = running(&terminal.live());
        let (known, now) = running.with_context(not_taken)?;
        let offers = &self.0.offers;
        let title = known.title;
        if !switches(known) {
            refuse!(
                Why::ModelAtStart {
                    agent: title.to_owned()
                },
                "Choose the model when you start {title}: it takes no other while it runs."
            );
        }
        let listed = |id: &&str| offers.listed(known, |listed, _| listed.model(id).is_some());
        let id = model
            .or(now.model.as_deref().filter(listed))
            .with_context(|| {
                let too = format!(
                    "Choose a model of {title} too: which efforts there are depends on it."
                );
                Refused(
                    Why::ModelToo {
                        agent: title.to_owned(),
                    },
                    too,
                )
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
        terminal.echoes().await;
        // Between two drawings it may seem to be gone.
        let read = |live: &Live| !live.shows_field() || asks(live) || shows_text(live);
        terminal.shows(TAKES, read).await;
        *before = Some(Before::of(&terminal.live())?);
        let mut was = None;
        if let Some(agent) = &mut terminal.live().agent {
            was = Some(agent.using.clone());
            agent.using.asked(Some(id));
        }
        let told = match known.name {
            "opencode" => self.pick(terminal, model, &wanted, to).await,
            name => {
                let kept = effort.or(kept.as_deref());
                let commands = commands(name, model, id, effort, kept);
                self.tell(terminal, &commands, &wanted, to).await
            }
        };
        // pi has its list open: it still uses what it did, even where its
        // screen would say the same of both.
        let listing = told.is_err() && runs_in(terminal, "pi") && asks(&terminal.live());
        if let Some(agent) = &mut terminal.live().agent {
            agent.using.asked(None);
            if let Some(was) = was.filter(|_| listing) {
                agent.using = was;
            }
        }
        self.publish();
        told
    }

    /// Puts what stood in the text field back there, in the mode it was in.
    async fn put_back(&self, terminal: &Terminal, before: &Before, to: &MeantFor) -> Result<()> {
        let host = self.host()?;
        let typist = Typist {
            host: &host,
            terminal,
            to: To::Agent(to.clone()),
        };
        let stands = terminal.live().field.text() == Some(before.text.as_str());
        if !stands && !before.text.is_empty() {
            insert(&typist).await?;
            let filled = fill(&typist, &before.text).await;
            filled.context("What stood in its text field could not be put back")?;
        }
        // The first one may only close the menu that a `/` opens.
        for _ in 0..2 {
            if !before.normal || terminal.live().field.typing != Typing::Insert {
                break;
            }
            typist.press("esc", 1)?;
            let left = |live: &Live| live.field.typing == Typing::Normal;
            terminal.shows(SOON, left).await;
        }
        Ok(())
    }

    /// Sends the commands, each once the one before it was taken.
    async fn tell(
        &self,
        terminal: &Terminal,
        commands: &[String],
        wanted: &Uses,
        to: &MeantFor,
    ) -> Result<()> {
        for (at, command) in commands.iter().enumerate() {
            self.submit_now(terminal, command, Some(to), None).await?;
            let last = at + 1 == commands.len();
            let part = Uses {
                effort: wanted.effort.clone().filter(|_| last),
                ..wanted.clone()
            };
            let done = |live: &Live| asks(live) || live.uses(&part);
            if !terminal.shows(SOON, done).await
                && let Err(why) = self.takes(terminal, &part)
                && !terminal.shows(TAKES, done).await
            {
                return Err(why);
            }
            // pi has the list open only after its text field is empty again,
            // and may name two models alike.
            if command.starts_with("/model ") && runs_in(terminal, "pi") {
                let opens = |live: &Live| live.field.has_dialog();
                terminal.shows(SETTLES, opens).await;
            }
            // What it asks back is the user's to answer.
            if asks(&terminal.live()) {
                if runs_in(terminal, "pi") {
                    // The user's settings leave only some to choose from.
                    refuse!(
                        Why::Screen,
                        "Choose one in its list, which is open: its settings leave that model out."
                    );
                }
                if last {
                    return Ok(());
                }
                refuse!(
                    Why::Asks,
                    "Answer what it asks about the model, then choose the effort."
                );
            }
        }
        Ok(())
    }

    /// It was told, and its screen may not say what it uses. If it does and
    /// that is something else, it did not do so.
    fn takes(&self, terminal: &Terminal, wanted: &Uses) -> Result<()> {
        let mut live = terminal.live();
        let agent = live.agent.as_mut().with_context(not_taken)?;
        agent.using.takes(wanted, unix_millis());
        self.learn(agent);
        if !agent.using.has(wanted) {
            bail!(not_taken());
        }
        drop(live);
        self.publish();
        Ok(())
    }

    /// opencode takes no name behind its commands, only a choice in the lists
    /// they open.
    async fn pick(
        &self,
        terminal: &Terminal,
        model: Option<&str>,
        wanted: &Uses,
        to: &MeantFor,
    ) -> Result<()> {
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
            let title = title.with_context(not_taken)?;
            self.submit_now(terminal, "/models", Some(to), None).await?;
            let fits = |picked: &str, beside: &str| {
                let ambiguous = |listed: Listed, _| listed.is_ambiguous(id, &title, beside);
                picked == title && !self.0.offers.listed(known, ambiguous)
            };
            self.choose(terminal, opens(MODELS), &title, fits, to)
                .await?;
            if !terminal.shows(TAKES, either).await {
                bail!(not_taken());
            }
        }
        // It asks for the effort of a model that was not used before.
        let asked = opens(EFFORTS)(&terminal.live());
        match &wanted.effort {
            Some(effort) if asked || !terminal.live().uses(wanted) => {
                if !asked {
                    self.submit_now(terminal, "/variants", Some(to), None)
                        .await?;
                }
                let fits = |picked: &str, _: &str| picked == effort;
                self.choose(terminal, opens(EFFORTS), effort, fits, to)
                    .await?;
            }
            None if asked => self.type_into(terminal, terminal.key("esc"), to)?,
            _ => {}
        }
        let done = |live: &Live| field(live) && live.uses(wanted);
        if !terminal.shows(TAKES, done).await {
            bail!(not_taken());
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
        to: &MeantFor,
    ) -> Result<()> {
        if !terminal.shows(TAKES, &opens).await {
            refuse!(Why::Screen, "Its terminal says why its list did not open.");
        }
        self.type_into(terminal, name.as_bytes().to_vec(), to)?;
        let marked = |live: &Live| {
            opens(live)
                && typing::list(&live.screen)
                    .is_some_and(|list| list.search == name && fits(&list.marked, &list.beside))
        };
        // The list may still turn after the first look.
        if terminal.shows(TAKES, marked).await {
            sleep(PASTE).await;
            if marked(&terminal.live()) {
                return self.type_into(terminal, terminal.key("enter"), to);
            }
        }
        refuse!(Why::Screen, "Pick `{name}` in its list, which is open.")
    }

    fn type_into(&self, terminal: &Terminal, bytes: Vec<u8>, to: &MeantFor) -> Result<()> {
        let typist = Typist {
            host: &self.host()?,
            terminal,
            to: To::Agent(to.clone()),
        };
        typist.write(bytes)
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
        ("pi", ..) => {
            let model = model.map(|model| format!("/model {model}"));
            let effort = effort.map(|effort| format!("/thinking {effort}"));
            model.into_iter().chain(effort).collect()
        }
        ("codex", ..) => vec![match kept {
            Some(effort) => format!("/model {id} --reasoning={effort}"),
            None => format!("/model {id}"),
        }],
        // Without one its menu would choose the effort.
        ("agy", Some(model), _) => vec![match kept {
            Some(effort) => format!("/model {model}-{effort}"),
            None => format!("/model {model}"),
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
    use std::path::{Path, PathBuf};

    use mphant_protocol::Session;

    use super::super::View;
    use super::super::tests::{WAIT, listed, open, sessions, viewport};
    use super::*;
    use crate::agents::{Models, Offers};

    /// Says in its banner what it began with, as Claude Code does, and above
    /// its text field, which has Vim's modes, what `/model` and `/effort` came
    /// to. It asks back before it changes to `haiku`, writes down that another
    /// one answers `hello`, and notes that `/clear` began another conversation.
    const TAKES_COMMANDS: &str = r#"
stty raw -echo
rule=────────────────────────────────────────
text= one= two= mode=INSERT
folder="$1"
mkdir -p "$folder"
draw() {
  hints='  ? for shortcuts'
  [ $mode = INSERT ] && hints='  -- INSERT -- ? for shortcuts'
  printf "\033[?2026h\033[H\033[2J ▐▛███▛█   Claude Code v2.1.358\r\n▝▜██████▀  Opus 5.6 with medium effort · API\r\n$one\r\n$two\r\n$rule\r\n❯ $text\r\n$rule\r\n$hints\033[6;$((3 + ${#text}))H\033[?2026l"
}
says() {
  one="❯ $text" two="  ⎿  $1"
}
draw
while IFS= read -rsn1 key; do
  case $mode$key in
  NORMALi) mode=INSERT ;;
  NORMAL*) ;;
  *$'\e') mode=NORMAL ;;
  *$'\x7f') text=${text%?} ;;
  *$'\r' | INSERT)
    echo "$text" >>typed
    case $text in
    '/model haiku')
      printf "\033[H\033[2J$rule\r\n  Switch model?\r\n\r\n  ❯ 1. Yes\r\n    2. No\r\n\r\n  enter to confirm · esc to cancel"
      IFS= read -rsn1 key ;;
    '/model sonnet')
      # On a busy machine what it says comes seconds after its field is empty.
      [ -e slow ] && text= draw && sleep 3
      says 'Set model to Sonnet 5.6 and saved as your default for new sessions' ;;
    '/model opus') says 'Set model to Opus 5.6 and saved as your default for new sessions' ;;
    '/effort '*) says "Set effort level to ${text#/effort }" ;;
    /clear)
      says '(no content)'
      mkdir -p "$folder/../../sessions"
      echo '{"sessionId":"two"}' >"$folder/../../sessions/$$.json" ;;
    *)
      one="⏺ you said $text" two=
      [ "$text" = hello ] && printf '{"type":"assistant","timestamp":"%s","effort":"%s","message":{"role":"assistant","model":"%s","content":[],"usage":{"input_tokens":4,"cache_read_input_tokens":83000,"output_tokens":996}}}\n' \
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
            windows: [("opus", 1_000_000), ("haiku", 200_000)]
                .map(|(id, window)| (id.to_owned(), window))
                .into(),
            ..Models::default()
        };
        offers.tell(agents::named("claude").unwrap(), models);
    }

    fn uses(model: &'static str, effort: &'static str) -> impl Fn(&Session) -> bool {
        move |s| (s.model.as_deref(), s.effort.as_deref()) == (Some(model), Some(effort))
    }

    /// The stand-in in a session, and a device that shows it.
    async fn runs(name: &str) -> (Terminals, PathBuf, String, View) {
        let (terminals, home) = sessions(name).await;
        list(&terminals.0.offers);
        std::fs::write(home.join("claude"), TAKES_COMMANDS).unwrap();
        let id = open(&terminals, &home, viewport(100, 24)).await;
        let folder = home.join(".claude/projects").join(
            home.join("proj")
                .to_string_lossy()
                .replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
        );
        let mut view = terminals.attach(&id, viewport(100, 24), true).unwrap();
        view.write(format!("bash ../claude '{}'\n", folder.display()).as_bytes())
            .unwrap();
        listed(&terminals, uses("opus", "medium")).await;
        (terminals, home, id, view)
    }

    fn typed(home: &Path) -> Vec<String> {
        let typed = std::fs::read_to_string(home.join("proj/typed")).unwrap();
        typed.lines().map(str::to_owned).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_is_told_to_use_another_model_as_a_person_would() {
        let (terminals, home, id, _view) = runs("model").await;
        let shell = open(&terminals, &home, None).await;
        let told = terminals.set_model(&shell, Some("opus"), None, None).await;
        assert_eq!(
            told.unwrap_err().to_string(),
            "A shell has no model and no effort to choose."
        );
        let refused = |model, effort| {
            let (terminals, id) = (terminals.clone(), id.clone());
            async move {
                let told = terminals.set_model(&id, model, effort, None).await;
                format!("{:#}", told.unwrap_err())
            }
        };
        assert_eq!(
            refused(None, None).await,
            "Name a model, an effort or both."
        );
        terminals
            .set_model(&id, Some("sonnet"), Some("high"), None)
            .await
            .unwrap();
        listed(&terminals, uses("sonnet", "high")).await;
        terminals
            .set_model(&id, None, Some("low"), None)
            .await
            .unwrap();
        listed(&terminals, uses("sonnet", "low")).await;

        // What it asks back stands there, and is not answered.
        let asks = refused(Some("haiku"), Some("low")).await;
        assert_eq!(
            asks,
            "Answer what it asks about the model, then choose the effort."
        );
        let asks = refused(None, Some("high")).await;
        assert_eq!(asks, "Answer what it asks first.");
        terminals.keys(&id, &["2".to_owned()], None).unwrap();
        let terminal = terminals.terminal(&id).unwrap();
        let back = |live: &Live| live.field.text() == Some("") && !live.asks();
        assert!(terminal.shows(WAIT, back).await);
        listed(&terminals, uses("sonnet", "low")).await;
        assert_eq!(
            typed(&home),
            [
                "/model sonnet",
                "/effort high",
                "/effort low",
                "/model haiku"
            ]
        );

        // Its transcript tells of a model that nothing on its screen does.
        terminals.prompt(&id, "hello", None).await.unwrap();
        listed(&terminals, uses("haiku", "low")).await;
        terminals.close(&id).await.unwrap();
        terminals.close(&shell).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_says_how_full_its_context_is_of_the_model_it_uses() {
        let (terminals, home, id, _view) = runs("context").await;
        let filled = |window: u64, percent: u8| {
            move |session: &Session| {
                session.context.as_ref().is_some_and(|context| {
                    (context.tokens, context.window) == (84_000, Some(window))
                        && context.percent() == Some(percent)
                })
            }
        };
        assert_eq!(terminals.sessions().borrow()[0].context, None);
        terminals.prompt(&id, "hello", None).await.unwrap();
        listed(&terminals, filled(200_000, 42)).await;
        // The stand-in dates its answer up to a second ahead, and what is said
        // before that does not count.
        sleep(Duration::from_secs(1)).await;
        terminals
            .set_model(&id, Some("opus"), None, None)
            .await
            .unwrap();
        listed(&terminals, filled(1_000_000, 8)).await;

        // Another conversation has none yet.
        terminals.prompt(&id, "/clear", None).await.unwrap();
        listed(&terminals, |session| session.context.is_none()).await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_is_made_as_a_whole_whoever_waits_for_it() {
        let (terminals, home, id, _view) = runs("whole").await;
        // The connection of the device that asks for it is lost.
        let terminal = terminals.terminal(&id).unwrap();
        let begun = async {
            while terminal.submitting.try_lock().is_ok() {
                sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            told = terminals.set_model(&id, Some("sonnet"), Some("high"), None) => told.unwrap(),
            () = begun => {}
        }
        terminals.prompt(&id, "wait", None).await.unwrap();
        listed(&terminals, uses("sonnet", "high")).await;
        let (one, other) = tokio::join!(
            terminals.set_model(&id, Some("opus"), Some("low"), None),
            terminals.set_model(&id, Some("sonnet"), Some("medium"), None),
        );
        one.unwrap();
        other.unwrap();
        let typed = typed(&home);
        assert_eq!(typed[..3], ["/model sonnet", "/effort high", "wait"]);
        let mut both: Vec<&[String]> = typed[3..].chunks(2).collect();
        both.sort_unstable();
        assert_eq!(
            both,
            [
                ["/model opus", "/effort low"],
                ["/model sonnet", "/effort medium"]
            ]
        );
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_may_take_seconds_to_change_its_model() {
        let (terminals, home, id, _view) = runs("late").await;
        std::fs::write(home.join("proj/slow"), "").unwrap();
        let sonnet = Some("sonnet");
        terminals.set_model(&id, sonnet, None, None).await.unwrap();
        listed(&terminals, uses("sonnet", "medium")).await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_banner_that_stays_does_not_take_a_change_back() {
        let (terminals, home, id, _view) = runs("banner").await;
        let sonnet = Some("sonnet");
        terminals.set_model(&id, sonnet, None, None).await.unwrap();
        // This takes away what `/model` said, and the banner is there.
        terminals.prompt(&id, "wait", None).await.unwrap();
        let terminal = terminals.terminal(&id).unwrap();
        let said = |live: &Live| live.screen.text(24).contains("you said wait");
        assert!(terminal.shows(WAIT, said).await);
        sleep(Duration::from_millis(300)).await;
        listed(&terminals, uses("sonnet", "medium")).await;
        let opus = Some("opus");
        terminals
            .set_model(&id, opus, Some("high"), None)
            .await
            .unwrap();
        listed(&terminals, uses("opus", "high")).await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_draft_and_normal_mode_are_there_again_after_a_change() {
        let (terminals, home, id, mut view) = runs("draft").await;
        let terminal = terminals.terminal(&id).unwrap();
        let draft = |live: &Live| {
            (live.field.text(), live.field.typing) == (Some("half a thought"), Typing::Normal)
        };
        view.write(b"half a thought").unwrap();
        view.write(b"\x1b").unwrap();
        assert!(terminal.shows(WAIT, draft).await);
        let told = terminals.set_model(&id, Some("sonnet"), Some("high"), None);
        told.await.unwrap();
        assert!(terminal.shows(WAIT, draft).await);

        // What it asks back is answered first.
        let told = terminals.set_model(&id, Some("haiku"), None, None);
        told.await.unwrap();
        assert!(asks(&terminal.live()));
        terminals.keys(&id, &["2".to_owned()], None).unwrap();
        assert!(terminal.shows(WAIT, draft).await);

        // A picture is more than the words that stand for it.
        view.write(b"i [Image #1]").unwrap();
        let picture = |live: &Live| live.field.text() == Some("half a thought [Image #1]");
        assert!(terminal.shows(WAIT, picture).await);
        let told = terminals.set_model(&id, Some("opus"), None, None).await;
        let why = told.unwrap_err().to_string();
        assert!(why.contains("could not be put back"), "{why}");
        assert!(picture(&terminal.live()));
        assert_eq!(
            typed(&home),
            ["/model sonnet", "/effort high", "/model haiku"]
        );
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn each_harness_has_its_own_words_for_it() {
        for (harness, model, effort, kept, typed) in [
            ("omp", Some("a/b"), Some("high"), None, "/switch a/b:high"),
            ("omp", Some("a/b"), None, Some("low"), "/switch a/b"),
            ("omp", None, Some("high"), None, "/effort high"),
            ("pi", Some("a/b"), None, Some("low"), "/model a/b"),
            ("pi", None, Some("high"), None, "/thinking high"),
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
            ("agy", Some("b"), None, Some("low"), "/model b-low"),
            ("agy", Some("b"), None, None, "/model b"),
            ("agy", None, Some("high"), Some("high"), "/effort high"),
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
        assert_eq!(
            commands("pi", Some("a/b"), "a/b", Some("high"), Some("high")),
            ["/model a/b", "/thinking high"]
        );
    }
}
