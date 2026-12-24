mod caret;
pub(crate) use caret::ConflictCaretState;
mod selection;
pub(crate) use selection::{ConflictSelectionPane, ConflictSelectionState};
mod rows;
pub use rows::*;
mod side_pane;
use side_pane::render_side_pane;
mod workspace;
pub use workspace::*;
mod inline_result;
pub use inline_result::*;
mod code_line;
use code_line::*;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod ux_tests;

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::input::EditorState;
use gpui_kit::{
    AnyElement, ClickEvent, Entity, Pixels, ScrollHandle, SharedString, UniformListScrollHandle,
    Window,
};
use serde::{Deserialize, Serialize};

use crate::DiffSpanHighlight;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictViewMode {
    #[default]
    #[serde(rename = "inline")]
    Inline,
    #[serde(rename = "two_plus_one")]
    TwoPlusOne,
    #[serde(rename = "three_column")]
    ThreeColumn,
}

impl ConflictViewMode {
    pub fn from_wire(value: Option<&str>) -> Self {
        match value {
            Some("two_plus_one") => Self::TwoPlusOne,
            Some("three_column") => Self::ThreeColumn,
            _ => Self::Inline,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictStages {
    /// Stage 1: Common ancestor (Base), if present in the Git index.
    pub base: Option<std::sync::Arc<String>>,
    /// Stage 2: Current (Ours), if present in the Git index.
    pub current: Option<std::sync::Arc<String>>,
    /// Stage 3: Incoming (Theirs), if present in the Git index.
    pub incoming: Option<std::sync::Arc<String>>,
    /// Working tree text containing conflict markers.
    pub working: std::sync::Arc<String>,
}

#[derive(Clone, Debug)]
pub struct ConflictEditorLabels {
    pub pane_current: SharedString,
    pub pane_incoming: SharedString,
    pub pane_result: SharedString,
    pub accept_current: SharedString,
    pub accept_incoming: SharedString,
    pub accepted_current: SharedString,
    pub accepted_incoming: SharedString,
    pub both_current_first: SharedString,
    pub both_incoming_first: SharedString,
    pub base_ancestor: SharedString,
    pub base_empty: SharedString,
    pub empty_side: SharedString,
    pub undo: SharedString,
    pub edit_inline: SharedString,
    pub manual_edited: SharedString,
    pub back_to_hunks: SharedString,
    pub sync_from_choices: SharedString,
}

impl Default for ConflictEditorLabels {
    fn default() -> Self {
        Self {
            pane_current: crate::t!("conflict.pane_current").to_string().into(),
            pane_incoming: crate::t!("conflict.pane_incoming").to_string().into(),
            pane_result: crate::t!("conflict.pane_result").to_string().into(),
            accept_current: crate::t!("conflict.accept_current").to_string().into(),
            accept_incoming: crate::t!("conflict.accept_incoming").to_string().into(),
            accepted_current: crate::t!("conflict.accepted_current").to_string().into(),
            accepted_incoming: crate::t!("conflict.accepted_incoming").to_string().into(),
            both_current_first: crate::t!("conflict.both_current_first").to_string().into(),
            both_incoming_first: crate::t!("conflict.both_incoming_first").to_string().into(),
            base_ancestor: crate::t!("conflict.base_ancestor").to_string().into(),
            base_empty: crate::t!("conflict.base_empty").to_string().into(),
            empty_side: crate::t!("conflict.empty_side").to_string().into(),
            undo: crate::t!("conflict.undo").to_string().into(),
            edit_inline: crate::t!("conflict.edit_inline").to_string().into(),
            manual_edited: crate::t!("conflict.manual_edited").to_string().into(),
            back_to_hunks: crate::t!("conflict.back_to_hunks").to_string().into(),
            sync_from_choices: crate::t!("conflict.sync_from_choices").to_string().into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConflictSide {
    Current,
    Incoming,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConflictHunkChoice {
    #[default]
    Unresolved,
    Current,
    Incoming,
    BothCurrentFirst,
    BothIncomingFirst,
}

impl ConflictHunkChoice {
    pub fn is_resolved(self) -> bool {
        !matches!(self, Self::Unresolved)
    }

    pub fn includes_current(self) -> bool {
        matches!(
            self,
            Self::Current | Self::BothCurrentFirst | Self::BothIncomingFirst
        )
    }

    pub fn includes_incoming(self) -> bool {
        matches!(
            self,
            Self::Incoming | Self::BothCurrentFirst | Self::BothIncomingFirst
        )
    }

    /// Toggles `side` while preserving the order in which sides were selected:
    /// - Current then Incoming -> `BothCurrentFirst`
    /// - Incoming then Current -> `BothIncomingFirst`
    pub fn toggle(self, side: ConflictSide) -> Self {
        match (self, side) {
            (Self::Unresolved, ConflictSide::Current) => Self::Current,
            (Self::Unresolved, ConflictSide::Incoming) => Self::Incoming,
            (Self::Current, ConflictSide::Current) => Self::Unresolved,
            (Self::Current, ConflictSide::Incoming) => Self::BothCurrentFirst,
            (Self::Incoming, ConflictSide::Incoming) => Self::Unresolved,
            (Self::Incoming, ConflictSide::Current) => Self::BothIncomingFirst,
            (Self::BothCurrentFirst | Self::BothIncomingFirst, ConflictSide::Current) => {
                Self::Incoming
            }
            (Self::BothCurrentFirst | Self::BothIncomingFirst, ConflictSide::Incoming) => {
                Self::Current
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictHunk {
    pub index: usize,
    pub current_label: String,
    pub base_label: Option<String>,
    pub incoming_label: String,
    pub current_lines: Vec<String>,
    pub base_lines: Option<Vec<String>>,
    pub incoming_lines: Vec<String>,
    pub current_start_line: usize,
    pub incoming_start_line: usize,
    pub choice: ConflictHunkChoice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictSegment {
    Common {
        lines: Vec<String>,
        current_start_line: usize,
        incoming_start_line: usize,
    },
    Conflict(ConflictHunk),
}

static NEXT_CONFLICT_MODEL_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConflictUndoSnapshot {
    choices: Vec<ConflictHunkChoice>,
    manual_override: Option<String>,
    active_hunk: Option<usize>,
}

const MAX_CONFLICT_UNDO_HISTORY: usize = 100;

#[derive(Clone, Debug, Default)]
pub struct ThreeWayConflictModel {
    pub id: u64,
    pub segments: Vec<ConflictSegment>,
    pub trailing_newline: bool,
    pub has_base_stage: bool,
    pub active_hunk: Option<usize>,
    pub manual_override: Option<String>,
    undo_stack: VecDeque<ConflictUndoSnapshot>,
    redo_stack: VecDeque<ConflictUndoSnapshot>,
}

impl ThreeWayConflictModel {
    pub fn parse(working_text: &str, stages: Option<&ConflictStages>) -> Self {
        Self::parse_with_base(
            working_text,
            stages.and_then(|s| s.base.as_deref().map(String::as_str)),
        )
    }

    pub fn parse_with_base(working_text: &str, base_text: Option<&str>) -> Self {
        let trailing_newline = working_text.ends_with('\n');
        let raw_lines: Vec<String> = working_text
            .lines()
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
            .collect();

        let mut segments = Vec::new();
        let mut common_buf: Vec<String> = Vec::new();
        let mut current_line_no = 1usize;
        let mut incoming_line_no = 1usize;
        let mut common_curr_start = 1usize;
        let mut common_inc_start = 1usize;
        let mut hunk_index = 0usize;

        let flush_common = |segments: &mut Vec<ConflictSegment>,
                            buf: &mut Vec<String>,
                            curr_start: usize,
                            inc_start: usize| {
            if !buf.is_empty() {
                segments.push(ConflictSegment::Common {
                    lines: std::mem::take(buf),
                    current_start_line: curr_start,
                    incoming_start_line: inc_start,
                });
            }
        };

        let mut i = 0;
        while i < raw_lines.len() {
            let line = &raw_lines[i];
            if line.starts_with("<<<<<<<") {
                let start_i = i;
                let current_label = line.trim_start_matches('<').trim().to_owned();
                let mut current_lines = Vec::new();
                let mut base_label = None;
                let mut base_lines: Option<Vec<String>> = None;
                let mut incoming_lines = Vec::new();
                let mut incoming_label = String::new();

                #[derive(Clone, Copy, PartialEq, Eq)]
                enum ParsePhase {
                    Current,
                    Base,
                    Incoming,
                }
                let mut phase = ParsePhase::Current;
                let mut closed = false;
                i += 1;
                while i < raw_lines.len() {
                    let l = &raw_lines[i];
                    if l.starts_with("<<<<<<<") {
                        // A nested/stray start marker means the previous `<<<<<<<` block was
                        // unclosed; abort it as plain common lines so the valid hunk at `i` parses.
                        break;
                    } else if phase == ParsePhase::Current && l.starts_with("|||||||") {
                        base_label = Some(l.trim_start_matches('|').trim().to_owned());
                        base_lines = Some(Vec::new());
                        phase = ParsePhase::Base;
                    } else if (phase == ParsePhase::Current || phase == ParsePhase::Base)
                        && l.starts_with("=======")
                        && l.trim_start_matches('=').trim().is_empty()
                    {
                        phase = ParsePhase::Incoming;
                    } else if phase == ParsePhase::Incoming && l.starts_with(">>>>>>>") {
                        incoming_label = l.trim_start_matches('>').trim().to_owned();
                        closed = true;
                        i += 1;
                        break;
                    } else {
                        match phase {
                            ParsePhase::Current => current_lines.push(l.clone()),
                            ParsePhase::Base => {
                                if let Some(b) = base_lines.as_mut() {
                                    b.push(l.clone());
                                }
                            }
                            ParsePhase::Incoming => incoming_lines.push(l.clone()),
                        }
                    }
                    i += 1;
                }

                if closed {
                    flush_common(
                        &mut segments,
                        &mut common_buf,
                        common_curr_start,
                        common_inc_start,
                    );
                    let hunk_curr_start = current_line_no;
                    let hunk_inc_start = incoming_line_no;
                    current_line_no += current_lines.len();
                    incoming_line_no += incoming_lines.len();
                    segments.push(ConflictSegment::Conflict(ConflictHunk {
                        index: hunk_index,
                        current_label: if current_label.is_empty() {
                            "HEAD".to_owned()
                        } else {
                            current_label
                        },
                        base_label,
                        incoming_label: if incoming_label.is_empty() {
                            "Incoming".to_owned()
                        } else {
                            incoming_label
                        },
                        current_lines,
                        base_lines,
                        incoming_lines,
                        current_start_line: hunk_curr_start,
                        incoming_start_line: hunk_inc_start,
                        choice: ConflictHunkChoice::Unresolved,
                    }));
                    hunk_index += 1;
                    common_curr_start = current_line_no;
                    common_inc_start = incoming_line_no;
                    continue;
                } else {
                    // Malformed / unclosed conflict block: treat as common text.
                    i = start_i;
                }
            }

            if common_buf.is_empty() {
                common_curr_start = current_line_no;
                common_inc_start = incoming_line_no;
            }
            common_buf.push(raw_lines[i].clone());
            current_line_no += 1;
            incoming_line_no += 1;
            i += 1;
        }
        flush_common(
            &mut segments,
            &mut common_buf,
            common_curr_start,
            common_inc_start,
        );

        let has_base_stage = base_text.is_some()
            || segments.iter().any(|seg| {
                matches!(
                    seg,
                    ConflictSegment::Conflict(h) if h.base_lines.is_some()
                )
            });

        if let Some(base_text) = base_text {
            populate_missing_base_hunks(&mut segments, base_text);
        }

        let active_hunk = (hunk_index > 0).then_some(0);
        Self {
            id: NEXT_CONFLICT_MODEL_ID.fetch_add(1, Ordering::Relaxed),
            segments,
            trailing_newline,
            has_base_stage,
            active_hunk,
            manual_override: None,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
        }
    }

    fn snapshot_state(&self) -> ConflictUndoSnapshot {
        let choices = self
            .segments
            .iter()
            .filter_map(|seg| match seg {
                ConflictSegment::Conflict(hunk) => Some(hunk.choice),
                ConflictSegment::Common { .. } => None,
            })
            .collect();
        ConflictUndoSnapshot {
            choices,
            manual_override: self.manual_override.clone(),
            active_hunk: self.active_hunk,
        }
    }

    fn restore_snapshot(&mut self, snapshot: ConflictUndoSnapshot) {
        let mut choice_iter = snapshot.choices.into_iter();
        for seg in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = seg
                && let Some(choice) = choice_iter.next()
            {
                hunk.choice = choice;
            }
        }
        self.manual_override = snapshot.manual_override;
        self.active_hunk = snapshot.active_hunk;
    }

    fn push_undo_snapshot(&mut self) {
        let snap = self.snapshot_state();
        if self.undo_stack.back() == Some(&snap) {
            return;
        }
        if self.undo_stack.len() >= MAX_CONFLICT_UNDO_HISTORY {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(snap);
        self.redo_stack.clear();
    }

    pub fn has_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn has_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop_back() else {
            return false;
        };
        let current = self.snapshot_state();
        self.redo_stack.push_back(current);
        self.restore_snapshot(prev);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop_back() else {
            return false;
        };
        let current = self.snapshot_state();
        self.undo_stack.push_back(current);
        self.restore_snapshot(next);
        true
    }

    pub fn clear_manual_override(&mut self) {
        if self.manual_override.is_some() {
            self.push_undo_snapshot();
            self.manual_override = None;
        }
    }

    pub fn total_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(_)))
            .count()
    }

    pub fn resolved_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(h) if h.choice.is_resolved()))
            .count()
    }

    pub fn toggle_side(&mut self, hunk_index: usize, side: ConflictSide) {
        let found = self
            .segments
            .iter()
            .any(|seg| matches!(seg, ConflictSegment::Conflict(hunk) if hunk.index == hunk_index));
        if !found {
            return;
        }
        self.push_undo_snapshot();
        for seg in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = seg
                && hunk.index == hunk_index
            {
                hunk.choice = hunk.choice.toggle(side);
                self.active_hunk = Some(hunk_index);
                self.manual_override = None;
                break;
            }
        }
    }

    pub fn set_choice(&mut self, hunk_index: usize, choice: ConflictHunkChoice) {
        let changed = self.segments.iter().any(|seg| {
            matches!(
                seg,
                ConflictSegment::Conflict(hunk)
                    if hunk.index == hunk_index
                        && (hunk.choice != choice || self.manual_override.is_some())
            )
        });
        if !changed {
            return;
        }
        self.push_undo_snapshot();
        for seg in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = seg
                && hunk.index == hunk_index
            {
                hunk.choice = choice;
                self.active_hunk = Some(hunk_index);
                self.manual_override = None;
                break;
            }
        }
    }

    pub fn apply_all(&mut self, choice: ConflictHunkChoice) {
        let changed = self.manual_override.is_some()
            || self
                .segments
                .iter()
                .any(|seg| matches!(seg, ConflictSegment::Conflict(hunk) if hunk.choice != choice));
        if !changed {
            return;
        }
        self.push_undo_snapshot();
        for seg in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = seg {
                hunk.choice = choice;
            }
        }
        self.manual_override = None;
    }

    pub fn next_unresolved(&mut self, forward: bool) -> Option<usize> {
        let unresolved: Vec<usize> = self
            .segments
            .iter()
            .filter_map(|seg| match seg {
                ConflictSegment::Conflict(h) if !h.choice.is_resolved() => Some(h.index),
                _ => None,
            })
            .collect();
        if unresolved.is_empty() {
            return None;
        }
        let (&first, &last) = (unresolved.first()?, unresolved.last()?);
        let target = match self.active_hunk {
            None => {
                if forward {
                    first
                } else {
                    last
                }
            }
            Some(current) => {
                if forward {
                    unresolved
                        .iter()
                        .copied()
                        .find(|&ix| ix > current)
                        .unwrap_or(first)
                } else {
                    unresolved
                        .iter()
                        .copied()
                        .rev()
                        .find(|&ix| ix < current)
                        .unwrap_or(last)
                }
            }
        };
        self.active_hunk = Some(target);
        Some(target)
    }

    pub fn assemble_result(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        for seg in &self.segments {
            match seg {
                ConflictSegment::Common { lines, .. } => out.extend(lines.iter().cloned()),
                ConflictSegment::Conflict(hunk) => match hunk.choice {
                    ConflictHunkChoice::Unresolved => {
                        out.push(format!("<<<<<<< {}", hunk.current_label));
                        out.extend(hunk.current_lines.iter().cloned());
                        if let Some(base) = &hunk.base_lines {
                            out.push(format!(
                                "||||||| {}",
                                hunk.base_label.as_deref().unwrap_or("base")
                            ));
                            out.extend(base.iter().cloned());
                        }
                        out.push("=======".to_owned());
                        out.extend(hunk.incoming_lines.iter().cloned());
                        out.push(format!(">>>>>>> {}", hunk.incoming_label));
                    }
                    ConflictHunkChoice::Current => {
                        out.extend(hunk.current_lines.iter().cloned());
                    }
                    ConflictHunkChoice::Incoming => {
                        out.extend(hunk.incoming_lines.iter().cloned());
                    }
                    ConflictHunkChoice::BothCurrentFirst => {
                        out.extend(hunk.current_lines.iter().cloned());
                        out.extend(hunk.incoming_lines.iter().cloned());
                    }
                    ConflictHunkChoice::BothIncomingFirst => {
                        out.extend(hunk.incoming_lines.iter().cloned());
                        out.extend(hunk.current_lines.iter().cloned());
                    }
                },
            }
        }
        let mut joined = out.join("\n");
        if self.trailing_newline && !joined.is_empty() {
            joined.push('\n');
        }
        joined
    }

    pub fn live_result(&self) -> String {
        self.manual_override
            .clone()
            .unwrap_or_else(|| self.assemble_result())
    }

    pub fn has_conflict_markers(text: &str) -> bool {
        text.lines().any(|line| {
            let l = line.strip_suffix('\r').unwrap_or(line);
            l.starts_with("<<<<<<<")
                || l.starts_with("|||||||")
                || (l.starts_with("=======") && l.trim_start_matches('=').trim().is_empty())
                || l.starts_with(">>>>>>>")
        })
    }

    pub fn is_ready_to_save(&self) -> bool {
        if let Some(text) = self.manual_override.as_deref() {
            return !Self::has_conflict_markers(text);
        }
        let line_is_marker = |line: &str| {
            let l = line.strip_suffix('\r').unwrap_or(line);
            l.starts_with("<<<<<<<")
                || l.starts_with("|||||||")
                || (l.starts_with("=======") && l.trim_start_matches('=').trim().is_empty())
                || l.starts_with(">>>>>>>")
        };
        for seg in &self.segments {
            match seg {
                ConflictSegment::Common { lines, .. } => {
                    if lines.iter().any(|l| line_is_marker(l)) {
                        return false;
                    }
                }
                ConflictSegment::Conflict(hunk) => match hunk.choice {
                    ConflictHunkChoice::Unresolved => return false,
                    ConflictHunkChoice::Current => {
                        if hunk.current_lines.iter().any(|l| line_is_marker(l)) {
                            return false;
                        }
                    }
                    ConflictHunkChoice::Incoming => {
                        if hunk.incoming_lines.iter().any(|l| line_is_marker(l)) {
                            return false;
                        }
                    }
                    ConflictHunkChoice::BothCurrentFirst
                    | ConflictHunkChoice::BothIncomingFirst => {
                        if hunk.current_lines.iter().any(|l| line_is_marker(l))
                            || hunk.incoming_lines.iter().any(|l| line_is_marker(l))
                        {
                            return false;
                        }
                    }
                },
            }
        }
        true
    }
}

/// Aligns each conflict hunk without inline `|||||||` markers against the Git
/// stage-1 (`:1:`) Base text by matching surrounding unchanged context lines.
fn populate_missing_base_hunks(segments: &mut [ConflictSegment], base_text: &str) {
    let base_lines: Vec<String> = base_text
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        .collect();
    if base_lines.is_empty() {
        return;
    }

    let mut base_cursor = 0usize;
    let len = segments.len();
    for idx in 0..len {
        base_cursor = base_cursor.min(base_lines.len());
        if let ConflictSegment::Common { lines, .. } = &segments[idx] {
            if let Some(pos) = find_subslice(&base_lines, base_cursor, lines) {
                base_cursor = (pos + lines.len()).min(base_lines.len());
            } else if let Some(last) = lines.last()
                && let Some(tail) = base_lines.get(base_cursor..)
                && let Some(rel) = tail.iter().position(|l| l == last)
            {
                base_cursor = (base_cursor + rel + 1).min(base_lines.len());
            }
            continue;
        }

        let needs_base = matches!(
            &segments[idx],
            ConflictSegment::Conflict(h) if h.base_lines.is_none()
        );
        if !needs_base {
            continue;
        }

        let next_common_lines = segments.get(idx + 1).and_then(|seg| match seg {
            ConflictSegment::Common { lines, .. } => Some(lines.as_slice()),
            _ => None,
        });

        let end_in_base = match next_common_lines {
            Some(next_lines) => find_subslice(&base_lines, base_cursor, next_lines)
                .or_else(|| {
                    let tail = base_lines.get(base_cursor..)?;
                    next_lines.first().and_then(|first| {
                        tail.iter()
                            .position(|l| l == first)
                            .map(|rel| base_cursor + rel)
                    })
                })
                .unwrap_or(base_lines.len()),
            None => base_lines.len(),
        }
        .clamp(base_cursor, base_lines.len());

        if let ConflictSegment::Conflict(hunk) = &mut segments[idx] {
            hunk.base_lines = Some(base_lines[base_cursor..end_in_base].to_vec());
            hunk.base_label = Some("Base".to_owned());
        }
        base_cursor = end_in_base;
    }
}

fn find_subslice(haystack: &[String], start: usize, needle: &[String]) -> Option<usize> {
    if needle.is_empty() || start > haystack.len() {
        return None;
    }
    let anchor_len = needle.len().min(6);
    let anchor = &needle[..anchor_len];
    if anchor.len() > haystack.len().saturating_sub(start) {
        return None;
    }
    (start..=haystack.len() - anchor.len())
        .find(|&pos| haystack[pos..pos + anchor.len()] == *anchor)
}

/// Marks lines in `side_lines` that do not appear in `base_lines` so the UI can
/// visually highlight what each branch added or changed relative to Base.
pub fn changed_relative_to_base(base_lines: &[String], side_lines: &[String]) -> Vec<bool> {
    let base_set: HashSet<&str> = base_lines.iter().map(String::as_str).collect();
    side_lines
        .iter()
        .map(|line| !base_set.contains(line.as_str()))
        .collect()
}

#[derive(Clone)]
pub struct ConflictPaneScroll {
    pub vertical: UniformListScrollHandle,
    pub horizontal: ScrollHandle,
    pub(crate) ongoing_scroll: Rc<std::cell::RefCell<gpui_kit::OngoingScroll>>,
    pub(crate) caret: Rc<std::cell::RefCell<ConflictCaretState>>,
    pub(crate) selection: Rc<std::cell::RefCell<ConflictSelectionState>>,
    pub(crate) folded_lines: Rc<std::cell::RefCell<HashSet<(ConflictSide, usize)>>>,
    pub(crate) gutter_hovered: Rc<std::cell::Cell<bool>>,
}

impl Default for ConflictPaneScroll {
    fn default() -> Self {
        Self::new()
    }
}

impl ConflictPaneScroll {
    pub fn new() -> Self {
        Self {
            vertical: UniformListScrollHandle::new(),
            horizontal: ScrollHandle::new(),
            ongoing_scroll: Rc::new(std::cell::RefCell::new(gpui_kit::OngoingScroll::default())),
            caret: Rc::new(std::cell::RefCell::new(ConflictCaretState::default())),
            selection: Rc::new(std::cell::RefCell::new(ConflictSelectionState::default())),
            folded_lines: Rc::new(std::cell::RefCell::new(HashSet::new())),
            gutter_hovered: Rc::new(std::cell::Cell::new(false)),
        }
    }

    pub fn selected_text(&self) -> String {
        self.selection.borrow().selected_text()
    }

    pub fn selection_contains_line(&self, side: ConflictSide, line_no: usize) -> bool {
        self.selection.borrow().contains_line(side, line_no)
    }
}

pub type ConflictHunkSideCallback =
    Rc<dyn Fn(usize, ConflictSide, &mut Window, &mut gpui_kit::App)>;
pub type ConflictHunkChoiceCallback =
    Rc<dyn Fn(usize, ConflictHunkChoice, &mut Window, &mut gpui_kit::App)>;
pub type ConflictActionCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;
pub type ConflictLineClickCallback =
    Rc<dyn Fn(ConflictSide, usize, &mut Window, &mut gpui_kit::App)>;
pub type ConflictWordSelectCallback =
    Rc<dyn Fn(ConflictSide, usize, usize, String, &mut Window, &mut gpui_kit::App)>;
pub type ConflictLineTrailingRenderFn =
    Rc<dyn Fn(ConflictSide, usize, Pixels, &mut Window, &mut gpui_kit::App) -> Option<AnyElement>>;
pub type ConflictLineContextMenuCallback = Rc<
    dyn Fn(
        ConflictSide,
        usize,
        String,
        Option<usize>,
        gpui_kit::component::menu::PopupMenu,
        &mut Window,
        &mut gpui_kit::Context<gpui_kit::component::menu::PopupMenu>,
    ) -> gpui_kit::component::menu::PopupMenu,
>;

pub struct ConflictWorkspaceProps<'a> {
    pub path: Option<&'a Path>,
    pub mode: ConflictViewMode,
    pub show_base: bool,
    pub inline_editing: bool,
    pub busy: bool,
    pub model: &'a ThreeWayConflictModel,
    pub result_textarea: &'a Entity<EditorState>,
    pub cursor: Option<(ConflictSide, usize)>,
    pub focus_handle: Option<&'a gpui_kit::FocusHandle>,
    pub current_scroll: &'a ConflictPaneScroll,
    pub incoming_scroll: &'a ConflictPaneScroll,
    pub span_highlights: &'a [DiffSpanHighlight],
    pub search_overlays: Vec<AnyElement>,
    pub result_search_overlay: Option<AnyElement>,
    pub font_size: Pixels,
    pub ui_zoom: f32,
    pub labels: &'a ConflictEditorLabels,
    pub render_line_trailing: Option<ConflictLineTrailingRenderFn>,
}

pub struct ConflictWorkspaceCallbacks {
    pub on_toggle_side: ConflictHunkSideCallback,
    pub on_set_choice: ConflictHunkChoiceCallback,
    pub on_sync_result_from_choices: ConflictActionCallback,
    pub on_toggle_inline_editing: ConflictActionCallback,
    pub on_click_line: ConflictLineClickCallback,
    pub on_select_word: ConflictWordSelectCallback,
    pub on_line_context_menu: Option<ConflictLineContextMenuCallback>,
    pub on_request_redraw: Option<crate::RedrawCallback>,
}
