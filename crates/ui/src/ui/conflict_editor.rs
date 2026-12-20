use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_git_types::ConflictStages;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffSide, DiffSpanHighlight};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, MouseButton, Pixels, ScrollHandle, SharedString,
    UniformListScrollHandle, Window, div, px, relative,
};

use crate::settings::ConflictViewMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

        let has_base_stage = stages.and_then(|s| s.base.as_ref()).is_some()
            || segments.iter().any(|seg| {
                matches!(
                    seg,
                    ConflictSegment::Conflict(h) if h.base_lines.is_some()
                )
            });

        if let Some(base_text) = stages.and_then(|s| s.base.as_deref()) {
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
        }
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
}

pub struct ConflictWorkspaceCallbacks {
    pub on_toggle_side: ConflictHunkSideCallback,
    pub on_set_choice: ConflictHunkChoiceCallback,
    pub on_sync_result_from_choices: ConflictActionCallback,
    pub on_toggle_inline_editing: ConflictActionCallback,
    pub on_click_line: ConflictLineClickCallback,
    pub on_select_word: ConflictWordSelectCallback,
    pub on_line_context_menu: Option<ConflictLineContextMenuCallback>,
    pub on_request_redraw: Option<super::RedrawCallback>,
}

struct CachedSideHighlighter {
    model_id: u64,
    side_id: u8,
    highlighter: Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    line_ranges: Arc<HashMap<usize, Range<usize>>>,
    max_line_no: usize,
}

#[derive(Clone)]
enum SideDisplayRow {
    CommonLine {
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    HunkHeader {
        hunk_index: usize,
        side_label: SharedString,
    },
    BaseHeader,
    BaseEmpty,
    BaseLine {
        line_no: usize,
        text: SharedString,
    },
    HunkEmpty {
        hunk_index: usize,
    },
    HunkLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
        changed_from_base: bool,
    },
}

struct CachedSideRows {
    model_id: u64,
    side_id: u8,
    show_base: bool,
    rows: Arc<Vec<SideDisplayRow>>,
    max_line_chars: usize,
    line_to_row: Arc<HashMap<usize, usize>>,
    hunk_to_row: Arc<HashMap<usize, usize>>,
}

#[derive(Clone)]
struct CachedInlineRows {
    rows: Arc<Vec<InlineDisplayRow>>,
    max_line_chars: usize,
    hunk_to_row: Arc<HashMap<usize, usize>>,
    overview_markers: Arc<Vec<ConflictOverviewMarker>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct InlineRowsCacheKey {
    model_id: u64,
    show_base: bool,
    choices_hash: u64,
    current_ranges_len: usize,
    incoming_ranges_len: usize,
}

thread_local! {
    static CONFLICT_HL_CACHE: RefCell<Vec<CachedSideHighlighter>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_ROWS_CACHE: RefCell<Vec<CachedSideRows>> = const { RefCell::new(Vec::new()) };
    static CONFLICT_INLINE_ROWS_CACHE: RefCell<lru::LruCache<InlineRowsCacheKey, CachedInlineRows>> =
        RefCell::new(lru::LruCache::new(NonZeroUsize::new(4).expect("non-zero capacity")));
}

pub fn clear_conflict_editor_caches() {
    CONFLICT_HL_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
    CONFLICT_INLINE_ROWS_CACHE.with(|cache| cache.borrow_mut().clear());
}

type SideHighlighterResult = (
    Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    Arc<HashMap<usize, Range<usize>>>,
    usize,
);

fn side_highlighter_for(
    path: Option<&Path>,
    side: ConflictSide,
    model: &ThreeWayConflictModel,
) -> SideHighlighterResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    if model.id != 0 {
        let hit = CONFLICT_HL_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|e| e.model_id == model.id && e.side_id == side_id)
                .map(|e| {
                    (
                        e.highlighter.clone(),
                        Arc::clone(&e.line_ranges),
                        e.max_line_no,
                    )
                })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let lang = path.and_then(super::language::detect_language);
    let mut full_text = String::new();
    let mut line_ranges = HashMap::new();
    let mut max_line_no = 1usize;
    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                incoming_start_line,
            } => {
                let start_no = match side {
                    ConflictSide::Current => *current_start_line,
                    ConflictSide::Incoming => *incoming_start_line,
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_no = max_line_no.max(line_no);
                    if lang.is_some() {
                        let start = full_text.len();
                        full_text.push_str(line);
                        let end = full_text.len();
                        full_text.push('\n');
                        line_ranges.insert(line_no, start..end);
                    }
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let (lines, start_no) = match side {
                    ConflictSide::Current => (&hunk.current_lines, hunk.current_start_line),
                    ConflictSide::Incoming => (&hunk.incoming_lines, hunk.incoming_start_line),
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_no = max_line_no.max(line_no);
                    if lang.is_some() {
                        let start = full_text.len();
                        full_text.push_str(line);
                        let end = full_text.len();
                        full_text.push('\n');
                        line_ranges.insert(line_no, start..end);
                    }
                }
            }
        }
    }
    // Skip tree-sitter parsing on huge files (> 1 MB) to keep conflict opening instant.
    let hl = if full_text.len() <= 1024 * 1024 {
        lang.map(|lang| {
            if lang == "vue" || lang == "scss" {
                crate::app::register_extra_languages();
            }
            let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(&lang);
            let rope = gpui_kit::component::Rope::from_str(&full_text);
            hl.update(None, &rope, None);
            Arc::new(hl)
        })
    } else {
        None
    };
    let line_ranges = Arc::new(line_ranges);
    if model.id != 0 {
        CONFLICT_HL_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 4 {
                cache.remove(0);
            }
            cache.push(CachedSideHighlighter {
                model_id: model.id,
                side_id,
                highlighter: hl.clone(),
                line_ranges: Arc::clone(&line_ranges),
                max_line_no,
            });
        });
    }
    (hl, line_ranges, max_line_no)
}

type SideDisplayRowsResult = (
    Arc<Vec<SideDisplayRow>>,
    usize,
    Arc<HashMap<usize, usize>>,
    Arc<HashMap<usize, usize>>,
);

fn side_display_rows_for(
    side: ConflictSide,
    show_base: bool,
    model: &ThreeWayConflictModel,
    line_ranges: &HashMap<usize, Range<usize>>,
) -> SideDisplayRowsResult {
    let side_id: u8 = match side {
        ConflictSide::Current => 0,
        ConflictSide::Incoming => 1,
    };
    if model.id != 0 {
        let hit = CONFLICT_ROWS_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|e| {
                    e.model_id == model.id && e.side_id == side_id && e.show_base == show_base
                })
                .map(|e| {
                    (
                        Arc::clone(&e.rows),
                        e.max_line_chars,
                        Arc::clone(&e.line_to_row),
                        Arc::clone(&e.hunk_to_row),
                    )
                })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut rows = Vec::new();
    let mut max_line_chars = 0usize;
    let mut line_to_row = HashMap::new();
    let mut hunk_to_row = HashMap::new();

    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                incoming_start_line,
            } => {
                let start_no = match side {
                    ConflictSide::Current => *current_start_line,
                    ConflictSide::Incoming => *incoming_start_line,
                };
                for (offset, line) in lines.iter().enumerate() {
                    let line_no = start_no + offset;
                    max_line_chars = max_line_chars.max(line.chars().count());
                    line_to_row.insert(line_no, rows.len());
                    rows.push(SideDisplayRow::CommonLine {
                        line_no,
                        text: SharedString::from(line.clone()),
                        byte_range: line_ranges.get(&line_no).cloned(),
                    });
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let (hunk_lines, start_no, side_label) = match side {
                    ConflictSide::Current => (
                        &hunk.current_lines,
                        hunk.current_start_line,
                        hunk.current_label.as_str(),
                    ),
                    ConflictSide::Incoming => (
                        &hunk.incoming_lines,
                        hunk.incoming_start_line,
                        hunk.incoming_label.as_str(),
                    ),
                };
                hunk_to_row.insert(hunk.index, rows.len());
                rows.push(SideDisplayRow::HunkHeader {
                    hunk_index: hunk.index,
                    side_label: SharedString::from(side_label.to_owned()),
                });

                if show_base && let Some(base_lines) = hunk.base_lines.as_deref() {
                    rows.push(SideDisplayRow::BaseHeader);
                    if base_lines.is_empty() {
                        rows.push(SideDisplayRow::BaseEmpty);
                    } else {
                        for (b_ix, b_line) in base_lines.iter().enumerate() {
                            max_line_chars = max_line_chars.max(b_line.chars().count());
                            rows.push(SideDisplayRow::BaseLine {
                                line_no: b_ix + 1,
                                text: SharedString::from(b_line.clone()),
                            });
                        }
                    }
                }

                if hunk_lines.is_empty() {
                    rows.push(SideDisplayRow::HunkEmpty {
                        hunk_index: hunk.index,
                    });
                } else {
                    let base_diff = hunk
                        .base_lines
                        .as_deref()
                        .map(|base| changed_relative_to_base(base, hunk_lines));
                    for (l_ix, line) in hunk_lines.iter().enumerate() {
                        let line_no = start_no + l_ix;
                        max_line_chars = max_line_chars.max(line.chars().count());
                        line_to_row.insert(line_no, rows.len());
                        let changed_from_base = base_diff
                            .as_ref()
                            .and_then(|flags| flags.get(l_ix).copied())
                            .unwrap_or(false);
                        rows.push(SideDisplayRow::HunkLine {
                            hunk_index: hunk.index,
                            line_no,
                            text: SharedString::from(line.clone()),
                            byte_range: line_ranges.get(&line_no).cloned(),
                            changed_from_base,
                        });
                    }
                }
            }
        }
    }

    let rows = Arc::new(rows);
    let line_to_row = Arc::new(line_to_row);
    let hunk_to_row = Arc::new(hunk_to_row);
    if model.id != 0 {
        CONFLICT_ROWS_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= 6 {
                cache.remove(0);
            }
            cache.push(CachedSideRows {
                model_id: model.id,
                side_id,
                show_base,
                rows: Arc::clone(&rows),
                max_line_chars,
                line_to_row: Arc::clone(&line_to_row),
                hunk_to_row: Arc::clone(&hunk_to_row),
            });
        });
    }
    (rows, max_line_chars, line_to_row, hunk_to_row)
}

pub fn conflict_row_index_for_line(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
    line_no: usize,
) -> Option<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (_, _, line_to_row, _) = side_display_rows_for(side, show_base, model, &line_ranges);
    line_to_row.get(&line_no).copied()
}

pub fn conflict_row_index_for_hunk(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
    hunk_index: usize,
) -> Option<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (_, _, _, hunk_to_row) = side_display_rows_for(side, show_base, model, &line_ranges);
    hunk_to_row.get(&hunk_index).copied()
}

#[derive(Clone)]
enum InlineDisplayRow {
    CommonLine {
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    HunkHeader {
        hunk_index: usize,
        current_label: SharedString,
        incoming_label: SharedString,
        choice: ConflictHunkChoice,
    },
    SectionLabel {
        #[allow(dead_code)]
        hunk_index: usize,
        side: Option<ConflictSide>,
        label: SharedString,
    },
    CurrentLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    BaseLine {
        line_no: usize,
        text: SharedString,
    },
    IncomingLine {
        hunk_index: usize,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    ResolvedLine {
        hunk_index: usize,
        side: ConflictSide,
        line_no: usize,
        text: SharedString,
        byte_range: Option<Range<usize>>,
    },
    EmptyNote {
        label: SharedString,
    },
}

fn inline_choices_hash(model: &ThreeWayConflictModel) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for seg in &model.segments {
        if let ConflictSegment::Conflict(hunk) = seg {
            (hunk.choice as u8).hash(&mut hasher);
        }
    }
    hasher.finish()
}

type InlineDisplayRowsResult = (
    Arc<Vec<InlineDisplayRow>>,
    usize,
    Arc<HashMap<usize, usize>>,
    Arc<Vec<ConflictOverviewMarker>>,
);

fn inline_display_rows_for(
    show_base: bool,
    model: &ThreeWayConflictModel,
    current_ranges: &HashMap<usize, Range<usize>>,
    incoming_ranges: &HashMap<usize, Range<usize>>,
) -> InlineDisplayRowsResult {
    let cache_key = (model.id != 0).then(|| InlineRowsCacheKey {
        model_id: model.id,
        show_base,
        choices_hash: inline_choices_hash(model),
        current_ranges_len: current_ranges.len(),
        incoming_ranges_len: incoming_ranges.len(),
    });
    if let Some(key) = cache_key {
        let hit = CONFLICT_INLINE_ROWS_CACHE.with(|cache| {
            cache.borrow_mut().get(&key).map(|entry| {
                (
                    Arc::clone(&entry.rows),
                    entry.max_line_chars,
                    Arc::clone(&entry.hunk_to_row),
                    Arc::clone(&entry.overview_markers),
                )
            })
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let mut rows = Vec::new();
    let mut max_line_chars = 0usize;
    let mut hunk_to_row = HashMap::new();

    for seg in &model.segments {
        match seg {
            ConflictSegment::Common {
                lines,
                current_start_line,
                ..
            } => {
                for (ix, line) in lines.iter().enumerate() {
                    let line_no = current_start_line + ix;
                    max_line_chars = max_line_chars.max(line.chars().count());
                    rows.push(InlineDisplayRow::CommonLine {
                        line_no,
                        text: SharedString::from(line.clone()),
                        byte_range: current_ranges.get(&line_no).cloned(),
                    });
                }
            }
            ConflictSegment::Conflict(hunk) => {
                hunk_to_row.insert(hunk.index, rows.len());
                rows.push(InlineDisplayRow::HunkHeader {
                    hunk_index: hunk.index,
                    current_label: SharedString::from(hunk.current_label.clone()),
                    incoming_label: SharedString::from(hunk.incoming_label.clone()),
                    choice: hunk.choice,
                });

                match hunk.choice {
                    ConflictHunkChoice::Unresolved => {
                        rows.push(InlineDisplayRow::SectionLabel {
                            hunk_index: hunk.index,
                            side: Some(ConflictSide::Current),
                            label: SharedString::from(format!(
                                "{} ({})",
                                crate::t!("conflict.pane_current"),
                                hunk.current_label
                            )),
                        });
                        if hunk.current_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::CurrentLine {
                                    hunk_index: hunk.index,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: current_ranges.get(&line_no).cloned(),
                                });
                            }
                        }

                        if show_base && let Some(base_lines) = hunk.base_lines.as_deref() {
                            rows.push(InlineDisplayRow::SectionLabel {
                                hunk_index: hunk.index,
                                side: None,
                                label: SharedString::from(
                                    crate::t!("conflict.base_ancestor").to_string(),
                                ),
                            });
                            if base_lines.is_empty() {
                                rows.push(InlineDisplayRow::EmptyNote {
                                    label: SharedString::from(
                                        crate::t!("conflict.base_empty").to_string(),
                                    ),
                                });
                            } else {
                                for (ix, line) in base_lines.iter().enumerate() {
                                    max_line_chars = max_line_chars.max(line.chars().count());
                                    rows.push(InlineDisplayRow::BaseLine {
                                        line_no: ix + 1,
                                        text: SharedString::from(line.clone()),
                                    });
                                }
                            }
                        }

                        rows.push(InlineDisplayRow::SectionLabel {
                            hunk_index: hunk.index,
                            side: Some(ConflictSide::Incoming),
                            label: SharedString::from(format!(
                                "{} ({})",
                                crate::t!("conflict.pane_incoming"),
                                hunk.incoming_label
                            )),
                        });
                        if hunk.incoming_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::IncomingLine {
                                    hunk_index: hunk.index,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: incoming_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::Current => {
                        if hunk.current_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.current_lines.iter().enumerate() {
                                let line_no = hunk.current_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::ResolvedLine {
                                    hunk_index: hunk.index,
                                    side: ConflictSide::Current,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: current_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::Incoming => {
                        if hunk.incoming_lines.is_empty() {
                            rows.push(InlineDisplayRow::EmptyNote {
                                label: SharedString::from(
                                    crate::t!("conflict.empty_side").to_string(),
                                ),
                            });
                        } else {
                            for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                                let line_no = hunk.incoming_start_line + ix;
                                max_line_chars = max_line_chars.max(line.chars().count());
                                rows.push(InlineDisplayRow::ResolvedLine {
                                    hunk_index: hunk.index,
                                    side: ConflictSide::Incoming,
                                    line_no,
                                    text: SharedString::from(line.clone()),
                                    byte_range: incoming_ranges.get(&line_no).cloned(),
                                });
                            }
                        }
                    }
                    ConflictHunkChoice::BothCurrentFirst => {
                        for (ix, line) in hunk.current_lines.iter().enumerate() {
                            let line_no = hunk.current_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Current,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: current_ranges.get(&line_no).cloned(),
                            });
                        }
                        for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                            let line_no = hunk.incoming_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Incoming,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: incoming_ranges.get(&line_no).cloned(),
                            });
                        }
                    }
                    ConflictHunkChoice::BothIncomingFirst => {
                        for (ix, line) in hunk.incoming_lines.iter().enumerate() {
                            let line_no = hunk.incoming_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Incoming,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: incoming_ranges.get(&line_no).cloned(),
                            });
                        }
                        for (ix, line) in hunk.current_lines.iter().enumerate() {
                            let line_no = hunk.current_start_line + ix;
                            max_line_chars = max_line_chars.max(line.chars().count());
                            rows.push(InlineDisplayRow::ResolvedLine {
                                hunk_index: hunk.index,
                                side: ConflictSide::Current,
                                line_no,
                                text: SharedString::from(line.clone()),
                                byte_range: current_ranges.get(&line_no).cloned(),
                            });
                        }
                    }
                }
            }
        }
    }

    let overview_markers = Arc::new(extract_inline_overview_markers(&rows));
    let rows = Arc::new(rows);
    let hunk_to_row = Arc::new(hunk_to_row);
    if let Some(key) = cache_key {
        CONFLICT_INLINE_ROWS_CACHE.with(|cache| {
            cache.borrow_mut().put(
                key,
                CachedInlineRows {
                    rows: Arc::clone(&rows),
                    max_line_chars,
                    hunk_to_row: Arc::clone(&hunk_to_row),
                    overview_markers: Arc::clone(&overview_markers),
                },
            );
        });
    }
    (rows, max_line_chars, hunk_to_row, overview_markers)
}

pub fn conflict_inline_row_index_for_hunk(
    model: &ThreeWayConflictModel,
    show_base: bool,
    hunk_index: usize,
) -> Option<usize> {
    let (_, current_ranges, _) = side_highlighter_for(None, ConflictSide::Current, model);
    let (_, incoming_ranges, _) = side_highlighter_for(None, ConflictSide::Incoming, model);
    let (_, _, hunk_to_row, _) =
        inline_display_rows_for(show_base, model, &current_ranges, &incoming_ranges);
    hunk_to_row.get(&hunk_index).copied()
}

pub fn conflict_side_line_numbers(
    model: &ThreeWayConflictModel,
    side: ConflictSide,
    show_base: bool,
) -> Vec<usize> {
    let (_, line_ranges, _) = side_highlighter_for(None, side, model);
    let (display_rows, _, _, _) = side_display_rows_for(side, show_base, model, &line_ranges);
    display_rows
        .iter()
        .filter_map(|row| match row {
            SideDisplayRow::CommonLine { line_no, .. }
            | SideDisplayRow::HunkLine { line_no, .. } => Some(*line_no),
            _ => None,
        })
        .collect()
}

pub fn step_sorted_line_numbers(
    lines: &[usize],
    current: Option<usize>,
    delta: isize,
) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let next_ix =
        match current.and_then(|line| lines.iter().position(|&candidate| candidate == line)) {
            Some(ix) => ix.saturating_add_signed(delta).min(lines.len() - 1),
            None if delta >= 0 => 0,
            None => lines.len() - 1,
        };
    Some(lines[next_ix])
}

struct CodeLineStyle<'a> {
    font_family: SharedString,
    font_size: Pixels,
    row_height: Pixels,
    line_number_width: Pixels,
    pane_origin_x: Rc<std::cell::Cell<Pixels>>,
    horizontal_scroll: ScrollHandle,
    highlighter: Option<&'a gpui_kit::component::highlighter::SyntaxHighlighter>,
    highlight_theme: &'a gpui_kit::component::highlighter::HighlightTheme,
    colors: ThemeColor,
}

pub fn render_conflict_workspace(
    props: ConflictWorkspaceProps<'_>,
    callbacks: ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let current_cursor = props
        .cursor
        .and_then(|(side, line)| (side == ConflictSide::Current).then_some(line));
    let incoming_cursor = props
        .cursor
        .and_then(|(side, line)| (side == ConflictSide::Incoming).then_some(line));
    let current_pane = render_side_pane(
        props.path,
        ConflictSide::Current,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        current_cursor,
        props.current_scroll,
        props.span_highlights,
        &callbacks,
        colors,
        cx,
    );
    let incoming_pane = render_side_pane(
        props.path,
        ConflictSide::Incoming,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        incoming_cursor,
        props.incoming_scroll,
        props.span_highlights,
        &callbacks,
        colors,
        cx,
    );
    let result_pane = render_result_pane(
        props.mode,
        props.busy,
        props.model,
        props.result_textarea,
        &callbacks,
        colors,
        cx,
    );

    let zoom = crate::app::current_ui_zoom(cx);
    let workspace = match props.mode {
        ConflictViewMode::TwoPlusOne => div()
            .debug_selector(|| "conflict-workspace-2plus1".into())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .when_some(props.focus_handle, |el, handle| {
                el.track_focus(handle).key_context("CodeCursorView")
            })
            .child(
                v_resizable("conflict-2plus1-v")
                    .child(
                        resizable_panel()
                            .size_range(px(120.0 * zoom)..px(4000.0))
                            .child(
                                h_resizable("conflict-2plus1-top-h")
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0 * zoom)..px(4000.0))
                                            .child(current_pane),
                                    )
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0 * zoom)..px(4000.0))
                                            .child(incoming_pane),
                                    ),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(120.0 * zoom)..px(4000.0))
                            .child(result_pane),
                    ),
            )
            .children(props.search_overlays),
        ConflictViewMode::ThreeColumn => div()
            .debug_selector(|| "conflict-workspace-3col".into())
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .when_some(props.focus_handle, |el, handle| {
                el.track_focus(handle).key_context("CodeCursorView")
            })
            .child(
                h_resizable("conflict-3col-h")
                    .child(
                        resizable_panel()
                            .size_range(px(160.0 * zoom)..px(4000.0))
                            .child(current_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(180.0 * zoom)..px(4000.0))
                            .child(result_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(160.0 * zoom)..px(4000.0))
                            .child(incoming_pane),
                    ),
            )
            .children(props.search_overlays),
        ConflictViewMode::Inline => {
            let inline_body = if props.inline_editing {
                result_pane
            } else {
                render_inline_pane(
                    props.path,
                    props.show_base,
                    props.busy,
                    props.model,
                    props.cursor,
                    props.current_scroll,
                    props.span_highlights,
                    &callbacks,
                    colors,
                    cx,
                )
            };
            div()
                .debug_selector(|| "conflict-workspace-inline".into())
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .size_full()
                .overflow_hidden()
                .bg(colors.background)
                .flex()
                .flex_col()
                .when_some(props.focus_handle, |el, handle| {
                    el.track_focus(handle).key_context("CodeCursorView")
                })
                .child(inline_body)
                .children(props.search_overlays)
        }
    };
    workspace.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_side_pane(
    path: Option<&Path>,
    side: ConflictSide,
    mode: ConflictViewMode,
    show_base: bool,
    busy: bool,
    model: &ThreeWayConflictModel,
    cursor_line: Option<usize>,
    scroll: &ConflictPaneScroll,
    span_highlights: &[DiffSpanHighlight],
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let (pane_id, title, accent, diff_side) = match side {
        ConflictSide::Current => (
            "conflict-pane-current",
            crate::t!("conflict.pane_current").to_string(),
            colors.info,
            DiffSide::Original,
        ),
        ConflictSide::Incoming => (
            "conflict-pane-incoming",
            crate::t!("conflict.pane_incoming").to_string(),
            colors.success,
            DiffSide::Modified,
        ),
    };
    let zoom = crate::app::current_ui_zoom(cx);
    let font_size = crate::app::current_code_diff_font_size(cx);
    let row_height = font_size * 1.6;
    let (highlighter, line_ranges, max_line_no) = side_highlighter_for(path, side, model);
    let (display_rows, max_line_chars, _, _) =
        side_display_rows_for(side, show_base, model, &line_ranges);
    let line_digits = max_line_no.max(1).ilog10() as usize + 1;
    let line_number_width = font_size * 0.72 * line_digits as f32 + px(16.0 * zoom);
    let content_width =
        (line_number_width + px(48.0 * zoom) + font_size * 0.64 * max_line_chars as f32)
            .max(px(360.0 * zoom));

    type SideLineSpans = Vec<(Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut spans_by_line: HashMap<usize, SideLineSpans> = HashMap::new();
    for h in span_highlights {
        if h.position().side() == diff_side {
            spans_by_line
                .entry(h.position().line())
                .or_default()
                .push((h.span().clone(), h.background()));
        }
    }
    let matched_spans = Arc::new(spans_by_line);

    let hunk_choices: Arc<Vec<ConflictHunkChoice>> = Arc::new(
        model
            .segments
            .iter()
            .filter_map(|seg| match seg {
                ConflictSegment::Conflict(hunk) => Some(hunk.choice),
                ConflictSegment::Common { .. } => None,
            })
            .collect(),
    );
    let active_hunk = model.active_hunk;
    let side_overview_markers = extract_side_overview_markers(&display_rows, &hunk_choices);
    let row_count = display_rows.len();
    let spacer_rows = crate::ui::diff_viewer::bottom_spacer_rows_for("conflict-side");
    let total_rows = row_count + spacer_rows;

    let vertical_scroll = scroll.vertical.clone();
    let horizontal_scroll = scroll.horizontal.clone();
    let horizontal_for_rows = scroll.horizontal.clone();
    let pane_origin_x = Rc::new(std::cell::Cell::new(px(0.0)));
    let pane_origin_for_canvas = Rc::clone(&pane_origin_x);
    let on_toggle = callbacks.on_toggle_side.clone();
    let on_set_choice = callbacks.on_set_choice.clone();
    let on_click_line = callbacks.on_click_line.clone();
    let on_select_word = callbacks.on_select_word.clone();
    let on_line_context_menu = callbacks.on_line_context_menu.clone();

    div()
        .debug_selector(move || pane_id.into())
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .h_7()
                .flex_shrink_0()
                .px_2p5()
                .bg(colors.sidebar)
                .border_b_1()
                .border_color(colors.border)
                .flex()
                .items_center()
                .gap_1p5()
                .text_xs()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(accent)
                .child(div().size(px(7.0)).rounded_full().bg(accent))
                .child(title),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(crate::ui::diff_viewer::render_viewport_height_observer(
                    "conflict-side",
                    callbacks.on_request_redraw.clone(),
                ))
                .child(
                    gpui_kit::canvas(
                        |_, _, _| {},
                        move |bounds, _, _, _| {
                            pane_origin_for_canvas.set(bounds.origin.x);
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .child(
                    div()
                        .id(format!("{pane_id}-scroll"))
                        .debug_selector(move || format!("{pane_id}-scroll"))
                        .size_full()
                        .overflow_x_hidden()
                        .track_scroll(&horizontal_scroll)
                        .on_scroll({
                            let horizontal_scroll = horizontal_scroll.clone();
                            let vertical_scroll = vertical_scroll.clone();
                            let on_request_redraw = callbacks.on_request_redraw.clone();
                            move |event, window, cx| {
                                let delta = event.delta.pixel_delta(px(16.0));
                                if delta.x != px(0.0) {
                                    if delta.y == px(0.0) {
                                        let inner = vertical_scroll.0.borrow();
                                        let v_off = inner.base_handle.offset();
                                        let max_y = inner.base_handle.max_offset().y;
                                        inner.base_handle.set_offset(gpui_kit::point(
                                            v_off.x,
                                            (v_off.y - delta.x).clamp(-max_y, px(0.0)),
                                        ));
                                    }
                                    let max_x = horizontal_scroll.max_offset().x;
                                    let current = horizontal_scroll.offset();
                                    let next_x = (current.x + delta.x).clamp(-max_x, px(0.0));
                                    if next_x != current.x {
                                        horizontal_scroll
                                            .set_offset(gpui_kit::point(next_x, current.y));
                                        if let Some(cb) = on_request_redraw.as_ref() {
                                            cb(cx);
                                        } else {
                                            window.refresh();
                                        }
                                    }
                                }
                            }
                        })
                        .child(
                            gpui_kit::uniform_list(
                                format!("{pane_id}-list"),
                                total_rows,
                                move |range, _, cx| {
                                    let theme = cx.theme();
                                    let colors = theme.colors;
                                    let scroll_x =
                                        (-horizontal_for_rows.offset().x).max(px(0.0));
                                    let line_style = CodeLineStyle {
                                        font_family: theme.mono_font_family.clone(),
                                        font_size,
                                        row_height,
                                        line_number_width,
                                        pane_origin_x: Rc::clone(&pane_origin_x),
                                        horizontal_scroll: horizontal_for_rows.clone(),
                                        highlighter: highlighter.as_deref(),
                                        highlight_theme: theme.highlight_theme.as_ref(),
                                        colors,
                                    };
                                    range
                                        .map(|ix| {
                                            if ix >= row_count {
                                                return div()
                                                    .id((pane_id, ix.wrapping_add(500_000)))
                                                    .h(row_height)
                                                    .w_full()
                                                    .into_any_element();
                                            }
                                            match &display_rows[ix] {
                                                SideDisplayRow::CommonLine {
                                                    line_no,
                                                    text,
                                                    byte_range,
                                                } => render_code_line(
                                                    (pane_id, ix),
                                                    side,
                                                    *line_no,
                                                    None,
                                                    text,
                                                    byte_range.as_ref(),
                                                    cursor_line == Some(*line_no),
                                                    None,
                                                    None,
                                                    matched_spans
                                                        .get(line_no)
                                                        .map(Vec::as_slice),
                                                    Some(&on_click_line),
                                                    Some(&on_select_word),
                                                    on_line_context_menu.as_ref(),
                                                    &line_style,
                                                ),
                                                SideDisplayRow::HunkHeader {
                                                    hunk_index,
                                                    side_label,
                                                } => {
                                                    let hunk_ix = *hunk_index;
                                                    let choice = hunk_choices
                                                        .get(hunk_ix)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let is_active = active_hunk == Some(hunk_ix);
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    let accept_label = match (mode, side, included) {
                                                        (
                                                            ConflictViewMode::ThreeColumn,
                                                            ConflictSide::Current,
                                                            false,
                                                        ) => format!(
                                                            "{} >>",
                                                            crate::t!("conflict.accept_current")
                                                        ),
                                                        (
                                                            ConflictViewMode::ThreeColumn,
                                                            ConflictSide::Incoming,
                                                            false,
                                                        ) => format!(
                                                            "<< {}",
                                                            crate::t!("conflict.accept_incoming")
                                                        ),
                                                        (_, ConflictSide::Current, true) => {
                                                            crate::t!("conflict.accepted_current")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, true) => {
                                                            crate::t!("conflict.accepted_incoming")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Current, false) => {
                                                            crate::t!("conflict.accept_current")
                                                                .to_string()
                                                        }
                                                        (_, ConflictSide::Incoming, false) => {
                                                            crate::t!("conflict.accept_incoming")
                                                                .to_string()
                                                        }
                                                    };
                                                    let on_toggle_btn = on_toggle.clone();
                                                    let on_both_ci = on_set_choice.clone();
                                                    let on_both_ic = on_set_choice.clone();
                                                    div()
                                                        .id((pane_id, ix))
                                                        .w_full()
                                                        .h(row_height)
                                                        .overflow_hidden()
                                                        .border_t_1()
                                                        .border_b_1()
                                                        .border_color(if is_active {
                                                            accent
                                                        } else if choice.is_resolved() {
                                                            colors.border
                                                        } else {
                                                            colors.warning.opacity(0.65)
                                                        })
                                                        .bg(if is_active {
                                                            accent.opacity(0.18)
                                                        } else {
                                                            colors.sidebar.opacity(0.75)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .pl(scroll_x + px(8.0))
                                                                .pr_2()
                                                                .flex()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .text_xs()
                                                                .whitespace_nowrap()
                                                                .child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .font_weight(
                                                                            gpui_kit::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(
                                                                            if choice.is_resolved() {
                                                                                accent
                                                                            } else {
                                                                                colors.warning
                                                                            },
                                                                        )
                                                                        .child(format!(
                                                                            "#{} · {side_label}",
                                                                            hunk_ix + 1
                                                                        )),
                                                                )
                                                                .child(
                                                                    Button::new(format!(
                                                                        "{pane_id}-toggle-{hunk_ix}"
                                                                    ))
                                                                    .debug_selector(move || {
                                                                        format!(
                                                                            "{pane_id}-toggle-{hunk_ix}"
                                                                        )
                                                                    })
                                                                    .label(accept_label)
                                                                    .when(included, |b| b.primary())
                                                                    .when(!included, |b| {
                                                                        b.secondary()
                                                                    })
                                                                    .compact()
                                                                    .disabled(busy)
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            on_toggle_btn(
                                                                                hunk_ix, side,
                                                                                window, cx,
                                                                            );
                                                                        },
                                                                    ),
                                                                )
                                                                .when(
                                                                    side == ConflictSide::Current,
                                                                    |hdr| {
                                                                        hdr.child(
                                                                            Button::new(format!(
                                                                                "{pane_id}-both-ci-{hunk_ix}"
                                                                            ))
                                                                            .label(
                                                                                crate::t!("conflict.both_current_first")
                                                                                    .to_string(),
                                                                            )
                                                                            .when(
                                                                                choice == ConflictHunkChoice::BothCurrentFirst,
                                                                                |b| b.secondary(),
                                                                            )
                                                                            .when(
                                                                                choice != ConflictHunkChoice::BothCurrentFirst,
                                                                                |b| b.ghost(),
                                                                            )
                                                                            .compact()
                                                                            .disabled(busy)
                                                                            .on_click(move |_, window, cx| {
                                                                                on_both_ci(
                                                                                    hunk_ix,
                                                                                    ConflictHunkChoice::BothCurrentFirst,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            }),
                                                                        )
                                                                    },
                                                                )
                                                                .when(
                                                                    side == ConflictSide::Incoming,
                                                                    |hdr| {
                                                                        hdr.child(
                                                                            Button::new(format!(
                                                                                "{pane_id}-both-ic-{hunk_ix}"
                                                                            ))
                                                                            .label(
                                                                                crate::t!("conflict.both_incoming_first")
                                                                                    .to_string(),
                                                                            )
                                                                            .when(
                                                                                choice == ConflictHunkChoice::BothIncomingFirst,
                                                                                |b| b.secondary(),
                                                                            )
                                                                            .when(
                                                                                choice != ConflictHunkChoice::BothIncomingFirst,
                                                                                |b| b.ghost(),
                                                                            )
                                                                            .compact()
                                                                            .disabled(busy)
                                                                            .on_click(move |_, window, cx| {
                                                                                on_both_ic(
                                                                                    hunk_ix,
                                                                                    ConflictHunkChoice::BothIncomingFirst,
                                                                                    window,
                                                                                    cx,
                                                                                );
                                                                            }),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .into_any_element()
                                                }
                                                SideDisplayRow::BaseHeader => div()
                                                    .id((pane_id, ix))
                                                    .w_full()
                                                    .h(row_height)
                                                    .px_2()
                                                    .bg(colors.muted.opacity(0.35))
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("conflict.base_ancestor")
                                                            .to_string(),
                                                    )
                                                    .into_any_element(),
                                                SideDisplayRow::BaseEmpty => div()
                                                    .id((pane_id, ix))
                                                    .w_full()
                                                    .h(row_height)
                                                    .px_2()
                                                    .bg(colors.muted.opacity(0.25))
                                                    .flex()
                                                    .items_center()
                                                    .text_xs()
                                                    .text_color(colors.muted_foreground)
                                                    .child(
                                                        crate::t!("conflict.base_empty")
                                                            .to_string(),
                                                    )
                                                    .into_any_element(),
                                                SideDisplayRow::BaseLine { line_no, text } => render_code_line(
                                                    (pane_id, ix),
                                                    side,
                                                    *line_no,
                                                    None,
                                                    text,
                                                    None,
                                                    false,
                                                    Some(colors.muted.opacity(0.22)),
                                                    Some(colors.muted_foreground),
                                                    None,
                                                    None,
                                                    None,
                                                    None,
                                                    &line_style,
                                                ),
                                                SideDisplayRow::HunkEmpty { hunk_index } => {
                                                    let choice = hunk_choices
                                                        .get(*hunk_index)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    div()
                                                        .id((pane_id, ix))
                                                        .w_full()
                                                        .h(row_height)
                                                        .px_2()
                                                        .bg(if included {
                                                            accent.opacity(0.10)
                                                        } else {
                                                            colors.sidebar.opacity(0.35)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            crate::t!("conflict.empty_side")
                                                                .to_string(),
                                                        )
                                                        .into_any_element()
                                                }
                                                SideDisplayRow::HunkLine {
                                                    hunk_index,
                                                    line_no,
                                                    text,
                                                    byte_range,
                                                    changed_from_base,
                                                } => {
                                                    let choice = hunk_choices
                                                        .get(*hunk_index)
                                                        .copied()
                                                        .unwrap_or_default();
                                                    let included = match side {
                                                        ConflictSide::Current => {
                                                            choice.includes_current()
                                                        }
                                                        ConflictSide::Incoming => {
                                                            choice.includes_incoming()
                                                        }
                                                    };
                                                    let line_bg = if *changed_from_base {
                                                        Some(accent.opacity(0.20))
                                                    } else if included {
                                                        Some(accent.opacity(0.10))
                                                    } else {
                                                        Some(colors.sidebar.opacity(0.35))
                                                    };
                                                    let marker = if *changed_from_base || included {
                                                        Some(accent)
                                                    } else {
                                                        Some(colors.warning.opacity(0.55))
                                                    };
                                                    render_code_line(
                                                        (pane_id, ix),
                                                        side,
                                                        *line_no,
                                                        Some(*hunk_index),
                                                        text,
                                                        byte_range.as_ref(),
                                                        cursor_line == Some(*line_no),
                                                        line_bg,
                                                        marker,
                                                        matched_spans
                                                            .get(line_no)
                                                            .map(Vec::as_slice),
                                                        Some(&on_click_line),
                                                        Some(&on_select_word),
                                                        on_line_context_menu.as_ref(),
                                                        &line_style,
                                                    )
                                                }
                                            }
                                        })
                                        .collect()
                                },
                            )
                            .min_w_full()
                            .w(content_width)
                            .h_full()
                            .track_scroll(&vertical_scroll),
                        ),
                )
                .children(render_conflict_overview_strip(
                    if side == ConflictSide::Current {
                        "conflict-overview-ruler-current"
                    } else {
                        "conflict-overview-ruler-incoming"
                    },
                    total_rows,
                    &side_overview_markers,
                    vertical_scroll.clone(),
                    colors,
                ))
                .vertical_scrollbar(&vertical_scroll)
                .horizontal_scrollbar(&horizontal_scroll),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_inline_pane(
    path: Option<&Path>,
    show_base: bool,
    busy: bool,
    model: &ThreeWayConflictModel,
    cursor: Option<(ConflictSide, usize)>,
    scroll: &ConflictPaneScroll,
    span_highlights: &[DiffSpanHighlight],
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let font_size = crate::app::current_code_diff_font_size(cx);
    let row_height = px((f32::from(font_size) * 1.65).round().max(20.0));

    let (current_hl, current_ranges, max_curr_line) =
        side_highlighter_for(path, ConflictSide::Current, model);
    let (incoming_hl, incoming_ranges, max_inc_line) =
        side_highlighter_for(path, ConflictSide::Incoming, model);
    let (display_rows, max_line_chars, _, inline_overview_markers) =
        inline_display_rows_for(show_base, model, &current_ranges, &incoming_ranges);
    let total_rows = display_rows.len();
    let max_line_no = max_curr_line.max(max_inc_line);
    let digits = max_line_no.max(1).to_string().len().max(2);
    let char_width = f32::from(font_size) * 0.62;
    let line_number_width = px((digits as f32 * char_width + 18.0).ceil());
    let content_min_width = px((f32::from(line_number_width)
        + max_line_chars as f32 * char_width
        + 48.0)
        .ceil()
        .max(320.0));

    type SearchSpanList = Vec<(Range<usize>, Option<gpui_kit::Hsla>)>;
    let mut current_search: HashMap<usize, SearchSpanList> = HashMap::new();
    let mut incoming_search: HashMap<usize, SearchSpanList> = HashMap::new();
    for h in span_highlights {
        match h.position().side() {
            DiffSide::Original => {
                current_search
                    .entry(h.position().line())
                    .or_default()
                    .push((h.span().clone(), h.background()));
            }
            DiffSide::Modified => {
                incoming_search
                    .entry(h.position().line())
                    .or_default()
                    .push((h.span().clone(), h.background()));
            }
        }
    }
    let current_search = Arc::new(current_search);
    let incoming_search = Arc::new(incoming_search);

    let vertical_scroll = scroll.vertical.clone();
    let horizontal_scroll = scroll.horizontal.clone();
    let horizontal_for_rows = horizontal_scroll.clone();
    let pane_origin_x = Rc::new(std::cell::Cell::new(px(0.0)));
    let pane_origin_for_canvas = Rc::clone(&pane_origin_x);
    let active_hunk = model.active_hunk;
    let on_set_choice = callbacks.on_set_choice.clone();
    let on_toggle_inline_editing = callbacks.on_toggle_inline_editing.clone();
    let on_click_line = callbacks.on_click_line.clone();
    let on_select_word = callbacks.on_select_word.clone();
    let on_line_context_menu = callbacks.on_line_context_menu.clone();

    div()
        .debug_selector(|| "conflict-pane-inline".into())
        .relative()
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .child(crate::ui::diff_viewer::render_viewport_height_observer(
            "conflict-inline",
            callbacks.on_request_redraw.clone(),
        ))
        .child(
            gpui_kit::canvas(
                |_, _, _| {},
                move |bounds, _, _, _| {
                    pane_origin_for_canvas.set(bounds.origin.x);
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .id("conflict-pane-inline-scroll")
                .debug_selector(|| "conflict-pane-inline-scroll".into())
                .size_full()
                .overflow_x_hidden()
                .track_scroll(&horizontal_scroll)
                .on_scroll({
                    let horizontal_scroll = horizontal_scroll.clone();
                    let vertical_scroll = vertical_scroll.clone();
                    let on_request_redraw = callbacks.on_request_redraw.clone();
                    move |event, window, cx| {
                        let delta = event.delta.pixel_delta(px(16.0));
                        if delta.x != px(0.0) {
                            if delta.y == px(0.0) {
                                let inner = vertical_scroll.0.borrow();
                                let v_off = inner.base_handle.offset();
                                let max_y = inner.base_handle.max_offset().y;
                                inner.base_handle.set_offset(gpui_kit::point(
                                    v_off.x,
                                    (v_off.y - delta.x).clamp(-max_y, px(0.0)),
                                ));
                            }
                            let max_x = horizontal_scroll.max_offset().x;
                            let current = horizontal_scroll.offset();
                            let next_x = (current.x + delta.x).clamp(-max_x, px(0.0));
                            if next_x != current.x {
                                horizontal_scroll.set_offset(gpui_kit::point(next_x, current.y));
                                if let Some(cb) = on_request_redraw.as_ref() {
                                    cb(cx);
                                } else {
                                    window.refresh();
                                }
                            }
                        }
                    }
                })
                .child(
                    gpui_kit::uniform_list(
                        "conflict-pane-inline-list",
                        total_rows,
                        move |range, _, cx| {
                            let theme = cx.theme();
                            let colors = theme.colors;
                            let scroll_x = (-horizontal_for_rows.offset().x).max(px(0.0));
                            let current_style = CodeLineStyle {
                                font_family: theme.mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: current_hl.as_deref(),
                                highlight_theme: theme.highlight_theme.as_ref(),
                                colors,
                            };
                            let incoming_style = CodeLineStyle {
                                font_family: theme.mono_font_family.clone(),
                                font_size,
                                row_height,
                                line_number_width,
                                pane_origin_x: Rc::clone(&pane_origin_x),
                                horizontal_scroll: horizontal_for_rows.clone(),
                                highlighter: incoming_hl.as_deref(),
                                highlight_theme: theme.highlight_theme.as_ref(),
                                colors,
                            };
                            range
                                .map(|ix| {
                                    let el = match &display_rows[ix] {
                                        InlineDisplayRow::CommonLine {
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-common", ix),
                                            ConflictSide::Current,
                                            *line_no,
                                            None,
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            None,
                                            None,
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                        ),
                                        InlineDisplayRow::HunkHeader {
                                            hunk_index,
                                            current_label,
                                            incoming_label,
                                            choice,
                                        } => {
                                            let h_ix = *hunk_index;
                                            let is_active = active_hunk == Some(h_ix);
                                            let resolved = choice.is_resolved();
                                            let header_bg = if resolved {
                                                colors.success.opacity(0.10)
                                            } else if is_active {
                                                colors.warning.opacity(0.16)
                                            } else {
                                                colors.warning.opacity(0.10)
                                            };
                                            let choose_btn = |id: &'static str,
                                                              label: String,
                                                              target: ConflictHunkChoice,
                                                              selected: bool| {
                                                let on_set = on_set_choice.clone();
                                                Button::new((id, h_ix))
                                                    .label(label)
                                                    .compact()
                                                    .when(selected, |b| b.secondary())
                                                    .when(!selected, |b| b.ghost())
                                                    .disabled(busy)
                                                    .on_click(move |_, window, cx| {
                                                        on_set(h_ix, target, window, cx);
                                                    })
                                            };
                                            let on_edit = on_toggle_inline_editing.clone();
                                            let status_badge = match choice {
                                                ConflictHunkChoice::Unresolved => None,
                                                ConflictHunkChoice::Current => Some(
                                                    crate::t!("conflict.accepted_current")
                                                        .to_string(),
                                                ),
                                                ConflictHunkChoice::Incoming => Some(
                                                    crate::t!("conflict.accepted_incoming")
                                                        .to_string(),
                                                ),
                                                ConflictHunkChoice::BothCurrentFirst => Some(
                                                    crate::t!("conflict.both_current_first")
                                                        .to_string(),
                                                ),
                                                ConflictHunkChoice::BothIncomingFirst => Some(
                                                    crate::t!("conflict.both_incoming_first")
                                                        .to_string(),
                                                ),
                                            };
                                            div()
                                                .h(row_height)
                                                .w_full()
                                                .pl(scroll_x + px(8.0))
                                                .pr_2()
                                                .bg(header_bg)
                                                .border_t_1()
                                                .border_b_1()
                                                .border_color(if resolved {
                                                    colors.success.opacity(0.35)
                                                } else {
                                                    colors.warning.opacity(0.35)
                                                })
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .text_xs()
                                                .child(
                                                    div()
                                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                        .text_color(if resolved {
                                                            colors.success
                                                        } else {
                                                            colors.warning
                                                        })
                                                        .child(format!("#{} ", h_ix + 1)),
                                                )
                                                .when_some(status_badge, |row, badge| {
                                                    row.child(
                                                        div()
                                                            .px_1p5()
                                                            .rounded_xs()
                                                            .bg(colors.success.opacity(0.15))
                                                            .text_color(colors.success)
                                                            .child(badge),
                                                    )
                                                })
                                                .when(!resolved, |row| {
                                                    row.child(
                                                        div()
                                                            .text_color(colors.muted_foreground)
                                                            .child(format!(
                                                                "{current_label} ↔ {incoming_label}"
                                                            )),
                                                    )
                                                })
                                                .child(choose_btn(
                                                    "inline-accept-current",
                                                    crate::t!("conflict.accept_current")
                                                        .to_string(),
                                                    ConflictHunkChoice::Current,
                                                    *choice == ConflictHunkChoice::Current,
                                                ))
                                                .child(choose_btn(
                                                    "inline-accept-incoming",
                                                    crate::t!("conflict.accept_incoming")
                                                        .to_string(),
                                                    ConflictHunkChoice::Incoming,
                                                    *choice == ConflictHunkChoice::Incoming,
                                                ))
                                                .child(choose_btn(
                                                    "inline-accept-both-ci",
                                                    crate::t!("conflict.both_current_first")
                                                        .to_string(),
                                                    ConflictHunkChoice::BothCurrentFirst,
                                                    *choice == ConflictHunkChoice::BothCurrentFirst,
                                                ))
                                                .when(resolved, |row| {
                                                    row.child(choose_btn(
                                                        "inline-undo-hunk",
                                                        crate::t!("conflict.undo").to_string(),
                                                        ConflictHunkChoice::Unresolved,
                                                        false,
                                                    ))
                                                })
                                                .child(
                                                    Button::new(("inline-edit-hunk", h_ix))
                                                        .label(
                                                            crate::t!("conflict.edit_inline")
                                                                .to_string(),
                                                        )
                                                        .ghost()
                                                        .compact()
                                                        .disabled(busy)
                                                        .on_click(move |event, window, cx| {
                                                            on_edit(event, window, cx);
                                                        }),
                                                )
                                                .into_any_element()
                                        }
                                        InlineDisplayRow::SectionLabel { side, label, .. } => {
                                            let accent = match side {
                                                Some(ConflictSide::Current) => colors.success,
                                                Some(ConflictSide::Incoming) => colors.info,
                                                None => colors.muted_foreground,
                                            };
                                            div()
                                                .h(row_height)
                                                .w_full()
                                                .pl(scroll_x + px(12.0))
                                                .pr_2()
                                                .bg(accent.opacity(0.08))
                                                .flex()
                                                .items_center()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .text_color(accent)
                                                .child(label.clone())
                                                .into_any_element()
                                        }
                                        InlineDisplayRow::CurrentLine {
                                            hunk_index,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-current", ix),
                                            ConflictSide::Current,
                                            *line_no,
                                            Some(*hunk_index),
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Current, *line_no)),
                                            Some(colors.success.opacity(0.11)),
                                            Some(colors.success),
                                            current_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &current_style,
                                        ),
                                        InlineDisplayRow::BaseLine { line_no, text } => {
                                            render_code_line(
                                                ("conflict-inline-base", ix),
                                                ConflictSide::Current,
                                                *line_no,
                                                None,
                                                text,
                                                None,
                                                false,
                                                Some(colors.muted.opacity(0.28)),
                                                Some(colors.muted_foreground.opacity(0.5)),
                                                None,
                                                None,
                                                None,
                                                None,
                                                &current_style,
                                            )
                                        }
                                        InlineDisplayRow::IncomingLine {
                                            hunk_index,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => render_code_line(
                                            ("conflict-inline-incoming", ix),
                                            ConflictSide::Incoming,
                                            *line_no,
                                            Some(*hunk_index),
                                            text,
                                            byte_range.as_ref(),
                                            cursor == Some((ConflictSide::Incoming, *line_no)),
                                            Some(colors.info.opacity(0.11)),
                                            Some(colors.info),
                                            incoming_search.get(line_no).map(Vec::as_slice),
                                            Some(&on_click_line),
                                            Some(&on_select_word),
                                            on_line_context_menu.as_ref(),
                                            &incoming_style,
                                        ),
                                        InlineDisplayRow::ResolvedLine {
                                            hunk_index,
                                            side,
                                            line_no,
                                            text,
                                            byte_range,
                                        } => {
                                            let (style, search_map) = match side {
                                                ConflictSide::Current => {
                                                    (&current_style, &current_search)
                                                }
                                                ConflictSide::Incoming => {
                                                    (&incoming_style, &incoming_search)
                                                }
                                            };
                                            render_code_line(
                                                ("conflict-inline-resolved", ix),
                                                *side,
                                                *line_no,
                                                Some(*hunk_index),
                                                text,
                                                byte_range.as_ref(),
                                                cursor == Some((*side, *line_no)),
                                                Some(colors.success.opacity(0.06)),
                                                Some(colors.success.opacity(0.6)),
                                                search_map.get(line_no).map(Vec::as_slice),
                                                Some(&on_click_line),
                                                Some(&on_select_word),
                                                on_line_context_menu.as_ref(),
                                                style,
                                            )
                                        }
                                        InlineDisplayRow::EmptyNote { label } => div()
                                            .h(row_height)
                                            .w_full()
                                            .pl(scroll_x + line_number_width + px(8.0))
                                            .flex()
                                            .items_center()
                                            .text_xs()
                                            .italic()
                                            .text_color(colors.muted_foreground)
                                            .child(label.clone())
                                            .into_any_element(),
                                    };
                                    div().min_w(content_min_width).w_full().child(el)
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .size_full()
                    .track_scroll(&vertical_scroll),
                ),
        )
        .children(render_conflict_overview_strip(
            "conflict-overview-ruler-inline",
            total_rows,
            &inline_overview_markers,
            vertical_scroll.clone(),
            colors,
        ))
        .vertical_scrollbar(&vertical_scroll)
        .horizontal_scrollbar(&horizontal_scroll)
        .into_any_element()
}

fn render_result_pane(
    mode: ConflictViewMode,
    busy: bool,
    model: &ThreeWayConflictModel,
    result_textarea: &Entity<EditorState>,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let ready = model.is_ready_to_save();
    let is_manual = model.manual_override.is_some();
    let on_sync = callbacks.on_sync_result_from_choices.clone();
    let on_back_to_hunks = callbacks.on_toggle_inline_editing.clone();
    let status_color = if ready {
        colors.success
    } else {
        colors.warning
    };

    div()
        .debug_selector(|| "conflict-pane-result".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h_7()
                .flex_shrink_0()
                .px_2p5()
                .bg(colors.sidebar)
                .border_b_1()
                .border_color(colors.border)
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(status_color)
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Icon::new(if ready {
                                AssetIconName::Check
                            } else {
                                AssetIconName::Pencil
                            })
                            .size_3()
                            .text_color(status_color),
                        )
                        .child(crate::t!("conflict.pane_result").to_string()),
                )
                .when(is_manual, |hdr| {
                    hdr.child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_xs()
                            .bg(colors.info.opacity(0.15))
                            .text_color(colors.info)
                            .child(crate::t!("conflict.manual_edited").to_string()),
                    )
                })
                .child(div().flex_1())
                .when(mode == ConflictViewMode::Inline, |hdr| {
                    hdr.child(
                        Button::new("conflict-inline-back-to-hunks")
                            .label(crate::t!("conflict.back_to_hunks").to_string())
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |event, window, cx| {
                                on_back_to_hunks(event, window, cx);
                            }),
                    )
                })
                .when(is_manual, |hdr| {
                    hdr.child(
                        Button::new("conflict-sync-from-choices")
                            .label(crate::t!("conflict.sync_from_choices").to_string())
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |event, window, cx| on_sync(event, window, cx)),
                    )
                }),
        )
        .child({
            let theme = cx.theme();
            let font_size = crate::app::current_code_diff_font_size(cx);
            div()
                .relative()
                .flex_1()
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right(-CONFLICT_RESULT_RIGHT_INSET)
                        .flex()
                        .flex_col()
                        .child(
                            Editor::new(result_textarea)
                                .xsmall()
                                .appearance(false)
                                .bordered(false)
                                .h_full()
                                .w_full()
                                .flex_1()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(font_size),
                        ),
                )
        })
        .into_any_element()
}

/// Right-side padding (`Size::XSmall.input_px()`) that `gpui-component`'s `Editor`
/// reserves outside `input_bounds`, causing the active-line quad to stop short of
/// the pane edge. We extend the editor frame right by this amount inside an
/// `overflow_hidden()` wrapper and pull the scrollbar viewport back by the same
/// inset with a transparent track.
pub const CONFLICT_RESULT_RIGHT_INSET: Pixels = px(4.0);

pub fn configure_conflict_result_scrollbar(state: &mut EditorState) {
    #[derive(Clone)]
    struct AdjustedScrollbarHandle(gpui_kit::base::input::EditorScrollbarContext);

    impl gpui_kit::base::ScrollbarHandle for AdjustedScrollbarHandle {
        fn viewport_bounds(&self) -> gpui_kit::Bounds<Pixels> {
            let mut bounds = self.0.viewport_bounds();
            bounds.size.width = (bounds.size.width - CONFLICT_RESULT_RIGHT_INSET).max(px(0.0));
            bounds
        }

        fn content_size(&self) -> gpui_kit::Size<Pixels> {
            let mut content = self.0.content_size();
            content.width = (content.width - CONFLICT_RESULT_RIGHT_INSET).max(px(0.0));
            content
        }

        fn offset(&self) -> gpui_kit::Point<Pixels> {
            self.0.offset()
        }

        fn set_offset(&self, offset: gpui_kit::Point<Pixels>) {
            self.0.set_offset(offset);
        }
    }

    state.set_scrollbar_renderer(Some(Rc::new(|ctx, _, _| {
        use gpui_kit::base::{Scrollbar, ScrollbarAxis};

        let axis = ctx.axis();
        let placement = ctx.placement();
        let handle = AdjustedScrollbarHandle(ctx);
        let scrollbar = match axis {
            ScrollbarAxis::Vertical => Scrollbar::vertical(&handle),
            ScrollbarAxis::Horizontal => Scrollbar::horizontal(&handle),
            ScrollbarAxis::Both => Scrollbar::new(&handle),
        };
        scrollbar
            .placement(placement)
            .styles(|s| s.track(|t| t.bg(gpui_kit::transparent_black())))
            .into_any_element()
    })));
}

struct ConflictOverviewMarker {
    start_row: usize,
    end_row: usize,
    resolved: bool,
}

fn extract_side_overview_markers(
    rows: &[SideDisplayRow],
    hunk_choices: &[ConflictHunkChoice],
) -> Vec<ConflictOverviewMarker> {
    let mut markers = Vec::new();
    let mut current: Option<ConflictOverviewMarker> = None;
    for (ix, row) in rows.iter().enumerate() {
        match row {
            SideDisplayRow::HunkHeader { hunk_index, .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
                let resolved = hunk_choices
                    .get(*hunk_index)
                    .is_some_and(|c| c.is_resolved());
                current = Some(ConflictOverviewMarker {
                    start_row: ix,
                    end_row: ix + 1,
                    resolved,
                });
            }
            SideDisplayRow::BaseHeader
            | SideDisplayRow::BaseEmpty
            | SideDisplayRow::BaseLine { .. }
            | SideDisplayRow::HunkEmpty { .. }
            | SideDisplayRow::HunkLine { .. } => {
                if let Some(m) = current.as_mut() {
                    m.end_row = ix + 1;
                }
            }
            SideDisplayRow::CommonLine { .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
            }
        }
    }
    if let Some(m) = current.take() {
        markers.push(m);
    }
    markers
}

fn extract_inline_overview_markers(rows: &[InlineDisplayRow]) -> Vec<ConflictOverviewMarker> {
    let mut markers = Vec::new();
    let mut current: Option<ConflictOverviewMarker> = None;
    for (ix, row) in rows.iter().enumerate() {
        match row {
            InlineDisplayRow::HunkHeader { choice, .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
                current = Some(ConflictOverviewMarker {
                    start_row: ix,
                    end_row: ix + 1,
                    resolved: choice.is_resolved(),
                });
            }
            InlineDisplayRow::CommonLine { .. } => {
                if let Some(m) = current.take() {
                    markers.push(m);
                }
            }
            InlineDisplayRow::SectionLabel { .. }
            | InlineDisplayRow::CurrentLine { .. }
            | InlineDisplayRow::BaseLine { .. }
            | InlineDisplayRow::IncomingLine { .. }
            | InlineDisplayRow::ResolvedLine { .. }
            | InlineDisplayRow::EmptyNote { .. } => {
                if let Some(m) = current.as_mut() {
                    m.end_row = ix + 1;
                }
            }
        }
    }
    if let Some(m) = current.take() {
        markers.push(m);
    }
    markers
}

fn render_conflict_overview_strip(
    selector: &'static str,
    total_rows: usize,
    markers: &[ConflictOverviewMarker],
    scroll_handle: UniformListScrollHandle,
    colors: ThemeColor,
) -> Option<AnyElement> {
    if total_rows == 0 || markers.is_empty() {
        return None;
    }
    let denom = total_rows as f32;
    Some(
        div()
            .debug_selector(move || selector.into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .children(markers.iter().map(|marker| {
                let top_frac = (marker.start_row as f32 / denom).clamp(0.0, 1.0);
                let height_frac = (marker.end_row.saturating_sub(marker.start_row).max(1) as f32
                    / denom)
                    .clamp(0.0, (1.0 - top_frac).max(0.0));
                let color = if marker.resolved {
                    colors.success
                } else {
                    colors.warning
                };
                let scroll = scroll_handle.clone();
                let jump_row = marker.start_row;
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(top_frac))
                    .h(relative(height_frac))
                    .min_h(px(3.0))
                    .rounded_xs()
                    .bg(color.opacity(crate::ui::diff_viewer::DIFF_OVERVIEW_MARKER_OPACITY))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| {
                        scroll.scroll_to_item(jump_row, gpui_kit::ScrollStrategy::Center);
                    })
            }))
            .into_any_element(),
    )
}

fn extract_word_at_offset(text: &str, byte_offset: usize) -> Option<(usize, String)> {
    if text.is_empty() {
        return None;
    }
    let clamped = byte_offset.min(text.len());
    let mut anchor = clamped;
    while anchor > 0 && !text.is_char_boundary(anchor) {
        anchor -= 1;
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut cursor = None;
    if anchor < text.len()
        && let Some(ch) = text[anchor..].chars().next()
        && is_word(ch)
    {
        cursor = Some(anchor);
    } else if anchor > 0
        && let Some((prev_ix, ch)) = text[..anchor].char_indices().next_back()
        && is_word(ch)
    {
        cursor = Some(prev_ix);
    }
    let idx = cursor?;
    let mut start = idx;
    for (i, ch) in text[..idx].char_indices().rev() {
        if is_word(ch) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = idx;
    for (i, ch) in text[idx..].char_indices() {
        if is_word(ch) {
            end = idx + i + ch.len_utf8();
        } else {
            break;
        }
    }
    let word = &text[start..end];
    (!word.is_empty()).then(|| (start, word.to_owned()))
}

fn line_syntax_highlights(
    text: &str,
    byte_range: Option<&Range<usize>>,
    highlighter: Option<&gpui_kit::component::highlighter::SyntaxHighlighter>,
    highlight_theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(Range<usize>, gpui_kit::HighlightStyle)> {
    let (Some(hl), Some(range)) = (highlighter, byte_range) else {
        return Vec::new();
    };
    if text.is_empty() {
        return Vec::new();
    }
    let line_start = range.start;
    let content_len = text.len();
    hl.styles(range, highlight_theme)
        .into_iter()
        .filter_map(|(r, style)| {
            let start = r.start.saturating_sub(line_start);
            let end = r.end.saturating_sub(line_start);
            (start < end
                && end <= content_len
                && text.is_char_boundary(start)
                && text.is_char_boundary(end))
            .then_some((start..end, style))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn render_code_line(
    row_id: (&'static str, usize),
    side: ConflictSide,
    line_no: usize,
    hunk_index: Option<usize>,
    text: &SharedString,
    byte_range: Option<&Range<usize>>,
    is_cursor: bool,
    bg: Option<gpui_kit::Hsla>,
    accent_bar: Option<gpui_kit::Hsla>,
    search_spans: Option<&[(Range<usize>, Option<gpui_kit::Hsla>)]>,
    on_click_line: Option<&ConflictLineClickCallback>,
    on_select_word: Option<&ConflictWordSelectCallback>,
    on_line_context_menu: Option<&ConflictLineContextMenuCallback>,
    style: &CodeLineStyle<'_>,
) -> AnyElement {
    let mut highlights = line_syntax_highlights(
        text.as_str(),
        byte_range,
        style.highlighter,
        style.highlight_theme,
    );
    if let Some(spans) = search_spans {
        let content_len = text.len();
        for (span, span_bg) in spans {
            let start = span.start.min(content_len);
            let end = span.end.min(content_len);
            if start < end && text.is_char_boundary(start) && text.is_char_boundary(end) {
                highlights.push((
                    start..end,
                    gpui_kit::HighlightStyle {
                        background_color: Some(
                            span_bg.unwrap_or_else(|| style.colors.warning.opacity(0.45)),
                        ),
                        ..Default::default()
                    },
                ));
            }
        }
    }

    let code_el: AnyElement = if text.is_empty() {
        " ".into_any_element()
    } else if highlights.is_empty() {
        text.clone().into_any_element()
    } else {
        gpui_kit::StyledText::new(text.clone())
            .with_highlights(highlights)
            .into_any_element()
    };

    let code_text = div()
        .id((row_id.0, row_id.1.wrapping_add(1_000_000)))
        .flex_1()
        .px_1p5()
        .whitespace_nowrap()
        .text_color(style.colors.foreground)
        .when(on_click_line.is_some() || on_select_word.is_some(), |d| {
            let text_for_click = text.clone();
            let font_family = style.font_family.clone();
            let font_size = style.font_size;
            let text_color = style.colors.foreground;
            let on_click = on_click_line.cloned();
            let on_word = on_select_word.cloned();
            let pane_origin_x = Rc::clone(&style.pane_origin_x);
            let horizontal_scroll = style.horizontal_scroll.clone();
            let gutter_offset = style.line_number_width + px(3.0) + px(6.0);
            d.cursor_text()
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    if let Some(cb) = on_click.as_ref() {
                        cb(side, line_no, window, cx);
                    }
                    if let Some(word_cb) = on_word.as_ref()
                        && !text_for_click.is_empty()
                    {
                        let scroll_x = (-horizontal_scroll.offset().x).max(px(0.0));
                        let local_x = (event.position.x - pane_origin_x.get() + scroll_x
                            - gutter_offset)
                            .max(px(0.0));
                        let shaped = window.text_system().shape_line(
                            text_for_click.clone(),
                            font_size,
                            &[gpui_kit::TextRun {
                                len: text_for_click.len(),
                                font: gpui_kit::Font {
                                    family: font_family.clone(),
                                    ..Default::default()
                                },
                                color: text_color,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            }],
                            None,
                        );
                        let byte_ix = shaped.closest_index_for_x(local_x);
                        if let Some((word_start, word)) =
                            extract_word_at_offset(text_for_click.as_str(), byte_ix)
                        {
                            word_cb(side, line_no, word_start, word, window, cx);
                        }
                    }
                })
        })
        .child(code_el);

    let effective_bar = if is_cursor {
        Some(style.colors.primary)
    } else {
        accent_bar
    };
    let active_line_bg = style.highlight_theme.style.editor_active_line;
    let effective_bg = if is_cursor && bg.is_none() {
        active_line_bg
    } else {
        bg
    };

    let line_text_for_menu = text.to_string();
    let row = div()
        .id(row_id)
        .test_support()
        .when(is_cursor, |row| {
            row.debug_selector(|| "conflict-cursor-row".into())
        })
        .relative()
        .w_full()
        .h(style.row_height)
        .flex_shrink_0()
        .flex()
        .items_center()
        .when_some(effective_bg, |row, bg| row.bg(bg))
        .when(is_cursor && bg.is_some(), |row| {
            row.when_some(active_line_bg, |row, active_bg| {
                row.child(div().absolute().inset_0().bg(active_bg.opacity(0.45)))
            })
        })
        .font_family(style.font_family.clone())
        .text_size(style.font_size)
        .line_height(style.row_height)
        .child(
            div()
                .w(px(3.0))
                .h(style.row_height)
                .flex_shrink_0()
                .when_some(effective_bar, |bar, color| bar.bg(color)),
        )
        .child(
            div()
                .id((row_id.0, row_id.1.wrapping_add(2_000_000)))
                .w(style.line_number_width)
                .flex_shrink_0()
                .pr_2()
                .text_right()
                .text_color(if is_cursor {
                    style.colors.primary
                } else {
                    style.colors.muted_foreground.opacity(0.75)
                })
                .when_some(on_click_line.cloned(), |el, cb| {
                    el.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            cb(side, line_no, window, cx);
                        })
                })
                .child(line_no.to_string()),
        )
        .child(code_text);
    if let Some(build_menu) = on_line_context_menu.cloned() {
        use gpui_kit::component::menu::ContextMenuExt as _;
        let line_text = line_text_for_menu;
        row.context_menu(move |menu, window, cx| {
            build_menu(
                side,
                line_no,
                line_text.clone(),
                hunk_index,
                menu,
                window,
                cx,
            )
        })
        .occlude(true)
        .into_any_element()
    } else {
        row.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const SAMPLE_CONFLICT: &str = concat!(
        "fn main() {\n",
        "<<<<<<< HEAD\n",
        "    let x = 1;\n",
        "=======\n",
        "    let x = 2;\n",
        ">>>>>>> feature\n",
        "    println!(\"{x}\");\n",
        "}\n",
    );

    #[test]
    fn parses_conflicts_aligns_base_and_preserves_selection_order() {
        let stages = ConflictStages {
            base: Some(Arc::new(
                "fn main() {\n    let x = 0;\n    println!(\"{x}\");\n}\n".to_owned(),
            )),
            current: None,
            incoming: None,
            working: Arc::new(SAMPLE_CONFLICT.to_owned()),
        };
        let mut model = ThreeWayConflictModel::parse(SAMPLE_CONFLICT, Some(&stages));
        assert_eq!(model.total_conflicts(), 1);
        assert_eq!(model.resolved_conflicts(), 0);
        assert!(!model.is_ready_to_save());

        // Base alignment extracts `    let x = 0;`.
        let hunk = match &model.segments[1] {
            ConflictSegment::Conflict(h) => h,
            _ => panic!("expected conflict hunk"),
        };
        assert_eq!(
            hunk.base_lines.as_deref(),
            Some(&["    let x = 0;".to_owned()][..])
        );

        // Toggle Current then Incoming -> BothCurrentFirst.
        model.toggle_side(0, ConflictSide::Current);
        model.toggle_side(0, ConflictSide::Incoming);
        assert_eq!(
            model.assemble_result(),
            "fn main() {\n    let x = 1;\n    let x = 2;\n    println!(\"{x}\");\n}\n"
        );
        assert!(model.is_ready_to_save());

        // Reset and toggle Incoming then Current -> BothIncomingFirst.
        model.apply_all(ConflictHunkChoice::Unresolved);
        model.toggle_side(0, ConflictSide::Incoming);
        model.toggle_side(0, ConflictSide::Current);
        assert_eq!(
            model.assemble_result(),
            "fn main() {\n    let x = 2;\n    let x = 1;\n    println!(\"{x}\");\n}\n"
        );
    }

    #[test]
    fn manual_override_unlocks_save_when_markers_removed() {
        let mut model = ThreeWayConflictModel::parse(SAMPLE_CONFLICT, None);
        assert!(!model.is_ready_to_save());
        model.manual_override = Some("fn main() {\n    let x = 3;\n}\n".to_owned());
        assert!(model.is_ready_to_save());
    }

    #[test]
    fn next_unresolved_cycles_only_unresolved_hunks() {
        let two_hunks = concat!(
            "a\n",
            "<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> b\n",
            "mid\n",
            "<<<<<<< HEAD\n3\n=======\n4\n>>>>>>> b\n",
            "z\n",
        );
        let mut model = ThreeWayConflictModel::parse(two_hunks, None);
        assert_eq!(model.active_hunk, Some(0));
        assert_eq!(model.next_unresolved(true), Some(1));
        assert_eq!(model.next_unresolved(true), Some(0));
        model.set_choice(0, ConflictHunkChoice::Current);
        assert_eq!(model.next_unresolved(true), Some(1));
        model.set_choice(1, ConflictHunkChoice::Incoming);
        assert_eq!(model.next_unresolved(true), None);
    }

    #[test]
    fn base_alignment_clamps_cursor_when_common_segment_exceeds_base_length() {
        let working = concat!(
            "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n",
            "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\n",
            "tail\n",
        );
        let base = "prefix\na\nb\nc\nd\ne\nf\n";
        let stages = ConflictStages {
            base: Some(Arc::new(base.to_owned())),
            current: None,
            incoming: None,
            working: Arc::new(working.to_owned()),
        };
        let model = ThreeWayConflictModel::parse(working, Some(&stages));
        assert_eq!(model.total_conflicts(), 1);
    }

    #[gpui_kit::test]
    fn side_panes_scroll_vertically_and_keep_hunk_buttons_sticky_horizontally(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{Context, Render, ScrollDelta, point};

        struct Harness {
            model: ThreeWayConflictModel,
            result_editor: Entity<EditorState>,
            current_scroll: ConflictPaneScroll,
            incoming_scroll: ConflictPaneScroll,
        }

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let colors = cx.theme().colors;
                div()
                    .w(px(800.0))
                    .h(px(420.0))
                    .flex()
                    .child(render_conflict_workspace(
                        ConflictWorkspaceProps {
                            path: Some(Path::new("src/demo.rs")),
                            mode: ConflictViewMode::TwoPlusOne,
                            show_base: false,
                            inline_editing: false,
                            busy: false,
                            model: &self.model,
                            result_textarea: &self.result_editor,
                            cursor: None,
                            focus_handle: None,
                            current_scroll: &self.current_scroll,
                            incoming_scroll: &self.incoming_scroll,
                            span_highlights: &[],
                            search_overlays: Vec::new(),
                        },
                        ConflictWorkspaceCallbacks {
                            on_toggle_side: Rc::new(|_, _, _, _| {}),
                            on_set_choice: Rc::new(|_, _, _, _| {}),
                            on_sync_result_from_choices: Rc::new(|_, _, _| {}),
                            on_toggle_inline_editing: Rc::new(|_, _, _| {}),
                            on_click_line: Rc::new(|_, _, _, _| {}),
                            on_select_word: Rc::new(|_, _, _, _, _, _| {}),
                            on_line_context_menu: None,
                            on_request_redraw: None,
                        },
                        colors,
                        cx,
                    ))
            }
        }

        cx.update(gpui_kit::init);
        let long_line = format!("    let very_long_value = \"{}\";", "x".repeat(220));
        let mut working = String::from("<<<<<<< HEAD\n");
        working.push_str(&long_line);
        working.push_str("\n=======\n");
        working.push_str(&long_line);
        working.push_str("\n>>>>>>> feature\n");
        for i in 1..=80 {
            working.push_str(&format!("let line_{i} = {i};\n"));
        }
        let model = ThreeWayConflictModel::parse(&working, None);
        let current_scroll = ConflictPaneScroll::new();
        let incoming_scroll = ConflictPaneScroll::new();

        let (_, vcx) = cx.add_window_view({
            let current_scroll = current_scroll.clone();
            let incoming_scroll = incoming_scroll.clone();
            let initial_result = model.live_result();
            move |window, cx| {
                let result_editor = cx.new(|cx| {
                    let mut state = EditorState::new(window, cx)
                        .line_number(true)
                        .soft_wrap(false)
                        .searchable(true);
                    state.set_value(initial_result, window, cx);
                    state
                });
                Harness {
                    model,
                    result_editor,
                    current_scroll,
                    incoming_scroll,
                }
            }
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let current_bounds = vcx
            .debug_bounds("conflict-pane-current-scroll")
            .expect("current pane scroll bounds");
        let incoming_bounds = vcx
            .debug_bounds("conflict-pane-incoming-scroll")
            .expect("incoming pane scroll bounds");

        // Button must be immediately visible at scroll_x == 0 despite the 220-char line.
        let toggle_before = vcx
            .debug_bounds("conflict-pane-current-toggle-0")
            .expect("accept current button bounds");
        assert!(
            toggle_before.left() >= current_bounds.left()
                && toggle_before.right() <= current_bounds.right(),
            "accept button must be visible inside current pane without horizontal scroll: button={toggle_before:?} pane={current_bounds:?}"
        );

        // Vertical scroll works independently on both Current and Incoming panes.
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: current_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let current_y = current_scroll.vertical.0.borrow().base_handle.offset().y;
        let incoming_y = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
        assert!(
            current_y < px(0.0),
            "current pane must scroll vertically, got {current_y:?}"
        );
        assert_eq!(
            incoming_y,
            px(0.0),
            "scrolling current pane must not move incoming pane"
        );

        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: incoming_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let incoming_y_after = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
        assert!(
            incoming_y_after < px(0.0),
            "incoming pane must scroll vertically, got {incoming_y_after:?}"
        );

        // Scroll back to top and scroll horizontally right: button stays sticky in viewport.
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: current_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(180.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: current_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(-300.0), px(0.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            current_scroll.horizontal.offset().x < px(0.0),
            "current pane must scroll horizontally for long lines, got {:?}",
            current_scroll.horizontal.offset()
        );
        let current_y_back = current_scroll.vertical.0.borrow().base_handle.offset().y;
        assert_eq!(
            current_y_back,
            px(0.0),
            "vertical scroll should return to top, got {current_y_back:?}"
        );
        let toggle_after = vcx
            .debug_bounds("conflict-pane-current-toggle-0")
            .expect("accept current button bounds after horizontal scroll");
        assert!(
            toggle_after.left() >= current_bounds.left()
                && toggle_after.right() <= current_bounds.right(),
            "accept button must stay sticky inside current pane after horizontal scroll: button={toggle_after:?} pane={current_bounds:?}"
        );
    }

    #[test]
    fn extract_word_at_offset_handles_identifiers_and_boundaries() {
        let line = "const totalCount = compute_value(fooBar);";
        assert_eq!(extract_word_at_offset(line, 0), Some((0, "const".into())));
        assert_eq!(
            extract_word_at_offset(line, 10),
            Some((6, "totalCount".into()))
        );
        assert_eq!(
            extract_word_at_offset(line, 25),
            Some((19, "compute_value".into()))
        );
        assert_eq!(extract_word_at_offset(line, 17), None);
    }

    #[test]
    fn line_syntax_highlights_uses_line_relative_offsets_on_subsequent_lines() {
        let working = "fn alpha() {\n    let count = 42;\n<<<<<<< HEAD\n    let ours = true;\n=======\n    let theirs = false;\n>>>>>>> feat\n}\n";
        let model = ThreeWayConflictModel::parse(working, None);
        let (hl, ranges, _) = side_highlighter_for(
            Some(Path::new("src/sample.rs")),
            ConflictSide::Current,
            &model,
        );
        let hl = hl.expect("rust syntax highlighter should initialize");
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        let line_2 = "    let count = 42;";
        let range_2 = ranges.get(&2).expect("line 2 range");
        assert!(
            range_2.start > 0,
            "line 2 must have non-zero document offset"
        );
        let styles = line_syntax_highlights(line_2, Some(range_2), Some(hl.as_ref()), &theme);
        assert!(
            !styles.is_empty(),
            "line 2 must produce line-relative syntax highlights"
        );
        for (r, _) in &styles {
            assert!(r.start < r.end && r.end <= line_2.len());
        }
    }

    #[test]
    fn conflict_row_index_maps_lines_and_hunks_accurately() {
        let working = "line1\nline2\n<<<<<<< HEAD\nours1\n=======\ntheirs1\n>>>>>>> feat\nline4\n";
        let model = ThreeWayConflictModel::parse(working, None);
        assert_eq!(
            conflict_row_index_for_line(&model, ConflictSide::Current, false, 1),
            Some(0)
        );
        assert_eq!(
            conflict_row_index_for_hunk(&model, ConflictSide::Current, false, 0),
            Some(2)
        );
        assert_eq!(
            conflict_row_index_for_line(&model, ConflictSide::Current, false, 3),
            Some(3)
        );
        assert_eq!(
            conflict_row_index_for_line(&model, ConflictSide::Incoming, false, 3),
            Some(3)
        );
    }

    #[test]
    fn three_way_model_undo_redo_tracks_choices_and_overrides() {
        let choice_at = |model: &ThreeWayConflictModel, idx: usize| {
            model.segments.iter().find_map(|seg| match seg {
                ConflictSegment::Conflict(h) if h.index == idx => Some(h.choice),
                _ => None,
            })
        };
        let working = "top\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\nbottom\n";
        let mut model = ThreeWayConflictModel::parse(working, None);
        assert!(!model.has_undo());
        assert!(!model.has_redo());

        model.toggle_side(0, ConflictSide::Current);
        assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));
        assert!(model.has_undo());
        assert!(!model.has_redo());

        model.set_choice(0, ConflictHunkChoice::BothCurrentFirst);
        assert_eq!(
            choice_at(&model, 0),
            Some(ConflictHunkChoice::BothCurrentFirst)
        );
        assert_eq!(model.live_result(), "top\nours\ntheirs\nbottom\n");

        assert!(model.undo());
        assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));
        assert!(model.has_redo());

        assert!(model.undo());
        assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Unresolved));
        assert!(!model.has_undo());

        assert!(model.redo());
        assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Current));

        // New edit clears redo history.
        model.apply_all(ConflictHunkChoice::Incoming);
        assert_eq!(choice_at(&model, 0), Some(ConflictHunkChoice::Incoming));
        assert!(!model.has_redo());

        // Clearing manual override is undoable.
        model.manual_override = Some("custom\n".to_owned());
        model.clear_manual_override();
        assert!(model.manual_override.is_none());
        assert!(model.undo());
        assert_eq!(model.manual_override.as_deref(), Some("custom\n"));
    }

    #[test]
    fn inline_display_rows_and_hunk_index_reflect_resolved_and_base_states() {
        let working = "ctx\n<<<<<<< HEAD\nours\n||||||| base\nbase_line\n=======\ntheirs\n>>>>>>> feat\nend\n";
        let mut model = ThreeWayConflictModel::parse(working, None);
        let empty_ranges = HashMap::new();

        let (rows_no_base, _, _, _) =
            inline_display_rows_for(false, &model, &empty_ranges, &empty_ranges);
        assert_eq!(
            conflict_inline_row_index_for_hunk(&model, false, 0),
            Some(1)
        );
        assert!(
            rows_no_base
                .iter()
                .any(|r| matches!(r, InlineDisplayRow::HunkHeader { hunk_index: 0, .. }))
        );
        assert!(
            !rows_no_base
                .iter()
                .any(|r| matches!(r, InlineDisplayRow::BaseLine { .. }))
        );

        let (rows_with_base, _, _, _) =
            inline_display_rows_for(true, &model, &empty_ranges, &empty_ranges);
        assert!(
            rows_with_base
                .iter()
                .any(|r| matches!(r, InlineDisplayRow::BaseLine { .. }))
        );

        model.set_choice(0, ConflictHunkChoice::Incoming);
        let (resolved_rows, _, _, _) =
            inline_display_rows_for(false, &model, &empty_ranges, &empty_ranges);
        assert_eq!(
            conflict_inline_row_index_for_hunk(&model, false, 0),
            Some(1)
        );
        assert!(resolved_rows.iter().any(|r| matches!(
            r,
            InlineDisplayRow::ResolvedLine { side: ConflictSide::Incoming, text, .. }
                if text.as_ref() == "theirs"
        )));
        assert!(!resolved_rows.iter().any(|r| matches!(
            r,
            InlineDisplayRow::CurrentLine { text, .. } if text.as_ref() == "ours"
        )));
    }

    #[gpui_kit::test]
    fn initial_conflict_scrolls_to_first_hunk_and_result_active_line_reaches_right_edge(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{Context, Focusable as _, Render, ScrollStrategy};

        struct Harness {
            model: ThreeWayConflictModel,
            result_editor: Entity<EditorState>,
            current_scroll: ConflictPaneScroll,
            incoming_scroll: ConflictPaneScroll,
        }

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let colors = cx.theme().colors;
                div()
                    .w(px(800.0))
                    .h(px(420.0))
                    .flex()
                    .child(render_conflict_workspace(
                        ConflictWorkspaceProps {
                            path: Some(Path::new("src/demo.rs")),
                            mode: ConflictViewMode::TwoPlusOne,
                            show_base: false,
                            inline_editing: false,
                            busy: false,
                            model: &self.model,
                            result_textarea: &self.result_editor,
                            cursor: None,
                            focus_handle: None,
                            current_scroll: &self.current_scroll,
                            incoming_scroll: &self.incoming_scroll,
                            span_highlights: &[],
                            search_overlays: Vec::new(),
                        },
                        ConflictWorkspaceCallbacks {
                            on_toggle_side: Rc::new(|_, _, _, _| {}),
                            on_set_choice: Rc::new(|_, _, _, _| {}),
                            on_sync_result_from_choices: Rc::new(|_, _, _| {}),
                            on_toggle_inline_editing: Rc::new(|_, _, _| {}),
                            on_click_line: Rc::new(|_, _, _, _| {}),
                            on_select_word: Rc::new(|_, _, _, _, _, _| {}),
                            on_line_context_menu: None,
                            on_request_redraw: None,
                        },
                        colors,
                        cx,
                    ))
            }
        }

        cx.update(gpui_kit::init);
        let mut working = String::new();
        for i in 1..=80 {
            working.push_str(&format!("let leading_{i} = {i};\n"));
        }
        working.push_str("<<<<<<< HEAD\nlet ours = 1;\n=======\nlet theirs = 2;\n>>>>>>> feat\n");
        for i in 1..=20 {
            working.push_str(&format!("let trailing_{i} = {i};\n"));
        }

        let model = ThreeWayConflictModel::parse(&working, None);
        let current_scroll = ConflictPaneScroll::new();
        let incoming_scroll = ConflictPaneScroll::new();
        let current_hunk_row =
            conflict_row_index_for_hunk(&model, ConflictSide::Current, false, 0).expect("hunk 0");
        let incoming_hunk_row =
            conflict_row_index_for_hunk(&model, ConflictSide::Incoming, false, 0).expect("hunk 0");
        current_scroll
            .vertical
            .scroll_to_item(current_hunk_row, ScrollStrategy::Center);
        incoming_scroll
            .vertical
            .scroll_to_item(incoming_hunk_row, ScrollStrategy::Center);

        let initial_result = model.live_result();
        let first_conflict_offset = initial_result
            .find("\n<<<<<<<")
            .map(|ix| ix + 1)
            .expect("conflict marker");

        let (view, vcx) = cx.add_window_view({
            let current_scroll = current_scroll.clone();
            let incoming_scroll = incoming_scroll.clone();
            move |window, cx| {
                let result_editor = cx.new(|cx| {
                    let mut state = EditorState::new(window, cx)
                        .line_number(true)
                        .soft_wrap(false)
                        .searchable(true);
                    configure_conflict_result_scrollbar(&mut state);
                    state.set_value(initial_result, window, cx);
                    state.set_selected_range(first_conflict_offset..first_conflict_offset, cx);
                    state
                });
                Harness {
                    model,
                    result_editor,
                    current_scroll,
                    incoming_scroll,
                }
            }
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // 1. Current and Incoming side panes auto-scrolled down to hunk 0.
        let current_y = current_scroll.vertical.0.borrow().base_handle.offset().y;
        let incoming_y = incoming_scroll.vertical.0.borrow().base_handle.offset().y;
        assert!(
            current_y < px(-500.0),
            "current pane should auto-scroll to hunk 0, got {current_y:?}"
        );
        assert!(
            incoming_y < px(-500.0),
            "incoming pane should auto-scroll to hunk 0, got {incoming_y:?}"
        );

        // 2. Result editor scrolled down to the first conflict without stealing focus.
        let result_editor = view.read_with(vcx, |h, _| h.result_editor.clone());
        let (result_scroll_y, result_focused) = vcx.update(|window, cx| {
            let state = result_editor.read(cx);
            (
                state.scroll_offset().y,
                state.focus_handle(cx).is_focused(window),
            )
        });
        assert!(
            result_scroll_y < px(-500.0),
            "result editor should auto-scroll to first conflict, got {result_scroll_y:?}"
        );
        assert!(
            !result_focused,
            "auto-scrolling result editor must not steal focus"
        );

        // 3. Clicking / focusing the result editor paints the active-line quad flush to
        //    the right edge of conflict-pane-result (no 4px right-side gap).
        vcx.update(|window, cx| {
            result_editor.read(cx).focus_handle(cx).focus(window, cx);
            window.draw(cx).clear(cx);
        });
        let pane_bounds = vcx
            .debug_bounds("conflict-pane-result")
            .expect("conflict-pane-result bounds");
        let active_line_color = vcx.update(|_, cx| {
            cx.theme()
                .highlight_theme
                .style
                .editor_active_line
                .expect("editor_active_line color")
        });
        let (scale, max_active_right) = vcx.update(|window, _| {
            let scale = window.scale_factor();
            let active_bg = gpui_kit::Background::from(active_line_color);
            let max_right = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == active_bg)
                .map(|quad| px(quad.bounds.right().0 / scale))
                .fold(px(0.0), |acc, r| acc.max(r));
            (scale, max_right)
        });
        assert!(
            max_active_right >= pane_bounds.right() - px(1.0 / scale),
            "result active-line quad must reach flush to pane right edge: active_right={max_active_right:?} pane_right={:?}",
            pane_bounds.right()
        );
    }

    #[test]
    fn conflict_cursor_helpers_step_both_sides() {
        let working = concat!(
            "fn main() {\n",
            "<<<<<<< HEAD\n",
            "    let x = 1;\n",
            "=======\n",
            "    let x = 2;\n",
            "    let y = 3;\n",
            ">>>>>>> feature\n",
            "    println!(\"{x}\");\n",
            "}\n",
        );
        let model = ThreeWayConflictModel::parse(working, None);
        let current_lines = conflict_side_line_numbers(&model, ConflictSide::Current, false);
        assert_eq!(current_lines, vec![1, 2, 3, 4]);
        let incoming_lines = conflict_side_line_numbers(&model, ConflictSide::Incoming, false);
        assert_eq!(incoming_lines, vec![1, 2, 3, 4, 5]);

        assert_eq!(
            step_sorted_line_numbers(&current_lines, Some(1), 1),
            Some(2)
        );
        assert_eq!(
            step_sorted_line_numbers(&current_lines, Some(1), -1),
            Some(1)
        );
        assert_eq!(
            step_sorted_line_numbers(&incoming_lines, Some(3), 1),
            Some(4)
        );
        assert_eq!(
            step_sorted_line_numbers(&incoming_lines, Some(5), 1),
            Some(5)
        );
    }

    #[test]
    fn parser_recovers_after_stray_open_marker_and_blocks_diff3_base_marker() {
        let working = concat!(
            "<<<<<<< stray unclosed header\n",
            "plain text line\n",
            "<<<<<<< HEAD\n",
            "ours\n",
            "||||||| base\n",
            "ancestor\n",
            "=======\n",
            "theirs\n",
            ">>>>>>> feature\n",
        );
        let mut model = ThreeWayConflictModel::parse(working, None);
        assert_eq!(model.total_conflicts(), 1);
        let hunks: Vec<&ConflictHunk> = model
            .segments
            .iter()
            .filter_map(|seg| match seg {
                ConflictSegment::Conflict(hunk) => Some(hunk),
                ConflictSegment::Common { .. } => None,
            })
            .collect();
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].current_lines, vec!["ours"]);
        assert_eq!(
            hunks[0].base_lines.as_deref(),
            Some(&["ancestor".to_owned()][..])
        );
        assert_eq!(hunks[0].incoming_lines, vec!["theirs"]);

        assert!(ThreeWayConflictModel::has_conflict_markers(
            "||||||| base\n"
        ));
        model.set_choice(0, ConflictHunkChoice::Current);
        assert!(
            !model.is_ready_to_save(),
            "stray <<<<<<< in common must block save"
        );
        model.manual_override = Some("clean\n||||||| leftover\n".to_owned());
        assert!(!model.is_ready_to_save());
        model.manual_override = Some("clean\n".to_owned());
        assert!(model.is_ready_to_save());
    }
}
