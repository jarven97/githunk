use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lru::LruCache;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{
    Disableable, InteractiveElementExt, ResizeHandleRenderer, ResizeHandleState, Selectable,
    TooltipPositioner,
};
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar, ScrollbarMode};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, Context, Corners, DragMoveEvent, Empty, Entity, Focusable, Hsla, Pixels,
    Point, ScrollHandle, SharedString, StyleRefinement, TextAlign, TextRun, TouchPhase, WeakEntity,
    canvas, deferred, div, fill, linear_color_stop, linear_gradient, point, px, relative, rems,
    size,
};
use review_model::{GraphLayout, GraphRow, LaneIndex};

use crate::{CommitGraphColumn, GitHunk, state::RepoTab, state::repo_tab::CommitAuthor};

const COLUMN_GAP: f32 = 12.0;
const COLUMN_COUNT: usize = 6;
const COLUMN_GAP_COUNT: usize = COLUMN_COUNT - 1;
const REFS_INSET_REMS: f32 = 0.75;
/// Dash length of a stash line. The gap between dashes matches it, so the mark
/// stays readable at the two-pixel lane width.
const DEFAULT_DASH: gpui_kit::Pixels = gpui_kit::px(4.0);
/// Samples used to turn a bend into a dashed curve.
const DASH_CURVE_SAMPLES: usize = 12;
const TAG_HORIZONTAL_PADDING: f32 = 6.0;
const REF_ICON_SIZE: f32 = 11.0;
const REF_ICON_GAP: f32 = 3.0;
const REF_PAIR_GAP: f32 = 2.0;
const REF_COUNT_FONT_SIZE: f32 = 10.0;
const BASE_ROW_HEIGHT_REMS: f32 = 2.25;
const BASE_LANE_STEP: f32 = 22.0;
/// Horizontal padding inside the graph column: lanes start this far from the
/// column edge and nodes keep the same inset on the right.
const LANE_INSET_LEFT: f32 = 12.0;
const LANE_INSET_RIGHT: f32 = 9.0;
pub(crate) const DEFAULT_COLUMN_WIDTHS: [f32; 6] = [176.0, 260.0, 0.0, 80.0, 100.0, 52.0];
const COMMIT_GRAPH_TOOLTIP_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY + 100;
const COMMIT_TEXT_CACHE_CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WipRowState {
    pub(crate) head_commit_index: usize,
    pub(crate) lane: LaneIndex,
    pub(crate) color: usize,
    pub(crate) change_count: usize,
}

pub(crate) fn wip_row_for(
    history: &git_core::CommitHistory,
    layout: &GraphLayout,
    working_tree_change_count: usize,
) -> Option<WipRowState> {
    if working_tree_change_count == 0 {
        return None;
    }
    let head = history.head?;
    let head_commit_index = history
        .commits
        .iter()
        .position(|commit| commit.oid == head)?;
    let row = layout.rows.get(head_commit_index)?;
    Some(WipRowState {
        head_commit_index,
        lane: row.lane,
        color: usize::from(row.color),
        change_count: working_tree_change_count,
    })
}

pub(crate) fn commit_row_offset_for_tab(tab: &RepoTab) -> usize {
    let Some(history) = tab.history() else {
        return 0;
    };
    let Some(layout) = tab.graph_layout() else {
        return 0;
    };
    usize::from(wip_row_for(history, layout, tab.changes().len()).is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CommitTextRowKey {
    index: usize,
    selected: bool,
    dimmed: bool,
    is_active_search_match: bool,
}

#[derive(Clone, Debug, Default)]
struct RefSlotMetadata {
    branch_upstreams: Vec<(String, String)>,
    remote_names_longest_first: Vec<String>,
    fingerprint: u64,
}

impl RefSlotMetadata {
    fn from_snapshot(snapshot: Option<&git_core::RepoSnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self::default();
        };
        let mut remote_names_longest_first: Vec<String> = snapshot
            .remotes
            .iter()
            .map(|remote| remote.name.clone())
            .collect();
        for remote_branch in &snapshot.remote_branches {
            if let Some((remote, _)) = remote_branch.split_once('/')
                && !remote.is_empty()
                && !remote_names_longest_first
                    .iter()
                    .any(|existing| existing == remote)
            {
                remote_names_longest_first.push(remote.to_owned());
            }
        }
        remote_names_longest_first.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        let mut hasher = DefaultHasher::new();
        snapshot.branch_upstreams.hash(&mut hasher);
        remote_names_longest_first.hash(&mut hasher);
        Self {
            branch_upstreams: snapshot.branch_upstreams.clone(),
            remote_names_longest_first,
            fingerprint: hasher.finish(),
        }
    }
}

#[derive(Clone, Debug)]
struct CommitTextEpoch {
    column_widths_bits: [u32; 6],
    rem_size_bits: u32,
    fg_bits: [u32; 4],
    accent_fg_bits: [u32; 4],
    muted_fg_bits: [u32; 4],
    highlight_fg_bits: [u32; 4],
    warning_bits: [u32; 4],
    palette_hash: u64,
    author_filter_active: bool,
    search_query: SharedString,
    ref_metadata_fingerprint: u64,
    locale: String,
}

fn hsla_bits(color: gpui_kit::Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

fn lane_palette_hash(colors: ThemeColor) -> u64 {
    let mut hasher = DefaultHasher::new();
    for color in lane_palette(colors) {
        hsla_bits(color).hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct AuthorInitialKey {
    initials: [char; 2],
    len: u8,
    fill_bits: [u32; 4],
}

fn author_initials_key(initials: &str, fill: Hsla) -> AuthorInitialKey {
    let mut chars = initials.chars();
    let first = chars.next().unwrap_or('?');
    let second = chars.next().unwrap_or('\0');
    let len = if second == '\0' { 1 } else { 2 };
    AuthorInitialKey {
        initials: [first, second],
        len,
        fill_bits: hsla_bits(fill),
    }
}

struct CommitTextCache {
    history: Option<Arc<git_core::CommitHistory>>,
    epoch: Option<CommitTextEpoch>,
    rows: LruCache<CommitTextRowKey, Rc<PreparedCommitText>>,
    branch_owners: Vec<Option<usize>>,
    ghost_refs: LruCache<usize, Rc<PreparedRefSlot>>,
    wip_label: Option<FittedText>,
    author_initials: std::collections::HashMap<AuthorInitialKey, gpui_kit::ShapedLine>,
}

impl Default for CommitTextCache {
    fn default() -> Self {
        Self {
            history: None,
            epoch: None,
            rows: LruCache::new(
                NonZeroUsize::new(COMMIT_TEXT_CACHE_CAPACITY).expect("nonzero text cache capacity"),
            ),
            branch_owners: Vec::new(),
            ghost_refs: LruCache::new(
                NonZeroUsize::new(64).expect("nonzero ghost ref cache capacity"),
            ),
            wip_label: None,
            author_initials: std::collections::HashMap::new(),
        }
    }
}

impl CommitTextCache {
    #[allow(clippy::too_many_arguments)]
    fn sync_epoch(
        &mut self,
        commits: &Arc<git_core::CommitHistory>,
        layout: &GraphLayout,
        ref_metadata: &RefSlotMetadata,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        colors: ThemeColor,
        author_filter_active: bool,
        search_query: &SharedString,
    ) {
        let palette_hash = lane_palette_hash(colors);
        let locale = crate::i18n::current();
        let column_widths_bits = column_widths.map(f32::to_bits);
        let rem_size_bits = f32::from(rem_size).to_bits();
        let fg_bits = hsla_bits(colors.foreground);
        let accent_fg_bits = hsla_bits(colors.accent_foreground);
        let muted_fg_bits = hsla_bits(colors.muted_foreground);
        let highlight_fg_bits = hsla_bits(colors.list_highlight_foreground);
        let warning_bits = hsla_bits(colors.warning);
        let history_matches = self
            .history
            .as_ref()
            .is_some_and(|cached| Arc::ptr_eq(cached, commits));
        let palette_changed = self
            .epoch
            .as_ref()
            .is_none_or(|current| current.palette_hash != palette_hash);
        let ref_meta_changed = self
            .epoch
            .as_ref()
            .is_none_or(|current| current.ref_metadata_fingerprint != ref_metadata.fingerprint);
        if !history_matches || ref_meta_changed {
            self.branch_owners = compute_commit_branch_owners(commits, layout, ref_metadata);
            self.ghost_refs.clear();
        }
        if history_matches
            && let Some(current) = &self.epoch
            && current.column_widths_bits == column_widths_bits
            && current.rem_size_bits == rem_size_bits
            && current.fg_bits == fg_bits
            && current.accent_fg_bits == accent_fg_bits
            && current.muted_fg_bits == muted_fg_bits
            && current.highlight_fg_bits == highlight_fg_bits
            && current.warning_bits == warning_bits
            && current.palette_hash == palette_hash
            && current.author_filter_active == author_filter_active
            && &current.search_query == search_query
            && current.ref_metadata_fingerprint == ref_metadata.fingerprint
            && current.locale == locale
        {
            return;
        }
        self.history = Some(Arc::clone(commits));
        self.epoch = Some(CommitTextEpoch {
            column_widths_bits,
            rem_size_bits,
            fg_bits,
            accent_fg_bits,
            muted_fg_bits,
            highlight_fg_bits,
            warning_bits,
            palette_hash,
            author_filter_active,
            search_query: search_query.clone(),
            ref_metadata_fingerprint: ref_metadata.fingerprint,
            locale,
        });
        self.rows.clear();
        self.ghost_refs.clear();
        self.wip_label = None;
        if palette_changed {
            self.author_initials.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn get_or_fit_ghost_ref(
        &mut self,
        commits: &git_core::CommitHistory,
        tip_index: usize,
        ref_metadata: &RefSlotMetadata,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        colors: ThemeColor,
        window: &mut gpui_kit::Window,
    ) -> Option<Rc<PreparedRefSlot>> {
        if let Some(cached) = self.ghost_refs.get(&tip_index) {
            return Some(Rc::clone(cached));
        }
        let tip = commits.commits.get(tip_index)?;
        let prepared = prepare_ref_slot_with_mode(
            &tip.refs,
            ref_metadata,
            column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
            colors.muted_foreground.opacity(0.85),
            "",
            None,
            true,
            window,
        )?;
        let rc = Rc::new(prepared);
        self.ghost_refs.put(tip_index, Rc::clone(&rc));
        Some(rc)
    }

    fn get_or_shape_author_initial(
        &mut self,
        author_name: &str,
        node_fill: Hsla,
        colors: ThemeColor,
        window: &mut gpui_kit::Window,
    ) -> &gpui_kit::ShapedLine {
        let initials = author_initials(author_name);
        let key = author_initials_key(&initials, node_fill);
        self.author_initials.entry(key).or_insert_with(|| {
            let text_color = contrasting_node_ink(node_fill, colors);
            let font_size = if key.len <= 1 { px(10.0) } else { px(8.5) };
            let run = TextRun {
                len: initials.len(),
                font: gpui_kit::Font {
                    weight: gpui_kit::FontWeight::BOLD,
                    ..Default::default()
                },
                color: text_color,
                ..Default::default()
            };
            window.text_system().shape_line(
                initials.into(),
                font_size,
                std::slice::from_ref(&run),
                None,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn get_or_fit_synced(
        &mut self,
        commits: &Arc<git_core::CommitHistory>,
        ref_metadata: &RefSlotMetadata,
        index: usize,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        ref_color: gpui_kit::Hsla,
        colors: ThemeColor,
        selected: bool,
        is_active_search_match: bool,
        content_opacity: f32,
        author_filter_active: bool,
        is_dimmed: bool,
        search_query: &str,
        window: &mut gpui_kit::Window,
    ) -> Rc<PreparedCommitText> {
        let key = CommitTextRowKey {
            index,
            selected,
            dimmed: is_dimmed,
            is_active_search_match,
        };
        if let Some(cached) = self.rows.get(&key) {
            return Rc::clone(cached);
        }
        let fitted = Rc::new(fitted_commit_text(
            &commits.commits[index],
            ref_metadata,
            column_widths,
            rem_size,
            ref_color,
            colors,
            selected,
            is_active_search_match,
            content_opacity,
            author_filter_active,
            is_dimmed,
            search_query,
            window,
        ));
        self.rows.put(key, Rc::clone(&fitted));
        fitted
    }

    #[allow(clippy::too_many_arguments)]
    fn get_or_fit(
        &mut self,
        commits: &Arc<git_core::CommitHistory>,
        layout: &GraphLayout,
        ref_metadata: &RefSlotMetadata,
        index: usize,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        ref_color: gpui_kit::Hsla,
        colors: ThemeColor,
        selected: bool,
        is_active_search_match: bool,
        content_opacity: f32,
        author_filter_active: bool,
        is_dimmed: bool,
        search_query: &SharedString,
        window: &mut gpui_kit::Window,
    ) -> Rc<PreparedCommitText> {
        self.sync_epoch(
            commits,
            layout,
            ref_metadata,
            column_widths,
            rem_size,
            colors,
            author_filter_active,
            search_query,
        );
        self.get_or_fit_synced(
            commits,
            ref_metadata,
            index,
            column_widths,
            rem_size,
            ref_color,
            colors,
            selected,
            is_active_search_match,
            content_opacity,
            author_filter_active,
            is_dimmed,
            search_query.as_ref(),
            window,
        )
    }

    fn get_or_fit_wip_label(
        &mut self,
        change_count: usize,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        color: gpui_kit::Hsla,
        window: &mut gpui_kit::Window,
    ) -> &FittedText {
        let label = format!(
            "{}  ·  {}",
            crate::t!("graph.wip_label"),
            crate::t!("footer.changed", count = change_count)
        );
        let max_width = column_text_width(column_widths, CommitGraphColumn::Description, rem_size);
        let matches_cached = self
            .wip_label
            .as_ref()
            .is_some_and(|cached| cached.text == label && cached.max_width == max_width);
        if !matches_cached {
            self.wip_label = Some(fit_text_highlighted(
                &label,
                max_width,
                px(14.0),
                color,
                gpui_kit::FontWeight::MEDIUM,
                &[],
                None,
                window,
            ));
        }
        self.wip_label.as_ref().expect("wip label was just shaped")
    }
}

fn author_initials(name: &str) -> String {
    let trimmed = name.trim();
    let trimmed = trimmed
        .split('<')
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(trimmed);
    let tokens: Vec<&str> = trimmed
        .split(|ch: char| ch.is_whitespace() || matches!(ch, '_' | '-' | '.'))
        .filter(|part| part.chars().any(char::is_alphanumeric))
        .collect();
    let uppercase_char = |ch: char| -> char { ch.to_uppercase().next().unwrap_or(ch) };
    if tokens.len() >= 2 {
        let first = tokens[0].chars().find(|ch| ch.is_alphanumeric());
        let second = tokens[1].chars().find(|ch| ch.is_alphanumeric());
        let mut result = String::with_capacity(2);
        if let Some(ch) = first {
            result.push(uppercase_char(ch));
        }
        if let Some(ch) = second {
            result.push(uppercase_char(ch));
        }
        if !result.is_empty() {
            return result;
        }
    }
    if let Some(word) = tokens.first() {
        let mut chars = word.chars().filter(|ch| ch.is_alphanumeric());
        if let Some(first) = chars.next() {
            let rest: Vec<char> = chars.collect();
            let has_lowercase = first.is_lowercase() || rest.iter().any(|ch| ch.is_lowercase());
            if has_lowercase && let Some(camel) = rest.into_iter().find(|ch| ch.is_uppercase()) {
                return format!("{}{}", uppercase_char(first), camel);
            }
            return uppercase_char(first).to_string();
        }
    }
    "?".to_owned()
}

fn rgba_luminance(rgb: gpui_kit::Rgba) -> f32 {
    0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b
}

fn contrasting_node_ink(fill: Hsla, colors: ThemeColor) -> Hsla {
    let fill_lum = rgba_luminance(fill.to_rgb());
    let fg_lum = rgba_luminance(colors.foreground.to_rgb());
    let bg_lum = rgba_luminance(colors.background.to_rgb());
    if (fill_lum - fg_lum).abs() >= (fill_lum - bg_lum).abs() {
        colors.foreground
    } else {
        colors.background
    }
}

fn compute_commit_branch_owners(
    commits: &git_core::CommitHistory,
    layout: &GraphLayout,
    ref_metadata: &RefSlotMetadata,
) -> Vec<Option<usize>> {
    let count = commits.commits.len();
    let mut owners = vec![None; count];
    if count == 0 {
        return owners;
    }

    let mut oid_to_index = std::collections::HashMap::with_capacity(count);
    for (index, commit) in commits.commits.iter().enumerate() {
        oid_to_index.insert(commit.oid, index);
    }

    let mut has_branch_ref = vec![false; count];
    let mut has_any_ref = vec![false; count];
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) || commit.refs.is_empty() {
            continue;
        }
        let badges = build_ref_slot_badges(&commit.refs, ref_metadata);
        if badges.is_empty() {
            continue;
        }
        has_any_ref[index] = true;
        has_branch_ref[index] = badges
            .iter()
            .any(|badge| badge.has_local || badge.has_remote);
    }

    // Pass 1: propagate direct first-parent branch spines (HEAD/branches win over tags).
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) {
            continue;
        }
        if has_branch_ref[index] || (has_any_ref[index] && owners[index].is_none()) {
            owners[index] = Some(index);
        }
        let Some(owner) = owners[index] else {
            continue;
        };
        if let Some(first_parent) = commit.parents.first()
            && let Some(&parent_idx) = oid_to_index.get(first_parent)
            && !layout.rows.get(parent_idx).is_some_and(|row| row.is_stash)
            && owners[parent_idx].is_none()
        {
            owners[parent_idx] = Some(owner);
        }
    }

    // Pass 2: attribute merged-in anonymous side branches to the enclosing branch tip.
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) {
            continue;
        }
        let Some(owner) = owners[index] else {
            continue;
        };
        for parent in &commit.parents {
            if let Some(&parent_idx) = oid_to_index.get(parent)
                && !layout.rows.get(parent_idx).is_some_and(|row| row.is_stash)
                && owners[parent_idx].is_none()
            {
                owners[parent_idx] = Some(owner);
            }
        }
    }

    owners
}

#[derive(Clone, Default)]
struct CommitTextCacheHandle(Rc<RefCell<CommitTextCache>>);

impl CommitTextCacheHandle {
    fn owner_oid_for_commit(
        &self,
        commit_index: usize,
        commits: &git_core::CommitHistory,
    ) -> Option<[u8; 20]> {
        let cache = self.0.borrow();
        let tip_index = cache.branch_owners.get(commit_index).copied().flatten()?;
        commits.commits.get(tip_index).map(|commit| commit.oid)
    }
}

struct DraggedColumn;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitHighlight {
    Selected,
    Base,
    Target,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HoveredCommit {
    oid: [u8; 20],
    index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommitGraphTooltipColumn {
    Ref,
    Subject,
    Date,
    Author,
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CommitGraphTooltipTarget {
    commit: HoveredCommit,
    visual_index: usize,
    column: CommitGraphTooltipColumn,
}

struct CommitGraphTooltip {
    target: CommitGraphTooltipTarget,
    text: String,
    bounds: Bounds<gpui_kit::Pixels>,
}

#[derive(Default)]
struct CommitGraphHover {
    position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
}

impl CommitGraphHover {
    fn hovered_wip(
        &self,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        commit_count: usize,
    ) -> bool {
        if wip_offset == 0 {
            return false;
        }
        self.position.is_some_and(|position| {
            commit_at_position(
                position,
                viewport,
                offset_y,
                row_height,
                commit_count + wip_offset,
            ) == Some(0)
        })
    }

    fn hovered_commit(
        &self,
        commits: &git_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
    ) -> Option<HoveredCommit> {
        hovered_commit_at_position(
            commits,
            wip_offset,
            self.position?,
            viewport,
            offset_y,
            row_height,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn tooltip_target(
        &self,
        commits: &git_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> Option<CommitGraphTooltipTarget> {
        tooltip_target_at_position(
            commits,
            wip_offset,
            self.position?,
            viewport,
            offset_y,
            row_height,
            column_widths,
            rem_size,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn update_position(
        &mut self,
        position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
        commits: &git_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> bool {
        let previous = (
            self.hovered_wip(
                wip_offset,
                viewport,
                offset_y,
                row_height,
                commits.commits.len(),
            ),
            self.hovered_commit(commits, wip_offset, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                wip_offset,
                viewport,
                offset_y,
                row_height,
                column_widths,
                rem_size,
            ),
        );
        self.position = position;
        let next = (
            self.hovered_wip(
                wip_offset,
                viewport,
                offset_y,
                row_height,
                commits.commits.len(),
            ),
            self.hovered_commit(commits, wip_offset, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                wip_offset,
                viewport,
                offset_y,
                row_height,
                column_widths,
                rem_size,
            ),
        );
        previous != next
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SelectedCommits {
    selected: [[u8; 20]; 2],
    len: usize,
    active: Option<[u8; 20]>,
}

impl SelectedCommits {
    fn new(selected: &[[u8; 20]], active: Option<[u8; 20]>) -> Self {
        let mut entries = [[0; 20]; 2];
        entries[..selected.len().min(2)].copy_from_slice(&selected[..selected.len().min(2)]);
        Self {
            selected: entries,
            len: selected.len().min(2),
            active,
        }
    }

    fn contains(&self, oid: [u8; 20]) -> bool {
        self.active == Some(oid) || self.selected[..self.len].contains(&oid)
    }
}

const SCROLL_GESTURE_TIMEOUT: Duration = Duration::from_millis(120);
const SCROLL_AXIS_UNLOCK_RATIO: f32 = 1.9;
const SCROLL_AXIS_UNLOCK_MIN_DELTA: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphScrollAxis {
    Horizontal,
    Vertical,
}

#[derive(Default)]
struct GraphScrollGesture {
    last_event: Option<Instant>,
    axis: Option<GraphScrollAxis>,
}

impl GraphScrollGesture {
    fn resolve(
        &mut self,
        delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
    ) -> Point<Pixels> {
        self.resolve_at(
            delta,
            precise,
            touch_phase,
            shift,
            can_scroll_x,
            Instant::now(),
        )
    }

    fn resolve_at(
        &mut self,
        mut delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
        now: Instant,
    ) -> Point<Pixels> {
        if shift && delta.x == px(0.0) && delta.y != px(0.0) {
            delta = if can_scroll_x {
                point(delta.y, px(0.0))
            } else {
                point(px(0.0), px(0.0))
            };
        } else if !can_scroll_x {
            delta.x = px(0.0);
        }

        let abs_x = f32::from(delta.x).abs();
        let abs_y = f32::from(delta.y).abs();
        let lock = |axis: GraphScrollAxis| match axis {
            GraphScrollAxis::Horizontal => point(delta.x, px(0.0)),
            GraphScrollAxis::Vertical => point(px(0.0), delta.y),
        };
        let dominant = || {
            if abs_x > abs_y {
                GraphScrollAxis::Horizontal
            } else {
                GraphScrollAxis::Vertical
            }
        };

        if matches!(touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            let axis = self.axis.unwrap_or_else(dominant);
            self.last_event = None;
            self.axis = None;
            return if abs_x == 0.0 && abs_y == 0.0 {
                point(px(0.0), px(0.0))
            } else {
                lock(axis)
            };
        }

        if abs_x == 0.0 && abs_y == 0.0 {
            if touch_phase == TouchPhase::Started {
                self.last_event = None;
                self.axis = None;
            }
            return point(px(0.0), px(0.0));
        }

        if !precise {
            self.last_event = None;
            self.axis = None;
            return lock(dominant());
        }

        let starts_new_gesture = touch_phase == TouchPhase::Started
            || self
                .last_event
                .is_none_or(|last| now.duration_since(last) >= SCROLL_GESTURE_TIMEOUT);
        let mut axis = if starts_new_gesture {
            dominant()
        } else {
            self.axis.unwrap_or_else(dominant)
        };
        if !starts_new_gesture && abs_x.max(abs_y) >= SCROLL_AXIS_UNLOCK_MIN_DELTA {
            match axis {
                GraphScrollAxis::Vertical
                    if abs_x > abs_y && abs_x >= abs_y * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Horizontal;
                }
                GraphScrollAxis::Horizontal
                    if abs_y > abs_x && abs_y >= abs_x * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Vertical;
                }
                _ => {}
            }
        }

        self.last_event = Some(now);
        self.axis = Some(axis);
        lock(axis)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CommitGraphThemeKey {
    mode: ThemeMode,
    radius_bits: u32,
    colors_hash: u64,
}

impl CommitGraphThemeKey {
    fn from_app(cx: &gpui_kit::App) -> Self {
        let theme = cx.theme();
        let colors = theme.colors;
        let mut hasher = DefaultHasher::new();
        for color in [
            colors.background,
            colors.foreground,
            colors.accent,
            colors.accent_foreground,
            colors.muted_foreground,
            colors.list_hover,
            colors.list_even,
            colors.list_active,
            colors.info,
            colors.success,
            colors.primary,
            colors.border,
        ] {
            hsla_bits(color).hash(&mut hasher);
        }
        lane_palette_hash(colors).hash(&mut hasher);
        Self {
            mode: theme.mode,
            radius_bits: f32::from(theme.radius).to_bits(),
            colors_hash: hasher.finish(),
        }
    }
}

#[derive(Clone)]
struct CommitGraphBodyState {
    tab_id: u64,
    worktree: PathBuf,
    commits: Arc<git_core::CommitHistory>,
    layout: Arc<GraphLayout>,
    selected_commits: SelectedCommits,
    comparison_pair: Option<git_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: SharedString,
    author_filter_active: bool,
    author_filter_matches: Arc<HashSet<[u8; 20]>>,
    ref_metadata: Arc<RefSlotMetadata>,
    working_tree_change_count: usize,
    working_tree_selected: bool,
    column_widths: [f32; 6],
}

impl CommitGraphBodyState {
    fn matches(&self, other: &Self) -> bool {
        self.tab_id == other.tab_id
            && self.worktree == other.worktree
            && Arc::ptr_eq(&self.commits, &other.commits)
            && Arc::ptr_eq(&self.layout, &other.layout)
            && self.selected_commits == other.selected_commits
            && self.comparison_pair == other.comparison_pair
            && self.search_match == other.search_match
            && self.search_query == other.search_query
            && self.author_filter_active == other.author_filter_active
            && Arc::ptr_eq(&self.author_filter_matches, &other.author_filter_matches)
            && self.ref_metadata.fingerprint == other.ref_metadata.fingerprint
            && self.working_tree_change_count == other.working_tree_change_count
            && self.working_tree_selected == other.working_tree_selected
            && self.column_widths.map(f32::to_bits) == other.column_widths.map(f32::to_bits)
    }
}

pub(crate) struct CommitGraphBodyView {
    app: Option<WeakEntity<GitHunk>>,
    tab: Option<Entity<RepoTab>>,
    state: Option<CommitGraphBodyState>,
    scroll_handle: ScrollHandle,
    horizontal_scroll: ScrollHandle,
    hover: CommitGraphHover,
    text_cache: CommitTextCacheHandle,
    scroll_gesture: GraphScrollGesture,
    last_scroll_offset: Point<Pixels>,
    last_horizontal_offset: Pixels,
    last_rem_size: Pixels,
    last_scale_factor: f32,
    last_theme_key: Option<CommitGraphThemeKey>,
    last_locale: String,
    #[cfg(test)]
    render_count: usize,
}

impl CommitGraphBodyView {
    pub(crate) fn new(scroll_handle: ScrollHandle, horizontal_scroll: ScrollHandle) -> Self {
        Self {
            app: None,
            tab: None,
            state: None,
            scroll_handle,
            horizontal_scroll,
            hover: CommitGraphHover::default(),
            text_cache: CommitTextCacheHandle::default(),
            scroll_gesture: GraphScrollGesture::default(),
            last_scroll_offset: point(px(0.0), px(0.0)),
            last_horizontal_offset: px(0.0),
            last_rem_size: px(0.0),
            last_scale_factor: 0.0,
            last_theme_key: None,
            last_locale: String::new(),
            #[cfg(test)]
            render_count: 0,
        }
    }
}

fn snapped_row_height(window: &gpui_kit::Window) -> Pixels {
    px(snap_physical_pixels(
        f32::from(gpui_kit::rems(BASE_ROW_HEIGHT_REMS).to_pixels(window.rem_size())),
        window.scale_factor(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn sync_body(
    view: &Entity<CommitGraphBodyView>,
    app: &mut GitHunk,
    tab: &Entity<RepoTab>,
    next_state: CommitGraphBodyState,
    window: &mut gpui_kit::Window,
    cx: &mut Context<GitHunk>,
) -> bool {
    let rem_size = window.rem_size();
    let scale_factor = window.scale_factor();
    let theme_key = CommitGraphThemeKey::from_app(cx);
    let scroll_offset = app.commit_graph_scroll.offset();
    let horizontal_offset = app.commit_graph_horizontal_scroll.offset().x;
    let locale = crate::i18n::current();

    let unchanged = {
        let current = view.read(cx);
        let state_matches = current
            .state
            .as_ref()
            .is_some_and(|state| state.matches(&next_state));
        state_matches
            && current.tab.as_ref().is_some_and(|t| t == tab)
            && current.last_scroll_offset == scroll_offset
            && current.last_horizontal_offset == horizontal_offset
            && current.last_rem_size == rem_size
            && current.last_scale_factor.to_bits() == scale_factor.to_bits()
            && current.last_theme_key == Some(theme_key)
            && current.last_locale == locale
    };

    app.commit_graph_row_height = f32::from(snapped_row_height(window));
    app.commit_graph_lane_step = f32::from(px(snap_physical_pixels(BASE_LANE_STEP, scale_factor)));
    app.commit_graph_offset_y = f32::from((-scroll_offset.y).max(px(0.0)));

    if unchanged {
        return false;
    }

    let app_weak = cx.weak_entity();
    let tab_entity = tab.clone();
    view.update(cx, |view, _| {
        let context_changed = view.state.as_ref().is_none_or(|prev| {
            prev.tab_id != next_state.tab_id || prev.worktree != next_state.worktree
        });
        if context_changed {
            view.hover = CommitGraphHover::default();
            view.scroll_gesture = GraphScrollGesture::default();
        }
        view.app = Some(app_weak);
        view.tab = Some(tab_entity);
        view.state = Some(next_state);
        view.last_scroll_offset = scroll_offset;
        view.last_horizontal_offset = horizontal_offset;
        view.last_rem_size = rem_size;
        view.last_scale_factor = scale_factor;
        view.last_theme_key = Some(theme_key);
        view.last_locale = locale;
    });
    true
}

/// Width of the graph column's scrollable content: every lane plus the insets
/// the paint pass puts around the nodes.
///
/// The scrollbar range and a horizontal reveal both read it, so they cannot
/// disagree about where the content ends.
fn graph_content_width(
    lane_count: usize,
    lane_step: gpui_kit::Pixels,
    viewport_width: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let lanes = lane_count.max(1) as f32 * f32::from(lane_step);
    // Three extra pixels past the trailing inset keep the last node's stroke
    // from sitting exactly on the content edge.
    let content = lanes + LANE_INSET_LEFT + LANE_INSET_RIGHT + 3.0;
    px(content.max(f32::from(viewport_width)))
}

/// Scrolls the graph horizontally so `lane`'s node is inside the column.
///
/// Revealing a commit used to stop at its row. A commit can be on screen
/// vertically and still be off to the side: the graph column only shows as
/// many lanes as fit, and the rest need the horizontal scrollbar. The node is
/// centered when it is outside and left alone when it is already visible,
/// mirroring what the vertical reveal does.
pub(crate) fn reveal_commit_lane(app: &mut GitHunk, lane: LaneIndex, lane_count: usize) -> bool {
    let graph_col_width = app.commit_graph_column_widths[CommitGraphColumn::Graph.index()];
    let ref_width = app.commit_graph_column_widths[CommitGraphColumn::Ref.index()];
    let scroll_width = f32::from(app.commit_graph_scroll.bounds().size.width);
    let visible_graph_width = if scroll_width > 0.0 {
        graph_col_width.min((scroll_width - ref_width - COLUMN_GAP).max(0.0))
    } else {
        graph_col_width
    };
    let lane_step = if app.commit_graph_lane_step > 0.0 {
        app.commit_graph_lane_step
    } else {
        BASE_LANE_STEP
    };
    if graph_col_width <= 0.0 || visible_graph_width <= 0.0 || lane_step <= 0.0 {
        return false;
    }
    let content_width = f32::from(graph_content_width(
        lane_count,
        px(lane_step),
        px(graph_col_width),
    ));
    let max_horizontal = (content_width - graph_col_width).max(0.0);
    if max_horizontal <= 0.0 {
        return false;
    }
    // `paint_history` draws lanes at `graph_column_left + COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + offset_x`.
    let graph_column_width = visible_graph_width + COLUMN_GAP;
    let lane_x_unscrolled =
        COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + lane_step * f32::from(lane);
    let offset = f32::from(app.commit_graph_horizontal_scroll.offset().x);
    let safe_margin = f32::from(commit_node_radius(px(lane_step))) + GRAPH_NODE_EDGE_GAP + 4.0;
    let on_screen = lane_x_unscrolled + offset;
    if on_screen >= safe_margin && on_screen <= graph_column_width - safe_margin {
        return false;
    }
    let target = (graph_column_width * 0.5 - lane_x_unscrolled).clamp(-max_horizontal, 0.0);
    if (target - offset).abs() < 0.5 {
        return false;
    }
    app.commit_graph_horizontal_scroll.set_offset(point(
        px(target),
        app.commit_graph_horizontal_scroll.offset().y,
    ));
    true
}

impl gpui_kit::Render for CommitGraphBodyView {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let Some(state) = self.state.clone() else {
            return div().size_full().into_any_element();
        };
        if state.commits.commits.is_empty() {
            return div().size_full().into_any_element();
        }
        let Some(app_weak) = self.app.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = self.tab.clone() else {
            return div().size_full().into_any_element();
        };

        let commits = state.commits;
        let layout = state.layout;
        let selected_commits = state.selected_commits;
        let comparison_pair = state.comparison_pair;
        let search_match = state.search_match;
        let search_query = state.search_query;
        let author_filter_active = state.author_filter_active;
        let author_filter_matches = state.author_filter_matches;
        let column_widths = state.column_widths;
        let colors = cx.theme().colors;

        let row_height = snapped_row_height(window);
        let lane_step = px(snap_physical_pixels(BASE_LANE_STEP, window.scale_factor()));
        let graph_viewport_width = px(column_widths[CommitGraphColumn::Graph.index()]);
        let graph_width = graph_content_width(layout.lane_count, lane_step, graph_viewport_width);
        let max_horizontal = (graph_width - graph_viewport_width).max(px(0.0));
        let clamped_x = self
            .horizontal_scroll
            .offset()
            .x
            .clamp(-max_horizontal, px(0.0));
        if clamped_x != self.horizontal_scroll.offset().x {
            self.horizontal_scroll.set_offset(point(clamped_x, px(0.0)));
        }
        self.last_scroll_offset = self.scroll_handle.offset();
        self.last_horizontal_offset = clamped_x;

        let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
        let viewport = self.scroll_handle.bounds();
        let paint_offset_y = f32::from((-self.scroll_handle.offset().y).max(px(0.0)));
        let wip_row = wip_row_for(&commits, &layout, state.working_tree_change_count);
        let wip_offset = usize::from(wip_row.is_some());
        let working_tree_selected = state.working_tree_selected;
        let paint_hovered_wip = self.hover.hovered_wip(
            wip_offset,
            viewport,
            paint_offset_y,
            row_height,
            commits.commits.len(),
        );
        let paint_hovered =
            self.hover
                .hovered_commit(&commits, wip_offset, viewport, paint_offset_y, row_height);
        let tooltip_target = self.hover.tooltip_target(
            &commits,
            wip_offset,
            viewport,
            paint_offset_y,
            row_height,
            column_widths,
            window.rem_size(),
        );
        let tooltip_gutter = rems(1.0).to_pixels(window.rem_size());
        let tooltip_viewport_size = size(
            f32::from(viewport.size.width).min(f32::from(window.viewport_size().width)),
            f32::from(viewport.size.height).min(f32::from(window.viewport_size().height)),
        );
        let tooltip_max_width =
            px((tooltip_viewport_size.width - f32::from(tooltip_gutter) * 2.0).max(0.0));
        let tooltip_max_height =
            px((tooltip_viewport_size.height - f32::from(tooltip_gutter) * 2.0).max(0.0));
        let text_tooltip = tooltip_target.and_then(|target| {
            let commit = commits.commits.get(target.commit.index)?;
            let is_selected = selected_commits.contains(commit.oid);
            let is_search_match = search_match == Some(commit.oid);
            let is_dimmed = author_filter_active
                && !author_filter_matches.contains(&commit.oid)
                && !is_selected
                && !is_search_match;
            let content_opacity = if is_dimmed { 0.28 } else { 1.0 };
            let lane_palette = lane_palette(colors);
            let fitted = self.text_cache.0.borrow_mut().get_or_fit(
                &commits,
                &layout,
                &state.ref_metadata,
                target.commit.index,
                column_widths,
                window.rem_size(),
                lane_color(
                    usize::from(layout.rows[target.commit.index].color),
                    &lane_palette,
                )
                .opacity(content_opacity),
                colors,
                is_selected,
                is_search_match,
                content_opacity,
                author_filter_active,
                is_dimmed,
                &search_query,
                window,
            );
            let text = fitted.tooltip_text(target.column)?.to_owned();
            Some(CommitGraphTooltip {
                target,
                text,
                bounds: tooltip_target_bounds(
                    viewport,
                    target.visual_index,
                    row_height,
                    column_widths,
                    target.column,
                    px(paint_offset_y),
                    window.rem_size(),
                ),
            })
        });
        let text_tooltip =
            text_tooltip.filter(|_| tooltip_max_width > px(0.0) && tooltip_max_height > px(0.0));

        let total_rows = commits.commits.len() + wip_offset;
        let content_height = row_height * total_rows as f32;
        let paint_commits = commits.clone();
        let paint_layout = layout.clone();
        let paint_search_query = search_query.clone();
        let paint_author_filter_matches = author_filter_matches.clone();
        let paint_ref_metadata = state.ref_metadata.clone();
        let paint_horizontal_scroll = self.horizontal_scroll.clone();
        let paint_text_cache = self.text_cache.clone();
        let history_canvas = div()
            .absolute()
            .inset_0()
            .id("commit-history-canvas")
            .debug_selector(|| "commit-history-canvas".into())
            .test_support()
            .child(
                canvas(
                    move |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.with_content_mask(
                            Some(gpui_kit::ContentMask { bounds }),
                            |window| {
                                paint_history(
                                    bounds,
                                    &paint_commits,
                                    &paint_layout,
                                    wip_row,
                                    working_tree_selected,
                                    &selected_commits,
                                    paint_hovered_wip,
                                    paint_hovered,
                                    comparison_pair,
                                    search_match,
                                    &paint_search_query,
                                    author_filter_active,
                                    &paint_author_filter_matches,
                                    &paint_ref_metadata,
                                    colors,
                                    paint_offset_y,
                                    paint_horizontal_scroll.clone(),
                                    row_height,
                                    column_widths,
                                    graph_viewport_width,
                                    lane_step,
                                    &paint_text_cache,
                                    window,
                                    cx,
                                );
                            },
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element();

        let tooltip_trigger = text_tooltip
            .as_ref()
            .map(|tooltip| commit_graph_tooltip_trigger(tooltip, state.tab_id, viewport));
        let tooltip_overlay = text_tooltip.as_ref().map(|tooltip| {
            commit_graph_tooltip_overlay(
                tooltip,
                state.tab_id,
                tooltip_max_width,
                tooltip_max_height,
                window,
                cx,
            )
        });

        let click_commits = commits.clone();
        let click_ref_metadata = state.ref_metadata.clone();
        let click_column_widths = column_widths;
        let click_app = app_weak.clone();
        let hover_commits = commits.clone();
        let hover_rem_size = window.rem_size();
        let move_commits = commits.clone();
        let context_commits = commits.clone();
        let context_app = app_weak.clone();
        let context_tab = tab.clone();
        let context_scope = crate::ui::commit_menu::CommitMenuScope::new(tab.read(cx));
        let context_text_cache = self.text_cache.clone();
        let context_view = cx.entity();
        let scroll_app = app_weak;

        let history_scroll = div()
            .relative()
            .size_full()
            .min_h_0()
            .id("commit-history-scroll")
            .debug_selector(|| "commit-history-scroll".into())
            .test_support()
            .track_scroll(&self.scroll_handle)
            .overflow_hidden()
            .cursor_pointer()
            .on_click(move |event, _, cx| {
                let Some(app_entity) = click_app.upgrade() else {
                    return;
                };
                app_entity.update(cx, |app, cx| {
                    if app.commit_graph_resize_origin.is_some() {
                        return;
                    }
                    let viewport = app.commit_graph_scroll.bounds();
                    let offset_y = f32::from((-app.commit_graph_scroll.offset().y).max(px(0.0)));
                    let Some(visual_index) = commit_at_position(
                        event.position(),
                        viewport,
                        offset_y,
                        row_height,
                        click_commits.commits.len() + wip_offset,
                    ) else {
                        return;
                    };
                    if wip_offset > 0 && visual_index == 0 {
                        app.select_working_tree(cx);
                        return;
                    }
                    let commit = &click_commits.commits[visual_index - wip_offset];
                    let oid = commit.oid;
                    let modifiers = event.modifiers();
                    let in_ref_column = event.position().x >= viewport.left()
                        && event.position().x
                            < viewport.left()
                                + px(click_column_widths[CommitGraphColumn::Ref.index()])
                                + px(COLUMN_GAP);
                    if event.click_count() == 2
                        && in_ref_column
                        && !modifiers.secondary(cx)
                        && !modifiers.control
                        && !modifiers.shift
                        && let Some(target) =
                            build_ref_slot_badges(&commit.refs, &click_ref_metadata)
                                .into_iter()
                                .next()
                                .and_then(|badge| badge.checkout_target)
                    {
                        match target {
                            GraphBranchCheckout::Local(branch) => {
                                app.checkout_local_branch_ref(branch, cx);
                            }
                            GraphBranchCheckout::Remote(remote_branch) => {
                                app.checkout_remote_branch_ref(remote_branch, cx);
                            }
                        }
                        return;
                    }
                    // On macOS `secondary` is Command; also accept the
                    // physical Control key for additive selection.
                    if modifiers.secondary(cx) || modifiers.control {
                        app.toggle_commit_selection(oid, cx);
                    } else {
                        app.select_commit(oid, cx);
                    }
                });
            })
            .on_mouse_move(
                cx.listener(move |view, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    let viewport = view.scroll_handle.bounds();
                    let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                    if view.hover.update_position(
                        Some(event.position),
                        &move_commits,
                        wip_offset,
                        viewport,
                        offset_y,
                        row_height,
                        column_widths,
                        hover_rem_size,
                    ) {
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(move |view, hovered: &bool, window, cx| {
                let viewport = view.scroll_handle.bounds();
                let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                if view.hover.update_position(
                    (*hovered).then_some(window.mouse_position()),
                    &hover_commits,
                    wip_offset,
                    viewport,
                    offset_y,
                    row_height,
                    column_widths,
                    hover_rem_size,
                ) {
                    cx.notify();
                }
            }))
            .on_scroll(
                cx.listener(move |view, event: &gpui_kit::ScrollEvent, window, cx| {
                    if event.modifiers.control || event.modifiers.platform {
                        return;
                    }
                    let viewport = view.scroll_handle.bounds();
                    let delta = event.delta.pixel_delta(window.line_height());
                    let can_scroll_x = graph_width > graph_viewport_width;
                    let resolved = view.scroll_gesture.resolve(
                        delta,
                        event.delta.precise(),
                        event.touch_phase,
                        event.modifiers.shift,
                        can_scroll_x,
                    );
                    if resolved.x != px(0.0) {
                        let max_offset = (graph_width - graph_viewport_width).max(px(0.0));
                        let current_x = view.horizontal_scroll.offset().x;
                        let next_x = scrolled_graph_offset(current_x, resolved.x, max_offset);
                        if next_x != current_x {
                            view.horizontal_scroll.set_offset(point(next_x, px(0.0)));
                            view.last_horizontal_offset = next_x;
                            cx.notify();
                        }
                    } else if resolved.y != px(0.0) {
                        let max_offset = (content_height - viewport.size.height).max(px(0.0));
                        let current = view.scroll_handle.offset();
                        let next_y = scrolled_graph_offset(current.y, resolved.y, max_offset);
                        if next_y != current.y {
                            view.scroll_handle.set_offset(point(current.x, next_y));
                            view.last_scroll_offset = view.scroll_handle.offset();
                            let offset_y = f32::from((-next_y).max(px(0.0)));
                            scroll_app
                                .update(cx, |app, _| {
                                    app.commit_graph_offset_y = offset_y;
                                })
                                .ok();
                            cx.notify();
                        }
                    } else {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .context_menu(move |menu, window, cx| {
                let (viewport, offset_y) = context_view.update(cx, |view, cx| {
                    if view.hover.position.is_some() {
                        view.hover.position = None;
                        cx.notify();
                    }
                    (
                        view.scroll_handle.bounds(),
                        f32::from((-view.scroll_handle.offset().y).max(px(0.0))),
                    )
                });
                let visual_index = commit_at_position(
                    window.mouse_position(),
                    viewport,
                    offset_y,
                    row_height,
                    context_commits.commits.len() + wip_offset,
                );
                let Some(context_app) = context_app.upgrade() else {
                    return menu;
                };
                if wip_offset > 0 && visual_index == Some(0) {
                    return working_tree_context_menu(menu, context_app, context_tab.clone(), cx);
                }
                let commit = visual_index.and_then(|index| {
                    context_commits
                        .commits
                        .get(index.saturating_sub(wip_offset))
                });
                if let Some(commit) = commit
                    && let Some(stash_reference) =
                        stash_reference_for_commit(commit, context_tab.read(cx))
                {
                    let worktree = context_tab.read(cx).active_worktree.clone();
                    return crate::ui::sidebar::build_stash_context_menu(
                        menu,
                        context_app.downgrade(),
                        context_tab.clone(),
                        worktree,
                        stash_reference,
                        window,
                        cx,
                    );
                }
                let commit_index = visual_index.and_then(|index| index.checked_sub(wip_offset));
                let oid = commit.map(|commit| commit.oid);
                let fallback_owner_oid = commit_index.and_then(|index| {
                    context_text_cache.owner_oid_for_commit(index, &context_commits)
                });
                crate::ui::commit_menu::build(
                    menu,
                    context_app,
                    context_tab.clone(),
                    context_scope.clone(),
                    oid,
                    None,
                    fallback_owner_oid,
                    window,
                    cx,
                )
            })
            .child(
                div()
                    .id("commit-history-content")
                    .debug_selector(|| "commit-history-content".into())
                    .test_support()
                    .w_full()
                    .h(content_height)
                    .when(wip_offset > 0, |content| {
                        content.child(
                            div()
                                .id("commit-history-wip-row")
                                .debug_selector(|| "commit-history-wip-row".into())
                                .test_support()
                                .w_full()
                                .h(row_height),
                        )
                    }),
            );

        let (track_left, track_width) = horizontal_scrollbar_track(ref_width, graph_viewport_width);
        let scrollbar_content_width = track_width + max_horizontal;
        let horizontal_scrollbar = div()
            .absolute()
            .left(track_left)
            .bottom_0()
            .w(track_width)
            .h(Scrollbar::width())
            .id("commit-graph-horizontal-scroll")
            .debug_selector(|| "commit-graph-horizontal-scroll".into())
            .test_support()
            .child(
                Scrollbar::horizontal(&self.horizontal_scroll)
                    .id("commit-graph-horizontal-scrollbar")
                    .mode(ScrollbarMode::Always)
                    .scroll_size(size(scrollbar_content_width, px(0.0)))
                    .viewport_from_layout(),
            );

        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(history_scroll)
            .child(history_canvas)
            .when_some(tooltip_trigger, |this, tooltip| this.child(tooltip))
            .when_some(tooltip_overlay, |this, tooltip| this.child(tooltip))
            .child(horizontal_scrollbar)
            .vertical_scrollbar(&self.scroll_handle)
            .into_any_element()
    }
}

fn horizontal_scrollbar_track(
    ref_width: gpui_kit::Pixels,
    graph_viewport_width: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    (ref_width, graph_viewport_width + px(COLUMN_GAP))
}

pub fn render(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let history = tab.read(cx).history().cloned();
    let layout = tab.read(cx).graph_layout().cloned();
    let selected_commits = SelectedCommits::new(
        tab.read(cx).selected_commits(),
        tab.read(cx).selected_commit(),
    );
    let comparison_pair = tab.read(cx).comparison_pair();
    let search_match = tab.read(cx).commit_search_match_oid();
    let search_query = SharedString::from(tab.read(cx).commit_search_query().trim().to_owned());
    let search_query_active = !search_query.is_empty();
    let search_count = tab.read(cx).commit_search_match_count();
    let search_position = tab.read(cx).commit_search_match_position();
    let author_filter_active = tab.read(cx).commit_author_filter_active();
    let author_filter_matches = tab.read(cx).commit_author_match_oids();
    let loading = tab.read(cx).history_loading();
    let tab_loading = tab.read(cx).loading && tab.read(cx).snapshot.is_none() && history.is_none();
    let colors = cx.theme().colors;
    let author_filter = author_filter_control(app, cx, window, tab.clone());

    let content: AnyElement = if tab_loading {
        loading_skeleton()
    } else if let (Some(history), Some(layout)) = (history, layout) {
        if history.commits.is_empty() {
            empty_state(&crate::t!("graph.no_commits"), colors)
        } else {
            let commits = history;
            let mut column_widths = app.commit_graph_column_widths;
            let viewport_width = f32::from(app.commit_graph_scroll.bounds().size.width);
            let available_width = if viewport_width > 0.0 {
                available_table_width(viewport_width)
            } else {
                available_table_width(f32::from(window.bounds().size.width))
            };
            column_widths = resolved_column_widths(column_widths, available_width);
            let graph_viewport_width = px(column_widths[CommitGraphColumn::Graph.index()]);
            let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
            let subject_width = px(column_widths[CommitGraphColumn::Description.index()]);
            let date_width = px(column_widths[CommitGraphColumn::Date.index()]);
            let author_width = px(column_widths[CommitGraphColumn::Author.index()]);
            let graph_left = ref_width + px(COLUMN_GAP);
            let description_left = graph_left + graph_viewport_width + px(COLUMN_GAP);
            let date_left = description_left + subject_width + px(COLUMN_GAP);
            let author_left = date_left + date_width + px(COLUMN_GAP);
            let commit_left = author_left + author_width + px(COLUMN_GAP);
            let table_right = table_right_from_widths(column_widths);
            let resize_positions = [
                ref_width,
                description_left - px(COLUMN_GAP),
                date_left - px(COLUMN_GAP),
                author_left - px(COLUMN_GAP),
                commit_left - px(COLUMN_GAP),
                table_right,
            ];

            let (tab_id, worktree, ref_metadata, working_tree_change_count, working_tree_selected) = {
                let tab = tab.read(cx);
                (
                    tab.id,
                    tab.active_worktree.clone(),
                    Arc::new(RefSlotMetadata::from_snapshot(tab.snapshot.as_ref())),
                    tab.changes().len(),
                    tab.selected_commit().is_none() && tab.comparison_target().is_none(),
                )
            };
            let body_view = app.commit_graph_view.clone();
            let body_updated = sync_body(
                &body_view,
                app,
                &tab,
                CommitGraphBodyState {
                    tab_id,
                    worktree,
                    commits,
                    layout,
                    selected_commits,
                    comparison_pair,
                    search_match,
                    search_query,
                    author_filter_active,
                    author_filter_matches,
                    ref_metadata,
                    working_tree_change_count,
                    working_tree_selected,
                    column_widths,
                },
                window,
                cx,
            );
            let body_element = if body_updated {
                body_view.into_any_element()
            } else {
                body_view
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            };

            let columns = [
                CommitGraphColumn::Ref,
                CommitGraphColumn::Graph,
                CommitGraphColumn::Description,
                CommitGraphColumn::Date,
                CommitGraphColumn::Author,
                CommitGraphColumn::Commit,
            ];
            let header_ids = [
                "commit-ref-resize-header",
                "commit-graph-resize-header",
                "commit-description-resize-header",
                "commit-date-resize-header",
                "commit-author-resize-header",
                "commit-commit-resize-header",
            ];
            let body_ids = [
                "commit-ref-resize-body",
                "commit-graph-resize-body",
                "commit-description-resize-body",
                "commit-date-resize-body",
                "commit-author-resize-body",
                "commit-commit-resize-body",
            ];
            let mut header_resize_handles = Vec::new();
            let mut body_resize_handles = Vec::new();
            for index in 0..columns.len() {
                header_resize_handles.push(column_resize_handle(
                    cx,
                    resize_positions[index],
                    header_ids[index],
                    columns[index],
                ));
                body_resize_handles.push(column_resize_handle(
                    cx,
                    resize_positions[index],
                    body_ids[index],
                    columns[index],
                ));
            }

            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .relative()
                .child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .id("commit-graph-column-header")
                        .debug_selector(|| "commit-graph-column-header".into())
                        .test_support()
                        .child(column_header(
                            column_widths,
                            colors,
                            author_filter,
                            window.rem_size(),
                        ))
                        .children(header_resize_handles),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .id("commit-graph-body")
                        .debug_selector(|| "commit-graph-body".into())
                        .test_support()
                        .child(body_element)
                        .children(body_resize_handles),
                )
                .on_drag_move::<DraggedColumn>(cx.listener(
                    |app, event: &DragMoveEvent<DraggedColumn>, _, cx| {
                        if app.commit_graph_resize_origin.is_some() {
                            resize_commit_graph_columns(app, event.event.position.x, cx);
                        }
                    },
                ))
                .on_drop::<DraggedColumn>(cx.listener(|app, _, _, cx| {
                    if app.commit_graph_resize_origin.take().is_some() {
                        cx.notify();
                    }
                }))
                .when(app.commit_graph_resize_origin.is_some(), |this| {
                    this.cursor_col_resize()
                })
                .into_any_element()
        }
    } else if loading {
        loading_skeleton()
    } else {
        empty_state(&crate::t!("graph.history_not_loaded"), colors)
    };

    let search_focus_handle = app.commit_search_input.read(cx).focus_handle(cx);
    let search_overlay = div()
        .absolute()
        .top_2()
        .right_3()
        .debug_selector(|| "commit-search-overlay".into())
        .occlude()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .bg(colors.popover)
        .text_color(colors.popover_foreground)
        .border_1()
        .border_color(colors.border)
        .rounded_md()
        .shadow_lg()
        .track_focus(&search_focus_handle)
        .key_context("CommitSearch")
        .on_action(cx.listener(|app, _: &crate::NextCommitSearchMatch, _, cx| {
            app.step_commit_search(true, cx);
        }))
        .on_action(
            cx.listener(|app, _: &crate::PreviousCommitSearchMatch, _, cx| {
                app.step_commit_search(false, cx);
            }),
        )
        .on_action(
            cx.listener(|app, _: &crate::ClearCommitSearch, window, cx| {
                app.clear_commit_search(window, cx);
            }),
        )
        .child(
            div()
                .debug_selector(|| "commit-search-control".into())
                .child(
                    Input::new(&app.commit_search_input)
                        .id("commit-search-input")
                        .aria_label(crate::t!("graph.search_commits").to_string())
                        .prefix(Icon::new(AssetIconName::Search))
                        .cleanable(true)
                        .small()
                        .w(rems(12.).to_pixels(window.rem_size())),
                ),
        )
        .when(search_query_active, |controls| {
            controls.child(
                div()
                    .w_10()
                    .text_right()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(search_position.map_or_else(
                        || crate::t!("graph.search_empty", count = 0).to_string(),
                        |position| {
                            crate::t!(
                                "graph.search_position",
                                position = position,
                                count = search_count
                            )
                            .to_string()
                        },
                    )),
            )
        })
        .child(
            div()
                .debug_selector(|| "commit-search-previous".into())
                .child(
                    Button::new("commit-search-previous")
                        .icon(Icon::new(AssetIconName::ChevronUp))
                        .small()
                        .ghost()
                        .w_6()
                        .h_6()
                        .p_0()
                        .disabled(search_count == 0)
                        .accessibility_label(crate::t!("graph.previous_match").to_string())
                        .tooltip(crate::t!("graph.previous_match_tooltip").to_string())
                        .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                            app.step_commit_search(false, cx);
                        })),
                ),
        )
        .child(
            div().debug_selector(|| "commit-search-next".into()).child(
                Button::new("commit-search-next")
                    .icon(Icon::new(AssetIconName::ChevronDown))
                    .small()
                    .ghost()
                    .w_6()
                    .h_6()
                    .p_0()
                    .disabled(search_count == 0)
                    .accessibility_label(crate::t!("graph.next_match").to_string())
                    .tooltip(crate::t!("graph.next_match_tooltip").to_string())
                    .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                        app.step_commit_search(true, cx);
                    })),
            ),
        );

    let visibility = tab.read(cx).history_visibility().clone();
    let solo_banner = visibility_banner_content(&visibility).map(|(icon, text)| {
        let exit = Button::new("graph-solo-exit")
            .icon(Icon::new(AssetIconName::Close))
            .ghost()
            .small()
            .w_6()
            .h_6()
            .p_0()
            .accessibility_label(crate::t!("commit_menu.solo_exit").to_string())
            .tooltip(crate::t!("commit_menu.solo_exit").to_string())
            .on_click(cx.listener(|app, _: &gpui_kit::ClickEvent, _, cx| {
                if let Some(tab) = app.active_tab() {
                    app.clear_history_visibility(&tab, cx);
                }
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .h_7()
            .px_3()
            .bg(colors.accent)
            .border_b_1()
            .border_color(colors.border)
            .id("graph-solo-banner")
            .debug_selector(|| "graph-solo-banner".into())
            .test_support()
            .child(
                Icon::new(icon)
                    .xsmall()
                    .text_color(colors.accent_foreground),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(colors.accent_foreground)
                    .child(text),
            )
            .child(div().flex_1())
            .child(exit)
            .into_any_element()
    });

    div()
        .size_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .relative()
        .debug_selector(|| "commit-history-view".into())
        .children(solo_banner)
        .child(content)
        .when(app.commit_search_open, |this| this.child(search_overlay))
}

fn format_visibility_names(targets: &[git_core::VisibilityTarget]) -> String {
    let names = targets.iter().take(2).map(|target| target.label());
    let head = names.collect::<Vec<_>>().join(", ");
    let extra = targets.len().saturating_sub(2);
    if extra > 0 {
        crate::t!("graph.visibility_more", names = head, count = extra).to_string()
    } else {
        head
    }
}

fn visibility_banner_content(
    visibility: &git_core::HistoryVisibility,
) -> Option<(AssetIconName, String)> {
    if !visibility.solo.is_empty() {
        let names = format_visibility_names(&visibility.solo);
        Some((
            AssetIconName::Eye,
            crate::t!("graph.solo_banner", name = names).to_string(),
        ))
    } else if !visibility.hidden.is_empty() {
        let names = format_visibility_names(&visibility.hidden);
        Some((
            AssetIconName::EyeOff,
            crate::t!("graph.hidden_banner", name = names).to_string(),
        ))
    } else {
        None
    }
}

fn stash_reference_for_commit(commit: &git_core::CommitInfo, tab: &RepoTab) -> Option<String> {
    if let Some(snapshot) = tab.snapshot.as_ref()
        && let Some(stash) = snapshot
            .stashes
            .iter()
            .find(|stash| stash.oid == commit.oid)
    {
        return Some(stash.reference.clone());
    }
    commit.refs.iter().find_map(|reference| {
        if let Some(rest) = reference.strip_prefix("refs/stash@{") {
            Some(format!("stash@{{{rest}"))
        } else if reference.starts_with("stash@{") {
            Some(reference.clone())
        } else if reference == "refs/stash" {
            Some("stash@{0}".to_owned())
        } else {
            None
        }
    })
}

fn working_tree_context_menu(
    menu: gpui_kit::component::menu::PopupMenu,
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    cx: &gpui_kit::App,
) -> gpui_kit::component::menu::PopupMenu {
    use gpui_kit::component::menu::PopupMenuItem;

    let (busy, has_unstaged, has_staged) = {
        let tab = tab.read(cx);
        let changes = tab.changes();
        (
            tab.busy.is_some(),
            changes.iter().any(|change| change.unstaged.is_some()),
            changes.iter().any(|change| change.staged.is_some()),
        )
    };
    let stash_app = app.clone();
    let stage_app = app.clone();
    let unstage_app = app;
    menu.item(
        PopupMenuItem::new(crate::t!("toolbar.stash").to_string())
            .icon(AssetIconName::ArchiveRestore)
            .disabled(busy || (!has_unstaged && !has_staged))
            .on_click(move |_, _, cx| {
                stash_app.update(cx, |app, cx| app.stash_changes(false, cx));
            }),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.stage_all").to_string())
            .icon(AssetIconName::Plus)
            .disabled(busy || !has_unstaged)
            .on_click(move |_, _, cx| {
                stage_app.update(cx, |app, cx| app.stage_all(cx));
            }),
    )
    .item(
        PopupMenuItem::new(crate::t!("files.unstage_all").to_string())
            .icon(AssetIconName::Minus)
            .disabled(busy || !has_staged)
            .on_click(move |_, _, cx| {
                unstage_app.update(cx, |app, cx| app.unstage_all(cx));
            }),
    )
}

/// Placeholder rows shown while the repository or its history is being read.
///
/// They follow the real row rhythm — a lane dot, a ref chip, a subject and the
/// author/date columns — so the first painted frame already looks like the
/// commit list and nothing jumps when the commits replace it.
fn loading_skeleton() -> AnyElement {
    const ROWS: usize = 26;
    div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_hidden()
        .px_3()
        .py_2()
        .children((0..ROWS).map(|row| {
            let subject = 0.30 + ((row * 7) % 5) as f32 * 0.04;
            let ref_chip = 34.0 + ((row * 5) % 4) as f32 * 12.0;
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_3()
                .h(px(22.0))
                .child(
                    div().w(px(26.0)).flex().justify_center().child(
                        Skeleton::new()
                            .w(px(9.0))
                            .h(px(9.0))
                            .rounded_full()
                            .secondary(),
                    ),
                )
                .child(
                    Skeleton::new()
                        .w(px(ref_chip))
                        .h(px(11.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(relative(subject))
                        .h(px(10.0))
                        .rounded_sm(),
                )
                .child(div().flex_1())
                .child(
                    Skeleton::new()
                        .w(px(58.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(px(72.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(
                    Skeleton::new()
                        .w(px(46.0))
                        .h(px(9.0))
                        .rounded_sm()
                        .secondary(),
                )
        }))
        .into_any_element()
}

fn empty_state(message: &str, colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(message.to_owned())
        .into_any_element()
}

fn column_resize_handle(
    cx: &mut gpui_kit::Context<GitHunk>,
    left: gpui_kit::Pixels,
    id: &'static str,
    column: CommitGraphColumn,
) -> AnyElement {
    let appearance: ResizeHandleRenderer = Rc::new(|handle, _, cx| {
        let colors = cx.theme().colors;
        let color = match handle.state() {
            ResizeHandleState::Idle => colors.border,
            ResizeHandleState::Hovered => colors.ring,
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => colors.primary,
        };
        Some(
            div()
                .flex_none()
                .w_px()
                .h_full()
                .bg(color)
                .into_any_element(),
        )
    });

    div()
        .absolute()
        .left(left)
        .top_0()
        .bottom_0()
        .w_0()
        .debug_selector(|| id.to_string())
        .child(
            resize_handle::<DraggedColumn, Empty>(id, gpui_kit::Axis::Horizontal)
                .with_appearance(appearance)
                .on_mouse_down(
                    gpui_kit::MouseButton::Left,
                    cx.listener(move |app, event: &gpui_kit::MouseDownEvent, _, cx| {
                        app.commit_graph_resize_origin = Some((
                            f32::from(event.position.x),
                            column,
                            app.commit_graph_column_widths,
                        ));
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .on_drag(DraggedColumn, |_, _, _, cx| cx.new(|_| Empty))
                .on_mouse_up(
                    gpui_kit::MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        if app.commit_graph_resize_origin.take().is_some() {
                            cx.notify();
                        }
                    }),
                )
                .on_double_click(cx.listener(move |app, _, _, cx| {
                    let available_width = available_table_width(f32::from(
                        app.commit_graph_scroll.bounds().size.width,
                    ));
                    app.commit_graph_column_widths = reset_column_widths(
                        app.commit_graph_column_widths,
                        column,
                        available_width,
                    );
                    cx.notify();
                    cx.stop_propagation();
                }))
                .on_click(|_, _, cx| cx.stop_propagation()),
        )
        .into_any_element()
}

fn resize_commit_graph_columns(
    app: &mut GitHunk,
    position_x: gpui_kit::Pixels,
    cx: &mut gpui_kit::Context<GitHunk>,
) {
    let Some((start_x, column, start_widths)) = app.commit_graph_resize_origin else {
        return;
    };
    let available_width =
        available_table_width(f32::from(app.commit_graph_scroll.bounds().size.width));
    app.commit_graph_column_widths = resize_column_widths(
        start_widths,
        column,
        f32::from(position_x - px(start_x)),
        available_width,
    );
    cx.notify();
}

fn table_right_from_widths(widths: [f32; 6]) -> gpui_kit::Pixels {
    px(widths.iter().sum::<f32>() + COLUMN_GAP * COLUMN_GAP_COUNT as f32)
}

fn available_table_width(viewport_width: f32) -> f32 {
    viewport_width - COLUMN_GAP * COLUMN_GAP_COUNT as f32
}

fn resolved_column_widths(mut widths: [f32; 6], available_width: f32) -> [f32; 6] {
    let description_index = CommitGraphColumn::Description.index();
    let other_width = widths
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != description_index)
        .map(|(_, width)| *width)
        .sum::<f32>();
    let description_width = if widths[description_index] <= 0.0 {
        available_width - other_width
    } else {
        widths[description_index].min(available_width - other_width)
    }
    .max(CommitGraphColumn::Description.min_width());
    widths[description_index] = description_width;
    widths
}

fn resize_column_widths(
    mut widths: [f32; 6],
    column: CommitGraphColumn,
    delta: f32,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    widths = resolved_column_widths(widths, available_width);
    let index = column.index();
    let old_width = widths[index];
    let paired_column = match column {
        CommitGraphColumn::Ref | CommitGraphColumn::Graph => Some(CommitGraphColumn::Description),
        CommitGraphColumn::Description => Some(CommitGraphColumn::Date),
        CommitGraphColumn::Date => Some(CommitGraphColumn::Author),
        CommitGraphColumn::Author => Some(CommitGraphColumn::Commit),
        CommitGraphColumn::Commit => None,
    };
    let mut minimum_delta = column.min_width() - old_width;
    let mut maximum_delta = column.max_width() - old_width;
    if let Some(paired_column) = paired_column {
        let paired_index = paired_column.index();
        let paired_old_width = widths[paired_index];
        minimum_delta = minimum_delta.max(-(paired_column.max_width() - paired_old_width));
        maximum_delta = maximum_delta.min(-(paired_column.min_width() - paired_old_width));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = old_width + applied;
        widths[paired_index] = paired_old_width - applied;
    } else {
        let other_width = widths
            .iter()
            .enumerate()
            .filter(|(other_index, _)| *other_index != index)
            .map(|(_, width)| *width)
            .sum::<f32>();
        maximum_delta = maximum_delta.min(available_width - other_width - old_width);
        maximum_delta = maximum_delta.max(minimum_delta);
        widths[index] = old_width + delta.clamp(minimum_delta, maximum_delta);
    }
    if automatic_description && column != CommitGraphColumn::Description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

fn reset_column_widths(
    widths: [f32; 6],
    column: CommitGraphColumn,
    available_width: f32,
) -> [f32; 6] {
    let automatic_description = widths[CommitGraphColumn::Description.index()] <= 0.0;
    let mut widths = resolved_column_widths(widths, available_width);
    widths = resize_column_widths(widths, column, 0.0, available_width);
    if column == CommitGraphColumn::Description {
        widths[column.index()] = 0.0;
        return widths;
    }

    let index = column.index();
    let target = DEFAULT_COLUMN_WIDTHS[index];
    let current = widths[index];
    if column == CommitGraphColumn::Commit {
        widths = resize_column_widths(widths, column, target - current, available_width);
    } else {
        let paired_column = match column {
            CommitGraphColumn::Ref | CommitGraphColumn::Graph => CommitGraphColumn::Description,
            CommitGraphColumn::Date => CommitGraphColumn::Author,
            CommitGraphColumn::Author => CommitGraphColumn::Commit,
            CommitGraphColumn::Description | CommitGraphColumn::Commit => unreachable!(),
        };
        let paired_index = paired_column.index();
        let paired_current = widths[paired_index];
        let delta = target - current;
        let minimum_delta =
            (column.min_width() - current).max(-(paired_column.max_width() - paired_current));
        let maximum_delta =
            (column.max_width() - current).min(-(paired_column.min_width() - paired_current));
        let applied = delta.clamp(minimum_delta, maximum_delta);
        widths[index] = current + applied;
        widths[paired_index] = paired_current - applied;
    }
    if automatic_description {
        widths[CommitGraphColumn::Description.index()] = 0.0;
    }
    widths
}

#[derive(Clone)]
pub(crate) struct AuthorFilterItem {
    author: CommitAuthor,
}

impl SearchableListItem for AuthorFilterItem {
    type Value = String;

    fn title(&self) -> gpui_kit::SharedString {
        author_filter_label(&self.author).into()
    }

    fn matches(&self, query: &str) -> bool {
        self.author.matches_query(query)
    }

    fn render(
        &self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::App,
    ) -> impl gpui_kit::IntoElement {
        let label = author_filter_label(&self.author);
        div()
            .id(gpui_kit::SharedString::from(format!(
                "commit-author-option:{}",
                self.author.identity
            )))
            .aria_label(label.clone())
            .child(label)
    }

    fn value(&self) -> &Self::Value {
        &self.author.identity
    }
}

pub(crate) type AuthorFilterComboboxState = ComboboxState<SearchableVec<AuthorFilterItem>>;

fn author_filter_label(author: &CommitAuthor) -> String {
    let name = if author.name.is_empty() {
        crate::t!("graph.unknown_author").to_string()
    } else {
        author.name.clone()
    };
    if author.email.is_empty() {
        if author.commit_count == 1 {
            crate::t!("graph.author_one_commit", name = name).to_string()
        } else {
            crate::t!(
                "graph.author_commit_count",
                name = name,
                count = author.commit_count
            )
            .to_string()
        }
    } else if author.commit_count == 1 {
        crate::t!(
            "graph.author_one_commit_detail",
            name = name,
            email = author.email
        )
        .to_string()
    } else {
        crate::t!(
            "graph.author_detail",
            name = name,
            email = author.email,
            count = author.commit_count
        )
        .to_string()
    }
}

pub(crate) fn author_filter_scope_is_active(
    app: &GitHunk,
    cx: &gpui_kit::App,
    scope: &(u64, PathBuf),
) -> bool {
    app.active_tab().is_some_and(|tab| {
        let tab = tab.read(cx);
        tab.id == scope.0 && tab.active_worktree == scope.1
    })
}

fn author_filter_state(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
    tab: &gpui_kit::Entity<RepoTab>,
) -> (gpui_kit::Entity<AuthorFilterComboboxState>, (u64, PathBuf)) {
    let scope = {
        let tab = tab.read(cx);
        (tab.id, tab.active_worktree.clone())
    };
    if let Some(state) = app.commit_author_filter_comboboxes.get(&scope) {
        return (state.clone(), scope);
    }

    let authors = tab.read(cx).commit_authors();
    let items = authors
        .iter()
        .cloned()
        .map(|author| AuthorFilterItem { author })
        .collect::<Vec<_>>();
    let selected = tab.read(cx).selected_commit_author_identities();
    let indices = selected
        .iter()
        .filter_map(|identity| {
            items
                .iter()
                .position(|item| &item.author.identity == identity)
                .map(|index| IndexPath::default().row(index))
        })
        .collect::<Vec<_>>();
    let state = cx.new(|state_cx| {
        ComboboxState::new(SearchableVec::new(items), indices, window, state_cx)
            .multiple(true)
            .searchable(true)
    });
    let subscription_scope = scope.clone();
    let subscription = cx.subscribe(
        &state,
        move |app, _, event: &ComboboxEvent<SearchableVec<AuthorFilterItem>>, cx| {
            if let ComboboxEvent::Change(values) = event {
                app.set_commit_author_filter_for_scope(&subscription_scope, values, cx);
            }
        },
    );
    app.commit_author_filter_comboboxes
        .insert(scope.clone(), state.clone());
    app.commit_author_filter_subscriptions
        .insert(scope.clone(), subscription);
    (state, scope)
}

fn author_filter_control(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
    window: &mut gpui_kit::Window,
    tab: gpui_kit::Entity<RepoTab>,
) -> AnyElement {
    let (state, scope) = author_filter_state(app, cx, window, &tab);
    let authors = tab.read(cx).commit_authors();
    // `commit_authors` is cached per history, so pointer identity tells us
    // whether the dropdown items are stale without rebuilding a key list on
    // every frame.
    let authors_changed = app
        .commit_author_filter_authors
        .get(&scope)
        .is_none_or(|cached| !Arc::ptr_eq(cached, &authors));
    if authors_changed {
        let items = authors
            .iter()
            .cloned()
            .map(|author| AuthorFilterItem { author })
            .collect::<Vec<_>>();
        state.update(cx, |state, cx| {
            state.set_items(SearchableVec::new(items), window, cx)
        });
        app.commit_author_filter_authors
            .insert(scope.clone(), authors.clone());
    }
    let selected = tab.read(cx).selected_commit_author_identities();
    let current = state.read(cx).selected_values();
    if current != selected {
        state.update(cx, |state, cx| {
            state.set_selected_values(&selected, window, cx)
        });
    }
    let disabled = tab.read(cx).commit_authors().is_empty();
    let trigger_id = format!("commit-author-filter-control:{}", scope.0);
    let clear_state = state.downgrade();
    let clear_id = format!(
        "commit-author-filter-clear:{}:{}",
        scope.0,
        scope.1.display()
    );

    Combobox::new(&state)
        .xsmall()
        .appearance(false)
        .disabled(disabled)
        .menu_width(px(320.))
        .menu_max_h(px(360.))
        .search_placeholder(crate::t!("graph.filter_by_author").to_string())
        .render_trigger(move |trigger, _, _| {
            Button::new(trigger_id.clone())
                .label(crate::t!("graph.author").to_string())
                .icon(Icon::new(AssetIconName::Funnel))
                .dropdown_caret(true)
                .xsmall()
                .ghost()
                .selected(!trigger.selection().is_empty())
                .on_click(|_, _, _| {})
                .into_any_element()
        })
        .footer(move |_, _| {
            let clear_id = clear_id.clone();
            let clear_state = clear_state.clone();
            div()
                .id("commit-author-filter-clear")
                .flex()
                .justify_center()
                .child(
                    Button::new(clear_id)
                        .label(crate::t!("graph.clear_author_filter").to_string())
                        .xsmall()
                        .ghost()
                        .on_click(move |_, _, cx| {
                            if let Some(state) = clear_state.upgrade() {
                                state.update(cx, |state, cx| state.clear_selection(cx));
                            }
                        }),
                )
                .into_any_element()
        })
        .into_any_element()
}

fn column_header(
    widths: [f32; 6],
    colors: ThemeColor,
    author_filter: AnyElement,
    rem_size: gpui_kit::Pixels,
) -> AnyElement {
    let labels = [
        crate::t!("graph.column_ref").to_string(),
        String::new(),
        crate::t!("graph.column_description").to_string(),
        crate::t!("graph.column_date").to_string(),
        crate::t!("graph.column_author").to_string(),
        crate::t!("graph.column_commit").to_string(),
    ];
    let columns = [
        CommitGraphColumn::Ref,
        CommitGraphColumn::Graph,
        CommitGraphColumn::Description,
        CommitGraphColumn::Date,
        CommitGraphColumn::Author,
        CommitGraphColumn::Commit,
    ];
    let mut author_filter = Some(author_filter);
    div()
        .h_8()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(COLUMN_GAP))
        .bg(colors.sidebar)
        .border_b_1()
        .border_color(colors.border)
        .children(columns.into_iter().enumerate().map(|(index, column)| {
            div()
                .w(px(widths[column.index()]))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .when(index + 1 < columns.len(), |this| {
                    this.border_r_1().border_color(colors.border)
                })
                .child({
                    let label = div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(colors.muted_foreground)
                        .whitespace_nowrap()
                        .child(labels[index].clone());
                    match column {
                        CommitGraphColumn::Ref => label.pl(refs_inset(rem_size)).into_any_element(),
                        CommitGraphColumn::Commit => label
                            .id("commit-graph-commit-header-label")
                            .test_support()
                            .w(column_text_width(
                                widths,
                                CommitGraphColumn::Commit,
                                rem_size,
                            ))
                            .truncate()
                            .into_any_element(),
                        CommitGraphColumn::Author => {
                            author_filter.take().unwrap_or(label.into_any_element())
                        }
                        _ => label.into_any_element(),
                    }
                })
        }))
        .into_any_element()
}

#[cfg(test)]
fn horizontal_scroll_indicator_geometry(
    viewport_width: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
    offset_x: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    if graph_width <= viewport_width {
        return (px(0.0), viewport_width);
    }
    let graph_width = f32::from(graph_width);
    let viewport_width = f32::from(viewport_width);
    let thumb_width = viewport_width * viewport_width / graph_width;
    let max_offset = graph_width - viewport_width;
    let thumb_left = (-f32::from(offset_x) / max_offset) * (viewport_width - thumb_width);
    (px(thumb_left), px(thumb_width))
}

fn blend_head_tint(
    background: gpui_kit::Hsla,
    is_head: bool,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    tint: gpui_kit::Hsla,
) -> gpui_kit::Hsla {
    if is_head && highlight.is_none() && !is_search_match {
        background.blend(tint)
    } else {
        background
    }
}

fn history_row_background(
    index: usize,
    highlight: Option<CommitHighlight>,
    is_search_match: bool,
    hovered: bool,
    colors: ThemeColor,
) -> gpui_kit::Hsla {
    if is_search_match {
        colors.list_active
    } else if highlight == Some(CommitHighlight::Base) {
        colors.info.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Target) {
        colors.success.opacity(0.16)
    } else if highlight == Some(CommitHighlight::Selected) {
        colors.accent
    } else if hovered {
        colors.list_hover.opacity(0.45)
    } else if index % 2 == 1 {
        colors.list_even.opacity(0.35)
    } else {
        colors.background
    }
}

fn visible_lane_range(
    lane_count: usize,
    lane_origin: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    graph_viewport: Bounds<gpui_kit::Pixels>,
) -> Option<std::ops::RangeInclusive<usize>> {
    if lane_count == 0 || f32::from(lane_step) <= 0.0 {
        return None;
    }
    let left_edge = f32::from(graph_viewport.left() - px(12.0));
    let right_edge = f32::from(graph_viewport.right() + px(12.0));
    let origin = f32::from(lane_origin);
    let step = f32::from(lane_step);
    let min_lane = ((left_edge - origin) / step).floor().max(0.0) as usize;
    let max_lane_f = ((right_edge - origin) / step).ceil();
    if max_lane_f < 0.0 {
        return None;
    }
    let max_lane = (max_lane_f as usize).min(lane_count - 1);
    (min_lane <= max_lane).then_some(min_lane..=max_lane)
}

const GRAPH_NODE_EDGE_GAP: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphNodeEdge {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ClampedNodePlacement {
    x: gpui_kit::Pixels,
    edge: Option<GraphNodeEdge>,
    edge_progress: f32,
}

fn clamped_graph_node_placement(
    raw_x: gpui_kit::Pixels,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    node_radius: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
) -> ClampedNodePlacement {
    let edge_padding = node_radius + px(GRAPH_NODE_EDGE_GAP);
    let fade_span = f32::from(lane_step).max(1.0);
    if graph_viewport.size.width <= edge_padding * 2.0 {
        let center_x = graph_viewport.center().x;
        let edge = if raw_x < center_x {
            Some(GraphNodeEdge::Left)
        } else if raw_x > center_x {
            Some(GraphNodeEdge::Right)
        } else {
            None
        };
        let dist = f32::from((raw_x - center_x).abs());
        return ClampedNodePlacement {
            x: center_x,
            edge,
            edge_progress: if edge.is_some() {
                (dist / fade_span).clamp(0.0, 1.0)
            } else {
                0.0
            },
        };
    }
    let min_x = graph_viewport.left() + edge_padding;
    let max_x = graph_viewport.right() - edge_padding;
    if raw_x < min_x {
        ClampedNodePlacement {
            x: min_x,
            edge: Some(GraphNodeEdge::Left),
            edge_progress: (f32::from(min_x - raw_x) / fade_span).clamp(0.0, 1.0),
        }
    } else if raw_x > max_x {
        ClampedNodePlacement {
            x: max_x,
            edge: Some(GraphNodeEdge::Right),
            edge_progress: (f32::from(raw_x - max_x) / fade_span).clamp(0.0, 1.0),
        }
    } else {
        ClampedNodePlacement {
            x: raw_x,
            edge: None,
            edge_progress: 0.0,
        }
    }
}

fn paint_graph_edge_fade_strip(
    window: &mut gpui_kit::Window,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    edge: GraphNodeEdge,
    strip_width: gpui_kit::Pixels,
    background: Hsla,
) {
    let strip_width = strip_width.min(graph_viewport.size.width);
    if strip_width <= px(0.0) {
        return;
    }
    let (origin_x, angle) = match edge {
        GraphNodeEdge::Left => (graph_viewport.left(), 90.0),
        GraphNodeEdge::Right => (graph_viewport.right() - strip_width, 270.0),
    };
    let strip = Bounds::new(
        point(origin_x, graph_viewport.top()),
        size(strip_width, graph_viewport.size.height),
    );
    window.paint_quad(fill(
        strip,
        linear_gradient(
            angle,
            linear_color_stop(background.opacity(0.92), 0.0),
            linear_color_stop(background.opacity(0.0), 1.0),
        ),
    ));
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EdgeRailRun {
    x: gpui_kit::Pixels,
    top: gpui_kit::Pixels,
    bottom: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    dashed: bool,
}

fn push_edge_rail_segment(
    runs: &mut Vec<EdgeRailRun>,
    x: gpui_kit::Pixels,
    top: gpui_kit::Pixels,
    bottom: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    dashed: bool,
) {
    if bottom <= top {
        return;
    }
    if let Some(last) = runs.last_mut()
        && (f32::from(last.x) - f32::from(x)).abs() <= 0.5
        && last.dashed == dashed
        && last.color == color
        && f32::from(top) <= f32::from(last.bottom) + 0.5
        && f32::from(bottom) >= f32::from(last.bottom)
    {
        last.bottom = bottom;
        return;
    }
    runs.push(EdgeRailRun {
        x,
        top,
        bottom,
        color,
        dashed,
    });
}

#[allow(clippy::too_many_arguments)]
fn collect_clamped_edge_rails(
    layout: &GraphLayout,
    row_range: std::ops::Range<usize>,
    graph_viewport: Bounds<gpui_kit::Pixels>,
    graph_metrics: GraphMetrics,
    lane_origin: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    row_geometry: impl Fn(usize) -> (gpui_kit::Pixels, gpui_kit::Pixels, gpui_kit::Pixels),
    row_opacity: impl Fn(usize) -> f32,
    lane_palette: &[gpui_kit::Hsla; 8],
) -> (Vec<EdgeRailRun>, Vec<EdgeRailRun>) {
    if layout.lane_count == 0 || row_range.start >= row_range.end {
        return (Vec::new(), Vec::new());
    }
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let placement_of = |lane: LaneIndex| {
        clamped_graph_node_placement(
            lane_x(lane),
            graph_viewport,
            graph_metrics.node_radius,
            lane_step,
        )
    };
    let max_lane = (layout.lane_count - 1) as LaneIndex;
    let mut left_runs = Vec::new();
    let mut right_runs = Vec::new();

    layout.for_each_visible_through_lanes_with_colors(
        row_range,
        0..=max_lane,
        |index, through_lanes| {
            let row = &layout.rows[index];
            let (top, center, bottom) = row_geometry(index);
            let base_opacity = row_opacity(index);
            let row_placement = placement_of(row.lane);
            let color_for = |color_idx: usize, progress: f32| {
                lane_color(color_idx, lane_palette).opacity(base_opacity * (1.0 - 0.35 * progress))
            };
            let through_for_edge = |edge: GraphNodeEdge| {
                let mut picked = None;
                for &(lane, color) in through_lanes {
                    let placement = placement_of(lane);
                    if placement.edge == Some(edge) {
                        let candidate = (lane, usize::from(color), placement);
                        match edge {
                            GraphNodeEdge::Left => picked = Some(candidate),
                            GraphNodeEdge::Right => return Some(candidate),
                        }
                    }
                }
                picked
            };
            let list_for_edge = |lanes: &[LaneIndex], edge: GraphNodeEdge| {
                let mut picked = None;
                for &lane in lanes {
                    let placement = placement_of(lane);
                    if placement.edge == Some(edge) {
                        let candidate = (lane, placement);
                        match edge {
                            GraphNodeEdge::Left => picked = Some(candidate),
                            GraphNodeEdge::Right => return Some(candidate),
                        }
                    }
                }
                picked
            };

            for (edge, runs) in [
                (GraphNodeEdge::Left, &mut left_runs),
                (GraphNodeEdge::Right, &mut right_runs),
            ] {
                let through = through_for_edge(edge);
                if row_placement.edge == Some(edge) {
                    let top_segment = if row.incoming_lanes.contains(&row.lane) {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.incoming_lane_color(row, row.lane),
                                row_placement.edge_progress,
                            ),
                            row.dashed_incoming_lanes.contains(&row.lane),
                        ))
                    } else if let Some((lane, placement)) = list_for_edge(&row.incoming_lanes, edge)
                    {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.incoming_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_incoming_lanes.contains(&lane),
                        ))
                    } else {
                        through.map(|(lane, color_idx, placement)| {
                            (
                                row_placement.x,
                                color_for(color_idx, placement.edge_progress),
                                row.dashed_lanes.contains(&lane),
                            )
                        })
                    };
                    if let Some((x, color, dashed)) = top_segment {
                        push_edge_rail_segment(runs, x, top, center, color, dashed);
                    }

                    let bottom_segment = if row.outgoing_lanes.contains(&row.lane) {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.outgoing_lane_color(row, row.lane),
                                row_placement.edge_progress,
                            ),
                            row.dashed_outgoing_lanes.contains(&row.lane),
                        ))
                    } else if let Some((lane, placement)) = list_for_edge(&row.outgoing_lanes, edge)
                    {
                        Some((
                            row_placement.x,
                            color_for(
                                layout.outgoing_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_outgoing_lanes.contains(&lane),
                        ))
                    } else {
                        through.map(|(lane, color_idx, placement)| {
                            (
                                row_placement.x,
                                color_for(color_idx, placement.edge_progress),
                                row.dashed_lanes.contains(&lane),
                            )
                        })
                    };
                    if let Some((x, color, dashed)) = bottom_segment {
                        push_edge_rail_segment(runs, x, center, bottom, color, dashed);
                    }
                } else if let Some((lane, color_idx, placement)) = through {
                    push_edge_rail_segment(
                        runs,
                        placement.x,
                        top,
                        bottom,
                        color_for(color_idx, placement.edge_progress),
                        row.dashed_lanes.contains(&lane),
                    );
                } else {
                    if let Some((lane, placement)) = list_for_edge(&row.incoming_lanes, edge) {
                        push_edge_rail_segment(
                            runs,
                            placement.x,
                            top,
                            center,
                            color_for(
                                layout.incoming_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_incoming_lanes.contains(&lane),
                        );
                    }
                    if let Some((lane, placement)) = list_for_edge(&row.outgoing_lanes, edge) {
                        push_edge_rail_segment(
                            runs,
                            placement.x,
                            center,
                            bottom,
                            color_for(
                                layout.outgoing_lane_color(row, lane),
                                placement.edge_progress,
                            ),
                            row.dashed_outgoing_lanes.contains(&lane),
                        );
                    }
                }
            }
        },
    );

    (left_runs, right_runs)
}

#[allow(clippy::too_many_arguments)]
fn paint_wip_connector_line(
    window: &mut gpui_kit::Window,
    bounds: Bounds<gpui_kit::Pixels>,
    wip: WipRowState,
    x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    offset_y: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    wip_offset: usize,
    graph_metrics: GraphMetrics,
    scale_factor: f32,
) {
    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
    let (_, wip_center_y, _) = graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
    let head_bounds = history_row_bounds(
        bounds,
        wip.head_commit_index + wip_offset,
        row_height,
        offset_y,
    );
    let (_, head_center_y, _) = graph_row_geometry(head_bounds, graph_metrics, scale_factor);
    let base_top = wip_center_y + graph_metrics.node_radius;
    let period = f32::from(graph_metrics.dash) * 2.0;
    let skip_periods = ((f32::from(bounds.top() - graph_metrics.dash - base_top)) / period)
        .floor()
        .max(0.0);
    let span_top = base_top + px(skip_periods * period);
    let span_bottom = head_center_y.min(bounds.bottom() + graph_metrics.line_width);
    if span_bottom > span_top {
        paint_dashed_vertical_line(
            window,
            x,
            span_top,
            span_bottom,
            color,
            graph_metrics.line_width,
            graph_metrics.dash,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_history(
    bounds: Bounds<gpui_kit::Pixels>,
    commits: &Arc<git_core::CommitHistory>,
    layout: &Arc<GraphLayout>,
    wip_row: Option<WipRowState>,
    working_tree_selected: bool,
    selected: &SelectedCommits,
    hovered_wip: bool,
    hovered: Option<HoveredCommit>,
    comparison_pair: Option<git_core::CommitPair>,
    search_match: Option<[u8; 20]>,
    search_query: &SharedString,
    author_filter_active: bool,
    author_filter_matches: &HashSet<[u8; 20]>,
    ref_metadata: &RefSlotMetadata,
    colors: ThemeColor,
    offset_y: f32,
    horizontal_scroll: gpui_kit::ScrollHandle,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    graph_viewport_width: gpui_kit::Pixels,
    lane_step: gpui_kit::Pixels,
    text_cache: &CommitTextCacheHandle,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let offset_y = px(offset_y);
    // Rows are painted from a manually applied offset, which is fractional
    // while a trackpad scroll is in flight. Landing every row between pixels
    // makes each segment's anti-aliased edges move from frame to frame, so the
    // graph appears to drift; snapping the row grid to physical pixels keeps
    // the lines and nodes still while the list scrolls.
    let offset_y = snapped_row_offset(bounds.origin.y, offset_y, window.scale_factor());
    let offset_x = horizontal_scroll.offset().x;
    let viewport_height = bounds.size.height;
    let wip_offset = usize::from(wip_row.is_some());
    let total_rows = commits.commits.len() + wip_offset;
    let visible_visual_rows = visible_row_range(offset_y, viewport_height, row_height, total_rows);
    let paint_wip_row = wip_row.filter(|_| visible_visual_rows.contains(&0));
    let first_row = visible_visual_rows.start.saturating_sub(wip_offset);
    let last_row = visible_visual_rows
        .end
        .saturating_sub(wip_offset)
        .min(commits.commits.len());
    // Glyph culling in `ShapedLine::paint` keys off the line box, so a row that
    // is scrolled past the top edge still needs the clip rect it is drawn into.
    let clip_top = window.content_mask().bounds.top();
    let refs_left = bounds.origin.x + refs_inset(window.rem_size());
    let ref_width = px(column_widths[CommitGraphColumn::Ref.index()]);
    let graph_origin_x = bounds.origin.x + ref_width + px(COLUMN_GAP);
    let (graph_column_left_offset, graph_column_width) =
        horizontal_scrollbar_track(ref_width, graph_viewport_width);
    let graph_column_left = bounds.origin.x + graph_column_left_offset;
    let graph_left = graph_origin_x + offset_x;
    let details_left = column_text_left(bounds, column_widths, CommitGraphColumn::Description);
    let date_left = column_text_left(bounds, column_widths, CommitGraphColumn::Date);
    let author_left = column_text_left(bounds, column_widths, CommitGraphColumn::Author);
    let table_right = table_right_from_widths(column_widths);
    let oid_left = column_text_left(bounds, column_widths, CommitGraphColumn::Commit);
    let table_width = table_right;

    window.paint_quad(fill(bounds, colors.background));
    let lane_palette = lane_palette(colors);
    let row_radius = cx.theme().radius;
    let graph_metrics = GraphMetrics::new(row_height, lane_step);
    let mut curves_normal = CurveBuffers::new(layout.color_count);
    let mut curves_dimmed = CurveBuffers::new(layout.color_count);
    let scale_factor = window.scale_factor();
    // Span cleanly between the Ref/Graph and Graph/Description dividers so
    // left- and right-clamped nodes sit flush with symmetric margins.
    let graph_viewport = Bounds::new(
        point(graph_column_left, bounds.top()),
        size(graph_column_width, bounds.size.height),
    );
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(graph_left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= graph_viewport.left() - px(12.0) && x <= graph_viewport.right() + px(12.0)
    };
    let head_oid = commits.head;
    let visuals = |index: usize| -> RowVisuals {
        let commit = &commits.commits[index];
        let is_selected = selected.contains(commit.oid);
        let is_head = head_oid == Some(commit.oid);
        let is_hovered =
            hovered.is_some_and(|hovered| hovered.index == index && hovered.oid == commit.oid);
        let highlight = if comparison_pair.is_some_and(|pair| pair.base == commit.oid) {
            Some(CommitHighlight::Base)
        } else if comparison_pair.is_some_and(|pair| pair.target == commit.oid) {
            Some(CommitHighlight::Target)
        } else if is_selected {
            Some(CommitHighlight::Selected)
        } else {
            None
        };
        let is_search_match = search_match == Some(commit.oid);
        let is_dimmed = author_filter_active
            && !author_filter_matches.contains(&commit.oid)
            && highlight.is_none()
            && !is_search_match;
        let head_tint = lane_color(usize::from(layout.rows[index].color), &lane_palette)
            .opacity(if is_hovered { 0.16 } else { 0.11 });
        RowVisuals {
            highlight,
            is_selected,
            is_head,
            is_hovered,
            opacity: if is_dimmed { 0.28 } else { 1.0 },
            background: blend_head_tint(
                history_row_background(index, highlight, is_search_match, is_hovered, colors),
                is_head,
                highlight,
                is_search_match,
                head_tint,
            ),
            is_search_match,
        }
    };

    // Row fills first: paint WIP row (if visible) and visible commits cleanly.
    if let Some(wip) = paint_wip_row {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let wip_lane_color = lane_color(wip.color, &lane_palette);
        let wip_bg = if working_tree_selected {
            colors.accent
        } else if hovered_wip {
            colors
                .background
                .blend(wip_lane_color.opacity(0.14))
                .blend(colors.list_hover.opacity(0.25))
        } else {
            colors.background.blend(wip_lane_color.opacity(0.08))
        };
        window.paint_quad(
            fill(painted_row_bounds, wip_bg).corner_radii(Corners::all(clipped_radius)),
        );
        if working_tree_selected {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                wip_lane_color,
            ));
        }
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visual_index = index + wip_offset;
        let row_bounds = history_row_bounds(bounds, visual_index, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let painted_row_bounds = Bounds::new(
            point(row_bounds.origin.x + px(4.0), row_bounds.origin.y + px(1.0)),
            size(
                (row_bounds.size.width - px(8.0)).max(px(0.0)),
                row_height - px(2.0),
            ),
        );
        let visuals = visuals(index);
        window.paint_quad(
            fill(painted_row_bounds, visuals.background).corner_radii(Corners::all(clipped_radius)),
        );
        if visuals.is_search_match {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                colors.primary,
            ));
        } else if visuals.is_head {
            window.paint_quad(fill(
                Bounds::new(row_bounds.origin, size(px(2.0), row_height)),
                lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity),
            ));
        }
    }

    let rem_size = window.rem_size();
    let mut text_cache = text_cache.0.borrow_mut();
    text_cache.sync_epoch(
        commits,
        layout,
        ref_metadata,
        column_widths,
        rem_size,
        colors,
        author_filter_active,
        search_query,
    );

    // Paint the entire commit graph (merged vertical lane runs, viewport-clipped
    // bends and horizontal bridges, WIP connector, and nodes) under a single column content mask.
    window.with_content_mask(
        Some(graph_column_mask(
            bounds,
            graph_column_left,
            graph_column_width,
        )),
        |window| {
            let line_width = graph_metrics.line_width;
            let wip_rail_placement = wip_row.map(|wip| {
                (
                    wip,
                    clamped_graph_node_placement(
                        lane_x(wip.lane),
                        graph_viewport,
                        graph_metrics.node_radius,
                        lane_step,
                    ),
                )
            });
            if let Some((wip, placement)) = wip_rail_placement
                && placement.edge.is_none()
                && lane_visible(wip.lane)
            {
                let wip_lane_color = lane_color(wip.color, &lane_palette);
                paint_wip_connector_line(
                    window,
                    bounds,
                    wip,
                    lane_x(wip.lane),
                    wip_lane_color,
                    offset_y,
                    row_height,
                    wip_offset,
                    graph_metrics,
                    scale_factor,
                );
            }
            if let Some(visible_lanes) =
                visible_lane_range(layout.lane_count, lane_origin, lane_step, graph_viewport)
            {
                let min_lane = *visible_lanes.start();
                let max_lane = *visible_lanes.end();
                let mut runs = LaneRuns::new_window(min_lane, max_lane);
                let mut out = |run: LaneRun| {
                    if run.dashed {
                        paint_dashed_vertical_line(
                            window,
                            run.x,
                            run.top,
                            run.bottom,
                            run.color,
                            line_width,
                            graph_metrics.dash,
                        );
                    } else {
                        paint_vertical_line(
                            window, run.x, run.top, run.bottom, run.color, line_width,
                        );
                    }
                };
                let lane_range = (min_lane as LaneIndex)..=(max_lane as LaneIndex);
                layout.for_each_visible_through_lanes_with_colors(
                    first_row..last_row,
                    lane_range,
                    |index, through_lanes| {
                        let row = &layout.rows[index];
                        let row_bounds =
                            history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                        let (top, center, bottom) =
                            graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                        let opacity = visuals(index).opacity;
                        let palette_color =
                            |color: usize| lane_color(color, &lane_palette).opacity(opacity);
                        for &(lane, color) in through_lanes {
                            if lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(usize::from(color)),
                                    top,
                                    bottom,
                                    row.dashed_lanes.contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.incoming_lanes {
                            if lane == row.lane && lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(layout.incoming_lane_color(row, lane)),
                                    top,
                                    center,
                                    row.dashed_incoming_lanes.contains(&lane),
                                );
                            }
                        }
                        for &lane in &row.outgoing_lanes {
                            if lane == row.lane && lane_visible(lane) {
                                runs.push(
                                    &mut out,
                                    index,
                                    lane,
                                    lane_x(lane),
                                    palette_color(layout.outgoing_lane_color(row, lane)),
                                    center,
                                    bottom,
                                    row.dashed_outgoing_lanes.contains(&lane),
                                );
                            }
                        }
                        runs.end_row(index, &mut out);
                    },
                );
                runs.finish(&mut out);
            }

            let vis_left = graph_viewport.left() - px(4.0);
            let vis_right = graph_viewport.right() + px(4.0);
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (row_top, center_y, bottom_y) =
                    graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let opacity = visuals(index).opacity;
                let curves = if opacity < 1.0 {
                    &mut curves_dimmed
                } else {
                    &mut curves_normal
                };
                let to_row_x = lane_x(row.lane);

                for &lane in &row.incoming_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let color = layout.incoming_lane_color(row, lane);
                    let dashed = row.dashed_incoming_lanes.contains(&lane);
                    let from = point(lane_x(lane), row_top);
                    let to = point(to_row_x, center_y);
                    match plan_bend_draw(from, to, graph_metrics, true, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color = lane_color(color, &lane_palette).opacity(opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
                for &lane in &row.outgoing_lanes {
                    if lane == row.lane {
                        continue;
                    }
                    let color = layout.outgoing_lane_color(row, lane);
                    let dashed = row.dashed_outgoing_lanes.contains(&lane);
                    let from = point(to_row_x, center_y);
                    let to = point(lane_x(lane), bottom_y);
                    match plan_bend_draw(from, to, graph_metrics, false, vis_left, vis_right) {
                        BendDraw::Skip => {}
                        BendDraw::HorizontalBridge { left, right, y } => {
                            let bridge_color = lane_color(color, &lane_palette).opacity(opacity);
                            if dashed {
                                paint_dashed_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                    graph_metrics.dash,
                                );
                            } else {
                                paint_horizontal_line(
                                    window,
                                    left,
                                    right,
                                    y,
                                    bridge_color,
                                    line_width,
                                );
                            }
                        }
                        BendDraw::ClippedPath { from, bend, to } => {
                            push_planned_bend(curves, color, from, bend, to, graph_metrics, dashed);
                        }
                    }
                }
            }
            curves_normal.paint(|color| lane_color(color, &lane_palette), window);
            curves_dimmed.paint(
                |color| lane_color(color, &lane_palette).opacity(0.28),
                window,
            );

            let paint_wip_node = |node_x: gpui_kit::Pixels,
                                  node_opacity: f32,
                                  force_halo: bool,
                                  window: &mut gpui_kit::Window| {
                if let Some(wip) = paint_wip_row {
                    let wip_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
                    let (_, wip_center_y, _) =
                        graph_row_geometry(wip_bounds, graph_metrics, scale_factor);
                    let wip_color = lane_color(wip.color, &lane_palette).opacity(node_opacity);
                    let wip_bg = if working_tree_selected {
                        colors.accent
                    } else {
                        colors.background
                    };
                    if force_halo
                        || halo_fits_viewport(
                            point(node_x, wip_center_y),
                            graph_metrics.halo_radius,
                            graph_viewport,
                        )
                    {
                        paint_circle(
                            window,
                            node_x,
                            wip_center_y,
                            graph_metrics.halo_radius,
                            wip_bg,
                        );
                    }
                    paint_circle(
                        window,
                        node_x,
                        wip_center_y,
                        graph_metrics.node_radius,
                        wip_bg,
                    );
                    paint_dashed_circle(
                        window,
                        node_x,
                        wip_center_y,
                        graph_metrics.node_radius,
                        wip_color,
                        px(1.6),
                    );
                }
            };

            let mut clamped_wip: Option<ClampedNodePlacement> = None;
            if let Some(wip) = paint_wip_row {
                let raw_x = lane_x(wip.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_wip = Some(placement);
                } else {
                    paint_wip_node(placement.x, 1.0, false, window);
                }
            }

            let mut clamped_nodes: Vec<(usize, ClampedNodePlacement)> = Vec::new();
            for index in first_row..last_row {
                let row = &layout.rows[index];
                let raw_x = lane_x(row.lane);
                let placement = clamped_graph_node_placement(
                    raw_x,
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                if placement.edge.is_some() {
                    clamped_nodes.push((index, placement));
                    continue;
                }
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let node_fill =
                    lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
                let author_initial = if row.is_stash {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        &commits.commits[index].author_name,
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    graph_viewport,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    visuals.opacity,
                    false,
                    colors,
                    visuals.background,
                    &lane_palette,
                    graph_metrics,
                    author_initial,
                    window,
                    cx,
                );
            }

            let edge_padding = graph_metrics.node_radius + px(GRAPH_NODE_EDGE_GAP);
            let any_lane_can_clamp = layout.lane_count > 0
                && (lane_x(0) < graph_viewport.left() + edge_padding
                    || lane_x((layout.lane_count - 1) as LaneIndex)
                        > graph_viewport.right() - edge_padding);
            let (left_rail_runs, right_rail_runs) = if any_lane_can_clamp {
                collect_clamped_edge_rails(
                    layout,
                    first_row..last_row,
                    graph_viewport,
                    graph_metrics,
                    lane_origin,
                    lane_step,
                    |index| {
                        let row_bounds =
                            history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor)
                    },
                    |index| visuals(index).opacity,
                    &lane_palette,
                )
            } else {
                (Vec::new(), Vec::new())
            };
            let has_left_clamped = !left_rail_runs.is_empty()
                || wip_rail_placement
                    .is_some_and(|(_, placement)| placement.edge == Some(GraphNodeEdge::Left))
                || clamped_wip.is_some_and(|placement| placement.edge == Some(GraphNodeEdge::Left))
                || clamped_nodes
                    .iter()
                    .any(|(_, placement)| placement.edge == Some(GraphNodeEdge::Left));
            let has_right_clamped = !right_rail_runs.is_empty()
                || wip_rail_placement
                    .is_some_and(|(_, placement)| placement.edge == Some(GraphNodeEdge::Right))
                || clamped_wip
                    .is_some_and(|placement| placement.edge == Some(GraphNodeEdge::Right))
                || clamped_nodes
                    .iter()
                    .any(|(_, placement)| placement.edge == Some(GraphNodeEdge::Right));
            let fade_strip_width =
                (graph_metrics.node_radius + px(GRAPH_NODE_EDGE_GAP)) * 2.0 + px(4.0);
            if has_left_clamped {
                paint_graph_edge_fade_strip(
                    window,
                    graph_viewport,
                    GraphNodeEdge::Left,
                    fade_strip_width,
                    colors.background,
                );
            }
            if has_right_clamped {
                paint_graph_edge_fade_strip(
                    window,
                    graph_viewport,
                    GraphNodeEdge::Right,
                    fade_strip_width,
                    colors.background,
                );
            }
            for run in left_rail_runs.into_iter().chain(right_rail_runs) {
                if run.dashed {
                    paint_dashed_vertical_line(
                        window,
                        run.x,
                        run.top,
                        run.bottom,
                        run.color,
                        line_width,
                        graph_metrics.dash,
                    );
                } else {
                    paint_vertical_line(window, run.x, run.top, run.bottom, run.color, line_width);
                }
            }
            if let Some((wip, placement)) = wip_rail_placement
                && placement.edge.is_some()
            {
                let placeholder_opacity = 1.0 - 0.35 * placement.edge_progress;
                let wip_lane_color =
                    lane_color(wip.color, &lane_palette).opacity(placeholder_opacity);
                paint_wip_connector_line(
                    window,
                    bounds,
                    wip,
                    placement.x,
                    wip_lane_color,
                    offset_y,
                    row_height,
                    wip_offset,
                    graph_metrics,
                    scale_factor,
                );
            }
            if let Some(placement) = clamped_wip {
                let placeholder_opacity = 1.0 - 0.35 * placement.edge_progress;
                paint_wip_node(placement.x, placeholder_opacity, true, window);
            }
            for (index, placement) in clamped_nodes {
                let row = &layout.rows[index];
                let row_bounds =
                    history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
                let (_, center_y, _) = graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                let visuals = visuals(index);
                let placeholder_opacity = visuals.opacity * (1.0 - 0.35 * placement.edge_progress);
                let node_fill =
                    lane_color(usize::from(row.color), &lane_palette).opacity(placeholder_opacity);
                let author_initial = if row.is_stash {
                    None
                } else {
                    Some(text_cache.get_or_shape_author_initial(
                        &commits.commits[index].author_name,
                        node_fill,
                        colors,
                        window,
                    ))
                };
                paint_graph_node(
                    placement.x,
                    center_y,
                    graph_viewport,
                    row,
                    visuals.highlight,
                    visuals.is_head,
                    placeholder_opacity,
                    true,
                    colors,
                    visuals.background,
                    &lane_palette,
                    graph_metrics,
                    author_initial,
                    window,
                    cx,
                );
            }
        },
    );

    if let Some(wip) = paint_wip_row {
        let row_bounds = history_row_bounds(bounds, 0, row_height, offset_y);
        let wip_color = lane_color(wip.color, &lane_palette);
        let wip_label = text_cache.get_or_fit_wip_label(
            wip.change_count,
            column_widths,
            rem_size,
            wip_color,
            window,
        );
        paint_text(
            wip_label,
            point(details_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
    }

    for (offset, row) in layout.rows[first_row..last_row].iter().enumerate() {
        let index = first_row + offset;
        let visuals = visuals(index);
        let row_bounds = history_row_bounds(bounds, index + wip_offset, row_height, offset_y);
        let row_bounds = Bounds::new(row_bounds.origin, size(table_width, row_height));
        let clipped_radius = row_radius.min(row_height / 4.0);
        let row_lane_color =
            lane_color(usize::from(row.color), &lane_palette).opacity(visuals.opacity);
        let text = text_cache.get_or_fit_synced(
            commits,
            ref_metadata,
            index,
            column_widths,
            rem_size,
            row_lane_color,
            colors,
            visuals.is_selected,
            visuals.is_search_match,
            visuals.opacity,
            author_filter_active,
            visuals.opacity < 1.0,
            search_query.as_ref(),
            window,
        );
        if let Some(slot) = &text.refs {
            let slot_width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
            paint_ref_slot(
                slot,
                Bounds::new(
                    point(refs_left, row_bounds.origin.y),
                    size(slot_width, row_height),
                ),
                row_lane_color,
                clipped_radius,
                clip_top,
                window,
                cx,
            );
            if visuals.is_head {
                let head_placement = clamped_graph_node_placement(
                    lane_x(row.lane),
                    graph_viewport,
                    graph_metrics.node_radius,
                    lane_step,
                );
                let conn_left = refs_left + slot_width;
                let conn_right =
                    (head_placement.x - graph_metrics.halo_radius).min(graph_viewport.right());
                if conn_right > conn_left {
                    let (_, center_y, _) =
                        graph_row_geometry(row_bounds, graph_metrics, scale_factor);
                    paint_horizontal_line(
                        window,
                        conn_left,
                        conn_right,
                        center_y,
                        row_lane_color.opacity(0.65),
                        px(1.5),
                    );
                }
            }
        } else if visuals.is_hovered
            && let Some(tip_index) = text_cache.branch_owners.get(index).copied().flatten()
            && let Some(ghost_slot) = text_cache.get_or_fit_ghost_ref(
                commits,
                tip_index,
                ref_metadata,
                column_widths,
                rem_size,
                colors,
                window,
            )
        {
            let ghost_width = ghost_slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
            paint_ref_slot_ghost(
                &ghost_slot,
                Bounds::new(
                    point(refs_left, row_bounds.origin.y),
                    size(ghost_width, row_height),
                ),
                colors,
                clipped_radius,
                clip_top,
                window,
                cx,
            );
        }
        paint_text(
            &text.subject,
            point(details_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.date,
            point(date_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.author,
            point(author_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
        paint_text(
            &text.commit,
            point(oid_left, row_bounds.origin.y),
            row_height,
            clip_top,
            window,
            cx,
        );
    }
}

/// The per-row paint inputs that several passes need to agree on.
#[derive(Clone, Copy)]
struct RowVisuals {
    highlight: Option<CommitHighlight>,
    is_selected: bool,
    is_head: bool,
    is_hovered: bool,
    opacity: f32,
    background: gpui_kit::Hsla,
    is_search_match: bool,
}

fn graph_column_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    gpui_kit::ContentMask {
        bounds: Bounds::new(
            point(graph_left, viewport.top()),
            size(graph_width, viewport.size.height),
        ),
    }
}

#[cfg(test)]
fn graph_row_mask(
    viewport: Bounds<gpui_kit::Pixels>,
    row: Bounds<gpui_kit::Pixels>,
    graph_left: gpui_kit::Pixels,
    graph_width: gpui_kit::Pixels,
) -> gpui_kit::ContentMask<gpui_kit::Pixels> {
    let column = graph_column_mask(viewport, graph_left, graph_width);
    gpui_kit::ContentMask {
        bounds: column.bounds.intersect(&row),
    }
}

/// A row's top, node centre and bottom, all on the physical pixel grid.
///
/// The lane runs and the per-row bends both derive their y from this, so the
/// two passes cannot disagree about where a row starts or ends.
fn graph_row_geometry(
    bounds: Bounds<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    scale_factor: f32,
) -> (gpui_kit::Pixels, gpui_kit::Pixels, gpui_kit::Pixels) {
    let top = px(snap_physical_pixels(
        f32::from(bounds.origin.y),
        scale_factor,
    ));
    let bottom = top + metrics.row_height;
    let center = px(snap_physical_pixels(
        f32::from(top) + f32::from(metrics.row_height) / 2.0,
        scale_factor,
    ));
    (top, center, bottom)
}

/// Whether a halo centred at `center` is far enough inside `viewport` to be
/// painted whole.
///
/// Nodes are clipped by the viewport mask all the time — the list scrolls by
/// fractions of a row and the graph column can be scrolled sideways — and a
/// clipped node showing half a disc is correct. A clipped *halo* is not: it is
/// the row's background colour, so its surviving part eats the lane beside the
/// node and leaves a blank segment right at the edge.
fn halo_fits_viewport(
    center: gpui_kit::Point<gpui_kit::Pixels>,
    halo: gpui_kit::Pixels,
    viewport: Bounds<gpui_kit::Pixels>,
) -> bool {
    center.x - halo >= viewport.left()
        && center.x + halo <= viewport.right()
        && center.y - halo >= viewport.top()
        && center.y + halo <= viewport.bottom()
}

/// An open straight run of one lane.
#[derive(Clone, Copy)]
struct LaneRun {
    x: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    top: gpui_kit::Pixels,
    bottom: gpui_kit::Pixels,
    /// A stash line: painted as dashes instead of one solid quad.
    dashed: bool,
}

/// Merges a lane's straight segments across consecutive rows into single quads.
///
/// The graph is painted a row at a time, so a lane that crosses forty rows used
/// to be painted as forty adjacent quads. Their anti-aliased edges only ever met
/// halfway, and the stacked coverage left a faint seam at every row boundary —
/// visible as a line that flickers or steps while the list scrolls. Extending an
/// open run instead paints the whole span once, so the only edges left are the
/// ones where the graph genuinely bends or a node interrupts it.
struct LaneRuns {
    base_lane: usize,
    runs: Vec<Option<LaneRun>>,
    /// Row index that last touched each lane, used to drop runs the current row
    /// did not extend.
    last_row: Vec<usize>,
    /// Whether the lane currently has an entry in `open`, so a run that is
    /// flushed and restarted within one row is not queued twice.
    open_flags: Vec<bool>,
    open: Vec<usize>,
}

impl LaneRuns {
    #[cfg(test)]
    fn new(lane_count: usize) -> Self {
        if lane_count == 0 {
            Self {
                base_lane: 0,
                runs: Vec::new(),
                last_row: Vec::new(),
                open_flags: Vec::new(),
                open: Vec::new(),
            }
        } else {
            Self::new_window(0, lane_count - 1)
        }
    }

    fn new_window(min_lane: usize, max_lane: usize) -> Self {
        let len = if max_lane >= min_lane {
            max_lane - min_lane + 1
        } else {
            0
        };
        Self {
            base_lane: min_lane,
            runs: vec![None; len],
            last_row: vec![usize::MAX; len],
            open_flags: vec![false; len],
            open: Vec::new(),
        }
    }

    /// Records one straight segment of `lane` on `row`, growing the open run
    /// when the segment continues it and handing it to `out` otherwise.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        out: &mut impl FnMut(LaneRun),
        row: usize,
        lane: LaneIndex,
        x: gpui_kit::Pixels,
        color: gpui_kit::Hsla,
        top: gpui_kit::Pixels,
        bottom: gpui_kit::Pixels,
        dashed: bool,
    ) {
        if bottom <= top {
            return;
        }
        let Some(index) = usize::from(lane).checked_sub(self.base_lane) else {
            return;
        };
        if index >= self.runs.len() {
            self.runs.resize(index + 1, None);
            self.last_row.resize(index + 1, usize::MAX);
            self.open_flags.resize(index + 1, false);
        }
        if let Some(run) = self.runs[index].take() {
            // The node's own lane can arrive twice in one row (as a through
            // lane and as the node's connector); the extra segment is already
            // inside the open run.
            if top >= run.top && bottom <= run.bottom {
                self.runs[index] = Some(run);
                return;
            }
            if run.color == color
                && run.dashed == dashed
                && top <= run.bottom
                && bottom >= run.bottom
            {
                self.runs[index] = Some(LaneRun { bottom, ..run });
                self.mark_open(row, index);
                return;
            }
            out(run);
        }
        self.runs[index] = Some(LaneRun {
            x,
            color,
            top,
            bottom,
            dashed,
        });
        self.mark_open(row, index);
    }

    fn mark_open(&mut self, row: usize, index: usize) {
        self.last_row[index] = row;
        if !self.open_flags[index] {
            self.open_flags[index] = true;
            self.open.push(index);
        }
    }

    /// Closes every run the row did not extend, so lanes that stop at a row
    /// boundary are painted before the next row starts.
    fn end_row(&mut self, row: usize, out: &mut impl FnMut(LaneRun)) {
        let mut kept = 0;
        for cursor in 0..self.open.len() {
            let index = self.open[cursor];
            if self.last_row[index] == row {
                self.open[kept] = index;
                kept += 1;
            } else {
                self.open_flags[index] = false;
                if let Some(run) = self.runs[index].take() {
                    out(run);
                }
            }
        }
        self.open.truncate(kept);
    }

    fn finish(&mut self, out: &mut impl FnMut(LaneRun)) {
        for index in std::mem::take(&mut self.open) {
            self.open_flags[index] = false;
            if let Some(run) = self.runs[index].take() {
                out(run);
            }
        }
    }
}

/// Paints the parts of a row that cannot be shared across rows: the bends into
/// and out of the node, and the node itself. The straight lane runs are painted
/// once for the whole viewport by [`LaneRuns`].
///
/// Nodes are only painted when they fit inside `viewport`. Rows scroll
/// continuously, so the first and last visible rows are usually cut in half; a
/// node clipped by the edge becomes a stub, and the surviving sliver of its
/// background-coloured halo erases the lane beside it, which reads as a blank
/// segment in the graph at the edge of the list.
#[allow(clippy::too_many_arguments)]
fn paint_graph_node(
    node_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    viewport: Bounds<gpui_kit::Pixels>,
    row: &GraphRow,
    highlight: Option<CommitHighlight>,
    is_head: bool,
    opacity: f32,
    force_halo: bool,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    author_initial: Option<&gpui_kit::ShapedLine>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let node_color = lane_color(usize::from(row.color), lane_palette).opacity(opacity);
    let node = metrics.node_radius;
    let halo = metrics.halo_radius;
    if let Some(highlight) = highlight {
        let color = match highlight {
            CommitHighlight::Selected => colors.accent_foreground,
            CommitHighlight::Base => colors.info,
            CommitHighlight::Target => colors.success,
        };
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.5),
            color.opacity(0.45),
        );
    } else if is_head {
        paint_circle(
            window,
            node_x,
            center_y,
            halo + px(1.0),
            node_color.opacity(0.45),
        );
    }
    if row.is_stash {
        let badge_half = node;
        let badge_bounds = Bounds::new(
            point(node_x - badge_half, center_y - badge_half),
            size(badge_half * 2.0, badge_half * 2.0),
        );
        if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
            let halo_bounds = Bounds::new(
                point(node_x - halo, center_y - halo),
                size(halo * 2.0, halo * 2.0),
            );
            window.paint_quad(fill(halo_bounds, background).corner_radii(Corners::all(px(5.0))));
        }
        let mut badge_quad = fill(badge_bounds, background).corner_radii(Corners::all(px(4.0)));
        badge_quad.border_widths = gpui_kit::Edges::all(px(1.5));
        badge_quad.border_color = node_color;
        window.paint_quad(badge_quad);
        let icon_size = px(10.0);
        let icon_bounds = Bounds::new(
            point(node_x - icon_size / 2.0, center_y - icon_size / 2.0),
            size(icon_size, icon_size),
        );
        window
            .paint_svg(
                icon_bounds,
                AssetIconName::ArchiveRestore.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                node_color,
                cx,
            )
            .ok();
        return;
    }

    // The node is always painted: the column mask clips it, and a clipped node
    // is the half disc the scrolled edges should show. The halo uses the row's
    // background colour, so it is only painted when it fits whole inside the
    // viewport and cannot erase neighbouring lanes at a clipped edge.
    if force_halo || halo_fits_viewport(point(node_x, center_y), halo, viewport) {
        paint_circle(window, node_x, center_y, halo, background);
    }
    paint_circle(window, node_x, center_y, node, node_color);
    if let Some(initial) = author_initial {
        let line_height = initial.font_size * 1.15;
        let _ = initial.paint(
            point(node_x - initial.width / 2.0, center_y - line_height / 2.0),
            line_height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn paint_graph_row(
    bounds: Bounds<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    row: &GraphRow,
    lane_colors: &[usize],
    lane_step: gpui_kit::Pixels,
    left: gpui_kit::Pixels,
    highlight: Option<CommitHighlight>,
    opacity: f32,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    curves: &mut CurveBuffers,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let scale_factor = window.scale_factor();
    let (row_top, center_y, bottom_y) = graph_row_geometry(bounds, metrics, scale_factor);
    let lane_step = px(snap_physical_pixels(f32::from(lane_step), scale_factor));
    let lane_origin = snapped_lane_origin(left, scale_factor);
    let lane_x = |lane: LaneIndex| lane_origin + lane_step * f32::from(lane);
    let lane_color = |color: usize| lane_color(color, lane_palette).opacity(opacity);
    let visible = |lane: LaneIndex| {
        let x = lane_x(lane);
        x >= viewport.left() - px(12.0) && x <= viewport.right() + px(12.0)
    };
    let color_of = |lane: LaneIndex| {
        lane_colors
            .get(usize::from(lane))
            .copied()
            .unwrap_or_default()
    };

    for lane in &row.incoming_lanes {
        if *lane == row.lane || (!visible(*lane) && !visible(row.lane)) {
            continue;
        }
        push_incoming_bend(
            curves,
            color_of(*lane),
            lane_x(*lane),
            lane_x(row.lane),
            row_top,
            center_y,
            metrics,
        );
    }
    for lane in &row.outgoing_lanes {
        if *lane == row.lane || (!visible(*lane) && !visible(row.lane)) {
            continue;
        }
        push_outgoing_bend(
            curves,
            color_of(*lane),
            lane_x(row.lane),
            lane_x(*lane),
            center_y,
            bottom_y,
            metrics,
        );
    }

    curves.paint(lane_color, window);

    if visible(row.lane) {
        paint_graph_node(
            lane_x(row.lane),
            center_y,
            viewport,
            row,
            highlight,
            false,
            opacity,
            false,
            colors,
            background,
            lane_palette,
            metrics,
            None,
            window,
            cx,
        );
    }
}

fn commit_node_radius(lane_step: gpui_kit::Pixels) -> gpui_kit::Pixels {
    px((f32::from(lane_step) * 0.39).clamp(7.0, 8.5))
}

#[derive(Clone, Copy)]
struct GraphMetrics {
    row_height: gpui_kit::Pixels,
    curve_height: gpui_kit::Pixels,
    curve_width: gpui_kit::Pixels,
    line_width: gpui_kit::Pixels,
    node_radius: gpui_kit::Pixels,
    halo_radius: gpui_kit::Pixels,
    /// Dash length of a stash line, which is followed by an equal gap.
    dash: gpui_kit::Pixels,
}

impl GraphMetrics {
    fn new(row_height: gpui_kit::Pixels, lane_step: gpui_kit::Pixels) -> Self {
        let curve_height = row_height / 3.0;
        let curve_width = (lane_step / 3.0).min(px(6.0));
        let node_radius = commit_node_radius(lane_step);
        Self {
            row_height,
            curve_height,
            curve_width,
            line_width: px(2.0),
            node_radius,
            halo_radius: node_radius + px(1.5),
            dash: DEFAULT_DASH,
        }
    }
}

struct CurveBuffers {
    color_count: usize,
    paths: Vec<Option<gpui_kit::PathBuilder>>,
    dashed_paths: Vec<Option<gpui_kit::PathBuilder>>,
}

impl CurveBuffers {
    fn new(color_count: usize) -> Self {
        Self {
            color_count,
            paths: Vec::new(),
            dashed_paths: Vec::new(),
        }
    }

    fn path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.paths.is_empty() {
            self.paths.extend((0..self.color_count).map(|_| None));
        }
        if color >= self.paths.len() {
            self.paths
                .extend((0..color + 1 - self.paths.len()).map(|_| None));
        }
        &mut self.paths[color]
    }

    fn dashed_path_mut(&mut self, color: usize) -> &mut Option<gpui_kit::PathBuilder> {
        if self.dashed_paths.is_empty() {
            self.dashed_paths
                .extend((0..self.color_count).map(|_| None));
        }
        if color >= self.dashed_paths.len() {
            self.dashed_paths
                .extend((0..color + 1 - self.dashed_paths.len()).map(|_| None));
        }
        &mut self.dashed_paths[color]
    }

    fn paint(
        &mut self,
        lane_color: impl Fn(usize) -> gpui_kit::Hsla,
        window: &mut gpui_kit::Window,
    ) {
        for (color, path) in self.paths.iter_mut().enumerate() {
            if let Some(path) = path.take()
                && let Ok(path) = path.build()
            {
                window.paint_path(path, lane_color(color));
            }
        }
        for (color, path) in self.dashed_paths.iter_mut().enumerate() {
            if let Some(path) = path.take()
                && let Ok(path) = path.build()
            {
                window.paint_path(path, lane_color(color));
            }
        }
    }
}

#[cfg(test)]
#[derive(Default)]
struct FrameDates<'a> {
    entries: Vec<(&'a str, String)>,
}

#[cfg(test)]
impl<'a> FrameDates<'a> {
    fn get(&mut self, value: &'a str) -> &str {
        let key = value.get(..10).unwrap_or(value);
        if let Some(index) = self.entries.iter().position(|(source, _)| *source == key) {
            return &self.entries[index].1;
        }
        let formatted = format_date(value);
        self.entries.push((key, formatted));
        &self.entries.last().expect("date was just inserted").1
    }
}

fn short_oid_text<'a>(oid: &[u8; 20], buffer: &'a mut [u8; 7]) -> &'a str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (index, output) in buffer.iter_mut().enumerate() {
        let byte = oid[index / 2];
        *output = HEX[usize::from(if index % 2 == 0 {
            byte >> 4
        } else {
            byte & 0x0f
        })];
    }
    std::str::from_utf8(buffer).expect("short oid contains only ASCII hexadecimal digits")
}

fn format_date(value: &str) -> String {
    if value.len() < 10 {
        return value.to_owned();
    }
    let Some(prefix) = value.get(..10) else {
        return value.to_owned();
    };
    let month = match value.get(5..7) {
        Some("01") => crate::t!("graph.month.jan"),
        Some("02") => crate::t!("graph.month.feb"),
        Some("03") => crate::t!("graph.month.mar"),
        Some("04") => crate::t!("graph.month.apr"),
        Some("05") => crate::t!("graph.month.may"),
        Some("06") => crate::t!("graph.month.jun"),
        Some("07") => crate::t!("graph.month.jul"),
        Some("08") => crate::t!("graph.month.aug"),
        Some("09") => crate::t!("graph.month.sep"),
        Some("10") => crate::t!("graph.month.oct"),
        Some("11") => crate::t!("graph.month.nov"),
        Some("12") => crate::t!("graph.month.dec"),
        _ => return prefix.to_owned(),
    };
    let (Some(year), Some(day)) = (value.get(..4), value.get(8..10)) else {
        return prefix.to_owned();
    };
    crate::t!("graph.date", year = year, month = month, day = day).to_string()
}

fn paint_text(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if fitted.max_width <= px(0.0) || fitted.text.is_empty() {
        return;
    }
    paint_line(
        fitted,
        origin,
        line_height,
        Some(fitted.max_width),
        clip_top,
        window,
        cx,
    );
}

fn paint_ref_slot(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    color: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    paint_ref_slot_with_style(
        slot,
        bounds,
        color.opacity(if slot.is_head { 0.28 } else { 0.12 }),
        slot.is_head.then(|| (px(1.5), color.opacity(0.85))),
        color,
        radius,
        clip_top,
        window,
        cx,
    );
}

fn paint_ref_slot_ghost(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    colors: ThemeColor,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    paint_ref_slot_with_style(
        slot,
        bounds,
        colors.muted.opacity(0.45),
        Some((px(1.0), colors.border.opacity(0.65))),
        colors.muted_foreground.opacity(0.85),
        radius,
        clip_top,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_ref_slot_with_style(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    fill_color: gpui_kit::Hsla,
    border: Option<(gpui_kit::Pixels, gpui_kit::Hsla)>,
    icon_color: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
    let height = px(20.0);
    let tag_bounds = Bounds::new(
        point(
            bounds.origin.x,
            bounds.origin.y + (bounds.size.height - height) / 2.0,
        ),
        size(width, height),
    );
    let mut quad = fill(tag_bounds, fill_color).corner_radii(Corners::all(radius));
    if let Some((border_width, border_color)) = border {
        quad.border_widths = gpui_kit::Edges::all(border_width);
        quad.border_color = border_color;
    }
    window.paint_quad(quad);

    let icon_size = px(REF_ICON_SIZE);
    let icon_y = tag_bounds.origin.y + (height - icon_size) / 2.0;
    let mut cursor_x = tag_bounds.origin.x + px(TAG_HORIZONTAL_PADDING);
    if let Some(leading) = slot.leading_icon {
        let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
        window
            .paint_svg(
                icon_bounds,
                leading.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                icon_color,
                cx,
            )
            .ok();
        cursor_x += icon_size + px(REF_ICON_GAP);
    }
    paint_line(
        &slot.label,
        point(cursor_x, tag_bounds.origin.y),
        height,
        None,
        clip_top,
        window,
        cx,
    );
    cursor_x += slot.label.line.width;
    if slot.show_local_icon || slot.show_remote_icon {
        cursor_x += px(REF_ICON_GAP);
        if slot.show_local_icon {
            let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
            window
                .paint_svg(
                    icon_bounds,
                    AssetIconName::Laptop.path(),
                    None,
                    gpui_kit::TransformationMatrix::unit(),
                    icon_color,
                    cx,
                )
                .ok();
            cursor_x += icon_size;
            if slot.show_remote_icon {
                cursor_x += px(REF_PAIR_GAP);
            }
        }
        if slot.show_remote_icon {
            let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
            window
                .paint_svg(
                    icon_bounds,
                    AssetIconName::Cloud.path(),
                    None,
                    gpui_kit::TransformationMatrix::unit(),
                    icon_color,
                    cx,
                )
                .ok();
            cursor_x += icon_size;
        }
    }
    if let Some(extra) = &slot.extra_count_label {
        cursor_x += px(REF_ICON_GAP);
        paint_line(
            extra,
            point(cursor_x, tag_bounds.origin.y),
            height,
            None,
            clip_top,
            window,
            cx,
        );
    }
}

/// How far the paint origin has to move down for `ShapedLine::paint` to keep a
/// line that is scrolled halfway past the top edge.
///
/// The glyphs are centred in `line_height`, so the caller can trade origin for
/// line height without moving the text: subtracting twice the shift keeps every
/// glyph where it was. The result stays below half a line, which is what keeps
/// the remaining line height positive.
fn glyph_cull_shift(
    origin_y: gpui_kit::Pixels,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let hidden = clip_top - origin_y;
    if hidden <= px(0.0) {
        return px(0.0);
    }
    hidden.min(((line_height - px(1.0)) / 2.0).max(px(0.0)))
}

/// Paints shaped text, keeping the part of it that a scroll has not hidden yet.
///
/// Text can only be drawn through `ShapedLine::paint`, which decides per glyph
/// whether to draw it at all by intersecting a box with the clip rectangle —
/// and that box starts at the *line box* top, up to half a line above the first
/// inked pixel and barely as tall as the font. A row scrolled most of the way
/// past the top edge therefore loses every glyph of its text, ref pill label
/// included, while its quads (row fill, pill, node, lanes) survive as cleanly
/// clipped halves. That reads as a row whose description silently vanished, and
/// it is why the list edge used to show half a node but no half a line.
///
/// Moving the origin down by the amount [`glyph_cull_shift`] reports drags that
/// culling box back against the clip edge, and shortening the line by twice as
/// much leaves the baseline untouched, so the glyphs stay exactly where the row
/// put them.
fn paint_line(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    align_width: Option<gpui_kit::Pixels>,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if fitted.has_highlights {
        let bg_height = (fitted.font_size + px(4.0)).min(line_height);
        let bg_y = origin.y + (line_height - bg_height) / 2.0;
        let bg_shift = glyph_cull_shift(bg_y, bg_height, clip_top);
        fitted
            .line
            .paint_background(
                point(origin.x, bg_y + bg_shift),
                bg_height - bg_shift * 2.0,
                TextAlign::Left,
                align_width,
                window,
                cx,
            )
            .ok();
    }

    let shift = glyph_cull_shift(origin.y, line_height, clip_top);
    fitted
        .line
        .paint(
            point(origin.x, origin.y + shift),
            line_height - shift * 2.0,
            TextAlign::Left,
            align_width,
            window,
            cx,
        )
        .ok();
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum GraphBranchCheckout {
    Local(String),
    Remote(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RefSlotBadge {
    label: String,
    is_head: bool,
    leading_icon: Option<AssetIconName>,
    has_local: bool,
    has_remote: bool,
    raw_refs: Vec<String>,
    tooltip_lines: Vec<String>,
    checkout_target: Option<GraphBranchCheckout>,
}

#[derive(Clone, Debug)]
enum ParsedCommitRef {
    LocalBranch {
        name: String,
        is_head: bool,
        raw: String,
    },
    RemoteBranch {
        full_name: String,
        short_name: String,
        raw: String,
    },
    Tag {
        name: String,
        raw: String,
    },
    DetachedHead {
        raw: String,
    },
}

fn strip_remote_prefix<'a>(
    short: &'a str,
    metadata: &'a RefSlotMetadata,
) -> Option<(&'a str, &'a str)> {
    for remote in &metadata.remote_names_longest_first {
        if let Some(rest) = short
            .strip_prefix(remote.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            && !rest.is_empty()
        {
            return Some((remote.as_str(), rest));
        }
    }
    if metadata.remote_names_longest_first.is_empty()
        && let Some((remote, rest)) = short.split_once('/')
        && remote == "origin"
        && !rest.is_empty()
    {
        return Some((remote, rest));
    }
    None
}

fn parse_commit_ref(reference: &str, metadata: &RefSlotMetadata) -> Option<ParsedCommitRef> {
    let reference = reference.trim();
    if reference.is_empty()
        || reference == "refs/stash"
        || reference.starts_with("stash@{")
        || reference.starts_with("refs/stash@{")
    {
        return None;
    }
    if let Some(name) = reference.strip_prefix("HEAD -> ") {
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        return Some(ParsedCommitRef::LocalBranch {
            name: name.to_owned(),
            is_head: true,
            raw: reference.to_owned(),
        });
    }
    if let Some(name) = reference.strip_prefix("refs/heads/") {
        return Some(ParsedCommitRef::LocalBranch {
            name: name.to_owned(),
            is_head: false,
            raw: reference.to_owned(),
        });
    }
    if let Some(name) = reference
        .strip_prefix("tag: ")
        .or_else(|| reference.strip_prefix("refs/tags/"))
    {
        return Some(ParsedCommitRef::Tag {
            name: name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    if reference == "HEAD" {
        return Some(ParsedCommitRef::DetachedHead {
            raw: reference.to_owned(),
        });
    }
    if let Some(short) = reference.strip_prefix("refs/remotes/") {
        if short.ends_with("/HEAD") || short.contains("/HEAD -> ") {
            return None;
        }
        let (_, short_name) = strip_remote_prefix(short, metadata)
            .or_else(|| short.split_once('/'))
            .unwrap_or(("", short));
        return Some(ParsedCommitRef::RemoteBranch {
            full_name: short.to_owned(),
            short_name: short_name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    if reference.ends_with("/HEAD") || reference.contains("/HEAD -> ") {
        return None;
    }
    if let Some((_, short_name)) = strip_remote_prefix(reference, metadata) {
        return Some(ParsedCommitRef::RemoteBranch {
            full_name: reference.to_owned(),
            short_name: short_name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    Some(ParsedCommitRef::LocalBranch {
        name: reference.to_owned(),
        is_head: false,
        raw: reference.to_owned(),
    })
}

fn build_ref_slot_badges(refs: &[String], metadata: &RefSlotMetadata) -> Vec<RefSlotBadge> {
    let mut locals = Vec::new();
    let mut remotes = Vec::new();
    let mut tags = Vec::new();
    let mut detached = Vec::new();

    for raw in refs {
        let Some(parsed) = parse_commit_ref(raw, metadata) else {
            continue;
        };
        match parsed {
            ParsedCommitRef::LocalBranch { name, is_head, raw } => {
                locals.push((name, is_head, raw));
            }
            ParsedCommitRef::RemoteBranch {
                full_name,
                short_name,
                raw,
            } => {
                remotes.push((full_name, short_name, raw));
            }
            ParsedCommitRef::Tag { name, raw } => tags.push((name, raw)),
            ParsedCommitRef::DetachedHead { raw } => detached.push(raw),
        }
    }

    let mut remote_consumed = vec![false; remotes.len()];
    let mut head_badges = Vec::new();
    let mut local_badges = Vec::new();

    for (local_name, is_head, raw) in locals {
        let mut raw_refs = vec![raw.clone()];
        let mut tooltip_lines = vec![raw];
        let mut has_remote = false;
        let has_explicit_upstream = metadata
            .branch_upstreams
            .iter()
            .any(|(branch, _)| branch == &local_name);
        for (idx, (full_name, short_name, remote_raw)) in remotes.iter().enumerate() {
            let upstream_match = metadata
                .branch_upstreams
                .iter()
                .any(|(branch, tracking)| branch == &local_name && tracking == full_name);
            let same_name_match = short_name == &local_name;
            if upstream_match || same_name_match {
                remote_consumed[idx] = true;
                has_remote = true;
                raw_refs.push(remote_raw.clone());
                let same_name_associated = same_name_match
                    && (upstream_match
                        || (!has_explicit_upstream
                            && metadata.remote_names_longest_first.len() <= 1));
                if !same_name_associated {
                    tooltip_lines.push(remote_raw.clone());
                }
            }
        }
        let badge = RefSlotBadge {
            label: local_name.clone(),
            is_head,
            leading_icon: is_head.then_some(AssetIconName::Check),
            has_local: true,
            has_remote,
            raw_refs,
            tooltip_lines,
            checkout_target: (!is_head).then_some(GraphBranchCheckout::Local(local_name)),
        };
        if is_head {
            head_badges.push(badge);
        } else {
            local_badges.push(badge);
        }
    }

    local_badges.sort_by_key(|badge| !badge.has_remote);
    let mut badges = head_badges;
    badges.extend(local_badges);

    let show_remote_prefix = metadata.remote_names_longest_first.len() > 1;
    for (idx, (full_name, short_name, raw)) in remotes.into_iter().enumerate() {
        if remote_consumed[idx] {
            continue;
        }
        badges.push(RefSlotBadge {
            label: if show_remote_prefix {
                full_name.clone()
            } else {
                short_name
            },
            is_head: false,
            leading_icon: None,
            has_local: false,
            has_remote: true,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: Some(GraphBranchCheckout::Remote(full_name)),
        });
    }

    for (name, raw) in tags {
        badges.push(RefSlotBadge {
            label: name,
            is_head: false,
            leading_icon: Some(AssetIconName::Tag),
            has_local: false,
            has_remote: false,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: None,
        });
    }

    for raw in detached {
        badges.push(RefSlotBadge {
            label: "HEAD".to_owned(),
            is_head: true,
            leading_icon: Some(AssetIconName::Check),
            has_local: false,
            has_remote: false,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: None,
        });
    }

    if badges.is_empty()
        && let Some(first) = refs.first()
    {
        let label = first
            .strip_prefix("refs/stash@{")
            .map_or_else(|| first.clone(), |rest| format!("stash@{{{rest}"));
        badges.push(RefSlotBadge {
            label,
            is_head: false,
            leading_icon: None,
            has_local: false,
            has_remote: false,
            raw_refs: vec![first.clone()],
            tooltip_lines: vec![first.clone()],
            checkout_target: None,
        });
    }

    badges
}

#[derive(Clone)]
struct FittedText {
    line: gpui_kit::ShapedLine,
    text: String,
    truncated: bool,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    has_highlights: bool,
}

impl FittedText {
    fn tooltip_text(&self) -> Option<&str> {
        (self.truncated && self.max_width > px(0.0)).then_some(self.text.as_str())
    }
}

struct PreparedRefSlot {
    label: FittedText,
    is_head: bool,
    leading_icon: Option<AssetIconName>,
    show_local_icon: bool,
    show_remote_icon: bool,
    extra_count_label: Option<FittedText>,
    tooltip_text: String,
    show_tooltip: bool,
    outer_max_width: gpui_kit::Pixels,
    total_inner_width: gpui_kit::Pixels,
}

impl PreparedRefSlot {
    fn tooltip_text(&self) -> Option<&str> {
        (self.show_tooltip && self.outer_max_width > px(0.0)).then_some(self.tooltip_text.as_str())
    }
}

struct PreparedCommitText {
    refs: Option<PreparedRefSlot>,
    subject: FittedText,
    date: FittedText,
    author: FittedText,
    commit: FittedText,
}

impl PreparedCommitText {
    fn tooltip_text(&self, column: CommitGraphTooltipColumn) -> Option<&str> {
        match column {
            CommitGraphTooltipColumn::Ref => {
                self.refs.as_ref().and_then(PreparedRefSlot::tooltip_text)
            }
            CommitGraphTooltipColumn::Subject => self.subject.tooltip_text(),
            CommitGraphTooltipColumn::Date => self.date.tooltip_text(),
            CommitGraphTooltipColumn::Author => self.author.tooltip_text(),
            CommitGraphTooltipColumn::Commit => self.commit.tooltip_text(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_ref_slot(
    refs: &[String],
    metadata: &RefSlotMetadata,
    max_width: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    search_query: &str,
    ref_highlight: Option<SearchHighlightStyle>,
    window: &mut gpui_kit::Window,
) -> Option<PreparedRefSlot> {
    prepare_ref_slot_with_mode(
        refs,
        metadata,
        max_width,
        ref_color,
        search_query,
        ref_highlight,
        false,
        window,
    )
}

#[allow(clippy::too_many_arguments)]
fn prepare_ref_slot_with_mode(
    refs: &[String],
    metadata: &RefSlotMetadata,
    max_width: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    search_query: &str,
    ref_highlight: Option<SearchHighlightStyle>,
    ghost: bool,
    window: &mut gpui_kit::Window,
) -> Option<PreparedRefSlot> {
    let badges = build_ref_slot_badges(refs, metadata);
    let primary = badges.first()?;
    let mut leading_icon = if ghost && primary.leading_icon == Some(AssetIconName::Check) {
        None
    } else {
        primary.leading_icon
    };
    let mut show_local_icon = primary.has_local;
    let mut show_remote_icon = primary.has_remote;
    let extra_badges = badges.len().saturating_sub(1);
    let extra_text = (extra_badges > 0).then(|| format!("+{extra_badges}"));
    let mut extra_count_label = extra_text.as_deref().map(|label| {
        fit_text_highlighted(
            label,
            max_width,
            px(REF_COUNT_FONT_SIZE),
            ref_color,
            gpui_kit::FontWeight::MEDIUM,
            &[],
            None,
            window,
        )
    });

    let decoration_width =
        |lead: Option<AssetIconName>, local: bool, remote: bool, extra: Option<&FittedText>| {
            let mut width = px(0.0);
            if lead.is_some() {
                width += px(REF_ICON_SIZE + REF_ICON_GAP);
            }
            if local || remote {
                width += px(REF_ICON_GAP);
                if local {
                    width += px(REF_ICON_SIZE);
                    if remote {
                        width += px(REF_PAIR_GAP);
                    }
                }
                if remote {
                    width += px(REF_ICON_SIZE);
                }
            }
            if let Some(extra) = extra {
                width += px(REF_ICON_GAP) + extra.line.width;
            }
            width
        };

    let min_text_width = px(14.0);
    if max_width
        < decoration_width(
            leading_icon,
            show_local_icon,
            show_remote_icon,
            extra_count_label.as_ref(),
        ) + min_text_width
    {
        extra_count_label = None;
    }
    if max_width
        < decoration_width(leading_icon, show_local_icon, show_remote_icon, None) + min_text_width
    {
        show_local_icon = false;
        show_remote_icon = false;
    }
    if max_width < decoration_width(leading_icon, false, false, None) + px(10.0) {
        leading_icon = None;
    }

    let used_decor = decoration_width(
        leading_icon,
        show_local_icon,
        show_remote_icon,
        extra_count_label.as_ref(),
    );
    let text_budget = (max_width - used_decor).max(px(0.0));
    let ref_ranges = if !search_query.is_empty() {
        git_core::fuzzy_match_ranges(&primary.label, search_query).unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut label = fit_text_highlighted(
        &primary.label,
        text_budget,
        px(11.0),
        ref_color,
        gpui_kit::FontWeight::MEDIUM,
        &ref_ranges,
        ref_highlight,
        window,
    );
    label.max_width = text_budget;
    let total_inner_width = (used_decor + label.line.width).min(max_width);

    let all_tooltip_lines = badges
        .iter()
        .flat_map(|badge| badge.tooltip_lines.iter().cloned())
        .collect::<Vec<_>>();
    let tooltip_text = if all_tooltip_lines.is_empty() {
        refs.join("\n")
    } else {
        all_tooltip_lines.join("\n")
    };
    let show_tooltip = label.truncated
        || all_tooltip_lines.len() > 1
        || all_tooltip_lines
            .first()
            .is_some_and(|line| line != &primary.label);

    Some(PreparedRefSlot {
        label,
        is_head: !ghost && primary.is_head,
        leading_icon,
        show_local_icon,
        show_remote_icon,
        extra_count_label,
        tooltip_text,
        show_tooltip,
        outer_max_width: max_width,
        total_inner_width,
    })
}

#[derive(Clone, Copy)]
struct SearchHighlightStyle {
    color: gpui_kit::Hsla,
    background: Option<gpui_kit::Hsla>,
    weight: gpui_kit::FontWeight,
}

#[allow(clippy::too_many_arguments)]
fn fitted_commit_text(
    commit: &git_core::CommitInfo,
    ref_metadata: &RefSlotMetadata,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    colors: ThemeColor,
    selected: bool,
    is_active_search_match: bool,
    content_opacity: f32,
    author_filter_active: bool,
    is_dimmed: bool,
    search_query: &str,
    window: &mut gpui_kit::Window,
) -> PreparedCommitText {
    let subject = display_subject(&commit.subject);
    let date = format_date(&commit.authored_at);
    let mut short_oid = [0; 7];
    let short_oid = short_oid_text(&commit.oid, &mut short_oid);
    let author_matches = author_filter_active && !is_dimmed;
    let search_query = search_query.trim();
    let search_highlight = (!search_query.is_empty()).then(|| {
        if is_active_search_match {
            SearchHighlightStyle {
                color: if selected {
                    colors.accent_foreground
                } else {
                    colors.foreground
                },
                background: Some(colors.warning.opacity(0.32)),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        } else {
            SearchHighlightStyle {
                color: colors.list_highlight_foreground.opacity(content_opacity),
                background: Some(
                    colors
                        .list_highlight_foreground
                        .opacity(0.18 * content_opacity),
                ),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        }
    });
    let ref_highlight = (!search_query.is_empty()).then(|| {
        if is_active_search_match {
            SearchHighlightStyle {
                color: colors.foreground,
                background: Some(colors.warning.opacity(0.32)),
                weight: gpui_kit::FontWeight::BOLD,
            }
        } else {
            SearchHighlightStyle {
                color: colors.foreground.opacity(content_opacity),
                background: Some(
                    colors
                        .list_highlight_foreground
                        .opacity(0.24 * content_opacity),
                ),
                weight: gpui_kit::FontWeight::BOLD,
            }
        }
    });

    let subject_ranges = if !search_query.is_empty() {
        git_core::fuzzy_match_ranges(subject, search_query).unwrap_or_default()
    } else {
        Vec::new()
    };
    let author_ranges = if !search_query.is_empty() {
        git_core::fuzzy_match_ranges(&commit.author_name, search_query).unwrap_or_default()
    } else {
        Vec::new()
    };
    let oid_ranges = if !search_query.is_empty() {
        git_core::oid_prefix_match_range(&commit.oid, short_oid.len(), search_query)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };

    PreparedCommitText {
        refs: prepare_ref_slot(
            &commit.refs,
            ref_metadata,
            column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
            ref_color,
            search_query,
            ref_highlight,
            window,
        ),
        subject: fit_text_highlighted(
            subject,
            column_text_width(column_widths, CommitGraphColumn::Description, rem_size),
            px(14.0),
            if selected {
                colors.accent_foreground
            } else {
                colors.foreground.opacity(content_opacity)
            },
            gpui_kit::FontWeight::MEDIUM,
            &subject_ranges,
            search_highlight,
            window,
        ),
        date: fit_text_highlighted(
            &date,
            column_text_width(column_widths, CommitGraphColumn::Date, rem_size),
            px(12.0),
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            &[],
            None,
            window,
        ),
        author: fit_text_highlighted(
            &commit.author_name,
            column_text_width(column_widths, CommitGraphColumn::Author, rem_size),
            px(12.0),
            if author_matches {
                colors.foreground.opacity(content_opacity)
            } else {
                colors.muted_foreground.opacity(content_opacity)
            },
            if author_matches {
                gpui_kit::FontWeight::MEDIUM
            } else {
                gpui_kit::FontWeight::NORMAL
            },
            &author_ranges,
            search_highlight,
            window,
        ),
        commit: fit_text_highlighted(
            short_oid,
            column_text_width(column_widths, CommitGraphColumn::Commit, rem_size),
            px(12.0),
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            &oid_ranges,
            search_highlight,
            window,
        ),
    }
}

fn column_text_width(
    column_widths: [f32; 6],
    column: CommitGraphColumn,
    rem_size: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let cell_width = px(column_widths[column.index()]);
    match column {
        CommitGraphColumn::Ref => ref_text_width(cell_width, rem_size),
        CommitGraphColumn::Commit => (cell_width - refs_inset(rem_size)).max(px(0.0)),
        _ => cell_width.max(px(0.0)),
    }
}

fn ref_text_width(cell_width: gpui_kit::Pixels, rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    (cell_width - refs_inset(rem_size) - px(COLUMN_GAP + TAG_HORIZONTAL_PADDING * 2.0)).max(px(0.0))
}

fn build_highlighted_runs(
    text: &str,
    base_run: &TextRun,
    highlights: &[std::ops::Range<usize>],
    highlight: Option<SearchHighlightStyle>,
) -> Vec<TextRun> {
    let Some(highlight) = highlight else {
        return vec![base_run.clone()];
    };
    if highlights.is_empty() || text.is_empty() {
        return vec![base_run.clone()];
    }
    let mut runs = Vec::with_capacity(highlights.len() * 2 + 1);
    let mut cursor = 0;
    for range in highlights {
        let start = range.start.max(cursor).min(text.len());
        let end = range.end.max(start).min(text.len());
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) || start >= end {
            continue;
        }
        if start > cursor {
            runs.push(TextRun {
                len: start - cursor,
                ..base_run.clone()
            });
        }
        let mut font = base_run.font.clone();
        font.weight = highlight.weight;
        runs.push(TextRun {
            len: end - start,
            font,
            color: highlight.color,
            background_color: highlight.background,
            ..base_run.clone()
        });
        cursor = end;
    }
    if cursor < text.len() {
        runs.push(TextRun {
            len: text.len() - cursor,
            ..base_run.clone()
        });
    }
    if runs.is_empty() {
        vec![base_run.clone()]
    } else {
        runs
    }
}

fn slice_runs_with_ellipsis(
    runs: &[TextRun],
    prefix_len: usize,
    tail_run: &TextRun,
) -> Vec<TextRun> {
    let mut sliced = Vec::with_capacity(runs.len() + 1);
    let mut remaining = prefix_len;
    for run in runs {
        if remaining == 0 {
            break;
        }
        let take = run.len.min(remaining);
        if take > 0 {
            let mut next = run.clone();
            next.len = take;
            sliced.push(next);
            remaining -= take;
        }
    }
    sliced.push(TextRun {
        len: "…".len(),
        ..tail_run.clone()
    });
    sliced
}

#[cfg(test)]
fn fit_text(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    window: &mut gpui_kit::Window,
) -> FittedText {
    fit_text_highlighted(
        text,
        max_width,
        font_size,
        color,
        font_weight,
        &[],
        None,
        window,
    )
}

#[allow(clippy::too_many_arguments)]
fn fit_text_highlighted(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    highlights: &[std::ops::Range<usize>],
    highlight_style: Option<SearchHighlightStyle>,
    window: &mut gpui_kit::Window,
) -> FittedText {
    let base_run = TextRun {
        len: text.len(),
        font: gpui_kit::Font {
            weight: font_weight,
            ..Default::default()
        },
        color,
        ..Default::default()
    };
    let runs = build_highlighted_runs(text, &base_run, highlights, highlight_style);
    let has_highlights = runs.iter().any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(text.into(), font_size, &runs, None);
    if line.width <= max_width || text.is_empty() {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: false,
            max_width,
            font_size,
            has_highlights,
        };
    }

    let (truncated_text, truncated_runs) = window
        .text_system()
        .line_wrapper(base_run.font.clone(), font_size)
        .truncate_line(
            text.into(),
            max_width,
            "…",
            &runs,
            gpui_kit::TruncateFrom::End,
        );
    let has_truncated_highlights = truncated_runs
        .iter()
        .any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(truncated_text, font_size, &truncated_runs, None);
    if line.width <= max_width {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: has_truncated_highlights,
        };
    }

    if let Some((line, prefix_highlights)) =
        fit_utf8_prefix_runs(text, max_width, font_size, &base_run, &runs, window)
    {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: prefix_highlights,
        };
    }

    let ellipsis_run = TextRun {
        len: "…".len(),
        ..base_run.clone()
    };
    let ellipsis = window.text_system().shape_line(
        "…".into(),
        font_size,
        std::slice::from_ref(&ellipsis_run),
        None,
    );
    if ellipsis.width > max_width {
        let empty_run = TextRun { len: 0, ..base_run };
        return FittedText {
            line: window.text_system().shape_line(
                "".into(),
                font_size,
                std::slice::from_ref(&empty_run),
                None,
            ),
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: false,
        };
    }

    FittedText {
        line: ellipsis,
        text: text.to_owned(),
        truncated: true,
        max_width,
        font_size,
        has_highlights: false,
    }
}

#[cfg(test)]
fn fit_utf8_prefix(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    run: &TextRun,
    window: &mut gpui_kit::Window,
) -> Option<gpui_kit::ShapedLine> {
    fit_utf8_prefix_runs(
        text,
        max_width,
        font_size,
        run,
        std::slice::from_ref(run),
        window,
    )
    .map(|(line, _)| line)
}

fn fit_utf8_prefix_runs(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    base_run: &TextRun,
    runs: &[TextRun],
    window: &mut gpui_kit::Window,
) -> Option<(gpui_kit::ShapedLine, bool)> {
    let boundaries: Vec<usize> = text
        .char_indices()
        .skip(1)
        .map(|(index, _)| index)
        .collect();
    if boundaries.is_empty() {
        return None;
    }
    let mut low = 0usize;
    let mut high = boundaries.len();
    let mut best = None;
    while low < high {
        let mid = low + (high - low) / 2;
        let end = boundaries[mid];
        let candidate = format!("{}…", &text[..end]);
        let candidate_runs = slice_runs_with_ellipsis(runs, end, base_run);
        let has_highlights = candidate_runs
            .iter()
            .any(|run| run.background_color.is_some());
        let line = window.text_system().shape_line(
            candidate.as_str().into(),
            font_size,
            &candidate_runs,
            None,
        );
        if line.width <= max_width {
            best = Some((line, has_highlights));
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    best
}

fn paint_vertical_line(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
) {
    window.paint_quad(fill(
        Bounds::new(point(x - width / 2.0, top_y), size(width, bottom_y - top_y)),
        color,
    ));
}

/// Paints `top..bottom` as a dashed vertical line, keeping the dash rhythm in
/// step with the rest of the column.
fn paint_dashed_vertical_line(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
    dash: gpui_kit::Pixels,
) {
    if bottom_y <= top_y {
        return;
    }
    for (top, bottom) in dash_spans(f32::from(top_y), f32::from(bottom_y), f32::from(dash)) {
        window.paint_quad(fill(
            Bounds::new(
                point(x - width / 2.0, px(top)),
                size(width, px(bottom - top)),
            ),
            color,
        ));
    }
}

fn paint_horizontal_line(
    window: &mut gpui_kit::Window,
    left_x: gpui_kit::Pixels,
    right_x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
) {
    window.paint_quad(fill(
        Bounds::new(
            point(left_x, y - width / 2.0),
            size(right_x - left_x, width),
        ),
        color,
    ));
}

fn paint_dashed_horizontal_line(
    window: &mut gpui_kit::Window,
    left_x: gpui_kit::Pixels,
    right_x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    width: gpui_kit::Pixels,
    dash: gpui_kit::Pixels,
) {
    if right_x <= left_x {
        return;
    }
    for (left, right) in dash_spans(f32::from(left_x), f32::from(right_x), f32::from(dash)) {
        window.paint_quad(fill(
            Bounds::new(
                point(px(left), y - width / 2.0),
                size(px(right - left), width),
            ),
            color,
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bend {
    start: gpui_kit::Point<gpui_kit::Pixels>,
    control: gpui_kit::Point<gpui_kit::Pixels>,
    end: gpui_kit::Point<gpui_kit::Pixels>,
}

fn bend_geometry(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) -> Bend {
    let curve_height = metrics.curve_height.min((to.y - from.y).abs());
    let curve_width = metrics.curve_width.min((to.x - from.x).abs());
    let direction = if to.x >= from.x { 1.0 } else { -1.0 };
    let (start, control, end) = if incoming {
        (
            point(from.x, to.y - curve_height),
            point(from.x, to.y),
            point(from.x + curve_width * direction, to.y),
        )
    } else {
        (
            point(to.x - curve_width * direction, from.y),
            point(to.x, from.y),
            point(to.x, from.y + curve_height),
        )
    };
    Bend {
        start,
        control,
        end,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum BendDraw {
    Skip,
    HorizontalBridge {
        left: gpui_kit::Pixels,
        right: gpui_kit::Pixels,
        y: gpui_kit::Pixels,
    },
    ClippedPath {
        from: gpui_kit::Point<gpui_kit::Pixels>,
        bend: Bend,
        to: gpui_kit::Point<gpui_kit::Pixels>,
    },
}

fn plan_bend_draw(
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
    vis_left: gpui_kit::Pixels,
    vis_right: gpui_kit::Pixels,
) -> BendDraw {
    if from.x == to.x || from.x.max(to.x) < vis_left || from.x.min(to.x) > vis_right {
        return BendDraw::Skip;
    }
    let bend = bend_geometry(from, to, metrics, incoming);
    if incoming {
        let corner_min = from.x.min(bend.end.x);
        let corner_max = from.x.max(bend.end.x);
        if corner_min <= vis_right && corner_max >= vis_left {
            let clamped_to_x = if to.x >= from.x {
                to.x.min(vis_right).max(bend.end.x)
            } else {
                to.x.max(vis_left).min(bend.end.x)
            };
            BendDraw::ClippedPath {
                from,
                bend,
                to: point(clamped_to_x, to.y),
            }
        } else {
            let left = bend.end.x.min(to.x).max(vis_left);
            let right = bend.end.x.max(to.x).min(vis_right);
            if right > left {
                BendDraw::HorizontalBridge {
                    left,
                    right,
                    y: to.y,
                }
            } else {
                BendDraw::Skip
            }
        }
    } else {
        let corner_min = bend.start.x.min(to.x);
        let corner_max = bend.start.x.max(to.x);
        if corner_min <= vis_right && corner_max >= vis_left {
            let clamped_from_x = if from.x <= to.x {
                from.x.max(vis_left).min(bend.start.x)
            } else {
                from.x.min(vis_right).max(bend.start.x)
            };
            BendDraw::ClippedPath {
                from: point(clamped_from_x, from.y),
                bend,
                to,
            }
        } else {
            let left = from.x.min(bend.start.x).max(vis_left);
            let right = from.x.max(bend.start.x).min(vis_right);
            if right > left {
                BendDraw::HorizontalBridge {
                    left,
                    right,
                    y: from.y,
                }
            } else {
                BendDraw::Skip
            }
        }
    }
}

fn push_planned_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    bend: Bend,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    dashed: bool,
) {
    if dashed {
        let dash = metrics.dash;
        let path = curves.dashed_path_mut(color);
        let path = path.get_or_insert_with(|| gpui_kit::PathBuilder::stroke(metrics.line_width));
        push_dashed_bend(path, from, bend, to, dash);
        return;
    }
    let path = curves.path_mut(color);
    let path = path.get_or_insert_with(|| gpui_kit::PathBuilder::stroke(metrics.line_width));
    path.move_to(from);
    path.line_to(bend.start);
    path.curve_to(bend.end, bend.control);
    path.line_to(to);
}

/// Walks a bend and appends it to `path` as dashes, so a stash line reads as a
/// temporary side branch rather than a regular one.
fn push_dashed_bend(
    path: &mut gpui_kit::PathBuilder,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    bend: Bend,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    dash: gpui_kit::Pixels,
) {
    let mut points = Vec::with_capacity(DASH_CURVE_SAMPLES + 3);
    points.push(from);
    points.push(bend.start);
    for step in 1..=DASH_CURVE_SAMPLES {
        let t = step as f32 / DASH_CURVE_SAMPLES as f32;
        points.push(quadratic_point(bend.start, bend.control, bend.end, t));
    }
    points.push(to);
    push_dashed_polyline(path, &points, dash);
}

fn quadratic_point(
    start: gpui_kit::Point<gpui_kit::Pixels>,
    control: gpui_kit::Point<gpui_kit::Pixels>,
    end: gpui_kit::Point<gpui_kit::Pixels>,
    t: f32,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    let inverse = 1.0 - t;
    let a = inverse * inverse;
    let b = 2.0 * inverse * t;
    let c = t * t;
    point(
        px(a * f32::from(start.x) + b * f32::from(control.x) + c * f32::from(end.x)),
        px(a * f32::from(start.y) + b * f32::from(control.y) + c * f32::from(end.y)),
    )
}

/// Splits a polyline into dash-length segments, keeping the pattern continuous
/// across the joints so the dashes do not restart at every sample.
fn push_dashed_polyline(
    path: &mut gpui_kit::PathBuilder,
    points: &[gpui_kit::Point<gpui_kit::Pixels>],
    dash: gpui_kit::Pixels,
) {
    for (start, end) in dash_polyline(points, dash) {
        path.move_to(start);
        path.line_to(end);
    }
}

/// The painted parts of a dashed polyline: `dash` pixels on, `dash` pixels off.
fn dash_polyline(
    points: &[gpui_kit::Point<gpui_kit::Pixels>],
    dash: gpui_kit::Pixels,
) -> Vec<(
    gpui_kit::Point<gpui_kit::Pixels>,
    gpui_kit::Point<gpui_kit::Pixels>,
)> {
    let dash = f32::from(dash);
    let mut segments = Vec::new();
    if dash <= 0.0 {
        return segments;
    }
    let period = dash * 2.0;
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let (dx, dy) = (
            f32::from(end.x) - f32::from(start.x),
            f32::from(end.y) - f32::from(start.y),
        );
        let length = (dx * dx + dy * dy).sqrt();
        if length <= f32::EPSILON {
            continue;
        }
        let mut consumed: f32 = 0.0;
        while consumed < length {
            let phase = (travelled + consumed) % period;
            let step = if phase < dash {
                dash - phase
            } else {
                period - phase
            };
            let next = (consumed + step).min(length);
            if phase < dash {
                let tail = consumed / length;
                let head = next / length;
                segments.push((
                    point(
                        px(f32::from(start.x) + dx * tail),
                        px(f32::from(start.y) + dy * tail),
                    ),
                    point(
                        px(f32::from(start.x) + dx * head),
                        px(f32::from(start.y) + dy * head),
                    ),
                ));
            }
            consumed = next;
        }
        travelled += length;
    }
    // A dash that crosses a joint is emitted once per segment; stitch those
    // pieces back together so one dash stays one dash.
    let mut merged: Vec<_> = Vec::with_capacity(segments.len());
    for (start, end) in segments {
        match merged.last_mut() {
            Some((_, previous_end)) if *previous_end == start => *previous_end = end,
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// The painted spans of a dashed vertical line, in pixels.
fn dash_spans(top: f32, bottom: f32, dash: f32) -> Vec<(f32, f32)> {
    let mut spans = Vec::new();
    if dash <= 0.0 || bottom <= top {
        return spans;
    }
    let mut y = top;
    while y < bottom {
        let end = (y + dash).min(bottom);
        spans.push((y, end));
        y = end + dash;
    }
    spans
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn push_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    metrics: GraphMetrics,
    incoming: bool,
) {
    let bend = bend_geometry(from, to, metrics, incoming);
    push_planned_bend(curves, color, from, bend, to, metrics, false);
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn push_incoming_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    top_y: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, top_y),
        point(to_x, center_y),
        metrics,
        true,
    );
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn push_outgoing_bend(
    curves: &mut CurveBuffers,
    color: usize,
    from_x: gpui_kit::Pixels,
    to_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    bottom_y: gpui_kit::Pixels,
    metrics: GraphMetrics,
) {
    push_bend(
        curves,
        color,
        point(from_x, center_y),
        point(to_x, bottom_y),
        metrics,
        false,
    );
}

fn paint_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
) {
    window.paint_quad(
        fill(
            Bounds::new(
                point(x - radius, y - radius),
                size(radius * 2.0, radius * 2.0),
            ),
            color,
        )
        .corner_radii(Corners::all(radius)),
    );
}

fn paint_dashed_circle(
    window: &mut gpui_kit::Window,
    x: gpui_kit::Pixels,
    y: gpui_kit::Pixels,
    radius: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    stroke_width: gpui_kit::Pixels,
) {
    let r = f32::from(radius);
    let cx_px = f32::from(x);
    let cy_px = f32::from(y);
    let mut builder = gpui_kit::PathBuilder::stroke(stroke_width);
    let dash_count = 8usize;
    let arc_step = std::f32::consts::TAU / dash_count as f32;
    let dash_arc = arc_step * 0.56;
    let sub_steps = 3usize;
    for i in 0..dash_count {
        let start_angle = i as f32 * arc_step;
        let p0 = point(
            px(cx_px + r * start_angle.cos()),
            px(cy_px + r * start_angle.sin()),
        );
        builder.move_to(p0);
        for s in 1..=sub_steps {
            let angle = start_angle + dash_arc * (s as f32 / sub_steps as f32);
            builder.line_to(point(
                px(cx_px + r * angle.cos()),
                px(cy_px + r * angle.sin()),
            ));
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn display_subject(subject: &str) -> &str {
    ["A: ", "B: ", "[A] ", "[B] "]
        .into_iter()
        .find_map(|prefix| subject.strip_prefix(prefix))
        .unwrap_or(subject)
}

fn refs_inset(rem_size: gpui_kit::Pixels) -> gpui_kit::Pixels {
    rems(REFS_INSET_REMS).to_pixels(rem_size)
}

fn snap_physical_pixels(value: f32, scale_factor: f32) -> f32 {
    if !value.is_finite() || !scale_factor.is_finite() || scale_factor <= 0.0 {
        return value;
    }
    (value * scale_factor).round() / scale_factor
}

/// Offset that puts the first painted row on a physical pixel.
///
/// The scroll offset is fractional while a trackpad gesture is in flight, so
/// rows would otherwise land between pixels and every anti-aliased edge would
/// move from frame to frame. Snapping the grid keeps the graph still, and it
/// only ever nudges the content by less than one device pixel.
fn snapped_row_offset(
    canvas_top: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
    scale_factor: f32,
) -> gpui_kit::Pixels {
    let grid_top = snap_physical_pixels(f32::from(canvas_top) - f32::from(offset_y), scale_factor);
    canvas_top - px(grid_top)
}

/// Horizontal origin of lane 0, snapped so every lane lands on a whole pixel.
fn snapped_lane_origin(left: gpui_kit::Pixels, scale_factor: f32) -> gpui_kit::Pixels {
    px(snap_physical_pixels(
        f32::from(left) + LANE_INSET_LEFT + LANE_INSET_RIGHT,
        scale_factor,
    ))
}

fn history_row_bounds(
    canvas_bounds: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    offset_y: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    Bounds::new(
        point(
            canvas_bounds.origin.x,
            canvas_bounds.origin.y + row_height * index as f32 - offset_y,
        ),
        size(canvas_bounds.size.width, row_height),
    )
}

fn visible_row_range(
    offset_y: gpui_kit::Pixels,
    viewport_height: gpui_kit::Pixels,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> std::ops::Range<usize> {
    if row_height <= px(0.0) || commit_count == 0 {
        return 0..0;
    }
    let first_row = (offset_y.max(px(0.0)) / row_height).floor() as usize;
    let last_row = ((offset_y.max(px(0.0)) + viewport_height) / row_height)
        .ceil()
        .min(commit_count as f32) as usize;
    first_row.min(commit_count)..last_row.max(first_row.min(commit_count))
}

fn scrolled_graph_offset(
    current: gpui_kit::Pixels,
    delta: gpui_kit::Pixels,
    max_offset: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (current + delta).clamp(-max_offset.max(px(0.0)), px(0.0))
}

fn commit_at_position(
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    commit_count: usize,
) -> Option<usize> {
    if position.x < viewport.left()
        || position.x >= viewport.right()
        || position.y < viewport.top()
        || position.y >= viewport.bottom()
        || row_height <= px(0.0)
        || commit_count == 0
    {
        return None;
    }
    let local_y = f32::from(position.y - viewport.top()) + offset_y.max(0.0);
    let index = (local_y / f32::from(row_height)).floor() as usize;
    (index < commit_count).then_some(index)
}

fn hovered_commit_at_position(
    commits: &git_core::CommitHistory,
    wip_offset: usize,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
) -> Option<HoveredCommit> {
    let visual_index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len() + wip_offset,
    )?;
    let index = visual_index.checked_sub(wip_offset)?;
    Some(HoveredCommit {
        oid: commits.commits.get(index)?.oid,
        index,
    })
}

fn column_text_left(
    viewport: Bounds<gpui_kit::Pixels>,
    column_widths: [f32; 6],
    column: CommitGraphColumn,
) -> gpui_kit::Pixels {
    let index = column.index();
    viewport.left() + px(column_widths[..index].iter().sum::<f32>() + COLUMN_GAP * index as f32)
}

fn commit_graph_tooltip_trigger_id(tab_id: u64, target: CommitGraphTooltipTarget) -> String {
    let column = match target.column {
        CommitGraphTooltipColumn::Ref => "ref",
        CommitGraphTooltipColumn::Subject => "subject",
        CommitGraphTooltipColumn::Date => "date",
        CommitGraphTooltipColumn::Author => "author",
        CommitGraphTooltipColumn::Commit => "commit",
    };
    format!(
        "commit-graph-text-tooltip:{tab_id}:{:?}:{column}",
        target.commit.oid
    )
}

fn commit_graph_tooltip_trigger(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    viewport: Bounds<gpui_kit::Pixels>,
) -> AnyElement {
    div()
        .absolute()
        .left(tooltip.bounds.origin.x - viewport.origin.x)
        .top(tooltip.bounds.origin.y - viewport.origin.y)
        .w(tooltip.bounds.size.width)
        .h(tooltip.bounds.size.height)
        .id(commit_graph_tooltip_trigger_id(tab_id, tooltip.target))
        .test_support()
        .debug_selector(|| "commit-graph-text-tooltip".into())
        .into_any_element()
}

fn commit_graph_tooltip_overlay(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    max_width: gpui_kit::Pixels,
    max_height: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> AnyElement {
    let content_key = gpui_kit::ElementId::from((
        gpui_kit::ElementId::from(("commit-graph-tooltip-content", tab_id)),
        tooltip.text.clone(),
    ));
    let content_key =
        gpui_kit::ElementId::from((content_key, max_width.as_f32().to_bits().to_string()));
    let content_key =
        gpui_kit::ElementId::from((content_key, max_height.as_f32().to_bits().to_string()));
    let text = tooltip.text.clone();
    let content = window.use_keyed_state(content_key, cx, |_, _| {
        Tooltip::element(move |_, _| {
            let container = div()
                .id("commit-graph-text-tooltip-content")
                .test_support()
                .debug_selector(|| "commit-graph-text-tooltip-content".into());
            if text.contains('\n') {
                container
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(text.split('\n').map(|line| div().child(line.to_owned())))
            } else {
                container.child(text.clone())
            }
        })
        .max_w(max_width)
        .whitespace_normal()
    });
    deferred(
        TooltipPositioner::new(tooltip.bounds).child(
            div()
                .id("commit-graph-text-tooltip-popup")
                .test_support()
                .debug_selector(|| "commit-graph-text-tooltip-popup".into())
                .aria_label(tooltip.text.clone())
                .max_h(max_height)
                .overflow_y_scroll()
                .child(content),
        ),
    )
    .with_priority(COMMIT_GRAPH_TOOLTIP_PRIORITY)
    .into_any_element()
}

fn tooltip_target_bounds(
    viewport: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    column: CommitGraphTooltipColumn,
    offset_y: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    let graph_column = match column {
        CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
        CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
        CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
        CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
        CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
    };
    let text_width = column_text_width(column_widths, graph_column, rem_size);
    let (left, width) = if column == CommitGraphTooltipColumn::Ref {
        (
            column_text_left(viewport, column_widths, graph_column) + refs_inset(rem_size),
            text_width + px(TAG_HORIZONTAL_PADDING * 2.0),
        )
    } else {
        (
            column_text_left(viewport, column_widths, graph_column),
            text_width,
        )
    };
    Bounds::new(
        point(left, viewport.top() + row_height * index as f32 - offset_y),
        size(width, row_height),
    )
}

#[allow(clippy::too_many_arguments)]
fn tooltip_target_at_position(
    commits: &git_core::CommitHistory,
    wip_offset: usize,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
) -> Option<CommitGraphTooltipTarget> {
    let visual_index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len() + wip_offset,
    )?;
    let index = visual_index.checked_sub(wip_offset)?;
    let commit = commits.commits.get(index)?;
    [
        CommitGraphTooltipColumn::Ref,
        CommitGraphTooltipColumn::Subject,
        CommitGraphTooltipColumn::Date,
        CommitGraphTooltipColumn::Author,
        CommitGraphTooltipColumn::Commit,
    ]
    .into_iter()
    .find_map(|column| {
        if column == CommitGraphTooltipColumn::Ref && commit.refs.is_empty() {
            return None;
        }
        let bounds = tooltip_target_bounds(
            viewport,
            visual_index,
            row_height,
            column_widths,
            column,
            px(offset_y),
            rem_size,
        );
        (position.x >= bounds.left()
            && position.x < bounds.right()
            && position.y >= bounds.top()
            && position.y < bounds.bottom())
        .then_some(CommitGraphTooltipTarget {
            commit: HoveredCommit {
                oid: commit.oid,
                index,
            },
            visual_index,
            column,
        })
    })
}

fn lane_palette(colors: ThemeColor) -> [gpui_kit::Hsla; 8] {
    [
        colors.blue,
        colors.red,
        colors.green,
        colors.yellow,
        colors.magenta,
        colors.cyan,
        colors.chart_1,
        colors.chart_2,
    ]
}

fn lane_color(color: usize, palette: &[gpui_kit::Hsla; 8]) -> gpui_kit::Hsla {
    palette[color % palette.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::InputEvent as _;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};

    #[test]
    fn dashes_a_line_into_equal_spans() {
        // 40 px of line with a 4 px dash paints 4 px, skips 4 px, and repeats.
        let spans = dash_spans(0.0, 40.0, 4.0);
        assert_eq!(spans.len(), 5);
        assert!(spans.iter().all(|(top, bottom)| bottom - top == 4.0));
        assert_eq!(spans[0], (0.0, 4.0));
        assert_eq!(spans[4], (32.0, 36.0));
    }

    #[test]
    fn a_dashed_polyline_keeps_its_rhythm_across_joints() {
        let points = [
            point(px(0.0), px(0.0)),
            point(px(10.0), px(0.0)),
            point(px(20.0), px(0.0)),
        ];
        let segments = dash_polyline(&points, px(4.0));

        // Twenty pixels of path at a four-on/four-off rhythm: three dashes, the
        // middle one straddling the joint instead of restarting there.
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].0, point(px(0.0), px(0.0)));
        assert_eq!(segments[0].1, point(px(4.0), px(0.0)));
        assert_eq!(segments[1].0, point(px(8.0), px(0.0)));
        assert_eq!(segments[1].1, point(px(12.0), px(0.0)));
        assert_eq!(segments[2].0, point(px(16.0), px(0.0)));
        assert_eq!(segments[2].1, point(px(20.0), px(0.0)));
    }

    #[test]
    fn a_dashed_run_never_merges_with_a_solid_one() {
        let mut runs = LaneRuns::new(1);
        let mut painted = Vec::new();
        let mut out = |run: LaneRun| painted.push(run);
        let color = gpui_kit::black();

        runs.push(&mut out, 0, 0, px(10.0), color, px(0.0), px(10.0), false);
        runs.push(&mut out, 1, 0, px(10.0), color, px(10.0), px(20.0), true);
        runs.push(&mut out, 2, 0, px(10.0), color, px(20.0), px(30.0), true);
        runs.finish(&mut out);

        assert_eq!(painted.len(), 2);
        assert!(!painted[0].dashed);
        assert!(
            painted[1].dashed,
            "the dash starts where the stash line does"
        );
        assert_eq!(painted[1].top, px(10.0));
        assert_eq!(painted[1].bottom, px(30.0));
    }

    fn test_history() -> git_core::CommitHistory {
        git_core::CommitHistory {
            commits: [[1; 20], [2; 20], [3; 20]]
                .into_iter()
                .map(|oid| git_core::CommitInfo {
                    oid,
                    parents: Default::default(),
                    author_name: "".into(),
                    author_email: "".into(),
                    authored_at: String::new(),
                    subject: String::new(),
                    refs: Vec::new(),
                })
                .collect(),
            ..Default::default()
        }
    }

    struct ShapingWindow;

    impl Render for ShapingWindow {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div()
        }
    }

    fn with_shaping_window(
        cx: &mut gpui_kit::TestAppContext,
        test: impl FnOnce(&mut gpui_kit::Window),
    ) {
        cx.update(gpui_kit::init);
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(400.0), px(200.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| ShapingWindow),
            )
            .unwrap()
        });
        handle.update(cx, |_, window, _| test(window)).unwrap();
    }

    fn graph_history(count: usize) -> git_core::CommitHistory {
        git_core::CommitHistory {
            commits: (0..count)
                .map(|index| {
                    let oid = [index as u8; 20];
                    git_core::CommitInfo {
                        oid,
                        parents: if index + 1 < count {
                            vec![[index as u8 + 1; 20]]
                        } else {
                            Vec::new()
                        }
                        .into(),
                        author_name: "A commit author whose complete name must remain available"
                            .into(),
                        author_email: "author@example.com".into(),
                        authored_at: "2026-11-15T12:00:00Z".into(),
                        subject: format!(
                            "Commit {index} with a long subject that must truncate safely"
                        ),
                        refs: if index == 0 {
                            vec!["refs/heads/a-very-long-branch-name".into()]
                        } else {
                            Vec::new()
                        },
                    }
                })
                .collect(),
            ..Default::default()
        }
    }

    pub(super) fn mount_graph(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (gpui_kit::Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let history = graph_history(80);
        let layout = review_model::layout_graph(history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        let (app, cx) = cx.add_window_view(move |window, cx| {
            let mut app = GitHunk::new(window, cx);
            let tab = cx.new(|_| RepoTab::new(1, PathBuf::from("/tmp/githunk-graph-test")));
            tab.update(cx, |tab, cx| {
                tab.loading = false;
                tab.apply_history(history, layout);
                cx.notify();
            });
            app.tabs.push(crate::AppTab::repository(1, tab));
            app.active_tab = Some(0);
            app
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        (app, cx)
    }

    fn move_graph_pointer(
        cx: &mut gpui_kit::VisualTestContext,
        position: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }

    fn assert_tooltip_popup_uses_trigger_bounds(
        cx: &mut gpui_kit::VisualTestContext,
        trigger: Bounds<gpui_kit::Pixels>,
    ) -> Bounds<gpui_kit::Pixels> {
        cx.update(|window, _| {
            let popup = window.find("commit-graph-text-tooltip-popup").bounds();
            let viewport = window.viewport_size();
            let margin = px(4.0);
            let expected_x = (trigger.center().x - popup.size.width / 2.0).clamp(
                margin,
                (viewport.width - popup.size.width - margin).max(margin),
            );
            let available_above = (trigger.top() - margin).max(px(0.0));
            let available_below = (viewport.height - margin - trigger.bottom()).max(px(0.0));
            let preferred_top = if popup.size.height <= available_above {
                trigger.top() - popup.size.height
            } else if popup.size.height <= available_below || available_below >= available_above {
                trigger.bottom()
            } else {
                trigger.top() - popup.size.height
            };
            let expected_top = preferred_top.clamp(
                margin,
                (viewport.height - popup.size.height - margin).max(margin),
            );
            let near = |actual: gpui_kit::Pixels, expected: gpui_kit::Pixels| {
                (f32::from(actual) - f32::from(expected)).abs() <= 0.51
            };
            assert!(
                near(popup.left(), expected_x),
                "trigger {trigger:?}, popup {popup:?}, expected x {expected_x:?}"
            );
            assert!(
                near(popup.top(), expected_top),
                "trigger {trigger:?}, popup {popup:?}, expected y {expected_top:?}"
            );
            assert!(popup.left() >= margin);
            assert!(popup.right() <= viewport.width - margin);
            assert!(popup.top() >= margin);
            assert!(popup.bottom() <= viewport.height - margin);
            popup
        })
    }

    fn graph_tooltip_trigger_id(index: usize, column: CommitGraphTooltipColumn) -> String {
        commit_graph_tooltip_trigger_id(
            1,
            CommitGraphTooltipTarget {
                commit: HoveredCommit {
                    oid: [index as u8; 20],
                    index,
                },
                visual_index: index,
                column,
            },
        )
    }

    fn shape_text(
        window: &mut gpui_kit::Window,
        text: &str,
        font_size: gpui_kit::Pixels,
    ) -> gpui_kit::ShapedLine {
        let run = TextRun {
            len: text.len(),
            font: gpui_kit::Font {
                weight: gpui_kit::FontWeight::MEDIUM,
                ..Default::default()
            },
            color: ThemeColor::default().foreground,
            ..Default::default()
        };
        window
            .text_system()
            .shape_line(text.into(), font_size, &[run], None)
    }

    #[test]
    fn selected_commits_include_the_active_single_selection() {
        let first = [1; 20];
        let second = [2; 20];
        let third = [3; 20];

        let single = SelectedCommits::new(&[], Some(first));
        assert!(single.contains(first));
        assert!(!single.contains(second));
        let pair = SelectedCommits::new(&[first, second], Some(second));
        assert!(pair.contains(first));
        assert!(pair.contains(second));
        let with_active = SelectedCommits::new(&[first, second], Some(third));
        assert!(with_active.contains(first));
        assert!(with_active.contains(second));
        assert!(with_active.contains(third));
        assert!(!SelectedCommits::new(&[], None).contains(first));
    }

    #[test]
    fn row_backgrounds_keep_search_comparison_selection_and_hover_priority() {
        let colors = ThemeColor::default();

        assert_eq!(
            history_row_background(1, Some(CommitHighlight::Target), true, true, colors),
            colors.list_active
        );
        assert_eq!(
            history_row_background(0, Some(CommitHighlight::Base), false, true, colors),
            colors.info.opacity(0.16)
        );
        assert_eq!(
            history_row_background(1, Some(CommitHighlight::Target), false, true, colors),
            colors.success.opacity(0.16)
        );
        assert_eq!(
            history_row_background(2, Some(CommitHighlight::Selected), false, true, colors),
            colors.accent
        );
        assert_eq!(
            history_row_background(0, None, false, true, colors),
            colors.list_hover.opacity(0.45)
        );
        assert_eq!(
            history_row_background(1, None, false, false, colors),
            colors.list_even.opacity(0.35)
        );
        assert_eq!(
            history_row_background(0, None, false, false, colors),
            colors.background
        );
    }

    #[test]
    fn lane_colors_wrap_within_the_semantic_palette() {
        let colors = ThemeColor::default();
        let palette = lane_palette(colors);
        assert_eq!(
            palette,
            [
                colors.blue,
                colors.red,
                colors.green,
                colors.yellow,
                colors.magenta,
                colors.cyan,
                colors.chart_1,
                colors.chart_2,
            ]
        );

        for color in [0, 1, 7, 8, 9, 31, usize::MAX] {
            assert_eq!(lane_color(color, &palette), palette[color % palette.len()]);
        }
    }

    #[test]
    fn commit_nodes_are_solid_at_every_zoom_level() {
        for lane_step in [10.8, 18.0, 45.0] {
            let radius = commit_node_radius(px(lane_step));
            assert!(f32::from(radius) >= 7.0);
            assert!(f32::from(radius) <= 8.5);
        }
    }

    struct SolidCommitNode;

    impl Render for SolidCommitNode {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let colors = cx.theme().colors;
            let palette = lane_palette(colors);
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, cx| {
                    let metrics = GraphMetrics::new(px(36.0), px(18.0));
                    paint_graph_row(
                        bounds,
                        bounds,
                        &GraphRow::default(),
                        &[],
                        px(18.0),
                        bounds.left(),
                        None,
                        1.0,
                        colors,
                        colors.background,
                        &palette,
                        metrics,
                        &mut CurveBuffers::new(1),
                        window,
                        cx,
                    );
                },
            )
            .w(px(80.0))
            .h(px(36.0))
        }
    }

    #[gpui_kit::test]
    fn commit_node_center_is_painted_with_the_lane_color(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(80.0), px(36.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| SolidCommitNode),
            )
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let viewport = window.viewport_size();
                let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
                    .scale(window.scale_factor());
                let colors = cx.theme().colors;
                let node_color = lane_palette(colors)[0];
                let center_quad = window
                    .painted_quads()
                    .into_iter()
                    .rfind(|quad| {
                        quad.bounds.contains(&center) && quad.content_mask.bounds.contains(&center)
                    })
                    .expect("commit node paints its center");
                assert_eq!(
                    center_quad.background,
                    fill(window.bounds(), node_color).background
                );
                assert_ne!(
                    center_quad.background,
                    fill(window.bounds(), colors.background).background
                );
            })
            .unwrap();
    }

    #[test]
    fn physical_pixel_snapping_handles_fractional_scales() {
        assert_eq!(snap_physical_pixels(36.0, 1.0), 36.0);
        assert_eq!(snap_physical_pixels(36.0, 2.0), 36.0);
        assert_eq!(snap_physical_pixels(35.3, 1.25), 35.2);
        assert_eq!(snap_physical_pixels(35.6, 0.0), 35.6);
    }

    /// Paints one row whose node sits above a viewport that starts mid-row.
    struct RowCutByTheScrollEdge;

    impl Render for RowCutByTheScrollEdge {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let colors = cx.theme().colors;
            let palette = lane_palette(colors);
            canvas(
                move |_, _, _| (),
                move |bounds, _, window, cx| {
                    let metrics = GraphMetrics::new(px(36.0), px(18.0));
                    // The row starts above the visible strip, the way the first
                    // row of the list does while the user scrolls: the viewport
                    // edge lands one pixel above the node's centre.
                    let (_, center_y, _) =
                        graph_row_geometry(bounds, metrics, window.scale_factor());
                    let viewport = Bounds::new(
                        point(bounds.left(), center_y - px(1.0)),
                        size(bounds.size.width, bounds.size.height),
                    );
                    paint_graph_row(
                        bounds,
                        viewport,
                        &GraphRow::default(),
                        &[],
                        px(18.0),
                        bounds.left(),
                        None,
                        1.0,
                        colors,
                        // A colour nothing else on the row uses, so the test can
                        // tell the halo apart from the window background.
                        colors.red,
                        &palette,
                        metrics,
                        &mut CurveBuffers::new(1),
                        window,
                        cx,
                    );
                },
            )
            .w(px(80.0))
            .h(px(36.0))
        }
    }

    #[gpui_kit::test]
    fn rows_cut_by_the_scroll_edge_keep_their_node_but_drop_its_halo(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        // The node has to stay: the mask cuts it in half, and half a disc is
        // what a scrolled edge should look like. Its halo must go, otherwise the
        // part of the ring that survives the cut erases the lane under the node
        // and leaves a blank segment in the graph.
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                        gpui_kit::Bounds::centered(None, size(px(80.0), px(36.0)), cx),
                    )),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| RowCutByTheScrollEdge),
            )
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let colors = cx.theme().colors;
                let viewport = window.viewport_size();
                let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
                    .scale(window.scale_factor());
                let quads = window.painted_quads();
                let node = fill(window.bounds(), lane_palette(colors)[0]).background;
                assert!(
                    quads
                        .iter()
                        .any(|quad| quad.background == node && quad.bounds.contains(&center)),
                    "the node cut by the scroll edge was not painted"
                );
                let halo = fill(window.bounds(), colors.red).background;
                assert!(
                    quads.iter().all(|quad| quad.background != halo),
                    "the halo of a node cut by the scroll edge was painted"
                );
            })
            .unwrap();
    }

    #[test]
    fn halos_cut_by_a_scrolled_edge_are_skipped() {
        // Nodes are clipped by the viewport all the time — the list scrolls by
        // fractions of a row, and the graph column can be scrolled sideways. The
        // halo ring is the row's background colour, so a clipped one would erase
        // the lane beside the node; it is only painted when it fits whole.
        let viewport = Bounds::new(point(px(0.0), px(100.0)), size(px(80.0), px(60.0)));
        let halo = px(8.0);
        let inside = point(px(40.0), px(130.0));
        let cut_by_the_top = point(px(40.0), px(103.0));
        let cut_by_the_left = point(px(4.0), px(130.0));
        let cut_by_the_bottom = point(px(40.0), px(157.0));
        assert!(halo_fits_viewport(inside, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_top, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_left, halo, viewport));
        assert!(!halo_fits_viewport(cut_by_the_bottom, halo, viewport));
        // A ring that only just touches the edge still fits.
        assert!(halo_fits_viewport(
            point(px(40.0), px(108.0)),
            halo,
            viewport
        ));
    }

    #[test]
    fn glyph_cull_shift_leaves_rows_inside_the_viewport_alone() {
        // Nothing to do while the line box already starts below the clip edge.
        assert_eq!(glyph_cull_shift(px(120.0), px(36.0), px(100.0)), px(0.0));
        assert_eq!(glyph_cull_shift(px(100.0), px(36.0), px(100.0)), px(0.0));
    }

    #[test]
    fn glyph_cull_shift_pulls_a_half_scrolled_row_back_into_the_cull_box() {
        // The row is 24px past the top edge and 36px tall. Before the shift the
        // culling box in `ShapedLine::paint` sits entirely above the clip, so
        // every glyph is dropped even though the lower half of the text is on
        // screen. However far the shift reaches, that box — which is a font
        // bounding box tall, not a single pixel — has to reach the clip edge.
        // Only the rows whose text is still partly on screen are listed: a row
        // scrolled past its own glyphs has nothing to rescue.
        for (origin_y, line_height, clip_top) in
            [(76.0, 36.0, 100.0), (88.0, 41.0, 112.0), (25.0, 40.0, 36.0)]
        {
            let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
            let cull_box_top = px(origin_y) + shift;
            // A 14px font's bounding box is ~18px tall; allow for a much smaller
            // one so the assertion does not depend on the platform's font metrics.
            assert!(
                cull_box_top + px(12.0) > px(clip_top),
                "line at {origin_y} in a {line_height} row clipped at {clip_top} kept the cull box at {cull_box_top}"
            );
        }
    }

    #[test]
    fn glyph_cull_shift_never_moves_the_baseline() {
        // The glyphs are centred in the line height, so the paint origin and the
        // line height can trade space without the text drifting inside its row.
        for (origin_y, line_height, clip_top) in [
            (76.0, 36.0, 100.0),
            (88.0, 41.0, 112.0),
            (60.0, 52.0, 100.0),
            (99.0, 36.0, 100.0),
            (-24.0, 40.0, 0.0),
        ] {
            let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
            let before = px(origin_y) + px(line_height) / 2.0;
            let after = px(origin_y) + shift + (px(line_height) - shift * 2.0) / 2.0;
            assert_eq!(before, after, "text moved for {origin_y} / {line_height}");
            assert!(px(line_height) - shift * 2.0 > px(0.0));
            assert!(shift >= px(0.0));
        }
    }

    #[test]
    fn glyph_cull_shift_is_bounded_by_the_line_height() {
        // A row that is almost entirely above the viewport keeps at least a pixel
        // of line height, so the shift never inverts the centring maths.
        let shift = glyph_cull_shift(px(-400.0), px(40.0), px(0.0));
        assert_eq!(shift, px(19.5));
        assert_eq!(px(40.0) - shift * 2.0, px(1.0));
    }

    fn lane_runs_fixture(rows: &[(usize, bool, bool, f32)]) -> Vec<LaneRun> {
        let mut runs = LaneRuns::new(1);
        let mut painted = Vec::new();
        for (index, (lane, upper, lower, opacity)) in rows.iter().enumerate() {
            let top = px(index as f32 * 20.0);
            let center = top + px(10.0);
            let bottom = top + px(20.0);
            let color = gpui_kit::black().opacity(*opacity);
            let mut out = |run: LaneRun| painted.push(run);
            if *upper {
                runs.push(
                    &mut out,
                    index,
                    *lane as LaneIndex,
                    px(10.0),
                    color,
                    top,
                    center,
                    false,
                );
            }
            if *lower {
                runs.push(
                    &mut out,
                    index,
                    *lane as LaneIndex,
                    px(10.0),
                    color,
                    center,
                    bottom,
                    false,
                );
            }
            runs.end_row(index, &mut out);
        }
        runs.finish(&mut |run: LaneRun| painted.push(run));
        painted
    }

    #[test]
    fn lane_runs_merge_across_consecutive_rows() {
        // Ten rows of the same lane must reach the painter as one quad, not ten
        // abutting ones: the seam at each row boundary is exactly what this pass
        // removes.
        let rows = vec![(0, true, true, 1.0); 10];
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].top, px(0.0));
        assert_eq!(painted[0].bottom, px(200.0));
    }

    #[test]
    fn lane_runs_split_where_the_lane_stops() {
        // A lane that is missing from the middle row cannot be drawn through it.
        let mut rows = vec![(0, true, true, 1.0); 2];
        rows.push((0, false, false, 1.0));
        rows.extend(vec![(0, true, true, 1.0); 2]);
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 2);
        assert_eq!(painted[0].top, px(0.0));
        assert_eq!(painted[0].bottom, px(40.0));
        assert_eq!(painted[1].top, px(60.0));
        assert_eq!(painted[1].bottom, px(100.0));
    }

    #[test]
    fn lane_runs_split_when_the_opacity_changes() {
        // The author filter dims individual rows, so a run crossing a dimmed row
        // has to break: one colour cannot carry two opacities.
        let mut rows = vec![(0, true, true, 1.0); 3];
        rows.push((0, true, true, 0.28));
        rows.extend(vec![(0, true, true, 1.0); 2]);
        let painted = lane_runs_fixture(&rows);
        assert_eq!(painted.len(), 3);
        assert_eq!(painted[1].top, px(60.0));
        assert_eq!(painted[1].bottom, px(80.0));
    }

    #[test]
    fn lane_runs_ignore_the_duplicate_segment_of_the_node_lane() {
        // A node's lane arrives as a full-height through segment and again as
        // the node's own connectors; the second pair must not split the run.
        let mut runs = LaneRuns::new(2);
        let mut painted = Vec::new();
        let mut out = |run: LaneRun| painted.push(run);
        let color = gpui_kit::black();
        for index in 0..3 {
            let top = px(index as f32 * 20.0);
            let center = top + px(10.0);
            let bottom = top + px(20.0);
            runs.push(&mut out, index, 0, px(10.0), color, top, bottom, false);
            runs.push(&mut out, index, 0, px(10.0), color, top, center, false);
            runs.push(&mut out, index, 0, px(10.0), color, center, bottom, false);
            runs.end_row(index, &mut out);
        }
        runs.finish(&mut out);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].bottom, px(60.0));
    }

    #[test]
    fn scrolled_rows_land_on_physical_pixels() {
        for scale_factor in [1.0, 1.25, 2.0] {
            let row_height = px(snap_physical_pixels(19.5, scale_factor));
            for offset in [0.0, 0.37, 7.5, 123.456, 2772.9] {
                // The canvas top is fractional too once the window is not on a
                // whole pixel, and a fractional *offset* is what a trackpad
                // produces mid-gesture.
                let canvas_top = px(68.3);
                let snapped = snapped_row_offset(canvas_top, px(offset), scale_factor);
                let grid_top = canvas_top - snapped;
                for index in [0usize, 1, 7, 40] {
                    let top = grid_top + row_height * index as f32;
                    let device = f32::from(top) * scale_factor;
                    assert!(
                        (device - device.round()).abs() < 0.01,
                        "row {index} at offset {offset} scale {scale_factor} is not on a pixel: {device}"
                    );
                }
                // Snapping only nudges the content by less than a device pixel.
                assert!((f32::from(snapped) - offset).abs() < 1.0 / scale_factor + 0.01);
            }
        }
    }

    #[test]
    fn lane_origins_snap_to_physical_pixels() {
        for scale_factor in [1.0, 1.25, 2.0] {
            let lane_step = px(snap_physical_pixels(BASE_LANE_STEP * 0.57, scale_factor));
            let left = px(517.3);
            let origin = snapped_lane_origin(left, scale_factor);
            for lane in 0..12u16 {
                let x = origin + lane_step * f32::from(lane);
                let device = f32::from(x) * scale_factor;
                assert!(
                    (device - device.round()).abs() < 0.01,
                    "lane {lane} at scale {scale_factor} is not on a pixel: {device}"
                );
            }
        }
    }

    #[test]
    fn graph_bends_keep_tangents_aligned_with_their_straight_segments() {
        let incoming = bend_geometry(
            point(px(10.0), px(0.0)),
            point(px(40.0), px(18.0)),
            GraphMetrics::new(px(36.0), px(36.0)),
            true,
        );
        assert_eq!(incoming.start, point(px(10.0), px(6.0)));
        assert_eq!(incoming.control, point(px(10.0), px(18.0)));
        assert_eq!(incoming.end, point(px(16.0), px(18.0)));

        let outgoing = bend_geometry(
            point(px(10.0), px(18.0)),
            point(px(40.0), px(36.0)),
            GraphMetrics::new(px(36.0), px(36.0)),
            false,
        );
        assert_eq!(outgoing.start, point(px(34.0), px(18.0)));
        assert_eq!(outgoing.control, point(px(40.0), px(18.0)));
        assert_eq!(outgoing.end, point(px(40.0), px(30.0)));
    }

    #[test]
    fn graph_bends_shrink_to_fit_short_connections_in_both_directions() {
        for (from_x, to_x, expected_end_x) in [(10.0, 13.0, 13.0), (13.0, 10.0, 10.0)] {
            let bend = bend_geometry(
                point(px(from_x), px(0.0)),
                point(px(to_x), px(6.0)),
                GraphMetrics::new(px(36.0), px(36.0)),
                true,
            );
            assert_eq!(bend.start, point(px(from_x), px(0.0)));
            assert_eq!(bend.control, point(px(from_x), px(6.0)));
            assert_eq!(bend.end, point(px(expected_end_x), px(6.0)));
        }
    }

    #[test]
    fn commit_hit_testing_uses_the_current_viewport_and_scroll_direction() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        assert_eq!(
            commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            Some(0)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(85.999)), viewport, 0.0, px(36.0), 4),
            Some(0)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(86.0)), viewport, 0.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(121.999)), viewport, 0.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(500.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(50.0)), viewport, 0.0, px(0.0), 4),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 0),
            None
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(80.0)), viewport, 36.0, px(36.0), 4),
            Some(1)
        );
        assert_eq!(
            commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 2),
            None
        );
        assert_eq!(
            commit_at_position(point(px(99.0), px(60.0)), viewport, 0.0, px(36.0), 4),
            None
        );
    }

    #[test]
    fn hover_recomputes_the_row_after_scrolling_and_notifies_only_on_row_changes() {
        let commits = test_history();
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        let row_height = px(36.0);
        let column_widths = DEFAULT_COLUMN_WIDTHS;
        let rem_size = px(16.0);
        let position = point(px(120.0), px(60.0));
        let mut hover = CommitGraphHover::default();

        assert!(hover.update_position(
            Some(position),
            &commits,
            0,
            viewport,
            0.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, 0, viewport, 0.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[0].oid,
                index: 0,
            })
        );
        assert!(!hover.update_position(
            Some(point(px(220.0), px(70.0))),
            &commits,
            0,
            viewport,
            0.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, 0, viewport, 36.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[1].oid,
                index: 1,
            })
        );
        assert!(!hover.update_position(
            Some(point(px(220.0), px(70.0))),
            &commits,
            0,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert!(hover.update_position(
            Some(point(px(220.0), px(100.0))),
            &commits,
            0,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert_eq!(
            hover.hovered_commit(&commits, 0, viewport, 36.0, row_height),
            Some(HoveredCommit {
                oid: commits.commits[2].oid,
                index: 2,
            })
        );
        assert!(hover.update_position(
            None,
            &commits,
            0,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
        assert!(!hover.update_position(
            None,
            &commits,
            0,
            viewport,
            36.0,
            row_height,
            column_widths,
            rem_size,
        ));
    }

    #[test]
    fn hover_notifies_when_moving_between_tooltip_columns() {
        let mut commits = test_history();
        commits.commits[0].refs.push("refs/heads/main".into());
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let rem_size = px(16.0);
        let mut hover = CommitGraphHover::default();

        assert!(hover.update_position(
            Some(point(px(120.0), px(60.0))),
            &commits,
            0,
            viewport,
            0.0,
            px(36.0),
            DEFAULT_COLUMN_WIDTHS,
            rem_size,
        ));
        assert!(hover.update_position(
            Some(point(px(430.0), px(60.0))),
            &commits,
            0,
            viewport,
            0.0,
            px(36.0),
            widths,
            rem_size,
        ));
        assert_eq!(
            hover
                .tooltip_target(&commits, 0, viewport, 0.0, px(36.0), widths, rem_size)
                .map(|target| target.column),
            Some(CommitGraphTooltipColumn::Subject)
        );
    }

    #[test]
    fn tooltip_targets_all_five_text_columns_and_follow_scrolling() {
        let mut commits = test_history();
        commits.commits[0]
            .refs
            .push("refs/heads/very-long-branch-name".into());
        commits.commits[1].refs.push("refs/tags/v1.0.0".into());
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(888.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let columns = [
            (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
            (
                CommitGraphTooltipColumn::Subject,
                CommitGraphColumn::Description,
            ),
            (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
            (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
            (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
        ];
        let row_height = px(36.0);
        let rem_size = px(16.0);

        for (tooltip_column, _) in columns {
            let bounds = tooltip_target_bounds(
                viewport,
                1,
                row_height,
                widths,
                tooltip_column,
                px(36.0),
                rem_size,
            );
            let position = point(bounds.center().x, viewport.top() + row_height / 2.0);
            let target = tooltip_target_at_position(
                &commits, 0, position, viewport, 36.0, row_height, widths, rem_size,
            );
            assert_eq!(
                target,
                Some(CommitGraphTooltipTarget {
                    commit: HoveredCommit {
                        oid: commits.commits[1].oid,
                        index: 1,
                    },
                    visual_index: 1,
                    column: tooltip_column,
                }),
                "{tooltip_column:?}"
            );
            assert_eq!(bounds.top(), viewport.top());
            assert_eq!(bounds.bottom(), viewport.top() + row_height);
        }
        assert_eq!(
            tooltip_target_at_position(
                &commits,
                0,
                point(px(300.0), px(60.0)),
                viewport,
                0.0,
                row_height,
                widths,
                rem_size,
            ),
            None
        );
        assert_eq!(
            tooltip_target_at_position(
                &commits,
                0,
                point(px(120.0), px(60.0)),
                viewport,
                72.0,
                row_height,
                widths,
                rem_size,
            ),
            None
        );
    }

    #[test]
    fn author_is_left_aligned_and_commit_text_and_header_share_the_right_inset() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let rem_size = px(20.0);
        let inset = refs_inset(rem_size);
        let author_left = column_text_left(viewport, widths, CommitGraphColumn::Author);
        let commit_left = column_text_left(viewport, widths, CommitGraphColumn::Commit);
        let table_right = table_right_from_widths(widths);
        let commit_width = column_text_width(widths, CommitGraphColumn::Commit, rem_size);

        assert_eq!(author_left, px(824.0));
        assert_eq!(commit_left, px(936.0));
        assert_eq!(table_right, px(888.0));
        assert_eq!(commit_width, px(52.0) - inset);
        assert_eq!(
            commit_left + commit_width,
            viewport.left() + table_right - inset
        );
        assert_eq!(
            tooltip_target_bounds(
                viewport,
                0,
                px(36.0),
                widths,
                CommitGraphTooltipColumn::Author,
                px(0.0),
                rem_size,
            )
            .left(),
            author_left
        );
        assert_eq!(
            tooltip_target_bounds(
                viewport,
                0,
                px(36.0),
                widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                rem_size,
            )
            .right(),
            viewport.left() + table_right - inset
        );
    }

    #[test]
    fn five_tooltip_columns_share_the_paint_budget_and_apply_ref_padding_once() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        for rem_size in [px(12.0), px(16.0), px(20.0)] {
            for column in [
                CommitGraphTooltipColumn::Ref,
                CommitGraphTooltipColumn::Subject,
                CommitGraphTooltipColumn::Date,
                CommitGraphTooltipColumn::Author,
                CommitGraphTooltipColumn::Commit,
            ] {
                let graph_column = match column {
                    CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
                    CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
                    CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
                    CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
                    CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
                };
                let text_width = column_text_width(widths, graph_column, rem_size);
                let trigger = tooltip_target_bounds(
                    viewport,
                    2,
                    px(40.0),
                    widths,
                    column,
                    px(76.0),
                    rem_size,
                );
                if column == CommitGraphTooltipColumn::Ref {
                    assert_eq!(
                        trigger.left(),
                        column_text_left(viewport, widths, graph_column) + refs_inset(rem_size)
                    );
                    assert_eq!(
                        trigger.size.width,
                        text_width + px(TAG_HORIZONTAL_PADDING * 2.0)
                    );
                    assert_eq!(
                        trigger.right() + px(COLUMN_GAP),
                        column_text_left(viewport, widths, graph_column)
                            + px(widths[graph_column.index()])
                    );
                } else {
                    assert_eq!(
                        trigger.left(),
                        column_text_left(viewport, widths, graph_column)
                    );
                    assert_eq!(trigger.size.width, text_width);
                }
                assert_eq!(trigger.top(), viewport.top() + px(4.0));
                assert_eq!(trigger.size.height, px(40.0));
            }
        }
    }

    #[test]
    fn fixed_canvas_row_geometry_keeps_first_and_last_rows_at_large_offsets() {
        let viewport = Bounds::new(point(px(40.0), px(80.0)), size(px(600.0), px(108.0)));
        let row_height = px(36.0);
        for offset in [px(0.0), px(54.0), px(108.0), px(1000.0), px(2772.0)] {
            let visible = visible_row_range(offset, viewport.size.height, row_height, 80);
            assert!(!visible.is_empty());
            let first = history_row_bounds(viewport, visible.start, row_height, offset);
            let last = history_row_bounds(viewport, visible.end - 1, row_height, offset);
            assert!(first.top() < viewport.bottom());
            assert!(last.bottom() > viewport.top());
            assert_eq!(first.origin.x, viewport.left());
            assert_eq!(first.size, size(viewport.size.width, row_height));
            assert_eq!(
                last.origin.y - first.origin.y,
                row_height * (visible.end - visible.start - 1) as f32
            );
        }
        let bottom = history_row_bounds(viewport, 79, row_height, px(2772.0));
        assert_eq!(bottom.bottom(), viewport.bottom());
    }

    #[test]
    fn display_subject_removes_comparison_prefixes() {
        for prefix in ["A: ", "B: ", "[A] ", "[B] "] {
            assert_eq!(display_subject(&format!("{prefix}完整信息")), "完整信息");
        }
        assert_eq!(display_subject("完整信息"), "完整信息");
    }

    #[gpui_kit::test]
    fn text_fitting_uses_shaped_candidates_for_chinese_english_and_mixed_text(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let font_size = px(14.0);
            for text in [
                "中文提交信息需要保持一致",
                "English commit messages use the same threshold",
                "中英混合 commit message 应该同步省略",
                "office ﬁ ligature 中文 👩‍💻 cafe\u{301}",
            ] {
                let full = shape_text(window, text, font_size);
                let exact = fit_text(
                    text,
                    full.width,
                    font_size,
                    ThemeColor::default().foreground,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                );
                assert!(!exact.truncated, "{text:?}");
                assert_eq!(exact.line.text, text);

                let max_width = full.width * 0.6;
                let fitted = fit_text(
                    text,
                    max_width,
                    font_size,
                    ThemeColor::default().foreground,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                );
                assert!(fitted.truncated, "{text:?}");
                assert!(fitted.line.width <= max_width, "{text:?}");
                assert_ne!(fitted.line.text, text, "{text:?}");
                assert!(fitted.line.text.ends_with('…'), "{text:?}");
            }
        });
    }

    #[gpui_kit::test]
    fn text_fitting_handles_exact_fit_just_overflow_and_cells_narrower_than_ellipsis(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let font_size = px(14.0);
            let text = "刚好放下的提交信息";
            let color = ThemeColor::default().foreground;
            let full = shape_text(window, text, font_size);
            let exact = fit_text(
                text,
                full.width,
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(!exact.truncated);
            assert_eq!(exact.line.text, text);

            let just_overflow = fit_text(
                text,
                full.width - px(0.01),
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(just_overflow.truncated);
            assert!(just_overflow.line.width <= full.width - px(0.01));
            assert_ne!(just_overflow.line.text, text);
            assert!(just_overflow.line.text.ends_with('…'));

            let ellipsis_width = shape_text(window, "…", font_size).width;
            let too_narrow = fit_text(
                text,
                ellipsis_width - px(0.01),
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(too_narrow.truncated);
            assert!(too_narrow.line.text.is_empty());
            assert_eq!(too_narrow.line.width, px(0.0));
            assert_eq!(too_narrow.tooltip_text(), Some(text));
            assert_eq!(
                fit_text(
                    text,
                    px(0.0),
                    font_size,
                    color,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                )
                .tooltip_text(),
                None
            );
            assert_eq!(exact.tooltip_text(), None);

            let ellipsis_only = fit_text(
                text,
                ellipsis_width,
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(ellipsis_only.truncated);
            assert_eq!(ellipsis_only.line.text, "…");
        });
    }

    #[gpui_kit::test]
    fn text_fitting_tracks_column_width_and_window_rem_size_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let text = "Column width changes must move the truncation boundary";
            let font_size = px(14.0);
            let color = ThemeColor::default().foreground;
            let cell_widths = [60.0, 120.0, 240.0];
            let widths: Vec<_> = cell_widths
                .iter()
                .map(|width| {
                    fit_text(
                        text,
                        column_text_width(
                            [176.0, 120.0, *width, 80.0, 100.0, 52.0],
                            CommitGraphColumn::Description,
                            px(16.0),
                        ),
                        font_size,
                        color,
                        gpui_kit::FontWeight::MEDIUM,
                        window,
                    )
                })
                .collect();
            for (fitted, width) in widths.iter().zip(cell_widths) {
                assert!(fitted.line.width <= px(width));
            }
            assert!(widths[0].line.text.chars().count() <= widths[1].line.text.chars().count());
            assert!(widths[1].line.text.chars().count() <= widths[2].line.text.chars().count());

            window.set_rem_size(px(12.0));
            let small_rem = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Commit,
                window.rem_size(),
            );
            let small_ref = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Ref,
                window.rem_size(),
            );
            window.set_rem_size(px(20.0));
            let large_rem = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Commit,
                window.rem_size(),
            );
            let large_ref = column_text_width(
                [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
                CommitGraphColumn::Ref,
                window.rem_size(),
            );
            assert_eq!(small_rem, px(43.0));
            assert_eq!(large_rem, px(37.0));
            assert_eq!(small_ref, px(143.0));
            assert_eq!(large_ref, px(137.0));
        });
    }

    #[gpui_kit::test]
    fn prepared_text_and_utf8_prefix_fallback_keep_all_five_column_budgets(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let commit = graph_history(1).commits[0].clone();
            let columns = [
                (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
                (
                    CommitGraphTooltipColumn::Subject,
                    CommitGraphColumn::Description,
                ),
                (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
                (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
                (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
            ];
            for rem_size in [px(12.0), px(20.0)] {
                window.set_rem_size(rem_size);
                let widths = [48.0, 120.0, 32.0, 32.0, 32.0, 32.0];
                let metadata = RefSlotMetadata::default();
                let prepared = fitted_commit_text(
                    &commit,
                    &metadata,
                    widths,
                    rem_size,
                    ThemeColor::default().foreground,
                    ThemeColor::default(),
                    false,
                    false,
                    1.0,
                    false,
                    false,
                    "",
                    window,
                );
                let ref_slot = prepared.refs.as_ref().unwrap();
                let expected_ref = column_text_width(widths, CommitGraphColumn::Ref, rem_size);
                assert_eq!(ref_slot.outer_max_width, expected_ref);
                assert!(ref_slot.total_inner_width <= expected_ref);
                assert!(ref_slot.label.line.width <= expected_ref);
                assert!(ref_slot.label.truncated);
                assert_eq!(
                    prepared.tooltip_text(CommitGraphTooltipColumn::Ref),
                    Some(commit.refs[0].as_str())
                );
                for (tooltip_column, graph_column) in &columns[1..] {
                    let fitted = match tooltip_column {
                        CommitGraphTooltipColumn::Subject => &prepared.subject,
                        CommitGraphTooltipColumn::Date => &prepared.date,
                        CommitGraphTooltipColumn::Author => &prepared.author,
                        CommitGraphTooltipColumn::Commit => &prepared.commit,
                        CommitGraphTooltipColumn::Ref => unreachable!(),
                    };
                    let expected = column_text_width(widths, *graph_column, rem_size);
                    assert_eq!(fitted.max_width, expected, "{tooltip_column:?}");
                    assert!(fitted.line.width <= expected, "{tooltip_column:?}");
                    assert!(fitted.truncated, "{tooltip_column:?}");
                    assert_eq!(fitted.tooltip_text(), Some(fitted.text.as_str()));
                }
            }

            let run = TextRun {
                len: "中英混合 👩‍💻 café".len(),
                font: gpui_kit::Font {
                    weight: gpui_kit::FontWeight::MEDIUM,
                    ..Default::default()
                },
                color: ThemeColor::default().foreground,
                ..Default::default()
            };
            let max_width = shape_text(window, "中…", px(14.0)).width;
            let prefix = fit_utf8_prefix("中英混合 👩‍💻 café", max_width, px(14.0), &run, window);
            if let Some(line) = prefix {
                assert!(line.width <= max_width);
                assert!(line.text.ends_with('…'));
            }
            assert!(
                fit_utf8_prefix(
                    "中英混合 👩‍💻 café",
                    shape_text(window, "…", px(14.0)).width - px(0.01),
                    px(14.0),
                    &run,
                    window,
                )
                .is_none()
            );
        });
    }

    #[test]
    fn visible_rows_include_partial_edges_and_clamp_to_history() {
        let viewport_height = px(72.0);
        let row_height = px(36.0);

        assert_eq!(
            visible_row_range(px(0.0), viewport_height, row_height, 4),
            0..2
        );
        assert_eq!(
            visible_row_range(px(18.0), viewport_height, row_height, 4),
            0..3
        );
        assert_eq!(
            visible_row_range(px(72.0), viewport_height, row_height, 4),
            2..4
        );
        assert_eq!(
            visible_row_range(px(144.0), viewport_height, row_height, 4),
            4..4
        );
        assert_eq!(
            visible_row_range(px(-18.0), viewport_height, row_height, 4),
            0..2
        );
        assert_eq!(visible_row_range(px(0.0), px(0.0), row_height, 4), 0..0);
        assert_eq!(
            visible_row_range(px(0.0), viewport_height, px(0.0), 4),
            0..0
        );
        assert_eq!(
            visible_row_range(px(0.0), viewport_height, row_height, 0),
            0..0
        );
    }

    #[test]
    fn horizontal_scroll_indicator_stays_inside_the_graph_viewport() {
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(120.0), px(-40.0)),
            (px(0.0), px(120.0))
        );
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(0.0)),
            (px(0.0), px(60.0))
        );
        assert_eq!(
            horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(-120.0)),
            (px(60.0), px(60.0))
        );
    }

    #[test]
    fn graph_scrolling_matches_the_vertical_owner_direction_and_clamps() {
        assert_eq!(
            scrolled_graph_offset(px(-40.0), px(15.0), px(100.0)),
            px(-25.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-40.0), px(-80.0), px(100.0)),
            px(-100.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-10.0), px(30.0), px(100.0)),
            px(0.0)
        );
        assert_eq!(
            scrolled_graph_offset(px(-10.0), px(-30.0), px(0.0)),
            px(0.0)
        );
    }

    #[gpui_kit::test]
    fn fixed_canvas_paints_visible_rows_once_at_top_middle_bottom_and_beyond_a_viewport(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport, table_width) = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let widths = resolved_column_widths(
                app.commit_graph_column_widths,
                available_table_width(f32::from(viewport.size.width)),
            );
            (
                px(app.commit_graph_row_height),
                viewport,
                table_right_from_widths(widths),
            )
        });
        let max_offset = row_height * 80.0 - viewport.size.height;
        assert!(max_offset > viewport.size.height * 2.0);
        let offsets = [
            px(0.0),
            max_offset / 2.0,
            max_offset,
            viewport.size.height * 1.5 + row_height / 2.0,
        ];

        for offset in offsets {
            app.update(cx, |app, cx| {
                app.commit_graph_scroll.set_offset(point(px(0.0), -offset));
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                let canvas = window.find("commit-history-canvas").bounds();
                let scroll = window.find("commit-history-scroll").bounds();
                let content = window.find("commit-history-content").bounds();
                assert_eq!(canvas, scroll);
                assert_eq!(content.origin.y, scroll.origin.y - offset);
                assert_eq!(content.size.height, row_height * 80.0);
                let visible = visible_row_range(offset, canvas.size.height, row_height, 80);
                let expected: Vec<_> = visible
                    .clone()
                    .map(|index| {
                        history_row_bounds(canvas, index, row_height, offset)
                            .origin
                            .y
                            + px(1.0)
                    })
                    .collect();
                let scale = window.scale_factor();
                let near = |actual: gpui_kit::ScaledPixels, expected: gpui_kit::Pixels| {
                    (actual.as_f32() - f32::from(expected) * scale).abs() < 0.01
                };
                let row_quads: Vec<_> = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        near(quad.bounds.origin.x, canvas.left() + px(4.0))
                            && near(quad.bounds.size.height, row_height - px(2.0))
                            && quad.content_mask.bounds.size.width.as_f32()
                                > quad.bounds.size.width.as_f32() / 2.0
                            && quad.content_mask.bounds.size.height.as_f32() > 2.0
                    })
                    .collect();
                assert_eq!(row_quads.len(), expected.len(), "offset {offset:?}");
                for (quad, expected_y) in row_quads.iter().zip(expected) {
                    assert!(near(quad.bounds.origin.y, expected_y));
                    assert!(near(quad.bounds.size.width, table_width - px(8.0)));
                    assert!(
                        quad.content_mask.bounds.size.width.as_f32() > 0.0
                            && quad.content_mask.bounds.size.height.as_f32() > 0.0
                    );
                }
                assert!(
                    row_quads
                        .iter()
                        .all(|quad| quad.content_mask.bounds.size.width.as_f32() > 0.0)
                );
            });
        }
    }

    #[gpui_kit::test]
    fn fixed_canvas_keeps_click_hover_wheel_and_context_menu_on_the_scroll_owner(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                point(px(20.0), row_height / 2.0),
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );

        cx.update(|window, cx| window.hover("commit-history-scroll", cx));
        let hovered_index = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let offset = f32::from((-app.commit_graph_scroll.offset().y).max(px(0.0)));
            commit_at_position(
                viewport.center(),
                viewport,
                offset,
                px(app.commit_graph_row_height),
                80,
            )
            .expect("viewport center is over a commit")
        });
        let hover_y = viewport.top() + row_height * hovered_index as f32
            - px(f32::from(
                (-cx.read(|cx| app.read(cx).commit_graph_scroll.offset().y)).max(px(0.0)),
            ))
            + px(1.0);
        let hover_color = cx.read(|cx| cx.theme().colors.list_hover.opacity(0.45));
        assert!(cx.update(|window, _| {
            let scale = window.scale_factor();
            window.painted_quads().into_iter().any(|quad| {
                (quad.bounds.origin.y.as_f32() - f32::from(hover_y) * scale).abs() < 0.01
                    && quad.background == fill(window.bounds(), hover_color).background
            })
        }));

        cx.update(|window, cx| {
            window.scroll(
                "commit-history-scroll",
                gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
                cx,
            );
        });
        assert_eq!(
            cx.read(|cx| app.read(cx).commit_graph_scroll.offset().y),
            -row_height
        );
        assert_eq!(
            cx.update(|window, _| {
                (
                    window.find("commit-history-canvas").bounds(),
                    window.find("commit-history-scroll").bounds(),
                )
            }),
            (viewport, viewport)
        );
        cx.update(|window, cx| {
            window.click_with_options(
                "commit-history-scroll",
                gpui_kit::test::ClickOptions::new()
                    .with_offset(point(px(20.0), row_height * 1.5))
                    .with_button(gpui_kit::MouseButton::Right),
                cx,
            );
        });
        assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_trigger_tracks_its_row_and_disappears_when_text_fits(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
            cx.notify();
        });
        cx.run_until_parked();
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
        let subject_offset = point(
            column_text_left(viewport, widths, CommitGraphColumn::Description) - viewport.left()
                + px(10.0),
            row_height / 2.0,
        );
        let first_id = concat!(
            "commit-graph-text-tooltip:1:",
            "[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]",
            ":subject"
        );
        cx.update(|window, cx| {
            window.click_at("commit-history-scroll", subject_offset, cx);
        });
        let first_bounds = cx.update(|window, _| window.find(first_id).bounds());
        assert_eq!(
            first_bounds,
            tooltip_target_bounds(
                viewport,
                0,
                row_height,
                widths,
                CommitGraphTooltipColumn::Subject,
                px(0.0),
                px(16.0),
            )
        );
        assert_tooltip_popup_uses_trigger_bounds(cx, first_bounds);

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: first_bounds.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: first_bounds.center(),
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        let second_id = concat!(
            "commit-graph-text-tooltip:1:",
            "[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]",
            ":subject"
        );
        let second_bounds = cx.update(|window, _| window.find(second_id).bounds());
        assert_eq!(
            second_bounds,
            tooltip_target_bounds(
                viewport,
                1,
                row_height,
                widths,
                CommitGraphTooltipColumn::Subject,
                row_height,
                px(16.0),
            )
        );
        assert_tooltip_popup_uses_trigger_bounds(cx, second_bounds);

        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = [176.0, 120.0, 2000.0, 80.0, 100.0, 52.0];
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                point(px(330.0), row_height / 2.0),
                cx,
            );
        });
        assert!(cx.update(|window, _| window.try_find(second_id).is_none()));
        assert!(
            cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none())
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltips_anchor_all_five_columns_to_their_trigger_bounds(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();
        let rem_size = cx.update(|window, _| window.rem_size());
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let columns = [
            CommitGraphTooltipColumn::Ref,
            CommitGraphTooltipColumn::Subject,
            CommitGraphTooltipColumn::Date,
            CommitGraphTooltipColumn::Author,
            CommitGraphTooltipColumn::Commit,
        ];

        for column in columns {
            let expected =
                tooltip_target_bounds(viewport, 0, row_height, widths, column, px(0.0), rem_size);
            move_graph_pointer(cx, expected.center());
            let trigger =
                cx.update(|window, _| window.find(graph_tooltip_trigger_id(0, column)).bounds());
            assert_eq!(trigger, expected, "{column:?}");
            let popup = assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
            assert!(popup.size.width <= viewport.size.width - rems(2.0).to_pixels(rem_size));
        }

        let commit_bounds = tooltip_target_bounds(
            viewport,
            0,
            row_height,
            widths,
            CommitGraphTooltipColumn::Commit,
            px(0.0),
            rem_size,
        );
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                commit_bounds.center() - viewport.origin,
                cx,
            );
        });
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([0; 20])
        );
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_is_height_constrained_and_scrollable_in_a_small_viewport(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let window_handle = cx.windows()[0];
        cx.simulate_window_resize(window_handle, size(px(960.0), px(320.0)));
        cx.run_until_parked();

        let subject = format!(
            "{} complete-subject-tail",
            "Long tooltip subject that must remain complete ".repeat(400)
        );
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            let tab = app
                .active_tab()
                .expect("graph test has an active repository");
            tab.update(cx, |tab, cx| {
                let mut history = (**tab.history().expect("graph history is loaded")).clone();
                history.commits[0].subject = subject.clone();
                let layout = (**tab.graph_layout().expect("graph layout is loaded")).clone();
                tab.apply_history(history, layout);
                cx.notify();
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let (rem_size, window_viewport_height) =
            cx.update(|window, _| (window.rem_size(), window.viewport_size().height));
        let trigger = tooltip_target_bounds(
            viewport,
            0,
            row_height,
            widths,
            CommitGraphTooltipColumn::Subject,
            px(0.0),
            rem_size,
        );
        move_graph_pointer(cx, trigger.center());

        let (popup, content, label) = cx.update(|window, _| {
            (
                window.find("commit-graph-text-tooltip-popup").bounds(),
                window.find("commit-graph-text-tooltip-content").bounds(),
                window
                    .find("commit-graph-text-tooltip-popup")
                    .label()
                    .map(str::to_owned),
            )
        });
        assert_eq!(label.as_deref(), Some(subject.as_str()));
        let gutter = rems(1.0).to_pixels(rem_size);
        let max_height = px((f32::from(viewport.size.height)
            .min(f32::from(window_viewport_height))
            - f32::from(gutter) * 2.0)
            .max(0.0));
        assert!(popup.size.height <= max_height);
        assert!(content.size.height > popup.size.height);
        assert_tooltip_popup_uses_trigger_bounds(cx, trigger);

        // Scroll where the popup extends past the graph body, so only the tooltip consumes it.
        let scroll_position = point(popup.right() - px(4.0), popup.center().y);
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: scroll_position,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseMoveEvent {
                    position: trigger.center(),
                    pressed_button: None,
                    modifiers: window.modifiers(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        let (scrolled_popup, scrolled_content, scrolled_label) = cx.update(|window, _| {
            (
                window.find("commit-graph-text-tooltip-popup").bounds(),
                window.find("commit-graph-text-tooltip-content").bounds(),
                window
                    .find("commit-graph-text-tooltip-popup")
                    .label()
                    .map(str::to_owned),
            )
        });
        assert_eq!(scrolled_popup, popup);
        assert!(scrolled_content.top() < content.top());
        assert!(scrolled_content.bottom() > scrolled_popup.bottom());
        assert_eq!(scrolled_label.as_deref(), Some(subject.as_str()));
        assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
    }

    #[gpui_kit::test]
    fn overflowing_tooltip_anchor_tracks_column_width_rem_and_hover_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();
        let rem_size = cx.update(|window, _| window.rem_size());
        let (row_height, viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let pointer = point(
            column_text_left(viewport, widths, CommitGraphColumn::Commit) + px(10.0),
            viewport.center().y,
        );
        let index = commit_at_position(pointer, viewport, 0.0, row_height, 80).unwrap();
        move_graph_pointer(cx, pointer);
        let first_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_tooltip_popup_uses_trigger_bounds(cx, first_trigger);

        let expanded_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = expanded_widths;
            cx.notify();
        });
        cx.run_until_parked();
        let expanded_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_eq!(
            expanded_trigger,
            tooltip_target_bounds(
                viewport,
                index,
                row_height,
                expanded_widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                rem_size,
            )
        );
        assert_ne!(expanded_trigger.size.width, first_trigger.size.width);
        assert_tooltip_popup_uses_trigger_bounds(cx, expanded_trigger);

        cx.update(|window, cx| {
            window.set_rem_size(px(20.0));
            window.render_frame(cx);
        });
        cx.run_until_parked();
        let new_rem_size = cx.update(|window, _| window.rem_size());
        let (new_row_height, new_viewport) = cx.read(|cx| {
            let app = app.read(cx);
            (
                px(app.commit_graph_row_height),
                app.commit_graph_scroll.bounds(),
            )
        });
        let new_pointer = point(
            column_text_left(new_viewport, expanded_widths, CommitGraphColumn::Commit) + px(10.0),
            pointer.y,
        );
        let new_index = commit_at_position(new_pointer, new_viewport, 0.0, new_row_height, 80)
            .expect("pointer remains over the commit graph after rem changes");
        move_graph_pointer(cx, new_pointer);
        let rem_trigger = cx.update(|window, _| {
            window
                .find(graph_tooltip_trigger_id(
                    new_index,
                    CommitGraphTooltipColumn::Commit,
                ))
                .bounds()
        });
        assert_eq!(
            rem_trigger,
            tooltip_target_bounds(
                new_viewport,
                new_index,
                new_row_height,
                expanded_widths,
                CommitGraphTooltipColumn::Commit,
                px(0.0),
                new_rem_size,
            )
        );
        assert_ne!(rem_trigger.size.height, expanded_trigger.size.height);
        assert_tooltip_popup_uses_trigger_bounds(cx, rem_trigger);

        cx.update(|window, cx| window.hover("commit-graph-column-header", cx));
        cx.run_until_parked();
        assert!(
            cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none())
        );
    }

    #[test]
    fn graph_bottom_keeps_the_last_row_flush_with_the_viewport() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(100.0)));
        let row_height = px(36.0);
        let content_height = row_height * 4.0;
        let max_offset = content_height - viewport.size.height;
        let offset = scrolled_graph_offset(px(0.0), px(-1000.0), max_offset);
        assert_eq!(offset, px(-44.0));
        assert_eq!(
            visible_row_range(-offset, viewport.size.height, row_height, 4),
            1..4
        );

        let last_row = history_row_bounds(viewport, 3, row_height, -offset);
        assert_eq!(last_row.bottom(), viewport.bottom());
        let first_row = history_row_bounds(viewport, 1, row_height, -offset);
        assert_eq!(first_row.top(), viewport.top() - px(8.0));
    }

    #[test]
    fn comparison_prefixes_are_not_part_of_the_description() {
        assert_eq!(display_subject("A: first side"), "first side");
        assert_eq!(display_subject("B: second side"), "second side");
        assert_eq!(display_subject("[A] first side"), "first side");
        assert_eq!(display_subject("Add graph lanes"), "Add graph lanes");
        assert_eq!(
            display_subject("A legitimate subject"),
            "A legitimate subject"
        );
    }

    #[test]
    fn table_geometry_fills_the_viewport_without_reserving_an_overlay_scrollbar() {
        let viewport_width = 1000.0;
        let widths =
            resolved_column_widths(DEFAULT_COLUMN_WIDTHS, available_table_width(viewport_width));
        let table_right = table_right_from_widths(widths);

        assert_eq!(widths.iter().sum::<f32>(), 940.0);
        assert_eq!(f32::from(table_right), viewport_width);
    }

    #[test]
    fn partial_first_row_graph_mask_is_clipped_to_the_body_viewport() {
        let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
        let row = Bounds::new(point(px(100.0), px(32.0)), size(px(400.0), px(36.0)));
        let mask = graph_row_mask(viewport, row, px(288.0), px(120.0));

        assert_eq!(
            mask.bounds,
            Bounds::new(point(px(288.0), px(50.0)), size(px(120.0), px(18.0)))
        );
    }

    #[test]
    fn automatic_description_recomputes_with_the_available_width() {
        let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 1000.0);
        assert_eq!(widths[CommitGraphColumn::Description.index()], 332.0);
        assert_eq!(widths.iter().sum::<f32>(), 1000.0);

        let shrunk = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 800.0);
        assert_eq!(shrunk[CommitGraphColumn::Description.index()], 132.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 800.0);
    }

    #[test]
    fn manual_description_keeps_its_width_until_the_table_must_shrink() {
        let manual = [176.0, 120.0, 500.0, 80.0, 100.0, 52.0];
        assert_eq!(resolved_column_widths(manual, 1100.0), manual);

        let shrunk = resolved_column_widths(manual, 800.0);
        assert_eq!(shrunk[CommitGraphColumn::Description.index()], 272.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 800.0);
    }

    #[test]
    fn narrow_viewports_keep_minimum_widths_and_overflow() {
        let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 400.0);
        assert_eq!(widths[CommitGraphColumn::Description.index()], 120.0);
        assert_eq!(
            widths.iter().sum::<f32>() + COLUMN_GAP * COLUMN_GAP_COUNT as f32,
            848.0
        );
        assert_eq!(resolved_column_widths(widths, f32::NEG_INFINITY), widths);
    }

    #[test]
    fn resizing_a_column_preserves_the_automatic_description_marker() {
        for column in [CommitGraphColumn::Ref, CommitGraphColumn::Graph] {
            let resized = resize_column_widths(DEFAULT_COLUMN_WIDTHS, column, 40.0, 900.0);
            assert_eq!(
                resized[column.index()],
                DEFAULT_COLUMN_WIDTHS[column.index()] + 40.0
            );
            assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
            assert_eq!(
                resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
                900.0
            );
        }
    }

    #[test]
    fn resetting_a_column_preserves_the_automatic_description_marker() {
        let resized =
            resize_column_widths(DEFAULT_COLUMN_WIDTHS, CommitGraphColumn::Ref, 40.0, 900.0);
        let reset = reset_column_widths(resized, CommitGraphColumn::Ref, 900.0);
        assert_eq!(reset, DEFAULT_COLUMN_WIDTHS);
        assert_eq!(
            resolved_column_widths(reset, 900.0).iter().sum::<f32>(),
            900.0
        );
    }

    #[test]
    fn refs_header_and_tags_share_the_same_rem_inset() {
        for rem_size in [16.0, 20.0] {
            let inset = refs_inset(px(rem_size));
            assert_eq!(inset, px(rem_size * 0.75));
            assert_eq!(rems(REFS_INSET_REMS).to_pixels(px(rem_size)), inset);
        }
    }

    #[gpui_kit::test]
    fn narrow_commit_header_stays_inside_the_body_text_inset(cx: &mut gpui_kit::TestAppContext) {
        let (app, cx) = mount_graph(cx);
        let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
        app.update(cx, |app, cx| {
            app.commit_graph_column_widths = widths;
            cx.notify();
        });
        cx.run_until_parked();

        for rem_size in [px(16.0), px(20.0)] {
            cx.update(|window, cx| {
                window.set_rem_size(rem_size);
                window.render_frame(cx);
            });
            cx.run_until_parked();
            let (header, label, actual_rem) = cx.update(|window, _| {
                (
                    window.find("commit-graph-column-header").bounds(),
                    window.find("commit-graph-commit-header-label").bounds(),
                    window.rem_size(),
                )
            });
            assert_eq!(actual_rem, rem_size);
            assert_eq!(
                label.size.width,
                column_text_width(widths, CommitGraphColumn::Commit, actual_rem)
            );
            assert_eq!(
                label.right(),
                header.left() + table_right_from_widths(widths) - refs_inset(actual_rem)
            );
        }
    }

    #[gpui_kit::test]
    fn graph_lanes_stay_inside_the_body_and_never_repaint_the_column_header(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        let (row_height, viewport, graph_offset, graph_width) = cx.read(|cx| {
            let app = app.read(cx);
            let viewport = app.commit_graph_scroll.bounds();
            let widths = resolved_column_widths(
                app.commit_graph_column_widths,
                available_table_width(f32::from(viewport.size.width)),
            );
            (
                px(app.commit_graph_row_height),
                viewport,
                px(widths[CommitGraphColumn::Ref.index()] + COLUMN_GAP),
                px(widths[CommitGraphColumn::Graph.index()]),
            )
        });
        let max_offset = row_height * 80.0 - viewport.size.height;
        let mut header_quads: Option<Vec<_>> = None;

        for offset in [px(0.0), row_height / 2.0, max_offset] {
            app.update(cx, |app, cx| {
                app.commit_graph_scroll.set_offset(point(px(0.0), -offset));
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                let header = window.find("commit-graph-column-header").bounds();
                let body = window.find("commit-graph-body").bounds();
                let canvas = window.find("commit-history-canvas").bounds();
                assert!(window.try_find("commit-graph-header-lanes").is_none());
                assert_eq!(header.bottom(), body.top());
                assert_eq!(canvas, body);
                assert_eq!(canvas, window.find("commit-history-scroll").bounds());

                let quads = window.painted_quads();
                let scale = window.scale_factor();
                let to_pixels = |bounds: Bounds<gpui_kit::ScaledPixels>| {
                    Bounds::new(
                        point(
                            px(bounds.origin.x.as_f32() / scale),
                            px(bounds.origin.y.as_f32() / scale),
                        ),
                        size(
                            px(bounds.size.width.as_f32() / scale),
                            px(bounds.size.height.as_f32() / scale),
                        ),
                    )
                };
                let current_header_quads: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        let overlap = header.intersect(&to_pixels(quad.content_mask.bounds));
                        overlap.size.width > px(0.0) && overlap.size.height > px(0.0)
                    })
                    .map(|quad| (quad.bounds, quad.background))
                    .collect();
                if let Some(expected) = &header_quads {
                    assert_eq!(&current_header_quads, expected, "offset {offset:?}");
                } else {
                    header_quads = Some(current_header_quads);
                }

                let graph_left = canvas.left() + graph_offset;
                let graph_cell = Bounds::new(
                    point(graph_left, canvas.top()),
                    size(graph_width, canvas.size.height),
                );
                let lane_quads: Vec<_> = quads
                    .iter()
                    .filter(|quad| {
                        let mask = to_pixels(quad.content_mask.bounds);
                        mask.size.width <= graph_width && graph_cell.intersect(&mask) == mask
                    })
                    .collect();
                assert!(!lane_quads.is_empty(), "offset {offset:?}");
                for quad in lane_quads {
                    let mask = to_pixels(quad.content_mask.bounds);
                    assert_eq!(canvas.intersect(&mask), mask, "offset {offset:?}");
                    let header_overlap = header.intersect(&mask);
                    assert!(
                        header_overlap.size.width == px(0.0)
                            || header_overlap.size.height == px(0.0),
                        "offset {offset:?}"
                    );
                }
            });
        }
    }

    #[test]
    fn resizing_handles_viewports_smaller_than_the_minimum_table_width() {
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];

        for available_width in [f32::NEG_INFINITY, -100.0, 0.0, 400.0] {
            for delta in [-1000.0, 1000.0] {
                let resized =
                    resize_column_widths(widths, CommitGraphColumn::Commit, delta, available_width);
                assert_eq!(
                    resized[CommitGraphColumn::Commit.index()],
                    CommitGraphColumn::Commit.min_width()
                );
                assert_eq!(
                    resized[..CommitGraphColumn::Commit.index()],
                    [176.0, 120.0, 120.0, 80.0, 100.0]
                );
            }
        }
    }

    #[test]
    fn resizing_the_last_column_respects_both_viewport_and_column_limits() {
        let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
        let expanded = resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 900.0);
        let viewport_limited =
            resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 880.0);
        let shrunk = resize_column_widths(widths, CommitGraphColumn::Commit, -1000.0, 900.0);

        assert_eq!(expanded[CommitGraphColumn::Commit.index()], 120.0);
        assert_eq!(expanded.iter().sum::<f32>(), 896.0);
        assert_eq!(viewport_limited[CommitGraphColumn::Commit.index()], 104.0);
        assert_eq!(viewport_limited.iter().sum::<f32>(), 880.0);
        assert_eq!(shrunk[CommitGraphColumn::Commit.index()], 48.0);
        assert_eq!(shrunk.iter().sum::<f32>(), 824.0);
    }

    #[test]
    fn frame_dates_reuse_formatted_text_for_repeated_values() {
        rust_i18n::set_locale("en");
        let first_date = String::from("2024-01-01T12:00:00Z");
        let second_date = String::from("2024-01-02T12:00:00Z");
        let mut dates = FrameDates::default();

        let first = dates.get(&first_date);
        assert_eq!(first, "01 Jan 2024");
        let first_ptr = first as *const str;
        let repeated = dates.get(&first_date) as *const str;
        let second = dates.get(&second_date);
        assert_eq!(second, "02 Jan 2024");
        let same_day = dates.get("2024-01-01T23:59:59Z");

        assert_eq!(first_ptr, repeated);
        assert_eq!(first_ptr, same_day as *const str);
        assert_eq!(dates.entries.len(), 2);
    }

    #[test]
    fn short_oids_match_the_full_hex_encoder_without_allocating() {
        let mut oid = [0; 20];
        for (index, byte) in oid.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mut buffer = [0; 7];
        assert_eq!(short_oid_text(&oid, &mut buffer), "0001020");
        assert_eq!(
            short_oid_text(&oid, &mut buffer),
            &git_core::oid_hex(&oid)[..7]
        );

        let oid = [0xab; 20];
        assert_eq!(short_oid_text(&oid, &mut buffer), "abababa");
        assert_eq!(
            short_oid_text(&oid, &mut buffer),
            &git_core::oid_hex(&oid)[..7]
        );
    }

    #[test]
    fn curve_buffers_reuse_their_storage_between_rows() {
        let metrics = GraphMetrics::new(px(36.0), px(18.0));
        let mut curves = CurveBuffers::new(2);
        assert!(curves.paths.is_empty());

        push_incoming_bend(
            &mut curves,
            1,
            px(0.0),
            px(18.0),
            px(0.0),
            px(18.0),
            metrics,
        );

        let capacity = curves.paths.capacity();
        assert_eq!(curves.paths.len(), 2);
        assert!(curves.path_mut(1).take().is_some());
        assert!(curves.path_mut(1).is_none());
        assert_eq!(curves.paths.capacity(), capacity);
    }

    #[test]
    fn date_formatting_handles_boundaries_without_slicing_inside_utf8() {
        rust_i18n::set_locale("en");
        for value in ["", "2024", "2024-01-1", "not-a-date", "2024-13-01"] {
            assert_eq!(format_date(value), value);
        }
        assert_eq!(format_date("2024-01-01"), "01 Jan 2024");
        assert_eq!(format_date("2024-12-31T23:59:59Z"), "31 Dec 2024");
        assert_eq!(format_date("2024-01-xé"), "2024-01-xé");

        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        for (index, month) in months.into_iter().enumerate() {
            let value = format!("2024-{:02}-02", index + 1);
            assert_eq!(format_date(&value), format!("02 {month} 2024"));
        }
    }

    #[test]
    fn resizing_moves_only_the_adjacent_column() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Date,
            24.0,
            900.0,
        );
        assert_eq!(widths, [176.0, 120.0, 300.0, 100.0, 80.0, 52.0]);
    }

    #[test]
    fn double_click_reset_restores_the_column_and_compensates_its_neighbor() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Date,
            24.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Date, 900.0),
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0]
        );

        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Commit,
            28.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Commit, 900.0),
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0]
        );
    }

    #[test]
    fn double_click_reset_restores_automatic_description_width() {
        let widths = resize_column_widths(
            DEFAULT_COLUMN_WIDTHS,
            CommitGraphColumn::Description,
            180.0,
            900.0,
        );
        assert_eq!(
            reset_column_widths(widths, CommitGraphColumn::Description, 900.0),
            [176.0, 260.0, 0.0, 64.0, 100.0, 52.0]
        );
    }

    #[test]
    fn resizing_clamps_both_columns_to_their_limits() {
        let widths = resize_column_widths(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Author,
            -1000.0,
            900.0,
        );
        assert_eq!(widths[CommitGraphColumn::Author.index()], 80.0);
        assert_eq!(widths[CommitGraphColumn::Commit.index()], 72.0);

        let widths = resize_column_widths(widths, CommitGraphColumn::Author, 1000.0, 900.0);
        assert_eq!(widths[CommitGraphColumn::Author.index()], 104.0);
        assert_eq!(widths[CommitGraphColumn::Commit.index()], 48.0);
    }

    #[test]
    fn graph_grows_into_description_without_changing_table_width() {
        let widths = [176.0, 120.0, 0.0, 80.0, 100.0, 52.0];
        let resized = resize_column_widths(widths, CommitGraphColumn::Graph, 36.0, 900.0);
        assert_eq!(resized[CommitGraphColumn::Graph.index()], 156.0);
        assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
        assert_eq!(
            resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
            900.0
        );
    }

    #[test]
    fn lane_runs_window_handles_nonzero_base_lanes() {
        let mut runs = LaneRuns::new_window(500, 510);
        let mut painted = Vec::new();
        let mut out = |run: LaneRun| painted.push(run);
        let color = gpui_kit::black();
        for index in 0..4 {
            let top = px(index as f32 * 20.0);
            let bottom = top + px(20.0);
            runs.push(&mut out, index, 505, px(100.0), color, top, bottom, false);
            runs.end_row(index, &mut out);
        }
        runs.finish(&mut out);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].top, px(0.0));
        assert_eq!(painted[0].bottom, px(80.0));
    }

    #[gpui_kit::test]
    fn fit_utf8_prefix_binary_search_truncates_ascii_and_cjk(cx: &mut gpui_kit::TestAppContext) {
        let (_app, cx) = mount_graph(cx);
        cx.update(|window, _| {
            let run = TextRun {
                len: 0,
                font: gpui_kit::Font::default(),
                color: gpui_kit::black(),
                ..Default::default()
            };
            for sample in [
                "Merge branch 'feature/very-long-branch-name-for-truncation-check'",
                "修复：超长中文提交说明在窄列宽下需要二分截断并在末尾保留省略号",
            ] {
                let max_width = px(110.0);
                let line = fit_utf8_prefix(sample, max_width, px(14.0), &run, window)
                    .expect("prefix fits within 110px");
                assert!(line.width <= max_width);
                assert!(line.text.ends_with('…'));
                assert!(line.text.chars().count() > 1);
            }
        });
    }

    #[gpui_kit::test]
    fn commit_text_cache_hits_and_invalidates_on_width_or_history_change(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_app, cx) = mount_graph(cx);
        let history_a = Arc::new(test_history());
        let history_b = Arc::new(test_history());
        let layout_a = review_model::layout_graph(
            history_a
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
        );
        let layout_b = review_model::layout_graph(
            history_b
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
        );
        let mut cache = CommitTextCache::default();
        cx.update(|window, cx| {
            let colors = cx.theme().colors;
            let empty_query = SharedString::default();
            let metadata = RefSlotMetadata::default();
            let first = cache.get_or_fit(
                &history_a,
                &layout_a,
                &metadata,
                0,
                DEFAULT_COLUMN_WIDTHS,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &empty_query,
                window,
            );
            let second = cache.get_or_fit(
                &history_a,
                &layout_a,
                &metadata,
                0,
                DEFAULT_COLUMN_WIDTHS,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &empty_query,
                window,
            );
            assert!(Rc::ptr_eq(&first, &second));

            let mut narrower = DEFAULT_COLUMN_WIDTHS;
            narrower[CommitGraphColumn::Description.index()] = 180.0;
            let resized = cache.get_or_fit(
                &history_a,
                &layout_a,
                &metadata,
                0,
                narrower,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &empty_query,
                window,
            );
            assert!(!Rc::ptr_eq(&first, &resized));

            let reloaded = cache.get_or_fit(
                &history_b,
                &layout_b,
                &metadata,
                0,
                narrower,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &empty_query,
                window,
            );
            assert!(!Rc::ptr_eq(&resized, &reloaded));

            let search_query = SharedString::from("First");
            let highlighted = cache.get_or_fit(
                &history_b,
                &layout_b,
                &metadata,
                0,
                narrower,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &search_query,
                window,
            );
            assert!(!Rc::ptr_eq(&reloaded, &highlighted));
        });
    }

    #[test]
    fn graph_scroll_gesture_locks_horizontal_axis_through_vertical_jitter_and_supports_shift_wheel()
    {
        let mut gesture = GraphScrollGesture::default();
        let t0 = Instant::now();

        // Trackpad starts predominantly horizontal, then emits vertical jitter: stays horizontal.
        assert_eq!(
            gesture.resolve_at(
                point(px(-14.0), px(0.8)),
                true,
                TouchPhase::Started,
                false,
                true,
                t0,
            ),
            point(px(-14.0), px(0.0))
        );
        assert_eq!(
            gesture.resolve_at(
                point(px(-10.0), px(1.5)),
                true,
                TouchPhase::Moved,
                false,
                true,
                t0 + Duration::from_millis(8),
            ),
            point(px(-10.0), px(0.0))
        );
        // Momentum tail with slightly larger vertical noise than tiny horizontal tail still stays locked.
        assert_eq!(
            gesture.resolve_at(
                point(px(-1.2), px(1.6)),
                true,
                TouchPhase::Moved,
                false,
                true,
                t0 + Duration::from_millis(16),
            ),
            point(px(-1.2), px(0.0))
        );
        assert_eq!(
            gesture.resolve_at(
                point(px(0.0), px(0.0)),
                true,
                TouchPhase::Ended,
                false,
                true,
                t0 + Duration::from_millis(24),
            ),
            point(px(0.0), px(0.0))
        );

        // Shift + vertical mouse wheel maps vertically to horizontal pan when overflow exists.
        assert_eq!(
            gesture.resolve_at(
                point(px(0.0), px(-36.0)),
                false,
                TouchPhase::Moved,
                true,
                true,
                t0 + Duration::from_millis(200),
            ),
            point(px(-36.0), px(0.0))
        );
        // Without horizontal overflow, horizontal deltas are suppressed cleanly.
        assert_eq!(
            gesture.resolve_at(
                point(px(-18.0), px(0.0)),
                true,
                TouchPhase::Started,
                false,
                false,
                t0 + Duration::from_millis(400),
            ),
            point(px(0.0), px(0.0))
        );
    }

    #[test]
    fn plan_bend_draw_clamps_visible_corners_and_bridges_spanning_merges() {
        let metrics = GraphMetrics::new(px(36.0), px(18.0));
        let vis_left = px(100.0);
        let vis_right = px(300.0);

        // Merge coming from visible lane 150 to offscreen lane 800 clamps end X inside viewport.
        assert_eq!(
            plan_bend_draw(
                point(px(150.0), px(0.0)),
                point(px(800.0), px(18.0)),
                metrics,
                true,
                vis_left,
                vis_right,
            ),
            BendDraw::ClippedPath {
                from: point(px(150.0), px(0.0)),
                bend: bend_geometry(
                    point(px(150.0), px(0.0)),
                    point(px(800.0), px(18.0)),
                    metrics,
                    true,
                ),
                to: point(px(300.0), px(18.0)),
            }
        );

        // Merge spanning completely across the viewport [20..800] becomes a quad bridge [100..300].
        assert_eq!(
            plan_bend_draw(
                point(px(20.0), px(0.0)),
                point(px(800.0), px(18.0)),
                metrics,
                true,
                vis_left,
                vis_right,
            ),
            BendDraw::HorizontalBridge {
                left: px(100.0),
                right: px(300.0),
                y: px(18.0),
            }
        );

        // Completely offscreen to the left or right skips drawing.
        assert_eq!(
            plan_bend_draw(
                point(px(10.0), px(0.0)),
                point(px(80.0), px(18.0)),
                metrics,
                false,
                vis_left,
                vis_right,
            ),
            BendDraw::Skip
        );
    }

    fn mount_wide_graph(
        cx: &mut gpui_kit::TestAppContext,
        lane_count: usize,
    ) -> (gpui_kit::Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let make_oid = |index: usize| {
            let mut oid = [0u8; 20];
            oid[..8].copy_from_slice(&(index as u64 + 1).to_le_bytes());
            oid
        };
        let parent_oids: Vec<[u8; 20]> = (1..=lane_count).map(make_oid).collect();
        let mut commits = Vec::with_capacity(lane_count + 1);
        commits.push(git_core::CommitInfo {
            oid: make_oid(0),
            parents: parent_oids.iter().copied().collect(),
            author_name: "Ada".into(),
            author_email: "ada@example.com".into(),
            authored_at: "2026-11-29T00:00:00Z".into(),
            subject: "Wide octopus merge".into(),
            refs: vec!["main".into()],
        });
        for index in 1..=lane_count {
            commits.push(git_core::CommitInfo {
                oid: make_oid(index),
                parents: Default::default(),
                author_name: "Grace".into(),
                author_email: "grace@example.com".into(),
                authored_at: "2026-11-29T00:00:00Z".into(),
                subject: format!("Branch {index}"),
                refs: Vec::new(),
            });
        }
        let history = git_core::CommitHistory {
            head: Some(make_oid(0)),
            commits,
            truncated: false,
        };
        let layout = review_model::layout_graph(history.commits.iter().map(|commit| {
            (
                &commit.oid,
                commit.parents.as_slice(),
                commit.refs.as_slice(),
            )
        }));
        assert!(layout.lane_count >= lane_count);
        let (app, cx) = cx.add_window_view(move |window, cx| {
            let mut app = GitHunk::new(window, cx);
            let tab = cx.new(|_| RepoTab::new(1, PathBuf::from("/tmp/githunk-wide-graph")));
            tab.update(cx, |tab, cx| {
                tab.loading = false;
                tab.apply_history(history, layout);
                cx.notify();
            });
            app.tabs.push(crate::AppTab::repository(1, tab));
            app.active_tab = Some(0);
            app
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        (app, cx)
    }

    #[gpui_kit::test]
    fn horizontal_scroll_with_vertical_jitter_moves_graph_without_vertical_drift(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_wide_graph(cx, 24);
        let scroll_bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("commit graph scroll is laid out");
        let target = scroll_bounds.center();

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: target,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(-30.0), px(-0.8))),
                    touch_phase: TouchPhase::Started,
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: target,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(-20.0), px(1.4))),
                    touch_phase: TouchPhase::Moved,
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });

        let (offset_x, offset_y) = cx.read(|cx| {
            let app = app.read(cx);
            (
                app.commit_graph_horizontal_scroll.offset().x,
                app.commit_graph_scroll.offset().y,
            )
        });
        assert_eq!(offset_x, px(-50.0));
        assert_eq!(offset_y, px(0.0));

        // Shift + vertical wheel also scrolls horizontally.
        let shift = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: target,
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-24.0))),
                    modifiers: shift,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        assert_eq!(
            cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x),
            px(-74.0)
        );
    }

    #[gpui_kit::test]
    fn horizontal_scrollbar_click_and_drag_scrolls_wide_graph(cx: &mut gpui_kit::TestAppContext) {
        let (app, cx) = mount_wide_graph(cx, 24);
        let scrollbar_bounds = cx
            .debug_bounds("commit-graph-horizontal-scroll")
            .expect("horizontal scrollbar is laid out");
        let track_right = point(
            scrollbar_bounds.right() - px(8.0),
            scrollbar_bounds.center().y,
        );
        cx.update(|window, cx| {
            window.pointer_down(track_right, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(track_right, gpui_kit::MouseButton::Left, cx);
            window.render_frame(cx);
        });
        assert!(cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x) < px(0.0));
    }

    #[gpui_kit::test]
    fn reveal_commit_lane_scrolls_horizontally_only_when_node_is_outside_safe_viewport(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_wide_graph(cx, 32);

        // Already visible lane 0 stays put.
        assert!(!app.update(cx, |app, _| reveal_commit_lane(app, 0, 32)));
        assert_eq!(
            cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x),
            px(0.0)
        );

        // Revealing far-right lane 24 scrolls horizontally negative to center it.
        assert!(app.update(cx, |app, _| reveal_commit_lane(app, 24, 32)));
        let after_right = cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x);
        assert!(after_right < px(-100.0), "got {after_right:?}");

        // Already revealed lane 24 stays put on repeat reveal.
        assert!(!app.update(cx, |app, _| reveal_commit_lane(app, 24, 32)));

        // Now lane 0 is offscreen left; revealing lane 0 scrolls back toward 0.
        assert!(app.update(cx, |app, _| reveal_commit_lane(app, 0, 32)));
        let after_left = cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x);
        assert!(
            after_left > after_right,
            "got {after_left:?} vs {after_right:?}"
        );
        assert_eq!(after_left, px(0.0));
    }

    #[gpui_kit::test]
    fn reveal_sidebar_commit_scrolls_horizontally_to_offscreen_node(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let make_oid = |index: usize| {
            let mut oid = [0u8; 20];
            oid[..8].copy_from_slice(&(index as u64 + 1).to_le_bytes());
            oid
        };
        let (app, cx) = mount_wide_graph(cx, 32);

        // Reveal commit sitting on an offscreen-right lane (as happens on branch/tag sidebar click).
        app.update(cx, |app, cx| {
            app.reveal_sidebar_commit(1, make_oid(24), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let right_offset = cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x);
        assert!(
            right_offset < px(-100.0),
            "expected reveal_sidebar_commit to scroll horizontally toward offscreen right node, got {right_offset:?}"
        );

        // Reveal commit on lane 0 back into viewport.
        app.update(cx, |app, cx| {
            app.reveal_sidebar_commit(1, make_oid(0), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let left_offset = cx.read(|cx| app.read(cx).commit_graph_horizontal_scroll.offset().x);
        assert!(
            left_offset > right_offset,
            "expected reveal_sidebar_commit to scroll back left, got {left_offset:?} vs {right_offset:?}"
        );
        assert_eq!(left_offset, px(0.0));
    }

    #[gpui_kit::test]
    fn unrelated_app_notify_reuses_cached_commit_graph_body_view(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (app, cx) = mount_graph(cx);
        // One extra draw populates GPUI's ViewElementState cache entry after mount.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let body_view = cx.read(|cx| app.read(cx).commit_graph_view.clone());
        let invalidations = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let count = invalidations.clone();
        let _observer = cx.update(|_, cx| {
            cx.observe(&body_view, move |_, _| {
                count.set(count.get() + 1);
            })
        });

        let baseline = invalidations.get();
        let renders_before = cx.read(|cx| body_view.read(cx).render_count);
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(invalidations.get(), baseline);
        assert_eq!(
            cx.read(|cx| body_view.read(cx).render_count),
            renders_before
        );
    }

    #[gpui_kit::test]
    fn horizontal_scrollbar_aligns_symmetrically_with_graph_column_dividers(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_app, cx) = mount_wide_graph(cx, 24);
        let scrollbar_bounds = cx
            .debug_bounds("commit-graph-horizontal-scroll")
            .expect("horizontal scrollbar is laid out");
        let left_divider = cx
            .debug_bounds("commit-ref-resize-body")
            .expect("ref/graph divider is laid out");
        let right_divider = cx
            .debug_bounds("commit-graph-resize-body")
            .expect("graph/description divider is laid out");
        assert!(
            (f32::from(scrollbar_bounds.left()) - f32::from(left_divider.left())).abs() <= 0.5,
            "scrollbar left {:?} should match left divider {:?}",
            scrollbar_bounds.left(),
            left_divider.left(),
        );
        assert!(
            (f32::from(scrollbar_bounds.right()) - f32::from(right_divider.left())).abs() <= 0.5,
            "scrollbar right {:?} should match right divider {:?}",
            scrollbar_bounds.right(),
            right_divider.left(),
        );
    }

    #[gpui_kit::test]
    fn ctrl_and_platform_scroll_do_not_zoom_commit_graph(cx: &mut gpui_kit::TestAppContext) {
        let (app, cx) = mount_graph(cx);
        let initial_row_height = cx.read(|cx| app.read(cx).commit_graph_row_height);
        let graph_bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("graph viewport is laid out");
        let center = graph_bounds.center();

        for modifiers in [
            gpui_kit::Modifiers {
                control: true,
                ..Default::default()
            },
            gpui_kit::Modifiers {
                platform: true,
                ..Default::default()
            },
        ] {
            cx.update(|window, cx| {
                window.dispatch_event(
                    gpui_kit::ScrollEvent {
                        position: center,
                        delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, 3.0)),
                        modifiers,
                        touch_phase: TouchPhase::Moved,
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            });
            assert_eq!(
                cx.read(|cx| app.read(cx).commit_graph_row_height),
                initial_row_height
            );
        }
    }

    #[gpui_kit::test]
    fn commit_graph_text_highlighting_shapes_matches_across_columns(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_app, cx) = mount_graph(cx);
        let mut commit = test_history().commits.remove(0);
        commit.refs = vec!["HEAD -> feat/login".into()];
        commit.subject = "Fix graph login flow".into();
        commit.author_name = "Ada Lovelace".into();
        let short_oid = commit.short_oid();
        let widths = [176.0, 260.0, 260.0, 80.0, 120.0, 80.0];

        cx.update(|window, cx| {
            let colors = cx.theme().colors;
            let metadata = RefSlotMetadata::default();
            let subject_match = fitted_commit_text(
                &commit,
                &metadata,
                widths,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                true,
                1.0,
                false,
                false,
                "login",
                window,
            );
            assert!(subject_match.subject.has_highlights);
            assert!(subject_match.refs.as_ref().unwrap().label.has_highlights);
            assert!(!subject_match.date.has_highlights);

            let author_match = fitted_commit_text(
                &commit,
                &metadata,
                widths,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                "Ada",
                window,
            );
            assert!(author_match.author.has_highlights);

            let oid_match = fitted_commit_text(
                &commit,
                &metadata,
                widths,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                false,
                1.0,
                false,
                false,
                &short_oid[..4],
                window,
            );
            assert!(oid_match.commit.has_highlights);

            let narrow_widths = [56.0, 120.0, 48.0, 40.0, 44.0, 44.0];
            let truncated_match = fitted_commit_text(
                &commit,
                &metadata,
                narrow_widths,
                window.rem_size(),
                colors.primary,
                colors,
                false,
                true,
                1.0,
                false,
                false,
                "Fix graph",
                window,
            );
            assert!(truncated_match.subject.truncated);
            assert!(truncated_match.subject.line.width <= truncated_match.subject.max_width);
            assert!(truncated_match.subject.has_highlights);
        });
    }

    #[test]
    fn ref_slot_badges_pair_local_branches_with_linked_and_matching_remotes() {
        let metadata = RefSlotMetadata {
            branch_upstreams: vec![
                ("main".into(), "upstream/release".into()),
                ("feat/a".into(), "origin/feat/a".into()),
            ],
            remote_names_longest_first: vec!["upstream".into(), "origin".into()],
            fingerprint: 1,
        };
        let badges = build_ref_slot_badges(
            &[
                "origin/HEAD".into(),
                "upstream/release".into(),
                "HEAD -> main".into(),
                "origin/other".into(),
                "tag: v1.0.0".into(),
            ],
            &metadata,
        );
        assert_eq!(badges.len(), 3);
        assert_eq!(badges[0].label, "main");
        assert!(badges[0].is_head);
        assert_eq!(badges[0].leading_icon, Some(AssetIconName::Check));
        assert!(badges[0].has_local);
        assert!(badges[0].has_remote);
        assert_eq!(badges[0].raw_refs, ["HEAD -> main", "upstream/release"]);

        assert_eq!(badges[1].label, "origin/other");
        assert!(!badges[1].has_local);
        assert!(badges[1].has_remote);

        assert_eq!(badges[2].label, "v1.0.0");
        assert_eq!(badges[2].leading_icon, Some(AssetIconName::Tag));

        let single_remote = RefSlotMetadata::default();
        let remote_only = build_ref_slot_badges(&["origin/topic".into()], &single_remote);
        assert_eq!(remote_only[0].label, "topic");
        assert!(!remote_only[0].has_local);
        assert!(remote_only[0].has_remote);
    }

    #[test]
    fn author_initials_extract_single_and_two_letter_monograms() {
        assert_eq!(author_initials("gongjunfei"), "G");
        assert_eq!(author_initials("yuhao"), "Y");
        assert_eq!(author_initials("John Doe"), "JD");
        assert_eq!(author_initials("gongJunfei"), "GJ");
        assert_eq!(author_initials("jane_smith"), "JS");
        assert_eq!(author_initials("张三"), "张");
        assert_eq!(author_initials(""), "?");
    }

    #[test]
    fn branch_owners_propagate_down_first_parents_and_merged_side_branches() {
        let mut history = test_history();
        // Topology: 0 (tip `HEAD -> main`, parent 2) -> merges 1 (no ref, parent 2) -> 2 (no ref)
        history.commits[0].refs = vec!["HEAD -> main".into()];
        history.commits[0].parents = vec![history.commits[2].oid, history.commits[1].oid].into();
        history.commits[1].refs.clear();
        history.commits[1].parents = vec![history.commits[2].oid].into();
        history.commits[2].refs.clear();
        history.head = Some(history.commits[0].oid);
        let layout = review_model::layout_graph_with_head(
            history
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
            history.head,
            false,
            false,
        );
        let owners = compute_commit_branch_owners(&history, &layout, &RefSlotMetadata::default());
        assert_eq!(owners, vec![Some(0), Some(0), Some(0)]);
    }

    #[test]
    fn wip_row_tracks_head_lane_only_when_working_tree_has_changes() {
        let mut history = test_history();
        history.head = Some(history.commits[1].oid);
        let layout = review_model::layout_graph_with_head(
            history
                .commits
                .iter()
                .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
            history.head,
            false,
            false,
        );
        assert_eq!(wip_row_for(&history, &layout, 0), None);
        let wip = wip_row_for(&history, &layout, 3).expect("wip row");
        assert_eq!(wip.head_commit_index, 1);
        assert_eq!(wip.lane, layout.rows[1].lane);
        assert_eq!(wip.change_count, 3);
    }

    #[gpui_kit::test]
    fn ref_slot_tooltip_deduplicates_same_name_remote_and_separates_multiple_branches_with_newlines(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        with_shaping_window(cx, |window| {
            let metadata = RefSlotMetadata {
                branch_upstreams: vec![
                    ("main".into(), "upstream/release".into()),
                    ("feat/a".into(), "origin/feat/a".into()),
                ],
                remote_names_longest_first: vec!["upstream".into(), "origin".into()],
                fingerprint: 1,
            };

            // Same-name associated remote (`feat/a` paired with `origin/feat/a`) must NOT
            // show both branches together and hides the tooltip when the pill fits.
            let same_name = prepare_ref_slot(
                &["feat/a".into(), "origin/feat/a".into()],
                &metadata,
                px(300.0),
                ThemeColor::default().foreground,
                "",
                None,
                window,
            )
            .expect("same-name paired badge");
            assert!(same_name.show_local_icon && same_name.show_remote_icon);
            assert_eq!(same_name.tooltip_text(), None);
            assert_eq!(same_name.tooltip_text, "feat/a");

            // Differently named upstream (`HEAD -> main` paired with `upstream/release`) and
            // multiple branches on one commit appear on separate lines.
            let multi = prepare_ref_slot(
                &[
                    "HEAD -> main".into(),
                    "upstream/release".into(),
                    "tag: v1.0.0".into(),
                ],
                &metadata,
                px(300.0),
                ThemeColor::default().foreground,
                "",
                None,
                window,
            )
            .expect("multi badge");
            assert_eq!(
                multi.tooltip_text(),
                Some("HEAD -> main\nupstream/release\ntag: v1.0.0")
            );
        });
    }

    #[test]
    fn horizontal_scroll_clamps_offscreen_nodes_to_left_and_right_edges_smoothly() {
        let viewport = Bounds::new(point(px(100.0), px(0.0)), size(px(120.0), px(200.0)));
        let node_radius = px(7.0);
        let lane_step = px(18.0);
        let min_x = px(100.0) + node_radius + px(GRAPH_NODE_EDGE_GAP);
        let max_x = px(220.0) - (node_radius + px(GRAPH_NODE_EDGE_GAP));

        // Inside the safe interior: un-clamped at exact X.
        let inside = clamped_graph_node_placement(px(160.0), viewport, node_radius, lane_step);
        assert_eq!(inside.x, px(160.0));
        assert_eq!(inside.edge, None);
        assert_eq!(inside.edge_progress, 0.0);

        // Just past the right edge vs deeper offscreen: clamps to max_x with smooth progress ramp.
        let slightly_right =
            clamped_graph_node_placement(max_x + px(9.0), viewport, node_radius, lane_step);
        let far_right =
            clamped_graph_node_placement(max_x + px(36.0), viewport, node_radius, lane_step);
        assert_eq!(slightly_right.x, max_x);
        assert_eq!(slightly_right.edge, Some(GraphNodeEdge::Right));
        assert!((slightly_right.edge_progress - 0.5).abs() < 0.01);
        assert_eq!(far_right.x, max_x);
        assert_eq!(far_right.edge, Some(GraphNodeEdge::Right));
        assert_eq!(far_right.edge_progress, 1.0);

        // Past the left edge: clamps to min_x with symmetric progress ramp.
        let left = clamped_graph_node_placement(min_x - px(9.0), viewport, node_radius, lane_step);
        assert_eq!(left.x, min_x);
        assert_eq!(left.edge, Some(GraphNodeEdge::Left));
        assert!((left.edge_progress - 0.5).abs() < 0.01);

        // Narrow graph column centers placeholders inside the column.
        let narrow = Bounds::new(point(px(100.0), px(0.0)), size(px(16.0), px(200.0)));
        let centered = clamped_graph_node_placement(px(150.0), narrow, node_radius, lane_step);
        assert_eq!(centered.x, px(108.0));
        assert_eq!(centered.edge, Some(GraphNodeEdge::Right));
    }

    #[test]
    fn clamped_edge_rails_connect_offscreen_nodes_and_align_flush_with_dividers() {
        let ref_width = px(176.0);
        let graph_viewport_width = px(96.0);
        let (track_left, track_width) = horizontal_scrollbar_track(ref_width, graph_viewport_width);
        let graph_viewport = Bounds::new(point(track_left, px(0.0)), size(track_width, px(200.0)));
        let row_height = px(36.0);
        let lane_step = px(18.0);
        let metrics = GraphMetrics::new(row_height, lane_step);

        // Symmetric flush edge margins relative to Ref/Graph and Graph/Description dividers.
        let left_placed = clamped_graph_node_placement(
            graph_viewport.left() - px(40.0),
            graph_viewport,
            metrics.node_radius,
            lane_step,
        );
        let right_placed = clamped_graph_node_placement(
            graph_viewport.right() + px(40.0),
            graph_viewport,
            metrics.node_radius,
            lane_step,
        );
        let left_gap = (left_placed.x - metrics.node_radius) - graph_viewport.left();
        let right_gap = graph_viewport.right() - (right_placed.x + metrics.node_radius);
        assert!((f32::from(left_gap) - GRAPH_NODE_EDGE_GAP).abs() < 0.01);
        assert!((f32::from(right_gap) - GRAPH_NODE_EDGE_GAP).abs() < 0.01);

        // Lane 0 is offscreen left, lane 2 is offscreen right (viewport positioned around lane 1).
        // Row 0: stash on lane 0 (dashed left)
        // Row 1: tip on lane 2 (solid right)
        // Row 2: commit on visible lane 1 (both left through-lane 0 and right through-lane 2 pass through!)
        // Row 3: merge on lane 0 receiving lane 0 and lane 2
        let oid = |value: u8| [value; 20];
        let commits = [
            (oid(10), vec![oid(40)], vec!["refs/stash".to_owned()]),
            (oid(20), vec![oid(40)], vec!["side".to_owned()]),
            (oid(30), vec![oid(40)], vec!["mid".to_owned()]),
            (oid(40), vec![], vec!["main".to_owned()]),
        ];
        // Build with 4 parallel tips before base commit so lanes 0, 1, 2, 3 exist cleanly.
        let commits_wide = [
            (oid(10), vec![oid(50)], vec!["refs/stash".to_owned()]),
            (oid(20), vec![oid(50)], vec!["branch-1".to_owned()]),
            (oid(30), vec![oid(50)], vec!["branch-2".to_owned()]),
            (oid(40), vec![oid(50)], vec!["branch-3".to_owned()]),
            (oid(50), vec![], vec!["base".to_owned()]),
        ];
        let _ = commits;
        let layout = review_model::layout_graph(
            commits_wide
                .iter()
                .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
        );
        assert_eq!(layout.rows[0].lane, 0);
        assert_eq!(layout.rows[3].lane, 3);

        // Scroll horizontally so lane 0 is offscreen left and lanes 2..3 are offscreen right.
        let lane_1_center = graph_viewport.center().x;
        let lane_origin = lane_1_center - lane_step;
        let tight_viewport = Bounds::new(
            point(lane_1_center - metrics.node_radius - px(4.0), px(0.0)),
            size((metrics.node_radius + px(4.0)) * 2.0, px(200.0)),
        );
        let palette = lane_palette(ThemeColor::default());
        let (left_runs, right_runs) = collect_clamped_edge_rails(
            &layout,
            0..layout.rows.len(),
            tight_viewport,
            metrics,
            lane_origin,
            lane_step,
            |index| {
                let top = row_height * index as f32;
                (top, top + row_height * 0.5, top + row_height)
            },
            |_| 1.0,
            &palette,
        );

        assert!(
            !left_runs.is_empty(),
            "left clamped commits need a vertical rail"
        );
        assert!(
            left_runs[0].dashed,
            "stash left rail must stay dashed down to base"
        );
        assert!(
            left_runs[0].top >= row_height * 0.5 - px(0.5),
            "left rail must not poke above row 0 tip center"
        );
        assert!(
            !right_runs.is_empty(),
            "right clamped commits need a continuous vertical rail"
        );
        assert!(
            right_runs
                .iter()
                .any(|run| !run.dashed && run.bottom > run.top + row_height),
            "adjacent rows on the right clamped rail should coalesce into vertical runs"
        );
    }

    #[test]
    fn ref_slot_badges_derive_double_click_checkout_targets_for_local_and_remote_branches() {
        let metadata = RefSlotMetadata {
            remote_names_longest_first: vec!["origin".into()],
            ..RefSlotMetadata::default()
        };
        let head = build_ref_slot_badges(&["HEAD -> main".into(), "origin/main".into()], &metadata);
        assert_eq!(head[0].checkout_target, None);

        let local = build_ref_slot_badges(&["feature/a".into()], &metadata);
        assert_eq!(
            local[0].checkout_target,
            Some(GraphBranchCheckout::Local("feature/a".into()))
        );

        let remote = build_ref_slot_badges(&["origin/fix-bug".into()], &metadata);
        assert_eq!(
            remote[0].checkout_target,
            Some(GraphBranchCheckout::Remote("origin/fix-bug".into()))
        );

        let tag = build_ref_slot_badges(&["tag: v1.0.0".into()], &metadata);
        assert_eq!(tag[0].checkout_target, None);
    }
}
