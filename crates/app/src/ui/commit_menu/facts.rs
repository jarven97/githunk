use super::*;

pub(crate) type CommitScopeActiveFn = Rc<dyn Fn(u64, &Path, &App) -> bool>;
pub(crate) type CommitCurrentFn = Rc<dyn Fn(u64, &Path, [u8; 20], &mut App) -> bool>;
pub(crate) type CommitCustomCommandsFn = Rc<dyn Fn(&App) -> Vec<CustomCommand>>;
pub(crate) type CommitRunOpFn =
    Rc<dyn Fn(Entity<RepoTab>, [u8; 20], CommitHistoryAction, &mut App) -> bool>;
pub(crate) type CommitAbortRebaseFn = Rc<dyn Fn(&Entity<RepoTab>, &mut App)>;
pub(crate) type CommitInteractiveRebaseFn =
    Rc<dyn Fn(Entity<RepoTab>, [u8; 20], &mut Window, &mut App)>;
pub(crate) type CommitBisectStartFn = Rc<dyn Fn(Entity<RepoTab>, [u8; 20], &mut App)>;
pub(crate) type CommitDeleteTagFn = Rc<dyn Fn(Entity<RepoTab>, String, &mut App)>;
pub(crate) type CommitDeleteRemoteTagFn = Rc<dyn Fn(Entity<RepoTab>, String, String, &mut App)>;
pub(crate) type CommitCopyPatchMenuFn = Rc<
    dyn Fn(
        &Entity<RepoTab>,
        githunk_git_core::CommitInfo,
        Option<String>,
        PopupMenu,
        &mut App,
    ) -> PopupMenu,
>;
pub(crate) type CommitCompareMenuFn =
    Rc<dyn Fn(&Entity<RepoTab>, githunk_git_core::CommitInfo, PopupMenu, &mut App) -> PopupMenu>;
pub(crate) type CommitOpenAuthorActivityFn = Rc<dyn Fn(String, String, &mut Window, &mut App)>;
pub(crate) type CommitRunCustomCmdFn =
    Rc<dyn Fn(Entity<RepoTab>, CustomCommand, [u8; 20], &mut App)>;
pub(crate) type CommitAddSoloFn = Rc<dyn Fn(&Entity<RepoTab>, Vec<VisibilityTarget>, &mut App)>;
pub(crate) type CommitClearVisFn = Rc<dyn Fn(&Entity<RepoTab>, &mut App)>;
pub(crate) type CommitToggleVisFn = Rc<dyn Fn(&Entity<RepoTab>, VisibilityTarget, &mut App)>;
pub(crate) type CommitBranchReviewFn = Rc<dyn Fn(String, bool, &mut App)>;
pub(crate) type CommitClearBookmarkFn = Rc<dyn Fn(String, &mut App)>;

#[derive(Clone)]
pub(crate) struct CommitMenuHost {
    pub(crate) is_scope_active: CommitScopeActiveFn,
    pub(crate) commit_action_is_current: CommitCurrentFn,
    pub(crate) custom_menu_commands: CommitCustomCommandsFn,
    pub(crate) run_commit_operation: CommitRunOpFn,
    pub(crate) abort_rebase: CommitAbortRebaseFn,
    pub(crate) continue_rebase: CommitAbortRebaseFn,
    pub(crate) skip_rebase: CommitAbortRebaseFn,
    pub(crate) open_interactive_rebase: CommitInteractiveRebaseFn,
    pub(crate) start_bisect_good: CommitBisectStartFn,
    pub(crate) delete_tag: CommitDeleteTagFn,
    pub(crate) delete_remote_tag: CommitDeleteRemoteTagFn,
    pub(crate) delete_tag_everywhere: CommitDeleteRemoteTagFn,
    pub(crate) append_copy_patch_menu: CommitCopyPatchMenuFn,
    pub(crate) append_compare_menu: CommitCompareMenuFn,
    pub(crate) open_author_activity: CommitOpenAuthorActivityFn,
    pub(crate) run_custom_command: CommitRunCustomCmdFn,
    pub(crate) add_solo_targets: CommitAddSoloFn,
    pub(crate) clear_history_visibility: CommitClearVisFn,
    pub(crate) toggle_solo: CommitToggleVisFn,
    pub(crate) toggle_hide: CommitToggleVisFn,
    pub(crate) start_branch_review: CommitBranchReviewFn,
    pub(crate) clear_branch_bookmark: CommitClearBookmarkFn,
}

#[derive(Clone)]
pub(crate) struct CommitMenuScope {
    pub(super) tab_id: u64,
    pub(super) worktree: PathBuf,
}

impl CommitMenuScope {
    pub(crate) fn new(tab: &RepoTab) -> Self {
        Self {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
        }
    }

    pub(super) fn is_active(&self, host: &CommitMenuHost, cx: &App) -> bool {
        (host.is_scope_active)(self.tab_id, &self.worktree, cx)
    }
}

#[derive(Clone)]
pub(super) struct CommitMenuTarget {
    pub(super) host: CommitMenuHost,
    pub(super) tab: Entity<RepoTab>,
    pub(super) scope: CommitMenuScope,
    pub(super) oid: [u8; 20],
}

/// What this commit means for the branches around it, resolved once so every
/// menu section is a plain decision instead of repeated snapshot walking.
#[derive(Clone, Default)]
pub(super) struct CommitMenuFacts {
    /// Local branches pointing at this commit, minus the checked out one.
    pub(super) branches: Vec<String>,
    /// The checked out branch, but only when this commit is its tip: pulling,
    /// pushing and setting an upstream all act on that branch.
    pub(super) current_branch: Option<String>,
    /// Remote branches (`origin/main`) whose tip is this commit.
    pub(super) remote_branches: Vec<String>,
    /// Local branches pointing at the owning branch tip when the clicked commit
    /// has no direct branch label of its own.
    pub(super) owner_branches: Vec<String>,
    /// Remote branches pointing at the owning branch tip when the clicked commit
    /// has no direct branch label of its own.
    pub(super) owner_remote_branches: Vec<String>,
    /// Every local branch, used to resolve associated local counterparts.
    pub(super) all_branches: Vec<String>,
    /// Every remote branch, used to resolve associated remote counterparts.
    pub(super) all_remote_branches: Vec<String>,
    /// Configured remote names (`origin`, `upstream`, ...).
    pub(super) remotes: Vec<String>,
    /// Configured local-to-remote upstream pairs.
    pub(super) branch_upstreams: Vec<(String, String)>,
    /// Specific branch that opened this menu from the sidebar, when applicable.
    pub(super) focused_branch: Option<String>,
    pub(super) remote: Option<String>,
    /// The branch HEAD points at, if it is not detached.
    pub(super) checked_out: Option<String>,
    pub(super) visibility: HistoryVisibility,
    /// A rewrite stopped on a conflict and is waiting for the user.
    pub(super) mid_rebase: bool,
}

impl CommitMenuFacts {
    pub(super) fn tip_of_current(&self) -> bool {
        self.current_branch.is_some()
    }

    pub(super) fn tracking_of(&self, branch: &str) -> Option<String> {
        if let Some((_, tracking)) = self
            .branch_upstreams
            .iter()
            .find(|(local, _)| local == branch)
            && self.remote_branches.iter().any(|name| name == tracking)
        {
            return Some(tracking.clone());
        }
        let remote = self.remote.as_ref()?;
        let tracking = format!("{remote}/{branch}");
        self.remote_branches
            .iter()
            .any(|name| name == &tracking)
            .then_some(tracking)
    }

    pub(super) fn associated_remotes_for(&self, local_branch: &str) -> Vec<String> {
        let mut associated = Vec::new();
        if let Some((_, tracking)) = self
            .branch_upstreams
            .iter()
            .find(|(local, _)| local == local_branch)
            && self.all_remote_branches.iter().any(|name| name == tracking)
        {
            associated.push(tracking.clone());
        }
        for remote in &self.remotes {
            let candidate = format!("{remote}/{local_branch}");
            if self
                .all_remote_branches
                .iter()
                .any(|name| name == &candidate)
                && !associated.contains(&candidate)
            {
                associated.push(candidate);
            }
        }
        if self.remotes.is_empty()
            && let Some(remote) = &self.remote
        {
            let candidate = format!("{remote}/{local_branch}");
            if self
                .all_remote_branches
                .iter()
                .any(|name| name == &candidate)
                && !associated.contains(&candidate)
            {
                associated.push(candidate);
            }
        }
        associated
    }

    pub(super) fn associated_locals_for(&self, remote_branch: &str) -> Vec<String> {
        let mut associated = Vec::new();
        for (local, tracking) in &self.branch_upstreams {
            if tracking == remote_branch
                && self.all_branches.iter().any(|branch| branch == local)
                && !associated.contains(local)
            {
                associated.push(local.clone());
            }
        }
        for remote in &self.remotes {
            let Some(local) = remote_branch
                .strip_prefix(remote)
                .and_then(|rest| rest.strip_prefix('/'))
            else {
                continue;
            };
            if self.all_branches.iter().any(|branch| branch == local)
                && !associated.iter().any(|name| name == local)
            {
                associated.push(local.to_owned());
            }
        }
        if self.remotes.is_empty()
            && let Some(remote) = &self.remote
            && let Some(local) = remote_branch
                .strip_prefix(remote)
                .and_then(|rest| rest.strip_prefix('/'))
            && self.all_branches.iter().any(|branch| branch == local)
            && !associated.iter().any(|name| name == local)
        {
            associated.push(local.to_owned());
        }
        associated
    }

    pub(super) fn visibility_target_for_branch(&self, name: &str) -> VisibilityTarget {
        if self.all_remote_branches.iter().any(|branch| branch == name) {
            VisibilityTarget::RemoteBranch(name.to_owned())
        } else {
            VisibilityTarget::LocalBranch(name.to_owned())
        }
    }

    pub(super) fn local_branches_on_commit(&self) -> Vec<String> {
        let mut locals = Vec::new();
        if let Some(current) = &self.current_branch {
            locals.push(current.clone());
        }
        for branch in &self.branches {
            if !locals.contains(branch) {
                locals.push(branch.clone());
            }
        }
        locals
    }

    pub(super) fn focused_local_branch(&self) -> Option<String> {
        let focused = self.focused_branch.as_deref()?;
        if self.current_branch.as_deref() == Some(focused)
            || self.branches.iter().any(|branch| branch == focused)
        {
            Some(focused.to_owned())
        } else {
            None
        }
    }

    pub(super) fn focused_remote_branch(&self) -> Option<String> {
        let focused = self.focused_branch.as_deref()?;
        self.remote_branches
            .iter()
            .any(|branch| branch == focused)
            .then(|| focused.to_owned())
    }

    pub(super) fn focusing_current_branch(&self) -> bool {
        self.current_branch.is_some()
            && self
                .focused_branch
                .as_deref()
                .is_none_or(|focused| self.current_branch.as_deref() == Some(focused))
    }

    pub(super) fn targeted_local_branches(&self) -> Vec<String> {
        if let Some(local) = self.focused_local_branch() {
            vec![local]
        } else if self.focused_remote_branch().is_some() {
            Vec::new()
        } else {
            self.local_branches_on_commit()
        }
    }

    pub(super) fn deletable_local_branches(&self) -> Vec<String> {
        if let Some(local) = self.focused_local_branch() {
            if self.current_branch.as_deref() == Some(local.as_str()) {
                Vec::new()
            } else {
                vec![local]
            }
        } else if self.focused_remote_branch().is_some() {
            Vec::new()
        } else {
            self.branches.clone()
        }
    }

    pub(super) fn targeted_remote_branches(&self) -> Vec<String> {
        if let Some(remote) = self.focused_remote_branch() {
            vec![remote]
        } else {
            self.remote_branches.clone()
        }
    }

    pub(super) fn primary_branch_on_commit(&self) -> Option<String> {
        self.focused_branch
            .clone()
            .or_else(|| self.current_branch.clone())
            .or_else(|| self.branches.first().cloned())
            .or_else(|| self.remote_branches.first().cloned())
    }

    /// Remote branches at this commit that can be checked out (skips remotes
    /// whose local branch already exists and is currently checked out).
    pub(super) fn checkoutable_remote_branches(&self) -> Vec<(String, String, bool)> {
        self.remote_branches
            .iter()
            .filter_map(|remote_branch| {
                let (_, local_branch) = split_remote(remote_branch);
                let exists_locally = self.all_branches.iter().any(|b| b == &local_branch);
                let already_checked_out =
                    self.checked_out.as_deref() == Some(local_branch.as_str());
                if already_checked_out && exists_locally {
                    None
                } else {
                    Some((remote_branch.clone(), local_branch, !exists_locally))
                }
            })
            .collect()
    }
}

pub(super) fn facts(
    target: &CommitMenuTarget,
    focused_branch: Option<String>,
    fallback_owner_oid: Option<[u8; 20]>,
    cx: &App,
) -> CommitMenuFacts {
    let tab = target.tab.read(cx);
    let mut facts = CommitMenuFacts {
        focused_branch,
        visibility: tab.history_visibility().clone(),
        mid_rebase: tab
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| githunk_git_core::rebase_in_progress(&snapshot.context)),
        ..CommitMenuFacts::default()
    };
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return facts;
    };
    let checked_out = (snapshot.branch != "HEAD").then(|| snapshot.branch.clone());
    facts.checked_out = checked_out.clone();
    facts.current_branch = checked_out
        .clone()
        .filter(|branch| branch_tip_is(snapshot, branch, target.oid));
    facts.branches = snapshot
        .branch_tips
        .iter()
        .filter(|(name, tip)| {
            *tip == target.oid
                && snapshot.branches.iter().any(|branch| branch == name)
                && checked_out.as_deref() != Some(name.as_ref())
        })
        .map(|(name, _)| name.to_string())
        .collect();
    facts.remote_branches = snapshot
        .branch_tips
        .iter()
        .filter(|(name, tip)| {
            *tip == target.oid && snapshot.remote_branches.iter().any(|branch| branch == name)
        })
        .map(|(name, _)| name.to_string())
        .collect();
    if facts.current_branch.is_none()
        && facts.branches.is_empty()
        && facts.remote_branches.is_empty()
        && let Some(owner_oid) = fallback_owner_oid.filter(|owner_oid| *owner_oid != target.oid)
    {
        if let Some(branch) = checked_out
            .as_ref()
            .filter(|branch| branch_tip_is(snapshot, branch, owner_oid))
        {
            facts.owner_branches.push(branch.clone());
        }
        for (name, tip) in &snapshot.branch_tips {
            if *tip == owner_oid
                && snapshot.branches.iter().any(|branch| branch == name)
                && checked_out.as_deref() != Some(name.as_ref())
            {
                facts.owner_branches.push(name.to_string());
            }
        }
        facts.owner_remote_branches = snapshot
            .branch_tips
            .iter()
            .filter(|(name, tip)| {
                *tip == owner_oid && snapshot.remote_branches.iter().any(|branch| branch == name)
            })
            .map(|(name, _)| name.to_string())
            .collect();
    }
    facts.all_branches = snapshot.branches.iter().map(|s| s.to_string()).collect();
    facts.all_remote_branches = snapshot
        .remote_branches
        .iter()
        .map(|s| s.to_string())
        .collect();
    facts.remotes = snapshot
        .remotes
        .iter()
        .map(|remote| remote.name.clone())
        .collect();
    facts.branch_upstreams = snapshot
        .branch_upstreams
        .iter()
        .map(|(branch, upstream)| (branch.to_string(), upstream.to_string()))
        .collect();
    facts.remote = snapshot
        .remotes
        .first()
        .map(|remote| remote.name.clone())
        .or_else(|| {
            snapshot
                .remote_branches
                .iter()
                .filter_map(|name| name.split_once('/').map(|(remote, _)| remote.to_owned()))
                .next()
        });
    facts
}

pub(super) fn branch_tip_is(
    snapshot: &githunk_git_core::RepoSnapshot,
    branch: &str,
    oid: [u8; 20],
) -> bool {
    snapshot
        .branch_tips
        .iter()
        .any(|(name, tip)| name.as_ref() == branch && *tip == oid)
}

pub(super) fn split_remote(name: &str) -> (String, String) {
    name.split_once('/')
        .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
        .unwrap_or_else(|| ("origin".to_owned(), name.to_owned()))
}
