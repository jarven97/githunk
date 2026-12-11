use std::cell::Cell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use git_core::{HistoryVisibility, VisibilityTarget};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{LogicalStyledExt as _, Selectable};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Icon, Sizable, ThemeColor, ThemeMode, VirtualListScrollHandle,
    v_virtual_list,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, App, Bounds, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable,
    FontWeight, HighlightStyle, IntoElement, MouseButton, ParentElement, Pixels, SharedString,
    StyleRefinement, Styled, StyledText, Subscription, WeakEntity, Window, anchored, canvas,
    deferred, div, point, px, relative, rems,
};

use crate::GitHunk;
use crate::state::repo_tab::{RepoTab, SidebarFolderId, SidebarGroup};
use crate::ui::sidebar_branches;

const GROUPS: [SidebarGroup; 6] = [
    SidebarGroup::Local,
    SidebarGroup::Remote,
    SidebarGroup::Stashes,
    SidebarGroup::Tags,
    SidebarGroup::Worktrees,
    SidebarGroup::Submodules,
];
const HEADER_HEIGHT: f32 = 1.75;
pub(crate) const ROW_HEIGHT: f32 = 1.625;
const TREE_BASE_LEAF_INDENT: f32 = 1.75;
const TREE_DISCLOSURE_SLOT: f32 = 1.0;
const TREE_INDENT_STEP: f32 = 1.0;

fn entry_left_padding_rems(depth: usize, is_folder: bool) -> f32 {
    let base = if is_folder {
        TREE_BASE_LEAF_INDENT - TREE_DISCLOSURE_SLOT
    } else {
        TREE_BASE_LEAF_INDENT
    };
    base + depth as f32 * TREE_INDENT_STEP
}

impl SidebarGroup {
    const fn index(self) -> usize {
        match self {
            Self::Local => 0,
            Self::Remote => 1,
            Self::Stashes => 2,
            Self::Tags => 3,
            Self::Worktrees => 4,
            Self::Submodules => 5,
        }
    }

    fn title(self) -> String {
        match self {
            Self::Tags => crate::t!("sidebar.tags").to_string(),
            Self::Stashes => crate::t!("sidebar.stashes").to_string(),
            Self::Remote => crate::t!("sidebar.remote").to_string(),
            Self::Local => crate::t!("sidebar.local").to_string(),
            Self::Worktrees => crate::t!("sidebar.worktrees").to_string(),
            Self::Submodules => crate::t!("sidebar.submodules").to_string(),
        }
    }

    const fn icon(self) -> AssetIconName {
        match self {
            Self::Tags => AssetIconName::Tag,
            Self::Stashes => AssetIconName::ArchiveRestore,
            Self::Remote => AssetIconName::Cloud,
            Self::Local => AssetIconName::GitBranch,
            Self::Worktrees => AssetIconName::FolderTree,
            Self::Submodules => AssetIconName::Boxes,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SidebarKey {
    tab_id: u64,
    worktree: PathBuf,
    revision: u64,
    collapsed_groups: [bool; 6],
    sidebar_collapsed: bool,
    rem_size: Pixels,
    theme: ThemeMode,
    locale: String,
    grouping_separator: String,
    collapsed_folders: HashSet<SidebarFolderId>,
    search_query: String,
    history_visibility: HistoryVisibility,
}

impl SidebarKey {
    fn new(tab: &RepoTab, separator: &str, cx: &App) -> Self {
        Self {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
            revision: tab.sidebar_revision(),
            collapsed_groups: GROUPS.map(|group| tab.is_sidebar_group_collapsed(group)),
            sidebar_collapsed: tab.is_sidebar_collapsed(),
            rem_size: cx.theme().font_size,
            theme: cx.theme().mode,
            locale: crate::i18n::current(),
            grouping_separator: separator.to_owned(),
            collapsed_folders: tab.collapsed_sidebar_folders().clone(),
            search_query: tab.sidebar_search_query().to_owned(),
            history_visibility: tab.history_visibility().clone(),
        }
    }

    fn matches(&self, tab: &RepoTab, separator: &str, cx: &App) -> bool {
        self.tab_id == tab.id
            && self.worktree == tab.active_worktree
            && self.revision == tab.sidebar_revision()
            && self.collapsed_groups == GROUPS.map(|group| tab.is_sidebar_group_collapsed(group))
            && self.sidebar_collapsed == tab.is_sidebar_collapsed()
            && self.rem_size == cx.theme().font_size
            && self.theme == cx.theme().mode
            && self.grouping_separator == separator
            && self.collapsed_folders == *tab.collapsed_sidebar_folders()
            && self.search_query == tab.sidebar_search_query()
            && self.history_visibility == *tab.history_visibility()
            && self.locale == crate::i18n::current()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarScope {
    Inline,
    Rail,
}

impl SidebarScope {
    fn id(self, id: ElementId) -> ElementId {
        match self {
            Self::Inline => id,
            Self::Rail => namespaced_id(&id, "sidebar-rail"),
        }
    }
}

struct SidebarRenderData<'a> {
    key: &'a SidebarKey,
    groups: &'a [GroupCache; 6],
    search_input: Option<&'a Entity<InputState>>,
    selected_id: &'a Option<ElementId>,
    context_menu_entry: &'a Option<ElementId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorktreeEntryMeta {
    is_main: bool,
    uncommitted_changes: usize,
    ahead: usize,
    behind: usize,
}

#[derive(Clone, Debug)]
struct SidebarEntry {
    id: ElementId,
    group: SidebarGroup,
    label: SharedString,
    search_text: SharedString,
    accessibility_label: SharedString,
    tooltip: Option<SharedString>,
    suffix: Option<SharedString>,
    worktree_meta: Option<WorktreeEntryMeta>,
    active: bool,
    depth: usize,
    folder: Option<SidebarFolderId>,
    remote_host: Option<String>,
    action: EntryAction,
    target: Option<SidebarTarget>,
}

#[derive(Clone, Debug)]
enum EntryAction {
    Select,
    Inert,
    ToggleFolder(SidebarFolderId),
    OpenSubmodule {
        work_dir: PathBuf,
        relative: PathBuf,
        initialized: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum SidebarTarget {
    RemoteGroup,
    Remote(String),
    Branch(String),
    Tag(String),
    Stash(String),
    Worktree(PathBuf),
    Submodule {
        work_dir: PathBuf,
        relative: PathBuf,
        initialized: bool,
    },
}

impl SidebarEntry {
    /// Branches and tags checkout on double click instead of being selected.
    fn checkout_action(&self) -> Option<SidebarGitAction> {
        match self.target.as_ref()? {
            SidebarTarget::Branch(name) => Some(if self.group == SidebarGroup::Remote {
                SidebarGitAction::CheckoutRemoteBranch(name.clone())
            } else {
                SidebarGitAction::CheckoutBranch(name.clone())
            }),
            SidebarTarget::Tag(name) => Some(SidebarGitAction::CheckoutTag(name.clone())),
            SidebarTarget::RemoteGroup
            | SidebarTarget::Remote(_)
            | SidebarTarget::Stash(_)
            | SidebarTarget::Worktree(_)
            | SidebarTarget::Submodule { .. } => None,
        }
    }

    /// Worktree rows switch on double click, like branches checkout on double click.
    fn switch_worktree_action(&self) -> Option<PathBuf> {
        match self.target.as_ref()? {
            SidebarTarget::Worktree(path) => Some(path.clone()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum SidebarStashAction {
    Apply,
    Pop,
    Drop,
}

#[derive(Clone, Debug)]
pub(crate) enum SidebarGitAction {
    CheckoutBranch(String),
    CheckoutRemoteBranch(String),
    CheckoutTag(String),
    DeleteTag(String),
    Stash {
        reference: String,
        action: SidebarStashAction,
    },
    RemoveWorktree(PathBuf),
    UpdateSubmodule(PathBuf),
}

/// Resolves double-clicking or checking out a remote branch like `origin/feat`
/// to `(local_branch_name, create_tracking)`.
pub(crate) fn resolve_remote_branch_checkout(
    snapshot: &git_core::RepoSnapshot,
    remote_branch: &str,
) -> Option<(String, bool)> {
    if let Some((local, _)) = snapshot
        .branch_upstreams
        .iter()
        .find(|(_, upstream)| upstream == remote_branch)
    {
        return Some((local.clone(), false));
    }
    let mut remote_names: Vec<&str> = snapshot
        .remotes
        .iter()
        .map(|remote| remote.name.as_str())
        .collect();
    remote_names.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    let short = remote_names
        .into_iter()
        .find_map(|remote| {
            remote_branch
                .strip_prefix(remote)
                .and_then(|rest| rest.strip_prefix('/'))
        })
        .or_else(|| remote_branch.split_once('/').map(|(_, rest)| rest))?;
    if short.is_empty() {
        return None;
    }
    let has_local = snapshot.branches.iter().any(|branch| branch == short);
    Some((short.to_owned(), !has_local))
}

impl SidebarGitAction {
    pub(crate) fn command_args(&self) -> Vec<String> {
        match self {
            Self::CheckoutBranch(name) => vec!["switch".into(), "--".into(), name.clone()],
            Self::CheckoutRemoteBranch(name) => {
                let short = name
                    .split_once('/')
                    .map(|(_, rest)| rest)
                    .filter(|rest| !rest.is_empty())
                    .unwrap_or(name.as_str());
                vec![
                    "switch".into(),
                    "-c".into(),
                    short.to_owned(),
                    "--track".into(),
                    format!("refs/remotes/{name}"),
                ]
            }
            Self::CheckoutTag(name) => vec![
                "switch".into(),
                "--detach".into(),
                "--".into(),
                name.clone(),
            ],
            Self::DeleteTag(name) => vec!["tag".into(), "-d".into(), "--".into(), name.clone()],
            Self::Stash { reference, action } => match action {
                SidebarStashAction::Apply => vec![
                    "stash".into(),
                    "apply".into(),
                    "--".into(),
                    reference.clone(),
                ],
                SidebarStashAction::Pop => {
                    vec!["stash".into(), "pop".into(), "--".into(), reference.clone()]
                }
                SidebarStashAction::Drop => vec![
                    "stash".into(),
                    "drop".into(),
                    "--".into(),
                    reference.clone(),
                ],
            },
            Self::RemoveWorktree(path) => vec![
                "worktree".into(),
                "remove".into(),
                "--".into(),
                path.display().to_string(),
            ],
            Self::UpdateSubmodule(path) => vec![
                "submodule".into(),
                "update".into(),
                "--init".into(),
                "--".into(),
                path.display().to_string(),
            ],
        }
    }

    pub(crate) fn busy_message(&self) -> String {
        match self {
            Self::CheckoutBranch(_) | Self::CheckoutRemoteBranch(_) | Self::CheckoutTag(_) => {
                crate::t!("commit.switching_branch").to_string()
            }
            Self::DeleteTag(_) => crate::t!("sidebar_menu.deleting_tag").to_string(),
            Self::Stash {
                action: SidebarStashAction::Apply,
                ..
            } => crate::t!("sidebar_menu.applying_stash").to_string(),
            Self::Stash {
                action: SidebarStashAction::Pop,
                ..
            } => crate::t!("sidebar_menu.popping_stash").to_string(),
            Self::Stash {
                action: SidebarStashAction::Drop,
                ..
            } => crate::t!("sidebar_menu.dropping_stash").to_string(),
            Self::RemoveWorktree(_) => crate::t!("sidebar_menu.removing_worktree").to_string(),
            Self::UpdateSubmodule(_) => crate::t!("sidebar_menu.updating_submodule").to_string(),
        }
    }

    pub(crate) fn success_message(&self) -> String {
        match self {
            Self::CheckoutBranch(_) | Self::CheckoutRemoteBranch(_) | Self::CheckoutTag(_) => {
                crate::t!("commit.branch_switched").to_string()
            }
            Self::DeleteTag(name) => crate::t!("sidebar_menu.tag_deleted", name = name).to_string(),
            Self::Stash {
                action: SidebarStashAction::Apply,
                ..
            } => crate::t!("sidebar_menu.stash_applied").to_string(),
            Self::Stash {
                action: SidebarStashAction::Pop,
                ..
            } => crate::t!("commit.stash_popped").to_string(),
            Self::Stash {
                action: SidebarStashAction::Drop,
                ..
            } => crate::t!("sidebar_menu.stash_dropped").to_string(),
            Self::RemoveWorktree(_) => crate::t!("sidebar_menu.worktree_removed").to_string(),
            Self::UpdateSubmodule(_) => crate::t!("sidebar_menu.submodule_updated").to_string(),
        }
    }

    pub(crate) fn is_dangerous(&self) -> bool {
        matches!(
            self,
            Self::DeleteTag(_)
                | Self::Stash {
                    action: SidebarStashAction::Drop,
                    ..
                }
                | Self::RemoveWorktree(_)
        )
    }

    pub(crate) fn confirmation(&self) -> (String, String, String) {
        match self {
            Self::DeleteTag(name) => (
                crate::t!("sidebar_menu.delete_tag_title").to_string(),
                crate::t!("sidebar_menu.delete_tag_description", name = name).to_string(),
                crate::t!("sidebar_menu.delete_tag").to_string(),
            ),
            Self::Stash { reference, .. } => (
                crate::t!("sidebar_menu.drop_stash_title").to_string(),
                crate::t!("sidebar_menu.drop_stash_description", reference = reference).to_string(),
                crate::t!("sidebar_menu.drop_stash").to_string(),
            ),
            Self::RemoveWorktree(path) => (
                crate::t!("sidebar_menu.remove_worktree_title").to_string(),
                crate::t!(
                    "sidebar_menu.remove_worktree_description",
                    path = path.display().to_string()
                )
                .to_string(),
                crate::t!("sidebar_menu.remove_worktree").to_string(),
            ),
            _ => unreachable!("only destructive sidebar actions have confirmations"),
        }
    }
}

type SelectSidebarEntry = Rc<dyn Fn(ElementId, &mut App)>;

#[derive(Clone)]
struct SidebarActions {
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    compact: bool,
}

#[derive(Clone)]
struct GroupCache {
    entries: Vec<SidebarEntry>,
    leaf_count: usize,
    filtered_leaf_count: usize,
    visible_entries: Rc<Vec<SidebarEntry>>,
    visible_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    scroll_handle: VirtualListScrollHandle,
}

impl GroupCache {
    fn from_entries(entries: Vec<SidebarEntry>) -> Self {
        let leaf_count = entries
            .iter()
            .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
            .count();
        Self {
            entries,
            leaf_count,
            filtered_leaf_count: leaf_count,
            visible_entries: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }

    fn rebuild_visible(
        &mut self,
        collapsed_folders: &HashSet<SidebarFolderId>,
        search_query: &str,
        rem_size: Pixels,
    ) {
        let trimmed = search_query.trim();
        let (visible, filtered_count) = if trimmed.is_empty() {
            let visible: Vec<SidebarEntry> = sidebar_branches::visible_rows(
                &self.entries,
                collapsed_folders,
                |entry| entry.folder.as_ref(),
                |entry| entry.depth,
            )
            .into_iter()
            .cloned()
            .collect();
            (visible, self.leaf_count)
        } else {
            filter_matching_entries(&self.entries, trimmed)
        };
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.filtered_leaf_count = filtered_count;
        self.visible_sizes = Rc::new(vec![row_size; visible.len()]);
        self.visible_entries = Rc::new(visible);
    }

    fn rebuild_sizes(&mut self, rem_size: Pixels) {
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.visible_sizes = Rc::new(vec![row_size; self.visible_entries.len()]);
    }
}

impl Default for GroupCache {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            leaf_count: 0,
            filtered_leaf_count: 0,
            visible_entries: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }
}

fn entry_matches_query(entry: &SidebarEntry, query: &str) -> bool {
    git_core::fuzzy_matches(&entry.search_text, query)
        || git_core::fuzzy_matches(&entry.label, query)
        || entry
            .suffix
            .as_ref()
            .is_some_and(|suffix| git_core::fuzzy_matches(suffix, query))
}

fn filter_matching_entries(entries: &[SidebarEntry], query: &str) -> (Vec<SidebarEntry>, usize) {
    let mut keep = vec![false; entries.len()];
    let mut folder_stack: Vec<(usize, usize)> = Vec::new();
    let mut matched_leaves = 0usize;

    for (index, entry) in entries.iter().enumerate() {
        while folder_stack
            .last()
            .is_some_and(|(depth, _)| *depth >= entry.depth)
        {
            folder_stack.pop();
        }
        if entry.folder.is_some() {
            folder_stack.push((entry.depth, index));
            continue;
        }
        if entry_matches_query(entry, query) {
            keep[index] = true;
            if entry.remote_host.is_none() {
                matched_leaves += 1;
            }
            for &(_, folder_index) in &folder_stack {
                keep[folder_index] = true;
            }
        }
    }

    let visible = entries
        .iter()
        .enumerate()
        .filter(|&(index, _)| keep[index])
        .map(|(_, entry)| entry.clone())
        .collect();
    (visible, matched_leaves)
}

struct SidebarCache {
    worktree: PathBuf,
    revision: u64,
    sidebar_fingerprint: Option<u64>,
    worktree_status_fingerprint: Option<u64>,
    grouping_separator: String,
    collapsed_folders: HashSet<SidebarFolderId>,
    search_query: String,
    rem_size: Pixels,
    groups: [GroupCache; 6],
    selected_id: Option<ElementId>,
}

fn worktree_status_fingerprint(tab: &RepoTab) -> Option<u64> {
    let snapshot = tab.snapshot.as_ref()?;
    let mut hasher = DefaultHasher::new();
    for wt in &snapshot.worktrees {
        wt.path.hash(&mut hasher);
        wt.is_main.hash(&mut hasher);
        wt.uncommitted_changes.hash(&mut hasher);
        wt.ahead.hash(&mut hasher);
        wt.behind.hash(&mut hasher);
    }
    Some(hasher.finish())
}

impl SidebarCache {
    fn new() -> Self {
        Self {
            worktree: PathBuf::new(),
            revision: u64::MAX,
            sidebar_fingerprint: None,
            worktree_status_fingerprint: None,
            grouping_separator: String::new(),
            collapsed_folders: HashSet::new(),
            search_query: String::new(),
            rem_size: px(0.),
            groups: std::array::from_fn(|_| GroupCache::default()),
            selected_id: None,
        }
    }

    fn sync(&mut self, tab: &RepoTab, key: &SidebarKey) {
        let sidebar_fingerprint = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.sidebar_fingerprint);
        let worktree_status_fp = worktree_status_fingerprint(tab);
        let entries_rebuilt = self.worktree != key.worktree
            || self.grouping_separator != key.grouping_separator
            || (self.revision != key.revision && self.sidebar_fingerprint != sidebar_fingerprint);
        let worktrees_updated = !entries_rebuilt
            && self.revision != key.revision
            && self.worktree_status_fingerprint != worktree_status_fp;
        if entries_rebuilt {
            let scroll_handles: [_; 6] =
                std::array::from_fn(|index| self.groups[index].scroll_handle.clone());
            self.groups = group_caches(tab, key);
            for (group, scroll_handle) in self.groups.iter_mut().zip(scroll_handles) {
                group.scroll_handle = scroll_handle;
            }
            self.revision = key.revision;
            self.worktree = key.worktree.clone();
            self.sidebar_fingerprint = sidebar_fingerprint;
            self.worktree_status_fingerprint = worktree_status_fp;
            self.grouping_separator = key.grouping_separator.clone();
        } else if worktrees_updated {
            let scroll_handle = self.groups[SidebarGroup::Worktrees.index()]
                .scroll_handle
                .clone();
            let mut updated_group = GroupCache::from_entries(worktree_entries_for(tab, key));
            updated_group.scroll_handle = scroll_handle;
            updated_group.rebuild_visible(&key.collapsed_folders, &key.search_query, key.rem_size);
            self.groups[SidebarGroup::Worktrees.index()] = updated_group;
            self.revision = key.revision;
            self.worktree_status_fingerprint = worktree_status_fp;
        }
        let folders_changed = self.collapsed_folders != key.collapsed_folders;
        let search_changed = self.search_query != key.search_query;
        let rem_changed = self.rem_size != key.rem_size;
        if entries_rebuilt || folders_changed || search_changed {
            for group in &mut self.groups {
                group.rebuild_visible(&key.collapsed_folders, &key.search_query, key.rem_size);
            }
            self.collapsed_folders = key.collapsed_folders.clone();
            self.search_query = key.search_query.clone();
            self.rem_size = key.rem_size;
        } else if rem_changed {
            for group in &mut self.groups {
                group.rebuild_sizes(key.rem_size);
            }
            self.rem_size = key.rem_size;
        }
        self.selected_id = self.selected_id.take().filter(|selected| {
            self.groups
                .iter()
                .flat_map(|group| &group.entries)
                .any(|entry| &entry.id == selected)
        });
    }

    fn select(&mut self, id: ElementId, cx: &mut Context<SidebarView>) {
        if self.selected_id.as_ref() == Some(&id) {
            return;
        }
        self.selected_id = Some(id);
        cx.notify();
    }
}

fn header_id(tab_id: u64, group: SidebarGroup) -> ElementId {
    ElementId::NamedInteger(format!("sidebar-header-{group:?}").into(), tab_id)
}

fn header_selector(group: SidebarGroup) -> &'static str {
    match group {
        SidebarGroup::Tags => "sidebar-header-tags",
        SidebarGroup::Stashes => "sidebar-header-stashes",
        SidebarGroup::Remote => "sidebar-header-remote",
        SidebarGroup::Local => "sidebar-header-local",
        SidebarGroup::Worktrees => "sidebar-header-worktrees",
        SidebarGroup::Submodules => "sidebar-header-submodules",
    }
}

fn entry_id(tab_id: u64, group: SidebarGroup, identity: &str) -> ElementId {
    ElementId::Name(format!("sidebar-entry-{tab_id}-{group:?}-{identity}").into())
}

fn submodule_path(work_dir: &Path, relative: &Path) -> Option<PathBuf> {
    submodule_target(work_dir, relative).filter(|path| path.exists())
}

fn submodule_target(work_dir: &Path, relative: &Path) -> Option<PathBuf> {
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        return None;
    }
    let work_dir = std::fs::canonicalize(work_dir).ok()?;
    let path = work_dir.join(relative);
    if path.exists() {
        let path = std::fs::canonicalize(path).ok()?;
        return (path != work_dir && path.starts_with(work_dir)).then_some(path);
    }
    let file_name = path.file_name()?;
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    parent
        .starts_with(work_dir)
        .then_some(parent.join(file_name))
}

fn branch_entries(
    tab_id: u64,
    group: SidebarGroup,
    rows: Vec<sidebar_branches::BranchRow>,
) -> Vec<SidebarEntry> {
    rows.into_iter()
        .map(|row| {
            let target = if let Some(host) = row.remote_host.clone() {
                Some(SidebarTarget::Remote(host))
            } else {
                row.folder
                    .is_none()
                    .then(|| SidebarTarget::Branch(row.identity.clone()))
            };
            // A leaf branch is a commit in the graph, so a click on it selects
            // that commit the same way a tag or a stash does; folders and
            // remote hosts only expand.
            let action = match (&row.folder, &target) {
                (Some(folder), _) => EntryAction::ToggleFolder(folder.clone()),
                (None, Some(SidebarTarget::Branch(_))) => EntryAction::Select,
                _ => EntryAction::Inert,
            };
            let search_text: SharedString = if row.folder.is_some() {
                row.accessibility_label.clone().into()
            } else {
                row.identity.clone().into()
            };
            SidebarEntry {
                id: entry_id(tab_id, group, &row.identity),
                group,
                label: row.label.into(),
                search_text,
                accessibility_label: row.accessibility_label.into(),
                tooltip: None,
                suffix: None,
                worktree_meta: None,
                active: row.active,
                depth: row.depth,
                folder: row.folder,
                remote_host: row.remote_host,
                action,
                target,
            }
        })
        .collect()
}

fn worktree_tooltip_text(worktree: &git_core::WorktreeInfo) -> SharedString {
    let kind = if worktree.is_main {
        crate::t!("worktree.main")
    } else {
        crate::t!("worktree.linked")
    };
    let mut parts = vec![format!("{kind} · {}", worktree.path.display())];
    if worktree.uncommitted_changes > 0 {
        parts.push(
            crate::t!(
                "worktree.status_uncommitted",
                count = worktree.uncommitted_changes
            )
            .to_string(),
        );
    }
    if worktree.ahead > 0 {
        parts.push(crate::t!("worktree.status_ahead", count = worktree.ahead).to_string());
    }
    if worktree.behind > 0 {
        parts.push(crate::t!("worktree.status_behind", count = worktree.behind).to_string());
    }
    parts.join(" · ").into()
}

fn worktree_entries_for(tab: &RepoTab, key: &SidebarKey) -> Vec<SidebarEntry> {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return Vec::new();
    };
    let active_worktree = &key.worktree;
    snapshot
        .worktrees
        .iter()
        .map(|worktree| {
            let label = worktree.branch.clone().unwrap_or_else(|| {
                worktree
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let dir_name = worktree
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let search_text = match dir_name.as_deref() {
                Some(dir) if dir != label => format!("{label} {dir}"),
                _ => label.clone(),
            };
            let tooltip = Some(worktree_tooltip_text(worktree));
            SidebarEntry {
                id: entry_id(
                    key.tab_id,
                    SidebarGroup::Worktrees,
                    &worktree.path.to_string_lossy(),
                ),
                group: SidebarGroup::Worktrees,
                accessibility_label: worktree.path.display().to_string().into(),
                label: label.into(),
                search_text: search_text.into(),
                tooltip,
                suffix: None,
                worktree_meta: Some(WorktreeEntryMeta {
                    is_main: worktree.is_main,
                    uncommitted_changes: worktree.uncommitted_changes,
                    ahead: worktree.ahead,
                    behind: worktree.behind,
                }),
                active: &worktree.path == active_worktree,
                depth: 0,
                folder: None,
                remote_host: None,
                action: EntryAction::Inert,
                target: Some(SidebarTarget::Worktree(worktree.path.clone())),
            }
        })
        .collect()
}

fn group_caches(tab: &RepoTab, key: &SidebarKey) -> [GroupCache; 6] {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return std::array::from_fn(|_| GroupCache::default());
    };
    let work_dir = &snapshot.context.work_dir;
    let tag_entries = snapshot.tags.iter().map(|tag| SidebarEntry {
        id: entry_id(key.tab_id, SidebarGroup::Tags, tag),
        group: SidebarGroup::Tags,
        label: tag.clone().into(),
        search_text: tag.clone().into(),
        accessibility_label: tag.clone().into(),
        tooltip: None,
        suffix: None,
        worktree_meta: None,
        active: false,
        depth: 0,
        folder: None,
        remote_host: None,
        action: EntryAction::Select,
        target: Some(SidebarTarget::Tag(tag.clone())),
    });
    let stash_entries = snapshot.stashes.iter().map(|stash| SidebarEntry {
        id: entry_id(key.tab_id, SidebarGroup::Stashes, &stash.reference),
        group: SidebarGroup::Stashes,
        label: stash.subject.clone().into(),
        search_text: format!("{} {}", stash.subject, stash.reference).into(),
        accessibility_label: format!("{}: {}", stash.reference, stash.subject).into(),
        tooltip: None,
        suffix: None,
        worktree_meta: None,
        active: false,
        depth: 0,
        folder: None,
        remote_host: None,
        action: EntryAction::Select,
        target: Some(SidebarTarget::Stash(stash.reference.clone())),
    });
    let remote_names: Vec<String> = snapshot
        .remotes
        .iter()
        .map(|remote| remote.name.clone())
        .collect();
    let remote_entries = branch_entries(
        key.tab_id,
        SidebarGroup::Remote,
        sidebar_branches::remote_rows(
            &snapshot.remote_branches,
            &remote_names,
            &key.grouping_separator,
        ),
    );
    let local_entries = branch_entries(
        key.tab_id,
        SidebarGroup::Local,
        sidebar_branches::local_rows(
            &snapshot.branches,
            &key.grouping_separator,
            &snapshot.branch,
        ),
    );
    let worktree_entries = worktree_entries_for(tab, key);
    let submodule_entries = snapshot.submodules.iter().filter_map(|relative| {
        let path = submodule_target(work_dir, Path::new(relative))?;
        let initialized = path.exists();
        Some(SidebarEntry {
            id: entry_id(key.tab_id, SidebarGroup::Submodules, relative),
            group: SidebarGroup::Submodules,
            label: relative.clone().into(),
            search_text: relative.clone().into(),
            accessibility_label: path.display().to_string().into(),
            tooltip: None,
            suffix: None,
            worktree_meta: None,
            active: false,
            depth: 0,
            folder: None,
            remote_host: None,
            action: EntryAction::OpenSubmodule {
                work_dir: work_dir.clone(),
                relative: relative.clone().into(),
                initialized,
            },
            target: Some(SidebarTarget::Submodule {
                work_dir: work_dir.clone(),
                relative: relative.clone().into(),
                initialized,
            }),
        })
    });
    [
        GroupCache::from_entries(local_entries),
        GroupCache::from_entries(remote_entries),
        GroupCache::from_entries(stash_entries.collect()),
        GroupCache::from_entries(tag_entries.collect()),
        GroupCache::from_entries(worktree_entries),
        GroupCache::from_entries(submodule_entries.collect()),
    ]
}

pub(crate) struct SidebarView {
    app: Option<WeakEntity<GitHunk>>,
    tab: Option<Entity<RepoTab>>,
    key: Option<SidebarKey>,
    search_input: Option<Entity<InputState>>,
    cache: SidebarCache,
    rail_group: Option<SidebarGroup>,
    context_menu_entry: Option<ElementId>,
}

impl SidebarView {
    pub(crate) fn new() -> Self {
        Self {
            app: None,
            tab: None,
            key: None,
            search_input: None,
            cache: SidebarCache::new(),
            rail_group: None,
            context_menu_entry: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_entry(&self) -> Option<&ElementId> {
        self.cache.selected_id.as_ref()
    }

    pub(crate) fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.context_menu_entry.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn select_entry(&mut self, id: ElementId, close_flyout: bool, cx: &mut Context<Self>) {
        self.cache.select(id, cx);
        if close_flyout {
            self.rail_group = None;
        }
        cx.notify();
    }
}

pub(crate) fn sync(view: &Entity<SidebarView>, app: &GitHunk, cx: &mut Context<GitHunk>) -> bool {
    let tab = app.active_tab();
    let separator = app.settings.branch_grouping_separator.cache_key();
    let search_input = app.sidebar_search_input.clone();
    let matches_current = {
        let current_view = view.read(cx);
        let key_matches = match (current_view.key.as_ref(), tab.as_ref()) {
            (Some(current), Some(tab)) => current.matches(tab.read(cx), separator, cx),
            (None, None) => true,
            _ => false,
        };
        key_matches && current_view.search_input.as_ref() == Some(&search_input)
    };
    if matches_current {
        return false;
    }
    let key = tab
        .as_ref()
        .map(|tab| SidebarKey::new(tab.read(cx), separator, cx));
    let app = cx.weak_entity();
    view.update(cx, |view, cx| {
        if view.app.is_none() {
            view.app = Some(app);
        }
        let search_input_changed = view.search_input.as_ref() != Some(&search_input);
        if search_input_changed {
            view.search_input = Some(search_input);
        }
        if view.key != key {
            let previous_key = view.key.clone();
            if previous_key.as_ref().is_some_and(|previous| {
                previous.tab_id != key.as_ref().map(|key| key.tab_id).unwrap_or(0)
                    || previous.worktree
                        != key
                            .as_ref()
                            .map(|key| key.worktree.clone())
                            .unwrap_or_default()
            }) {
                view.rail_group = None;
                view.context_menu_entry = None;
            }
            let collapsed_now = key.as_ref().is_some_and(|key| key.sidebar_collapsed);
            if !collapsed_now {
                view.rail_group = None;
            }
            view.tab = tab;
            if let (Some(tab), Some(key)) = (&view.tab, &key) {
                view.cache.sync(tab.read(cx), key);
            }
            view.key = key;
            cx.notify();
        } else if search_input_changed {
            cx.notify();
        }
    });
    true
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app_weak) = self.app.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = self.tab.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(key) = self.key.as_ref() else {
            return div().size_full().into_any_element();
        };
        let data = SidebarRenderData {
            key,
            groups: &self.cache.groups,
            search_input: self.search_input.as_ref(),
            selected_id: &self.cache.selected_id,
            context_menu_entry: &self.context_menu_entry,
        };
        render_sidebar(cx.entity(), tab, app_weak, data, window, cx)
    }
}

/// Placeholder rows for the sidebar while the repository is being opened.
///
/// It keeps the shape the sidebar is about to have — one expanded branch group
/// with a few rows, then the collapsed groups — so the panel does not change
/// height when the real list arrives.
fn sidebar_skeleton() -> gpui_kit::AnyElement {
    div()
        .debug_selector(|| "sidebar-loading".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .p_1()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h_7()
                        .px_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Skeleton::new()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded_sm()
                                .secondary(),
                        )
                        .child(Skeleton::new().w(px(58.0)).h(px(9.0)).rounded_sm()),
                )
                .children((0..5).map(|row| {
                    let width = 0.42 + ((row * 3) % 4) as f32 * 0.09;
                    div().h_6().pl(px(18.0)).pr_1().flex().items_center().child(
                        Skeleton::new()
                            .w(relative(width))
                            .h(px(9.0))
                            .rounded_sm()
                            .secondary(),
                    )
                })),
        )
        .children((0..8).map(|_| {
            div()
                .h_7()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Skeleton::new()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_sm()
                        .secondary(),
                )
                .child(Skeleton::new().w(px(70.0)).h(px(9.0)).rounded_sm())
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar<V: Render>(
    view_entity: Entity<SidebarView>,
    tab_entity: Entity<RepoTab>,
    app_weak: WeakEntity<GitHunk>,
    data: SidebarRenderData<'_>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let search_query = data.key.search_query.trim();
    let search_active = !search_query.is_empty();
    let total_matches: usize = data
        .groups
        .iter()
        .map(|group| group.filtered_leaf_count)
        .sum();
    let app_for_clear = app_weak.clone();
    let search_input = data.search_input;
    let selection_view = view_entity.clone();
    let tab_loading = {
        let tab = tab_entity.read(cx);
        tab.loading && tab.snapshot.is_none()
    };
    let body = if tab_loading {
        sidebar_skeleton()
    } else {
        render_groups(
            view_entity,
            tab_entity,
            app_weak,
            Rc::new(move |id, cx: &mut App| {
                selection_view.update(cx, |view, cx| {
                    view.select_entry(id, false, cx);
                });
            }),
            data,
            SidebarScope::Inline,
            window,
            cx,
        )
        .into_any_element()
    };
    div()
        .debug_selector(|| "workspace-sidebar".into())
        .size_full()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.border)
        .child(
            div()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .py_2()
                .px_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-control".into())
                        .key_context("SidebarSearch")
                        .on_action(move |_: &crate::ClearSidebarSearch, window, cx| {
                            app_for_clear
                                .update(cx, |app, cx| app.clear_sidebar_search(window, cx))
                                .ok();
                        })
                        .when_some(search_input, |this, search_input| {
                            this.child(
                                Input::new(search_input)
                                    .id("sidebar-search-input")
                                    .aria_label(crate::t!("sidebar.search_placeholder").to_string())
                                    .prefix(
                                        Icon::new(AssetIconName::Search)
                                            .size_3p5()
                                            .text_color(colors.muted_foreground),
                                    )
                                    .cleanable(true)
                                    .small()
                                    .w_full()
                                    .when(search_active, |input| {
                                        input.suffix(
                                            div()
                                                .debug_selector(|| "sidebar-search-count".into())
                                                .text_xs()
                                                .text_color(colors.muted_foreground)
                                                .whitespace_nowrap()
                                                .child(total_matches.to_string()),
                                        )
                                    }),
                            )
                        }),
                ),
        )
        .child(body)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_groups<V: Render>(
    owner: Entity<SidebarView>,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    data: SidebarRenderData<'_>,
    scope: SidebarScope,
    window: &mut Window,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let key = data.key;
    let search_active = !key.search_query.trim().is_empty();
    let total_matches: usize = data
        .groups
        .iter()
        .map(|group| group.filtered_leaf_count)
        .sum();
    if search_active && total_matches == 0 {
        let colors = cx.theme().colors;
        return div()
            .id(scope.id(("sidebar-groups", key.tab_id).into()))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .px_3()
            .child(
                div()
                    .debug_selector(|| "sidebar-search-empty".into())
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("sidebar.search_no_results").to_string()),
            );
    }

    let actions = SidebarActions {
        tab: tab.clone(),
        app: app.clone(),
        on_select,
        compact: false,
    };
    let mut groups = div()
        .id(scope.id(("sidebar-groups", key.tab_id).into()))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .p_1()
        .gap_1();
    let header_px = rems(HEADER_HEIGHT).to_pixels(window.rem_size());
    let row_px = rems(ROW_HEIGHT).to_pixels(window.rem_size());
    for group in GROUPS {
        let index = group.index();
        let cached = &data.groups[index];
        if search_active && cached.filtered_leaf_count == 0 {
            continue;
        }
        let collapsed = if search_active {
            false
        } else {
            key.collapsed_groups[index]
        };
        let count = if search_active {
            cached.filtered_leaf_count
        } else {
            cached.leaf_count
        };
        let mut section = div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .debug_selector(|| header_selector(group).to_string())
            .child(render_expanded_header(
                scope.id(header_id(key.tab_id, group)),
                group,
                count,
                collapsed,
                actions.clone(),
                owner.clone(),
                data.context_menu_entry.clone(),
                window,
                cx,
            ));
        if !collapsed && !cached.visible_entries.is_empty() {
            let max_height = header_px + row_px * cached.visible_entries.len() as f32;
            section = section
                .child(render_entries(
                    key,
                    group,
                    cached.visible_entries.clone(),
                    cached.visible_sizes.clone(),
                    cached.scroll_handle.clone(),
                    data.selected_id.clone(),
                    actions.clone(),
                    owner.clone(),
                    data.context_menu_entry.clone(),
                    scope,
                    cx,
                ))
                .flex_1()
                .max_h(max_height);
        } else {
            section = section.flex_none();
        }
        groups = groups.child(section);
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn render_entries<V: Render>(
    key: &SidebarKey,
    group: SidebarGroup,
    entries: Rc<Vec<SidebarEntry>>,
    sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    scroll_handle: VirtualListScrollHandle,
    selected_id: Option<ElementId>,
    actions: SidebarActions,
    owner: Entity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    scope: SidebarScope,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let tab = actions.tab;
    let app = actions.app;
    let on_select = actions.on_select;
    let compact = actions.compact;
    let search_query = SharedString::from(key.search_query.trim().to_owned());
    let visibility = key.history_visibility.clone();
    let scroll_owner = owner.clone();
    div()
        .w_full()
        .flex_1()
        .min_h_0()
        .on_scroll(move |event, _, cx| {
            // A trackpad reports scroll events with no travel, including right
            // after a two-finger click. Closing on those dismissed the menu the
            // same press had just opened, which looked like a flash.
            if scroll_delta_is_zero(event.delta) {
                return;
            }
            if scroll_owner.read(cx).context_menu_entry.is_some() {
                scroll_owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
            }
        })
        .child(
            v_virtual_list(
                cx.entity(),
                scope.id(ElementId::Name(
                    format!("sidebar-group-{}-{:?}", key.tab_id, group).into(),
                )),
                sizes,
                move |_, range, window, cx| {
                    entries
                        .get(range)
                        .map(|entries| {
                            entries
                                .iter()
                                .map(|entry| {
                                    render_entry(
                                        entry.clone(),
                                        scope.id(entry.id.clone()),
                                        selected_id.as_ref() == Some(&entry.id),
                                        compact,
                                        search_query.as_ref(),
                                        &visibility,
                                        tab.clone(),
                                        app.clone(),
                                        on_select.clone(),
                                        owner.downgrade(),
                                        context_menu_entry.clone(),
                                        window,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                },
            )
            .track_scroll(&scroll_handle),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_expanded_header<V: Render>(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    collapsed: bool,
    actions: SidebarActions,
    owner: Entity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let tab = actions.tab.clone();
    let app = actions.app.clone();
    let button = render_header(id.clone(), group, count, collapsed, actions, cx);
    if group != SidebarGroup::Remote {
        return button.into_any_element();
    }
    let header_group: SharedString = format!("sidebar-header:{id:?}").into();
    let entry_id = namespaced_id(&id, "sidebar-header-menu");
    let ui_state = window.use_keyed_state(namespaced_id(&id, "sidebar-header-ui"), cx, |_, cx| {
        let focus = cx.new(|cx| SidebarEntryFocus(cx.focus_handle()));
        SidebarEntryUiState {
            focus: focus.read(cx).0.clone(),
            menu: None,
            menu_at: point(px(0.), px(0.)),
            epoch: 0,
            bounds: Rc::new(Cell::new(Bounds::default())),
            deferred: None,
            subscription: None,
        }
    });
    let focus = ui_state.read(cx).focus.clone();
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    let row_bounds = ui_state.read(cx).bounds.clone();
    let bounds_slot = row_bounds;
    let add_label = crate::t!("sidebar.add_remote").to_string();
    let add_app = app.clone();
    let add_tab = tab.clone();
    let add_button = Button::new(namespaced_id(&id, "add-remote"))
        .icon(Icon::new(AssetIconName::Plus))
        .xsmall()
        .ghost()
        .focus_ring(false)
        .flex_none()
        .opacity(if open { 1. } else { 0. })
        .group_hover(header_group.clone(), |this| this.opacity(1.))
        .focus_visible(|this| this.opacity(1.))
        .debug_selector(|| "sidebar-remote-add".into())
        .accessibility_label(add_label.clone())
        .tooltip(add_label)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            crate::ui::remote_dialog::open_add_remote_dialog(&add_app, &add_tab, window, cx);
        });
    let pointer_owner = owner.downgrade();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &app, SidebarTarget::RemoteGroup);
    let keyboard_owner = owner.downgrade();
    let keyboard_entry = entry_id.clone();
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &app, SidebarTarget::RemoteGroup);
    let button = button
        .track_focus(&focus)
        .group(header_group)
        .child(
            canvas(move |bounds, _, _| bounds_slot.set(bounds), |_, _, _, _| {})
                .absolute()
                .size_full()
                .top_0()
                .left_0(),
        )
        .child(add_button)
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
            let Some(owner) = pointer_owner.upgrade() else {
                return;
            };
            open_sidebar_context_menu(
                owner,
                pointer_entry.clone(),
                pointer_state.clone(),
                pointer_target.clone(),
                event.position,
                window,
                cx,
            );
        })
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let menu_key = (key == "f10" && event.keystroke.modifiers.shift)
                || key == "menu"
                || key == "contextmenu";
            if !menu_key {
                return;
            }
            let Some(owner) = keyboard_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&keyboard_entry);
            cx.stop_propagation();
            window.prevent_default();
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            let row = keyboard_state.read(cx).bounds.get();
            open_sidebar_context_menu(
                owner,
                keyboard_entry.clone(),
                keyboard_state.clone(),
                keyboard_target.clone(),
                row.bottom_left(),
                window,
                cx,
            );
        });
    let menu = ui_state.read(cx).menu.clone();
    let menu_at = ui_state.read(cx).menu_at;
    if open && let Some(menu) = menu {
        return button
            .child(
                deferred(
                    anchored()
                        .position(menu_at)
                        .offset(point(px(2.), px(2.)))
                        .snap_to_window_with_margin(px(8.))
                        .anchor(Anchor::TopLeft)
                        .child(menu),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            )
            .into_any_element();
    }
    button.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_header(
    id: ElementId,
    group: SidebarGroup,
    count: usize,
    collapsed: bool,
    actions: SidebarActions,
    cx: &App,
) -> Button {
    let compact = actions.compact;
    let tab = actions.tab;
    let app = actions.app;
    let expanded = !collapsed;
    let title = group.title();
    let action = if expanded {
        crate::t!("sidebar.collapse_group")
    } else {
        crate::t!("sidebar.expand_group")
    };
    let colors = cx.theme().colors;
    let label = if compact {
        crate::t!("sidebar.show_group", title = title, count = count).to_string()
    } else {
        crate::t!("sidebar.group_action", action = action, title = title).to_string()
    };
    Button::new(id)
        .ghost()
        .xsmall()
        .focus_ring(false)
        .w_full()
        .h(rems(HEADER_HEIGHT))
        .flex_shrink_0()
        .border_1()
        .border_color(cx.theme().transparent)
        .focus_visible(|this| this.border_color(colors.ring))
        .when(compact, |this| {
            this.p_0()
                .gap_0()
                .justify_center()
                .selected(expanded)
                .child(
                    Icon::new(group.icon())
                        .size_3p5()
                        .flex_none()
                        .text_color(if expanded {
                            colors.accent_foreground
                        } else {
                            colors.muted_foreground
                        }),
                )
        })
        .when(!compact, |this| {
            let text_color = if expanded {
                colors.foreground
            } else {
                colors.muted_foreground
            };
            let icon_color = if expanded {
                colors.foreground.opacity(0.85)
            } else {
                colors.muted_foreground
            };
            this.px_2()
                .py_0()
                .gap_1()
                .text_color(text_color)
                .when(expanded, |this| this.bg(colors.accent.opacity(0.35)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(if expanded {
                                AssetIconName::ChevronDown
                            } else {
                                AssetIconName::ChevronRight
                            })
                            .size_3()
                            .flex_none()
                            .text_color(icon_color),
                        )
                        .child(
                            Icon::new(group.icon())
                                .size_3p5()
                                .flex_none()
                                .text_color(icon_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .text_start(cx)
                                .child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(if expanded {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .text_xs()
                                .font_weight(FontWeight::NORMAL)
                                .text_color(colors.muted_foreground)
                                .child(count.to_string()),
                        ),
                )
        })
        .accessibility_label(label)
        .aria_expanded(expanded)
        .on_click(move |_, _, cx| {
            if compact {
                return;
            }
            app.update(cx, |_, cx| {
                tab.update(cx, |tab, cx| {
                    tab.toggle_sidebar_group(group);
                    cx.notify();
                });
                cx.notify();
            })
            .ok();
        })
}

fn highlighted_sidebar_text(
    text: &SharedString,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
    selected_or_active: bool,
    colors: ThemeColor,
) -> gpui_kit::AnyElement {
    let query = query.trim();
    if query.is_empty() || text.is_empty() {
        return text.clone().into_any_element();
    }

    let ranges = sidebar_highlight_ranges(text.as_ref(), full_search_text, is_folder, query);
    if ranges.is_empty() {
        return text.clone().into_any_element();
    }

    let style = if selected_or_active {
        HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            background_color: Some(colors.primary.opacity(0.28)),
            ..Default::default()
        }
    } else {
        HighlightStyle {
            color: Some(colors.list_highlight_foreground),
            font_weight: Some(FontWeight::SEMIBOLD),
            background_color: Some(colors.list_highlight_foreground.opacity(0.14)),
            ..Default::default()
        }
    };
    StyledText::new(text.clone())
        .with_highlights(ranges.into_iter().map(|range| (range, style)))
        .into_any_element()
}

fn sidebar_highlight_ranges(
    text: &str,
    full_search_text: Option<&str>,
    is_folder: bool,
    query: &str,
) -> Vec<std::ops::Range<usize>> {
    if !is_folder && let Some(ranges) = git_core::fuzzy_match_ranges(text, query) {
        return ranges;
    }

    if !is_folder
        && let Some(full) = full_search_text
        && let Some(prefix_len) = full.len().checked_sub(text.len())
        && full.is_char_boundary(prefix_len)
        && &full[prefix_len..] == text
        && let Some(full_ranges) = git_core::fuzzy_match_ranges(full, query)
    {
        let projected: Vec<std::ops::Range<usize>> = full_ranges
            .into_iter()
            .filter_map(|range| {
                let end = range.end.checked_sub(prefix_len)?;
                if end == 0 {
                    return None;
                }
                let start = range.start.saturating_sub(prefix_len);
                (text.is_char_boundary(start) && text.is_char_boundary(end) && start < end)
                    .then_some(start..end)
            })
            .collect();
        if !projected.is_empty() {
            return projected;
        }
    }

    let mut token_ranges = Vec::new();
    for token in query.split_whitespace() {
        if let Some(ranges) = git_core::fuzzy_match_ranges(text, token) {
            token_ranges.extend(ranges);
        }
    }
    token_ranges.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));
    let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(token_ranges.len());
    for range in token_ranges {
        if let Some(last) = merged.last_mut()
            && last.end >= range.start
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryVisibilityState {
    Normal,
    Soloed,
    Hidden,
}

fn entry_visibility_state(
    entry: &SidebarEntry,
    visibility: &HistoryVisibility,
) -> EntryVisibilityState {
    if let Some(host) = &entry.remote_host {
        let target = VisibilityTarget::Remote(host.clone());
        if visibility.is_soloed(&target) {
            return EntryVisibilityState::Soloed;
        }
        if visibility.is_hidden(&target) {
            return EntryVisibilityState::Hidden;
        }
        return EntryVisibilityState::Normal;
    }
    if let Some(SidebarTarget::Branch(name)) = &entry.target {
        if entry.group == SidebarGroup::Remote {
            let branch_target = VisibilityTarget::RemoteBranch(name.clone());
            if visibility.is_soloed(&branch_target) {
                return EntryVisibilityState::Soloed;
            }
            let host_hidden = name.split_once('/').is_some_and(|(remote, _)| {
                visibility.is_hidden(&VisibilityTarget::Remote(remote.to_owned()))
            });
            if visibility.is_hidden(&branch_target) || host_hidden {
                return EntryVisibilityState::Hidden;
            }
        } else if entry.group == SidebarGroup::Local {
            let branch_target = VisibilityTarget::LocalBranch(name.clone());
            if visibility.is_soloed(&branch_target) {
                return EntryVisibilityState::Soloed;
            }
            if visibility.is_hidden(&branch_target) {
                return EntryVisibilityState::Hidden;
            }
        }
    }
    EntryVisibilityState::Normal
}

fn compact_status_count(count: usize) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

fn entry_leading_icon(
    group: SidebarGroup,
    worktree_meta: Option<WorktreeEntryMeta>,
    selected_or_active: bool,
    colors: ThemeColor,
) -> Icon {
    match (group, worktree_meta) {
        (SidebarGroup::Worktrees, Some(meta)) => {
            if meta.is_main {
                Icon::new(AssetIconName::House)
                    .size_3()
                    .flex_none()
                    .when(!selected_or_active, |icon| {
                        icon.text_color(colors.muted_foreground)
                    })
            } else {
                Icon::new(AssetIconName::FolderGit2)
                    .size_3()
                    .flex_none()
                    .when(!selected_or_active, |icon| icon.text_color(colors.primary))
            }
        }
        _ => Icon::new(group.icon()).size_3().flex_none(),
    }
}

fn render_worktree_indicators(
    meta: WorktreeEntryMeta,
    selected_or_active: bool,
    colors: ThemeColor,
) -> Option<gpui_kit::AnyElement> {
    if meta.ahead == 0 && meta.behind == 0 && meta.uncommitted_changes == 0 {
        return None;
    }
    let mut row = div()
        .flex_none()
        .h_full()
        .flex()
        .items_center()
        .gap_1p5()
        .text_xs();
    if meta.ahead > 0 {
        row = row.child(
            div()
                .flex_none()
                .text_color(if selected_or_active {
                    colors.accent_foreground
                } else {
                    colors.info
                })
                .child(format!("{}↑", compact_status_count(meta.ahead))),
        );
    }
    if meta.behind > 0 {
        row = row.child(
            div()
                .flex_none()
                .text_color(if selected_or_active {
                    colors.accent_foreground
                } else {
                    colors.muted_foreground
                })
                .child(format!("{}↓", compact_status_count(meta.behind))),
        );
    }
    if meta.uncommitted_changes > 0 {
        let color = if selected_or_active {
            colors.accent_foreground
        } else {
            colors.warning
        };
        row = row.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0p5()
                .text_color(color)
                .child(Icon::new(AssetIconName::FilePenLine).size_3())
                .child(compact_status_count(meta.uncommitted_changes)),
        );
    }
    Some(row.into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn render_entry<V: Render>(
    entry: SidebarEntry,
    element_id: ElementId,
    selected: bool,
    compact: bool,
    search_query: &str,
    visibility: &HistoryVisibility,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    owner: WeakEntity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let row_group: SharedString = format!("sidebar-row:{element_id:?}").into();
    let menu_open = context_menu_entry.as_ref() == Some(&entry.id);
    let visibility_state = entry_visibility_state(&entry, visibility);
    let selection_id = entry.id.clone();
    let group = entry.group;
    let action = entry.action.clone();
    let folder = entry.folder.clone();
    let is_remote_host = entry.remote_host.is_some();
    let search_active = !search_query.is_empty();
    let expanded = folder
        .as_ref()
        .is_some_and(|folder| search_active || !tab.read(cx).is_sidebar_folder_collapsed(folder));
    let depth = entry.depth;
    let suffix = entry.suffix.clone();
    let accessibility_label = if folder.is_some() {
        let action = if expanded {
            crate::t!("sidebar.collapse_group")
        } else {
            crate::t!("sidebar.expand_group")
        };
        crate::t!(
            "sidebar.group_action",
            action = action,
            title = entry.accessibility_label
        )
        .to_string()
    } else {
        entry.accessibility_label.to_string()
    };
    let accessibility_label = if entry.target.is_some() {
        crate::t!("sidebar_menu.context_action", name = accessibility_label).to_string()
    } else {
        accessibility_label
    };
    let click_tab = tab.clone();
    let click_target = entry.target.clone();
    let click_app = app.clone();
    let checkout_action = entry.checkout_action();
    let switch_worktree_path = entry.switch_worktree_action();
    let checkout_owner = owner.clone();
    let worktree_owner = owner.clone();
    let button = Button::new(element_id.clone())
        .ghost()
        .xsmall()
        .focus_ring(false)
        .w_full()
        .h(rems(ROW_HEIGHT))
        .border_1()
        .border_color(cx.theme().transparent)
        .focus_visible(|this| this.border_color(colors.ring))
        .when(compact, |this| this.p_2().gap_0())
        .when(!compact, |this| {
            this.pl(rems(entry_left_padding_rems(depth, folder.is_some())))
                .pr_2()
                .py_0()
        })
        .text_xs()
        .text_color(colors.foreground)
        .when(selected || entry.active, |this| {
            this.bg(colors.accent).text_color(colors.accent_foreground)
        })
        .when(
            !selected && !entry.active && visibility_state == EntryVisibilityState::Hidden,
            |this| this.text_color(colors.muted_foreground),
        )
        .accessibility_label(accessibility_label.clone())
        .when_some(folder.clone(), |this, _| this.aria_expanded(expanded))
        .map(|this| {
            if compact && folder.is_none() {
                this.tooltip(accessibility_label)
            } else if let Some(tooltip) = entry.tooltip.clone() {
                this.tooltip(tooltip)
            } else {
                this
            }
        })
        .on_click(move |event, window, cx| {
            if event.click_count() == 2
                && let Some(action) = checkout_action.clone()
            {
                let worktree = click_tab.read(cx).active_worktree.clone();
                let checkout_tab = click_tab.clone();
                click_app
                    .update(cx, move |app, cx| {
                        app.run_sidebar_git_action(checkout_tab, action, worktree, window, cx);
                    })
                    .ok();
                checkout_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
                            cx.notify();
                        }
                    })
                    .ok();
                return;
            }
            if event.click_count() == 2
                && let Some(path) = switch_worktree_path.clone()
            {
                let tab_id = click_tab.read(cx).id;
                click_app
                    .update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
                    .ok();
                worktree_owner
                    .update(cx, |view, cx| {
                        if view.rail_group.is_some() {
                            view.rail_group = None;
                            cx.notify();
                        }
                    })
                    .ok();
                return;
            }
            if matches!(&action, EntryAction::OpenSubmodule { .. }) && event.click_count() != 2 {
                return;
            }
            match &action {
                EntryAction::Select => {
                    on_select(selection_id.clone(), cx);
                    // Branches, tags and stashes are commits in the graph, so
                    // the click jumps to the commit behind the row.
                    let jump = click_target.as_ref().and_then(|target| {
                        let tab = click_tab.read(cx);
                        let snapshot = tab.snapshot.as_ref()?;
                        let oid = match target {
                            SidebarTarget::Branch(name) | SidebarTarget::Tag(name) => {
                                snapshot.ref_tip(name)?
                            }
                            SidebarTarget::Stash(reference) => snapshot.stash_tip(reference)?,
                            _ => return None,
                        };
                        Some((tab.id, oid))
                    });
                    if let Some((tab_id, oid)) = jump {
                        click_app
                            .update(cx, |app, cx| app.reveal_sidebar_commit(tab_id, oid, cx))
                            .ok();
                    }
                }
                EntryAction::Inert => {}
                EntryAction::ToggleFolder(folder) => {
                    let folder = folder.clone();
                    click_app
                        .update(cx, |_, cx| {
                            click_tab.update(cx, |tab, cx| {
                                tab.toggle_sidebar_folder(folder);
                                cx.notify();
                            });
                            cx.notify();
                        })
                        .ok();
                }
                EntryAction::OpenSubmodule {
                    work_dir,
                    relative,
                    initialized,
                } => {
                    if *initialized && let Some(path) = submodule_path(work_dir, relative) {
                        let tab_id = click_tab.read(cx).id;
                        click_app
                            .update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                            .ok();
                    }
                }
            }
        })
        .when(folder.is_some() || is_remote_host, |this| {
            let leading_icon = if is_remote_host {
                Icon::new(AssetIconName::Globe)
                    .size_3()
                    .flex_none()
                    .text_color(colors.muted_foreground)
            } else {
                Icon::new(if expanded {
                    AssetIconName::FolderOpen
                } else {
                    AssetIconName::Folder
                })
                .size_3()
                .flex_none()
                .text_color(colors.muted_foreground)
            };
            if compact || folder.is_none() {
                this.child(leading_icon)
            } else {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .gap_1()
                        .child(
                            Icon::new(if expanded {
                                AssetIconName::ChevronDown
                            } else {
                                AssetIconName::ChevronRight
                            })
                            .size_3()
                            .flex_none()
                            .text_color(colors.muted_foreground),
                        )
                        .child(leading_icon),
                )
            }
        })
        .when(folder.is_none() && !is_remote_host, |this| {
            this.child(entry_leading_icon(
                group,
                entry.worktree_meta,
                selected || entry.active,
                colors,
            ))
        })
        .when(!compact, |this| {
            let selected_or_active = selected || entry.active;
            let full_search_text = (!search_query.is_empty() && entry.search_text != entry.label)
                .then_some(entry.search_text.as_ref());
            let label = highlighted_sidebar_text(
                &entry.label,
                full_search_text,
                folder.is_some(),
                search_query,
                selected_or_active,
                colors,
            );
            this.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_start(cx)
                    .child(div().w_full().truncate().child(label)),
            )
        })
        .when(
            !compact && visibility_state != EntryVisibilityState::Normal,
            |this| {
                let (icon_name, icon_color) = match visibility_state {
                    EntryVisibilityState::Soloed => (AssetIconName::Eye, colors.success),
                    EntryVisibilityState::Hidden => {
                        (AssetIconName::EyeOff, colors.muted_foreground)
                    }
                    EntryVisibilityState::Normal => unreachable!(),
                };
                this.child(
                    Icon::new(icon_name)
                        .size_3()
                        .flex_none()
                        .text_color(icon_color),
                )
            },
        )
        .when(!compact, |this| {
            let selected_or_active = selected || entry.active;
            let indicators = entry
                .worktree_meta
                .and_then(|meta| render_worktree_indicators(meta, selected_or_active, colors));
            this.when_some(indicators, |this, indicators| this.child(indicators))
                .when_some(suffix, |this, suffix| {
                    let suffix_el = highlighted_sidebar_text(
                        &suffix,
                        None,
                        false,
                        search_query,
                        selected_or_active,
                        colors,
                    );
                    this.child(
                        div()
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .text_color(colors.muted_foreground)
                            .child(suffix_el),
                    )
                })
        });
    let Some(target) = entry.target.clone() else {
        return button.into_any_element();
    };
    let entry_id = entry.id.clone();
    let ui_state = window.use_keyed_state(
        namespaced_id(&element_id, "sidebar-entry-ui"),
        cx,
        |_, cx| {
            let focus = cx.new(|cx| SidebarEntryFocus(cx.focus_handle()));
            SidebarEntryUiState {
                focus: focus.read(cx).0.clone(),
                menu: None,
                menu_at: point(px(0.), px(0.)),
                epoch: 0,
                bounds: Rc::new(Cell::new(Bounds::default())),
                deferred: None,
                subscription: None,
            }
        },
    );
    let focus = ui_state.read(cx).focus.clone();
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    // The keyboard path has no pointer to anchor to, so the row records where
    // it was painted and the menu opens against that box instead.
    let row_bounds = ui_state.read(cx).bounds.clone();
    let bounds_slot = row_bounds.clone();
    let button = button.child(
        canvas(move |bounds, _, _| bounds_slot.set(bounds), |_, _, _, _| {})
            .absolute()
            .size_full()
            .top_0()
            .left_0(),
    );
    let keyboard_owner = owner.clone();
    let keyboard_entry = entry_id.clone();
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &app, target.clone());
    let pointer_owner = owner.clone();
    let pointer_entry = entry_id.clone();
    let pointer_state = ui_state.clone();
    let pointer_target = menu_target_for(&tab, &app, target.clone());
    let button = button
        .track_focus(&focus)
        .group(row_group.clone())
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // A context-menu press always (re)opens the menu at the pointer,
            // even when this row's menu is already the open one.
            cx.stop_propagation();
            window.prevent_default();
            let Some(owner) = pointer_owner.upgrade() else {
                return;
            };
            open_sidebar_context_menu(
                owner,
                pointer_entry.clone(),
                pointer_state.clone(),
                pointer_target.clone(),
                event.position,
                window,
                cx,
            );
        })
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            let menu_key = (key == "f10" && event.keystroke.modifiers.shift)
                || key == "menu"
                || key == "contextmenu";
            if !menu_key {
                return;
            }
            let Some(owner) = keyboard_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&keyboard_entry);
            cx.stop_propagation();
            window.prevent_default();
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            let row = keyboard_state.read(cx).bounds.get();
            open_sidebar_context_menu(
                owner,
                keyboard_entry.clone(),
                keyboard_state.clone(),
                keyboard_target.clone(),
                row.bottom_left(),
                window,
                cx,
            );
        });
    let more_label = crate::t!("sidebar.more_actions").to_string();
    let menu_button_target = menu_target_for(&tab, &app, target.clone());
    let menu_button_owner = owner.clone();
    let menu_button_entry = entry_id.clone();
    let menu_button_state = ui_state.clone();
    let menu_button = Button::new(namespaced_id(&element_id, "sidebar-entry-menu"))
        .icon(Icon::new(AssetIconName::EllipsisVertical))
        .xsmall()
        .ghost()
        .focus_ring(false)
        .flex_none()
        .opacity(if menu_open { 1. } else { 0. })
        .group_hover(row_group, |this| this.opacity(1.))
        .focus_visible(|this| this.opacity(1.))
        .accessibility_label(more_label.clone())
        .tooltip(more_label)
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            let Some(owner) = menu_button_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&menu_button_entry);
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            open_sidebar_context_menu(
                owner,
                menu_button_entry.clone(),
                menu_button_state.clone(),
                menu_button_target.clone(),
                event.position(),
                window,
                cx,
            );
        });
    let button = button.when(!compact, |this| this.child(menu_button));
    let menu = ui_state.read(cx).menu.clone();
    let menu_at = ui_state.read(cx).menu_at;
    if open && let Some(menu) = menu {
        // The menu is drawn as a deferred layer anchored in window space, so
        // the list's clipping and scrolling cannot cut it off, and a press
        // anywhere else reaches the menu's own dismiss handling.
        return button
            .child(
                deferred(
                    anchored()
                        .position(menu_at)
                        .offset(point(px(2.), px(2.)))
                        .snap_to_window_with_margin(px(8.))
                        .anchor(Anchor::TopLeft)
                        .child(menu),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY),
            )
            .into_any_element();
    }
    button.into_any_element()
}

fn menu_target_for(
    tab: &Entity<RepoTab>,
    app: &WeakEntity<GitHunk>,
    target: SidebarTarget,
) -> SidebarMenuTarget {
    SidebarMenuTarget {
        app: app.clone(),
        tab: tab.clone(),
        worktree: PathBuf::new(),
        target,
    }
}

#[allow(clippy::too_many_arguments)]
fn open_sidebar_context_menu(
    owner: Entity<SidebarView>,
    entry_id: ElementId,
    state: Entity<SidebarEntryUiState>,
    mut target: SidebarMenuTarget,
    at: gpui_kit::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    target.worktree = target.tab.read(cx).active_worktree.clone();
    let epoch = state.update(cx, |state, _| {
        state.menu_at = at;
        state.epoch += 1;
        state.epoch
    });
    owner.update(cx, |view, cx| {
        view.context_menu_entry = Some(entry_id.clone());
        cx.notify();
    });
    // The press that opens a context menu is dispatched before its frame is
    // painted, and building plus focusing the menu there races with focus
    // handling. Deferring it to the next effect cycle is what gpui-component's
    // own context menu does.
    window.defer(cx, move |window, cx| {
        if owner.read(cx).context_menu_entry.as_ref() != Some(&entry_id) {
            return;
        }
        let dismiss_state = state.downgrade();
        state.update(cx, |state, cx| {
            if state.epoch != epoch {
                return;
            }
            // One row draws one menu: a second open replaces the first.
            state.menu = None;
            state.deferred = None;
            // Registering as a deferred popup keeps an enclosing flyout from
            // dismissing itself while this menu is being used.
            state.deferred = Some(gpui_kit::base::GlobalState::register_deferred_popover(cx));
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                build_sidebar_context_menu(menu, &target, window, cx)
            });
            let menu_focus = menu.focus_handle(cx);
            let dismiss_owner = owner.clone();
            let dismiss_entry = entry_id.clone();
            let dismiss_focus = state.focus.clone();
            state.subscription =
                Some(
                    window.subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                        // A menu replaced by a newer one on the same row is not the
                        // menu this dismissal belongs to, so it must not close it.
                        let current = dismiss_state
                            .upgrade()
                            .is_some_and(|state| state.read(cx).epoch == epoch);
                        if !current {
                            return;
                        }
                        // Only take focus back when the menu was still holding it:
                        // an action may have opened a dialog and focused its input,
                        // and that focus must survive the menu closing.
                        let restore = window
                            .focused(cx)
                            .is_none_or(|focused| focused == menu_focus);
                        dismiss_owner.update(cx, |view, cx| {
                            if view.context_menu_entry.as_ref() == Some(&dismiss_entry) {
                                view.context_menu_entry = None;
                                cx.notify();
                            }
                        });
                        let _ = dismiss_state.update(cx, |state, _| {
                            state.menu = None;
                            state.deferred = None;
                        });
                        if restore {
                            dismiss_focus.focus(window, cx);
                        }
                    }),
                );
            menu.focus_handle(cx).focus(window, cx);
            state.menu = Some(menu);
            cx.notify();
        });
        // The row state owns the menu, but the row is painted by the sidebar,
        // so the sidebar is what has to redraw for it to show up.
        owner.update(cx, |_, cx| cx.notify());
    });
}

struct SidebarEntryFocus(FocusHandle);

impl Focusable for SidebarEntryFocus {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

/// Per-row menu state. The menu lives here rather than inside a `Popover` so
/// that `SidebarView::context_menu_entry` is the only thing that decides
/// whether a menu is open.
struct SidebarEntryUiState {
    focus: FocusHandle,
    menu: Option<Entity<PopupMenu>>,
    /// Where the menu's top-left corner goes, in window coordinates.
    menu_at: gpui_kit::Point<Pixels>,
    /// Bumped on every open, so a dismissal left over from a replaced menu
    /// cannot close the one that replaced it.
    epoch: u64,
    /// The row's painted bounds, the anchor for a keyboard-opened menu.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Held while open so anything that steps aside for popups, such as an
    /// enclosing flyout, knows this menu is up.
    deferred: Option<gpui_kit::base::DeferredPopover>,
    subscription: Option<Subscription>,
}

#[derive(Clone)]
struct SidebarMenuTarget {
    app: WeakEntity<GitHunk>,
    tab: Entity<RepoTab>,
    worktree: PathBuf,
    target: SidebarTarget,
}

impl SidebarMenuTarget {
    fn is_active(&self, cx: &App) -> bool {
        self.app
            .upgrade()
            .is_some_and(|app| self.is_active_with(app.read(cx), cx))
    }

    fn is_active_with(&self, app: &GitHunk, cx: &App) -> bool {
        app.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            sidebar_scope_matches(
                tab.id,
                &tab.active_worktree,
                self.tab.read(cx).id,
                &self.worktree,
            )
        })
    }

    fn can_run(&self, action: &SidebarGitAction, cx: &App) -> bool {
        self.app
            .upgrade()
            .is_some_and(|app| self.can_run_with(app.read(cx), action, cx))
    }

    fn can_run_with(&self, app: &GitHunk, action: &SidebarGitAction, cx: &App) -> bool {
        if !self.is_active_with(app, cx) || self.tab.read(cx).busy.is_some() {
            return false;
        }
        let tab = self.tab.read(cx);
        let current = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str());
        match action {
            SidebarGitAction::RemoveWorktree(path) => tab.active_worktree != *path,
            SidebarGitAction::CheckoutBranch(branch) => current != Some(branch.as_str()),
            SidebarGitAction::CheckoutRemoteBranch(remote_branch) => tab
                .snapshot
                .as_ref()
                .and_then(|snapshot| resolve_remote_branch_checkout(snapshot, remote_branch))
                .is_some_and(|(local_branch, create_tracking)| {
                    create_tracking || current != Some(local_branch.as_str())
                }),
            SidebarGitAction::CheckoutTag(_)
            | SidebarGitAction::DeleteTag(_)
            | SidebarGitAction::Stash { .. }
            | SidebarGitAction::UpdateSubmodule(_) => true,
        }
    }
}

fn sidebar_scope_matches(
    active_tab_id: u64,
    active_worktree: &Path,
    tab_id: u64,
    worktree: &Path,
) -> bool {
    active_tab_id == tab_id && active_worktree == worktree
}

fn scroll_delta_is_zero(delta: gpui_kit::ScrollDelta) -> bool {
    match delta {
        gpui_kit::ScrollDelta::Pixels(delta) => delta == point(px(0.), px(0.)),
        gpui_kit::ScrollDelta::Lines(delta) => delta == point(0., 0.),
    }
}

fn namespaced_id(id: &ElementId, namespace: &str) -> ElementId {
    match id {
        ElementId::Name(name) => ElementId::Name(format!("{namespace}:{name}").into()),
        ElementId::NamedInteger(name, value) => {
            ElementId::Name(format!("{namespace}:{name}:{value}").into())
        }
        id => ElementId::Name(format!("{namespace}:{id:?}").into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn sidebar_menu_action(
    label: String,
    icon: AssetIconName,
    target: &SidebarMenuTarget,
    action: SidebarGitAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let _ = target.app.update(cx, |app, cx| {
                if target.can_run_with(app, &action, cx) {
                    app.run_sidebar_git_action(
                        target.tab.clone(),
                        action.clone(),
                        target.worktree.clone(),
                        window,
                        cx,
                    );
                }
            });
        })
}

fn copy_sidebar_path(target: &SidebarMenuTarget, path: &Path, cx: &mut gpui_kit::App) {
    if !target.is_active(cx) {
        return;
    }
    target.tab.update(cx, |tab, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            path.display().to_string(),
        ));
        tab.notice = Some(crate::t!("sidebar_menu.path_copied").to_string());
        cx.notify();
    });
}

/// The tip commit a branch row stands for, so the row can reuse the commit
/// actions that are already valid for that commit.
fn branch_tip_oid(tab: &RepoTab, branch: &str) -> Option<[u8; 20]> {
    let snapshot = tab.snapshot.as_ref()?;
    snapshot
        .branch_tips
        .iter()
        .find(|(name, _)| name == branch)
        .map(|(_, oid)| *oid)
}

/// A branch row and its tip commit are the same object to the user, so the row
/// shows exactly the menu the graph shows for that commit.
fn build_branch_commit_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    tip: [u8; 20],
    branch_name: String,
    app: Entity<GitHunk>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let scope = crate::ui::commit_menu::CommitMenuScope::new(target.tab.read(cx));
    crate::ui::commit_menu::build(
        menu,
        app,
        target.tab.clone(),
        scope,
        Some(tip),
        Some(branch_name),
        None,
        window,
        cx,
    )
}

pub(crate) fn build_stash_context_menu(
    menu: PopupMenu,
    app: WeakEntity<GitHunk>,
    tab: Entity<RepoTab>,
    worktree: PathBuf,
    reference: String,
    window: &mut Window,
    cx: &gpui_kit::App,
) -> PopupMenu {
    let width = rems(20.).to_pixels(window.rem_size());
    let mut menu = menu
        .min_w(width)
        .max_h(rems(28.).to_pixels(window.rem_size()))
        .scrollable(true);
    let target = SidebarMenuTarget {
        app,
        tab,
        worktree,
        target: SidebarTarget::Stash(reference.clone()),
    };
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    for (label, icon, action) in [
        (
            crate::t!("sidebar_menu.apply_stash", reference = &reference).to_string(),
            AssetIconName::ArrowDownToLine,
            SidebarStashAction::Apply,
        ),
        (
            crate::t!("sidebar_menu.pop_stash", reference = &reference).to_string(),
            AssetIconName::CornerDownLeft,
            SidebarStashAction::Pop,
        ),
    ] {
        let action = SidebarGitAction::Stash {
            reference: reference.clone(),
            action,
        };
        menu = menu.item(sidebar_menu_action(
            label,
            icon,
            &target,
            action.clone(),
            busy_or_stale || !target.can_run(&action, cx),
        ));
    }
    let drop = SidebarGitAction::Stash {
        reference: reference.clone(),
        action: SidebarStashAction::Drop,
    };
    menu.separator().item(sidebar_menu_action(
        crate::t!("sidebar_menu.drop_stash", reference = &reference).to_string(),
        AssetIconName::TriangleAlert,
        &target,
        drop.clone(),
        busy_or_stale || !target.can_run(&drop, cx),
    ))
}

fn build_sidebar_context_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    if let SidebarTarget::Branch(name) = &target.target
        && let Some(tip) = branch_tip_oid(target.tab.read(cx), name)
        && let Some(app) = target.app.upgrade()
    {
        return build_branch_commit_menu(menu, target, tip, name.clone(), app, window, cx);
    }
    if let SidebarTarget::Stash(reference) = &target.target {
        return build_stash_context_menu(
            menu,
            target.app.clone(),
            target.tab.clone(),
            target.worktree.clone(),
            reference.clone(),
            window,
            cx,
        );
    }
    let width = rems(20.).to_pixels(window.rem_size());
    let mut menu = menu
        .min_w(width)
        .max_h(rems(28.).to_pixels(window.rem_size()))
        .scrollable(true);
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    match &target.target {
        SidebarTarget::RemoteGroup => {
            let add_app = target.app.clone();
            let add_tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("sidebar.add_remote").to_string())
                    .icon(Icon::new(AssetIconName::Plus))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        crate::ui::remote_dialog::open_add_remote_dialog(
                            &add_app, &add_tab, window, cx,
                        );
                    }),
            );
        }
        SidebarTarget::Remote(name) => {
            let tab_read = target.tab.read(cx);
            let remote_info = tab_read
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.remotes.iter().find(|remote| &remote.name == name))
                .cloned()
                .unwrap_or_else(|| git_core::RemoteInfo {
                    name: name.clone(),
                    fetch_url: String::new(),
                    push_url: None,
                });
            let visibility = tab_read.history_visibility();
            let remote_target = VisibilityTarget::Remote(name.clone());
            let is_hidden = visibility.is_hidden(&remote_target);
            let is_soloed = visibility.is_soloed(&remote_target);
            let active_only = !target.is_active(cx) || tab_read.busy.is_some();

            let fetch_app = target.app.clone();
            let fetch_tab = target.tab.clone();
            let fetch_name = name.clone();
            let edit_app = target.app.clone();
            let edit_tab = target.tab.clone();
            let edit_info = remote_info.clone();
            let remove_app = target.app.clone();
            let remove_tab = target.tab.clone();
            let remove_name = name.clone();
            let hide_app = target.app.clone();
            let hide_tab = target.tab.clone();
            let hide_target = remote_target.clone();
            let solo_app = target.app.clone();
            let solo_tab = target.tab.clone();
            let solo_target = remote_target;
            let copy_target = target.clone();
            let copy_url = remote_info.fetch_url.clone();

            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.fetch_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::CloudDownload))
                    .disabled(busy_or_stale)
                    .on_click(move |_, _, cx| {
                        let _ = fetch_app.update(cx, |app, cx| {
                            app.fetch_remote(fetch_tab.clone(), fetch_name.clone(), cx);
                        });
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.edit_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Pencil))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        crate::ui::remote_dialog::open_edit_remote_dialog(
                            &edit_app, &edit_tab, &edit_info, window, cx,
                        );
                    }),
                )
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.remove_remote", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Trash))
                    .disabled(busy_or_stale)
                    .on_click(move |_, window, cx| {
                        crate::ui::remote_dialog::confirm_remove_remote(
                            &remove_app,
                            &remove_tab,
                            remove_name.clone(),
                            window,
                            cx,
                        );
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(if is_hidden {
                        crate::t!("sidebar_menu.show").to_string()
                    } else {
                        crate::t!("sidebar_menu.hide").to_string()
                    })
                    .icon(Icon::new(if is_hidden {
                        AssetIconName::Eye
                    } else {
                        AssetIconName::EyeOff
                    }))
                    .disabled(active_only)
                    .on_click(move |_, _, cx| {
                        let _ = hide_app.update(cx, |app, cx| {
                            app.toggle_hide(&hide_tab, hide_target.clone(), cx);
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(if is_soloed {
                        crate::t!("sidebar_menu.stop_solo").to_string()
                    } else {
                        crate::t!("sidebar_menu.solo").to_string()
                    })
                    .icon(Icon::new(AssetIconName::Eye))
                    .disabled(active_only)
                    .on_click(move |_, _, cx| {
                        let _ = solo_app.update(cx, |app, cx| {
                            app.toggle_solo(&solo_tab, solo_target.clone(), cx);
                        });
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(
                        crate::t!("sidebar_menu.copy_remote_link", name = name).to_string(),
                    )
                    .icon(Icon::new(AssetIconName::Copy))
                    .disabled(!target.is_active(cx) || copy_url.trim().is_empty())
                    .on_click(move |_, _, cx| {
                        if !copy_target.is_active(cx) {
                            return;
                        }
                        let link =
                            git_core::remote_web_url(&copy_url).unwrap_or_else(|| copy_url.clone());
                        copy_target.tab.update(cx, |tab, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                link.clone(),
                            ));
                            tab.notice =
                                Some(crate::t!("sidebar_menu.remote_link_copied").to_string());
                            cx.notify();
                        });
                    }),
                );
        }
        // A branch row resolves to the commit menu of its tip above, so this
        // arm only runs when the snapshot carries no ref for the row.
        SidebarTarget::Branch(name) => {
            menu = menu.item(
                PopupMenuItem::new(
                    crate::t!("sidebar_menu.invalid_ref", reference = name).to_string(),
                )
                .icon(Icon::new(AssetIconName::TriangleAlert))
                .disabled(true),
            );
        }
        SidebarTarget::Tag(name) => {
            let checkout = SidebarGitAction::CheckoutTag(name.clone());
            let delete = SidebarGitAction::DeleteTag(name.clone());
            menu = menu
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.checkout_tag", name = name).to_string(),
                    AssetIconName::Tag,
                    target,
                    checkout.clone(),
                    busy_or_stale || !target.can_run(&checkout, cx),
                ))
                .separator()
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.delete_tag", name = name).to_string(),
                    AssetIconName::TriangleAlert,
                    target,
                    delete.clone(),
                    busy_or_stale || !target.can_run(&delete, cx),
                ));
        }
        SidebarTarget::Stash(_) => unreachable!("handled above"),
        SidebarTarget::Worktree(path) => {
            let remove = SidebarGitAction::RemoveWorktree(path.clone());
            let open_target = target.clone();
            let open_path = path.clone();
            let copy_target = target.clone();
            let copy_path = path.clone();
            let current = target.tab.read(cx).active_worktree == *path;
            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "sidebar_menu.open_worktree",
                            path = path.display().to_string()
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(AssetIconName::FolderOpen))
                    .disabled(busy_or_stale || current)
                    .on_click(move |_, _, cx| {
                        let _ = open_target.app.update(cx, |app, cx| {
                            if open_target.is_active_with(app, cx)
                                && open_target.tab.read(cx).busy.is_none()
                            {
                                let tab_id = open_target.tab.read(cx).id;
                                app.switch_worktree(tab_id, open_path.clone(), cx);
                            }
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.copy_path").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(busy_or_stale)
                        .on_click(move |_, _, cx| copy_sidebar_path(&copy_target, &copy_path, cx)),
                )
                .separator()
                .item(sidebar_menu_action(
                    crate::t!(
                        "sidebar_menu.remove_worktree",
                        path = path.display().to_string()
                    )
                    .to_string(),
                    AssetIconName::TriangleAlert,
                    target,
                    remove.clone(),
                    busy_or_stale || !target.can_run(&remove, cx),
                ));
        }
        SidebarTarget::Submodule {
            work_dir,
            relative,
            initialized,
        } => {
            let update = SidebarGitAction::UpdateSubmodule(relative.clone());
            let open_target = target.clone();
            let open_work_dir = work_dir.clone();
            let open_relative = relative.clone();
            let can_open = *initialized && submodule_path(work_dir, relative).is_some();
            let copy_target = target.clone();
            let copy_relative = relative.clone();
            menu = menu
                .item(
                    PopupMenuItem::new(
                        crate::t!(
                            "sidebar_menu.open_submodule",
                            path = relative.display().to_string()
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(AssetIconName::FolderOpen))
                    .disabled(busy_or_stale || !can_open)
                    .on_click(move |_, _, cx| {
                        let _ = open_target.app.update(cx, |app, cx| {
                            if open_target.is_active_with(app, cx)
                                && open_target.tab.read(cx).busy.is_none()
                                && let Some(path) = submodule_path(&open_work_dir, &open_relative)
                            {
                                app.open_repository(path, cx);
                            }
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(crate::t!("sidebar_menu.copy_path").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(busy_or_stale)
                        .on_click(move |_, _, cx| {
                            copy_sidebar_path(&copy_target, &copy_relative, cx)
                        }),
                )
                .item(sidebar_menu_action(
                    crate::t!(
                        "sidebar_menu.update_submodule",
                        path = relative.display().to_string()
                    )
                    .to_string(),
                    AssetIconName::RefreshCw,
                    target,
                    update.clone(),
                    busy_or_stale || !target.can_run(&update, cx),
                ));
        }
    }
    menu
}

pub fn render_collapsed(
    sidebar_view: &Entity<SidebarView>,
    app: &mut GitHunk,
    window: &mut Window,
    cx: &mut Context<GitHunk>,
) -> impl IntoElement + use<> {
    let Some(tab) = app.active_tab() else {
        return div().into_any_element();
    };
    let view = sidebar_view.read(cx);
    let Some(key) = view.key.clone() else {
        return div().into_any_element();
    };
    let groups = view.cache.groups.clone();
    let rail_group = view.rail_group;
    let search_active = !key.search_query.trim().is_empty();
    let colors = cx.theme().colors;
    let app_weak = cx.weak_entity();
    let view_entity = sidebar_view.clone();

    let rem_size = window.rem_size();
    // Keep rail flyouts inside the workspace band: below the command toolbar
    // and above the status bar, using Popover's native `boundary` clamp.
    let workspace_top = px(34.) + rems(2.).to_pixels(rem_size);
    let statusbar_height = rems(1.75).to_pixels(rem_size);
    let flyout_margin = px(8.);
    let workspace_bounds = Bounds {
        origin: point(flyout_margin, workspace_top),
        size: gpui_kit::size(
            window.viewport_size().width - flyout_margin * 2.,
            window.viewport_size().height - workspace_top - statusbar_height,
        ),
    };

    let rail = div()
        .debug_selector(|| "workspace-sidebar-collapsed".into())
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .p_1()
        .gap_1()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.border);
    let mut rail_groups = div().flex().flex_col().flex_1().min_h_0().gap_1();
    let actions = SidebarActions {
        tab: tab.clone(),
        app: app_weak.clone(),
        on_select: Rc::new({
            let view = view_entity.clone();
            move |id, cx: &mut App| {
                view.update(cx, |view, cx| view.cache.select(id, cx));
            }
        }),
        compact: true,
    };
    for group in GROUPS {
        let index = group.index();
        let cached = &groups[index];
        let open = rail_group == Some(group);
        let count = if search_active {
            cached.filtered_leaf_count
        } else {
            cached.leaf_count
        };
        let header = render_header(
            header_id(key.tab_id, group),
            group,
            count,
            !open,
            actions.clone(),
            cx,
        );
        let header = if (search_active && cached.visible_entries.is_empty())
            || cached.entries.is_empty()
        {
            header.into_any_element()
        } else {
            let flyout_view = view_entity.clone();
            let flyout_tab = tab.clone();
            let flyout_app = app_weak.clone();

            let open_owner = view_entity.clone();
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .min_h_0()
                .min_w_0()
                .debug_selector(|| header_selector(group).to_string())
                .child(
                    Popover::new(ElementId::Name(
                        format!("sidebar-group-flyout-{}-{group:?}", key.tab_id).into(),
                    ))
                    .anchor(Anchor::LeftCenter)
                    .offset(px(6.))
                    .boundary(workspace_bounds)
                    .open(open)
                    .trigger(header)
                    .trigger_style(StyleRefinement::default().w_full().flex_shrink_0())
                    .on_open_change(move |open, _, cx| {
                        let open = *open;
                        open_owner.update(cx, |view, cx| {
                            if open {
                                view.rail_group = Some(group);
                            } else if view.rail_group == Some(group) {
                                view.rail_group = None;
                                // Its rows leave the tree with the flyout, so any
                                // menu they were showing goes with them.
                                view.context_menu_entry = None;
                            } else {
                                return;
                            }
                            cx.notify();
                        });
                    })
                    .content(move |_, window, cx| {
                        let rem_size = window.rem_size();
                        let (
                            flyout_key,
                            visible_entries,
                            visible_sizes,
                            flyout_count,
                            scroll_handle,
                            selected_id,
                            context_menu_entry,
                        ) = {
                            let view = flyout_view.read(cx);
                            let cached = &view.cache.groups[group.index()];
                            let flyout_key = view.key.clone().expect("sidebar key");
                            let flyout_count = if flyout_key.search_query.trim().is_empty() {
                                cached.leaf_count
                            } else {
                                cached.filtered_leaf_count
                            };
                            (
                                flyout_key,
                                cached.visible_entries.clone(),
                                cached.visible_sizes.clone(),
                                flyout_count,
                                cached.scroll_handle.clone(),
                                view.cache.selected_id.clone(),
                                view.context_menu_entry.clone(),
                            )
                        };
                        // Pin the surface to the full workspace band so the
                        // flyout does not shrink for small groups. The popover
                        // surface pads 0.75rem per side, so the body takes the
                        // rest and the list absorbs whatever is left over.
                        let flyout_height = (workspace_bounds.size.height
                            - rems(1.5).to_pixels(rem_size))
                        .max(rems(ROW_HEIGHT).to_pixels(rem_size));
                        let select_view = flyout_view.clone();
                        let flyout_actions = SidebarActions {
                            tab: flyout_tab.clone(),
                            app: flyout_app.clone(),
                            on_select: Rc::new(move |id, cx: &mut App| {
                                select_view.update(cx, |view, cx| view.select_entry(id, true, cx));
                            }),
                            compact: false,
                        };
                        div()
                            .debug_selector(|| "workspace-sidebar-group-flyout".into())
                            .w(rems(18.).to_pixels(rem_size))
                            .h(flyout_height)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(cx.theme().colors.foreground)
                                            .child(group.title()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().colors.muted_foreground)
                                            .child(flyout_count.to_string()),
                                    ),
                            )
                            .child(render_entries(
                                &flyout_key,
                                group,
                                visible_entries,
                                visible_sizes,
                                scroll_handle,
                                selected_id,
                                flyout_actions,
                                flyout_view.clone(),
                                context_menu_entry,
                                SidebarScope::Rail,
                                cx,
                            ))
                    }),
                )
                .into_any_element()
        };
        rail_groups = rail_groups.child(header);
    }
    rail.child(rail_groups).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use git_core::{RepoContext, RepoSnapshot, StashInfo, WorktreeInfo};

    fn key(tab: &RepoTab) -> SidebarKey {
        SidebarKey {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
            revision: tab.sidebar_revision(),
            collapsed_groups: GROUPS.map(|group| tab.is_sidebar_group_collapsed(group)),
            sidebar_collapsed: tab.is_sidebar_collapsed(),
            rem_size: px(16.),
            theme: ThemeMode::Dark,
            locale: crate::i18n::current(),
            grouping_separator: "/".to_owned(),
            collapsed_folders: tab.collapsed_sidebar_folders().clone(),
            search_query: tab.sidebar_search_query().to_owned(),
            history_visibility: tab.history_visibility().clone(),
        }
    }

    fn repo_dir() -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp/sidebar-repository");
        std::fs::create_dir_all(path.join("vendor/lib")).expect("create sidebar fixture");
        path
    }

    fn tab() -> RepoTab {
        let repo = repo_dir();
        let mut tab = RepoTab::new(7, repo.clone());
        tab.apply_snapshot(RepoSnapshot {
            context: RepoContext {
                work_dir: repo.clone(),
                git_dir: repo.join(".git"),
                common_dir: repo.join(".git"),
                parent_stack: Vec::new(),
            },
            branch: "main".into(),
            head: None,
            branches: vec!["main".into(), "feature".into()],
            remote_branches: vec!["origin/main".into()],
            tags: vec!["v1".into(), "v2".into()],
            branch_tips: Vec::new(),
            tag_tips: Vec::new(),
            branch_upstreams: Vec::new(),
            remotes: Vec::new(),
            remote_url: None,
            refs_fingerprint: 1,
            sidebar_fingerprint: 1,
            stashes: vec![StashInfo {
                oid: [1; 20],
                reference: "stash@{0}".into(),
                subject: "Saved work".into(),
            }],
            worktrees: vec![WorktreeInfo {
                path: repo,
                branch: Some("main".into()),
                is_current: true,
                is_main: true,
                uncommitted_changes: 0,
                ahead: 0,
                behind: 0,
            }],
            submodules: vec!["vendor/lib".into()],
            changes: Vec::new(),
        });
        tab
    }

    #[test]
    fn collapsing_a_group_reuses_cached_entries_and_keeps_all_headers() {
        let tab = tab();
        let mut cache = SidebarCache::new();
        cache.sync(&tab, &key(&tab));
        assert_eq!(
            cache
                .groups
                .iter()
                .map(|group| group.entries.len())
                .sum::<usize>(),
            9
        );
        assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
        let tags = cache.groups[SidebarGroup::Tags.index()].entries.as_ptr();
        let locals = cache.groups[SidebarGroup::Local.index()].entries.as_ptr();

        let mut tab = tab;
        tab.toggle_sidebar_group(SidebarGroup::Tags);
        let key = key(&tab);
        cache.sync(&tab, &key);

        assert_eq!(
            cache.groups[SidebarGroup::Tags.index()].entries.as_ptr(),
            tags
        );
        assert_eq!(
            cache.groups[SidebarGroup::Local.index()].entries.as_ptr(),
            locals
        );
        assert_eq!(GROUPS.len(), 6);
        assert_eq!(
            GROUPS,
            [
                SidebarGroup::Local,
                SidebarGroup::Remote,
                SidebarGroup::Stashes,
                SidebarGroup::Tags,
                SidebarGroup::Worktrees,
                SidebarGroup::Submodules,
            ]
        );
        for (expected_index, group) in GROUPS.into_iter().enumerate() {
            assert_eq!(group.index(), expected_index);
        }
        assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
    }

    #[test]
    fn collapsing_a_group_does_not_collapse_the_sidebar() {
        let mut tab = tab();
        tab.toggle_sidebar();
        tab.toggle_sidebar_group(SidebarGroup::Local);

        assert!(tab.is_sidebar_collapsed());
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Local));
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
    }

    #[test]
    fn sidebar_cache_refreshes_when_non_ref_data_changes() {
        let mut tab = tab();
        let mut cache = SidebarCache::new();
        cache.sync(&tab, &key(&tab));
        let stashes = cache.groups[SidebarGroup::Stashes.index()].entries.as_ptr();

        tab.apply_snapshot(tab.snapshot.clone().expect("test snapshot"));
        cache.sync(&tab, &key(&tab));
        assert_eq!(
            cache.groups[SidebarGroup::Stashes.index()].entries.as_ptr(),
            stashes
        );

        let mut snapshot = tab.snapshot.clone().expect("test snapshot");
        snapshot.stashes[0].subject = "Updated stash".into();
        snapshot.sidebar_fingerprint += 1;
        tab.apply_snapshot(snapshot);
        cache.sync(&tab, &key(&tab));
        assert_eq!(
            cache.groups[SidebarGroup::Stashes.index()].entries[0].label,
            "Updated stash"
        );
    }

    #[test]
    fn submodule_paths_stay_inside_the_repository() {
        let repo = repo_dir();
        let outside = repo.with_file_name("sidebar-outside");
        std::fs::create_dir_all(&outside).expect("create outside fixture");

        assert_eq!(
            submodule_path(&repo, Path::new("vendor/lib")),
            std::fs::canonicalize(repo.join("vendor/lib")).ok()
        );
        assert_eq!(submodule_path(&repo, Path::new("")), None);
        assert_eq!(submodule_path(&repo, Path::new("../sidebar-outside")), None);
        assert_eq!(submodule_path(&repo, &outside), None);
    }

    #[cfg(unix)]
    #[test]
    fn submodule_paths_reject_symlinks_outside_the_repository() {
        use std::os::unix::fs::symlink;

        let repo = repo_dir();
        let outside = repo.with_file_name("sidebar-outside");
        std::fs::create_dir_all(&outside).expect("create outside fixture");
        let link = repo.join("escape");
        if link.exists() {
            std::fs::remove_file(&link).expect("remove old symlink fixture");
        }
        symlink(&outside, &link).expect("create symlink fixture");

        assert_eq!(submodule_path(&repo, Path::new("escape")), None);
    }

    #[test]
    fn rail_ids_are_stable_and_do_not_conflict_with_inline_ids() {
        let entry = entry_id(7, SidebarGroup::Local, "main");
        let header = header_id(7, SidebarGroup::Tags);
        assert_eq!(SidebarScope::Inline.id(entry.clone()), entry);
        assert_ne!(SidebarScope::Rail.id(entry.clone()), entry);
        assert_eq!(
            SidebarScope::Rail.id(entry.clone()),
            SidebarScope::Rail.id(entry.clone())
        );
        assert_ne!(SidebarScope::Rail.id(header), SidebarScope::Rail.id(entry));
    }

    #[test]
    fn only_leaf_entries_have_context_menu_targets() {
        let mut tab = tab();
        let mut snapshot = tab.snapshot.clone().expect("test snapshot");
        snapshot.branches = vec!["main".into(), "feature/one".into(), "feature/two".into()];
        tab.apply_snapshot(snapshot);
        let groups = group_caches(&tab, &key(&tab));
        let folders: Vec<_> = groups
            .iter()
            .flat_map(|group| &group.entries)
            .filter(|entry| entry.folder.is_some())
            .collect();

        assert!(!folders.is_empty());
        for folder in folders {
            if folder.remote_host.is_some() {
                assert!(matches!(folder.target, Some(SidebarTarget::Remote(_))));
            } else {
                assert!(folder.target.is_none());
            }
            assert!(matches!(folder.action, EntryAction::ToggleFolder(_)));
        }
        for leaf in groups
            .iter()
            .flat_map(|group| &group.entries)
            .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
        {
            assert!(leaf.target.is_some());
            assert!(matches!(
                leaf.action,
                EntryAction::Inert | EntryAction::Select | EntryAction::OpenSubmodule { .. }
            ));
        }
    }

    #[test]
    fn branch_and_tag_rows_select_on_click_and_checkout_on_double_click() {
        let tab = tab();
        let groups = group_caches(&tab, &key(&tab));

        for group in [
            SidebarGroup::Local,
            SidebarGroup::Remote,
            SidebarGroup::Tags,
        ] {
            let leaves: Vec<&SidebarEntry> = groups[group.index()]
                .entries
                .iter()
                .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
                .collect();
            assert!(!leaves.is_empty());
            for leaf in leaves {
                // A single click jumps to the commit; the double click still
                // checks the branch or tag out.
                assert!(matches!(leaf.action, EntryAction::Select));
                match (leaf.group, leaf.target.as_ref(), leaf.checkout_action()) {
                    (
                        SidebarGroup::Local,
                        Some(SidebarTarget::Branch(name)),
                        Some(SidebarGitAction::CheckoutBranch(branch)),
                    ) => assert_eq!(&branch, name),
                    (
                        SidebarGroup::Remote,
                        Some(SidebarTarget::Branch(name)),
                        Some(SidebarGitAction::CheckoutRemoteBranch(branch)),
                    ) => assert_eq!(&branch, name),
                    (
                        SidebarGroup::Tags,
                        Some(SidebarTarget::Tag(tag)),
                        Some(SidebarGitAction::CheckoutTag(name)),
                    ) => assert_eq!(&name, tag),
                    _ => panic!("branch and tag rows must derive a checkout action"),
                }
            }
        }

        let local = &groups[SidebarGroup::Local.index()].entries;
        let main = local
            .iter()
            .find(|entry| entry.label == "main")
            .expect("current branch row");
        assert!(main.active, "current branch stays highlighted");
        assert!(
            !local
                .iter()
                .any(|entry| entry.label == "feature" && entry.active)
        );

        let remote = &groups[SidebarGroup::Remote.index()].entries;
        let remote_leaf = remote
            .iter()
            .find(|entry| entry.label == "main")
            .expect("remote branch row");
        assert_eq!(
            remote_leaf
                .checkout_action()
                .map(|action| action.command_args()),
            Some(SidebarGitAction::CheckoutRemoteBranch("origin/main".into()).command_args())
        );

        let tags = &groups[SidebarGroup::Tags.index()].entries;
        assert_eq!(
            tags[0]
                .checkout_action()
                .map(|action| action.command_args()),
            Some(SidebarGitAction::CheckoutTag("v1".into()).command_args())
        );
    }

    #[test]
    fn non_branch_rows_keep_their_click_actions() {
        let tab = tab();
        let groups = group_caches(&tab, &key(&tab));

        let stash = &groups[SidebarGroup::Stashes.index()].entries[0];
        assert!(matches!(stash.action, EntryAction::Select));
        assert!(stash.checkout_action().is_none());

        let worktree = &groups[SidebarGroup::Worktrees.index()].entries[0];
        assert!(matches!(worktree.action, EntryAction::Inert));
        assert!(worktree.checkout_action().is_none());
        assert!(worktree.switch_worktree_action().is_some());

        let submodule = &groups[SidebarGroup::Submodules.index()].entries[0];
        assert!(matches!(
            submodule.action,
            EntryAction::OpenSubmodule { .. }
        ));
        assert!(submodule.checkout_action().is_none());

        let remote_folder = groups[SidebarGroup::Remote.index()]
            .entries
            .iter()
            .find(|entry| entry.folder.is_some())
            .expect("remote folder row");
        assert!(matches!(remote_folder.action, EntryAction::ToggleFolder(_)));
        assert!(remote_folder.checkout_action().is_none());
    }

    #[test]
    fn menu_scope_rejects_other_tabs_and_worktrees() {
        assert!(sidebar_scope_matches(
            7,
            Path::new("/repo"),
            7,
            Path::new("/repo")
        ));
        assert!(!sidebar_scope_matches(
            8,
            Path::new("/repo"),
            7,
            Path::new("/repo")
        ));
        assert!(!sidebar_scope_matches(
            7,
            Path::new("/other"),
            7,
            Path::new("/repo")
        ));
    }

    #[test]
    fn git_action_arguments_keep_refs_and_paths_as_separate_operands() {
        assert_eq!(
            SidebarGitAction::CheckoutBranch("--orphan".into()).command_args(),
            vec!["switch", "--", "--orphan"]
        );
        assert_eq!(
            SidebarGitAction::DeleteTag("v1".into()).command_args(),
            vec!["tag", "-d", "--", "v1"]
        );
        assert_eq!(
            SidebarGitAction::Stash {
                reference: "stash@{0}".into(),
                action: SidebarStashAction::Drop,
            }
            .command_args(),
            vec!["stash", "drop", "--", "stash@{0}"]
        );
        assert_eq!(
            SidebarGitAction::RemoveWorktree(PathBuf::from("/repo/work tree")).command_args(),
            vec!["worktree", "remove", "--", "/repo/work tree"]
        );
    }

    #[test]
    fn destructive_git_actions_require_confirmation() {
        assert!(SidebarGitAction::DeleteTag("v1".into()).is_dangerous());
        assert!(
            SidebarGitAction::Stash {
                reference: "stash@{0}".into(),
                action: SidebarStashAction::Drop,
            }
            .is_dangerous()
        );
        assert!(SidebarGitAction::RemoveWorktree(PathBuf::from("/repo")).is_dangerous());
        assert!(!SidebarGitAction::CheckoutBranch("main".into()).is_dangerous());
        assert!(
            !SidebarGitAction::Stash {
                reference: "stash@{0}".into(),
                action: SidebarStashAction::Apply,
            }
            .is_dangerous()
        );
    }

    #[test]
    fn rail_flyout_selection_closes_the_flyout_without_changing_the_rail() {
        gpui_kit::run_test_once(
            0,
            Box::new(|dispatcher| {
                let mut cx = gpui_kit::TestAppContext::build(
                    dispatcher.clone(),
                    Some("sidebar-rail-flyout-selection"),
                );
                let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
                let view = cx.new(|_| SidebarView::new());
                let entry = entry_id(7, SidebarGroup::Local, "main");
                cx.update(|cx| {
                    view.update(cx, |view, cx| {
                        view.rail_group = Some(SidebarGroup::Tags);
                        view.select_entry(entry.clone(), true, cx);
                        assert_eq!(view.rail_group, None);
                        assert_eq!(view.cache.selected_id, Some(entry.clone()));
                        assert!(view.key.is_none());

                        view.rail_group = Some(SidebarGroup::Tags);
                        view.select_entry(entry.clone(), false, cx);
                        assert_eq!(view.rail_group, Some(SidebarGroup::Tags));
                        assert_eq!(view.cache.selected_id, Some(entry));
                        assert!(view.key.is_none());
                    });
                });
                cx.run_until_parked();
                cx.update(|cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
                drop(cx);
                dispatcher.drain_tasks();
            }),
        );
    }

    #[test]
    fn entry_ids_are_stable_across_refreshes_and_unique_across_groups_and_tabs() {
        let mut tab = tab();
        let first = group_caches(&tab, &key(&tab));
        tab.apply_snapshot(tab.snapshot.clone().expect("test snapshot"));
        let refreshed = group_caches(&tab, &key(&tab));
        assert_eq!(first[0].entries[0].id, refreshed[0].entries[0].id);

        let other_tab = RepoTab::new(8, PathBuf::from("/repo"));
        let other = group_caches(&tab, &key(&other_tab));
        assert_ne!(first[0].entries[0].id, other[0].entries[0].id);
        assert_ne!(first[0].entries[0].id, first[3].entries[0].id);
    }

    #[test]
    fn tree_indentation_aligns_sibling_icons_and_indents_nested_leaves() {
        assert_eq!(entry_left_padding_rems(0, false), 1.75);
        for depth in 0..=4 {
            assert_eq!(
                entry_left_padding_rems(depth, true) + TREE_DISCLOSURE_SLOT,
                entry_left_padding_rems(depth, false)
            );
            assert!(
                entry_left_padding_rems(depth + 1, false)
                    > entry_left_padding_rems(depth, true) + TREE_DISCLOSURE_SLOT
            );
        }
    }

    #[test]
    fn sidebar_cache_search_filters_counts_and_preserves_ancestor_folders() {
        let mut tab = tab();
        tab.apply_snapshot(RepoSnapshot {
            branches: vec![
                "main".into(),
                "feature/login".into(),
                "20260115-dev-featSampleItemsPanelSimpleBatchEdit".into(),
            ],
            tags: vec!["v1.0.0".into(), "release-batch".into()],
            ..tab.snapshot.clone().unwrap()
        });
        tab.set_sidebar_search_query("batch".into());
        let mut cache = SidebarCache::new();
        let search_key = SidebarKey {
            grouping_separator: "-".into(),
            ..key(&tab)
        };
        cache.sync(&tab, &search_key);

        let local = &cache.groups[SidebarGroup::Local.index()];
        assert_eq!(local.filtered_leaf_count, 1);
        assert_eq!(local.visible_entries.len(), 3);
        assert_eq!(local.visible_entries[0].label, "20260115");
        assert_eq!(local.visible_entries[1].label, "dev");
        assert_eq!(
            local.visible_entries[2].label,
            "featSampleItemsPanelSimpleBatchEdit"
        );

        let tags = &cache.groups[SidebarGroup::Tags.index()];
        assert_eq!(tags.filtered_leaf_count, 1);
        assert_eq!(tags.visible_entries[0].label, "release-batch");

        let ranges = sidebar_highlight_ranges(
            "featSampleItemsPanelSimpleBatchEdit",
            Some("20260115-dev-featSampleItemsPanelSimpleBatchEdit"),
            false,
            "dev batch",
        );
        assert_eq!(ranges, vec![26..31]);
    }

    #[test]
    fn remote_host_rows_are_excluded_from_leaf_counts_and_reflect_visibility() {
        let mut tab = tab();
        let mut snapshot = tab.snapshot.clone().expect("test snapshot");
        snapshot.remotes = vec![
            git_core::RemoteInfo {
                name: "empty".into(),
                fetch_url: "https://example.invalid/empty.git".into(),
                push_url: None,
            },
            git_core::RemoteInfo {
                name: "origin".into(),
                fetch_url: "https://example.invalid/origin.git".into(),
                push_url: None,
            },
        ];
        tab.apply_snapshot(snapshot);
        tab.toggle_solo(VisibilityTarget::Remote("origin".into()));
        let initial_key = key(&tab);
        let groups = group_caches(&tab, &initial_key);
        let remote_group = &groups[SidebarGroup::Remote.index()];
        assert_eq!(remote_group.leaf_count, 1);
        assert_eq!(remote_group.entries.len(), 3);
        assert_eq!(
            entry_visibility_state(&remote_group.entries[1], &initial_key.history_visibility),
            EntryVisibilityState::Soloed
        );

        tab.toggle_hide(VisibilityTarget::Remote("origin".into()));
        let key_after = key(&tab);
        assert_eq!(
            entry_visibility_state(&remote_group.entries[1], &key_after.history_visibility),
            EntryVisibilityState::Hidden
        );
        assert_eq!(
            entry_visibility_state(&remote_group.entries[2], &key_after.history_visibility),
            EntryVisibilityState::Hidden
        );
    }

    #[test]
    fn stashes_and_worktrees_omit_trailing_path_or_ref_suffixes_and_capture_worktree_status() {
        let mut tab = tab();
        let mut snapshot = tab.snapshot.clone().expect("test snapshot");
        let linked_path = snapshot.context.work_dir.with_file_name("linked-feature");
        snapshot.worktrees = vec![
            WorktreeInfo {
                path: snapshot.context.work_dir.clone(),
                branch: Some("main".into()),
                is_current: true,
                is_main: true,
                uncommitted_changes: 3,
                ahead: 2,
                behind: 1,
            },
            WorktreeInfo {
                path: linked_path,
                branch: Some("feature/wt".into()),
                is_current: false,
                is_main: false,
                uncommitted_changes: 5,
                ahead: 0,
                behind: 4,
            },
        ];
        tab.apply_snapshot(snapshot);

        let groups = group_caches(&tab, &key(&tab));
        let stash = &groups[SidebarGroup::Stashes.index()].entries[0];
        assert!(stash.suffix.is_none());

        let worktrees = &groups[SidebarGroup::Worktrees.index()].entries;
        assert_eq!(worktrees.len(), 2);
        assert!(worktrees[0].suffix.is_none());
        assert!(worktrees[1].suffix.is_none());
        assert_eq!(
            worktrees[0].worktree_meta,
            Some(WorktreeEntryMeta {
                is_main: true,
                uncommitted_changes: 3,
                ahead: 2,
                behind: 1,
            })
        );
        assert_eq!(
            worktrees[1].worktree_meta,
            Some(WorktreeEntryMeta {
                is_main: false,
                uncommitted_changes: 5,
                ahead: 0,
                behind: 4,
            })
        );
    }

    #[test]
    fn resolves_remote_branch_checkout_to_tracking_local_or_new_local_branch() {
        let mut tab = tab();
        let mut snapshot = tab.snapshot.clone().expect("test snapshot");
        snapshot.remotes = vec![git_core::RemoteInfo {
            name: "origin".into(),
            fetch_url: "https://example.invalid/repo.git".into(),
            push_url: None,
        }];
        snapshot.branches = vec!["main".into(), "custom-local".into()];
        snapshot.branch_upstreams = vec![("custom-local".into(), "origin/upstream-ref".into())];
        snapshot.remote_branches = vec![
            "origin/main".into(),
            "origin/upstream-ref".into(),
            "origin/20260101-dev-fixWindowTips".into(),
        ];
        tab.apply_snapshot(snapshot);
        let snapshot = tab.snapshot.as_ref().unwrap();

        assert_eq!(
            resolve_remote_branch_checkout(snapshot, "origin/main"),
            Some(("main".into(), false))
        );
        assert_eq!(
            resolve_remote_branch_checkout(snapshot, "origin/upstream-ref"),
            Some(("custom-local".into(), false))
        );
        assert_eq!(
            resolve_remote_branch_checkout(snapshot, "origin/20260101-dev-fixWindowTips"),
            Some(("20260101-dev-fixWindowTips".into(), true))
        );
    }
}
