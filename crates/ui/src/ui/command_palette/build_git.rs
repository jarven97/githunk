use super::*;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName as AssetIconName;

use crate::settings::{PullAction, ThemePreference};

#[allow(clippy::too_many_arguments)]
pub(super) fn push_git_recent_and_appearance_groups(
    snapshot: &CommandPaletteSnapshot,
    cats: &CatalogCategories,
    groups: &mut Vec<PaletteGroup<CommandPaletteAction>>,
    lazy_branches: &mut Option<LazyBranchCatalog>,
    lazy_files: &mut Option<LazyFileCatalog>,
    branch_mru_ranks: &HashMap<String, usize>,
) {
    let _ = (&lazy_branches, &lazy_files, &branch_mru_ranks);
    let cat_git = &cats.git;
    let cat_branch = &cats.branch;
    let cat_worktree = &cats.worktree;
    let cat_tab = &cats.tab;
    let cat_repo = &cats.repo;
    let cat_view = &cats.view;
    let cat_settings = &cats.settings;
    let _ = (
        cat_git,
        cat_branch,
        cat_worktree,
        cat_tab,
        cat_repo,
        cat_view,
        cat_settings,
    );
    // 4. Git Operations
    if let Some(repo) = &snapshot.repo {
        let busy = repo.busy;
        let has_changes = repo.unstaged_count + repo.staged_count > 0;
        let mut git_items = vec![entry(
            PaletteEntryKind::Command,
            cat_git.clone(),
            crate::t!("toolbar.pull_fetch_all").to_string(),
            None,
            None,
            AssetIconName::CloudDownload,
            &["git", "fetch", "remote", "sync", "拉取", "获取"],
            false,
            busy,
            CommandPaletteAction::FetchAll,
        )];
        if snapshot.default_pull != PullAction::FetchAll {
            git_items.push(entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                snapshot.default_pull.menu_label(),
                None,
                None,
                AssetIconName::ArrowDownToLine,
                &["git", "pull", "remote", "sync", "拉取"],
                false,
                busy,
                CommandPaletteAction::PullDefault,
            ));
        }
        if snapshot.default_pull != PullAction::Rebase {
            git_items.push(entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("toolbar.pull_rebase").to_string(),
                None,
                None,
                AssetIconName::ArrowDownToLine,
                &["git", "pull", "rebase", "变基", "拉取"],
                false,
                busy,
                CommandPaletteAction::PullRebase,
            ));
        }
        git_items.extend([
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("toolbar.push").to_string(),
                None,
                None,
                AssetIconName::ArrowUpFromLine,
                &["git", "push", "remote", "推送"],
                false,
                busy,
                CommandPaletteAction::Push,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.refresh").to_string(),
                None,
                snapshot.shortcuts.get("git.refresh").cloned(),
                AssetIconName::RefreshCw,
                &["git", "refresh", "reload", "fetch", "刷新"],
                false,
                busy,
                CommandPaletteAction::Refresh,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("files.stage_all").to_string(),
                None,
                None,
                AssetIconName::Check,
                &["git", "stage", "add", "all", "暂存", "全部暂存"],
                false,
                busy || repo.unstaged_count == 0,
                CommandPaletteAction::StageAll,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("files.unstage_all").to_string(),
                None,
                None,
                AssetIconName::CornerDownLeft,
                &["git", "unstage", "reset", "all", "取消暂存"],
                false,
                busy || repo.staged_count == 0,
                CommandPaletteAction::UnstageAll,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.commit").to_string(),
                None,
                snapshot.shortcuts.get("git.commit").cloned(),
                AssetIconName::Check,
                &["git", "commit", "提交"],
                false,
                busy || !repo.can_commit,
                CommandPaletteAction::Commit,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.stash").to_string(),
                None,
                None,
                AssetIconName::Archive,
                &["git", "stash", "save", "储藏", "暂存"],
                false,
                busy || !has_changes,
                CommandPaletteAction::Stash,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.pop_stash").to_string(),
                None,
                None,
                AssetIconName::ArchiveRestore,
                &["git", "stash", "pop", "apply", "恢复"],
                false,
                busy || repo.stash_count == 0,
                CommandPaletteAction::PopStash,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.undo").to_string(),
                None,
                snapshot.shortcuts.get("git.undo").cloned(),
                AssetIconName::CornerDownLeft,
                &["git", "undo", "revert", "撤销"],
                false,
                busy || !repo.can_undo,
                CommandPaletteAction::Undo,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.redo").to_string(),
                None,
                snapshot.shortcuts.get("git.redo").cloned(),
                AssetIconName::RefreshCw,
                &["git", "redo", "重做"],
                false,
                busy || !repo.can_redo,
                CommandPaletteAction::Redo,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.solo_current_branch").to_string(),
                None,
                None,
                AssetIconName::Eye,
                &[
                    "git",
                    "solo",
                    "current",
                    "branch",
                    "filter",
                    "isolate",
                    "only",
                    "聚焦",
                    "当前分支",
                    "仅显示",
                ],
                false,
                busy || repo.current_branch.is_empty(),
                CommandPaletteAction::SoloCurrentBranch,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.solo_current_branch_remote").to_string(),
                None,
                None,
                AssetIconName::Eye,
                &[
                    "git",
                    "solo",
                    "current",
                    "branch",
                    "remote",
                    "upstream",
                    "filter",
                    "聚焦",
                    "当前分支",
                    "远程",
                ],
                false,
                busy || repo.current_branch.is_empty(),
                CommandPaletteAction::SoloCurrentBranchWithRemote,
            ),
            entry(
                PaletteEntryKind::Command,
                cat_git.clone(),
                crate::t!("command_palette.action.clear_visibility").to_string(),
                None,
                None,
                AssetIconName::Close,
                &[
                    "git",
                    "solo",
                    "hide",
                    "clear",
                    "reset",
                    "all",
                    "show",
                    "visibility",
                    "filter",
                    "清除",
                    "取消聚焦",
                    "显示全部",
                ],
                false,
                busy || !repo.has_visibility_filter,
                CommandPaletteAction::ClearHistoryVisibility,
            ),
        ]);
        groups.push(PaletteGroup {
            id: "git".into(),
            label: crate::t!("command_palette.group.git").to_string().into(),
            items: git_items,
        });

        if !repo.branches.is_empty() {
            *lazy_branches = Some(LazyBranchCatalog {
                group_label: crate::t!("command_palette.group.branches")
                    .to_string()
                    .into(),
                category_lower: cat_branch.to_lowercase(),
                category: cat_branch.clone(),
                current_branch: repo.current_branch.clone(),
                repo_busy: busy,
                branches: repo.branches.clone(),
            });
        }

        if !repo.workspace_files.is_empty() {
            let cat_file: SharedString = crate::t!("command_palette.category.file")
                .to_string()
                .into();
            let indexed = LazyFileCatalog::index_files(&repo.workspace_files);
            *lazy_files = Some(LazyFileCatalog {
                group_label: crate::t!("command_palette.group.files").to_string().into(),
                category_lower: cat_file.to_lowercase(),
                category: cat_file,
                files: Arc::clone(&repo.workspace_files),
                indexed,
            });
        }

        if repo.worktrees.len() > 1 {
            let worktree_items = repo
                .worktrees
                .iter()
                .map(|wt| {
                    let short_path = shorten_path_for_display(&wt.path);
                    let detail = match wt.branch.as_deref().filter(|b| !b.is_empty()) {
                        Some(branch) => {
                            Some(SharedString::from(format!("{branch} · {short_path}")))
                        }
                        None => Some(SharedString::from(short_path.clone())),
                    };
                    let path_display = wt.path.display().to_string();
                    let mut kws: Vec<&str> = vec![
                        "worktree",
                        "wt",
                        "switch",
                        "open",
                        "工作树",
                        wt.label.as_str(),
                        short_path.as_str(),
                        path_display.as_str(),
                    ];
                    if let Some(branch) = &wt.branch {
                        kws.push(branch.as_str());
                    }
                    let action = CommandPaletteAction::SwitchWorktree {
                        tab_id: repo.tab_id,
                        path: wt.path.clone(),
                    };
                    let label: SharedString = wt.label.clone().into();
                    let search = Arc::new(PaletteEntrySearchIndex::new(
                        cat_worktree.as_ref(),
                        label.as_ref(),
                        detail.as_deref(),
                        &kws,
                    ));
                    PaletteEntry::new(
                        action.mru_key(),
                        PaletteEntryKind::Worktree.scope(),
                        cat_worktree.clone(),
                        label,
                        if wt.is_main {
                            AssetIconName::House
                        } else {
                            AssetIconName::FolderGit2
                        },
                        action,
                    )
                    .with_optional_detail(detail)
                    .with_search_index(search)
                    .checked(wt.is_current)
                    .disabled(wt.is_current)
                })
                .collect();
            groups.push(PaletteGroup {
                id: "worktrees".into(),
                label: crate::t!("command_palette.group.worktrees")
                    .to_string()
                    .into(),
                items: worktree_items,
            });
        }

        if !repo.submodules.is_empty() || repo.parent_repo_path.is_some() {
            let cat_submodule: SharedString = crate::t!("command_palette.category.submodule")
                .to_string()
                .into();
            let mut submodule_items = Vec::new();
            if let Some(parent_path) = &repo.parent_repo_path {
                let label: SharedString = match &repo.parent_repo_name {
                    Some(name) => crate::t!(
                        "command_palette.action.return_to_parent_named",
                        name = name.as_str()
                    )
                    .to_string()
                    .into(),
                    None => crate::t!("command_palette.action.return_to_parent")
                        .to_string()
                        .into(),
                };
                let short_parent = shorten_path_for_display(parent_path);
                let detail = Some(SharedString::from(short_parent.clone()));
                let path_display = parent_path.display().to_string();
                let kws: Vec<&str> = vec![
                    "parent",
                    "submodule",
                    "sub",
                    "back",
                    "return",
                    "上级",
                    "父仓库",
                    "子模块",
                    short_parent.as_str(),
                    path_display.as_str(),
                ];
                let action = CommandPaletteAction::ReturnToParentRepo {
                    tab_id: repo.tab_id,
                    path: parent_path.clone(),
                };
                let search = Arc::new(PaletteEntrySearchIndex::new(
                    cat_submodule.as_ref(),
                    label.as_ref(),
                    detail.as_deref(),
                    &kws,
                ));
                submodule_items.push(
                    PaletteEntry::new(
                        action.mru_key(),
                        PaletteEntryKind::Submodule.scope(),
                        cat_submodule.clone(),
                        label,
                        AssetIconName::CornerUpLeft,
                        action,
                    )
                    .with_optional_detail(detail)
                    .with_search_index(search)
                    .with_priority_bonus(5),
                );
            }
            for sub in &repo.submodules {
                let short_sub = shorten_path_for_display(&sub.path);
                let path_display = sub.path.display().to_string();
                let detail = Some(SharedString::from(short_sub.clone()));
                let kws: Vec<&str> = vec![
                    "submodule",
                    "sub",
                    "enter",
                    "open",
                    "子模块",
                    sub.name.as_str(),
                    short_sub.as_str(),
                    path_display.as_str(),
                ];
                let action = CommandPaletteAction::EnterSubmodule {
                    tab_id: repo.tab_id,
                    path: sub.path.clone(),
                };
                let label: SharedString = sub.name.clone().into();
                let search = Arc::new(PaletteEntrySearchIndex::new(
                    cat_submodule.as_ref(),
                    label.as_ref(),
                    detail.as_deref(),
                    &kws,
                ));
                submodule_items.push(
                    PaletteEntry::new(
                        action.mru_key(),
                        PaletteEntryKind::Submodule.scope(),
                        cat_submodule.clone(),
                        label,
                        AssetIconName::FolderGit2,
                        action,
                    )
                    .with_optional_detail(detail)
                    .with_search_index(search),
                );
            }
            groups.push(PaletteGroup {
                id: "submodules".into(),
                label: crate::t!("command_palette.group.submodules")
                    .to_string()
                    .into(),
                items: submodule_items,
            });
        }
    }

    // 5. Recent Repositories
    let active_repo = snapshot
        .repo
        .as_ref()
        .map(|repo| (&repo.origin, &repo.active_worktree));
    let build_recent_entry = |repo: &CommandPaletteRecentRepository,
                              ws_label: Option<&str>|
     -> PaletteEntry<CommandPaletteAction> {
        let path_display = repo.path.display().to_string();
        let name = repo
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                repo.path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| path_display.clone());
        let is_active = active_repo
            .is_some_and(|(origin, active)| origin == &repo.origin && active == &repo.path);
        let action = CommandPaletteAction::OpenRecentRepository {
            origin: repo.origin.clone(),
            path: repo.path.clone(),
        };
        let detail = repo
            .display_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match &repo.origin {
                githunk_core::RepoOrigin::Local | githunk_core::RepoOrigin::Demo => {
                    shorten_path_for_display(&repo.path)
                }
                githunk_core::RepoOrigin::RemoteWeb { endpoint } => {
                    format!("{endpoint} · {path_display}")
                }
                githunk_core::RepoOrigin::Plugin { .. }
                | githunk_core::RepoOrigin::Virtual { .. } => {
                    if let Some(badge) = repo.origin.short_badge_label() {
                        format!("{badge} · {path_display}")
                    } else {
                        path_display.clone()
                    }
                }
            });
        let origin_badge = repo.origin.short_badge_label();
        let mut kws: Vec<&str> = vec![
            "open",
            "recent",
            "repo",
            "repository",
            "打开",
            "最近仓库",
            name.as_str(),
            detail.as_str(),
            path_display.as_str(),
        ];
        if let Some(ws) = ws_label {
            kws.push(ws);
        }
        if let Some(badge) = origin_badge.as_deref() {
            kws.push(badge);
        }
        if repo.origin.is_remote() {
            kws.push("remote");
            kws.push("远程");
        }
        let icon = if repo.origin.is_remote() {
            AssetIconName::Globe
        } else {
            AssetIconName::FolderGit2
        };
        let search = Arc::new(PaletteEntrySearchIndex::new(
            cat_repo.as_ref(),
            name.as_str(),
            Some(detail.as_str()),
            &kws,
        ));
        PaletteEntry::new(
            action.mru_key(),
            PaletteEntryKind::RecentRepository.scope(),
            cat_repo.clone(),
            name,
            icon,
            action,
        )
        .with_detail(detail)
        .with_icon_path(repo.icon_path.clone().map(SharedString::from))
        .with_search_index(search)
        .checked(is_active)
    };
    if !snapshot.recent_workspace_groups.is_empty() {
        for (ws_name, repos) in &snapshot.recent_workspace_groups {
            let items: Vec<PaletteEntry<CommandPaletteAction>> = repos
                .iter()
                .map(|repo| build_recent_entry(repo, Some(ws_name.as_str())))
                .collect();
            if !items.is_empty() {
                groups.push(PaletteGroup {
                    id: SharedString::from(format!("workspace:{ws_name}")),
                    label: SharedString::from(ws_name.clone()),
                    items,
                });
            }
        }
    } else {
        let recent_items: Vec<PaletteEntry<CommandPaletteAction>> = snapshot
            .recent_repositories
            .iter()
            .take(10)
            .map(|repo| build_recent_entry(repo, None))
            .collect();
        if !recent_items.is_empty() {
            groups.push(PaletteGroup {
                id: "hub-recent".into(),
                label: crate::t!("hub.recent").to_string().into(),
                items: recent_items,
            });
        }
    }

    // 7. Themes / Appearance
    let theme_items = [
        (
            ThemePreference::System,
            crate::t!("settings.theme.system").to_string(),
            &[
                "theme",
                "system",
                "auto",
                "appearance",
                "外观",
                "主题",
                "跟随系统",
            ][..],
        ),
        (
            ThemePreference::Light,
            crate::t!("settings.theme.light").to_string(),
            &["theme", "light", "appearance", "外观", "主题", "浅色"][..],
        ),
        (
            ThemePreference::Dark,
            crate::t!("settings.theme.dark").to_string(),
            &["theme", "dark", "appearance", "外观", "主题", "深色"][..],
        ),
    ]
    .into_iter()
    .map(|(pref, label, kws)| {
        entry(
            PaletteEntryKind::Command,
            cat_settings.clone(),
            crate::t!("command_palette.action.theme", name = label).to_string(),
            None,
            None,
            AssetIconName::Eye,
            kws,
            snapshot.current_theme == pref,
            false,
            CommandPaletteAction::SetTheme(pref),
        )
    })
    .collect();
    groups.push(PaletteGroup {
        id: "appearance".into(),
        label: crate::t!("settings.appearance").to_string().into(),
        items: theme_items,
    });
}
