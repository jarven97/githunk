use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IndexPath, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Focusable, SharedString, Window, div, rems};

use crate::settings::{PullAction, ThemePreference};
use crate::state::repo_tab::CenterView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommandPaletteAction {
    FetchAll,
    PullDefault,
    PullRebase,
    Push,
    Refresh,
    StageAll,
    UnstageAll,
    Commit,
    Stash,
    PopStash,
    SwitchBranch(String),
    SwitchWorktree { tab_id: u64, path: PathBuf },
    OpenRepository,
    OpenWorkspace,
    SearchCommits,
    SearchSidebar,
    OpenActivity,
    OpenSettings,
    OpenWelcome,
    OpenInExternalApp,
    ToggleSidebar,
    ToggleInspector,
    ToggleLogPanel,
    NewTerminal,
    ToggleDiffMode,
    ShowCommitGraph,
    OpenRecentRepository(PathBuf),
    SetTheme(ThemePreference),
}

#[derive(Clone, Debug)]
pub(crate) struct CommandPaletteWorktree {
    pub(crate) label: String,
    pub(crate) branch: Option<String>,
    pub(crate) path: PathBuf,
    pub(crate) is_current: bool,
    pub(crate) is_main: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CommandPaletteRepoSnapshot {
    pub(crate) tab_id: u64,
    pub(crate) busy: bool,
    pub(crate) current_branch: String,
    pub(crate) branches: Vec<String>,
    pub(crate) worktrees: Vec<CommandPaletteWorktree>,
    pub(crate) unstaged_count: usize,
    pub(crate) staged_count: usize,
    pub(crate) stash_count: usize,
    pub(crate) can_commit: bool,
    pub(crate) sidebar_collapsed: bool,
    pub(crate) center_view: CenterView,
    pub(crate) active_worktree: PathBuf,
}

#[derive(Clone, Debug)]
pub(crate) struct CommandPaletteSnapshot {
    pub(crate) repo: Option<CommandPaletteRepoSnapshot>,
    pub(crate) default_pull: PullAction,
    pub(crate) external_app_label: String,
    pub(crate) inspector_collapsed: bool,
    pub(crate) log_panel_open: bool,
    pub(crate) diff_mode: DiffMode,
    pub(crate) recent_repositories: Vec<PathBuf>,
    pub(crate) current_theme: ThemePreference,
}

struct PaletteEntry {
    label: SharedString,
    icon: AssetIconName,
    keywords: Vec<SharedString>,
    checked: bool,
    disabled: bool,
    action: CommandPaletteAction,
}

struct PaletteGroup {
    label: SharedString,
    items: Vec<PaletteEntry>,
}

pub(crate) struct CommandPaletteCatalog {
    groups: Vec<PaletteGroup>,
}

impl CommandPaletteCatalog {
    pub(crate) fn build(snapshot: &CommandPaletteSnapshot) -> Self {
        let mut groups = Vec::new();

        if let Some(repo) = &snapshot.repo {
            let busy = repo.busy;
            let has_changes = repo.unstaged_count + repo.staged_count > 0;
            let mut git_items = vec![PaletteEntry {
                label: crate::t!("toolbar.pull_fetch_all").to_string().into(),
                icon: AssetIconName::CloudDownload,
                keywords: keywords(&["fetch", "remote", "sync", "拉取", "获取"]),
                checked: false,
                disabled: busy,
                action: CommandPaletteAction::FetchAll,
            }];
            if snapshot.default_pull != PullAction::FetchAll {
                git_items.push(PaletteEntry {
                    label: snapshot.default_pull.menu_label().into(),
                    icon: AssetIconName::ArrowDownToLine,
                    keywords: keywords(&["pull", "remote", "sync", "拉取"]),
                    checked: false,
                    disabled: busy,
                    action: CommandPaletteAction::PullDefault,
                });
            }
            if snapshot.default_pull != PullAction::Rebase {
                git_items.push(PaletteEntry {
                    label: crate::t!("toolbar.pull_rebase").to_string().into(),
                    icon: AssetIconName::ArrowDownToLine,
                    keywords: keywords(&["pull", "rebase", "变基", "拉取"]),
                    checked: false,
                    disabled: busy,
                    action: CommandPaletteAction::PullRebase,
                });
            }
            git_items.extend([
                PaletteEntry {
                    label: crate::t!("toolbar.push").to_string().into(),
                    icon: AssetIconName::ArrowUpFromLine,
                    keywords: keywords(&["push", "remote", "推送"]),
                    checked: false,
                    disabled: busy,
                    action: CommandPaletteAction::Push,
                },
                PaletteEntry {
                    label: crate::t!("command_palette.action.refresh")
                        .to_string()
                        .into(),
                    icon: AssetIconName::RefreshCw,
                    keywords: keywords(&["refresh", "reload", "fetch", "刷新"]),
                    checked: false,
                    disabled: busy,
                    action: CommandPaletteAction::Refresh,
                },
                PaletteEntry {
                    label: crate::t!("files.stage_all").to_string().into(),
                    icon: AssetIconName::Check,
                    keywords: keywords(&["stage", "add", "all", "暂存", "全部暂存"]),
                    checked: false,
                    disabled: busy || repo.unstaged_count == 0,
                    action: CommandPaletteAction::StageAll,
                },
                PaletteEntry {
                    label: crate::t!("files.unstage_all").to_string().into(),
                    icon: AssetIconName::CornerDownLeft,
                    keywords: keywords(&["unstage", "reset", "all", "取消暂存"]),
                    checked: false,
                    disabled: busy || repo.staged_count == 0,
                    action: CommandPaletteAction::UnstageAll,
                },
                PaletteEntry {
                    label: crate::t!("command_palette.action.commit")
                        .to_string()
                        .into(),
                    icon: AssetIconName::Check,
                    keywords: keywords(&["commit", "提交"]),
                    checked: false,
                    disabled: busy || !repo.can_commit,
                    action: CommandPaletteAction::Commit,
                },
                PaletteEntry {
                    label: crate::t!("command_palette.action.stash").to_string().into(),
                    icon: AssetIconName::Archive,
                    keywords: keywords(&["stash", "save", "储藏", "暂存"]),
                    checked: false,
                    disabled: busy || !has_changes,
                    action: CommandPaletteAction::Stash,
                },
                PaletteEntry {
                    label: crate::t!("command_palette.action.pop_stash")
                        .to_string()
                        .into(),
                    icon: AssetIconName::ArchiveRestore,
                    keywords: keywords(&["stash", "pop", "apply", "恢复"]),
                    checked: false,
                    disabled: busy || repo.stash_count == 0,
                    action: CommandPaletteAction::PopStash,
                },
            ]);
            groups.push(PaletteGroup {
                label: crate::t!("command_palette.group.git").to_string().into(),
                items: git_items,
            });

            if !repo.branches.is_empty() {
                let branch_items = repo
                    .branches
                    .iter()
                    .map(|branch| {
                        let is_current = branch == &repo.current_branch;
                        PaletteEntry {
                            label: crate::t!(
                                "command_palette.action.switch_branch",
                                branch = branch
                            )
                            .to_string()
                            .into(),
                            icon: AssetIconName::GitBranch,
                            keywords: keywords(&[
                                "branch",
                                "checkout",
                                "switch",
                                "分支",
                                "切换",
                                branch.as_str(),
                            ]),
                            checked: is_current,
                            disabled: busy || is_current,
                            action: CommandPaletteAction::SwitchBranch(branch.clone()),
                        }
                    })
                    .collect();
                groups.push(PaletteGroup {
                    label: crate::t!("command_palette.group.branches")
                        .to_string()
                        .into(),
                    items: branch_items,
                });
            }

            if repo.worktrees.len() > 1 {
                let worktree_items = repo
                    .worktrees
                    .iter()
                    .map(|wt| {
                        let label = match wt.branch.as_deref() {
                            Some(branch) if !branch.is_empty() => {
                                format!("{} ({branch})", wt.label)
                            }
                            _ => wt.label.clone(),
                        };
                        let mut kws = vec![
                            SharedString::from("worktree"),
                            SharedString::from("switch"),
                            SharedString::from("工作树"),
                            SharedString::from(wt.label.clone()),
                        ];
                        if let Some(branch) = &wt.branch {
                            kws.push(SharedString::from(branch.clone()));
                        }
                        PaletteEntry {
                            label: label.into(),
                            icon: if wt.is_main {
                                AssetIconName::House
                            } else {
                                AssetIconName::FolderGit2
                            },
                            keywords: kws,
                            checked: wt.is_current,
                            disabled: wt.is_current,
                            action: CommandPaletteAction::SwitchWorktree {
                                tab_id: repo.tab_id,
                                path: wt.path.clone(),
                            },
                        }
                    })
                    .collect();
                groups.push(PaletteGroup {
                    label: crate::t!("command_palette.group.worktrees")
                        .to_string()
                        .into(),
                    items: worktree_items,
                });
            }
        }

        let mut nav_items = vec![
            PaletteEntry {
                label: crate::t!("welcome.open").to_string().into(),
                icon: AssetIconName::FolderOpen,
                keywords: keywords(&["open", "repo", "repository", "打开", "仓库"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::OpenRepository,
            },
            PaletteEntry {
                label: crate::t!("welcome.open_workspace").to_string().into(),
                icon: AssetIconName::FolderTree,
                keywords: keywords(&["open", "workspace", "folder", "工作区"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::OpenWorkspace,
            },
        ];
        if snapshot.repo.is_some() {
            nav_items.extend([
                PaletteEntry {
                    label: crate::t!("graph.search_commits").to_string().into(),
                    icon: AssetIconName::Search,
                    keywords: keywords(&["search", "find", "commit", "graph", "搜索", "提交"]),
                    checked: false,
                    disabled: false,
                    action: CommandPaletteAction::SearchCommits,
                },
                PaletteEntry {
                    label: crate::t!("command_palette.action.search_sidebar")
                        .to_string()
                        .into(),
                    icon: AssetIconName::Search,
                    keywords: keywords(&[
                        "search", "filter", "sidebar", "branch", "tag", "侧栏", "搜索",
                    ]),
                    checked: false,
                    disabled: false,
                    action: CommandPaletteAction::SearchSidebar,
                },
                PaletteEntry {
                    label: crate::t!("open_in.tooltip", app = &snapshot.external_app_label)
                        .to_string()
                        .into(),
                    icon: AssetIconName::FolderOpen,
                    keywords: keywords(&[
                        "open",
                        "external",
                        "editor",
                        "finder",
                        "terminal",
                        "打开",
                        snapshot.external_app_label.as_str(),
                    ]),
                    checked: false,
                    disabled: false,
                    action: CommandPaletteAction::OpenInExternalApp,
                },
            ]);
        }
        nav_items.extend([
            PaletteEntry {
                label: crate::t!("welcome.activity").to_string().into(),
                icon: AssetIconName::Activity,
                keywords: keywords(&["activity", "stats", "review", "report", "活跃度", "统计"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::OpenActivity,
            },
            PaletteEntry {
                label: crate::t!("settings.title").to_string().into(),
                icon: AssetIconName::Settings,
                keywords: keywords(&["settings", "preferences", "config", "设置", "偏好"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::OpenSettings,
            },
            PaletteEntry {
                label: crate::t!("welcome.tab").to_string().into(),
                icon: AssetIconName::House,
                keywords: keywords(&["welcome", "home", "recent", "欢迎"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::OpenWelcome,
            },
        ]);
        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.navigation")
                .to_string()
                .into(),
            items: nav_items,
        });

        let mut view_items = Vec::new();
        if let Some(repo) = &snapshot.repo {
            view_items.push(PaletteEntry {
                label: if repo.sidebar_collapsed {
                    crate::t!("sidebar.expand").to_string().into()
                } else {
                    crate::t!("sidebar.collapse").to_string().into()
                },
                icon: if repo.sidebar_collapsed {
                    AssetIconName::PanelLeftOpen
                } else {
                    AssetIconName::PanelLeftClose
                },
                keywords: keywords(&["sidebar", "left", "panel", "toggle", "侧边栏"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::ToggleSidebar,
            });
            view_items.push(PaletteEntry {
                label: if snapshot.inspector_collapsed {
                    crate::t!("inspector.expand").to_string().into()
                } else {
                    crate::t!("inspector.collapse").to_string().into()
                },
                icon: if snapshot.inspector_collapsed {
                    AssetIconName::PanelRightOpen
                } else {
                    AssetIconName::PanelRightClose
                },
                keywords: keywords(&["inspector", "right", "panel", "toggle", "检查器"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::ToggleInspector,
            });
            let next_mode_label = match snapshot.diff_mode {
                DiffMode::Split => crate::t!("command_palette.action.diff_unified").to_string(),
                _ => crate::t!("command_palette.action.diff_split").to_string(),
            };
            view_items.push(PaletteEntry {
                label: next_mode_label.into(),
                icon: AssetIconName::Eye,
                keywords: keywords(&["diff", "split", "unified", "mode", "差异", "并排", "统一"]),
                checked: false,
                disabled: false,
                action: CommandPaletteAction::ToggleDiffMode,
            });
            if repo.center_view != CenterView::Graph {
                view_items.push(PaletteEntry {
                    label: crate::t!("command_palette.action.show_graph")
                        .to_string()
                        .into(),
                    icon: AssetIconName::GitBranch,
                    keywords: keywords(&["graph", "history", "close diff", "提交图", "历史"]),
                    checked: false,
                    disabled: false,
                    action: CommandPaletteAction::ShowCommitGraph,
                });
            }
        }
        view_items.push(PaletteEntry {
            label: if snapshot.log_panel_open {
                crate::t!("log_panel.close").to_string().into()
            } else {
                crate::t!("log_panel.tooltip").to_string().into()
            },
            icon: AssetIconName::Terminal,
            keywords: keywords(&["terminal", "log", "panel", "console", "终端", "日志"]),
            checked: false,
            disabled: false,
            action: CommandPaletteAction::ToggleLogPanel,
        });
        view_items.push(PaletteEntry {
            label: crate::t!("terminal.new").to_string().into(),
            icon: AssetIconName::Plus,
            keywords: keywords(&["terminal", "shell", "new", "新建终端"]),
            checked: false,
            disabled: false,
            action: CommandPaletteAction::NewTerminal,
        });
        groups.push(PaletteGroup {
            label: crate::t!("command_palette.group.view").to_string().into(),
            items: view_items,
        });

        let active_worktree = snapshot.repo.as_ref().map(|repo| &repo.active_worktree);
        let recent_items: Vec<PaletteEntry> = snapshot
            .recent_repositories
            .iter()
            .take(8)
            .map(|path| {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                let is_active = active_worktree.is_some_and(|active| active == path);
                PaletteEntry {
                    label: name.clone().into(),
                    icon: AssetIconName::FolderGit2,
                    keywords: vec![
                        SharedString::from("recent"),
                        SharedString::from("repo"),
                        SharedString::from("最近仓库"),
                        SharedString::from(name),
                        SharedString::from(path.display().to_string()),
                    ],
                    checked: is_active,
                    disabled: false,
                    action: CommandPaletteAction::OpenRecentRepository(path.clone()),
                }
            })
            .collect();
        if !recent_items.is_empty() {
            groups.push(PaletteGroup {
                label: crate::t!("welcome.recent").to_string().into(),
                items: recent_items,
            });
        }

        let theme_items = [
            (
                ThemePreference::System,
                crate::t!("settings.theme.system").to_string(),
                &["theme", "system", "auto", "外观", "主题", "跟随系统"][..],
            ),
            (
                ThemePreference::Light,
                crate::t!("settings.theme.light").to_string(),
                &["theme", "light", "外观", "主题", "浅色"][..],
            ),
            (
                ThemePreference::Dark,
                crate::t!("settings.theme.dark").to_string(),
                &["theme", "dark", "外观", "主题", "深色"][..],
            ),
        ]
        .into_iter()
        .map(|(pref, label, kws)| PaletteEntry {
            label: crate::t!("command_palette.action.theme", name = label)
                .to_string()
                .into(),
            icon: AssetIconName::Eye,
            keywords: keywords(kws),
            checked: snapshot.current_theme == pref,
            disabled: false,
            action: CommandPaletteAction::SetTheme(pref),
        })
        .collect();
        groups.push(PaletteGroup {
            label: crate::t!("settings.appearance").to_string().into(),
            items: theme_items,
        });

        Self { groups }
    }

    pub(crate) fn action_at(&self, index: IndexPath) -> Option<CommandPaletteAction> {
        self.groups
            .get(index.section)
            .and_then(|group| group.items.get(index.row))
            .map(|entry| entry.action.clone())
    }

    fn apply_to_command(&self, mut command: Command) -> Command {
        for (ix, group) in self.groups.iter().enumerate() {
            if ix > 0 {
                command = command.separator();
            }
            let mut command_group = CommandGroup::new().label(group.label.clone());
            for entry in &group.items {
                let item = CommandItem::new()
                    .label(entry.label.clone())
                    .icon(Icon::new(entry.icon))
                    .keywords(entry.keywords.clone())
                    .checked(entry.checked)
                    .disabled(entry.disabled);
                command_group = command_group.item(item);
            }
            command = command.group(command_group);
        }
        command
    }
}

fn keywords(values: &[&str]) -> Vec<SharedString> {
    values
        .iter()
        .map(|value| (*value).to_string().into())
        .collect()
}

pub(crate) type CommandPaletteExecuteCallback =
    Rc<dyn Fn(CommandPaletteAction, &mut Window, &mut App)>;
pub(crate) type CommandPaletteCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) fn open_command_palette(
    snapshot: CommandPaletteSnapshot,
    on_execute: CommandPaletteExecuteCallback,
    on_close: CommandPaletteCloseCallback,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandState> {
    let state = cx.new(|cx| CommandState::new(window, cx));
    let catalog = Rc::new(CommandPaletteCatalog::build(&snapshot));
    let initial_focus = Rc::new(Cell::new(true));
    let state_for_dialog = state.clone();

    window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            state_for_dialog.focus_handle(cx).focus(window, cx);
        }
        let catalog_for_confirm = catalog.clone();
        let on_execute = on_execute.clone();
        let on_close = on_close.clone();

        let command = catalog.apply_to_command(
            Command::new(&state_for_dialog)
                .large()
                .bordered(false)
                .highlight_matches(true)
                .max_h(rems(24.0))
                .placeholder(crate::t!("command_palette.placeholder").to_string())
                .empty(|_, _, cx| {
                    div()
                        .py_6()
                        .w_full()
                        .text_center()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(crate::t!("command_palette.empty").to_string())
                })
                .footer(|state, _, cx| {
                    let count = state.matched_count();
                    let colors = cx.theme().colors;
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_1p5()
                        .border_t_1()
                        .border_color(colors.border)
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("command_palette.count", count = count).to_string())
                        .child(crate::t!("command_palette.hints").to_string())
                })
                .on_confirm(move |index, window, cx| {
                    if let Some(action) = catalog_for_confirm.action_at(index) {
                        window.close_dialog(cx);
                        on_execute(action, window, cx);
                    }
                }),
        );

        dialog
            .p_0()
            .close_button(false)
            .w(rems(36.0).to_pixels(window.rem_size()))
            .overlay_closable(true)
            .keyboard(true)
            .on_close(move |_, window, cx| on_close(window, cx))
            .child(
                div()
                    .id("command-palette-dialog")
                    .debug_selector(|| "command-palette-dialog".into())
                    .test_support()
                    .w_full()
                    .child(command),
            )
    });

    state
}
