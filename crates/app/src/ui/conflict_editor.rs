use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_git_core::ConflictStages;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::scroll::{ScrollableElement as _, ScrollbarAxis};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, Pixels, ScrollHandle, SharedString, Window, div, px,
};

use crate::settings::ConflictViewMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConflictSide {
    Current,
    Incoming,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConflictHunkChoice {
    #[default]
    Unresolved,
    Current,
    Incoming,
    BothCurrentFirst,
    BothIncomingFirst,
}

impl ConflictHunkChoice {
    pub(crate) fn is_resolved(self) -> bool {
        !matches!(self, Self::Unresolved)
    }

    pub(crate) fn includes_current(self) -> bool {
        matches!(
            self,
            Self::Current | Self::BothCurrentFirst | Self::BothIncomingFirst
        )
    }

    pub(crate) fn includes_incoming(self) -> bool {
        matches!(
            self,
            Self::Incoming | Self::BothCurrentFirst | Self::BothIncomingFirst
        )
    }

    /// Toggles `side` while preserving the order in which sides were selected:
    /// - Current then Incoming -> `BothCurrentFirst`
    /// - Incoming then Current -> `BothIncomingFirst`
    pub(crate) fn toggle(self, side: ConflictSide) -> Self {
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
pub(crate) struct ConflictHunk {
    pub(crate) index: usize,
    pub(crate) current_label: String,
    pub(crate) base_label: Option<String>,
    pub(crate) incoming_label: String,
    pub(crate) current_lines: Vec<String>,
    pub(crate) base_lines: Option<Vec<String>>,
    pub(crate) incoming_lines: Vec<String>,
    pub(crate) current_start_line: usize,
    pub(crate) incoming_start_line: usize,
    pub(crate) choice: ConflictHunkChoice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConflictSegment {
    Common {
        lines: Vec<String>,
        current_start_line: usize,
        incoming_start_line: usize,
    },
    Conflict(ConflictHunk),
}

static NEXT_CONFLICT_MODEL_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default)]
pub(crate) struct ThreeWayConflictModel {
    id: u64,
    pub(crate) segments: Vec<ConflictSegment>,
    pub(crate) trailing_newline: bool,
    pub(crate) has_base_stage: bool,
    pub(crate) active_hunk: Option<usize>,
    pub(crate) manual_override: Option<String>,
}

impl ThreeWayConflictModel {
    pub(crate) fn parse(working_text: &str, stages: Option<&ConflictStages>) -> Self {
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
                    if phase == ParsePhase::Current && l.starts_with("|||||||") {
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
        }
    }

    pub(crate) fn total_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(_)))
            .count()
    }

    pub(crate) fn resolved_conflicts(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| matches!(s, ConflictSegment::Conflict(h) if h.choice.is_resolved()))
            .count()
    }

    pub(crate) fn toggle_side(&mut self, hunk_index: usize, side: ConflictSide) {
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

    pub(crate) fn set_choice(&mut self, hunk_index: usize, choice: ConflictHunkChoice) {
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

    pub(crate) fn apply_all(&mut self, choice: ConflictHunkChoice) {
        for seg in &mut self.segments {
            if let ConflictSegment::Conflict(hunk) = seg {
                hunk.choice = choice;
            }
        }
        self.manual_override = None;
    }

    pub(crate) fn next_unresolved(&mut self, forward: bool) -> Option<usize> {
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
        let target = match self.active_hunk {
            None => {
                if forward {
                    unresolved[0]
                } else {
                    *unresolved.last().unwrap()
                }
            }
            Some(current) => {
                if forward {
                    unresolved
                        .iter()
                        .copied()
                        .find(|&ix| ix > current)
                        .unwrap_or(unresolved[0])
                } else {
                    unresolved
                        .iter()
                        .copied()
                        .rev()
                        .find(|&ix| ix < current)
                        .unwrap_or(*unresolved.last().unwrap())
                }
            }
        };
        self.active_hunk = Some(target);
        Some(target)
    }

    pub(crate) fn assemble_result(&self) -> String {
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

    pub(crate) fn live_result(&self) -> String {
        self.manual_override
            .clone()
            .unwrap_or_else(|| self.assemble_result())
    }

    pub(crate) fn has_conflict_markers(text: &str) -> bool {
        text.lines().any(|line| {
            let l = line.strip_suffix('\r').unwrap_or(line);
            l.starts_with("<<<<<<<")
                || (l.starts_with("=======") && l.trim_start_matches('=').trim().is_empty())
                || l.starts_with(">>>>>>>")
        })
    }

    pub(crate) fn is_ready_to_save(&self) -> bool {
        if let Some(text) = self.manual_override.as_deref() {
            return !Self::has_conflict_markers(text);
        }
        let line_is_marker = |line: &str| {
            let l = line.strip_suffix('\r').unwrap_or(line);
            l.starts_with("<<<<<<<")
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
pub(crate) fn changed_relative_to_base(base_lines: &[String], side_lines: &[String]) -> Vec<bool> {
    let base_set: HashSet<&str> = base_lines.iter().map(String::as_str).collect();
    side_lines
        .iter()
        .map(|line| !base_set.contains(line.as_str()))
        .collect()
}

pub(crate) type ConflictHunkSideCallback =
    Rc<dyn Fn(usize, ConflictSide, &mut Window, &mut gpui_kit::App)>;
pub(crate) type ConflictHunkChoiceCallback =
    Rc<dyn Fn(usize, ConflictHunkChoice, &mut Window, &mut gpui_kit::App)>;
pub(crate) type ConflictActionCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut gpui_kit::App)>;

pub(crate) struct ConflictWorkspaceProps<'a> {
    pub(crate) path: Option<&'a Path>,
    pub(crate) mode: ConflictViewMode,
    pub(crate) show_base: bool,
    pub(crate) busy: bool,
    pub(crate) model: &'a ThreeWayConflictModel,
    pub(crate) result_textarea: &'a Entity<EditorState>,
    pub(crate) current_scroll: &'a ScrollHandle,
    pub(crate) incoming_scroll: &'a ScrollHandle,
}

pub(crate) struct ConflictWorkspaceCallbacks {
    pub(crate) on_toggle_side: ConflictHunkSideCallback,
    pub(crate) on_set_choice: ConflictHunkChoiceCallback,
    pub(crate) on_sync_result_from_choices: ConflictActionCallback,
}

struct CachedSideHighlighter {
    model_id: u64,
    side_id: u8,
    highlighter: Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    line_ranges: Arc<HashMap<usize, Range<usize>>>,
    max_line_no: usize,
}

thread_local! {
    static CONFLICT_HL_CACHE: RefCell<Vec<CachedSideHighlighter>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn detect_conflict_language(path: &Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    if ext == "vue" {
        return Some("vue".to_owned());
    }
    if ext == "scss" || ext == "sass" {
        return Some("scss".to_owned());
    }
    let lang = gpui_kit::component::highlighter::Language::from_str(&ext);
    let name = lang.name();
    if name == "plain" || name == "text" || name == "unknown" {
        None
    } else {
        Some(name.to_owned())
    }
}

fn side_highlighter_for(
    path: Option<&Path>,
    side: ConflictSide,
    model: &ThreeWayConflictModel,
) -> (
    Option<Arc<gpui_kit::component::highlighter::SyntaxHighlighter>>,
    Arc<HashMap<usize, Range<usize>>>,
    usize,
) {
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
                .map(|e| (e.highlighter.clone(), Arc::clone(&e.line_ranges), e.max_line_no))
        });
        if let Some(hit) = hit {
            return hit;
        }
    }

    let lang = path.and_then(detect_conflict_language);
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
    let hl = lang.map(|lang| {
        let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(&lang);
        let rope = gpui_kit::component::Rope::from_str(&full_text);
        hl.update(None, &rope, None);
        Arc::new(hl)
    });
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

struct CodeLineStyle<'a> {
    font_family: SharedString,
    font_size: Pixels,
    row_height: Pixels,
    line_number_width: Pixels,
    highlighter: Option<&'a gpui_kit::component::highlighter::SyntaxHighlighter>,
    highlight_theme: &'a gpui_kit::component::highlighter::HighlightTheme,
    colors: ThemeColor,
}

pub(crate) fn render_conflict_workspace(
    props: ConflictWorkspaceProps<'_>,
    callbacks: ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let current_pane = render_side_pane(
        props.path,
        ConflictSide::Current,
        props.mode,
        props.show_base,
        props.busy,
        props.model,
        props.current_scroll,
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
        props.incoming_scroll,
        &callbacks,
        colors,
        cx,
    );
    let result_pane = render_result_pane(
        props.busy,
        props.model,
        props.result_textarea,
        &callbacks,
        colors,
        cx,
    );

    match props.mode {
        ConflictViewMode::TwoPlusOne => div()
            .debug_selector(|| "conflict-workspace-2plus1".into())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .child(
                v_resizable("conflict-2plus1-v")
                    .child(
                        resizable_panel()
                            .size_range(px(120.0)..px(4000.0))
                            .child(
                                h_resizable("conflict-2plus1-top-h")
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0)..px(4000.0))
                                            .child(current_pane),
                                    )
                                    .child(
                                        resizable_panel()
                                            .size_range(px(160.0)..px(4000.0))
                                            .child(incoming_pane),
                                    ),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(120.0)..px(4000.0))
                            .child(result_pane),
                    ),
            )
            .into_any_element(),
        ConflictViewMode::ThreeColumn => div()
            .debug_selector(|| "conflict-workspace-3col".into())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .child(
                h_resizable("conflict-3col-h")
                    .child(
                        resizable_panel()
                            .size_range(px(160.0)..px(4000.0))
                            .child(current_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(180.0)..px(4000.0))
                            .child(result_pane),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(160.0)..px(4000.0))
                            .child(incoming_pane),
                    ),
            )
            .into_any_element(),
        ConflictViewMode::Inline => div().into_any_element(),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_side_pane(
    path: Option<&Path>,
    side: ConflictSide,
    mode: ConflictViewMode,
    show_base: bool,
    busy: bool,
    model: &ThreeWayConflictModel,
    scroll_handle: &ScrollHandle,
    callbacks: &ConflictWorkspaceCallbacks,
    colors: ThemeColor,
    cx: &App,
) -> AnyElement {
    let (pane_id, title, accent) = match side {
        ConflictSide::Current => (
            "conflict-pane-current",
            crate::t!("conflict.pane_current").to_string(),
            colors.info,
        ),
        ConflictSide::Incoming => (
            "conflict-pane-incoming",
            crate::t!("conflict.pane_incoming").to_string(),
            colors.success,
        ),
    };
    let theme = cx.theme();
    let font_size = theme.mono_font_size;
    let row_height = font_size * 1.6;
    let (highlighter, line_ranges, max_line_no) = side_highlighter_for(path, side, model);
    let line_digits = max_line_no.max(1).ilog10() as usize + 1;
    let line_number_width = font_size * 0.72 * line_digits as f32 + px(16.0);
    let line_style = CodeLineStyle {
        font_family: theme.mono_font_family.clone(),
        font_size,
        row_height,
        line_number_width,
        highlighter: highlighter.as_deref(),
        highlight_theme: theme.highlight_theme.as_ref(),
        colors,
    };

    let scroll_x = (-scroll_handle.offset().x).max(px(0.0));
    let mut rows: Vec<AnyElement> = Vec::new();
    for (seg_ix, seg) in model.segments.iter().enumerate() {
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
                    rows.push(render_code_line(
                        line_no,
                        line,
                        line_ranges.get(&line_no).cloned(),
                        None,
                        None,
                        &line_style,
                    ));
                }
            }
            ConflictSegment::Conflict(hunk) => {
                let is_active = model.active_hunk == Some(hunk.index);
                let included = match side {
                    ConflictSide::Current => hunk.choice.includes_current(),
                    ConflictSide::Incoming => hunk.choice.includes_incoming(),
                };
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
                let base_diff = hunk
                    .base_lines
                    .as_deref()
                    .map(|base| changed_relative_to_base(base, hunk_lines));

                let on_toggle = callbacks.on_toggle_side.clone();
                let on_both_ci = callbacks.on_set_choice.clone();
                let on_both_ic = callbacks.on_set_choice.clone();
                let hunk_ix = hunk.index;

                let accept_label = match (mode, side, included) {
                    (ConflictViewMode::ThreeColumn, ConflictSide::Current, false) => {
                        format!("{} >>", crate::t!("conflict.accept_current"))
                    }
                    (ConflictViewMode::ThreeColumn, ConflictSide::Incoming, false) => {
                        format!("<< {}", crate::t!("conflict.accept_incoming"))
                    }
                    (_, ConflictSide::Current, true) => {
                        crate::t!("conflict.accepted_current").to_string()
                    }
                    (_, ConflictSide::Incoming, true) => {
                        crate::t!("conflict.accepted_incoming").to_string()
                    }
                    (_, ConflictSide::Current, false) => {
                        crate::t!("conflict.accept_current").to_string()
                    }
                    (_, ConflictSide::Incoming, false) => {
                        crate::t!("conflict.accept_incoming").to_string()
                    }
                };

                let mut hunk_box = div()
                    .id((pane_id, seg_ix))
                    .my_1()
                    .mx_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(if is_active {
                        accent
                    } else if hunk.choice.is_resolved() {
                        colors.border
                    } else {
                        colors.warning.opacity(0.65)
                    })
                    .bg(if included {
                        accent.opacity(0.10)
                    } else {
                        colors.sidebar.opacity(0.35)
                    })
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .bg(if is_active {
                                accent.opacity(0.18)
                            } else {
                                colors.sidebar.opacity(0.7)
                            })
                            .border_b_1()
                            .border_color(colors.border.opacity(0.7))
                            .child(
                                div()
                                    .pl(scroll_x + px(8.0))
                                    .pr_2()
                                    .py_1()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(if hunk.choice.is_resolved() {
                                                accent
                                            } else {
                                                colors.warning
                                            })
                                            .child(format!("#{} · {side_label}", hunk.index + 1)),
                                    )
                                    .child(
                                        Button::new(format!("{pane_id}-toggle-{hunk_ix}"))
                                            .debug_selector(move || {
                                                format!("{pane_id}-toggle-{hunk_ix}")
                                            })
                                            .label(accept_label)
                                            .when(included, |b| b.primary())
                                            .when(!included, |b| b.secondary())
                                            .compact()
                                            .disabled(busy)
                                            .on_click(move |_, window, cx| {
                                                on_toggle(hunk_ix, side, window, cx);
                                            }),
                                    )
                                    .when(side == ConflictSide::Current, |hdr| {
                                        hdr.child(
                                            Button::new(format!("{pane_id}-both-ci-{hunk_ix}"))
                                                .label(
                                                    crate::t!("conflict.both_current_first")
                                                        .to_string(),
                                                )
                                                .when(
                                                    hunk.choice
                                                        == ConflictHunkChoice::BothCurrentFirst,
                                                    |b| b.secondary(),
                                                )
                                                .when(
                                                    hunk.choice
                                                        != ConflictHunkChoice::BothCurrentFirst,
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
                                    })
                                    .when(side == ConflictSide::Incoming, |hdr| {
                                        hdr.child(
                                            Button::new(format!("{pane_id}-both-ic-{hunk_ix}"))
                                                .label(
                                                    crate::t!("conflict.both_incoming_first")
                                                        .to_string(),
                                                )
                                                .when(
                                                    hunk.choice
                                                        == ConflictHunkChoice::BothIncomingFirst,
                                                    |b| b.secondary(),
                                                )
                                                .when(
                                                    hunk.choice
                                                        != ConflictHunkChoice::BothIncomingFirst,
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
                                    }),
                            ),
                    );

                if show_base && let Some(base_lines) = hunk.base_lines.as_deref() {
                    hunk_box = hunk_box.child(
                        div()
                            .px_2()
                            .py_1()
                            .bg(colors.muted.opacity(0.35))
                            .border_b_1()
                            .border_color(colors.border.opacity(0.6))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(crate::t!("conflict.base_ancestor").to_string()),
                            )
                            .children(if base_lines.is_empty() {
                                vec![
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(crate::t!("conflict.base_empty").to_string())
                                        .into_any_element(),
                                ]
                            } else {
                                base_lines
                                    .iter()
                                    .enumerate()
                                    .map(|(b_ix, b_line)| {
                                        render_code_line(
                                            b_ix + 1,
                                            b_line,
                                            None,
                                            None,
                                            Some(colors.muted_foreground),
                                            &line_style,
                                        )
                                    })
                                    .collect()
                            }),
                    );
                }

                if hunk_lines.is_empty() {
                    hunk_box = hunk_box.child(
                        div()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(crate::t!("conflict.empty_side").to_string()),
                    );
                } else {
                    for (l_ix, line) in hunk_lines.iter().enumerate() {
                        let line_no = start_no + l_ix;
                        let changed = base_diff
                            .as_ref()
                            .and_then(|flags| flags.get(l_ix).copied())
                            .unwrap_or(false);
                        let line_bg = if changed {
                            Some(accent.opacity(0.18))
                        } else {
                            None
                        };
                        let marker = if changed { Some(accent) } else { None };
                        hunk_box = hunk_box.child(render_code_line(
                            line_no,
                            line,
                            line_ranges.get(&line_no).cloned(),
                            line_bg,
                            marker,
                            &line_style,
                        ));
                    }
                }

                rows.push(hunk_box.into_any_element());
            }
        }
    }
    rows.push(
        div()
            .h(crate::ui::diff_viewer::bottom_spacer_height_for("conflict-side"))
            .flex_shrink_0()
            .into_any_element(),
    );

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
                ))
                .child(
                    div()
                        .id(format!("{pane_id}-scroll"))
                        .debug_selector(move || format!("{pane_id}-scroll"))
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_start()
                        .overflow_scroll()
                        .track_scroll(scroll_handle)
                        .on_scroll(move |event, window, _| {
                            if event.delta.pixel_delta(px(16.0)).x != px(0.0) {
                                window.refresh();
                            }
                        })
                        .child(
                            div()
                                .flex_none()
                                .size_auto()
                                .min_size_full()
                                .py_1()
                                .flex()
                                .flex_col()
                                .children(rows),
                        ),
                )
                .scrollbar(scroll_handle, ScrollbarAxis::Both),
        )
        .into_any_element()
}

fn render_result_pane(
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
            div()
                .flex_1()
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    Editor::new(result_textarea)
                        .appearance(false)
                        .bordered(false)
                        .h_full()
                        .w_full()
                        .flex_1()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(theme.mono_font_size),
                )
        })
        .into_any_element()
}

fn render_code_line(
    line_no: usize,
    text: &str,
    byte_range: Option<Range<usize>>,
    bg: Option<gpui_kit::Hsla>,
    accent_bar: Option<gpui_kit::Hsla>,
    style: &CodeLineStyle<'_>,
) -> AnyElement {
    let code_el: AnyElement = if text.is_empty() {
        " ".into_any_element()
    } else if let (Some(hl), Some(range)) = (style.highlighter, byte_range) {
        let highlights: Vec<_> = hl
            .styles(&range, style.highlight_theme)
            .into_iter()
            .filter(|(r, _)| {
                r.start < r.end
                    && r.end <= text.len()
                    && text.is_char_boundary(r.start)
                    && text.is_char_boundary(r.end)
            })
            .collect();
        if highlights.is_empty() {
            text.to_owned().into_any_element()
        } else {
            gpui_kit::StyledText::new(text.to_owned())
                .with_highlights(highlights)
                .into_any_element()
        }
    } else {
        text.to_owned().into_any_element()
    };

    div()
        .min_w_full()
        .h(style.row_height)
        .flex_shrink_0()
        .flex()
        .items_center()
        .when_some(bg, |row, bg| row.bg(bg))
        .font_family(style.font_family.clone())
        .text_size(style.font_size)
        .child(
            div()
                .w(px(3.0))
                .h(style.row_height)
                .flex_shrink_0()
                .when_some(accent_bar, |bar, color| bar.bg(color)),
        )
        .child(
            div()
                .w(style.line_number_width)
                .flex_shrink_0()
                .pr_2()
                .text_right()
                .text_color(style.colors.muted_foreground.opacity(0.75))
                .child(line_no.to_string()),
        )
        .child(
            div()
                .flex_1()
                .px_1p5()
                .whitespace_nowrap()
                .text_color(style.colors.foreground)
                .child(code_el),
        )
        .into_any_element()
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
            current_scroll: ScrollHandle,
            incoming_scroll: ScrollHandle,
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
                            busy: false,
                            model: &self.model,
                            result_textarea: &self.result_editor,
                            current_scroll: &self.current_scroll,
                            incoming_scroll: &self.incoming_scroll,
                        },
                        ConflictWorkspaceCallbacks {
                            on_toggle_side: Rc::new(|_, _, _, _| {}),
                            on_set_choice: Rc::new(|_, _, _, _| {}),
                            on_sync_result_from_choices: Rc::new(|_, _, _| {}),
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
        let current_scroll = ScrollHandle::new();
        let incoming_scroll = ScrollHandle::new();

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
        assert!(
            current_scroll.offset().y < px(0.0),
            "current pane must scroll vertically, got {:?}",
            current_scroll.offset()
        );
        assert_eq!(
            incoming_scroll.offset().y,
            px(0.0),
            "scrolling current pane must not move incoming pane"
        );

        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: incoming_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            incoming_scroll.offset().y < px(0.0),
            "incoming pane must scroll vertically, got {:?}",
            incoming_scroll.offset()
        );

        // Scroll back to top and scroll horizontally right: button stays sticky in viewport.
        vcx.simulate_event(gpui_kit::ScrollEvent {
            position: current_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(-300.0), px(180.0))),
            ..Default::default()
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            current_scroll.offset().x < px(0.0),
            "current pane must scroll horizontally for long lines, got {:?}",
            current_scroll.offset()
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
}
