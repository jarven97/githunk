use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_git_types::commit::CommitHistory;
use githunk_git_types::ops::ResetMode;
use githunk_review_model::{
    GraphLayout, layout_graph_with_head_and_colors, layout_graph_with_wip_and_colors,
};
use gpui_kit::{App, Global, Hsla, Pixels, hsla, px};

use crate::settings;

pub const SIDEBAR_DEFAULT_WIDTH: f32 = 17.0;
pub const SIDEBAR_RAIL_WIDTH: f32 = 2.25;
pub const SIDEBAR_COLLAPSE_SLACK: f32 = 0.5;
pub const SIDEBAR_MAX_WIDTH: f32 = 24.0;
pub const SIDEBAR_COLLAPSE_THRESHOLD: f32 = SIDEBAR_RAIL_WIDTH + SIDEBAR_COLLAPSE_SLACK;

pub const DEFAULT_APP_FONT_SIZE: Pixels = px(14.0);
pub const BASE_REM_SIZE: Pixels = px(16.0);

#[derive(Clone, Copy, Debug)]
pub struct CurrentUiZoom(pub f32);

impl Default for CurrentUiZoom {
    fn default() -> Self {
        Self(settings::UI_ZOOM_DEFAULT)
    }
}

impl Global for CurrentUiZoom {}

#[derive(Clone, Copy, Debug)]
pub struct CurrentCodeDiffFontSize(pub f32);

impl Default for CurrentCodeDiffFontSize {
    fn default() -> Self {
        Self(settings::CODE_DIFF_FONT_SIZE_DEFAULT)
    }
}

impl Global for CurrentCodeDiffFontSize {}

pub fn current_ui_zoom(cx: &App) -> f32 {
    cx.try_global::<CurrentUiZoom>()
        .map(|zoom| settings::sanitize_ui_zoom(zoom.0))
        .unwrap_or(settings::UI_ZOOM_DEFAULT)
}

pub fn base_code_diff_font_size_f32(cx: &App) -> f32 {
    cx.try_global::<CurrentCodeDiffFontSize>()
        .map(|size| settings::sanitize_code_diff_font_size(size.0))
        .unwrap_or(settings::CODE_DIFF_FONT_SIZE_DEFAULT)
}

pub fn current_code_diff_font_size_f32(cx: &App) -> f32 {
    base_code_diff_font_size_f32(cx) * current_ui_zoom(cx)
}

pub fn current_code_diff_font_size(cx: &App) -> Pixels {
    px(current_code_diff_font_size_f32(cx))
}

static NEXT_REPO_ID: AtomicU64 = AtomicU64::new(1);

pub fn new_repo_id() -> String {
    let seq = NEXT_REPO_ID.fetch_add(1, Ordering::Relaxed);
    format!("r_{seq:x}")
}

pub fn layout_history_graph_with_colors(
    history: &CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
    merge_head: Option<[u8; 20]>,
    pinned_colors: Option<&HashMap<[u8; 20], usize>>,
) -> GraphLayout {
    let mut wip_parents: Vec<[u8; 20]> = Vec::with_capacity(2);
    if reserve_wip_lane
        && !history.commits.is_empty()
        && let Some(head) = history.head
        && (!complete || history.commits.iter().any(|commit| commit.oid == head))
    {
        wip_parents.push(head);
        if let Some(merge_oid) = merge_head
            && merge_oid != head
            && (!complete || history.commits.iter().any(|commit| commit.oid == merge_oid))
        {
            wip_parents.push(merge_oid);
        }
    }
    let commits = history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    });
    if wip_parents.is_empty() {
        layout_graph_with_head_and_colors(commits, history.head, !complete, false, pinned_colors)
    } else {
        layout_graph_with_wip_and_colors(
            commits,
            !complete,
            Some(wip_parents.as_slice()),
            pinned_colors,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragInsertSide {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitGraphColumn {
    Ref,
    Graph,
    Description,
    Date,
    Author,
    Commit,
}

impl CommitGraphColumn {
    pub const DEFAULT_ORDER: [Self; 6] = [
        Self::Ref,
        Self::Graph,
        Self::Description,
        Self::Date,
        Self::Author,
        Self::Commit,
    ];

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "ref" => Some(Self::Ref),
            "graph" => Some(Self::Graph),
            "description" => Some(Self::Description),
            "date" => Some(Self::Date),
            "author" => Some(Self::Author),
            "commit" => Some(Self::Commit),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> String {
        match self {
            Self::Ref => crate::t!("graph.column_refs").to_string(),
            Self::Graph => crate::t!("graph.column_graph").to_string(),
            Self::Description => crate::t!("graph.column_description").to_string(),
            Self::Date => crate::t!("graph.column_date").to_string(),
            Self::Author => crate::t!("graph.column_author").to_string(),
            Self::Commit => crate::t!("graph.column_commit").to_string(),
        }
    }

    pub fn visible_columns(order: [Self; 6], hidden: &[Self]) -> Vec<Self> {
        order
            .into_iter()
            .filter(|column| *column == Self::Description || !hidden.contains(column))
            .collect()
    }

    pub fn reorder(
        order: [Self; 6],
        dragged: Self,
        target: Self,
        side: DragInsertSide,
    ) -> [Self; 6] {
        if dragged == target {
            return order;
        }
        let mut list: Vec<Self> = order.into_iter().filter(|&col| col != dragged).collect();
        let Some(target_pos) = list.iter().position(|&col| col == target) else {
            return order;
        };
        let insert_at = match side {
            DragInsertSide::Before => target_pos,
            DragInsertSide::After => target_pos + 1,
        };
        list.insert(insert_at, dragged);
        list.try_into().unwrap_or(order)
    }

    pub fn min_width(self) -> f32 {
        match self {
            Self::Ref => 96.0,
            Self::Graph => 132.0,
            Self::Description => 120.0,
            Self::Date => 64.0,
            Self::Author => 80.0,
            Self::Commit => 48.0,
        }
    }

    pub fn max_width(self) -> f32 {
        match self {
            Self::Ref => 320.0,
            Self::Graph => f32::INFINITY,
            Self::Description => 1200.0,
            Self::Date => 240.0,
            Self::Author => 240.0,
            Self::Commit => 120.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppTabId {
    Repository(u64),
    Hub,
    Settings,
    Activity,
}

impl AppTabId {
    pub const fn key(self) -> u64 {
        match self {
            Self::Repository(id) => id,
            Self::Hub => u64::MAX,
            Self::Settings => u64::MAX - 1,
            Self::Activity => u64::MAX - 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSection {
    #[default]
    General,
    Repository,
    Pet,
    Activity,
    Shortcuts,
}

impl SettingsSection {
    pub const fn page_index(self) -> usize {
        match self {
            Self::General => 0,
            Self::Repository => 1,
            Self::Pet => 2,
            Self::Activity => 3,
            Self::Shortcuts => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BottomPanelTab {
    Terminal,
    #[default]
    RepoLog,
    Reflog,
    AppLog,
}

pub use githunk_git_types::workspace::WorkspaceColor;

/// GPUI color and localized label helpers for `WorkspaceColor`.
pub trait WorkspaceColorExt: Sized + Copy {
    fn to_rgb(self, is_dark: bool) -> (u8, u8, u8);
    fn from_hsla(color: Hsla, is_dark: bool) -> Self;
    fn label(self) -> String;
    fn accent(self, is_dark: bool) -> Hsla;
    fn soft_bg(self, is_dark: bool) -> Hsla;
    fn pill_fg(self, is_dark: bool) -> Hsla;
}

impl WorkspaceColorExt for WorkspaceColor {
    fn to_rgb(self, is_dark: bool) -> (u8, u8, u8) {
        if let Self::Custom(r, g, b) = self {
            return (r, g, b);
        }
        let hsla = self.accent(is_dark);
        let rgba: gpui_kit::Rgba = hsla.into();
        (
            (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        )
    }

    fn from_hsla(color: Hsla, is_dark: bool) -> Self {
        let rgba: gpui_kit::Rgba = color.into();
        let rgb = (
            (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        for preset in Self::ALL {
            if preset.to_rgb(is_dark) == rgb {
                return preset;
            }
        }
        Self::Custom(rgb.0, rgb.1, rgb.2)
    }

    fn label(self) -> String {
        match self {
            Self::Blue => crate::t!("workspace.color.blue").to_string(),
            Self::Red => crate::t!("workspace.color.red").to_string(),
            Self::Yellow => crate::t!("workspace.color.yellow").to_string(),
            Self::Green => crate::t!("workspace.color.green").to_string(),
            Self::Pink => crate::t!("workspace.color.pink").to_string(),
            Self::Purple => crate::t!("workspace.color.purple").to_string(),
            Self::Cyan => crate::t!("workspace.color.cyan").to_string(),
            Self::Orange => crate::t!("workspace.color.orange").to_string(),
            Self::Custom(r, g, b) => format!("#{r:02X}{g:02X}{b:02X}"),
        }
    }

    fn accent(self, is_dark: bool) -> Hsla {
        match (self, is_dark) {
            (Self::Blue, true) => hsla(214.0 / 360.0, 0.90, 0.68, 1.0),
            (Self::Blue, false) => hsla(214.0 / 360.0, 0.82, 0.51, 1.0),
            (Self::Red, true) => hsla(4.0 / 360.0, 0.86, 0.68, 1.0),
            (Self::Red, false) => hsla(4.0 / 360.0, 0.78, 0.52, 1.0),
            (Self::Yellow, true) => hsla(43.0 / 360.0, 0.94, 0.64, 1.0),
            (Self::Yellow, false) => hsla(38.0 / 360.0, 0.90, 0.44, 1.0),
            (Self::Green, true) => hsla(142.0 / 360.0, 0.64, 0.60, 1.0),
            (Self::Green, false) => hsla(142.0 / 360.0, 0.68, 0.38, 1.0),
            (Self::Pink, true) => hsla(330.0 / 360.0, 0.84, 0.72, 1.0),
            (Self::Pink, false) => hsla(330.0 / 360.0, 0.74, 0.50, 1.0),
            (Self::Purple, true) => hsla(270.0 / 360.0, 0.82, 0.74, 1.0),
            (Self::Purple, false) => hsla(270.0 / 360.0, 0.68, 0.52, 1.0),
            (Self::Cyan, true) => hsla(192.0 / 360.0, 0.80, 0.62, 1.0),
            (Self::Cyan, false) => hsla(192.0 / 360.0, 0.82, 0.40, 1.0),
            (Self::Orange, true) => hsla(24.0 / 360.0, 0.92, 0.66, 1.0),
            (Self::Orange, false) => hsla(24.0 / 360.0, 0.88, 0.48, 1.0),
            (Self::Custom(r, g, b), _) => {
                let packed = ((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | 0xff;
                gpui_kit::rgba(packed).into()
            }
        }
    }

    fn soft_bg(self, is_dark: bool) -> Hsla {
        let mut color = self.accent(is_dark);
        color.a = if is_dark { 0.18 } else { 0.14 };
        color
    }

    fn pill_fg(self, is_dark: bool) -> Hsla {
        if let Self::Custom(r, g, b) = self {
            let luminance = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
            return if luminance > 150.0 {
                hsla(0.0, 0.0, 0.08, 1.0)
            } else {
                hsla(0.0, 0.0, 1.0, 1.0)
            };
        }
        if is_dark {
            hsla(0.0, 0.0, 0.08, 1.0)
        } else {
            hsla(0.0, 0.0, 1.0, 1.0)
        }
    }
}

#[derive(Clone, Debug)]
pub enum CommitHistoryAction {
    Checkout,
    CheckoutBranch(String),
    CheckoutRemoteBranch {
        remote_branch: String,
        local_branch: String,
        create_tracking: bool,
    },
    CreateBranch(String),
    DeleteBranch(String),
    DeleteRemoteBranch {
        remote: String,
        branch: String,
    },
    DeleteBranchEverywhere {
        remote: String,
        branch: String,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    CreateTag {
        name: String,
        message: Option<String>,
    },
    PushTag {
        remote: String,
        tag: String,
    },
    AnnotateTag {
        tag: String,
        message: String,
    },
    RebaseOnto(String),
    CherryPick,
    Reset(ResetMode),
    Revert,
    Pull,
    PullBranch {
        remote: String,
        remote_branch: String,
        local_branch: String,
    },
    Push,
    PushBranch {
        remote: String,
        local_branch: String,
        remote_branch: String,
    },
    MergeBranch(String),
    SetUpstream {
        tracking: String,
        branch: String,
    },
    AddWorktree {
        path: PathBuf,
        branch: Option<String>,
        start: String,
    },
    ApplyPatch(Vec<u8>),
    EditMessage(String),
    DropCommit,
    MoveUp,
    MoveDown,
}

impl CommitHistoryAction {
    pub fn needs_commit(&self) -> bool {
        matches!(
            self,
            Self::Checkout
                | Self::CreateBranch(_)
                | Self::CreateTag { .. }
                | Self::CherryPick
                | Self::Reset(_)
                | Self::Revert
                | Self::EditMessage(_)
                | Self::DropCommit
                | Self::MoveUp
                | Self::MoveDown
        )
    }

    pub fn busy_message(&self) -> String {
        match self {
            Self::Checkout | Self::CheckoutBranch(_) | Self::CheckoutRemoteBranch { .. } => {
                crate::t!("commit_menu.checking_out").to_string()
            }
            Self::CreateBranch(_) => crate::t!("commit_menu.creating_branch").to_string(),
            Self::DeleteBranch(_) => crate::t!("commit_menu.deleting_branch").to_string(),
            Self::DeleteRemoteBranch { .. } | Self::DeleteBranchEverywhere { .. } => {
                crate::t!("commit_menu.deleting_remote_branch").to_string()
            }
            Self::RenameBranch { .. } => crate::t!("commit_menu.renaming_branch").to_string(),
            Self::CreateTag { .. } => crate::t!("commit_menu.creating_tag").to_string(),
            Self::PushTag { .. } => crate::t!("commit_menu.pushing_tag").to_string(),
            Self::AnnotateTag { .. } => crate::t!("commit_menu.annotating_tag").to_string(),
            Self::RebaseOnto(_) => crate::t!("commit_menu.rebasing").to_string(),
            Self::CherryPick => crate::t!("commit_menu.cherry_picking").to_string(),
            Self::Reset(_) => crate::t!("commit_menu.resetting").to_string(),
            Self::Revert => crate::t!("commit_menu.reverting").to_string(),
            Self::Pull | Self::PullBranch { .. } => crate::t!("commit.pulling").to_string(),
            Self::Push | Self::PushBranch { .. } => crate::t!("commit.pushing").to_string(),
            Self::MergeBranch(_) => crate::t!("commit_menu.merging").to_string(),
            Self::SetUpstream { .. } => crate::t!("commit_menu.setting_upstream").to_string(),
            Self::AddWorktree { .. } => crate::t!("commit_menu.creating_worktree").to_string(),
            Self::ApplyPatch(_) => crate::t!("commit_menu.applying_patch").to_string(),
            Self::EditMessage(_) => crate::t!("commit_menu.editing_message").to_string(),
            Self::DropCommit => crate::t!("commit_menu.dropping_commit").to_string(),
            Self::MoveUp => crate::t!("commit_menu.moving_commit_up").to_string(),
            Self::MoveDown => crate::t!("commit_menu.moving_commit").to_string(),
        }
    }

    pub fn success_message(&self) -> String {
        match self {
            Self::Checkout => crate::t!("commit_menu.checked_out").to_string(),
            Self::CheckoutBranch(name) => {
                crate::t!("commit_menu.branch_checked_out", name = name).to_string()
            }
            Self::CheckoutRemoteBranch { local_branch, .. } => {
                crate::t!("commit_menu.branch_checked_out", name = local_branch).to_string()
            }
            Self::CreateBranch(name) => {
                crate::t!("commit_menu.branch_created", name = name).to_string()
            }
            Self::DeleteBranch(name) => {
                crate::t!("commit_menu.branch_deleted", name = name).to_string()
            }
            Self::DeleteRemoteBranch { remote, branch } => crate::t!(
                "commit_menu.remote_branch_deleted",
                name = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::DeleteBranchEverywhere { remote, branch } => crate::t!(
                "commit_menu.branch_deleted_everywhere",
                name = branch,
                remote = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::RenameBranch { from, to } => {
                crate::t!("commit_menu.branch_renamed", from = from, to = to).to_string()
            }
            Self::CreateTag { name, .. } => {
                crate::t!("commit_menu.tag_created", name = name).to_string()
            }
            Self::PushTag { remote, tag } => {
                crate::t!("commit_menu.tag_pushed", name = tag, remote = remote).to_string()
            }
            Self::AnnotateTag { tag, .. } => {
                crate::t!("commit_menu.tag_annotated", name = tag).to_string()
            }
            Self::RebaseOnto(target) => {
                crate::t!("commit_menu.rebased", target = target).to_string()
            }
            Self::CherryPick => crate::t!("commit_menu.cherry_picked").to_string(),
            Self::Reset(_) => crate::t!("commit_menu.reset_complete").to_string(),
            Self::Revert => crate::t!("commit_menu.reverted").to_string(),
            Self::Pull | Self::PullBranch { .. } => crate::t!("commit.pull_complete").to_string(),
            Self::Push | Self::PushBranch { .. } => crate::t!("commit.push_complete").to_string(),
            Self::MergeBranch(name) => crate::t!("commit_menu.merged", name = name).to_string(),
            Self::SetUpstream { tracking, .. } => {
                crate::t!("commit_menu.upstream_set", name = tracking).to_string()
            }
            Self::AddWorktree { path, .. } => crate::t!(
                "commit_menu.worktree_created",
                path = path.display().to_string()
            )
            .to_string(),
            Self::ApplyPatch(_) => crate::t!("commit_menu.patch_applied").to_string(),
            Self::EditMessage(_) => crate::t!("commit_menu.message_edited").to_string(),
            Self::DropCommit => crate::t!("commit_menu.commit_dropped").to_string(),
            Self::MoveUp => crate::t!("commit_menu.commit_moved_up").to_string(),
            Self::MoveDown => crate::t!("commit_menu.commit_moved").to_string(),
        }
    }
}
