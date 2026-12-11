use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::LogicalStyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, ThemeMode, VirtualListScrollHandle, v_virtual_list,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, App, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable, IntoElement,
    MouseButton, ParentElement, Pixels, SharedString, StyleRefinement, Styled, WeakEntity, Window,
    div, px, rems,
};

use crate::GitHunk;
use crate::state::repo_tab::{RepoTab, SidebarFolderId, SidebarGroup};
use crate::ui::sidebar_branches;

const GROUPS: [SidebarGroup; 6] = [
    SidebarGroup::Tags,
    SidebarGroup::Stashes,
    SidebarGroup::Remote,
    SidebarGroup::Local,
    SidebarGroup::Worktrees,
    SidebarGroup::Submodules,
];
const HEADER_HEIGHT: f32 = 2.0;
const ROW_HEIGHT: f32 = 2.5;

impl SidebarGroup {
    const fn index(self) -> usize {
        match self {
            Self::Tags => 0,
            Self::Stashes => 1,
            Self::Remote => 2,
            Self::Local => 3,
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
            Self::Worktrees => AssetIconName::FolderGit2,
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
        }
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
    selected_id: &'a Option<ElementId>,
    context_menu_entry: &'a Option<ElementId>,
}

#[derive(Clone, Debug)]
struct SidebarEntry {
    id: ElementId,
    group: SidebarGroup,
    label: SharedString,
    accessibility_label: SharedString,
    suffix: Option<SharedString>,
    active: bool,
    depth: usize,
    folder: Option<SidebarFolderId>,
    action: EntryAction,
    target: Option<SidebarTarget>,
}

#[derive(Clone, Debug)]
enum EntryAction {
    Select,
    Inert,
    ToggleFolder(SidebarFolderId),
    OpenWorktree(PathBuf),
    OpenSubmodule {
        work_dir: PathBuf,
        relative: PathBuf,
        initialized: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum SidebarTarget {
    Branch {
        name: String,
        remote: bool,
    },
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
            SidebarTarget::Branch { name, .. } => {
                Some(SidebarGitAction::CheckoutBranch(name.clone()))
            }
            SidebarTarget::Tag(name) => Some(SidebarGitAction::CheckoutTag(name.clone())),
            SidebarTarget::Stash(_)
            | SidebarTarget::Worktree(_)
            | SidebarTarget::Submodule { .. } => None,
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
    CreateBranch {
        from: String,
        name: String,
    },
    PullBranch {
        remote: Option<String>,
        branch: String,
    },
    PushBranch(String),
    DeleteBranch {
        name: String,
        remote: Option<String>,
    },
    CheckoutTag(String),
    DeleteTag(String),
    Stash {
        reference: String,
        action: SidebarStashAction,
    },
    RemoveWorktree(PathBuf),
    UpdateSubmodule(PathBuf),
}

fn remote_branch(name: &str) -> Option<(&str, &str)> {
    name.split_once('/')
        .filter(|(remote, branch)| !remote.is_empty() && !branch.is_empty())
}

impl SidebarGitAction {
    pub(crate) fn command_args(&self) -> Vec<String> {
        match self {
            Self::CheckoutBranch(name) => vec!["switch".into(), "--".into(), name.clone()],
            Self::CreateBranch { from, name } => {
                vec![
                    "switch".into(),
                    "-c".into(),
                    name.clone(),
                    "--".into(),
                    from.clone(),
                ]
            }
            Self::PullBranch {
                remote: Some(_),
                branch,
            } => {
                let Some((remote, branch_name)) = remote_branch(branch) else {
                    return vec!["pull".into(), "--ff-only".into()];
                };
                vec![
                    "pull".into(),
                    "--ff-only".into(),
                    remote.to_owned(),
                    branch_name.to_owned(),
                ]
            }
            Self::PullBranch { remote: None, .. } => {
                vec!["pull".into(), "--ff-only".into()]
            }
            Self::PushBranch(_) => vec!["push".into()],
            Self::DeleteBranch {
                name,
                remote: Some(remote),
            } => {
                let Some((branch_remote, branch_name)) = remote_branch(name) else {
                    return vec![
                        "push".into(),
                        remote.clone(),
                        "--delete".into(),
                        name.clone(),
                    ];
                };
                vec![
                    "push".into(),
                    branch_remote.to_owned(),
                    "--delete".into(),
                    branch_name.to_owned(),
                ]
            }
            Self::DeleteBranch { name, remote: None } => {
                vec!["branch".into(), "-D".into(), "--".into(), name.clone()]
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
            Self::CheckoutBranch(_) | Self::CheckoutTag(_) => {
                crate::t!("commit.switching_branch").to_string()
            }
            Self::CreateBranch { .. } => crate::t!("sidebar_menu.creating_branch").to_string(),
            Self::PullBranch { .. } => crate::t!("commit.pulling").to_string(),
            Self::PushBranch(_) => crate::t!("commit.pushing").to_string(),
            Self::DeleteBranch { .. } => crate::t!("sidebar_menu.deleting_branch").to_string(),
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
            Self::CheckoutBranch(_) | Self::CheckoutTag(_) => {
                crate::t!("commit.branch_switched").to_string()
            }
            Self::CreateBranch { name, .. } => {
                crate::t!("sidebar_menu.branch_created", name = name).to_string()
            }
            Self::PullBranch { .. } => crate::t!("commit.pull_complete").to_string(),
            Self::PushBranch(_) => crate::t!("commit.push_complete").to_string(),
            Self::DeleteBranch { name, .. } => {
                crate::t!("sidebar_menu.branch_deleted", name = name).to_string()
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
            Self::DeleteBranch { .. }
                | Self::DeleteTag(_)
                | Self::Stash {
                    action: SidebarStashAction::Drop,
                    ..
                }
                | Self::RemoveWorktree(_)
        )
    }

    pub(crate) fn confirmation(&self) -> (String, String, String) {
        match self {
            Self::DeleteBranch {
                name,
                remote: Some(_),
            } => (
                crate::t!("sidebar_menu.delete_remote_branch_title").to_string(),
                crate::t!("sidebar_menu.delete_remote_branch_description", name = name).to_string(),
                crate::t!("sidebar_menu.delete_branch").to_string(),
            ),
            Self::DeleteBranch { name, remote: None } => (
                crate::t!("sidebar_menu.delete_branch_title").to_string(),
                crate::t!("sidebar_menu.delete_branch_description", name = name).to_string(),
                crate::t!("sidebar_menu.delete_branch").to_string(),
            ),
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
    scroll_handle: VirtualListScrollHandle,
}

impl Default for GroupCache {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }
}

struct SidebarCache {
    worktree: PathBuf,
    revision: u64,
    sidebar_fingerprint: Option<u64>,
    grouping_separator: String,
    rem_size: Pixels,
    groups: [GroupCache; 6],
    selected_id: Option<ElementId>,
}

impl SidebarCache {
    fn new() -> Self {
        Self {
            worktree: PathBuf::new(),
            revision: u64::MAX,
            sidebar_fingerprint: None,
            grouping_separator: String::new(),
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
        if self.worktree != key.worktree
            || self.grouping_separator != key.grouping_separator
            || (self.revision != key.revision && self.sidebar_fingerprint != sidebar_fingerprint)
        {
            let scroll_handles: [_; 6] =
                std::array::from_fn(|index| self.groups[index].scroll_handle.clone());
            self.groups = group_caches(tab, key);
            for (group, scroll_handle) in self.groups.iter_mut().zip(scroll_handles) {
                group.scroll_handle = scroll_handle;
            }
            self.revision = key.revision;
            self.worktree = key.worktree.clone();
            self.sidebar_fingerprint = sidebar_fingerprint;
            self.grouping_separator = key.grouping_separator.clone();
        }
        if self.rem_size != key.rem_size {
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
            let action = row
                .folder
                .clone()
                .map(EntryAction::ToggleFolder)
                .unwrap_or(EntryAction::Inert);
            let target = row.folder.is_none().then(|| SidebarTarget::Branch {
                name: row.identity.clone(),
                remote: group == SidebarGroup::Remote,
            });
            SidebarEntry {
                id: entry_id(tab_id, group, &row.identity),
                group,
                label: row.label.into(),
                accessibility_label: row.accessibility_label.into(),
                suffix: None,
                active: row.active,
                depth: row.depth,
                folder: row.folder,
                action,
                target,
            }
        })
        .collect()
}

fn group_caches(tab: &RepoTab, key: &SidebarKey) -> [GroupCache; 6] {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return std::array::from_fn(|_| GroupCache::default());
    };
    let active_worktree = &key.worktree;
    let work_dir = &snapshot.context.work_dir;
    let tag_entries = snapshot.tags.iter().map(|tag| SidebarEntry {
        id: entry_id(key.tab_id, SidebarGroup::Tags, tag),
        group: SidebarGroup::Tags,
        label: tag.clone().into(),
        accessibility_label: tag.clone().into(),
        suffix: None,
        active: false,
        depth: 0,
        folder: None,
        action: EntryAction::Inert,
        target: Some(SidebarTarget::Tag(tag.clone())),
    });
    let stash_entries = snapshot.stashes.iter().map(|stash| SidebarEntry {
        id: entry_id(key.tab_id, SidebarGroup::Stashes, &stash.reference),
        group: SidebarGroup::Stashes,
        label: stash.subject.clone().into(),
        accessibility_label: format!("{}: {}", stash.reference, stash.subject).into(),
        suffix: Some(stash.reference.clone().into()),
        active: false,
        depth: 0,
        folder: None,
        action: EntryAction::Select,
        target: Some(SidebarTarget::Stash(stash.reference.clone())),
    });
    let remote_entries = branch_entries(
        key.tab_id,
        SidebarGroup::Remote,
        sidebar_branches::remote_rows(&snapshot.remote_branches, &key.grouping_separator),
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
    let worktree_entries = snapshot.worktrees.iter().map(|worktree| {
        let label = worktree.branch.clone().unwrap_or_else(|| {
            worktree
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        SidebarEntry {
            id: entry_id(
                key.tab_id,
                SidebarGroup::Worktrees,
                &worktree.path.to_string_lossy(),
            ),
            group: SidebarGroup::Worktrees,
            accessibility_label: worktree.path.display().to_string().into(),
            label: label.into(),
            suffix: worktree
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned().into()),
            active: &worktree.path == active_worktree,
            depth: 0,
            folder: None,
            action: EntryAction::OpenWorktree(worktree.path.clone()),
            target: Some(SidebarTarget::Worktree(worktree.path.clone())),
        }
    });
    let submodule_entries = snapshot.submodules.iter().filter_map(|relative| {
        let path = submodule_target(work_dir, Path::new(relative))?;
        let initialized = path.exists();
        Some(SidebarEntry {
            id: entry_id(key.tab_id, SidebarGroup::Submodules, relative),
            group: SidebarGroup::Submodules,
            label: relative.clone().into(),
            accessibility_label: path.display().to_string().into(),
            suffix: None,
            active: false,
            depth: 0,
            folder: None,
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
        GroupCache {
            entries: tag_entries.collect(),
            ..GroupCache::default()
        },
        GroupCache {
            entries: stash_entries.collect(),
            ..GroupCache::default()
        },
        GroupCache {
            entries: remote_entries,
            ..GroupCache::default()
        },
        GroupCache {
            entries: local_entries,
            ..GroupCache::default()
        },
        GroupCache {
            entries: worktree_entries.collect(),
            ..GroupCache::default()
        },
        GroupCache {
            entries: submodule_entries.collect(),
            ..GroupCache::default()
        },
    ]
}

pub(crate) struct SidebarView {
    app: Option<WeakEntity<GitHunk>>,
    tab: Option<Entity<RepoTab>>,
    key: Option<SidebarKey>,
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
            cache: SidebarCache::new(),
            rail_group: None,
            context_menu_entry: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn selected_entry(&self) -> Option<&ElementId> {
        self.cache.selected_id.as_ref()
    }

    fn select_entry(&mut self, id: ElementId, close_flyout: bool, cx: &mut Context<Self>) {
        self.cache.select(id, cx);
        if close_flyout {
            self.rail_group = None;
        }
        cx.notify();
    }
}

pub(crate) fn sync(view: &Entity<SidebarView>, app: &GitHunk, cx: &mut Context<GitHunk>) {
    let tab = app.active_tab();
    let key = tab
        .as_ref()
        .map(|tab| SidebarKey::new(tab.read(cx), &app.settings.branch_grouping_separator, cx));
    let app = cx.weak_entity();
    view.update(cx, |view, cx| {
        if view.app.is_none() {
            view.app = Some(app);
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
        }
    });
}

impl Render for SidebarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            selected_id: &self.cache.selected_id,
            context_menu_entry: &self.context_menu_entry,
        };
        render_sidebar(cx.entity(), tab, app_weak, data, cx)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar<V: Render>(
    view_entity: Entity<SidebarView>,
    tab_entity: Entity<RepoTab>,
    app_weak: WeakEntity<GitHunk>,
    data: SidebarRenderData<'_>,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let tab_id = tab_entity.read(cx).id;
    let colors = cx.theme().colors;
    let repo_name = tab_entity.read(cx).repo_name();
    let branch = tab_entity
        .read(cx)
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.branch.clone())
        .unwrap_or_else(|| crate::t!("common.loading").to_string());
    let app_for_toggle = app_weak.clone();
    let toggle_label = crate::t!("sidebar.collapse").to_string();
    let selection_view = view_entity.clone();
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
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .truncate()
                                .child(repo_name),
                        )
                        .child(
                            div()
                                .mt_1()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .truncate()
                                .child(branch),
                        ),
                )
                .child(
                    Button::new(("toggle-sidebar", tab_id))
                        .icon(Icon::new(AssetIconName::ChevronLeft))
                        .small()
                        .ghost()
                        .w_6()
                        .h_6()
                        .p_0()
                        .flex_shrink_0()
                        .accessibility_label(toggle_label)
                        .on_click(move |_, window, cx| {
                            app_for_toggle
                                .update(cx, |app, cx| app.set_sidebar_collapsed(true, window, cx))
                                .ok();
                        }),
                ),
        )
        .child(render_groups(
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
            cx,
        ))
        .into_any_element()
}

fn render_groups<V: Render>(
    owner: Entity<SidebarView>,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    data: SidebarRenderData<'_>,
    scope: SidebarScope,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let key = data.key;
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
    for group in GROUPS {
        let index = group.index();
        let cached = &data.groups[index];
        let collapsed = key.collapsed_groups[index];
        let mut section = div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .debug_selector(|| header_selector(group).to_string())
            .child(render_header(
                scope.id(header_id(key.tab_id, group)),
                group,
                cached
                    .entries
                    .iter()
                    .filter(|entry| entry.folder.is_none())
                    .count(),
                collapsed,
                actions.clone(),
                cx,
            ));
        if !collapsed && !cached.entries.is_empty() {
            section = section.child(render_entries(
                key,
                group,
                cached.entries.clone(),
                cached.scroll_handle.clone(),
                data.selected_id.clone(),
                actions.clone(),
                owner.clone(),
                data.context_menu_entry.clone(),
                scope,
                cx,
            ));
        }
        groups = groups.child(
            section
                .flex_1()
                .when(collapsed || cached.entries.is_empty(), |this| {
                    this.flex_none()
                }),
        );
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn render_entries<V: Render>(
    key: &SidebarKey,
    group: SidebarGroup,
    entries: Vec<SidebarEntry>,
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
    let entries: Vec<SidebarEntry> = sidebar_branches::visible_rows(
        &entries,
        &key.collapsed_folders,
        |entry| entry.folder.as_ref(),
        |entry| entry.depth,
    )
    .into_iter()
    .cloned()
    .collect();
    let sizes = Rc::new(
        entries
            .iter()
            .map(|_| gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(key.rem_size)))
            .collect::<Vec<_>>(),
    );
    let scroll_owner = owner.clone();
    div()
        .w_full()
        .flex_1()
        .min_h_0()
        .on_scroll(move |_, _, cx| {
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
        .w_full()
        .h(rems(HEADER_HEIGHT))
        .flex_shrink_0()
        .p_2()
        .when(compact, |this| this.p_0().gap_0().justify_center())
        .when(!compact, |this| this.gap_2())
        .text_xs()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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
        .text_color(colors.foreground)
        .child(
            Icon::new(group.icon())
                .size(rems(1.))
                .flex_none()
                .text_color(colors.muted_foreground),
        )
        .when(!compact, |this| {
            this.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_start(cx)
                    .truncate()
                    .child(title),
            )
        })
        .when(!compact, |this| {
            this.child(
                div()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::NORMAL)
                    .flex_none()
                    .child(count.to_string()),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn render_entry<V: Render>(
    entry: SidebarEntry,
    element_id: ElementId,
    selected: bool,
    compact: bool,
    tab: Entity<RepoTab>,
    app: WeakEntity<GitHunk>,
    on_select: SelectSidebarEntry,
    owner: WeakEntity<SidebarView>,
    context_menu_entry: Option<ElementId>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> gpui_kit::AnyElement {
    let colors = cx.theme().colors;
    let selection_id = entry.id.clone();
    let group = entry.group;
    let action = entry.action.clone();
    let folder = entry.folder.clone();
    let expanded = folder
        .as_ref()
        .is_some_and(|folder| !tab.read(cx).is_sidebar_folder_collapsed(folder));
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
    let click_app = app.clone();
    let checkout_action = entry.checkout_action();
    let checkout_owner = owner.clone();
    let button = Button::new(element_id.clone())
        .ghost()
        .xsmall()
        .w_full()
        .h(rems(ROW_HEIGHT))
        .when(compact, |this| this.p_2().gap_0())
        .when(!compact, |this| this.pl_7().pr_2().gap_2())
        .when(folder.is_some() && !compact, |this| {
            this.pl(rems(1. + depth as f32 * 1.5)).pr_2().gap_1()
        })
        .text_xs()
        .text_color(colors.foreground)
        .when(selected || entry.active, |this| {
            this.bg(colors.accent).text_color(colors.accent_foreground)
        })
        .accessibility_label(accessibility_label.clone())
        .when_some(folder.clone(), |this, _| this.aria_expanded(expanded))
        .when(compact && folder.is_none(), |this| {
            this.tooltip(accessibility_label)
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
            match &action {
                EntryAction::Select => {
                    on_select(selection_id.clone(), cx);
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
                EntryAction::OpenWorktree(path) => {
                    on_select(selection_id.clone(), cx);
                    let path = path.clone();
                    let tab_id = click_tab.read(cx).id;
                    click_app
                        .update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
                        .ok();
                }
                EntryAction::OpenSubmodule {
                    work_dir,
                    relative,
                    initialized,
                } => {
                    on_select(selection_id.clone(), cx);
                    if *initialized && let Some(path) = submodule_path(work_dir, relative) {
                        click_app
                            .update(cx, |app, cx| app.open_repository(path, cx))
                            .ok();
                    }
                }
            }
        })
        .when_some(folder.clone(), |this, _| {
            this.when(!compact, |this| {
                this.child(
                    Icon::new(if expanded {
                        AssetIconName::ChevronDown
                    } else {
                        AssetIconName::ChevronRight
                    })
                    .size_3()
                    .flex_none()
                    .text_color(colors.muted_foreground),
                )
            })
            .child(
                Icon::new(if expanded {
                    AssetIconName::FolderOpen
                } else {
                    AssetIconName::Folder
                })
                .size_3()
                .flex_none()
                .text_color(colors.muted_foreground),
            )
        })
        .when(folder.is_none(), |this| {
            this.child(Icon::new(group.icon()).size_3().flex_none())
        })
        .when(!compact, |this| {
            this.child(div().flex_1().min_w_0().truncate().child(entry.label))
        })
        .when(!compact, |this| {
            this.when_some(suffix, |this, suffix| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(colors.muted_foreground)
                        .child(suffix),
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
            }
        },
    );
    let focus = ui_state.read(cx).focus.clone();
    let open = context_menu_entry.as_ref() == Some(&entry_id);
    let keyboard_owner = owner.clone();
    let keyboard_entry = entry_id.clone();
    let keyboard_state = ui_state.clone();
    let keyboard_target = menu_target_for(&tab, &app, target.clone());
    let button = button
        .track_focus(&focus)
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if !((key == "f10" && event.keystroke.modifiers.shift)
                || key == "menu"
                || key == "contextmenu")
            {
                return;
            }
            cx.stop_propagation();
            window.prevent_default();
            let Some(owner) = keyboard_owner.upgrade() else {
                return;
            };
            let is_open = owner.read(cx).context_menu_entry.as_ref() == Some(&keyboard_entry);
            if is_open {
                owner.update(cx, |view, cx| {
                    view.context_menu_entry = None;
                    cx.notify();
                });
                return;
            }
            open_sidebar_context_menu(
                owner,
                keyboard_entry.clone(),
                keyboard_state.clone(),
                keyboard_target.clone(),
                window,
                cx,
            );
        });
    let menu_target = menu_target_for(&tab, &app, target);
    let menu_state = ui_state.downgrade();
    let close_menu_state = menu_state.clone();
    let menu_entry = entry_id.clone();
    let menu_owner = owner.clone();
    let open_owner = owner.clone();
    let open_entry = entry_id;
    let open_state = ui_state.clone();
    let open_target = menu_target.clone();
    Popover::new(namespaced_id(&element_id, "sidebar-context-menu"))
        .mouse_button(MouseButton::Right)
        .open(open)
        .track_focus(&focus)
        .trigger(button)
        .trigger_style(StyleRefinement::default().w_full().h(rems(ROW_HEIGHT)))
        .on_open_change(move |open, window, cx| {
            let open = *open;
            menu_owner
                .update(cx, |view, cx| {
                    view.context_menu_entry = open.then(|| menu_entry.clone());
                    cx.notify();
                })
                .ok();
            if open {
                let Some(open_owner) = open_owner.upgrade() else {
                    return;
                };
                open_sidebar_context_menu(
                    open_owner,
                    open_entry.clone(),
                    open_state.clone(),
                    open_target.clone(),
                    window,
                    cx,
                );
            } else {
                let _ = close_menu_state.update(cx, |state, _| state.menu = None);
            }
        })
        .content(move |_, _, cx| {
            menu_state
                .upgrade()
                .and_then(|state| state.read(cx).menu.clone())
                .map(|menu| menu.into_any_element())
                .unwrap_or_else(|| div().into_any_element())
        })
        .into_any_element()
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
    window: &mut Window,
    cx: &mut App,
) {
    target.worktree = target.tab.read(cx).active_worktree.clone();
    owner.update(cx, |view, cx| {
        view.context_menu_entry = Some(entry_id.clone());
        cx.notify();
    });
    // Right-click opens the popover during pointer dispatch. Building and
    // focusing the menu there races with focus handling, so defer it to the
    // next effect cycle like gpui-component's own ContextMenu does.
    window.defer(cx, move |window, cx| {
        if owner.read(cx).context_menu_entry.as_ref() != Some(&entry_id) {
            return;
        }
        let dismiss_state = state.downgrade();
        state.update(cx, |state, cx| {
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                build_sidebar_context_menu(menu, &target, window, cx)
            });
            menu.focus_handle(cx).focus(window, cx);
            let dismiss_owner = owner.clone();
            let dismiss_entry = entry_id.clone();
            let dismiss_focus = state.focus.clone();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    dismiss_owner.update(cx, |view, cx| {
                        if view.context_menu_entry.as_ref() == Some(&dismiss_entry) {
                            view.context_menu_entry = None;
                            cx.notify();
                        }
                    });
                    let _ = dismiss_state.update(cx, |state, _| state.menu = None);
                    dismiss_focus.focus(window, cx);
                })
                .detach();
            state.menu = Some(menu);
            cx.notify();
        });
    });
}

struct SidebarEntryFocus(FocusHandle);

impl Focusable for SidebarEntryFocus {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.0.clone()
    }
}

struct SidebarEntryUiState {
    focus: FocusHandle,
    menu: Option<Entity<PopupMenu>>,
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
        self.app.upgrade().is_some_and(|app| {
            app.read(cx).active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                sidebar_scope_matches(
                    tab.id,
                    &tab.active_worktree,
                    self.tab.read(cx).id,
                    &self.worktree,
                )
            })
        })
    }

    fn can_run(&self, action: &SidebarGitAction, cx: &App) -> bool {
        if !self.is_active(cx) || self.tab.read(cx).busy.is_some() {
            return false;
        }
        let tab = self.tab.read(cx);
        let current = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branch.as_str());
        match action {
            SidebarGitAction::PullBranch { branch, .. } | SidebarGitAction::PushBranch(branch) => {
                let branch = if matches!(self.target, SidebarTarget::Branch { remote: true, .. }) {
                    remote_branch(branch).map(|(_, name)| name)
                } else {
                    Some(branch.as_str())
                };
                branch.is_some_and(|branch| current == Some(branch))
            }
            SidebarGitAction::DeleteBranch { name, remote: None } => current != Some(name.as_str()),
            SidebarGitAction::RemoveWorktree(path) => tab.active_worktree != *path,
            SidebarGitAction::CheckoutBranch(branch) => current != Some(branch.as_str()),
            SidebarGitAction::CheckoutTag(_) => true,
            SidebarGitAction::CreateBranch { .. }
            | SidebarGitAction::DeleteBranch {
                remote: Some(_), ..
            }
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

fn namespaced_id(id: &ElementId, namespace: &str) -> ElementId {
    match id {
        ElementId::Name(name) => ElementId::Name(format!("{namespace}:{name}").into()),
        ElementId::NamedInteger(name, value) => {
            ElementId::Name(format!("{namespace}:{name}:{value}").into())
        }
        id => ElementId::Name(format!("{namespace}:{id:?}").into()),
    }
}

fn sidebar_target_name(target: &SidebarTarget) -> String {
    match target {
        SidebarTarget::Branch { name, .. } => name.clone(),
        SidebarTarget::Tag(name) => name.clone(),
        SidebarTarget::Stash(reference) => reference.clone(),
        SidebarTarget::Worktree(path) => path.display().to_string(),
        SidebarTarget::Submodule { relative, .. } => relative.display().to_string(),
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
                if target.can_run(&action, cx) {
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

fn sidebar_input_action(
    label: String,
    target: &SidebarMenuTarget,
    from: String,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(AssetIconName::GitBranch))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let _ = target.app.update(cx, |app, cx| {
                if target.is_active(cx) && target.tab.read(cx).busy.is_none() {
                    app.open_sidebar_branch_dialog(
                        target.tab.clone(),
                        from.clone(),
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

fn build_sidebar_context_menu(
    menu: PopupMenu,
    target: &SidebarMenuTarget,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let name = sidebar_target_name(&target.target);
    let width = rems(20.).to_pixels(window.rem_size());
    let mut menu = menu
        .min_w(width)
        .max_h(rems(28.).to_pixels(window.rem_size()))
        .scrollable(true)
        .label(name.clone());
    let busy_or_stale = !target.is_active(cx) || target.tab.read(cx).busy.is_some();
    match &target.target {
        SidebarTarget::Branch { name, remote } => {
            let checkout = SidebarGitAction::CheckoutBranch(name.clone());
            menu = menu
                .separator()
                .item(sidebar_menu_action(
                    crate::t!("sidebar_menu.checkout_branch", name = name).to_string(),
                    AssetIconName::GitBranch,
                    target,
                    checkout.clone(),
                    busy_or_stale || !target.can_run(&checkout, cx),
                ))
                .item(sidebar_input_action(
                    crate::t!("sidebar_menu.new_branch_from", name = name).to_string(),
                    target,
                    name.clone(),
                    busy_or_stale,
                ));
            if *remote {
                let pull = SidebarGitAction::PullBranch {
                    remote: Some(name.clone()),
                    branch: name.clone(),
                };
                menu = menu.item(sidebar_menu_action(
                    crate::t!("sidebar_menu.pull_branch", name = name).to_string(),
                    AssetIconName::Download,
                    target,
                    pull.clone(),
                    busy_or_stale || !target.can_run(&pull, cx),
                ));
            } else {
                let pull = SidebarGitAction::PullBranch {
                    remote: None,
                    branch: name.clone(),
                };
                let push = SidebarGitAction::PushBranch(name.clone());
                menu = menu
                    .item(sidebar_menu_action(
                        crate::t!("sidebar_menu.pull_branch", name = name).to_string(),
                        AssetIconName::Download,
                        target,
                        pull.clone(),
                        busy_or_stale || !target.can_run(&pull, cx),
                    ))
                    .item(sidebar_menu_action(
                        crate::t!("sidebar_menu.push_branch", name = name).to_string(),
                        AssetIconName::Upload,
                        target,
                        push.clone(),
                        busy_or_stale || !target.can_run(&push, cx),
                    ));
            }
            let delete = SidebarGitAction::DeleteBranch {
                name: name.clone(),
                remote: remote.then(|| {
                    remote_branch(name).map_or_else(String::new, |(remote, _)| remote.to_owned())
                }),
            };
            menu = menu.separator().item(sidebar_menu_action(
                crate::t!("sidebar_menu.delete_branch", name = name).to_string(),
                AssetIconName::TriangleAlert,
                target,
                delete.clone(),
                busy_or_stale || !target.can_run(&delete, cx),
            ));
        }
        SidebarTarget::Tag(name) => {
            let checkout = SidebarGitAction::CheckoutTag(name.clone());
            let delete = SidebarGitAction::DeleteTag(name.clone());
            menu = menu
                .separator()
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
        SidebarTarget::Stash(reference) => {
            for (label, icon, action) in [
                (
                    crate::t!("sidebar_menu.apply_stash", reference = reference).to_string(),
                    AssetIconName::ArrowDownToLine,
                    SidebarStashAction::Apply,
                ),
                (
                    crate::t!("sidebar_menu.pop_stash", reference = reference).to_string(),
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
                    target,
                    action.clone(),
                    busy_or_stale || !target.can_run(&action, cx),
                ));
            }
            let drop = SidebarGitAction::Stash {
                reference: reference.clone(),
                action: SidebarStashAction::Drop,
            };
            menu = menu.separator().item(sidebar_menu_action(
                crate::t!("sidebar_menu.drop_stash", reference = reference).to_string(),
                AssetIconName::TriangleAlert,
                target,
                drop.clone(),
                busy_or_stale || !target.can_run(&drop, cx),
            ));
        }
        SidebarTarget::Worktree(path) => {
            let remove = SidebarGitAction::RemoveWorktree(path.clone());
            let open_target = target.clone();
            let open_path = path.clone();
            let copy_target = target.clone();
            let copy_path = path.clone();
            let current = target.tab.read(cx).active_worktree == *path;
            menu = menu
                .separator()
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
                            if open_target.is_active(cx) && open_target.tab.read(cx).busy.is_none()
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
                .separator()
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
                            if open_target.is_active(cx)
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
    let colors = cx.theme().colors;
    let app_weak = cx.weak_entity();
    let view_entity = sidebar_view.clone();
    let expand_app = app_weak.clone();
    let expand = Button::new("expand-sidebar")
        .icon(Icon::new(AssetIconName::ChevronRight))
        .small()
        .ghost()
        .w_full()
        .h_8()
        .p_0()
        .flex_shrink_0()
        .accessibility_label(crate::t!("sidebar.expand").to_string())
        .on_click(move |_, window, cx| {
            expand_app
                .update(cx, |app, cx| app.set_sidebar_collapsed(false, window, cx))
                .ok();
        });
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
        .border_color(colors.border)
        .child(expand)
        .child(div().h_1().flex_shrink_0());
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
        let count = cached
            .entries
            .iter()
            .filter(|entry| entry.folder.is_none())
            .count();
        let header = render_header(
            header_id(key.tab_id, group),
            group,
            count,
            !open,
            actions.clone(),
            cx,
        );
        let header = if cached.entries.is_empty() {
            header.into_any_element()
        } else {
            let flyout_view = view_entity.clone();
            let flyout_tab = tab.clone();
            let flyout_app = app_weak.clone();
            let open_owner = view_entity.clone();
            Popover::new(ElementId::Name(
                format!("sidebar-group-flyout-{}-{group:?}", key.tab_id).into(),
            ))
            .anchor(Anchor::LeftCenter)
            .offset(px(6.))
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
                    } else {
                        return;
                    }
                    cx.notify();
                });
            })
            .content(move |_, window, cx| {
                let rem_size = window.rem_size();
                let (key, entries, scroll_handle, selected_id, context_menu_entry) = {
                    let view = flyout_view.read(cx);
                    let cached = &view.cache.groups[group.index()];
                    (
                        view.key.clone().expect("sidebar key"),
                        cached.entries.clone(),
                        cached.scroll_handle.clone(),
                        view.cache.selected_id.clone(),
                        view.context_menu_entry.clone(),
                    )
                };
                let rows = sidebar_branches::visible_rows(
                    &entries,
                    &key.collapsed_folders,
                    |entry| entry.folder.as_ref(),
                    |entry| entry.depth,
                )
                .len()
                .clamp(1, 12);
                let count = entries
                    .iter()
                    .filter(|entry| entry.folder.is_none())
                    .count();
                let select_view = flyout_view.clone();
                let actions = SidebarActions {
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
                                    .text_color(colors.foreground)
                                    .child(group.title()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(count.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(rems(ROW_HEIGHT).to_pixels(rem_size) * rows as f32)
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .child(render_entries(
                                &key,
                                group,
                                entries,
                                scroll_handle,
                                selected_id,
                                actions,
                                flyout_view.clone(),
                                context_menu_entry,
                                SidebarScope::Rail,
                                cx,
                            )),
                    )
                    .into_any_element()
            })
            .into_any_element()
        };
        rail_groups = rail_groups.child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .min_h_0()
                .min_w_0()
                .debug_selector(|| header_selector(group).to_string())
                .child(header),
        );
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
            remote_url: None,
            refs_fingerprint: 1,
            sidebar_fingerprint: 1,
            stashes: vec![StashInfo {
                reference: "stash@{0}".into(),
                subject: "Saved work".into(),
            }],
            worktrees: vec![WorktreeInfo {
                path: repo,
                branch: Some("main".into()),
                is_current: true,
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
        assert_eq!(cache.groups[SidebarGroup::Tags.index()].entries.len(), 2);
    }

    #[test]
    fn collapsing_a_group_does_not_collapse_the_sidebar() {
        let mut tab = tab();
        tab.toggle_sidebar();
        tab.toggle_sidebar_group(SidebarGroup::Remote);

        assert!(tab.is_sidebar_collapsed());
        assert!(tab.is_sidebar_group_collapsed(SidebarGroup::Remote));
        assert!(!tab.is_sidebar_group_collapsed(SidebarGroup::Local));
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
            assert!(folder.target.is_none());
            assert!(matches!(folder.action, EntryAction::ToggleFolder(_)));
        }
        for leaf in groups
            .iter()
            .flat_map(|group| &group.entries)
            .filter(|entry| entry.folder.is_none())
        {
            assert!(leaf.target.is_some());
            assert!(matches!(
                leaf.action,
                EntryAction::Inert
                    | EntryAction::Select
                    | EntryAction::OpenWorktree(_)
                    | EntryAction::OpenSubmodule { .. }
            ));
        }
    }

    #[test]
    fn branch_and_tag_rows_are_inert_and_checkout_on_double_click() {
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
                .filter(|entry| entry.folder.is_none())
                .collect();
            assert!(!leaves.is_empty());
            for leaf in leaves {
                assert!(matches!(leaf.action, EntryAction::Inert));
                match (leaf.target.as_ref(), leaf.checkout_action()) {
                    (
                        Some(SidebarTarget::Branch { name, .. }),
                        Some(SidebarGitAction::CheckoutBranch(branch)),
                    ) => assert_eq!(&branch, name),
                    (Some(SidebarTarget::Tag(tag)), Some(SidebarGitAction::CheckoutTag(name))) => {
                        assert_eq!(&name, tag)
                    }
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
            Some(SidebarGitAction::CheckoutBranch("origin/main".into()).command_args())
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
        assert!(matches!(worktree.action, EntryAction::OpenWorktree(_)));
        assert!(worktree.checkout_action().is_none());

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
            SidebarGitAction::CreateBranch {
                from: "main".into(),
                name: "feature with spaces".into(),
            }
            .command_args(),
            vec!["switch", "-c", "feature with spaces", "--", "main"]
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
        assert!(
            SidebarGitAction::DeleteBranch {
                name: "feature".into(),
                remote: None,
            }
            .is_dangerous()
        );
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
}
