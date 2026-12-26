use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SidebarKey {
    pub(super) tab_id: u64,
    pub(super) worktree: PathBuf,
    pub(super) revision: u64,
    pub(super) active_group: SidebarGroup,
    pub(super) collapsed_groups: [bool; 6],
    pub(super) sidebar_collapsed: bool,
    pub(super) popover_visible: bool,
    pub(super) rem_size: Pixels,
    pub(super) theme: ThemeMode,
    pub(super) locale: String,
    pub(super) grouping_separator: String,
    pub(super) branch_view_mode: BranchViewMode,
    pub(super) branch_sort_order: BranchSortOrder,
    pub(super) collapsed_folders: HashSet<SidebarFolderId>,
    pub(super) search_queries: [String; 6],
    pub(super) search_options: githunk_core::SearchOptions,
    pub(super) history_visibility: HistoryVisibility,
    pub(super) remote_account_badges: std::collections::BTreeMap<String, String>,
}

impl SidebarKey {
    pub(super) fn search_query(&self, group: SidebarGroup) -> &str {
        &self.search_queries[group.index()]
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        tab: &RepoTab,
        active_group: SidebarGroup,
        separator: &str,
        branch_view_mode: BranchViewMode,
        branch_sort_order: BranchSortOrder,
        popover_visible: bool,
        remote_account_badges: std::collections::BTreeMap<String, String>,
        cx: &App,
    ) -> Self {
        Self {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
            revision: tab.sidebar_revision(),
            active_group,
            collapsed_groups: GROUPS.map(|group| tab.is_sidebar_group_collapsed(group)),
            sidebar_collapsed: tab.is_sidebar_collapsed(),
            popover_visible,
            rem_size: cx.theme().font_size,
            theme: cx.theme().mode,
            locale: crate::i18n::current(),
            grouping_separator: separator.to_owned(),
            branch_view_mode,
            branch_sort_order,
            collapsed_folders: tab.collapsed_sidebar_folders().clone(),
            search_queries: GROUPS.map(|group| tab.sidebar_search_query(group).to_owned()),
            search_options: tab.sidebar_search_options(),
            history_visibility: tab.history_visibility().clone(),
            remote_account_badges,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn matches(
        &self,
        tab: &RepoTab,
        active_group: SidebarGroup,
        separator: &str,
        branch_view_mode: BranchViewMode,
        branch_sort_order: BranchSortOrder,
        popover_visible: bool,
        remote_account_badges: &std::collections::BTreeMap<String, String>,
        cx: &App,
    ) -> bool {
        self.tab_id == tab.id
            && self.worktree == tab.active_worktree
            && self.revision == tab.sidebar_revision()
            && self.active_group == active_group
            && self.collapsed_groups == GROUPS.map(|group| tab.is_sidebar_group_collapsed(group))
            && self.sidebar_collapsed == tab.is_sidebar_collapsed()
            && self.popover_visible == popover_visible
            && self.rem_size == cx.theme().font_size
            && self.theme == cx.theme().mode
            && self.grouping_separator == separator
            && self.branch_view_mode == branch_view_mode
            && self.branch_sort_order == branch_sort_order
            && self.collapsed_folders == *tab.collapsed_sidebar_folders()
            && GROUPS
                .iter()
                .all(|&group| self.search_queries[group.index()] == tab.sidebar_search_query(group))
            && self.search_options == tab.sidebar_search_options()
            && self.history_visibility == *tab.history_visibility()
            && self.remote_account_badges == *remote_account_badges
            && self.locale == crate::i18n::current()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SidebarScope {
    Inline,
    Rail,
}

impl SidebarScope {
    pub(super) fn id(self, id: ElementId) -> ElementId {
        match self {
            Self::Inline => id,
            Self::Rail => namespaced_id(&id, "sidebar-rail"),
        }
    }
}

pub(super) struct SidebarRenderData<'a> {
    pub(super) key: &'a SidebarKey,
    pub(super) groups: &'a [GroupCache; 6],
    pub(super) search_input: Option<&'a Entity<InputState>>,
    pub(super) selected_id: &'a Option<ElementId>,
    pub(super) context_menu_entry: &'a Option<ElementId>,
    pub(super) branches_pane_stack: Entity<crate::ui::AccordionPaneStackState>,
    pub(super) local_branches_collapsed: bool,
    pub(super) remote_branches_collapsed: bool,
    pub(super) on_close_popover: Option<SidebarWindowFn>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WorktreeEntryMeta {
    pub(super) is_main: bool,
    pub(super) uncommitted_changes: usize,
    pub(super) ahead: usize,
    pub(super) behind: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SubmoduleEntryMeta {
    pub(super) initialized: bool,
    pub(super) dirty: bool,
    pub(super) conflicted: bool,
}

#[derive(Clone, Debug)]
pub(super) struct SidebarEntry {
    pub(super) id: ElementId,
    pub(super) group: SidebarGroup,
    pub(super) label: SharedString,
    pub(super) search_text: Option<SharedString>,
    pub(super) accessibility_label: Option<SharedString>,
    pub(super) tooltip: Option<SharedString>,
    pub(super) suffix: Option<SharedString>,
    pub(super) worktree_meta: Option<WorktreeEntryMeta>,
    pub(super) submodule_meta: Option<SubmoduleEntryMeta>,
    pub(super) active: bool,
    pub(super) depth: usize,
    pub(super) folder: Option<SidebarFolderId>,
    pub(super) remote_host: Option<String>,
    pub(super) action: EntryAction,
    pub(super) target: Option<SidebarTarget>,
}

impl SidebarEntry {
    pub(super) fn search_text(&self) -> &str {
        self.search_text.as_deref().unwrap_or(self.label.as_ref())
    }

    pub(super) fn accessibility_label(&self) -> &str {
        self.accessibility_label
            .as_deref()
            .unwrap_or_else(|| self.search_text())
    }
}

#[derive(Clone, Debug)]
pub(super) enum EntryAction {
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
pub enum SidebarTarget {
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
        dirty: bool,
        conflicted: bool,
    },
}

impl SidebarEntry {
    /// Branches and tags checkout on double click instead of being selected.
    pub(super) fn checkout_action(&self) -> Option<SidebarGitAction> {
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
    pub(super) fn switch_worktree_action(&self) -> Option<PathBuf> {
        match self.target.as_ref()? {
            SidebarTarget::Worktree(path) => Some(path.clone()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarStashAction {
    Apply,
    Pop,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarGitAction {
    CheckoutBranch(String),
    CheckoutRemoteBranch(String),
    CheckoutTag(String),
    DeleteTag(String),
    Stash {
        reference: String,
        action: SidebarStashAction,
    },
    RemoveWorktree(PathBuf),
    InitSubmodule(PathBuf),
    UpdateSubmodule(PathBuf),
    CommitSubmodule {
        path: PathBuf,
        message: String,
    },
    DiscardSubmoduleChanges(PathBuf),
    RemoveSubmodule(PathBuf),
    AddSubmodule {
        url: String,
        path: Option<String>,
    },
    ResolveSubmoduleConflict {
        path: PathBuf,
        resolution: githunk_core::SubmoduleConflictResolution,
    },
}

/// Resolves double-clicking or checking out a remote branch like `origin/feat`
/// to `(local_branch_name, create_tracking)`.
pub fn resolve_remote_branch_checkout(
    snapshot: &githunk_core::RepoSnapshot,
    remote_branch: &str,
) -> Option<(String, bool)> {
    if let Some((local, _)) = snapshot
        .branch_upstreams
        .iter()
        .find(|(_, upstream)| upstream.as_ref() == remote_branch)
    {
        return Some((local.to_string(), false));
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
    let has_local = snapshot
        .branches
        .iter()
        .any(|branch| branch.as_ref() == short);
    Some((short.to_owned(), !has_local))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteBranchDoubleClickPlan {
    /// No local branch exists yet: create a tracking local branch and switch to it.
    CreateTracking {
        local_branch: String,
        remote_branch: String,
    },
    /// A local branch already exists and points to the same commit as the remote branch.
    SwitchExisting {
        local_branch: String,
        already_checked_out: bool,
    },
    /// A local branch already exists at a different commit than the remote branch
    /// (GitKraken prompts to Reset Local to Here or Switch to Local).
    PromptDiverged {
        local_branch: String,
        remote_branch: String,
        local_short_oid: String,
        remote_short_oid: String,
        already_checked_out: bool,
    },
}

pub fn resolve_remote_branch_double_click(
    snapshot: &githunk_core::RepoSnapshot,
    remote_branch: &str,
) -> Option<RemoteBranchDoubleClickPlan> {
    let (local_branch, create_tracking) = resolve_remote_branch_checkout(snapshot, remote_branch)?;
    if create_tracking {
        return Some(RemoteBranchDoubleClickPlan::CreateTracking {
            local_branch,
            remote_branch: remote_branch.to_owned(),
        });
    }
    let already_checked_out = snapshot.branch == local_branch;
    let local_tip = snapshot.ref_tip(&local_branch);
    let remote_tip = snapshot.ref_tip(remote_branch);
    if let (Some(local_oid), Some(remote_oid)) = (local_tip, remote_tip)
        && local_oid != remote_oid
    {
        let local_hex = githunk_core::oid_hex(&local_oid);
        let remote_hex = githunk_core::oid_hex(&remote_oid);
        return Some(RemoteBranchDoubleClickPlan::PromptDiverged {
            local_branch,
            remote_branch: remote_branch.to_owned(),
            local_short_oid: local_hex.chars().take(7).collect(),
            remote_short_oid: remote_hex.chars().take(7).collect(),
            already_checked_out,
        });
    }
    Some(RemoteBranchDoubleClickPlan::SwitchExisting {
        local_branch,
        already_checked_out,
    })
}

impl SidebarGitAction {
    pub fn log_detail(&self) -> String {
        match self {
            Self::CheckoutBranch(name) => format!("checkout branch {name}"),
            Self::CheckoutRemoteBranch(name) => format!("checkout remote branch {name}"),
            Self::CheckoutTag(name) => format!("checkout tag {name}"),
            Self::DeleteTag(name) => format!("delete tag {name}"),
            Self::Stash { reference, action } => match action {
                SidebarStashAction::Apply => format!("stash apply {reference}"),
                SidebarStashAction::Pop => format!("stash pop {reference}"),
                SidebarStashAction::Drop => format!("stash drop {reference}"),
            },
            Self::RemoveWorktree(path) => format!("remove worktree {}", path.display()),
            Self::InitSubmodule(path) => format!("init submodule {}", path.display()),
            Self::UpdateSubmodule(path) => format!("update submodule {}", path.display()),
            Self::CommitSubmodule { path, .. } => format!("commit submodule {}", path.display()),
            Self::DiscardSubmoduleChanges(path) => {
                format!("discard submodule changes {}", path.display())
            }
            Self::RemoveSubmodule(path) => format!("remove submodule {}", path.display()),
            Self::AddSubmodule { url, .. } => format!("add submodule {url}"),
            Self::ResolveSubmoduleConflict { path, resolution } => {
                format!("resolve-submodule {} ({resolution:?})", path.display())
            }
        }
    }

    pub fn busy_message(&self) -> String {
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
            Self::InitSubmodule(_) => crate::t!("sidebar_menu.initializing_submodule").to_string(),
            Self::UpdateSubmodule(_) => crate::t!("sidebar_menu.updating_submodule").to_string(),
            Self::CommitSubmodule { .. } => {
                crate::t!("sidebar_menu.committing_submodule").to_string()
            }
            Self::DiscardSubmoduleChanges(_) => {
                crate::t!("sidebar_menu.discarding_submodule").to_string()
            }
            Self::RemoveSubmodule(_) => crate::t!("sidebar_menu.removing_submodule").to_string(),
            Self::AddSubmodule { .. } => crate::t!("sidebar_menu.adding_submodule").to_string(),
            Self::ResolveSubmoduleConflict { .. } => {
                crate::t!("conflict.saving_resolved").to_string()
            }
        }
    }

    pub fn success_message(&self) -> String {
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
            Self::InitSubmodule(_) => crate::t!("sidebar_menu.submodule_initialized").to_string(),
            Self::UpdateSubmodule(_) => crate::t!("sidebar_menu.submodule_updated").to_string(),
            Self::CommitSubmodule { .. } => {
                crate::t!("sidebar_menu.submodule_committed").to_string()
            }
            Self::DiscardSubmoduleChanges(_) => {
                crate::t!("sidebar_menu.submodule_discarded").to_string()
            }
            Self::RemoveSubmodule(_) => crate::t!("sidebar_menu.submodule_removed").to_string(),
            Self::AddSubmodule { .. } => crate::t!("sidebar_menu.submodule_added").to_string(),
            Self::ResolveSubmoduleConflict { path, .. } => crate::t!(
                "conflict.submodule_resolved",
                path = path.display().to_string()
            )
            .to_string(),
        }
    }

    pub fn is_dangerous(&self) -> bool {
        matches!(
            self,
            Self::DeleteTag(_)
                | Self::Stash {
                    action: SidebarStashAction::Drop,
                    ..
                }
                | Self::RemoveWorktree(_)
                | Self::DiscardSubmoduleChanges(_)
                | Self::RemoveSubmodule(_)
        )
    }

    pub fn confirmation(&self) -> (String, String, String) {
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
            Self::DiscardSubmoduleChanges(path) => (
                crate::t!("sidebar_menu.discard_submodule_title").to_string(),
                crate::t!(
                    "sidebar_menu.discard_submodule_description",
                    path = path.display().to_string()
                )
                .to_string(),
                crate::t!("sidebar_menu.discard_submodule").to_string(),
            ),
            Self::RemoveSubmodule(path) => (
                crate::t!("sidebar_menu.remove_submodule_title").to_string(),
                crate::t!(
                    "sidebar_menu.remove_submodule_description",
                    path = path.display().to_string()
                )
                .to_string(),
                crate::t!("sidebar_menu.remove_submodule").to_string(),
            ),
            _ => unreachable!("only destructive sidebar actions have confirmations"),
        }
    }
}

pub type SidebarScopeActiveFn = Rc<dyn Fn(u64, &Path, &App) -> bool>;
pub type SidebarWindowFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type SidebarSearchOptionsFn = Rc<dyn Fn(githunk_core::SearchOptions, &mut App)>;
pub type SidebarNotifyFn = Rc<dyn Fn(&mut App)>;
pub type SidebarRunGitActionFn =
    Rc<dyn Fn(Entity<RepoTab>, SidebarGitAction, PathBuf, &mut Window, &mut App)>;
pub type SidebarTabPathFn = Rc<dyn Fn(u64, PathBuf, &mut App)>;
pub type SidebarRevealCommitFn = Rc<dyn Fn(u64, [u8; 20], &mut App)>;
pub type SidebarRevealBranchSearchFn = Rc<dyn Fn(u64, [u8; 20], VisibilityTarget, &mut App)>;
pub type SidebarToggleCommitFn = Rc<dyn Fn(u64, [u8; 20], &mut Window, &mut App)>;
pub type SidebarPathFn = Rc<dyn Fn(PathBuf, &mut App)>;
pub type SidebarAddRemoteFn = Rc<dyn Fn(Entity<RepoTab>, String, String, Option<String>, &mut App)>;
pub type SidebarEditRemoteFn =
    Rc<dyn Fn(Entity<RepoTab>, String, String, String, Option<String>, &mut App)>;
pub type SidebarRemoveRemoteFn = Rc<dyn Fn(Entity<RepoTab>, String, &mut App)>;
pub type SidebarFetchRemoteFn = Rc<dyn Fn(Entity<RepoTab>, String, &mut App)>;
pub type SidebarVisibilityFn = Rc<dyn Fn(&Entity<RepoTab>, VisibilityTarget, &mut App)>;
pub type SidebarBranchViewModeFn = Rc<dyn Fn(BranchViewMode, &mut App)>;
pub type SidebarBranchSortOrderFn = Rc<dyn Fn(BranchSortOrder, &mut App)>;

#[derive(Clone)]
pub struct SidebarHost {
    pub is_scope_active: SidebarScopeActiveFn,
    pub on_clear_search: SidebarWindowFn,
    pub on_set_search_options: SidebarSearchOptionsFn,
    pub on_notify: SidebarNotifyFn,
    pub on_run_git_action: SidebarRunGitActionFn,
    pub on_switch_worktree: SidebarTabPathFn,
    pub on_reveal_commit: SidebarRevealCommitFn,
    pub on_reveal_searched_branch: SidebarRevealBranchSearchFn,
    pub on_toggle_commit: SidebarToggleCommitFn,
    pub on_enter_submodule: SidebarTabPathFn,
    pub on_open_repository: SidebarPathFn,
    pub on_add_remote: SidebarAddRemoteFn,
    pub on_edit_remote: SidebarEditRemoteFn,
    pub on_remove_remote: SidebarRemoveRemoteFn,
    pub on_fetch_remote: SidebarFetchRemoteFn,
    pub on_toggle_hide: SidebarVisibilityFn,
    pub on_toggle_solo: SidebarVisibilityFn,
    pub on_set_branch_view_mode: SidebarBranchViewModeFn,
    pub on_set_branch_sort_order: SidebarBranchSortOrderFn,
    pub commit_menu_host: crate::ui::CommitMenuHost,
}

pub struct SidebarSyncProps<'a> {
    pub tab: Option<Entity<RepoTab>>,
    pub active_group: SidebarGroup,
    pub grouping_separator: &'a str,
    pub branch_view_mode: BranchViewMode,
    pub branch_sort_order: BranchSortOrder,
    pub popover_visible: bool,
    pub search_input: Entity<InputState>,
    pub remote_account_badges: std::collections::BTreeMap<String, String>,
    pub host: SidebarHost,
    pub on_close_popover: Option<SidebarWindowFn>,
}

pub(super) type SelectSidebarEntry = Rc<dyn Fn(ElementId, &mut App)>;

#[derive(Clone)]
pub(super) struct SidebarActions {
    pub(super) tab: Entity<RepoTab>,
    pub(super) host: SidebarHost,
    pub(super) on_select: SelectSidebarEntry,
    pub(super) compact: bool,
}
