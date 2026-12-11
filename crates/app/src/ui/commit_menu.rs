use std::path::PathBuf;

use git_core::{HistoryVisibility, ResetMode, VisibilityTarget};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::*;
use gpui_kit::{Entity, Focusable, Window, div, px, rems};

use crate::{CommitHistoryAction, GitHunk, state::RepoTab};

#[derive(Clone)]
pub(super) struct CommitMenuScope {
    tab_id: u64,
    worktree: PathBuf,
}

impl CommitMenuScope {
    pub(super) fn new(tab: &RepoTab) -> Self {
        Self {
            tab_id: tab.id,
            worktree: tab.active_worktree.clone(),
        }
    }

    fn is_active(&self, app: &GitHunk, cx: &gpui_kit::App) -> bool {
        app.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.id == self.tab_id && tab.active_worktree == self.worktree
        })
    }
}

#[derive(Clone)]
struct CommitMenuTarget {
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: [u8; 20],
}

/// What this commit means for the branches around it, resolved once so every
/// menu section is a plain decision instead of repeated snapshot walking.
#[derive(Clone, Default)]
struct CommitMenuFacts {
    /// Local branches pointing at this commit, minus the checked out one.
    branches: Vec<String>,
    /// The checked out branch, but only when this commit is its tip: pulling,
    /// pushing and setting an upstream all act on that branch.
    current_branch: Option<String>,
    /// Remote branches (`origin/main`) whose tip is this commit.
    remote_branches: Vec<String>,
    /// Local branches pointing at the owning branch tip when the clicked commit
    /// has no direct branch label of its own.
    owner_branches: Vec<String>,
    /// Remote branches pointing at the owning branch tip when the clicked commit
    /// has no direct branch label of its own.
    owner_remote_branches: Vec<String>,
    /// Every local branch, used to resolve associated local counterparts.
    all_branches: Vec<String>,
    /// Every remote branch, used to resolve associated remote counterparts.
    all_remote_branches: Vec<String>,
    /// Configured remote names (`origin`, `upstream`, ...).
    remotes: Vec<String>,
    /// Configured local-to-remote upstream pairs.
    branch_upstreams: Vec<(String, String)>,
    /// Specific branch that opened this menu from the sidebar, when applicable.
    focused_branch: Option<String>,
    remote: Option<String>,
    /// The branch HEAD points at, if it is not detached.
    checked_out: Option<String>,
    visibility: HistoryVisibility,
    /// A rewrite stopped on a conflict and is waiting for the user.
    mid_rebase: bool,
}

impl CommitMenuFacts {
    fn tip_of_current(&self) -> bool {
        self.current_branch.is_some()
    }

    fn tracking_of(&self, branch: &str) -> Option<String> {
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

    fn associated_remotes_for(&self, local_branch: &str) -> Vec<String> {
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

    fn associated_locals_for(&self, remote_branch: &str) -> Vec<String> {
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

    fn visibility_target_for_branch(&self, name: &str) -> VisibilityTarget {
        if self.all_remote_branches.iter().any(|branch| branch == name) {
            VisibilityTarget::RemoteBranch(name.to_owned())
        } else {
            VisibilityTarget::LocalBranch(name.to_owned())
        }
    }
}

fn facts(
    target: &CommitMenuTarget,
    focused_branch: Option<String>,
    fallback_owner_oid: Option<[u8; 20]>,
    cx: &gpui_kit::App,
) -> CommitMenuFacts {
    let tab = target.tab.read(cx);
    let mut facts = CommitMenuFacts {
        focused_branch,
        visibility: tab.history_visibility().clone(),
        mid_rebase: tab
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| git_core::rebase_in_progress(&snapshot.context)),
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
                && checked_out.as_ref() != Some(name)
        })
        .map(|(name, _)| name.clone())
        .collect();
    facts.remote_branches = snapshot
        .branch_tips
        .iter()
        .filter(|(name, tip)| {
            *tip == target.oid && snapshot.remote_branches.iter().any(|branch| branch == name)
        })
        .map(|(name, _)| name.clone())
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
                && checked_out.as_ref() != Some(name)
            {
                facts.owner_branches.push(name.clone());
            }
        }
        facts.owner_remote_branches = snapshot
            .branch_tips
            .iter()
            .filter(|(name, tip)| {
                *tip == owner_oid && snapshot.remote_branches.iter().any(|branch| branch == name)
            })
            .map(|(name, _)| name.clone())
            .collect();
    }
    facts.all_branches = snapshot.branches.clone();
    facts.all_remote_branches = snapshot.remote_branches.clone();
    facts.remotes = snapshot
        .remotes
        .iter()
        .map(|remote| remote.name.clone())
        .collect();
    facts.branch_upstreams = snapshot.branch_upstreams.clone();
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

fn branch_tip_is(snapshot: &git_core::RepoSnapshot, branch: &str, oid: [u8; 20]) -> bool {
    snapshot
        .branch_tips
        .iter()
        .any(|(name, tip)| name == branch && *tip == oid)
}

fn can_use_action(
    app: &GitHunk,
    tab: &Entity<RepoTab>,
    scope: &CommitMenuScope,
    oid: [u8; 20],
    cx: &gpui_kit::App,
) -> bool {
    scope.is_active(app, cx)
        && tab.read(cx).busy.is_none()
        && app.commit_action_is_current(scope.tab_id, &scope.worktree, oid, cx)
}

fn run_action(
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    cx: &mut gpui_kit::App,
) -> bool {
    target.app.update(cx, |app, cx| {
        can_use_action(app, &target.tab, &target.scope, target.oid, cx)
            && app.run_commit_operation(target.tab.clone(), target.oid, action, cx)
    })
}

fn menu_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            run_action(&target, action.clone(), cx);
        })
}

/// Runs an action that names a branch instead of the commit on screen, so it
/// stays valid even when that commit has left the loaded page of history.
fn menu_branch_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, _, cx| {
            let ready = {
                let app = target.app.read(cx);
                target.scope.is_active(app, cx) && target.tab.read(cx).busy.is_none()
            };
            if ready {
                target.app.update(cx, |app, cx| {
                    app.run_commit_operation(target.tab.clone(), target.oid, action.clone(), cx);
                });
            }
        })
}

/// One item when there is a single branch to choose, a submenu when there are
/// several, and a disabled explanation when there is none.
#[allow(clippy::too_many_arguments)]
fn branch_picker(
    menu: PopupMenu,
    icon: IconName,
    submenu_label: String,
    item_label: impl Fn(&str) -> String + Clone + 'static,
    choices: Vec<String>,
    empty_label: String,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
    on_pick: impl Fn(String, &mut Window, &mut gpui_kit::App) + Clone + 'static,
) -> PopupMenu {
    match choices.len() {
        0 => menu.item(
            PopupMenuItem::new(empty_label)
                .icon(Icon::new(icon))
                .disabled(true),
        ),
        1 => {
            let choice = choices[0].clone();
            let label = item_label(&choice);
            let on_pick = on_pick.clone();
            menu.item(
                PopupMenuItem::new(label)
                    .icon(Icon::new(icon))
                    .disabled(disabled)
                    .on_click(move |_, window, cx| on_pick(choice.clone(), window, cx)),
            )
        }
        _ => menu.submenu_with_icon(Some(Icon::new(icon)), submenu_label, window, cx, {
            move |submenu, _, _| {
                let mut submenu = submenu.min_w(px(240.0));
                for choice in &choices {
                    let label = item_label(choice);
                    let on_pick = on_pick.clone();
                    let chosen = choice.clone();
                    submenu = submenu.item(
                        PopupMenuItem::new(label)
                            .disabled(disabled)
                            .on_click(move |_, window, cx| on_pick(chosen.clone(), window, cx)),
                    );
                }
                submenu
            }
        }),
    }
}

fn split_remote(name: &str) -> (String, String) {
    name.split_once('/')
        .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
        .unwrap_or_else(|| ("origin".to_owned(), name.to_owned()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    menu: PopupMenu,
    app: Entity<GitHunk>,
    tab: Entity<RepoTab>,
    scope: CommitMenuScope,
    oid: Option<[u8; 20]>,
    focused_branch: Option<String>,
    fallback_owner_oid: Option<[u8; 20]>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let Some(oid) = oid else {
        return menu.min_w(px(240.0)).max_h(px(460.0)).scrollable(true);
    };
    let target = CommitMenuTarget {
        app,
        tab,
        scope,
        oid,
    };
    let facts = facts(&target, focused_branch, fallback_owner_oid, cx);
    let current = target.app.update(cx, |app, cx| {
        app.commit_action_is_current(
            target.scope.tab_id,
            target.scope.worktree.as_path(),
            target.oid,
            cx,
        )
    });
    let (disabled, custom_commands, custom_disabled) = {
        let app_read = target.app.read(cx);
        let disabled =
            target.tab.read(cx).busy.is_some() || !target.scope.is_active(app_read, cx) || !current;
        let custom_commands = app_read.custom_menu_commands();
        let custom_disabled =
            target.tab.read(cx).busy.is_some() || !target.scope.is_active(app_read, cx);
        (disabled, custom_commands, custom_disabled)
    };
    // The menu carries every branch action, so it follows the window height and
    // scrolls only when the window itself is short.
    let max_height = (window.viewport_size().height - px(120.0)).max(px(240.0));
    let mut menu = menu.min_w(px(300.0)).max_h(max_height).scrollable(true);

    // A stopped rebase has to be escapable from here, and GitKraken keeps it out
    // of the regular order, so it leads the menu and never leaves a stray rule
    // at the top.
    if facts.mid_rebase {
        let abort_target = target.clone();
        menu = menu
            .item(
                PopupMenuItem::new(crate::t!("commit_menu.abort_rebase").to_string())
                    .icon(Icon::new(IconName::TriangleAlert))
                    .on_click(move |_, _, cx| {
                        let target = abort_target.clone();
                        target
                            .app
                            .update(cx, |app, cx| app.abort_rebase(&target.tab, cx));
                    }),
            )
            .separator();
    }

    // Remote sync acts on the checked out branch, never on the commit alone.
    let tip_of_current = facts.tip_of_current() && !custom_disabled;
    menu = menu
        .item(menu_action(
            crate::t!("commit_menu.pull").to_string(),
            IconName::CloudDownload,
            &target,
            CommitHistoryAction::Pull,
            !tip_of_current,
        ))
        .item(menu_action(
            crate::t!("commit_menu.push").to_string(),
            IconName::CloudUpload,
            &target,
            CommitHistoryAction::Push,
            !tip_of_current,
        ));
    let upstream =
        facts
            .current_branch
            .clone()
            .zip(facts.remote.clone())
            .map(|(branch, remote)| CommitHistoryAction::SetUpstream {
                tracking: format!("{remote}/{branch}"),
                branch,
            });
    menu = menu.item(match upstream {
        Some(action) => menu_branch_action(
            crate::t!("commit_menu.set_upstream").to_string(),
            IconName::Link,
            &target,
            action,
            custom_disabled,
        ),
        None => PopupMenuItem::new(crate::t!("commit_menu.set_upstream").to_string())
            .icon(Icon::new(IconName::Link))
            .disabled(true),
    });

    // Checkout: every branch this commit labels, then the detached head.
    let checkout_branches = facts.branches.clone();
    let checkout_target = target.clone();
    menu = menu.separator().submenu_with_icon(
        Some(Icon::new(IconName::GitCommitVertical)),
        crate::t!("commit_menu.checkout").to_string(),
        window,
        cx,
        move |submenu, _, _| {
            let mut submenu = submenu.min_w(px(280.0));
            for branch in &checkout_branches {
                let label = crate::t!("commit_menu.checkout_named", name = branch).to_string();
                let action = CommitHistoryAction::CheckoutBranch(branch.clone());
                submenu = submenu.item(menu_action(
                    label,
                    IconName::GitBranch,
                    &checkout_target,
                    action,
                    disabled,
                ));
            }
            submenu.item(menu_action(
                crate::t!("commit_menu.checkout_detached").to_string(),
                IconName::GitCommitVertical,
                &checkout_target,
                CommitHistoryAction::Checkout,
                disabled,
            ))
        },
    );

    // A worktree starts at a commit or at one of its branches.
    let worktree_target = target.clone();
    let worktree_branches = facts.branches.clone();
    let worktree_start = git_core::oid_hex(&oid);
    menu = menu.submenu_with_icon(
        Some(Icon::new(IconName::FolderPlus)),
        crate::t!("commit_menu.worktree").to_string(),
        window,
        cx,
        move |submenu, _, _| {
            let mut submenu = submenu.min_w(px(280.0));
            for branch in &worktree_branches {
                let label = crate::t!("commit_menu.worktree_named", name = branch).to_string();
                let target = worktree_target.clone();
                let start = branch.clone();
                submenu = submenu.item(
                    PopupMenuItem::new(label)
                        .icon(Icon::new(IconName::GitBranch))
                        .disabled(disabled)
                        .on_click(move |_, window, cx| {
                            open_worktree_dialog(&target, start.clone(), window, cx);
                        }),
                );
            }
            let target = worktree_target.clone();
            let start = worktree_start.clone();
            submenu.item(
                PopupMenuItem::new(crate::t!("commit_menu.worktree_commit").to_string())
                    .icon(Icon::new(IconName::GitCommitVertical))
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        open_worktree_dialog(&target, start.clone(), window, cx);
                    }),
            )
        },
    );

    menu = menu
        .separator()
        .item(name_dialog_action(
            crate::t!("commit_menu.create_branch").to_string(),
            IconName::GitBranch,
            &target,
            NameDialogKind::Branch,
            disabled,
        ))
        .item(menu_action(
            crate::t!("commit_menu.cherry_pick").to_string(),
            IconName::GitFork,
            &target,
            CommitHistoryAction::CherryPick,
            disabled,
        ));
    let reset_target = target.clone();
    // GitKraken names the branch the reset moves, so the row cannot be mistaken
    // for one that rewrites the commit itself.
    let reset_label = match facts.checked_out.as_deref() {
        Some(branch) => crate::t!("commit_menu.reset_named", name = branch).to_string(),
        None => crate::t!("commit_menu.reset").to_string(),
    };
    menu = menu
        .submenu_with_icon(
            Some(Icon::new(IconName::RotateCcw)),
            reset_label,
            window,
            cx,
            move |submenu, _, _| {
                submenu
                    .min_w(px(324.0))
                    .item(reset_menu_item(
                        crate::t!("commit_menu.reset_soft").to_string(),
                        ResetMode::Soft,
                        &reset_target,
                        disabled,
                    ))
                    .item(reset_menu_item(
                        crate::t!("commit_menu.reset_mixed").to_string(),
                        ResetMode::Mixed,
                        &reset_target,
                        disabled,
                    ))
                    .item(reset_menu_item(
                        crate::t!("commit_menu.reset_hard").to_string(),
                        ResetMode::Hard,
                        &reset_target,
                        disabled,
                    ))
            },
        )
        .item(edit_message_action(&target, disabled))
        .item(menu_action(
            crate::t!("commit_menu.revert").to_string(),
            IconName::Undo2,
            &target,
            CommitHistoryAction::Revert,
            disabled,
        ))
        .separator()
        .item(menu_action(
            crate::t!("commit_menu.drop_commit").to_string(),
            IconName::Trash,
            &target,
            CommitHistoryAction::DropCommit,
            disabled,
        ))
        .item(menu_action(
            crate::t!("commit_menu.move_down").to_string(),
            IconName::ArrowDown,
            &target,
            CommitHistoryAction::MoveDown,
            disabled,
        ))
        .separator();

    // Branch-scoped actions stay flat, in the order GitKraken shows them: the
    // patch first, then rename, then the three deletes.
    menu = branch_section(menu, &target, &facts, custom_disabled, window, cx);

    // Copying and patch extraction follow the branch actions, again flat, the
    // way GitKraken lists them.
    let commit = target.tab.read(cx).history().and_then(|history| {
        history
            .commits
            .iter()
            .find(|commit| commit.oid == target.oid)
            .cloned()
    });
    if let Some(commit) = commit {
        menu = menu.separator();
        menu = target.app.update(cx, |app, cx| {
            app.commit_context_menu(&target.tab, commit, menu, cx)
        });
    }
    menu = menu.separator();

    // Solo narrows the graph to the focused/commit branches and their directly
    // linked local/remote counterparts without listing unrelated branches.
    menu = solo_submenu(menu, &target, &facts, custom_disabled, window, cx);
    menu = hide_menu_entry(menu, &target, &facts, custom_disabled, window, cx);

    menu = menu
        .separator()
        .item(name_dialog_action(
            crate::t!("commit_menu.create_tag").to_string(),
            IconName::TagPlus,
            &target,
            NameDialogKind::Tag,
            disabled,
        ))
        .item(name_dialog_action(
            crate::t!("commit_menu.create_annotated_tag").to_string(),
            IconName::Tag,
            &target,
            NameDialogKind::AnnotatedTag,
            disabled,
        ));

    if !custom_commands.is_empty() {
        menu = menu
            .separator()
            .label(crate::t!("custom_command.section").to_string());
        for command in custom_commands {
            let label = command.name.clone();
            let app = target.app.clone();
            let tab = target.tab.clone();
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(Icon::new(IconName::Terminal))
                    .disabled(custom_disabled)
                    .on_click(move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.run_custom_command(tab.clone(), command.clone(), oid, cx);
                        });
                    }),
            );
        }
    }
    menu
}

fn push_unique<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if !items.contains(&item) {
        items.push(item);
    }
}

fn solo_submenu(
    menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let mut priority_local = Vec::new();
    let mut priority_remote = Vec::new();
    if let Some(focused) = &facts.focused_branch {
        match facts.visibility_target_for_branch(focused) {
            VisibilityTarget::LocalBranch(name) => push_unique(&mut priority_local, name),
            VisibilityTarget::RemoteBranch(name) => push_unique(&mut priority_remote, name),
            VisibilityTarget::Remote(_) => {}
        }
    } else {
        if let Some(current) = &facts.current_branch {
            push_unique(&mut priority_local, current.clone());
        }
        for branch in &facts.branches {
            push_unique(&mut priority_local, branch.clone());
        }
        for branch in &facts.remote_branches {
            push_unique(&mut priority_remote, branch.clone());
        }
        if priority_local.is_empty() && priority_remote.is_empty() {
            for branch in &facts.owner_branches {
                push_unique(&mut priority_local, branch.clone());
            }
            for branch in &facts.owner_remote_branches {
                push_unique(&mut priority_remote, branch.clone());
            }
        }
    }

    let initial_local = priority_local.clone();
    let initial_remote = priority_remote.clone();
    let mut local_pairs = Vec::new();
    for local in &initial_local {
        for remote in facts.associated_remotes_for(local) {
            push_unique(&mut local_pairs, (local.clone(), remote.clone()));
            push_unique(&mut priority_remote, remote);
        }
    }
    for remote in &initial_remote {
        for local in facts.associated_locals_for(remote) {
            push_unique(&mut priority_local, local.clone());
            push_unique(&mut local_pairs, (local, remote.clone()));
        }
    }

    let solo_target = target.clone();
    let visibility = facts.visibility.clone();
    menu.submenu_with_icon(
        Some(Icon::new(IconName::Eye)),
        crate::t!("commit_menu.solo").to_string(),
        window,
        cx,
        move |submenu, _, _| {
            let mut submenu = submenu.max_h(px(420.0)).scrollable(true).min_w(px(280.0));
            let mut has_items = false;

            for branch in &priority_local {
                submenu = solo_visibility_item(
                    submenu,
                    VisibilityTarget::LocalBranch(branch.clone()),
                    &solo_target,
                    &visibility,
                    IconName::GitBranch,
                    disabled,
                );
                has_items = true;
            }
            for (branch, remote_branch) in &local_pairs {
                let both_soloed = visibility
                    .is_soloed(&VisibilityTarget::LocalBranch(branch.clone()))
                    && visibility.is_soloed(&VisibilityTarget::RemoteBranch(remote_branch.clone()));
                let target = solo_target.clone();
                let branch_name = branch.clone();
                let remote_name = remote_branch.clone();
                submenu = submenu.item(
                    PopupMenuItem::new(
                        crate::t!(
                            "commit_menu.solo_with_remote",
                            branch = branch,
                            remote = remote_branch
                        )
                        .to_string(),
                    )
                    .icon(Icon::new(IconName::Link))
                    .disabled(disabled || both_soloed)
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        let targets = vec![
                            VisibilityTarget::LocalBranch(branch_name.clone()),
                            VisibilityTarget::RemoteBranch(remote_name.clone()),
                        ];
                        target
                            .app
                            .update(cx, |app, cx| app.add_solo_targets(&target.tab, targets, cx));
                    }),
                );
                has_items = true;
            }
            for branch in &priority_remote {
                submenu = solo_visibility_item(
                    submenu,
                    VisibilityTarget::RemoteBranch(branch.clone()),
                    &solo_target,
                    &visibility,
                    IconName::Globe,
                    disabled,
                );
                has_items = true;
            }

            if has_items {
                submenu = submenu.separator();
            }
            let target = solo_target.clone();
            submenu.item(
                PopupMenuItem::new(crate::t!("commit_menu.solo_exit").to_string())
                    .disabled(disabled || visibility.is_empty())
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        target
                            .app
                            .update(cx, |app, cx| app.clear_history_visibility(&target.tab, cx));
                    }),
            )
        },
    )
}

fn solo_visibility_item(
    menu: PopupMenu,
    item: VisibilityTarget,
    target: &CommitMenuTarget,
    visibility: &HistoryVisibility,
    icon: IconName,
    disabled: bool,
) -> PopupMenu {
    let active = visibility.is_soloed(&item);
    let label = if active {
        crate::t!("commit_menu.solo_stop_named", name = item.label()).to_string()
    } else {
        crate::t!("commit_menu.solo_named", name = item.label()).to_string()
    };
    let target = target.clone();
    menu.item(
        PopupMenuItem::new(label)
            .icon(Icon::new(icon))
            .disabled(disabled)
            .on_click(move |_, _, cx| {
                let target = target.clone();
                let item = item.clone();
                target
                    .app
                    .update(cx, |app, cx| app.toggle_solo(&target.tab, item, cx));
            }),
    )
}

fn hide_menu_entry(
    menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let mut candidates = Vec::new();
    if let Some(focused) = &facts.focused_branch {
        push_unique(&mut candidates, facts.visibility_target_for_branch(focused));
    }
    if let Some(current) = &facts.current_branch {
        push_unique(
            &mut candidates,
            VisibilityTarget::LocalBranch(current.clone()),
        );
    }
    for branch in &facts.branches {
        push_unique(
            &mut candidates,
            VisibilityTarget::LocalBranch(branch.clone()),
        );
    }
    for branch in &facts.remote_branches {
        push_unique(
            &mut candidates,
            VisibilityTarget::RemoteBranch(branch.clone()),
        );
    }
    for hidden in &facts.visibility.hidden {
        push_unique(&mut candidates, hidden.clone());
    }
    if candidates.is_empty() {
        return menu;
    }
    let visibility = &facts.visibility;
    if candidates.len() == 1 {
        let candidate = candidates.into_iter().next().expect("single candidate");
        return hide_visibility_item(menu, candidate, target, visibility, disabled);
    }
    let hide_target = target.clone();
    let visibility = visibility.clone();
    menu.submenu_with_icon(
        Some(Icon::new(IconName::EyeOff)),
        crate::t!("commit_menu.hide").to_string(),
        window,
        cx,
        move |mut submenu, _, _| {
            submenu = submenu.max_h(px(360.0)).scrollable(true).min_w(px(260.0));
            for candidate in &candidates {
                submenu = hide_visibility_item(
                    submenu,
                    candidate.clone(),
                    &hide_target,
                    &visibility,
                    disabled,
                );
            }
            submenu
        },
    )
}

fn hide_visibility_item(
    menu: PopupMenu,
    item: VisibilityTarget,
    target: &CommitMenuTarget,
    visibility: &HistoryVisibility,
    disabled: bool,
) -> PopupMenu {
    let is_hidden = visibility.is_hidden(&item);
    let label = if is_hidden {
        crate::t!("commit_menu.show_named", name = item.label()).to_string()
    } else {
        crate::t!("commit_menu.hide_named", name = item.label()).to_string()
    };
    let icon = if is_hidden {
        IconName::Eye
    } else {
        IconName::EyeOff
    };
    let target = target.clone();
    menu.item(
        PopupMenuItem::new(label)
            .icon(Icon::new(icon))
            .disabled(disabled)
            .on_click(move |_, _, cx| {
                let target = target.clone();
                let item = item.clone();
                target
                    .app
                    .update(cx, |app, cx| app.toggle_hide(&target.tab, item, cx));
            }),
    )
}

/// Branch-scoped actions: patch, rename, delete local, delete remote, delete
/// both. Kept together because they all name a branch instead of the commit.
fn branch_section(
    mut menu: PopupMenu,
    target: &CommitMenuTarget,
    facts: &CommitMenuFacts,
    custom_disabled: bool,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let patch = cx.read_from_clipboard().and_then(|item| item.text());
    menu = menu.item(match patch {
        Some(patch) if !patch.trim().is_empty() => menu_branch_action(
            crate::t!("commit_menu.apply_patch").to_string(),
            IconName::FileDiff,
            target,
            CommitHistoryAction::ApplyPatch(patch.into_bytes()),
            custom_disabled,
        ),
        _ => PopupMenuItem::new(crate::t!("commit_menu.apply_patch").to_string())
            .icon(Icon::new(IconName::FileDiff))
            .disabled(true),
    });

    menu = branch_picker(
        menu,
        IconName::GitBranch,
        crate::t!("commit_menu.rename_branch").to_string(),
        |branch| crate::t!("commit_menu.rename_named", name = branch).to_string(),
        facts.branches.clone(),
        crate::t!("commit_menu.rename_branch_unavailable").to_string(),
        custom_disabled,
        window,
        cx,
        {
            let target = target.clone();
            move |branch, window, cx| open_rename_dialog(&target, branch, window, cx)
        },
    );

    menu = branch_picker(
        menu,
        IconName::GitBranchMinus,
        crate::t!("commit_menu.delete_branch").to_string(),
        |branch| crate::t!("commit_menu.delete_branch_named", name = branch).to_string(),
        facts.branches.clone(),
        delete_branch_reason(facts),
        custom_disabled,
        window,
        cx,
        {
            let target = target.clone();
            move |branch, window, cx| confirm_delete_branch(&target, branch, window, cx)
        },
    );

    menu = branch_picker(
        menu,
        IconName::CloudOff,
        crate::t!("commit_menu.delete_remote_branch").to_string(),
        |name| crate::t!("commit_menu.delete_branch_named", name = name).to_string(),
        facts.remote_branches.clone(),
        crate::t!("commit_menu.delete_remote_branch_unavailable").to_string(),
        custom_disabled,
        window,
        cx,
        {
            let target = target.clone();
            move |name, window, cx| {
                let (remote, branch) = split_remote(&name);
                confirm_delete_remote_branch(&target, remote, branch, window, cx)
            }
        },
    );

    let both_facts = facts.clone();
    let both = facts
        .branches
        .iter()
        .filter(|branch| both_facts.tracking_of(branch).is_some())
        .cloned()
        .collect::<Vec<_>>();
    let label_facts = both_facts.clone();
    menu = branch_picker(
        menu,
        IconName::Trash,
        crate::t!("commit_menu.delete_both").to_string(),
        move |branch| {
            let tracking = label_facts.tracking_of(branch).unwrap_or_default();
            crate::t!(
                "commit_menu.delete_both_named",
                name = branch,
                remote = tracking
            )
            .to_string()
        },
        both,
        crate::t!("commit_menu.delete_both_unavailable").to_string(),
        custom_disabled,
        window,
        cx,
        {
            let target = target.clone();
            let facts = facts.clone();
            move |branch, window, cx| {
                let Some(tracking) = facts.tracking_of(&branch) else {
                    return;
                };
                let (remote, _) = split_remote(&tracking);
                confirm_delete_both(&target, remote, branch, window, cx);
            }
        },
    );

    menu
}

fn delete_branch_reason(facts: &CommitMenuFacts) -> String {
    if facts.branches.is_empty() && facts.tip_of_current() {
        return crate::t!("commit_menu.delete_branch_is_current").to_string();
    }
    crate::t!("commit_menu.delete_branch_no_local").to_string()
}

fn edit_message_action(target: &CommitMenuTarget, disabled: bool) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(crate::t!("commit_menu.edit_message").to_string())
        .icon(Icon::new(IconName::MessageSquare))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let app = target.app.clone();
            app.update(cx, |app, cx| {
                if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                    open_message_dialog(&target, window, cx);
                }
            });
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NameDialogKind {
    Branch,
    Tag,
    AnnotatedTag,
}

fn name_dialog_action(
    label: String,
    icon: IconName,
    target: &CommitMenuTarget,
    kind: NameDialogKind,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            let app = target.app.clone();
            app.update(cx, |app, cx| {
                if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                    open_name_dialog(&target, kind, window, cx);
                }
            })
        })
}

fn reset_menu_item(
    label: String,
    mode: ResetMode,
    target: &CommitMenuTarget,
    disabled: bool,
) -> PopupMenuItem {
    let target = target.clone();
    let hard_reset = mode == ResetMode::Hard;
    PopupMenuItem::new(label)
        .icon(Icon::new(if hard_reset {
            IconName::TriangleAlert
        } else {
            IconName::CornerUpLeft
        }))
        .disabled(disabled)
        .on_click(move |_, window, cx| {
            if hard_reset {
                let app = target.app.clone();
                app.update(cx, |app, cx| {
                    if can_use_action(app, &target.tab, &target.scope, target.oid, cx) {
                        confirm_hard_reset(&target, window, cx);
                    }
                });
            } else {
                run_action(&target, CommitHistoryAction::Reset(mode), cx);
            }
        })
}

fn confirm_delete_branch(
    target: &CommitMenuTarget,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    // Opening a dialog from the menu item that is being dismissed would place it
    // in the menu's own layer, so it waits for the dismissal to finish.
    let target = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let value = target.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.delete_branch_title", name = &branch).to_string())
                .description(
                    crate::t!("commit_menu.delete_branch_description", name = &branch).to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_branch").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteBranch(branch.clone()),
                            cx,
                        )
                    }
                })
        });
    });
}

fn confirm_delete_remote_branch(
    target: &CommitMenuTarget,
    remote: String,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    // The dialog has to outlive the menu that opened it, so it is created once
    // the menu's dismissal has finished.
    let value = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let full = format!("{remote}/{branch}");
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(
                    crate::t!("commit_menu.delete_remote_branch_title", name = &full).to_string(),
                )
                .description(
                    crate::t!(
                        "commit_menu.delete_remote_branch_description",
                        name = &branch,
                        remote = &remote
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_branch").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let remote = remote.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteRemoteBranch {
                                remote: remote.clone(),
                                branch: branch.clone(),
                            },
                            cx,
                        )
                    }
                })
        });
    });
}

fn confirm_delete_both(
    target: &CommitMenuTarget,
    remote: String,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let value = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let full = format!("{remote}/{branch}");
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.delete_both_title", name = &branch).to_string())
                .description(
                    crate::t!(
                        "commit_menu.delete_both_description",
                        name = &branch,
                        remote = &full
                    )
                    .to_string(),
                )
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.delete_both").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = value.clone();
                    let remote = remote.clone();
                    let branch = branch.clone();
                    move |_, _, cx| {
                        run_branch_action(
                            &value,
                            CommitHistoryAction::DeleteBranchEverywhere {
                                remote: remote.clone(),
                                branch: branch.clone(),
                            },
                            cx,
                        )
                    }
                })
        });
    });
}

/// A branch action is valid without the commit being on screen, so it checks
/// only that the tab is still the one being viewed and is not mid-operation.
fn run_branch_action(
    target: &CommitMenuTarget,
    action: CommitHistoryAction,
    cx: &mut gpui_kit::App,
) -> bool {
    let ready = {
        let app = target.app.read(cx);
        target.scope.is_active(app, cx) && target.tab.read(cx).busy.is_none()
    };
    ready
        && target.app.update(cx, |app, cx| {
            app.run_commit_operation(target.tab.clone(), target.oid, action, cx)
        })
}

fn open_name_dialog(
    target: &CommitMenuTarget,
    kind: NameDialogKind,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let oid = target.oid;
    let annotated = kind == NameDialogKind::AnnotatedTag;
    let title = match kind {
        NameDialogKind::Branch => crate::t!("commit_menu.create_branch"),
        NameDialogKind::Tag => crate::t!("commit_menu.create_tag"),
        NameDialogKind::AnnotatedTag => crate::t!("commit_menu.create_annotated_tag"),
    }
    .to_string();
    let name_label = if kind == NameDialogKind::Branch {
        crate::t!("commit_menu.branch_name_label").to_string()
    } else {
        crate::t!("commit_menu.tag_name_label").to_string()
    };
    let placeholder = if kind == NameDialogKind::Branch {
        crate::t!("commit_menu.branch_name_placeholder").to_string()
    } else {
        crate::t!("commit_menu.tag_name_placeholder").to_string()
    };
    let name_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let message_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("commit_menu.tag_message_placeholder").to_string())
    });
    let focus_name = name_input.clone();
    window.defer(cx, move |window, cx| {
        focus_name.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_name = name_input.clone();
    let submit_message = message_input.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let name = submit_name.read(cx).value().trim().to_string();
        let message = annotated.then(|| submit_message.read(cx).value().trim().to_string());
        if name.is_empty() {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(match kind {
                    NameDialogKind::Branch => {
                        crate::t!("commit_menu.branch_name_required").to_string()
                    }
                    _ => crate::t!("commit_menu.tag_name_required").to_string(),
                });
                cx.notify();
            });
            return false;
        }
        if message.as_ref().is_some_and(|message| message.is_empty()) {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(crate::t!("commit_menu.tag_message_required").to_string());
                cx.notify();
            });
            return false;
        }
        let action = match kind {
            NameDialogKind::Branch => CommitHistoryAction::CreateBranch(name),
            NameDialogKind::Tag => CommitHistoryAction::CreateTag {
                name,
                message: None,
            },
            NameDialogKind::AnnotatedTag => CommitHistoryAction::CreateTag { name, message },
        };
        run_action(&target, action, cx)
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, _cx| {
        let submit = submit.clone();
        dialog
            .title(title.clone())
            .child(
                div()
                    .w(rems(26.).to_pixels(window.rem_size()))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!(
                        "commit_menu.from_commit",
                        oid = git_core::oid_hex(&oid)[..8].to_string()
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(name_label.clone()),
                    )
                    .child(
                        Input::new(&name_input)
                            .id(if kind == NameDialogKind::Branch {
                                "commit-branch-name-input"
                            } else {
                                "commit-tag-name-input"
                            })
                            .aria_label(name_label.clone())
                            .prefix(Icon::new(if kind == NameDialogKind::Branch {
                                IconName::GitBranch
                            } else {
                                IconName::Tag
                            }))
                            .cleanable(true)
                            .w_full(),
                    )
                    .when(annotated, |content| {
                        content
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(crate::t!("commit_menu.tag_message_label")),
                            )
                            .child(
                                Input::new(&message_input)
                                    .id("commit-tag-message-input")
                                    .aria_label(
                                        crate::t!("commit_menu.tag_message_label").to_string(),
                                    )
                                    .prefix(Icon::new(IconName::MessageSquare))
                                    .cleanable(true)
                                    .w_full(),
                            )
                    }),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new().child(
                            Button::new("commit-menu-create")
                                .label(crate::t!("common.create").to_string()),
                        ),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

/// Single-input dialog used for renaming a branch and rewriting a message.
#[allow(clippy::too_many_arguments)]
fn open_text_dialog(
    target: &CommitMenuTarget,
    title: String,
    description: String,
    label: String,
    placeholder: String,
    initial: String,
    confirm: String,
    icon: IconName,
    action: impl Fn(String) -> CommitHistoryAction + Clone + 'static,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    if !initial.is_empty() {
        input.update(cx, |input, cx| input.set_value(initial, window, cx));
        let select = input.clone();
        window.defer(cx, move |window, cx| {
            select.update(cx, |input, cx| input.select_all(window, cx));
        });
    }
    let focus_input = input.clone();
    window.defer(cx, move |window, cx| {
        focus_input.read(cx).focus_handle(cx).focus(window, cx);
    });
    let submit_input = input.clone();
    let required = crate::t!("commit_menu.text_required").to_string();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let value = submit_input.read(cx).value().trim().to_string();
        if value.is_empty() {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(required.clone());
                cx.notify();
            });
            return false;
        }
        run_action(&target, action(value), cx)
    };
    let colors = cx.theme().colors;
    window.open_dialog(cx, move |dialog, window, _cx| {
        let submit = submit.clone();
        dialog
            .title(title.clone())
            .child(
                div()
                    .w(rems(26.).to_pixels(window.rem_size()))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(description.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(label.clone()),
                    )
                    .child(
                        Input::new(&input)
                            .id("commit-text-input")
                            .aria_label(label.clone())
                            .prefix(Icon::new(icon))
                            .cleanable(true)
                            .w_full(),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new()
                            .child(Button::new("commit-text-confirm").label(confirm.clone())),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

fn open_rename_dialog(
    target: &CommitMenuTarget,
    branch: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let from = branch.clone();
    open_text_dialog(
        target,
        crate::t!("commit_menu.rename_branch_title", name = &branch).to_string(),
        crate::t!("commit_menu.rename_branch_description").to_string(),
        crate::t!("commit_menu.rename_branch_label").to_string(),
        crate::t!("commit_menu.branch_name_placeholder").to_string(),
        branch,
        crate::t!("commit_menu.rename_branch").to_string(),
        IconName::GitBranch,
        move |to| CommitHistoryAction::RenameBranch {
            from: from.clone(),
            to,
        },
        window,
        cx,
    );
}

fn open_message_dialog(target: &CommitMenuTarget, window: &mut Window, cx: &mut gpui_kit::App) {
    open_text_dialog(
        target,
        crate::t!(
            "commit_menu.edit_message_title",
            oid = git_core::oid_hex(&target.oid)[..8].to_string()
        )
        .to_string(),
        crate::t!("commit_menu.edit_message_description").to_string(),
        crate::t!("commit_menu.commit_message_label").to_string(),
        crate::t!("commit_menu.commit_message_placeholder").to_string(),
        String::new(),
        crate::t!("commit_menu.edit_message").to_string(),
        IconName::MessageSquare,
        CommitHistoryAction::EditMessage,
        window,
        cx,
    );
}

fn open_worktree_dialog(
    target: &CommitMenuTarget,
    start: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let target = target.clone();
    let worktree = target.tab.read(cx).active_worktree.clone();
    let name = worktree
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "worktree".to_owned());
    let short = git_core::oid_hex(&target.oid)[..8].to_string();
    let suggestion = worktree
        .parent()
        .map(|parent| parent.join(format!("{name}-{short}")))
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path_input = cx.new(|cx| InputState::new(window, cx).placeholder(suggestion.clone()));
    path_input.update(cx, |input, cx| {
        input.set_value(suggestion.clone(), window, cx)
    });
    let branch_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(crate::t!("commit_menu.worktree_branch_placeholder").to_string())
    });
    let focus_path = path_input.clone();
    window.defer(cx, move |window, cx| {
        focus_path.read(cx).focus_handle(cx).focus(window, cx);
        let select = focus_path.clone();
        select.update(cx, |input, cx| input.select_all(window, cx));
    });
    let submit_path = path_input.clone();
    let submit_branch = branch_input.clone();
    let start = start.clone();
    let submit = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
        let path = submit_path.read(cx).value().trim().to_string();
        if path.is_empty() {
            target.tab.update(cx, |tab, cx| {
                tab.error = Some(crate::t!("commit_menu.worktree_path_required").to_string());
                cx.notify();
            });
            return false;
        }
        let branch = submit_branch.read(cx).value().trim().to_string();
        run_action(
            &target,
            CommitHistoryAction::AddWorktree {
                path: PathBuf::from(path),
                branch: (!branch.is_empty()).then_some(branch),
                start: start.clone(),
            },
            cx,
        )
    };
    let colors = cx.theme().colors;
    let description = crate::t!("commit_menu.from_commit", oid = short).to_string();
    window.open_dialog(cx, move |dialog, window, _cx| {
        let submit = submit.clone();
        dialog
            .title(crate::t!("commit_menu.worktree_title").to_string())
            .child(
                div()
                    .w(rems(28.).to_pixels(window.rem_size()))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(description.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(crate::t!("commit_menu.worktree_path_label")),
                    )
                    .child(
                        Input::new(&path_input)
                            .id("worktree-path-input")
                            .aria_label(crate::t!("commit_menu.worktree_path_label").to_string())
                            .prefix(Icon::new(IconName::Folder))
                            .cleanable(true)
                            .w_full(),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.foreground)
                            .child(crate::t!("commit_menu.worktree_branch_label")),
                    )
                    .child(
                        Input::new(&branch_input)
                            .id("worktree-branch-input")
                            .aria_label(crate::t!("commit_menu.worktree_branch_label").to_string())
                            .prefix(Icon::new(IconName::GitBranch))
                            .cleanable(true)
                            .w_full(),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        DialogClose::new()
                            .trigger(|button| button.label(crate::t!("common.cancel").to_string())),
                    )
                    .child(
                        DialogAction::new().child(
                            Button::new("worktree-create")
                                .label(crate::t!("common.create").to_string()),
                        ),
                    ),
            )
            .on_ok(move |event, window, cx| submit(event, window, cx))
    });
}

fn confirm_hard_reset(target: &CommitMenuTarget, window: &mut Window, cx: &mut gpui_kit::App) {
    let target = target.clone();
    window.defer(cx, move |window, cx| {
        let danger = cx.theme().danger;
        let on_ok_target = target.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            alert
                .title(crate::t!("commit_menu.hard_reset_title").to_string())
                .description(crate::t!(
                    "commit_menu.hard_reset_description",
                    oid = git_core::oid_hex(&target.oid)[..8].to_string()
                ))
                .icon(Icon::new(IconName::TriangleAlert).text_color(danger))
                .confirm()
                .ok_text(crate::t!("commit_menu.hard_reset_confirm").to_string())
                .cancel_text(crate::t!("common.cancel").to_string())
                .ok_variant(ButtonVariant::Danger)
                .on_ok({
                    let value = on_ok_target.clone();
                    move |_, _, cx| {
                        run_action(&value, CommitHistoryAction::Reset(ResetMode::Hard), cx)
                    }
                })
        });
    });
}
