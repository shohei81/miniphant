//! A new session: what it starts with, how that is chosen in the picker, and
//! what is remembered of it.

use serde::{Deserialize, Serialize};

use super::compose::Draft;
use super::run::{New, Where};
use super::{Desk, Over, label};
use crate::picker::{
    Choice, Choosing, Go, Kind, Picked, Picker, Row, Run, Start, below, is_named, short,
};
use crate::{
    Effect, Harness, HarnessRow, HarnessState, Machine, Model, NewWorktree, PickerRow, SessionRef,
    SetUpStep, StartOptions, StripItem, StripPart, effort_title, fuzzy, icon,
};

/// How many folders are remembered.
const FOLDERS: usize = 200;
/// The hubs that make a working tree for a session, by their protocol.
const WORKTREES: u32 = 21;

/// What the user started before.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Memory {
    /// What ran last in each folder, the latest first.
    folders: Vec<InFolder>,
    /// The model and effort each harness ran with last.
    agents: Vec<Run>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct InFolder {
    machine: String,
    folder: String,
    run: Run,
}

impl Memory {
    fn of_folder(&self, machine: &str, folder: &str) -> Option<&Run> {
        self.folders
            .iter()
            .find(|known| known.machine == machine && known.folder == folder)
            .map(|known| &known.run)
    }

    fn of_agent(&self, harness: &str) -> Option<&Run> {
        self.agents.iter().find(|run| run.harness == harness)
    }

    fn keep(&mut self, machine: &str, folder: &str, run: &Run) {
        self.folders
            .retain(|known| known.machine != machine || known.folder != folder);
        self.folders.insert(
            0,
            InFolder {
                machine: machine.into(),
                folder: folder.into(),
                run: run.clone(),
            },
        );
        self.folders.truncate(FOLDERS);
        self.agents.retain(|known| known.harness != run.harness);
        self.agents.push(run.clone());
    }
}

impl Harness {
    pub(super) fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The model that runs when `chosen` is, as far as it is known.
    fn runs(&self, chosen: Option<&str>) -> Option<&Model> {
        self.model(chosen.or(self.model.as_deref())?)
    }

    /// `run` as far as this harness can be started with it: a session tells
    /// the name of its model also when the harness lists no such one.
    pub(super) fn offered(&self, run: Run, resumes: bool) -> Run {
        let model = run.model.as_deref();
        let is_listed = model.is_none_or(|id| self.model(id).is_some());
        // Grok Build keeps the effort of a conversation, and refuses to be
        // told one.
        let keeps_own = resumes && self.name == "grok";
        let has = |effort: &String| {
            let model = self.runs(model);
            !keeps_own && model.is_some_and(|model| model.efforts.contains(effort))
        };
        Run {
            effort: run.effort.filter(|effort| is_listed && has(effort)),
            model: run.model.filter(|_| is_listed),
            harness: run.harness,
        }
    }

    /// The effort that model runs with when none is chosen.
    fn own_effort<'a>(&'a self, model: &'a Model) -> Option<&'a str> {
        let has = |effort: &&String| model.efforts.contains(effort);
        self.effort
            .as_ref()
            .filter(has)
            .or(model.effort.as_ref())
            .map(String::as_str)
    }
}

/// What a panel would start now.
struct Planned<'a> {
    harness: &'a Harness,
    model: Option<&'a str>,
    effort: Option<&'a str>,
}

impl Planned<'_> {
    fn run(&self) -> Run {
        Run {
            harness: self.harness.name.clone(),
            model: self.model.map(Into::into),
            effort: self.effort.map(Into::into),
        }
    }
}

/// The folder a picker has chosen, also while its rows are something else.
fn folder<'a>(start: &'a Start, picker_rows: &'a [Row], chosen: usize) -> Option<&'a str> {
    if let Some(choosing) = &start.choosing {
        return choosing.folder.as_deref();
    }
    match &picker_rows.get(chosen)?.go {
        Go::Folder(path) => Some(path),
        _ => None,
    }
}

impl Desk {
    /// What an agent that runs goes on with.
    fn goes_on<'a>(&'a self, session: &SessionRef, start: &'a Start) -> Option<Planned<'a>> {
        let info = self.info(session)?;
        let harness = self.harness_of(&session.machine, info.agent.as_deref()?)?;
        let model = start
            .picked
            .model
            .as_ref()
            .unwrap_or(&info.model)
            .as_deref();
        let effort = info.effort.as_deref();
        let has = |effort: &&str| {
            let model = harness.runs(model);
            model.is_none_or(|model| model.efforts.iter().any(|one| one == effort))
        };
        Some(Planned {
            harness,
            model,
            effort: effort.filter(has),
        })
    }

    /// What the user chose here, else what the folder ran last, else what ran
    /// last anywhere, as far as it is still on offer.
    fn planned<'a>(&'a self, start: &'a Start, folder: Option<&str>) -> Option<Planned<'a>> {
        if let Some(session) = &start.running {
            return self.goes_on(session, start);
        }
        let harnesses = &self.start_options.get(&start.machine)?.harnesses;
        let before = folder.and_then(|folder| self.memory.of_folder(&start.machine, folder));
        let is_ready = |harness: &&Harness| harness.state == HarnessState::Ready;
        let harness = [
            start.picked.harness.as_deref(),
            before.map(|run| run.harness.as_str()),
            self.harness.as_deref(),
        ]
        .into_iter()
        .flatten()
        .find_map(|name| {
            harnesses
                .iter()
                .filter(is_ready)
                .find(|harness| harness.name == name)
        })
        .or_else(|| harnesses.iter().find(is_ready))
        .or(harnesses.first())?;
        let before = before
            .filter(|run| run.harness == harness.name)
            .or_else(|| self.memory.of_agent(&harness.name));
        let model = match &start.picked.model {
            Some(model) => model.as_deref(),
            None => before.and_then(|run| run.model.as_deref()),
        };
        let model = model.filter(|id| harness.model(id).is_some());
        let effort = match &start.picked.effort {
            Some(effort) => effort.as_deref(),
            None => before.and_then(|run| run.effort.as_deref()),
        };
        let effort = effort.filter(|effort| {
            harness
                .runs(model)
                .is_some_and(|model| model.efforts.iter().any(|known| known == effort))
        });
        Some(Planned {
            harness,
            model,
            effort,
        })
    }

    /// The machines a session can be started on.
    pub(super) fn start_machines(&self) -> impl Iterator<Item = &Machine> {
        self.machines
            .iter()
            .filter(|machine| machine.connected && machine.control)
    }

    // ── What is drawn ──────────────────────────────────────────────────

    /// The agent, its model and its effort, as far as each can be chosen, or
    /// is known of an agent that runs.
    fn parts(&self, planned: &Planned, machine: &str) -> Vec<(StripPart, Option<String>, String)> {
        let Planned {
            harness,
            model,
            effort,
        } = *planned;
        let mark = icon::agent(Some(&harness.name));
        let mut parts = vec![(StripPart::Agent, Some(mark), harness.title.clone())];
        if harness.state != HarnessState::Ready {
            return parts;
        }
        if model.is_some() || !harness.models.is_empty() || self.is_asked(machine) {
            let text = model.map_or_else(
                || {
                    self.own_model(harness)
                        .unwrap_or_else(|| self.tr("Default model", "デフォルトのモデル").into())
                },
                |id| harness.model(id).map_or(id, |model| &model.title).into(),
            );
            parts.push((StripPart::Model, None, text));
        }
        let model = harness.runs(model);
        if effort.is_some() || model.is_some_and(|model| !model.efforts.is_empty()) {
            let text = match effort.or_else(|| harness.own_effort(model?)) {
                Some(effort) => effort_title(effort),
                None => self.tr("Default effort", "デフォルトのエフォート").into(),
            };
            parts.push((StripPart::Effort, None, text));
        }
        parts
    }

    /// For the composer of an agent that runs, or of one of this title that is
    /// on its way.
    pub(super) fn strip_of(&self, session: Option<&SessionRef>, title: String) -> Vec<StripItem> {
        let start = Start::default();
        let planned = session.and_then(|session| self.goes_on(session, &start));
        let machine = session.map_or("", |session| &session.machine);
        let parts = match &planned {
            Some(planned) => self.parts(planned, machine),
            None => {
                let agent = session.and_then(|session| self.info(session)?.agent.as_deref());
                let mark = agent.map(|agent| icon::agent(Some(agent)));
                vec![(StripPart::Agent, mark, title)]
            }
        };
        let keys = self.keys_of("agent.model").unwrap_or_default();
        let parts = parts.into_iter().map(|(part, icon, text)| StripItem {
            part,
            icon,
            text,
            key: if part == StripPart::Model {
                keys.clone()
            } else {
                String::new()
            },
            open: false,
            on: None,
        });
        parts.collect()
    }

    pub(super) fn strip(&self, picker: &Picker) -> Vec<StripItem> {
        let Kind::Start(start) = &picker.kind else {
            return Vec::new();
        };
        let open = start.choosing.as_ref().map(|choosing| choosing.part);
        let item = |(part, icon, text)| StripItem {
            part,
            icon,
            text,
            key: self.key_of_part(part),
            open: open == Some(part),
            on: None,
        };
        let planned = self.planned(start, folder(start, &picker.rows, picker.chosen));
        let parts = planned.map(|planned| self.parts(&planned, &start.machine));
        let mut strip: Vec<_> = parts.into_iter().flatten().map(item).collect();
        if start.running.is_none()
            && self.machines.len() > 1
            && let Some(machine) = self.machine(&start.machine)
        {
            let mark = icon::machine(machine.here).into();
            strip.push(item((StripPart::Machine, Some(mark), machine.name.clone())));
        }
        strip
    }

    /// Whether the session gets a working tree of its own, and on which branch;
    /// empty where it cannot have one.
    pub(super) fn tree_strip(&self, picker: &Picker) -> Vec<StripItem> {
        let Kind::Start(start) = &picker.kind else {
            return Vec::new();
        };
        if !self.may_have_tree(start, folder(start, &picker.rows, picker.chosen)) {
            return Vec::new();
        }
        let open = start.choosing.as_ref().map(|choosing| choosing.part);
        let item = |part, text: &str, on| StripItem {
            part,
            icon: (part == StripPart::Branch).then(|| icon::BRANCH.into()),
            text: text.into(),
            key: self.key_of_part(part),
            open: open == Some(part),
            on,
        };
        let title = self.tr("Working tree of its own", "専用のワークツリー");
        let mut strip = vec![item(
            StripPart::Worktree,
            title,
            Some(start.worktree.is_some()),
        )];
        if let Some(NewWorktree { branch, .. }) = &start.worktree {
            let none = self.tr(
                "Branch (named by itself)",
                "ブランチ（空なら自動で決まります）",
            );
            let branch = branch.as_deref().unwrap_or(none);
            strip.push(item(StripPart::Branch, branch, None));
        }
        strip
    }

    /// Whether a session in this folder can have a working tree of its own, as
    /// far as is known: the folder is in a repository, by what its machine
    /// says of it, of one it is in or of a session that works there.
    fn may_have_tree(&self, start: &Start, folder: Option<&str>) -> bool {
        let machine = self.machine(&start.machine);
        let machine = machine.filter(|machine| machine.protocol >= WORKTREES);
        let (Some(machine), Some(folder), None) = (machine, folder, &start.running) else {
            return false;
        };
        let options = self.start_options.get(&start.machine);
        let known = options.into_iter().flat_map(|options| &options.folders);
        let known = known.filter(|known| known.repo).map(|known| &known.path);
        let at_work = machine.sessions.iter().filter(|info| info.branch.is_some());
        let mut repos = known.chain(at_work.filter_map(|info| info.cwd.as_ref()));
        repos.any(|repo| below(folder, repo).is_some()) || start.is_listed_in_repo(folder)
    }

    /// What stands below everything in the picker.
    pub(super) fn footnote(&self, picker: &Picker) -> String {
        let mut tree = self.tree_strip(picker).into_iter();
        if tree.any(|item| item.on == Some(true)) {
            return self
                .tr(
                    "On a branch of its own, from the last commit. What is not committed stays behind.",
                    "最後のコミットから専用のブランチで始めます。コミットしていない変更は含まれません。",
                )
                .into();
        }
        if let Kind::Start(start) = &picker.kind
            && start.choosing.is_none()
            && !picker.busy
            && let Some(options) = self.start_options.get(&start.machine)
            && self.is_ready(&start.machine)
            && let Some(words) = start.words(&picker.query, options)
        {
            return self.nothing_named(start, words, options);
        }
        // It is about the session `<C-x>` was pressed on.
        if let Kind::Sessions = picker.kind
            && let Some((message, _)) = &self.message
        {
            return message.text.clone();
        }
        if picker.said.truncated && picker.said.asked.is_empty() {
            let text = self.tr(
                "Type more to narrow it down",
                "さらに入力すると絞り込めます",
            );
            return text.into();
        }
        String::new()
    }

    /// What to do when no folder is called as typed.
    fn nothing_named(&self, start: &Start, words: &str, options: &StartOptions) -> String {
        let known = options.folders.iter().map(|folder| &folder.path);
        let found = start.found.folders.iter().map(|folder| &folder.path);
        let mut all = known.chain(found).chain(&start.here);
        if all.any(|path| is_named(words, path)) {
            return String::new();
        }
        let closed = &start.found.closed;
        let Some(first) = closed.first() else {
            return self
                .tr(
                    "Type a path such as ~/code/ to look into a folder, or make the folder first.",
                    "~/code/ のようにパスを入力するとフォルダの中を探せます。新しいフォルダは先に作ってください。",
                )
                .into();
        };
        let all: Vec<String> = closed
            .iter()
            .map(|path| short(path, &options.home))
            .collect();
        let first = short(first, &options.home);
        self.tr(
            "Not searched, as macOS asks you first: {all}. Type {first}/ to look there, or make the folder first.",
            "macOSの確認が必要なため、{all}は探していません。中を探すには {first}/ と入力してください。新しいフォルダは先に作ってください。",
        )
        .replace("{all}", &all.join(self.tr(", ", "、")))
        .replace("{first}", &first)
    }

    /// The harnesses of a machine are still being asked.
    fn is_asked(&self, machine: &str) -> bool {
        self.start_options
            .get(machine)
            .is_none_or(|options| options.more)
    }

    /// What a harness runs when no model is chosen.
    fn own_model(&self, harness: &Harness) -> Option<String> {
        let id = harness.model.as_deref()?;
        let title = harness.model(id).map_or(id, |model| &model.title);
        Some(title.into())
    }

    /// What the rows are, for the title.
    pub(super) fn part_title(&self, start: &Start, part: StripPart) -> String {
        let running = start
            .running
            .as_ref()
            .and_then(|session| self.info(session));
        let Some(info) = running else {
            return match part {
                StripPart::Agent => self.tr("Agent", "エージェント"),
                StripPart::Model => self.tr("Model", "モデル"),
                StripPart::Effort => self.tr("Effort", "エフォート"),
                StripPart::Machine => self.tr("Machine", "マシン"),
                StripPart::Worktree | StripPart::Branch => self.tr("Branch", "ブランチ"),
            }
            .into();
        };
        let title = match part {
            StripPart::Agent => self.tr("Hand {} over to", "{}を引き継ぐエージェント"),
            StripPart::Model => self.tr("Model of {}", "{}のモデル"),
            _ => self.tr("Effort of {}", "{}のエフォート"),
        };
        // The effort of a model that was chosen a moment ago.
        let picked = start.picked.model.as_ref();
        let picked = picked.filter(|_| part == StripPart::Effort);
        let model = picked.and_then(|model| {
            let harness = self.harness_of(&start.machine, info.agent.as_deref()?)?;
            harness.model(model.as_deref()?)
        });
        let of = model.map_or_else(|| label(info), |model| model.title.clone());
        title.replace("{}", &of)
    }

    fn key_of_part(&self, part: StripPart) -> String {
        let command = PARTS.iter().find(|(_, other)| *other == part);
        let keys = command.and_then(|(name, _)| self.keys_of(name));
        keys.unwrap_or_default()
    }

    // ── Choosing ───────────────────────────────────────────────────────

    pub(super) fn click_strip(&mut self, part: StripPart, out: &mut Vec<Effect>) {
        match self.over.take() {
            Some(Over::Picker(mut picker)) if matches!(picker.kind, Kind::Start(_)) => {
                self.choose_part(&mut picker, part, out);
                self.over = Some(Over::Picker(picker));
            }
            over => self.over = over,
        }
    }

    /// A key or a click on the strip: lists what the part can be, or goes on
    /// in that list.
    pub(super) fn choose_part(
        &mut self,
        picker: &mut Picker,
        part: StripPart,
        out: &mut Vec<Effect>,
    ) {
        let is_tree = matches!(part, StripPart::Worktree | StripPart::Branch);
        if part != StripPart::Agent && !is_tree && self.says_no_switch(picker) {
            return;
        }
        let strip = if is_tree {
            self.tree_strip(picker)
        } else {
            self.strip(picker)
        };
        if !strip.iter().any(|item| item.part == part) {
            match part {
                StripPart::Model => self.say_no_models(picker),
                StripPart::Worktree => self.say_no_tree(picker),
                _ => {}
            }
            return;
        }
        let Kind::Start(start) = &mut picker.kind else {
            return;
        };
        if part == StripPart::Worktree {
            let is_on = start.worktree.take().is_some();
            if !is_on {
                start.worktree = Some(NewWorktree::default());
            }
            let choosing = start.choosing.as_ref();
            // Without a tree there is no branch to choose.
            if is_on && choosing.is_some_and(|choosing| choosing.part == StripPart::Branch) {
                self.leave_choices(picker, out);
            }
            return;
        }
        match &mut start.choosing {
            Some(choosing) if choosing.part == part => return picker.choose(1),
            Some(choosing) => choosing.part = part,
            None => {
                let folder = folder(start, &picker.rows, picker.chosen).map(Into::into);
                start.choosing = Some(Choosing {
                    part,
                    query: std::mem::take(&mut picker.query),
                    folder,
                });
            }
        }
        picker.query.clear();
        self.list(picker, Some(out));
        let current = picker.rows.iter().position(|row| row.shown.current);
        picker.chosen = current.unwrap_or(0);
    }

    /// An agent that runs may change its model only by itself.
    fn says_no_switch(&mut self, picker: &Picker) -> bool {
        let Kind::Start(start) = &picker.kind else {
            return false;
        };
        let session = start.running.as_ref();
        let agent = session.and_then(|session| self.info(session)?.agent.as_deref());
        let harness = agent.and_then(|agent| self.harness_of(&start.machine, agent));
        let Some(harness) = harness.filter(|harness| !harness.switches) else {
            return false;
        };
        let title = harness.title.clone();
        self.offer_screen(&title);
        true
    }

    /// An agent takes this on its own screen alone.
    fn offer_screen(&mut self, agent: &str) {
        let text = self.tr(
            "Change it on the screen of {}: {keys}",
            "{}の画面で変更できます: {keys}",
        );
        self.propose("agent.dialog", &text.replace("{}", agent));
    }

    fn say_no_models(&mut self, picker: &Picker) {
        let Kind::Start(start) = &picker.kind else {
            return;
        };
        let detail = self
            .planned(start, folder(start, &picker.rows, picker.chosen))
            .and_then(|planned| planned.harness.detail.clone());
        let running = start.running.as_ref();
        let running = running.and_then(|session| self.info(session));
        if let Some(detail) = detail {
            self.say(&detail, false);
        } else if let Some(name) = running.map(label) {
            self.offer_screen(&name);
        }
    }

    fn say_no_tree(&mut self, picker: &Picker) {
        let Kind::Start(start) = &picker.kind else {
            return;
        };
        let machine = self.machine(&start.machine);
        if start.running.is_none() && machine.is_some_and(|one| one.protocol >= WORKTREES) {
            let text = self.tr(
                "Choose a folder in a git repository, and the session can have a working tree of its own",
                "Gitリポジトリのフォルダを選ぶと、専用のワークツリーを使えます",
            );
            self.say(text, false);
        }
    }

    /// Back to the folders, with what was typed and chosen there; of an agent
    /// that runs, from the efforts of a model back to the models.
    pub(super) fn leave_choices(&mut self, picker: &mut Picker, out: &mut Vec<Effect>) -> bool {
        let Kind::Start(start) = &mut picker.kind else {
            return false;
        };
        if start.running.is_some() {
            let choosing = start.choosing.as_ref();
            let is_effort = choosing.is_some_and(|choosing| choosing.part == StripPart::Effort);
            let is_back = is_effort && start.picked.model.take().is_some();
            if is_back {
                self.choose_part(picker, StripPart::Model, out);
            }
            return is_back;
        }
        let Some(Choosing { query, folder, .. }) = start.choosing.take() else {
            return false;
        };
        picker.query = query;
        self.list(picker, Some(out));
        let chosen = folder.and_then(|folder| {
            let go = Go::Folder(folder);
            picker.rows.iter().position(|row| row.go == go)
        });
        picker.chosen = chosen.unwrap_or(0);
        self.complete_quietly(picker);
        true
    }

    /// A row of the choices was taken. An agent that cannot be used is set up
    /// instead.
    pub(super) fn take_choice(
        &mut self,
        mut picker: Box<Picker>,
        choice: Choice,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Kind::Start(start) = &mut picker.kind else {
            return;
        };
        if let Some(session) = start.running.clone() {
            return self.change(picker, session, choice, place, out);
        }
        match choice {
            Choice::Agent(name) => {
                let harness = self
                    .start_options
                    .get(&start.machine)
                    .and_then(|options| options.harnesses.iter().find(|one| one.name == name));
                if let Some(harness) = harness.filter(|one| one.state != HarnessState::Ready) {
                    let (machine, harness) = (start.machine.clone(), harness.clone());
                    return self.set_up(picker, machine, harness, out);
                }
                if start.picked.harness.as_ref() != Some(&name) {
                    start.picked = Picked {
                        harness: Some(name),
                        ..Picked::default()
                    };
                }
            }
            Choice::Model(model) => start.picked.model = Some(model),
            Choice::Effort(effort) => start.picked.effort = Some(effort),
            Choice::Branch(branch) => {
                start.worktree = Some(NewWorktree {
                    branch,
                    ..NewWorktree::default()
                });
            }
            Choice::Machine(machine) if machine != start.machine => {
                if !self.is_ready(&machine) {
                    self.reach(&machine);
                }
                let choosing = start.choosing.take();
                let picked = std::mem::take(&mut start.picked);
                let worktree = start.worktree.take();
                **start = Start {
                    picked,
                    worktree,
                    choosing,
                    ..self.start_on(machine, self.session_near().as_ref())
                };
            }
            Choice::Machine(_) => {}
        }
        // Another machine is chosen among the folders, too.
        if !self.leave_choices(&mut picker, out) {
            picker.query.clear();
            picker.chosen = 0;
            self.list(&mut picker, Some(out));
        }
        self.over = Some(Over::Picker(picker));
    }

    // ── An agent that runs ─────────────────────────────────────────────

    /// Lists what the agent here can go on with: other models, their efforts,
    /// or other agents.
    pub(super) fn pick_change(&mut self, part: StripPart, out: &mut Vec<Effect>) {
        let Some(session) = self.some_session() else {
            return;
        };
        if self.machine_problem(&session) {
            return;
        }
        if self.info(&session).is_none_or(|info| info.agent.is_none()) {
            let text = self.tr(
                "{keys} starts an agent",
                "{keys} でエージェントを起動できます",
            );
            return self.propose("agent.new", text);
        }
        let start = Start {
            machine: session.machine.clone(),
            running: Some(session),
            ..Start::default()
        };
        let mut picker = Picker::new(Kind::Start(Box::new(start)));
        self.choose_part(&mut picker, part, out);
        if matches!(&picker.kind, Kind::Start(start) if start.choosing.is_some()) {
            self.over = Some(Over::Picker(Box::new(picker)));
        }
    }

    /// A row was taken for an agent that runs. A model with several efforts
    /// asks for one of them before anything changes.
    fn change(
        &mut self,
        mut picker: Box<Picker>,
        session: SessionRef,
        choice: Choice,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Kind::Start(start) = &mut picker.kind else {
            return;
        };
        match choice {
            Choice::Model(model) => {
                start.picked.model = Some(model.clone());
                let start = &*start;
                let planned = self.goes_on(&session, start);
                let model_of = |planned: Planned| planned.harness.runs(planned.model).cloned();
                let efforts = planned
                    .and_then(model_of)
                    .map_or(0, |one| one.efforts.len());
                if efforts > 1 {
                    self.choose_part(&mut picker, StripPart::Effort, out);
                    self.over = Some(Over::Picker(picker));
                } else {
                    self.set_model(session, model, None, out);
                }
            }
            Choice::Effort(effort) => {
                let model = start.picked.model.take().flatten();
                self.set_model(session, model, effort, out);
            }
            Choice::Agent(name) => self.hand_over(picker, session, name, place, out),
            Choice::Machine(_) | Choice::Branch(_) => {}
        }
    }

    fn set_model(
        &mut self,
        session: SessionRef,
        model: Option<String>,
        effort: Option<String>,
        out: &mut Vec<Effect>,
    ) {
        let agent = self.info(&session).and_then(|info| info.agent.as_deref());
        let harness = agent.and_then(|agent| self.harness_of(&session.machine, agent));
        let model_title = model.as_ref().map(|id| {
            let known = harness.and_then(|harness| harness.model(id));
            known.map_or_else(|| id.clone(), |model| model.title.clone())
        });
        let to: Vec<_> = model_title
            .into_iter()
            .chain(effort.as_deref().map(effort_title))
            .collect();
        let text = self.tr("Switching to {}…", "{}に切り替えています…");
        let text = text.replace("{}", &to.join(" · "));
        self.say(&text, false);
        out.push(Effect::SetModel {
            session,
            model,
            effort,
        });
    }

    /// Another agent goes on with the work: it starts in the same folder and
    /// gets the conversation so far as a file, with a message to send that the
    /// user may change first. The one that was here stays as it is.
    fn hand_over(
        &mut self,
        picker: Box<Picker>,
        session: SessionRef,
        name: String,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Some(info) = self.info(&session) else {
            return;
        };
        if info.agent.as_ref() == Some(&name) {
            return;
        }
        let machine = session.machine.clone();
        if !self.is_ready(&machine) {
            self.over = Some(Over::Picker(picker));
            return self.want(&machine);
        }
        let cwd = self.folder_of(Some(&session), &machine);
        let has_words = info.conversation.is_some();
        let start = Start {
            machine: machine.clone(),
            picked: Picked {
                harness: Some(name.clone()),
                ..Picked::default()
            },
            ..Start::default()
        };
        let Some(harness) = self.harness_of(&machine, &name) else {
            return;
        };
        if harness.state != HarnessState::Ready {
            let harness = harness.clone();
            return self.set_up(picker, machine, harness, out);
        }
        let run = self.planned(&start, None).map(|planned| planned.run());
        let Some(window) = self.window_for(place) else {
            return;
        };
        let draft = has_words.then(|| {
            Draft::of(self.tr(
                "Go on with the work in the attached conversation. Read it first, then tell me in a few lines where things stand.",
                "添付した会話の作業を引き継いでください。まず会話を読み、現在の状況を数行で教えてください。",
            ))
        });
        let number = draft.as_ref().map(|draft| draft.number);
        let new = New {
            machine,
            cwd,
            run,
            draft,
            ..New::default()
        };
        self.start(window, new, out);
        out.extend(number.map(|draft| Effect::TakeAlong { draft, session }));
    }

    // ── What is missing ────────────────────────────────────────────────

    /// Opens the terminal that installs a harness or signs the user in to it;
    /// where the hub can do neither, the picker stays.
    pub(super) fn set_up(
        &mut self,
        picker: Box<Picker>,
        machine: String,
        harness: Harness,
        out: &mut Vec<Effect>,
    ) {
        let Some(step) = harness.set_up else {
            let problem = harness.detail.unwrap_or_else(|| {
                let first = match harness.state {
                    HarnessState::NotInstalled => self.tr(
                        "Install {} on that machine first",
                        "先にそのマシンに{}をインストールしてください",
                    ),
                    _ => self.tr("Sign in to {} first", "先に{}にサインインしてください"),
                };
                first.replace("{}", &harness.title)
            });
            self.say(&problem, true);
            self.over = Some(Over::Picker(picker));
            return;
        };
        let place = if self.is_free() {
            Where::Here
        } else {
            Where::Below
        };
        if let Some(window) = self.window_for(place) {
            let window = self.occupy(window, &machine, None, None).window;
            out.push(Effect::SetUpAgent {
                window,
                machine,
                harness: harness.name,
                step,
            });
        }
    }

    /// `<CR>` on a folder.
    pub(super) fn start_in(
        &mut self,
        picker: Box<Picker>,
        cwd: String,
        place: Where,
        out: &mut Vec<Effect>,
    ) {
        let Kind::Start(start) = &picker.kind else {
            return;
        };
        let machine = start.machine.clone();
        if !self.is_ready(&machine) {
            self.over = Some(Over::Picker(picker));
            return self.want(&machine);
        }
        let Some(planned) = self.planned(start, Some(&cwd)) else {
            let name = self.machine(&machine).map_or("", |machine| &machine.name);
            let text = self.tr(
                "Install an agent on {} first: the settings list them",
                "先に{}へエージェントを入れてください。設定に一覧があります",
            );
            let text = text.replace("{}", name);
            self.propose("app.settings", &text);
            self.over = Some(Over::Picker(picker));
            return;
        };
        if planned.harness.state != HarnessState::Ready {
            let harness = planned.harness.clone();
            return self.set_up(picker, machine, harness, out);
        }
        let run = planned.run();
        let worktree = start.worktree.clone();
        let worktree = worktree.filter(|_| self.may_have_tree(start, Some(&cwd)));
        if let Some(window) = self.window_for(place) {
            self.memory.keep(&machine, &cwd, &run);
            self.harness = Some(run.harness.clone());
            let new = New {
                machine,
                cwd,
                run: Some(run),
                worktree,
                ..New::default()
            };
            self.start(window, new, out);
        }
    }

    /// Why an agent cannot be used, where nothing beside it puts that right.
    fn state_title(&self, harness: &Harness) -> &'static str {
        match harness.state {
            _ if harness.set_up.is_some() => "",
            HarnessState::Ready => "",
            HarnessState::SignedOut => self.tr("Not signed in", "未サインイン"),
            HarnessState::NotInstalled => self.tr("Not installed", "未インストール"),
        }
    }

    /// What the hub says of the account, in the user's language.
    fn account_title(&self, account: &str) -> String {
        if !self.japanese {
            return account.into();
        }
        match account.strip_suffix(" providers") {
            Some(count) => format!("プロバイダ{count}件"),
            None if account == "1 provider" => "プロバイダ1件".into(),
            None if account == "API key" => "APIキー".into(),
            None => account.into(),
        }
    }

    /// The rows for what a part can be.
    pub(super) fn choice_rows(&self, start: &Start, query: &str) -> Vec<Row> {
        let Some(choosing) = &start.choosing else {
            return Vec::new();
        };
        if choosing.part == StripPart::Branch {
            return self.branch_rows(start, query.trim());
        }
        let planned = self.planned(start, choosing.folder.as_deref());
        // An agent that runs has a model already.
        let runs = start.running.is_some();
        let default = |detail: Option<String>, current, choice| {
            (!runs).then(|| Row {
                shown: PickerRow {
                    text: self.tr("Default", "デフォルト").into(),
                    detail: detail.unwrap_or_default(),
                    current,
                    ..PickerRow::default()
                },
                go: Go::Choose(choice),
            })
        };
        let mut rows: Vec<Row> = Vec::new();
        match (choosing.part, planned) {
            (StripPart::Machine, _) => {
                let machines = self.machines.iter().filter(|machine| machine.control);
                rows.extend(machines.map(|machine| Row {
                    shown: PickerRow {
                        text: machine.name.clone(),
                        detail: if machine.connected {
                            String::new()
                        } else {
                            self.tr("not connected", "未接続").into()
                        },
                        quiet: !machine.connected,
                        icon: Some(icon::machine(machine.here).into()),
                        current: machine.id == start.machine,
                        ..PickerRow::default()
                    },
                    go: Go::Choose(Choice::Machine(machine.id.clone())),
                }));
            }
            (StripPart::Agent, Some(planned)) => {
                let harnesses = self.start_options.get(&start.machine);
                let harnesses = harnesses.map_or(&[][..], |options| &options.harnesses);
                rows.extend(harnesses.iter().map(|harness| Row {
                    shown: PickerRow {
                        text: harness.title.clone(),
                        detail: match (harness.state, &harness.account) {
                            (HarnessState::Ready, Some(account)) => self.account_title(account),
                            _ => self.state_title(harness).into(),
                        },
                        icon: Some(icon::agent(Some(&harness.name))),
                        current: harness.name == planned.harness.name
                            && harness.state == HarnessState::Ready,
                        action: self.action(harness),
                        quiet: harness.state != HarnessState::Ready,
                        ..PickerRow::default()
                    },
                    go: Go::Choose(Choice::Agent(harness.name.clone())),
                }));
            }
            (StripPart::Model, Some(Planned { harness, model, .. })) => {
                rows.extend(default(
                    self.own_model(harness),
                    model.is_none(),
                    Choice::Model(None),
                ));
                let own = harness.model.as_deref().filter(|_| runs);
                rows.extend(harness.models.iter().map(|one| Row {
                    shown: PickerRow {
                        text: one.title.clone(),
                        detail: one.detail.clone(),
                        current: model.or(own) == Some(&one.id),
                        ..PickerRow::default()
                    },
                    go: Go::Choose(Choice::Model(Some(one.id.clone()))),
                }));
            }
            (
                StripPart::Effort,
                Some(Planned {
                    harness,
                    model,
                    effort,
                }),
            ) => {
                if let Some(model) = harness.runs(model) {
                    let own = harness.own_effort(model);
                    rows.extend(default(
                        own.map(effort_title),
                        effort.is_none(),
                        Choice::Effort(None),
                    ));
                    let own = own.filter(|_| runs);
                    rows.extend(model.efforts.iter().map(|one| Row {
                        shown: PickerRow {
                            text: effort_title(one),
                            current: effort.or(own) == Some(one),
                            ..PickerRow::default()
                        },
                        go: Go::Choose(Choice::Effort(Some(one.clone()))),
                    }));
                }
            }
            (StripPart::Worktree | StripPart::Branch, _) | (_, None) => {}
        }
        let mut found: Vec<(i32, Row)> = rows
            .into_iter()
            .filter_map(|mut row| {
                let found = fuzzy::find(query, &row.shown.text)?;
                row.shown.matched = found.at;
                Some((found.score, row))
            })
            .collect();
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.into_iter().map(|(_, row)| row).collect()
    }

    /// The branch that is typed, else the one in force and that the hub can
    /// make one up.
    fn branch_rows(&self, start: &Start, typed: &str) -> Vec<Row> {
        let row = |branch: Option<&str>, text: &str, detail: &str, current| Row {
            shown: PickerRow {
                text: text.into(),
                detail: detail.into(),
                icon: Some(icon::BRANCH.into()),
                current,
                ..PickerRow::default()
            },
            go: Go::Choose(Choice::Branch(branch.map(Into::into))),
        };
        if !typed.is_empty() {
            let detail = self.tr(
                "a new one, or one that is free",
                "新しいブランチ、または空いているブランチ",
            );
            return vec![row(Some(typed), typed, detail, false)];
        }
        let chosen = start.worktree.as_ref();
        let chosen = chosen.and_then(|tree| tree.branch.as_deref());
        let none = self.tr("Made up", "自動で決める");
        let chosen_row = chosen.map(|branch| row(Some(branch), branch, "", true));
        let rows = [Some(row(None, none, "", chosen.is_none())), chosen_row];
        rows.into_iter().flatten().collect()
    }

    /// What the button for a harness that cannot be used yet says.
    fn action(&self, harness: &Harness) -> Option<String> {
        let step = harness.set_up?;
        let title = match step {
            SetUpStep::Install => self.tr("Install", "インストール"),
            SetUpStep::SignIn => self.tr("Sign in", "サインイン"),
        };
        (harness.state != HarnessState::Ready).then(|| title.into())
    }

    // ── The settings ───────────────────────────────────────────────────

    /// Every harness Miniphant knows, as a machine has it: those that can be
    /// used first, then those that need something. Empty until the machine
    /// has said.
    pub fn harnesses(&self, machine: &str) -> Vec<HarnessRow> {
        let options = self.start_options.get(machine);
        let mut harnesses: Vec<&Harness> = options
            .map_or(&[][..], |options| &options.harnesses)
            .iter()
            .collect();
        harnesses.sort_by_key(|harness| match harness.state {
            HarnessState::Ready => 0,
            HarnessState::SignedOut => 1,
            HarnessState::NotInstalled => 2,
        });
        let row = |harness: &&Harness| {
            let ready = harness.state == HarnessState::Ready;
            let state = self.state_title(harness);
            let does = match (harness.resumes, harness.switches) {
                (true, true) => self.tr(
                    "Conversations, resuming, changing the model",
                    "会話表示・再開・モデル変更",
                ),
                (true, false) => self.tr("Conversations, resuming", "会話表示・再開"),
                (false, _) => self.tr("As a terminal", "ターミナルとして表示"),
            };
            let facts = [harness.version.as_deref(), Some(state), Some(does)];
            let facts = facts.into_iter().flatten().filter(|fact| !fact.is_empty());
            HarnessRow {
                group: if ready {
                    self.tr("Ready", "利用できます")
                } else {
                    self.tr("Supported", "対応しています")
                }
                .into(),
                name: harness.name.clone(),
                icon: icon::agent(Some(&harness.name)),
                title: harness.title.clone(),
                detail: facts.collect::<Vec<_>>().join(" · "),
                ready,
                account: harness
                    .account
                    .as_deref()
                    .filter(|_| ready)
                    .map(|account| self.account_title(account)),
                set_up: harness.set_up.filter(|_| !ready),
                action: self.action(harness),
            }
        };
        harnesses.iter().map(row).collect()
    }
}

/// The commands that list a part's choices.
pub(super) const PARTS: [(&str, StripPart); 6] = [
    ("pick.agent", StripPart::Agent),
    ("pick.model", StripPart::Model),
    ("pick.effort", StripPart::Effort),
    ("pick.machine", StripPart::Machine),
    ("pick.worktree", StripPart::Worktree),
    ("pick.branch", StripPart::Branch),
];

pub(super) fn part_of(command: &str) -> Option<StripPart> {
    let part = PARTS.iter().find(|(name, _)| *name == command);
    part.map(|(_, part)| *part)
}
