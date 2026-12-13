use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragInsertSide {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CommitGraphColumn {
    Ref,
    Graph,
    Description,
    Date,
    Author,
    Commit,
}

impl CommitGraphColumn {
    pub(crate) const DEFAULT_ORDER: [Self; 6] = [
        Self::Ref,
        Self::Graph,
        Self::Description,
        Self::Date,
        Self::Author,
        Self::Commit,
    ];

    pub(crate) fn from_wire(value: &str) -> Option<Self> {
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

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Ref => t!("graph.column_refs").to_string(),
            Self::Graph => t!("graph.column_graph").to_string(),
            Self::Description => t!("graph.column_description").to_string(),
            Self::Date => t!("graph.column_date").to_string(),
            Self::Author => t!("graph.column_author").to_string(),
            Self::Commit => t!("graph.column_commit").to_string(),
        }
    }

    pub(crate) fn visible_columns(order: [Self; 6], hidden: &[Self]) -> Vec<Self> {
        order
            .into_iter()
            .filter(|column| *column == Self::Description || !hidden.contains(column))
            .collect()
    }

    pub(crate) fn reorder(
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

    pub(crate) fn min_width(self) -> f32 {
        match self {
            Self::Ref => 96.0,
            Self::Graph => 132.0,
            Self::Description => 120.0,
            Self::Date => 64.0,
            Self::Author => 80.0,
            Self::Commit => 48.0,
        }
    }

    pub(crate) fn max_width(self) -> f32 {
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

pub(crate) type CommitFileTreeRevision = (
    u64,
    u64,
    Option<[u8; 20]>,
    Option<Comparison>,
    usize,
    u64,
    ui::FileTreeView,
);
pub(crate) type FileTreeRevision = (u64, u64, PathBuf, u64, ui::FileTreeView);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AppTabId {
    Repository(u64),
    Hub,
    Settings,
    Activity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    #[default]
    General,
    Activity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BottomPanelTab {
    Terminal,
    #[default]
    RepoLog,
    Reflog,
    AppLog,
}

#[derive(Clone, Debug)]
pub(crate) enum CommitHistoryAction {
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
    /// Actions that name a branch, a path or a remote instead of identifying a
    /// commit, so they stay usable when that commit is outside the loaded page.
    pub(crate) fn needs_commit(&self) -> bool {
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

    pub(crate) fn busy_message(&self) -> String {
        match self {
            Self::Checkout | Self::CheckoutBranch(_) | Self::CheckoutRemoteBranch { .. } => {
                t!("commit_menu.checking_out").to_string()
            }
            Self::CreateBranch(_) => t!("commit_menu.creating_branch").to_string(),
            Self::DeleteBranch(_) => t!("commit_menu.deleting_branch").to_string(),
            Self::DeleteRemoteBranch { .. } | Self::DeleteBranchEverywhere { .. } => {
                t!("commit_menu.deleting_remote_branch").to_string()
            }
            Self::RenameBranch { .. } => t!("commit_menu.renaming_branch").to_string(),
            Self::CreateTag { .. } => t!("commit_menu.creating_tag").to_string(),
            Self::PushTag { .. } => t!("commit_menu.pushing_tag").to_string(),
            Self::AnnotateTag { .. } => t!("commit_menu.annotating_tag").to_string(),
            Self::RebaseOnto(_) => t!("commit_menu.rebasing").to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picking").to_string(),
            Self::Reset(_) => t!("commit_menu.resetting").to_string(),
            Self::Revert => t!("commit_menu.reverting").to_string(),
            Self::Pull | Self::PullBranch { .. } => t!("commit.pulling").to_string(),
            Self::Push | Self::PushBranch { .. } => t!("commit.pushing").to_string(),
            Self::MergeBranch(_) => t!("commit_menu.merging").to_string(),
            Self::SetUpstream { .. } => t!("commit_menu.setting_upstream").to_string(),
            Self::AddWorktree { .. } => t!("commit_menu.creating_worktree").to_string(),
            Self::ApplyPatch(_) => t!("commit_menu.applying_patch").to_string(),
            Self::EditMessage(_) => t!("commit_menu.editing_message").to_string(),
            Self::DropCommit => t!("commit_menu.dropping_commit").to_string(),
            Self::MoveUp => t!("commit_menu.moving_commit_up").to_string(),
            Self::MoveDown => t!("commit_menu.moving_commit").to_string(),
        }
    }

    pub(crate) fn success_message(&self) -> String {
        match self {
            Self::Checkout => t!("commit_menu.checked_out").to_string(),
            Self::CheckoutBranch(name) => {
                t!("commit_menu.branch_checked_out", name = name).to_string()
            }
            Self::CheckoutRemoteBranch { local_branch, .. } => {
                t!("commit_menu.branch_checked_out", name = local_branch).to_string()
            }
            Self::CreateBranch(name) => t!("commit_menu.branch_created", name = name).to_string(),
            Self::DeleteBranch(name) => t!("commit_menu.branch_deleted", name = name).to_string(),
            Self::DeleteRemoteBranch { remote, branch } => t!(
                "commit_menu.remote_branch_deleted",
                name = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::DeleteBranchEverywhere { remote, branch } => t!(
                "commit_menu.branch_deleted_everywhere",
                name = branch,
                remote = format!("{remote}/{branch}")
            )
            .to_string(),
            Self::RenameBranch { from, to } => {
                t!("commit_menu.branch_renamed", from = from, to = to).to_string()
            }
            Self::CreateTag { name, .. } => t!("commit_menu.tag_created", name = name).to_string(),
            Self::PushTag { remote, tag } => {
                t!("commit_menu.tag_pushed", name = tag, remote = remote).to_string()
            }
            Self::AnnotateTag { tag, .. } => {
                t!("commit_menu.tag_annotated", name = tag).to_string()
            }
            Self::RebaseOnto(target) => t!("commit_menu.rebased", target = target).to_string(),
            Self::CherryPick => t!("commit_menu.cherry_picked").to_string(),
            Self::Reset(_) => t!("commit_menu.reset_complete").to_string(),
            Self::Revert => t!("commit_menu.reverted").to_string(),
            Self::Pull | Self::PullBranch { .. } => t!("commit.pull_complete").to_string(),
            Self::Push | Self::PushBranch { .. } => t!("commit.push_complete").to_string(),
            Self::MergeBranch(name) => t!("commit_menu.merged", name = name).to_string(),
            Self::SetUpstream { tracking, .. } => {
                t!("commit_menu.upstream_set", name = tracking).to_string()
            }
            Self::AddWorktree { path, .. } => t!(
                "commit_menu.worktree_created",
                path = path.display().to_string()
            )
            .to_string(),
            Self::ApplyPatch(_) => t!("commit_menu.patch_applied").to_string(),
            Self::EditMessage(_) => t!("commit_menu.message_edited").to_string(),
            Self::DropCommit => t!("commit_menu.commit_dropped").to_string(),
            Self::MoveUp => t!("commit_menu.commit_moved_up").to_string(),
            Self::MoveDown => t!("commit_menu.commit_moved").to_string(),
        }
    }
}

impl AppTabId {
    pub(crate) const fn key(self) -> u64 {
        match self {
            Self::Repository(id) => id,
            Self::Hub => u64::MAX,
            Self::Settings => u64::MAX - 1,
            Self::Activity => u64::MAX - 2,
        }
    }
}

#[derive(Clone)]
pub(crate) struct AppTab {
    pub(crate) id: AppTabId,
    pub(crate) repository: Option<Entity<RepoTab>>,
}

pub(crate) struct DraggedAppTabLabel(pub(crate) String);

impl Render for DraggedAppTabLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_sm()
            .bg(cx.theme().colors.accent)
            .text_color(cx.theme().colors.accent_foreground)
            .child(self.0.clone())
    }
}

#[derive(Clone)]
pub(crate) struct BranchSwitcherItem {
    pub(crate) name: String,
}

impl SearchableListItem for BranchSwitcherItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.name
    }
}

pub(crate) type BranchSwitcherComboboxState = ComboboxState<SearchableVec<BranchSwitcherItem>>;

pub(crate) fn branch_switcher_items<S: AsRef<str>>(branches: &[S]) -> Vec<BranchSwitcherItem> {
    branches
        .iter()
        .map(|name| BranchSwitcherItem {
            name: name.as_ref().to_owned(),
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct RepoSwitcherItem {
    pub(crate) path: PathBuf,
    pub(crate) name: String,
    pub(crate) detail: String,
}

impl SearchableListItem for RepoSwitcherItem {
    type Value = PathBuf;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        self.name.to_lowercase().contains(&query) || self.detail.to_lowercase().contains(&query)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        div()
            .id(SharedString::from(format!(
                "repo-switcher-option:{}",
                self.path.display()
            )))
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(self.detail.clone()),
            )
    }

    fn value(&self) -> &PathBuf {
        &self.path
    }
}

pub(crate) type RepoSwitcherComboboxState = ComboboxState<SearchableVec<RepoSwitcherItem>>;

pub(crate) fn repository_tab_label(
    repository: &RepoTab,
    duplicate_names: &HashSet<String>,
) -> String {
    let name = repository.repo_name();
    if !duplicate_names.contains(&name) {
        return name;
    }
    let path = repository.navigation_root();
    path.parent().and_then(Path::file_name).map_or_else(
        || path.display().to_string(),
        |parent| {
            let parent = parent.to_string_lossy();
            format!("{name} ({parent})")
        },
    )
}

impl AppTab {
    pub(crate) fn hub() -> Self {
        Self {
            id: AppTabId::Hub,
            repository: None,
        }
    }

    pub(crate) fn settings() -> Self {
        Self {
            id: AppTabId::Settings,
            repository: None,
        }
    }

    pub(crate) fn activity() -> Self {
        Self {
            id: AppTabId::Activity,
            repository: None,
        }
    }

    pub(crate) fn repository(id: u64, repository: Entity<RepoTab>) -> Self {
        Self {
            id: AppTabId::Repository(id),
            repository: Some(repository),
        }
    }
}

pub(crate) struct CustomCommandInput {
    pub(crate) id: String,
    pub(crate) name: Entity<InputState>,
    pub(crate) program: Entity<InputState>,
    pub(crate) args: Entity<InputState>,
    pub(crate) confirm_before_run: bool,
}

impl CustomCommandInput {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn name(&self) -> &Entity<InputState> {
        &self.name
    }

    pub(crate) fn program(&self) -> &Entity<InputState> {
        &self.program
    }

    pub(crate) fn args(&self) -> &Entity<InputState> {
        &self.args
    }

    pub(crate) fn confirm_before_run(&self) -> bool {
        self.confirm_before_run
    }
}

pub(crate) struct BranchGroupingRuleInput {
    pub(crate) id: String,
    pub(crate) pattern: Entity<InputState>,
}

impl BranchGroupingRuleInput {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn pattern(&self) -> &Entity<InputState> {
        &self.pattern
    }
}

pub(crate) struct AuthorAliasGroupInput {
    pub(crate) id: String,
    pub(crate) display_name: Entity<InputState>,
    pub(crate) emails: Entity<InputState>,
}

impl AuthorAliasGroupInput {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn display_name(&self) -> &Entity<InputState> {
        &self.display_name
    }

    pub(crate) fn emails(&self) -> &Entity<InputState> {
        &self.emails
    }
}

pub(crate) const DIFF_STATE_CACHE_CAPACITY: usize = 3;
pub(crate) const COMPARISON_DIFF_CACHE_CAPACITY: usize = 2;
pub(crate) const SIDEBAR_DEFAULT_WIDTH: f32 = 17.;
pub(crate) const SIDEBAR_RAIL_WIDTH: f32 = 2.25;
/// The divider only snaps to the rail once it is essentially on top of it, so
/// narrow-but-usable widths stay expanded.
pub(crate) const SIDEBAR_COLLAPSE_SLACK: f32 = 0.5;
pub(crate) const SIDEBAR_MAX_WIDTH: f32 = 24.;
pub(crate) const SIDEBAR_COLLAPSE_THRESHOLD: f32 = SIDEBAR_RAIL_WIDTH + SIDEBAR_COLLAPSE_SLACK;
