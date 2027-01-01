use super::*;
use std::collections::HashMap;
use std::sync::Arc;

use githunk_diff::DiffMode;
use gpui_kit::SharedString;
use gpui_kit::assets::IconName as AssetIconName;

use crate::SettingsSection;
use crate::state::repo_tab::CenterView;

pub(super) fn push_nav_tab_view_groups(
    snapshot: &CommandPaletteSnapshot,
    cats: &CatalogCategories,
    groups: &mut Vec<PaletteGroup<CommandPaletteAction>>,
    lazy_files: &mut Option<LazyFileCatalog>,
    file_mru_ranks: &HashMap<String, usize>,
) {
    let _ = (&lazy_files, &file_mru_ranks);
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
    let has_repo = snapshot.repo.is_some();
    push_navigation_group(snapshot, cats, has_repo, groups);
    push_tabs_group(snapshot, cats, groups);
    push_view_group(snapshot, cats, has_repo, groups);
}

fn push_navigation_group(
    snapshot: &CommandPaletteSnapshot,
    cats: &CatalogCategories,
    has_repo: bool,
    groups: &mut Vec<PaletteGroup<CommandPaletteAction>>,
) {
    let cat_repo = &cats.repo;
    let cat_view = &cats.view;
    let cat_settings = &cats.settings;
    let _ = has_repo;
    // 1. Open & Navigation (Repo, Workspace, External Apps, Pages, Search)
    let mut nav_items = vec![
        entry(
            PaletteEntryKind::Command,
            cat_repo.clone(),
            crate::t!("hub.open").to_string(),
            None,
            snapshot.shortcuts.get("repo.open").cloned(),
            AssetIconName::FolderOpen,
            &["open", "repo", "repository", "folder", "打开", "仓库"],
            false,
            false,
            CommandPaletteAction::OpenRepository,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_repo.clone(),
            crate::t!("hub.clone").to_string(),
            None,
            None,
            AssetIconName::Download,
            &["clone", "repo", "repository", "git", "url", "克隆", "仓库"],
            false,
            false,
            CommandPaletteAction::CloneRepository,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_repo.clone(),
            crate::t!("hub.init").to_string(),
            None,
            None,
            AssetIconName::FolderPlus,
            &[
                "init",
                "initialize",
                "create",
                "new",
                "repo",
                "repository",
                "初始化",
                "新建",
                "仓库",
            ],
            false,
            false,
            CommandPaletteAction::InitRepository,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_repo.clone(),
            crate::t!("hub.open_workspace").to_string(),
            None,
            None,
            AssetIconName::FolderTree,
            &["open", "workspace", "folder", "multi", "打开", "工作区"],
            false,
            false,
            CommandPaletteAction::OpenWorkspace,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_repo.clone(),
            crate::t!("command_palette.action.create_workspace").to_string(),
            None,
            None,
            AssetIconName::FolderPlus,
            &["create", "new", "workspace", "新建", "创建", "工作区"],
            false,
            false,
            CommandPaletteAction::CreateWorkspace,
        ),
    ];

    for cmd in &snapshot.plugin_commands {
        let kws: Vec<&str> = cmd.keywords.iter().map(String::as_str).collect();
        let item = entry(
            PaletteEntryKind::Command,
            SharedString::from(cmd.category.clone()),
            cmd.label.clone(),
            cmd.detail.clone(),
            cmd.shortcut.clone(),
            cmd.icon,
            &kws,
            false,
            cmd.disabled,
            CommandPaletteAction::PluginCommand {
                id: cmd.id.clone(),
                mru_key: cmd.mru_key.clone(),
            },
        )
        .with_icon_path(cmd.icon_path.clone().map(SharedString::from))
        .async_keep_open(cmd.async_keep_open);
        nav_items.push(item);
    }

    let has_repo = snapshot.repo.is_some();
    for app in &snapshot.external_apps {
        let mut kws: Vec<&str> = vec![
            "open",
            "external",
            "editor",
            "app",
            "打开",
            "外部应用",
            app.id.as_str(),
            app.label.as_str(),
        ];
        if app.id == "finder" {
            kws.push("reveal");
            kws.push("访达");
        } else if app.id == "terminal" {
            kws.push("shell");
            kws.push("终端");
        }
        let action = CommandPaletteAction::OpenInExternalApp(app.id.clone());
        let label: SharedString = crate::t!("open_in.tooltip", app = &app.label)
            .to_string()
            .into();
        let search = Arc::new(PaletteEntrySearchIndex::new(
            cat_repo.as_ref(),
            label.as_ref(),
            None,
            &kws,
        ));
        nav_items.push(
            PaletteEntry::new(
                action.mru_key(),
                PaletteEntryKind::Command.scope(),
                cat_repo.clone(),
                label,
                AssetIconName::FolderOpen,
                action,
            )
            .with_search_index(search)
            .disabled(!has_repo)
            .with_priority_bonus(if app.is_default { 8 } else { 0 }),
        );
    }

    nav_items.extend([
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("graph.search_commits").to_string(),
            None,
            snapshot.shortcuts.get("search.commits").cloned(),
            AssetIconName::Search,
            &[
                "open", "search", "find", "commit", "graph", "打开", "搜索", "提交",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SearchCommits,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.search_sidebar").to_string(),
            None,
            None,
            AssetIconName::Search,
            &[
                "open",
                "search",
                "filter",
                "sidebar",
                "branch",
                "tag",
                "打开",
                "侧边栏",
                "搜索",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SearchSidebar,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.focus_branch_search").to_string(),
            None,
            snapshot.shortcuts.get("search.branches").cloned(),
            AssetIconName::GitBranch,
            &[
                "search", "find", "filter", "branch", "branches", "搜索", "分支",
            ],
            false,
            !has_repo,
            CommandPaletteAction::FocusBranchSearch,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.jump_to_head").to_string(),
            None,
            None,
            AssetIconName::ArrowUpFromLine,
            &[
                "jump",
                "go",
                "head",
                "current",
                "commit",
                "graph",
                "跳转",
                "当前提交",
            ],
            false,
            !snapshot.repo.as_ref().is_some_and(|repo| repo.has_head),
            CommandPaletteAction::JumpToHead,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_settings.clone(),
            crate::t!("settings.title").to_string(),
            None,
            None,
            AssetIconName::Settings,
            &[
                "open",
                "settings",
                "preferences",
                "config",
                "打开",
                "设置",
                "偏好",
            ],
            false,
            false,
            CommandPaletteAction::OpenSettings,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_settings.clone(),
            crate::t!("command_palette.action.open_settings_general").to_string(),
            None,
            None,
            AssetIconName::Settings,
            &[
                "open",
                "settings",
                "general",
                "language",
                "theme",
                "打开",
                "通用设置",
            ],
            false,
            false,
            CommandPaletteAction::OpenSettingsSection(SettingsSection::General),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_settings.clone(),
            crate::t!("command_palette.action.install_cli").to_string(),
            None,
            None,
            AssetIconName::Terminal,
            &[
                "install",
                "cli",
                "shell",
                "command",
                "path",
                "githunk",
                "安装",
                "命令行",
            ],
            false,
            false,
            CommandPaletteAction::InstallCli,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_settings.clone(),
            crate::t!("command_palette.action.uninstall_cli").to_string(),
            None,
            None,
            AssetIconName::Terminal,
            &[
                "uninstall",
                "remove",
                "cli",
                "shell",
                "command",
                "path",
                "githunk",
                "卸载",
                "命令行",
            ],
            false,
            false,
            CommandPaletteAction::UninstallCli,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("hub.tab").to_string(),
            None,
            None,
            AssetIconName::House,
            &["open", "hub", "home", "recent", "打开", "欢迎"],
            false,
            false,
            CommandPaletteAction::OpenHub,
        ),
    ]);
    groups.push(PaletteGroup {
        id: "navigation".into(),
        label: crate::t!("command_palette.group.navigation")
            .to_string()
            .into(),
        items: nav_items,
    });
}

fn push_tabs_group(
    snapshot: &CommandPaletteSnapshot,
    cats: &CatalogCategories,
    groups: &mut Vec<PaletteGroup<CommandPaletteAction>>,
) {
    let cat_tab = &cats.tab;
    // 2. Tabs (Close Current / Close Others / Close Right / Close All)
    let tab_count = snapshot.tab_count;
    let active_idx = snapshot.active_tab_index;
    let has_other_tabs = tab_count > 1;
    let has_right_tabs = active_idx.is_some_and(|idx| idx + 1 < tab_count);
    let can_close_current = active_idx.is_some();

    let tab_items = vec![
        entry(
            PaletteEntryKind::Command,
            cat_tab.clone(),
            crate::t!("command_palette.action.close_current_tab").to_string(),
            None,
            None,
            AssetIconName::Close,
            &["close", "tab", "current", "关闭", "当前", "标签页"],
            false,
            !can_close_current,
            CommandPaletteAction::CloseCurrentTab,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_tab.clone(),
            crate::t!("command_palette.action.close_other_tabs").to_string(),
            None,
            None,
            AssetIconName::Close,
            &["close", "other", "tabs", "关闭", "其他", "标签页"],
            false,
            !has_other_tabs,
            CommandPaletteAction::CloseOtherTabs,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_tab.clone(),
            crate::t!("command_palette.action.close_tabs_right").to_string(),
            None,
            None,
            AssetIconName::Close,
            &["close", "right", "tabs", "关闭", "右侧", "标签页"],
            false,
            !has_right_tabs,
            CommandPaletteAction::CloseTabsToRight,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_tab.clone(),
            crate::t!("command_palette.action.close_all_tabs").to_string(),
            None,
            None,
            AssetIconName::Close,
            &["close", "all", "tabs", "关闭", "全部", "标签页"],
            false,
            tab_count == 0,
            CommandPaletteAction::CloseAllTabs,
        ),
    ];

    groups.push(PaletteGroup {
        id: "tabs".into(),
        label: crate::t!("command_palette.group.tabs").to_string().into(),
        items: tab_items,
    });
}

fn push_view_group(
    snapshot: &CommandPaletteSnapshot,
    cats: &CatalogCategories,
    has_repo: bool,
    groups: &mut Vec<PaletteGroup<CommandPaletteAction>>,
) {
    let cat_view = &cats.view;
    // 3. View & Panels (State-aware Open/Close + Diff Controls)
    let mut view_items = Vec::new();
    let sidebar_collapsed = snapshot
        .repo
        .as_ref()
        .is_some_and(|repo| repo.sidebar_collapsed);
    view_items.push(if sidebar_collapsed {
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.open_sidebar").to_string(),
            None,
            None,
            AssetIconName::PanelLeftOpen,
            &[
                "open",
                "show",
                "expand",
                "toggle",
                "sidebar",
                "left",
                "panel",
                "打开",
                "展开",
                "侧边栏",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SetSidebarCollapsed(false),
        )
    } else {
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.close_sidebar").to_string(),
            None,
            None,
            AssetIconName::PanelLeftClose,
            &[
                "close",
                "hide",
                "collapse",
                "toggle",
                "sidebar",
                "left",
                "panel",
                "关闭",
                "收起",
                "折叠",
                "侧边栏",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SetSidebarCollapsed(true),
        )
    });

    view_items.push(if snapshot.inspector_collapsed {
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.open_inspector").to_string(),
            None,
            None,
            AssetIconName::PanelRightOpen,
            &[
                "open",
                "show",
                "expand",
                "toggle",
                "inspector",
                "right",
                "panel",
                "打开",
                "展开",
                "检查器",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SetInspectorCollapsed(false),
        )
    } else {
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.close_inspector").to_string(),
            None,
            None,
            AssetIconName::PanelRightClose,
            &[
                "close",
                "hide",
                "collapse",
                "toggle",
                "inspector",
                "right",
                "panel",
                "关闭",
                "收起",
                "折叠",
                "检查器",
            ],
            false,
            !has_repo,
            CommandPaletteAction::SetInspectorCollapsed(true),
        )
    });

    let next_mode_label = match snapshot.diff_mode {
        DiffMode::Split => crate::t!("command_palette.action.diff_unified").to_string(),
        _ => crate::t!("command_palette.action.diff_split").to_string(),
    };
    let in_diff_or_preview = snapshot
        .repo
        .as_ref()
        .is_some_and(|repo| repo.center_view != CenterView::Graph);
    let in_diff_view = snapshot
        .repo
        .as_ref()
        .is_some_and(|repo| repo.center_view == CenterView::Diff);
    let diff_search_open = snapshot
        .repo
        .as_ref()
        .is_some_and(|repo| repo.diff_search_open);

    view_items.extend([
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            next_mode_label,
            None,
            None,
            AssetIconName::Eye,
            &[
                "diff", "split", "unified", "mode", "toggle", "差异", "并排", "统一",
            ],
            false,
            !has_repo,
            CommandPaletteAction::ToggleDiffMode,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.show_graph").to_string(),
            None,
            snapshot.shortcuts.get("diff.close").cloned(),
            AssetIconName::GitBranch,
            &[
                "close",
                "diff",
                "preview",
                "graph",
                "history",
                "关闭",
                "差异",
                "预览",
                "提交图",
                "历史",
            ],
            false,
            !in_diff_or_preview,
            CommandPaletteAction::ShowCommitGraph,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.open_compare").to_string(),
            None,
            None,
            AssetIconName::Columns2,
            &[
                "compare",
                "diff",
                "json",
                "format",
                "window",
                "scratch",
                "对比",
                "格式化",
                "独立窗口",
            ],
            false,
            false,
            CommandPaletteAction::OpenCompareWindow,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_pop_out").to_string(),
            None,
            None,
            AssetIconName::ExternalLink,
            &[
                "diff",
                "pop",
                "detach",
                "window",
                "separate",
                "弹出",
                "独立窗口",
                "差异",
            ],
            false,
            !in_diff_view,
            CommandPaletteAction::PopOutDiff,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_dock_back").to_string(),
            None,
            None,
            AssetIconName::CornerDownLeft,
            &["diff", "dock", "attach", "main", "停靠", "主窗口", "差异"],
            false,
            !snapshot.detached_diff_open,
            CommandPaletteAction::DockBackDiff,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.open_diff_search").to_string(),
            None,
            None,
            AssetIconName::Search,
            &["open", "find", "search", "diff", "打开", "差异", "搜索"],
            false,
            !in_diff_view,
            CommandPaletteAction::OpenDiffSearch,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.close_diff_search").to_string(),
            None,
            None,
            AssetIconName::Close,
            &["close", "find", "search", "diff", "关闭", "差异", "搜索"],
            false,
            !diff_search_open,
            CommandPaletteAction::CloseDiffSearch,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_next_hunk").to_string(),
            None,
            snapshot.shortcuts.get("diff.next_hunk").cloned(),
            AssetIconName::ChevronDown,
            &["diff", "hunk", "next", "jump", "差异", "下一个", "变更块"],
            false,
            !in_diff_view,
            CommandPaletteAction::DiffNextHunk,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_prev_hunk").to_string(),
            None,
            snapshot.shortcuts.get("diff.prev_hunk").cloned(),
            AssetIconName::ChevronUp,
            &[
                "diff",
                "hunk",
                "previous",
                "prev",
                "jump",
                "差异",
                "上一个",
                "变更块",
            ],
            false,
            !in_diff_view,
            CommandPaletteAction::DiffPrevHunk,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_stage_hunk").to_string(),
            None,
            None,
            AssetIconName::Plus,
            &["diff", "hunk", "stage", "暂存", "变更块"],
            false,
            !in_diff_view,
            CommandPaletteAction::DiffStageHunk,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_unstage_hunk").to_string(),
            None,
            None,
            AssetIconName::Minus,
            &["diff", "hunk", "unstage", "取消暂存", "变更块"],
            false,
            !in_diff_view,
            CommandPaletteAction::DiffUnstageHunk,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.diff_discard_hunk").to_string(),
            None,
            None,
            AssetIconName::Trash,
            &["diff", "hunk", "discard", "revert", "丢弃", "变更块"],
            false,
            !in_diff_view,
            CommandPaletteAction::DiffDiscardHunk,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.toggle_tab_bar_mode").to_string(),
            None,
            None,
            AssetIconName::PanelLeftOpen,
            &[
                "tab",
                "tabs",
                "bar",
                "vertical",
                "horizontal",
                "layout",
                "toggle",
                "标签栏",
                "侧边",
                "顶部",
                "切换",
            ],
            false,
            false,
            CommandPaletteAction::ToggleTabBarDisplayMode,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.tab_bar_top").to_string(),
            None,
            None,
            AssetIconName::PanelTop,
            &["tab", "top", "horizontal", "layout", "顶部", "标签栏"],
            snapshot.tab_bar_placement == crate::settings::TabBarPlacement::Top,
            false,
            CommandPaletteAction::SetTabBarPlacement(crate::settings::TabBarPlacement::Top),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.tab_bar_standalone").to_string(),
            None,
            None,
            AssetIconName::PanelLeft,
            &[
                "tab",
                "vertical",
                "sidebar",
                "standalone",
                "垂直标签",
                "独立",
            ],
            snapshot.tab_bar_placement == crate::settings::TabBarPlacement::SidebarStandalone,
            false,
            CommandPaletteAction::SetTabBarPlacement(
                crate::settings::TabBarPlacement::SidebarStandalone,
            ),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.tab_bar_embedded").to_string(),
            None,
            None,
            AssetIconName::PanelsTopLeft,
            &["tab", "vertical", "embedded", "sidebar", "垂直标签", "嵌入"],
            snapshot.tab_bar_placement == crate::settings::TabBarPlacement::SidebarEmbedded,
            false,
            CommandPaletteAction::SetTabBarPlacement(
                crate::settings::TabBarPlacement::SidebarEmbedded,
            ),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.standalone_side_left").to_string(),
            None,
            None,
            AssetIconName::PanelLeft,
            &["tab", "standalone", "left", "sidebar", "独立", "左侧"],
            snapshot.tab_bar_placement.is_standalone()
                && snapshot.standalone_tab_bar_side == crate::settings::StandaloneTabBarSide::Left,
            false,
            CommandPaletteAction::SetStandaloneTabBarSide(
                crate::settings::StandaloneTabBarSide::Left,
            ),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.standalone_side_right").to_string(),
            None,
            None,
            AssetIconName::PanelRight,
            &["tab", "standalone", "right", "sidebar", "独立", "右侧"],
            snapshot.tab_bar_placement.is_standalone()
                && snapshot.standalone_tab_bar_side == crate::settings::StandaloneTabBarSide::Right,
            false,
            CommandPaletteAction::SetStandaloneTabBarSide(
                crate::settings::StandaloneTabBarSide::Right,
            ),
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.swap_sidebars").to_string(),
            None,
            None,
            AssetIconName::ArrowLeftRight,
            &["swap", "sidebar", "left", "right", "交换", "侧边栏"],
            snapshot.sidebar_placement.is_swapped(),
            false,
            CommandPaletteAction::SwapSidebars,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.toggle_nav_sidebar_hover_open").to_string(),
            None,
            None,
            AssetIconName::LayoutPanelLeft,
            &["hover", "peek", "popover", "sidebar", "悬停", "自动弹出"],
            snapshot.nav_sidebar_hover_open,
            false,
            CommandPaletteAction::ToggleNavSidebarHoverOpen,
        ),
        entry(
            PaletteEntryKind::Command,
            cat_view.clone(),
            crate::t!("command_palette.action.reset_graph_columns").to_string(),
            None,
            None,
            AssetIconName::RefreshCw,
            &[
                "reset",
                "columns",
                "graph",
                "layout",
                "default",
                "重置",
                "列宽",
                "提交图",
            ],
            false,
            !has_repo,
            CommandPaletteAction::ResetCommitGraphColumns,
        ),
    ]);
    groups.push(PaletteGroup {
        id: "view".into(),
        label: crate::t!("command_palette.group.view").to_string().into(),
        items: view_items,
    });
}
