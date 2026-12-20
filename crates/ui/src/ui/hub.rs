use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Hsla, Render, SharedString, Window, div,
    px, rems,
};

#[derive(Clone)]
struct DraggedHubRepo {
    path: PathBuf,
    name: String,
}

struct DraggedHubRepoPreview {
    name: String,
}

impl Render for DraggedHubRepoPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        h_flex()
            .items_center()
            .gap_1p5()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .border_1()
            .border_color(colors.drag_border)
            .shadow_md()
            .text_xs()
            .font_medium()
            .child(
                Icon::new(IconName::FolderGit2)
                    .size_3p5()
                    .text_color(colors.primary),
            )
            .child(self.name.clone())
    }
}

use std::collections::{HashMap, HashSet};

use githunk_git_types::{BatchPullOutcome, BatchPullStrategy, RepoBadgeStatus, RepoOperationBadge};

use crate::types::WorkspaceColorExt as _;
use githunk_git_types::workspace::{GroupedRepositories, Workspace};

#[derive(Clone)]
pub struct HubExternalApp {
    pub id: &'static str,
    pub label: String,
    pub render_icon: Rc<dyn Fn(gpui_kit::Pixels) -> AnyElement>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRepoBadgeState {
    Loading,
    Loaded(RepoBadgeStatus),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubBatchPullState {
    Queued,
    Pulling,
    Done(BatchPullOutcome),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubRepoSyncMeta {
    pub last_fetched_at: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HubOriginFilter {
    #[default]
    All,
    Local,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubOriginConnectionState {
    Connected,
    Connecting,
    Disconnected,
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubRepoOriginMeta {
    pub is_remote: bool,
    pub can_open_external: bool,
    pub badge_label: Option<String>,
    pub connection_state: Option<HubOriginConnectionState>,
    pub display_path: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginActionItem {
    pub id: String,
    pub label: String,
    pub icon: IconName,
    pub icon_path: Option<String>,
}

pub struct HubProps<'a> {
    pub navigation_rail: AnyElement,
    pub recent: Vec<PathBuf>,
    pub display_names: HashMap<PathBuf, String>,
    pub repo_statuses: HashMap<PathBuf, HubRepoBadgeState>,
    pub repo_sync_meta: HashMap<PathBuf, HubRepoSyncMeta>,
    pub repo_origin_meta: HashMap<PathBuf, HubRepoOriginMeta>,
    pub batch_pull_states: HashMap<PathBuf, HubBatchPullState>,
    pub pulling_workspaces: HashSet<String>,
    pub refreshing_statuses: bool,
    pub has_pending_hub_batch: bool,
    pub workspaces: Vec<Workspace>,
    pub should_group: bool,
    pub grouped: GroupedRepositories,
    pub open_error: Option<&'a str>,
    pub busy_message: Option<&'a str>,
    pub preferred_open_in_app: Option<HubExternalApp>,
    pub installed_open_in_apps: Rc<[HubExternalApp]>,
    pub plugin_actions: Vec<PluginActionItem>,
    pub open_repo_dropdown_items: Vec<PluginActionItem>,
    pub origin_filter: HubOriginFilter,
    pub has_remote_repos: bool,
    pub local_repo_count: usize,
    pub remote_repo_count: usize,
}

type HubClickFn = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type HubPathWindowFn = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
type HubOpenInAppFn = Rc<dyn Fn(PathBuf, &'static str, &mut App)>;
type HubOpenUrlFn = Rc<dyn Fn(String, &mut App)>;
type HubStringWindowFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
type HubBatchPullFn = Rc<dyn Fn(String, BatchPullStrategy, &mut Window, &mut App)>;
type HubAssignRepoFn = Rc<dyn Fn(PathBuf, Option<String>, &mut App)>;
type HubPathAppFn = Rc<dyn Fn(PathBuf, &mut App)>;
type HubOriginFilterFn = Rc<dyn Fn(HubOriginFilter, &mut Window, &mut App)>;

pub struct HubCallbacks {
    pub on_open_picker: HubClickFn,
    pub on_plugin_action: HubStringWindowFn,
    pub on_clone_repo: HubClickFn,
    pub on_init_repo: HubClickFn,
    pub on_create_workspace: HubClickFn,
    pub on_refresh_statuses: HubClickFn,
    pub on_open_repo: HubPathWindowFn,
    pub on_open_in_app: HubOpenInAppFn,
    pub on_open_url: HubOpenUrlFn,
    pub on_toggle_workspace: HubStringWindowFn,
    pub on_open_workspace_all: HubStringWindowFn,
    pub on_batch_pull_workspace: HubBatchPullFn,
    pub on_edit_workspace: HubStringWindowFn,
    pub on_delete_workspace: HubStringWindowFn,
    pub on_assign_repo: HubAssignRepoFn,
    pub on_rename_repo: HubPathWindowFn,
    pub on_remove_repo: HubPathAppFn,
    pub on_origin_filter_change: HubOriginFilterFn,
}

fn render_badge_pill(bg: Hsla, fg: Hsla, text: impl Into<SharedString>) -> AnyElement {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded_sm()
        .bg(bg)
        .text_color(fg)
        .text_size(px(10.0))
        .line_height(px(14.0))
        .font_medium()
        .flex_shrink_0()
        .child(text.into())
        .into_any_element()
}

fn render_repo_status_badges(
    state: Option<&HubRepoBadgeState>,
    is_remote: bool,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    match state {
        None if is_remote => div().into_any_element(),
        None | Some(HubRepoBadgeState::Loading) => h_flex()
            .items_center()
            .gap_1()
            .mt(px(2.0))
            .child(
                div()
                    .h(px(15.0))
                    .w(px(58.0))
                    .rounded_sm()
                    .bg(colors.muted.opacity(0.65)),
            )
            .child(
                div()
                    .h(px(15.0))
                    .w(px(36.0))
                    .rounded_sm()
                    .bg(colors.muted.opacity(0.45)),
            )
            .into_any_element(),
        Some(HubRepoBadgeState::Loaded(status)) if status.missing => h_flex()
            .items_center()
            .gap_1()
            .mt(px(2.0))
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded_sm()
                    .bg(colors.danger.opacity(0.14))
                    .text_color(colors.danger)
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .font_medium()
                    .child(Icon::new(IconName::TriangleAlert).size(px(10.0)))
                    .child(crate::t!("hub.status_missing").to_string()),
            )
            .into_any_element(),
        Some(HubRepoBadgeState::Loaded(status)) => {
            let mut strip = h_flex().items_center().flex_wrap().gap_1().mt(px(2.0));

            if let Some(branch) = status.branch.as_deref() {
                strip = strip.child(
                    h_flex()
                        .items_center()
                        .gap(px(3.0))
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.secondary)
                        .text_color(colors.secondary_foreground)
                        .text_size(px(10.0))
                        .line_height(px(14.0))
                        .font_medium()
                        .max_w(px(140.0))
                        .child(
                            Icon::new(IconName::GitBranch)
                                .size(px(10.0))
                                .flex_shrink_0()
                                .text_color(colors.muted_foreground),
                        )
                        .child(div().truncate().child(branch.to_owned())),
                );
            } else if let Some(oid) = status.detached_short_oid.as_deref() {
                strip = strip.child(render_badge_pill(
                    colors.warning.opacity(0.16),
                    colors.warning,
                    format!("HEAD@{oid}"),
                ));
            }

            if status.is_linked_worktree {
                strip = strip.child(render_badge_pill(
                    colors.info.opacity(0.14),
                    colors.info,
                    crate::t!("hub.status_worktree").to_string(),
                ));
            }

            if let Some(op) = status.operation {
                let label = match op {
                    RepoOperationBadge::Merging => "MERGING",
                    RepoOperationBadge::Rebasing => "REBASING",
                    RepoOperationBadge::CherryPicking => "CHERRY-PICK",
                    RepoOperationBadge::Reverting => "REVERTING",
                    RepoOperationBadge::Bisecting => "BISECTING",
                };
                strip = strip.child(render_badge_pill(
                    colors.danger.opacity(0.16),
                    colors.danger,
                    label,
                ));
            }

            if status.has_upstream {
                if status.ahead > 0 {
                    strip = strip.child(render_badge_pill(
                        colors.primary.opacity(0.14),
                        colors.primary,
                        format!("↑{}", status.ahead),
                    ));
                }
                if status.behind > 0 {
                    strip = strip.child(render_badge_pill(
                        colors.warning.opacity(0.16),
                        colors.warning,
                        format!("↓{}", status.behind),
                    ));
                }
            } else if !status.is_unborn && status.branch.is_some() {
                strip = strip.child(render_badge_pill(
                    colors.muted.opacity(0.75),
                    colors.muted_foreground,
                    crate::t!("hub.status_no_upstream").to_string(),
                ));
            }

            if status.conflicted > 0 {
                strip = strip.child(render_badge_pill(
                    colors.danger.opacity(0.16),
                    colors.danger,
                    format!("!{}", status.conflicted),
                ));
            }
            if status.staged > 0 {
                strip = strip.child(render_badge_pill(
                    colors.success.opacity(0.15),
                    colors.success,
                    format!("+{}", status.staged),
                ));
            }
            if status.unstaged > 0 {
                strip = strip.child(render_badge_pill(
                    colors.warning.opacity(0.16),
                    colors.warning,
                    format!("~{}", status.unstaged),
                ));
            }
            if status.untracked > 0 {
                strip = strip.child(render_badge_pill(
                    colors.muted.opacity(0.8),
                    colors.muted_foreground,
                    format!("?{}", status.untracked),
                ));
            }
            if status.is_clean() && status.operation.is_none() {
                strip = strip.child(
                    h_flex()
                        .items_center()
                        .gap(px(2.0))
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded_sm()
                        .bg(colors.success.opacity(0.12))
                        .text_color(colors.success)
                        .text_size(px(10.0))
                        .line_height(px(14.0))
                        .font_medium()
                        .child(Icon::new(IconName::Check).size(px(10.0)))
                        .child(crate::t!("hub.status_clean").to_string()),
                );
            }

            strip.into_any_element()
        }
    }
}

fn render_batch_pull_pill(pull_state: &HubBatchPullState, cx: &App) -> AnyElement {
    let colors = cx.theme().colors;
    match pull_state {
        HubBatchPullState::Queued => render_badge_pill(
            colors.muted.opacity(0.8),
            colors.muted_foreground,
            crate::t!("hub.pull_queued").to_string(),
        ),
        HubBatchPullState::Pulling => render_badge_pill(
            colors.primary.opacity(0.16),
            colors.primary,
            crate::t!("hub.pull_pulling").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::Updated) => render_badge_pill(
            colors.success.opacity(0.16),
            colors.success,
            crate::t!("hub.pull_updated").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::UpToDate) => render_badge_pill(
            colors.muted.opacity(0.75),
            colors.muted_foreground,
            crate::t!("hub.pull_up_to_date").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::SkippedDirty) => render_badge_pill(
            colors.warning.opacity(0.18),
            colors.warning,
            crate::t!("hub.pull_skipped_dirty").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::SkippedOperationInProgress) => render_badge_pill(
            colors.warning.opacity(0.18),
            colors.warning,
            crate::t!("hub.pull_skipped_busy").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::SkippedDetachedOrUnborn) => render_badge_pill(
            colors.muted.opacity(0.8),
            colors.muted_foreground,
            crate::t!("hub.pull_skipped_detached").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::SkippedNoUpstream) => render_badge_pill(
            colors.muted.opacity(0.8),
            colors.muted_foreground,
            crate::t!("hub.pull_skipped_no_upstream").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::Diverged(_)) => render_badge_pill(
            colors.danger.opacity(0.16),
            colors.danger,
            crate::t!("hub.pull_diverged").to_string(),
        ),
        HubBatchPullState::Done(BatchPullOutcome::Failed(_)) => render_badge_pill(
            colors.danger.opacity(0.16),
            colors.danger,
            crate::t!("hub.pull_failed").to_string(),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_repo_row(
    id_prefix: &str,
    path: PathBuf,
    custom_alias: Option<&str>,
    badge_state: Option<&HubRepoBadgeState>,
    sync_meta: Option<&HubRepoSyncMeta>,
    origin_meta: Option<&HubRepoOriginMeta>,
    pull_state: Option<&HubBatchPullState>,
    accent: Option<Hsla>,
    preferred_app: Option<&HubExternalApp>,
    installed_apps: &[HubExternalApp],
    on_open_repo: HubPathWindowFn,
    on_open_in_app: HubOpenInAppFn,
    on_open_url: HubOpenUrlFn,
    on_rename_repo: HubPathWindowFn,
    on_remove_repo: HubPathAppFn,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let colors = theme.colors;
    let is_remote = origin_meta.is_some_and(|m| m.is_remote);
    let can_open_external = origin_meta.map_or(!is_remote, |m| m.can_open_external);
    let web_url = origin_meta.and_then(|m| m.web_url.clone());
    let full_path = path.display().to_string();
    let display_path = origin_meta
        .and_then(|m| m.display_path.as_deref())
        .unwrap_or(&full_path)
        .to_owned();
    let is_url_path = display_path.starts_with("http://") || display_path.starts_with("https://");
    let name = custom_alias
        .map(str::trim)
        .filter(|alias| !alias.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned()
        });
    let id = SharedString::from(format!("{id_prefix}:{full_path}"));
    let hover_group = SharedString::from(format!("hub-repo-hover:{id_prefix}:{full_path}"));
    let tooltip = SharedString::from(display_path.clone());

    let preferred_action = can_open_external
        .then_some(preferred_app)
        .flatten()
        .map(|app| {
            let tooltip = crate::t!("open_in.tooltip", app = app.label.as_str()).to_string();
            (app.id, tooltip, (app.render_icon)(px(14.0)))
        });
    let has_external_apps =
        can_open_external && (preferred_action.is_some() || !installed_apps.is_empty());
    let finder_tooltip = crate::t!("files.show_in_finder").to_string();
    let browser_tooltip = crate::t!("hub.open_in_browser").to_string();
    let remove_tooltip = crate::t!("hub.remove_repo").to_string();

    let open_click_path = path.clone();
    let open_click_cb = on_open_repo.clone();
    let preferred_path = path.clone();
    let preferred_cb = on_open_in_app.clone();
    let finder_path = path.clone();
    let finder_cb = on_open_in_app.clone();
    let hover_web_url = web_url.clone();
    let hover_url_cb = on_open_url.clone();
    let remove_path = path.clone();
    let remove_cb = on_remove_repo.clone();

    let menu_open_path = path.clone();
    let menu_open_cb = on_open_repo;
    let menu_web_url = web_url;
    let menu_url_cb = on_open_url;
    let menu_app_path = path.clone();
    let menu_app_cb = on_open_in_app;
    let menu_apps: Vec<HubExternalApp> = if can_open_external {
        installed_apps.to_vec()
    } else {
        Vec::new()
    };
    let menu_rename_path = path.clone();
    let menu_rename_cb = on_rename_repo;
    let menu_remove_path = path.clone();
    let menu_remove_cb = on_remove_repo;
    let menu_copy_path = display_path;
    let menu_copy_label = if is_url_path {
        crate::t!("hub.copy_repo_url").to_string()
    } else {
        crate::t!("hub.copy_repo_path").to_string()
    };
    let drag_payload = DraggedHubRepo {
        path: path.clone(),
        name: name.clone(),
    };

    div()
        .id(id.clone())
        .group(hover_group.clone())
        .min_h(gpui_kit::rems(70.0 / 16.0))
        .w_full()
        .min_w_0()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(colors.border.opacity(0.55))
        .bg(colors.background.opacity(0.5))
        .hover(|style| {
            style
                .bg(colors.list_hover.opacity(0.65))
                .border_color(colors.border)
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2p5()
        .on_drag(drag_payload, |drag, _, _, cx| {
            let name = drag.name.clone();
            cx.new(|_| DraggedHubRepoPreview { name })
        })
        .on_click(move |_, window, cx| open_click_cb(open_click_path.clone(), window, cx))
        .context_menu(move |mut menu, _, _| {
            let open_path = menu_open_path.clone();
            let open_cb = menu_open_cb.clone();
            menu = menu.item(
                PopupMenuItem::new(crate::t!("hub.open").to_string())
                    .icon(IconName::FolderGit2)
                    .on_click(move |_, window, cx| open_cb(open_path.clone(), window, cx)),
            );
            if let Some(url) = menu_web_url.clone() {
                let url_cb = menu_url_cb.clone();
                menu = menu.item(
                    PopupMenuItem::new(crate::t!("hub.open_in_browser").to_string())
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| url_cb(url.clone(), cx)),
                );
            }
            if !menu_apps.is_empty() {
                menu = menu.separator();
                for candidate in &menu_apps {
                    let candidate_id = candidate.id;
                    let label = candidate.label.clone();
                    let icon_fn = candidate.render_icon.clone();
                    let item_label = label.clone();
                    let app_path = menu_app_path.clone();
                    let app_cb = menu_app_cb.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .flex()
                                .items_center()
                                .ml(rems(-1.0))
                                .gap_x_1()
                                .pr_2()
                                .child(icon_fn(px(14.0)))
                                .child(div().text_sm().child(item_label.clone()))
                        })
                        .accessibility_label(label)
                        .on_click(move |_, _, cx| app_cb(app_path.clone(), candidate_id, cx)),
                    );
                }
            }
            let rename_path = menu_rename_path.clone();
            let rename_cb = menu_rename_cb.clone();
            let copy_text = menu_copy_path.clone();
            let copy_label = menu_copy_label.clone();
            let remove_path = menu_remove_path.clone();
            let remove_cb = menu_remove_cb.clone();
            menu.separator()
                .item(
                    PopupMenuItem::new(crate::t!("hub.rename_repo").to_string())
                        .icon(IconName::Pencil)
                        .on_click(move |_, window, cx| {
                            rename_cb(rename_path.clone(), window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(copy_label)
                        .icon(IconName::Copy)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(crate::t!("hub.remove_repo").to_string())
                        .icon(IconName::Trash)
                        .on_click(move |_, _, cx| {
                            remove_cb(remove_path.clone(), cx);
                        }),
                )
        })
        .occlude(true)
        .child(
            div()
                .size(px(30.0))
                .flex_shrink_0()
                .rounded(theme.radius)
                .bg(accent
                    .map(|c| c.opacity(0.14))
                    .unwrap_or_else(|| colors.group_box))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(if is_remote {
                        IconName::Globe
                    } else {
                        IconName::FolderGit2
                    })
                    .size_4()
                    .text_color(accent.unwrap_or(if is_remote {
                        colors.primary
                    } else {
                        colors.muted_foreground
                    })),
                ),
        )
        .child({
            let now_secs = crate::sync_registry::now_unix_secs();
            let last_fetched_at = sync_meta.and_then(|m| m.last_fetched_at);
            let rel_sync_label =
                crate::sync_registry::format_relative_sync_time(last_fetched_at, now_secs);
            let sync_time_tooltip = if last_fetched_at.is_some() {
                crate::t!("sync.last_synced", time = rel_sync_label.as_str()).to_string()
            } else {
                crate::t!("sync.never").to_string()
            };
            let sync_error_tooltip = sync_meta
                .and_then(|m| m.last_error.as_deref())
                .map(crate::sync_registry::summarize_sync_error)
                .map(|err| crate::t!("sync.last_error_tooltip", error = err).to_string());
            let sync_time_id = SharedString::from(format!("hub-repo-sync-time:{id}"));
            let sync_err_id = SharedString::from(format!("hub-repo-sync-err:{id}"));
            let remote_pill = origin_meta.filter(|m| m.is_remote).map(|meta| {
                let pill_id = SharedString::from(format!("hub-repo-origin:{id}"));
                let label = meta
                    .badge_label
                    .clone()
                    .unwrap_or_else(|| crate::t!("hub.remote_ssh").to_string());
                let (dot_color, status_tooltip) = match meta.connection_state.as_ref() {
                    Some(HubOriginConnectionState::Connected) => (
                        colors.success,
                        crate::t!("hub.remote_status_connected").to_string(),
                    ),
                    Some(HubOriginConnectionState::Connecting) => (
                        colors.warning,
                        crate::t!("hub.remote_status_connecting").to_string(),
                    ),
                    Some(HubOriginConnectionState::Error(err)) => (
                        colors.danger,
                        crate::t!("hub.remote_status_error", error = err.as_str()).to_string(),
                    ),
                    _ => (
                        colors.muted_foreground.opacity(0.6),
                        crate::t!("hub.remote_status_disconnected").to_string(),
                    ),
                };
                h_flex()
                    .id(pill_id)
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded_sm()
                    .bg(colors.primary.opacity(0.12))
                    .text_color(colors.primary)
                    .text_size(px(10.0))
                    .line_height(px(14.0))
                    .font_medium()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(status_tooltip.clone())
                            .build(window, cx)
                    })
                    .child(div().size(px(6.0)).rounded_full().bg(dot_color))
                    .child(
                        Icon::new(IconName::Globe)
                            .size(px(10.0))
                            .text_color(colors.primary),
                    )
                    .child(label)
            });
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.0))
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .text_color(colors.foreground)
                                .child(name),
                        )
                        .when_some(remote_pill, |row, pill| row.child(pill))
                        .when_some(sync_error_tooltip, |row, err_tip| {
                            row.child(
                                div()
                                    .id(sync_err_id)
                                    .size(px(6.0))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(colors.warning)
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(err_tip.clone())
                                            .build(window, cx)
                                    }),
                            )
                        })
                        .when(last_fetched_at.is_some(), |row| {
                            let tip = sync_time_tooltip.clone();
                            row.child(
                                div()
                                    .id(sync_time_id)
                                    .flex_shrink_0()
                                    .text_size(px(10.0))
                                    .text_color(colors.muted_foreground.opacity(0.85))
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                            .build(window, cx)
                                    })
                                    .child(rel_sync_label),
                            )
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(tooltip),
                )
                .child(
                    h_flex()
                        .items_center()
                        .flex_wrap()
                        .gap_1()
                        .child(render_repo_status_badges(badge_state, is_remote, cx))
                        .when_some(pull_state, |row, state| {
                            row.child(render_batch_pull_pill(state, cx))
                        }),
                )
        })
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_0p5()
                .opacity(0.0)
                .group_hover(hover_group, |style| style.opacity(1.0))
                .when_some(
                    preferred_action,
                    |row, (preferred_id, preferred_tooltip, preferred_icon)| {
                        let preferred_path = preferred_path.clone();
                        let preferred_cb = preferred_cb.clone();
                        row.child(
                            Button::new(SharedString::from(format!("hub-repo-editor:{id}")))
                                .ghost()
                                .xsmall()
                                .tooltip(preferred_tooltip)
                                .child(preferred_icon)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    preferred_cb(preferred_path.clone(), preferred_id, cx);
                                }),
                        )
                    },
                )
                .when_some(hover_web_url, |row, url| {
                    let url_cb = hover_url_cb.clone();
                    row.child(
                        Button::new(SharedString::from(format!("hub-repo-browser:{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ExternalLink).size_3p5())
                            .tooltip(browser_tooltip)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                url_cb(url.clone(), cx);
                            }),
                    )
                })
                .when(has_external_apps, |row| {
                    let finder_path = finder_path.clone();
                    let finder_cb = finder_cb.clone();
                    row.child(
                        Button::new(SharedString::from(format!("hub-repo-finder:{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::FolderOpen).size_3p5())
                            .tooltip(finder_tooltip)
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                finder_cb(finder_path.clone(), "finder", cx);
                            }),
                    )
                })
                .child(
                    Button::new(SharedString::from(format!("hub-repo-remove:{id}")))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Trash).size_3p5())
                        .tooltip(remove_tooltip)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            remove_cb(remove_path.clone(), cx);
                        }),
                ),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_repo_grid(
    id_prefix: &str,
    repos: Vec<PathBuf>,
    display_names: &HashMap<PathBuf, String>,
    repo_statuses: &HashMap<PathBuf, HubRepoBadgeState>,
    repo_sync_meta: &HashMap<PathBuf, HubRepoSyncMeta>,
    repo_origin_meta: &HashMap<PathBuf, HubRepoOriginMeta>,
    batch_pull_states: &HashMap<PathBuf, HubBatchPullState>,
    accent: Option<Hsla>,
    preferred_app: Option<&HubExternalApp>,
    installed_apps: &[HubExternalApp],
    on_open_repo: HubPathWindowFn,
    on_open_in_app: HubOpenInAppFn,
    on_open_url: HubOpenUrlFn,
    on_rename_repo: HubPathWindowFn,
    on_remove_repo: HubPathAppFn,
    cx: &App,
) -> AnyElement {
    let cols = if repos.len() > 1 { 2 } else { 1 };
    div()
        .w_full()
        .grid()
        .grid_cols(cols)
        .gap_2()
        .children(repos.into_iter().map(|path| {
            let alias = display_names.get(&path).map(String::as_str);
            let badge_state = repo_statuses.get(&path);
            let sync_meta = repo_sync_meta.get(&path);
            let origin_meta = repo_origin_meta.get(&path);
            let pull_state = batch_pull_states.get(&path);
            render_repo_row(
                id_prefix,
                path,
                alias,
                badge_state,
                sync_meta,
                origin_meta,
                pull_state,
                accent,
                preferred_app,
                installed_apps,
                on_open_repo.clone(),
                on_open_in_app.clone(),
                on_open_url.clone(),
                on_rename_repo.clone(),
                on_remove_repo.clone(),
                cx,
            )
        }))
        .into_any_element()
}

fn repo_matches_origin_filter(
    path: &PathBuf,
    origin_meta: &HashMap<PathBuf, HubRepoOriginMeta>,
    filter: HubOriginFilter,
) -> bool {
    let is_remote = origin_meta.get(path).is_some_and(|m| m.is_remote);
    match filter {
        HubOriginFilter::All => true,
        HubOriginFilter::Local => !is_remote,
        HubOriginFilter::Remote => is_remote,
    }
}

pub fn render(props: HubProps<'_>, callbacks: HubCallbacks, cx: &App) -> AnyElement {
    let theme = cx.theme().clone();
    let colors = theme.colors;
    let is_dark = theme.is_dark();
    let busy = props.busy_message.is_some();
    let preferred_app = props.preferred_open_in_app;
    let installed_apps = props.installed_open_in_apps;

    let on_open_picker = callbacks.on_open_picker.clone();
    let on_plugin_action = callbacks.on_plugin_action.clone();
    let on_clone_repo = callbacks.on_clone_repo.clone();
    let on_init_repo = callbacks.on_init_repo.clone();
    let on_create_workspace = callbacks.on_create_workspace.clone();

    let active_filter = if props.has_remote_repos {
        props.origin_filter
    } else {
        HubOriginFilter::All
    };
    let repo_section = if props.should_group {
        let mut sections = v_flex().id("hub-workspace-groups").gap_3();
        let mut any_visible = false;
        for mut group in props.grouped.groups {
            if active_filter != HubOriginFilter::All {
                group.repositories.retain(|p| {
                    repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter)
                });
                if group.repositories.is_empty() {
                    continue;
                }
            }
            any_visible = true;
            let ws = group.workspace;
            let ws_id = ws.id.clone();
            let accent = ws.color.accent(is_dark);
            let soft_bg = ws.color.soft_bg(is_dark);
            let pill_fg = ws.color.pill_fg(is_dark);
            let collapsed = ws.collapsed_in_home;
            let repo_count = group.repositories.len();

            let toggle_id = ws_id.clone();
            let on_toggle = callbacks.on_toggle_workspace.clone();
            let open_all_id = ws_id.clone();
            let on_open_all = callbacks.on_open_workspace_all.clone();
            let edit_id = ws_id.clone();
            let on_edit = callbacks.on_edit_workspace.clone();
            let delete_id = ws_id.clone();
            let on_delete = callbacks.on_delete_workspace.clone();

            let header = h_flex()
                .id(SharedString::from(format!("hub-workspace-header:{ws_id}")))
                .w_full()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .bg(soft_bg)
                .border_b_1()
                .border_color(if collapsed {
                    gpui_kit::transparent_black()
                } else {
                    colors.border
                })
                .child(
                    h_flex()
                        .id(SharedString::from(format!("hub-workspace-toggle:{ws_id}")))
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_mouse_down(gpui_kit::MouseButton::Left, move |_, window, cx| {
                            on_toggle(toggle_id.clone(), window, cx);
                        })
                        .child(
                            Icon::new(if collapsed {
                                IconName::ChevronRight
                            } else {
                                IconName::ChevronDown
                            })
                            .size_4()
                            .text_color(colors.muted_foreground),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py(px(2.0))
                                .rounded_md()
                                .bg(accent)
                                .text_color(pill_fg)
                                .text_xs()
                                .font_semibold()
                                .child(ws.name.clone()),
                        )
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            crate::t!("workspace.repo_count", count = repo_count).to_string(),
                        )),
                )
                .child({
                    let is_pulling = props.pulling_workspaces.contains(&ws_id);
                    let pull_ff_id = ws_id.clone();
                    let on_pull_ff = callbacks.on_batch_pull_workspace.clone();
                    let pull_rebase_id = ws_id.clone();
                    let on_pull_rebase = callbacks.on_batch_pull_workspace.clone();
                    h_flex()
                        .items_center()
                        .gap_1()
                        .when(repo_count > 0, |row| {
                            row.child(
                                Button::new(SharedString::from(format!("hub-ws-pull-all:{ws_id}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::CloudDownload))
                                    .label(
                                        if is_pulling {
                                            crate::t!("workspace.pulling_all")
                                        } else {
                                            crate::t!("workspace.pull_all")
                                        }
                                        .to_string(),
                                    )
                                    .tooltip(crate::t!("workspace.pull_all_ff_tooltip").to_string())
                                    .disabled(is_pulling)
                                    .on_click(move |_, window, cx| {
                                        on_pull_ff(
                                            pull_ff_id.clone(),
                                            BatchPullStrategy::FastForwardOnly,
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "hub-ws-pull-rebase:{ws_id}"
                                )))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::GitBranch))
                                .tooltip(crate::t!("workspace.pull_all_rebase_tooltip").to_string())
                                .disabled(is_pulling)
                                .on_click(
                                    move |_, window, cx| {
                                        on_pull_rebase(
                                            pull_rebase_id.clone(),
                                            BatchPullStrategy::RebaseAutostash,
                                            window,
                                            cx,
                                        );
                                    },
                                ),
                            )
                            .child(
                                Button::new(SharedString::from(format!("hub-ws-open-all:{ws_id}")))
                                    .ghost()
                                    .xsmall()
                                    .label(crate::t!("workspace.open_all").to_string())
                                    .on_click(move |_, window, cx| {
                                        on_open_all(open_all_id.clone(), window, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new(SharedString::from(format!("hub-ws-edit:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Settings))
                                .tooltip(crate::t!("workspace.edit").to_string())
                                .on_click(move |_, window, cx| {
                                    on_edit(edit_id.clone(), window, cx);
                                }),
                        )
                        .child(
                            Button::new(SharedString::from(format!("hub-ws-delete:{ws_id}")))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Close))
                                .tooltip(crate::t!("workspace.delete").to_string())
                                .on_click(move |_, window, cx| {
                                    on_delete(delete_id.clone(), window, cx);
                                }),
                        )
                });

            let drop_ws_id = ws_id.clone();
            let on_drop_assign = callbacks.on_assign_repo.clone();
            let card = v_flex()
                .id(SharedString::from(format!("hub-workspace-card:{ws_id}")))
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .drag_over::<DraggedHubRepo>(move |style, _, _, cx| {
                    style.border_color(cx.theme().colors.drag_border).bg(cx
                        .theme()
                        .colors
                        .accent
                        .opacity(0.18))
                })
                .on_drop(move |dragged: &DraggedHubRepo, _window, cx| {
                    on_drop_assign(dragged.path.clone(), Some(drop_ws_id.clone()), cx);
                })
                .child(header)
                .when(!collapsed, |card| {
                    if group.repositories.is_empty() {
                        card.child(
                            div()
                                .px_4()
                                .py_3()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("workspace.empty_group").to_string()),
                        )
                    } else {
                        let prefix = format!("hub-ws-{ws_id}");
                        card.child(div().p_2().child(render_repo_grid(
                            &prefix,
                            group.repositories,
                            &props.display_names,
                            &props.repo_statuses,
                            &props.repo_sync_meta,
                            &props.repo_origin_meta,
                            &props.batch_pull_states,
                            Some(accent),
                            preferred_app.as_ref(),
                            &installed_apps,
                            callbacks.on_open_repo.clone(),
                            callbacks.on_open_in_app.clone(),
                            callbacks.on_open_url.clone(),
                            callbacks.on_rename_repo.clone(),
                            callbacks.on_remove_repo.clone(),
                            cx,
                        )))
                    }
                });

            sections = sections.child(card);
        }

        let filtered_ungrouped: Vec<PathBuf> = props
            .grouped
            .ungrouped
            .into_iter()
            .filter(|p| repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter))
            .take(20)
            .collect();
        if !filtered_ungrouped.is_empty() {
            any_visible = true;
            let ungrouped = filtered_ungrouped;
            let ungrouped_count = ungrouped.len();
            let on_drop_ungrouped = callbacks.on_assign_repo.clone();
            let ungrouped_card = v_flex()
                .id("hub-workspace-ungrouped")
                .w_full()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(colors.border)
                .overflow_hidden()
                .drag_over::<DraggedHubRepo>(move |style, _, _, cx| {
                    style.border_color(cx.theme().colors.drag_border).bg(cx
                        .theme()
                        .colors
                        .accent
                        .opacity(0.18))
                })
                .on_drop(move |dragged: &DraggedHubRepo, _window, cx| {
                    on_drop_ungrouped(dragged.path.clone(), None, cx);
                })
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .bg(colors.group_box)
                        .border_b_1()
                        .border_color(colors.border)
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(colors.muted_foreground)
                                .child(crate::t!("workspace.ungrouped").to_string()),
                        )
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            crate::t!("workspace.repo_count", count = ungrouped_count).to_string(),
                        )),
                )
                .child(div().p_2().child(render_repo_grid(
                    "hub-ungrouped",
                    ungrouped,
                    &props.display_names,
                    &props.repo_statuses,
                    &props.repo_sync_meta,
                    &props.repo_origin_meta,
                    &props.batch_pull_states,
                    None,
                    preferred_app.as_ref(),
                    &installed_apps,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_open_url.clone(),
                    callbacks.on_rename_repo.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                )));
            sections = sections.child(ungrouped_card);
        }

        if !any_visible && active_filter != HubOriginFilter::All {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(
                            EmptyTitle::new().child(crate::t!("hub.empty_filtered").to_string()),
                        ),
                )
                .into_any_element()
        } else {
            sections.into_any_element()
        }
    } else {
        let recent: Vec<PathBuf> = props
            .recent
            .into_iter()
            .filter(|p| repo_matches_origin_filter(p, &props.repo_origin_meta, active_filter))
            .take(20)
            .collect();
        if recent.is_empty() {
            let empty_title = if active_filter != HubOriginFilter::All {
                crate::t!("hub.empty_filtered").to_string()
            } else {
                crate::t!("hub.empty_recent").to_string()
            };
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(Icon::new(IconName::FolderGit2)),
                        )
                        .title(EmptyTitle::new().child(empty_title)),
                )
                .into_any_element()
        } else {
            div()
                .id("hub-recent-list")
                .w_full()
                .child(render_repo_grid(
                    "hub-recent",
                    recent,
                    &props.display_names,
                    &props.repo_statuses,
                    &props.repo_sync_meta,
                    &props.repo_origin_meta,
                    &props.batch_pull_states,
                    None,
                    preferred_app.as_ref(),
                    &installed_apps,
                    callbacks.on_open_repo.clone(),
                    callbacks.on_open_in_app.clone(),
                    callbacks.on_open_url.clone(),
                    callbacks.on_rename_repo.clone(),
                    callbacks.on_remove_repo.clone(),
                    cx,
                ))
                .into_any_element()
        }
    };

    let single_workspace_chip = (props.workspaces.len() == 1).then(|| {
        let ws = props.workspaces[0].clone();
        let ws_id = ws.id.clone();
        let pull_ws_id = ws_id.clone();
        let is_pulling = props.pulling_workspaces.contains(&ws_id);
        let accent = ws.color.accent(is_dark);
        let pill_fg = ws.color.pill_fg(is_dark);
        let on_edit = callbacks.on_edit_workspace.clone();
        let on_pull = callbacks.on_batch_pull_workspace.clone();
        h_flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("hub-single-workspace-chip")
                    .ghost()
                    .xsmall()
                    .tooltip(crate::t!("workspace.edit").to_string())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py(px(2.0))
                            .rounded_md()
                            .bg(accent)
                            .text_color(pill_fg)
                            .text_xs()
                            .font_semibold()
                            .child(ws.name),
                    )
                    .on_click(move |_, window, cx| on_edit(ws_id.clone(), window, cx)),
            )
            .child(
                Button::new("hub-single-workspace-pull-all")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::CloudDownload))
                    .label(
                        if is_pulling {
                            crate::t!("workspace.pulling_all")
                        } else {
                            crate::t!("workspace.pull_all")
                        }
                        .to_string(),
                    )
                    .tooltip(crate::t!("workspace.pull_all_ff_tooltip").to_string())
                    .disabled(is_pulling)
                    .on_click(move |_, window, cx| {
                        on_pull(
                            pull_ws_id.clone(),
                            BatchPullStrategy::FastForwardOnly,
                            window,
                            cx,
                        );
                    }),
            )
    });

    let on_create_ws_header = callbacks.on_create_workspace.clone();
    let on_refresh_statuses = callbacks.on_refresh_statuses.clone();

    let header = h_flex()
        .id("hub-header")
        .h_11()
        .flex_shrink_0()
        .px_4()
        .items_center()
        .justify_between()
        .gap_3()
        .bg(colors.sidebar)
        .border_b_1()
        .border_color(colors.border)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    Icon::new(IconName::LayoutDashboard)
                        .size_4()
                        .text_color(colors.primary),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("hub.title").to_string()),
                )
                .when_some(props.busy_message, |row, message| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .truncate()
                            .child(message.to_owned()),
                    )
                }),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .flex_shrink_0()
                .child({
                    let open_btn = Button::new("hub-open")
                        .small()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label(crate::t!("hub.open").to_string())
                        .primary()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_open_picker(e, w, cx));
                    if props.open_repo_dropdown_items.is_empty() {
                        open_btn.into_any_element()
                    } else {
                        let dropdown_items = props.open_repo_dropdown_items;
                        let on_plugin_dropdown = on_plugin_action.clone();
                        DropdownButton::new("hub-open-dropdown")
                            .small()
                            .primary()
                            .disabled(busy)
                            .button(open_btn)
                            .dropdown_menu(move |mut menu, _, _| {
                                for action in &dropdown_items {
                                    let id = action.id.clone();
                                    let label = action.label.clone();
                                    let on_action = on_plugin_dropdown.clone();
                                    let item = if let Some(path) = action.icon_path.clone() {
                                        PopupMenuItem::new(label)
                                            .icon(Icon::empty().path(SharedString::from(path)))
                                            .on_click(move |_, w, cx| on_action(id.clone(), w, cx))
                                    } else {
                                        PopupMenuItem::new(label)
                                            .icon(action.icon)
                                            .on_click(move |_, w, cx| on_action(id.clone(), w, cx))
                                    };
                                    menu = menu.item(item);
                                }
                                menu
                            })
                            .into_any_element()
                    }
                })
                .children(props.plugin_actions.into_iter().map(|action| {
                    let id = action.id.clone();
                    let on_plugin_action = on_plugin_action.clone();
                    let icon = match action.icon_path {
                        Some(path) => Icon::empty().path(SharedString::from(path)),
                        None => Icon::new(action.icon),
                    };
                    Button::new(SharedString::from(format!(
                        "hub-plugin-action:{}",
                        action.id
                    )))
                    .small()
                    .icon(icon)
                    .label(action.label)
                    .outline()
                    .disabled(busy)
                    .on_click(move |_, w, cx| on_plugin_action(id.clone(), w, cx))
                }))
                .child(
                    Button::new("hub-new-workspace")
                        .small()
                        .icon(Icon::new(IconName::Plus))
                        .label(crate::t!("workspace.new").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_create_workspace(e, w, cx)),
                )
                .child(
                    Button::new("hub-clone")
                        .small()
                        .icon(Icon::new(IconName::Download))
                        .label(crate::t!("hub.clone").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_clone_repo(e, w, cx)),
                )
                .child(
                    Button::new("hub-init")
                        .small()
                        .icon(Icon::new(IconName::FolderPlus))
                        .label(crate::t!("hub.init").to_string())
                        .outline()
                        .disabled(busy)
                        .on_click(move |e, w, cx| on_init_repo(e, w, cx)),
                ),
        );

    let body = h_flex()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(props.navigation_rail)
        .child(
            v_flex()
                .id("hub-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scrollbar()
                .child(
                    v_flex()
                        .id("hub-content")
                        .w_full()
                        .max_w(rems(68.0))
                        .mx_auto()
                        .px(rems(2.5))
                        .py(rems(1.75))
                        .gap(rems(1.25))
                        .when_some(props.open_error, |this, error| {
                            this.child(Alert::error(
                                "hub-open-error",
                                crate::t!("hub.open_error", error = error).to_string(),
                            ))
                        })
                        .child(
                            v_flex()
                                .id("hub-recent")
                                .gap(rems(0.85))
                                .child(
                                    h_flex()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child({
                                            let origin_filter_bar = props.has_remote_repos.then(|| {
                                                let total_count = props.local_repo_count + props.remote_repo_count;
                                                let on_filter = callbacks.on_origin_filter_change.clone();
                                                let make_pill = |id: &'static str, filter: HubOriginFilter, label: String| {
                                                    let active = active_filter == filter;
                                                    let on_filter = on_filter.clone();
                                                    let btn = Button::new(id)
                                                        .xsmall()
                                                        .label(label)
                                                        .on_click(move |_, window, cx| {
                                                            on_filter(filter, window, cx);
                                                        });
                                                    if active { btn.primary() } else { btn.ghost() }
                                                };
                                                h_flex()
                                                    .items_center()
                                                    .gap_0p5()
                                                    .p(px(2.0))
                                                    .rounded_md()
                                                    .bg(colors.group_box)
                                                    .border_1()
                                                    .border_color(colors.border.opacity(0.6))
                                                    .child(make_pill(
                                                        "hub-filter-all",
                                                        HubOriginFilter::All,
                                                        crate::t!("hub.filter_all", count = total_count).to_string(),
                                                    ))
                                                    .child(make_pill(
                                                        "hub-filter-local",
                                                        HubOriginFilter::Local,
                                                        crate::t!("hub.filter_local", count = props.local_repo_count).to_string(),
                                                    ))
                                                    .child(make_pill(
                                                        "hub-filter-remote",
                                                        HubOriginFilter::Remote,
                                                        crate::t!("hub.filter_remote", count = props.remote_repo_count).to_string(),
                                                    ))
                                            });
                                            h_flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_semibold()
                                                        .child(crate::t!("hub.recent").to_string()),
                                                )
                                                .when_some(origin_filter_bar, |row, bar| row.child(bar))
                                                .when_some(single_workspace_chip, |row, chip| {
                                                    row.child(chip)
                                                })
                                        })
                                        .child(
                                            h_flex()
                                                .items_center()
                                                .gap_3()
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .text_xs()
                                                        .text_color(colors.muted_foreground)
                                                        .child(
                                                            Icon::new(IconName::ArrowDownToLine)
                                                                .size_3(),
                                                        )
                                                        .child(
                                                            crate::t!("hub.drop_hint").to_string(),
                                                        ),
                                                )
                                                .child(
                                                    Button::new("hub-refresh-statuses")
                                                        .ghost()
                                                        .xsmall()
                                                        .when(!props.refreshing_statuses, |b| {
                                                            b.icon(Icon::new(IconName::RefreshCw))
                                                        })
                                                        .when(props.refreshing_statuses, |b| {
                                                            b.loading(true).loading_icon(Icon::new(
                                                                IconName::RefreshCw,
                                                            ))
                                                        })
                                                        .tooltip(if props.has_pending_hub_batch {
                                                            crate::t!("hub.cancel_queued_syncs")
                                                                .to_string()
                                                        } else {
                                                            crate::t!("hub.refresh_statuses")
                                                                .to_string()
                                                        })
                                                        .disabled(
                                                            props.refreshing_statuses
                                                                && !props.has_pending_hub_batch,
                                                        )
                                                        .on_click(move |e, w, cx| {
                                                            on_refresh_statuses(e, w, cx)
                                                        }),
                                                )
                                                .child(
                                                    Button::new("hub-recent-new-workspace")
                                                        .ghost()
                                                        .xsmall()
                                                        .icon(Icon::new(IconName::Plus))
                                                        .label(
                                                            crate::t!("workspace.new").to_string(),
                                                        )
                                                        .on_click(move |e, w, cx| {
                                                            on_create_ws_header(e, w, cx)
                                                        }),
                                                ),
                                        ),
                                )
                                .child(repo_section),
                        ),
                ),
        );

    v_flex()
        .id("hub")
        .debug_selector(|| "hub".into())
        .flex_1()
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .child(header)
        .child(body)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_filter_partitions_local_and_remote_repos() {
        let local_path = PathBuf::from("/tmp/local-repo");
        let remote_path = PathBuf::from("/srv/remote-repo");
        let unknown_path = PathBuf::from("/tmp/unknown-repo");

        let mut meta = HashMap::new();
        meta.insert(
            local_path.clone(),
            HubRepoOriginMeta {
                is_remote: false,
                can_open_external: true,
                badge_label: None,
                connection_state: None,
                display_path: None,
                web_url: None,
            },
        );
        meta.insert(
            remote_path.clone(),
            HubRepoOriginMeta {
                is_remote: true,
                can_open_external: false,
                badge_label: Some("dev-box".to_owned()),
                connection_state: Some(HubOriginConnectionState::Connected),
                display_path: Some("https://github.com/org/remote-repo".to_owned()),
                web_url: Some("https://github.com/org/remote-repo".to_owned()),
            },
        );

        assert!(repo_matches_origin_filter(
            &local_path,
            &meta,
            HubOriginFilter::All
        ));
        assert!(repo_matches_origin_filter(
            &remote_path,
            &meta,
            HubOriginFilter::All
        ));

        assert!(repo_matches_origin_filter(
            &local_path,
            &meta,
            HubOriginFilter::Local
        ));
        assert!(repo_matches_origin_filter(
            &unknown_path,
            &meta,
            HubOriginFilter::Local
        ));
        assert!(!repo_matches_origin_filter(
            &remote_path,
            &meta,
            HubOriginFilter::Local
        ));

        assert!(!repo_matches_origin_filter(
            &local_path,
            &meta,
            HubOriginFilter::Remote
        ));
        assert!(!repo_matches_origin_filter(
            &unknown_path,
            &meta,
            HubOriginFilter::Remote
        ));
        assert!(repo_matches_origin_filter(
            &remote_path,
            &meta,
            HubOriginFilter::Remote
        ));
    }
}
