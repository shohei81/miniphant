//! A new session: what it starts with, how that is chosen in the picker, and
//! what is remembered of it.

use serde::{Deserialize, Serialize};

use super::run::Where;
use super::{Content, Desk, Over};
use crate::key::{Key, symbols};
use crate::picker::{Choice, Choosing, Go, Kind, Picker, Row, Run, Start};
use crate::{
    Effect, Harness, HarnessState, Model, PickerRow, SetUpStep, StripItem, StripPart, effort_title,
    fuzzy, icon,
};

/// How many folders are remembered.
const FOLDERS: usize = 200;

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
    fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The model that runs when `chosen` is, as far as it is known.
    fn runs(&self, chosen: Option<&str>) -> Option<&Model> {
        self.model(chosen.or(self.model.as_deref())?)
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
    /// What the user chose here, else what the folder ran last, else what ran
    /// last anywhere, as far as it is still on offer.
    fn planned<'a>(&'a self, start: &'a Start, folder: Option<&str>) -> Option<Planned<'a>> {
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
    fn start_machines(&self) -> impl Iterator<Item = &crate::Machine> {
        self.machines
            .iter()
            .filter(|machine| machine.connected && machine.control)
    }

    // ── What is drawn ──────────────────────────────────────────────────

    pub(super) fn strip(&self, picker: &Picker) -> Vec<StripItem> {
        let Kind::Start(start) = &picker.kind else {
            return Vec::new();
        };
        let open = start.choosing.as_ref().map(|choosing| choosing.part);
        let item = |part, icon, text: String| StripItem {
            part,
            icon,
            text,
            key: symbols(&[key(part)], self.mac),
            open: open == Some(part),
        };
        let mut strip = Vec::new();
        let planned = self.planned(start, folder(start, &picker.rows, picker.chosen));
        if let Some(Planned {
            harness,
            model,
            effort,
        }) = planned
        {
            strip.push(item(
                StripPart::Agent,
                Some(icon::agent(Some(&harness.name))),
                harness.title.clone(),
            ));
            let is_ready = harness.state == HarnessState::Ready;
            if is_ready && (!harness.models.is_empty() || self.is_asked(&start.machine)) {
                let text = model.map_or_else(
                    || {
                        self.own_model(harness).unwrap_or_else(|| {
                            self.tr("Default model", "デフォルトのモデル").into()
                        })
                    },
                    |id| harness.model(id).map_or(id, |model| &model.title).into(),
                );
                strip.push(item(StripPart::Model, None, text));
            }
            if let Some(model) = harness
                .runs(model)
                .filter(|model| is_ready && !model.efforts.is_empty())
            {
                let text = match effort.or(harness.own_effort(model)) {
                    Some(effort) => effort_title(effort),
                    None => self.tr("Default effort", "デフォルトのエフォート").into(),
                };
                strip.push(item(StripPart::Effort, None, text));
            }
        }
        if self.start_machines().nth(1).is_some()
            && let Some(machine) = self.machine(&start.machine)
        {
            strip.push(item(
                StripPart::Machine,
                Some(icon::machine(machine.here).into()),
                machine.name.clone(),
            ));
        }
        strip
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

    /// The names of what the rows are, for the title.
    pub(super) fn part_title(&self, part: StripPart) -> &'static str {
        match part {
            StripPart::Agent => self.tr("Agent", "エージェント"),
            StripPart::Model => self.tr("Model", "モデル"),
            StripPart::Effort => self.tr("Effort", "エフォート"),
            StripPart::Machine => self.tr("Machine", "マシン"),
        }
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
        if !self.strip(picker).iter().any(|item| item.part == part) {
            if part == StripPart::Model {
                self.say_no_models(picker);
            }
            return;
        }
        let Kind::Start(start) = &mut picker.kind else {
            return;
        };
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

    fn say_no_models(&mut self, picker: &Picker) {
        let Kind::Start(start) = &picker.kind else {
            return;
        };
        let detail = self
            .planned(start, folder(start, &picker.rows, picker.chosen))
            .and_then(|planned| planned.harness.detail.clone());
        if let Some(detail) = detail {
            self.say(&detail, false);
        }
    }

    /// Back to the folders, with what was typed and chosen there.
    pub(super) fn leave_choices(&mut self, picker: &mut Picker, out: &mut Vec<Effect>) -> bool {
        let Kind::Start(start) = &mut picker.kind else {
            return false;
        };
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
        out: &mut Vec<Effect>,
    ) {
        let Kind::Start(start) = &mut picker.kind else {
            return;
        };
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
                    start.picked = crate::picker::Picked {
                        harness: Some(name),
                        ..Default::default()
                    };
                }
            }
            Choice::Model(model) => start.picked.model = Some(model),
            Choice::Effort(effort) => start.picked.effort = Some(effort),
            Choice::Machine(machine) if machine != start.machine => {
                let choosing = start.choosing.take();
                let picked = std::mem::take(&mut start.picked);
                *start = Start {
                    picked,
                    choosing,
                    ..self.start_on(machine, self.session_near().as_ref())
                };
            }
            Choice::Machine(_) => {}
        }
        self.leave_choices(&mut picker, out);
        self.over = Some(Over::Picker(picker));
    }

    /// Opens the terminal that installs a harness or signs the user in to it;
    /// where the hub can do neither, the picker stays.
    fn set_up(
        &mut self,
        picker: Box<Picker>,
        machine: String,
        harness: Harness,
        out: &mut Vec<Effect>,
    ) {
        let Some(step) = harness.set_up else {
            let problem = harness.detail.unwrap_or_else(|| {
                let state = self.state_title(harness.state);
                format!("{}: {state}", harness.title)
            });
            self.say(&problem, true);
            self.over = Some(Over::Picker(picker));
            return;
        };
        let pane = self.pane();
        let is_free = pane.content == Content::Empty && !pane.starting;
        let place = if is_free { Where::Here } else { Where::Below };
        if let Some(window) = self.window_for(place) {
            self.occupy(window, None, None);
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
        let Some(planned) = self.planned(start, Some(&cwd)) else {
            let name = self.machine(&machine).map_or("", |machine| &machine.name);
            let problem = if self.japanese {
                format!("{name}にはエージェントが入っていません")
            } else {
                format!("There is no agent on {name}")
            };
            self.say(&problem, true);
            self.over = Some(Over::Picker(picker));
            return;
        };
        if planned.harness.state != HarnessState::Ready {
            let harness = planned.harness.clone();
            return self.set_up(picker, machine, harness, out);
        }
        let run = planned.run();
        if let Some(window) = self.window_for(place) {
            self.memory.keep(&machine, &cwd, &run);
            self.harness = Some(run.harness.clone());
            self.start(window, machine, cwd, Some(run), None, out);
        }
    }

    fn state_title(&self, state: HarnessState) -> &'static str {
        match state {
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
        let planned = self.planned(start, choosing.folder.as_deref());
        let default = |detail: Option<String>, current, choice| Row {
            shown: PickerRow {
                text: self.tr("Default", "デフォルト").into(),
                detail: detail.unwrap_or_default(),
                current,
                ..PickerRow::default()
            },
            go: Go::Choose(choice),
        };
        let mut rows: Vec<Row> = Vec::new();
        match (choosing.part, planned) {
            (StripPart::Machine, _) => {
                rows.extend(self.start_machines().map(|machine| Row {
                    shown: PickerRow {
                        text: machine.name.clone(),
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
                rows.extend(harnesses.iter().map(|harness| {
                    Row {
                        shown: PickerRow {
                            text: harness.title.clone(),
                            detail: match (harness.state, &harness.account) {
                                (HarnessState::Ready, Some(account)) => self.account_title(account),
                                (state, _) => self.state_title(state).into(),
                            },
                            icon: Some(icon::agent(Some(&harness.name))),
                            current: harness.name == planned.harness.name
                                && harness.state == HarnessState::Ready,
                            action: harness
                                .set_up
                                .filter(|_| harness.state != HarnessState::Ready)
                                .map(|step| match step {
                                    SetUpStep::Install => self.tr("Install", "インストール"),
                                    SetUpStep::SignIn => self.tr("Sign in", "サインイン"),
                                })
                                .map(Into::into),
                            quiet: harness.state != HarnessState::Ready,
                            ..PickerRow::default()
                        },
                        go: Go::Choose(Choice::Agent(harness.name.clone())),
                    }
                }));
            }
            (StripPart::Model, Some(Planned { harness, model, .. })) => {
                rows.push(default(
                    self.own_model(harness),
                    model.is_none(),
                    Choice::Model(None),
                ));
                rows.extend(harness.models.iter().map(|one| Row {
                    shown: PickerRow {
                        text: one.title.clone(),
                        detail: one.detail.clone(),
                        current: model == Some(&one.id),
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
                    rows.push(default(
                        harness.own_effort(model).map(effort_title),
                        effort.is_none(),
                        Choice::Effort(None),
                    ));
                    rows.extend(model.efforts.iter().map(|one| Row {
                        shown: PickerRow {
                            text: effort_title(one),
                            current: effort == Some(one),
                            ..PickerRow::default()
                        },
                        go: Go::Choose(Choice::Effort(Some(one.clone()))),
                    }));
                }
            }
            (_, None) => {}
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
}

/// What lists a part's choices.
fn key(part: StripPart) -> Key {
    Key::ctrl(match part {
        StripPart::Agent => 'a',
        StripPart::Model => 'o',
        StripPart::Effort => 'e',
        StripPart::Machine => 'r',
    })
}

pub(super) fn part_of(pressed: Key) -> Option<StripPart> {
    [
        StripPart::Agent,
        StripPart::Model,
        StripPart::Effort,
        StripPart::Machine,
    ]
    .into_iter()
    .find(|part| key(*part) == pressed)
}
