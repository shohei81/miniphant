//! The cursor in a conversation, and in the steps of an agent alone.

use std::borrow::Cow;
use std::ops::Range;

use super::run::Where;
use super::{Content, Desk, Pane};
use crate::clock::Instant;
use crate::links;
use crate::reader::Search;
use crate::{
    Block, Effect, PageAt, Scroll, SessionRef, Step, StepDetail, StepKind, View, WindowId,
};

/// A place the cursor can be: a block, or one of its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Spot {
    block: usize,
    /// None on the block itself, before its steps.
    step: Option<usize>,
}

impl Spot {
    /// The line of a block, when it has one, and so many steps.
    fn all_in(block: usize, has_line: bool, steps: usize) -> impl DoubleEndedIterator<Item = Self> {
        let line = has_line.then_some(None);
        let all = line.into_iter().chain((0..steps).map(Some));
        all.map(move |step| Self { block, step })
    }

    fn seq(self, blocks: &[Block]) -> u64 {
        let block = &blocks[self.block];
        self.step.map_or(block.seq, |step| block.steps[step].seq)
    }
}

impl Desk {
    /// Whether the window shows a conversation, or the steps of one.
    pub(super) fn talks(&self, pane: &Pane) -> bool {
        self.is_chat(pane)
            || matches!(pane.content, Content::Text(_)) && pane.content.conversation().is_some()
    }

    pub(super) fn talk_blocks(&self, pane: &Pane) -> Option<&[Block]> {
        if !self.talks(pane) {
            return None;
        }
        let blocks = self.blocks.get(&*pane.content.conversation()?);
        blocks.map(Vec::as_slice)
    }

    /// Where the cursor can be, from the top to the bottom.
    fn spots(&self, pane: &Pane) -> impl DoubleEndedIterator<Item = Spot> {
        self.spots_in(pane, 0..usize::MAX)
    }

    /// The same in some of the blocks.
    fn spots_in(&self, pane: &Pane, blocks: Range<usize>) -> impl DoubleEndedIterator<Item = Spot> {
        let all = self.talk_blocks(pane).unwrap_or_default();
        let only_steps = pane.content.steps_of().is_some();
        (blocks.start..blocks.end.min(all.len())).flat_map(move |at| {
            let block = &all[at];
            // Steps that cannot be folded have no line of their own.
            let has_line = !only_steps && (block.folds || block.steps.is_empty());
            let has_steps = only_steps || !block.folds || pane.unfolded.contains(&block.seq);
            Spot::all_in(at, has_line, if has_steps { block.steps.len() } else { 0 })
        })
    }

    /// Which of them it is on; the nearest before when that one is gone.
    fn spot(&self, pane: &Pane) -> Option<Spot> {
        let blocks = self.talk_blocks(pane)?;
        let Some(block) = pane.block else {
            return self.spots(pane).next_back();
        };
        let is_before = |spot: &Spot| {
            let here = &blocks[spot.block];
            here.seq < block
                || here.seq == block
                    && spot
                        .step
                        .is_none_or(|step| pane.step.is_some_and(|seq| here.steps[step].seq <= seq))
        };
        let mut before = self.spots_in(pane, up_to(blocks, block));
        before.rfind(is_before).or_else(|| self.spots(pane).next())
    }

    /// The cursor's block and step, by their numbers.
    pub(super) fn cursor_in_talk(&self, pane: &Pane) -> (Option<u64>, Option<u64>) {
        let (Some(blocks), Some(spot)) = (self.talk_blocks(pane), self.spot(pane)) else {
            return (None, None);
        };
        let Spot { block, step } = spot;
        let block = &blocks[block];
        (Some(block.seq), step.map(|step| block.steps[step].seq))
    }

    /// The number of what the cursor is on.
    pub(super) fn seq_here(&self) -> Option<u64> {
        let (block, step) = self.cursor_in_talk(self.pane());
        step.or(block)
    }

    /// At the very end the cursor goes along with what follows.
    fn put(&mut self, window: WindowId, spot: Spot) {
        let Some(pane) = self.panes.get(&window) else {
            return;
        };
        let is_last = self.spots(pane).next_back() == Some(spot);
        let Some(block) = self.talk_blocks(pane).map(|blocks| &blocks[spot.block]) else {
            return;
        };
        let block_seq = block.seq;
        let step_seq = spot.step.map(|step| block.steps[step].seq);
        if let Some(pane) = self.panes.get_mut(&window) {
            pane.block = (!is_last).then_some(block_seq);
            pane.step = step_seq.filter(|_| !is_last);
            pane.leaving = false;
        }
    }

    fn go_to_spot(&mut self, spot: Spot, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        self.put(window, spot);
        if let Some(blocks) = self.talk_blocks(self.pane()) {
            let seq = spot.seq(blocks);
            out.push(Effect::Reveal { window, seq });
        }
    }

    pub(super) fn talk_scrolled(&mut self, window: WindowId, seq: u64) {
        let Some(pane) = self.panes.get(&window) else {
            return;
        };
        let Some(blocks) = self.talk_blocks(pane) else {
            return;
        };
        // The line over the steps and the first of them have one number.
        let near = up_to(blocks, seq);
        let to = self
            .spots_in(pane, near)
            .rfind(|spot| spot.seq(blocks) == seq);
        let Some(to) = to else { return };
        let here = self.spot(pane);
        if pane.leaving && here.is_some_and(|here| here.block == to.block) {
            return;
        }
        self.put(window, to);
    }

    // ── What the hub says ──────────────────────────────────────────────

    /// The first `same` blocks stay, `blocks` follow them.
    pub(super) fn blocks_said(
        &mut self,
        session: &SessionRef,
        same: usize,
        blocks: Vec<Block>,
        out: &mut Vec<Effect>,
    ) {
        self.changed = Some(Instant::now());
        let all = self.blocks.entry(session.clone()).or_default();
        let is_known = !all.is_empty();
        let same = same.min(all.len());
        let old = all.split_off(same);
        let is_another = same == 0 && !old.is_empty();
        let changed = [old.first(), blocks.first()].into_iter().flatten();
        let first = changed.map(|block| block.seq).min().unwrap_or(u64::MAX);
        if is_known {
            self.edited(session, &old, &blocks);
        }
        let all = self.blocks.entry(session.clone()).or_default();
        all.extend(blocks);
        let find = |blocks: &[Block], seq: u64| -> Option<Step> {
            let mut steps = blocks.iter().flat_map(|block| &block.steps);
            steps.find(|step| step.seq == seq).cloned()
        };
        let mut shown: Vec<u64> = self
            .panes
            .values()
            .filter(|pane| pane.content.conversation().as_deref() == Some(session))
            .flat_map(|pane| pane.opened.iter().copied())
            .collect();
        shown.sort_unstable();
        shown.dedup();
        let known = self.details.get(session).into_iter().flat_map(|d| d.keys());
        let mut all: Vec<u64> = known.copied().chain(shown.iter().copied()).collect();
        all.sort_unstable();
        all.dedup();
        for seq in all.into_iter().filter(|seq| *seq >= first) {
            let new = find(&self.blocks[session][same..], seq);
            let (Some(old), Some(new)) = (find(&old, seq), new) else {
                self.forget_step(session, seq);
                continue;
            };
            // The numbers start over when a conversation is read anew.
            if (old.kind, &old.title, &old.target) != (new.kind, &new.title, &new.target) {
                self.forget_step(session, seq);
            } else if old.running && !new.running {
                if shown.contains(&seq) {
                    out.push(Effect::LoadStep {
                        session: session.clone(),
                        seq,
                    });
                } else if let Some(details) = self.details.get_mut(session) {
                    details.remove(&seq);
                }
            }
        }
        if is_another {
            self.renumbered(|other| other == session);
        }
    }

    fn forget_step(&mut self, session: &SessionRef, seq: u64) {
        if let Some(details) = self.details.get_mut(session) {
            details.remove(&seq);
        }
        for pane in self.panes.values_mut() {
            if pane.content.conversation().as_deref() == Some(session) {
                pane.opened.retain(|opened| *opened != seq);
                pane.whole.retain(|whole| *whole != seq);
            }
        }
    }

    pub(super) fn step_read(&mut self, session: &SessionRef, seq: u64, detail: Option<StepDetail>) {
        match detail {
            Some(detail) => {
                let details = self.details.entry(session.clone()).or_default();
                details.insert(seq, detail);
            }
            None => {
                self.forget_step(session, seq);
                let text = self.tr(
                    "Open the step again to read it once more",
                    "ステップをもう一度開くと、読み直します",
                );
                self.say(text, true);
            }
        }
    }

    // ── Keys ───────────────────────────────────────────────────────────

    pub(super) fn read_talk(&mut self, command: &str, count: Option<u32>, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        match command {
            "read.type" if self.is_chat(self.pane()) => return self.write_here(),
            "read.type" | "read.close" if !self.is_chat(self.pane()) => {
                return self.close_text(out);
            }
            _ => {}
        }
        let Some(here) = self.spot(self.pane()) else {
            return;
        };
        let times = count.unwrap_or(1).clamp(1, 9999);
        let by = times as i32;
        let scroll = |by| Effect::Scroll { window, by };
        match command {
            "read.down" | "read.up" => {
                let down = command == "read.down";
                if let Some(to) = self.along_steps(here, times as usize, down) {
                    return self.go_to_spot(to, out);
                }
                self.pane_mut().leaving = true;
                out.push(scroll(Scroll::Lines(if down { by } else { -by })));
            }
            "read.half_down" => out.push(scroll(Scroll::HalfPages(by))),
            "read.half_up" => out.push(scroll(Scroll::HalfPages(-by))),
            "read.page_down" => out.push(scroll(Scroll::HalfPages(by * 2))),
            "read.page_up" => out.push(scroll(Scroll::HalfPages(-by * 2))),
            "read.top" => {
                let first = self.spots(self.pane()).next();
                self.put(window, first.unwrap_or(here));
                out.push(scroll(Scroll::Top));
            }
            "read.bottom" => self.go_to_end(out),
            "read.next_message" | "read.next_paragraph" => {
                let starts = self.starts(command == "read.next_paragraph");
                let to = starts.filter(|start| *start > here).nth(times as usize - 1);
                match to {
                    Some(to) => self.go_to_spot(to, out),
                    None => self.go_to_end(out),
                }
            }
            "read.previous_message" | "read.previous_paragraph" => {
                let starts = self.starts(command == "read.previous_paragraph").rev();
                let to = starts
                    .filter(|start| *start < here)
                    .nth(times as usize - 1)
                    .or_else(|| self.spots(self.pane()).next());
                self.go_to_spot(to.unwrap_or(here), out);
            }
            "read.search" => self.ask_search(false),
            "read.search_back" => self.ask_search(true),
            "read.next_match" | "read.previous_match" => self.match_again(command, count, out),
            "read.copy" | "read.copy_line" if self.pane().selected.is_some() => {
                let text = self.pane().selected.clone().unwrap_or_default();
                // As in Vim, `y` ends it; elsewhere it stays.
                if self.is_vim() {
                    self.pane_mut().selected = None;
                }
                self.copy(text, out);
            }
            "read.copy" | "read.copy_line" => {
                let text = self.text_of(here);
                self.copied = Some((window, Instant::now()));
                self.copy(text, out);
            }
            "read.copy_code" => self.copy_code(here, times as usize, out),
            "read.open" => {
                if let Some(path) = self.file_of(here, times as usize) {
                    self.open_beside(path, out);
                } else if let Some((session, at)) = self.page_said_in(here, times as usize) {
                    self.open_page(session, at, Where::Here, out);
                } else {
                    self.fold(None, out);
                }
            }
            "read.right" if self.file_of(here, 1).is_some() => {
                self.read_talk("read.open", count, out);
            }
            "read.toggle_fold" => self.fold(None, out),
            "read.unfold" | "read.right" => self.fold(Some(false), out),
            "read.fold" | "read.left" => self.fold(Some(true), out),
            "read.unfold_all" => {
                let blocks = self.talk_blocks(self.pane()).unwrap_or_default();
                let all = blocks.iter().filter(|block| block.folds);
                let all: Vec<u64> = all.map(|block| block.seq).collect();
                self.pane_mut().unfolded = all;
            }
            "read.fold_all" => {
                let pane = self.pane_mut();
                pane.unfolded.clear();
                pane.opened.clear();
                pane.whole.clear();
            }
            "read.follow" => self.lead_on(here, Where::Here, out),
            "read.open_right" => self.lead_on(here, Where::Right, out),
            "read.open_below" => self.lead_on(here, Where::Below, out),
            "read.open_tab" => self.lead_on(here, Where::Tab, out),
            _ => {}
        }
    }

    fn go_to_end(&mut self, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let pane = self.pane_mut();
        pane.block = None;
        pane.step = None;
        out.push(Effect::Scroll {
            window,
            by: Scroll::Bottom,
        });
    }

    /// Where `j` or `k` leads among steps that are on show; none when they
    /// end here.
    fn along_steps(&self, here: Spot, times: usize, down: bool) -> Option<Spot> {
        let pane = self.pane();
        let near = if pane.content.steps_of().is_some() {
            0..usize::MAX
        } else {
            here.block..here.block + 1
        };
        let spots = self.spots_in(pane, near);
        if down {
            spots.filter(|spot| *spot > here).take(times).last()
        } else {
            spots.rev().filter(|spot| *spot < here).take(times).last()
        }
    }

    /// Where blocks begin; only what the user said with `by_user`.
    fn starts(&self, by_user: bool) -> impl DoubleEndedIterator<Item = Spot> {
        let pane = self.pane();
        let blocks = self.talk_blocks(pane).unwrap_or_default();
        let by_user = by_user && pane.content.steps_of().is_none();
        (0..blocks.len())
            .filter(move |at| !by_user || blocks[*at].user)
            .filter_map(move |at| self.spots_in(pane, at..at + 1).next())
    }

    fn block_and_step(&self, spot: Spot) -> Option<(&Block, Option<&Step>)> {
        let block = self.talk_blocks(self.pane())?.get(spot.block)?;
        Some((block, spot.step.and_then(|step| block.steps.get(step))))
    }

    fn detail_here(&self, seq: u64) -> Option<&StepDetail> {
        self.step_detail(&*self.pane().content.conversation()?, seq)
    }

    /// The text of what the cursor is on.
    pub(super) fn said_here(&self) -> Option<String> {
        Some(self.text_of(self.spot(self.pane())?))
    }

    /// What `y` copies.
    fn text_of(&self, spot: Spot) -> String {
        let Some((block, step)) = self.block_and_step(spot) else {
            return String::new();
        };
        let line = |step: &Step| match &step.target {
            Some(target) => format!("{} {target}", step.title),
            None => step.title.clone(),
        };
        match step {
            Some(step) => match self.detail_here(step.seq) {
                Some(StepDetail { input, output, .. }) => {
                    let output = output.as_deref().filter(|output| !output.is_empty());
                    [Some(input.as_str()), output]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                None => step.target.clone().unwrap_or_else(|| step.title.clone()),
            },
            None if block.steps.is_empty() => block.text.clone(),
            None => block.steps.iter().map(line).collect::<Vec<_>>().join("\n"),
        }
    }

    fn copy_code(&mut self, spot: Spot, number: usize, out: &mut Vec<Effect>) {
        let Some((block, step)) = self.block_and_step(spot) else {
            return;
        };
        let all = block.code.len();
        let number = number.min(all);
        let code = match step {
            Some(step) => match self.detail_here(step.seq) {
                Some(detail) => Some(detail.input.clone()),
                None => step.target.clone(),
            },
            None => block.code.get(number.wrapping_sub(1)).cloned(),
        };
        let Some(code) = code else {
            return self.no_code();
        };
        self.copy(code, out);
        if all > 1 {
            let said = if self.japanese {
                format!("{all}個中{number}個目のコードをコピーしました")
            } else {
                format!("Code block {number} of {all} copied")
            };
            self.say(&said, false);
        }
    }

    /// A file sent with a message, by its number.
    fn file_of(&self, spot: Spot, number: usize) -> Option<String> {
        let (block, _) = self.block_and_step(spot)?;
        let last = block.files.len().checked_sub(1)?;
        Some(block.files[(number - 1).min(last)].path.clone())
    }

    /// The page a message names, by its number among those.
    fn page_said_in(&self, spot: Spot, number: usize) -> Option<(SessionRef, PageAt)> {
        if spot.step.is_some() || !self.block_and_step(spot)?.0.steps.is_empty() {
            return None;
        }
        let said = self.text_of(spot);
        let links = links::named(&said).into_iter();
        let mut pages = links.filter_map(|link| self.page_of_link(link));
        pages.nth(number.saturating_sub(1))
    }

    /// To the subagents a step started, or the file it read or changed; from a
    /// message to the page it names.
    fn lead_on(&mut self, spot: Spot, place: Where, out: &mut Vec<Effect>) {
        let session = self.pane().content.session().cloned();
        let Some(step) = self.block_and_step(spot).and_then(|(_, step)| step) else {
            if let Some((session, at)) = self.page_said_in(spot, 1) {
                self.open_page(session, at, place, out);
            }
            return;
        };
        let has_file = matches!(step.kind, StepKind::Read | StepKind::Edit);
        let path = step.target.clone().filter(|_| has_file);
        let subagents = step.subagents.clone();
        if self.follow_step(&subagents, place, out) {
            return;
        }
        if let (Some(session), Some(path)) = (session, path) {
            self.open_file(session, path, None, place, out);
        }
    }

    /// Folds what the cursor is on, unfolds it, or does the other one: the
    /// input and output of a step, or the steps of a block.
    pub(super) fn fold(&mut self, fold: Option<bool>, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        let Some(here) = self.spot(self.pane()) else {
            return;
        };
        let Some((block, step)) = self.block_and_step(here) else {
            return;
        };
        let (seq, folds, step) = (block.seq, block.folds, step.map(|step| step.seq));
        if let Some(step) = step {
            let is_open = self.pane().opened.contains(&step);
            let has_more = is_open
                && !self.pane().whole.contains(&step)
                && self.detail_here(step).is_some_and(StepDetail::is_long);
            match fold {
                Some(true) if !is_open => {}
                Some(true) => return self.hide_step(step),
                _ if !is_open => return self.open_step(step, out),
                _ if has_more => return self.pane_mut().whole.push(step),
                None => return self.hide_step(step),
                Some(false) => return,
            }
        }
        // In the view of steps alone there is nothing to fold but them.
        if !folds || self.pane().content.steps_of().is_some() {
            return;
        }
        let pane = self.pane_mut();
        let is_open = pane.unfolded.contains(&seq);
        let opens = fold.map_or(!is_open, |fold| !fold);
        pane.unfolded.retain(|other| *other != seq);
        if opens {
            pane.unfolded.push(seq);
        }
        // The cursor stays on the line over the steps.
        self.put(window, Spot { step: None, ..here });
    }

    fn hide_step(&mut self, seq: u64) {
        let pane = self.pane_mut();
        pane.opened.retain(|other| *other != seq);
        pane.whole.retain(|other| *other != seq);
    }

    fn open_step(&mut self, seq: u64, out: &mut Vec<Effect>) {
        let Some(session) = self.pane().content.conversation().map(Cow::into_owned) else {
            return;
        };
        self.pane_mut().opened.push(seq);
        if self.step_detail(&session, seq).is_none() {
            out.push(Effect::LoadStep { session, seq });
        }
    }

    pub(super) fn click_block(&mut self, seq: u64, fold: bool, out: &mut Vec<Effect>) {
        let pane = self.pane_mut();
        pane.reading = true;
        pane.block = Some(seq);
        pane.step = None;
        if fold {
            self.fold(None, out);
        }
    }

    pub(super) fn click_step(&mut self, seq: u64, open: bool, out: &mut Vec<Effect>) {
        let pane = self.pane_mut();
        pane.reading = true;
        let blocks = self.talk_blocks(self.pane()).unwrap_or_default();
        let spot = self.spots(self.pane()).find(|spot| spot.seq(blocks) == seq);
        if let Some(spot) = spot {
            self.put(self.layout.focus(), spot);
            if open {
                self.fold(None, out);
            }
        }
    }

    pub(super) fn click_follow(&mut self, seq: u64, out: &mut Vec<Effect>) {
        self.click_step(seq, false, out);
        self.read_talk("read.follow", None, out);
    }

    pub(super) fn show_steps(&mut self, out: &mut Vec<Effect>) {
        let Some(session) = self.some_session() else {
            return;
        };
        if self.pane().content.steps_of().is_some() {
            return;
        }
        if self.info(&session).is_some_and(|info| info.chat) {
            self.open_view(View::Execution { session }, None, Where::Here, out);
        } else {
            self.no_conversation();
        }
    }

    // ── Searching ──────────────────────────────────────────────────────

    /// The messages and steps a search finds, folded or not, of those that
    /// count.
    fn found_in_talk(
        &self,
        search: &Search,
        counts: impl Fn(Spot) -> bool,
    ) -> impl DoubleEndedIterator<Item = Spot> {
        let pane = self.pane();
        let blocks = self.talk_blocks(pane).unwrap_or_default();
        let only_steps = pane.content.steps_of().is_some();
        let all = (0..blocks.len())
            .flat_map(move |at| Spot::all_in(at, !only_steps, blocks[at].steps.len()));
        let has = move |step: &Step| {
            let detail = self.detail_here(step.seq);
            let texts = [
                Some(step.title.as_str()),
                step.target.as_deref(),
                detail.map(|detail| detail.input.as_str()),
                detail.and_then(|detail| detail.output.as_deref()),
            ];
            texts.into_iter().flatten().any(|text| search.is_in(text))
        };
        all.filter(move |spot| {
            let block = &blocks[spot.block];
            counts(*spot)
                && match spot.step {
                    Some(step) => has(&block.steps[step]),
                    None => search.is_in(&block.text),
                }
        })
    }

    /// As [`match_here`](crate::reader::Reader::match_here), by messages and
    /// steps.
    pub(super) fn match_here_in_talk(&self, search: &Search) -> (usize, usize) {
        let here = self.spot(self.pane());
        let (mut at, mut all) = (0, 0);
        for spot in self.found_in_talk(search, |_| true) {
            all += 1;
            at += usize::from(Some(spot) <= here);
        }
        (at, all)
    }

    pub(super) fn is_in_talk(&self, search: &Search) -> bool {
        self.found_in_talk(search, |_| true).next().is_some()
    }

    /// Goes to the next match and tells whether it went past an end.
    pub(super) fn match_in_talk(&mut self, search: &Search, back: bool) -> Option<bool> {
        let here = self.spot(self.pane())?;
        let next = |ahead: bool| {
            let mut found = self.found_in_talk(search, move |spot| {
                ahead == if back { spot < here } else { spot > here }
            });
            if back {
                found.next_back()
            } else {
                found.next()
            }
        };
        let ahead = next(true);
        let to = ahead.or_else(|| next(false))?;
        let wrapped = ahead.is_none();
        let near = to.block..to.block + 1;
        let is_on_show = self.spots_in(self.pane(), near).any(|spot| spot == to);
        if to.step.is_some() && !is_on_show {
            let seq = self.talk_blocks(self.pane())?[to.block].seq;
            self.pane_mut().unfolded.push(seq);
        }
        self.put(self.layout.focus(), to);
        Some(wrapped)
    }
}

/// The blocks that may have this number in them: up to the last one that does
/// not begin after it.
fn up_to(blocks: &[Block], seq: u64) -> Range<usize> {
    let last = blocks.iter().rposition(|block| block.seq <= seq);
    0..last.map_or(0, |last| last + 1)
}

/// What the agent does right now.
pub(super) fn running(blocks: &[Block]) -> Option<&Step> {
    blocks.last()?.steps.iter().rfind(|step| step.running)
}
