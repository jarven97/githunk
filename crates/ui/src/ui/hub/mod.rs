mod render;
pub use render::*;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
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

use githunk_core::{BatchPullOutcome, BatchPullStrategy, RepoBadgeStatus, RepoOperationBadge};

use githunk_core::workspace::{GroupedRepositories, Workspace};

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

pub struct HubActionButtonsProps {
    pub busy: bool,
    pub plugin_actions: Vec<PluginActionItem>,
    pub open_repo_dropdown_items: Vec<PluginActionItem>,
}

pub struct HubActionButtonsCallbacks {
    pub on_open_picker: HubClickFn,
    pub on_plugin_action: HubStringWindowFn,
    pub on_clone_repo: HubClickFn,
    pub on_init_repo: HubClickFn,
    pub on_create_workspace: HubClickFn,
}

pub struct HubProps<'a> {
    pub show_header: bool,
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
        .px(rems(0.3125))
        .py(rems(0.0625))
        .rounded_sm()
        .bg(bg)
        .text_color(fg)
        .text_size(rems(0.625))
        .line_height(rems(0.875))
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
            .mt(rems(0.125))
            .child(
                div()
                    .h(rems(0.9375))
                    .w(rems(3.625))
                    .rounded_sm()
                    .bg(colors.muted.opacity(0.65)),
            )
            .child(
                div()
                    .h(rems(0.9375))
                    .w(rems(2.25))
                    .rounded_sm()
                    .bg(colors.muted.opacity(0.45)),
            )
            .into_any_element(),
        Some(HubRepoBadgeState::Loaded(status)) if status.missing => h_flex()
            .items_center()
            .gap_1()
            .mt(rems(0.125))
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .px(rems(0.3125))
                    .py(rems(0.0625))
                    .rounded_sm()
                    .bg(colors.danger.opacity(0.14))
                    .text_color(colors.danger)
                    .text_size(rems(0.625))
                    .line_height(rems(0.875))
                    .font_medium()
                    .child(Icon::new(IconName::TriangleAlert).size(rems(0.625)))
                    .child(crate::t!("hub.status_missing").to_string()),
            )
            .into_any_element(),
        Some(HubRepoBadgeState::Loaded(status)) => {
            let mut strip = h_flex().items_center().flex_wrap().gap_1().mt(rems(0.125));

            if let Some(branch) = status.branch.as_deref() {
                strip = strip.child(
                    h_flex()
                        .items_center()
                        .gap(rems(0.1875))
                        .px(rems(0.3125))
                        .py(rems(0.0625))
                        .rounded_sm()
                        .bg(colors.secondary)
                        .text_color(colors.secondary_foreground)
                        .text_size(rems(0.625))
                        .line_height(rems(0.875))
                        .font_medium()
                        .max_w(rems(8.75))
                        .child(
                            Icon::new(IconName::GitBranch)
                                .size(rems(0.625))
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
                    RepoOperationBadge::Merging => crate::t!("hub.op_merging").to_string(),
                    RepoOperationBadge::Rebasing => crate::t!("hub.op_rebasing").to_string(),
                    RepoOperationBadge::CherryPicking => {
                        crate::t!("hub.op_cherry_pick").to_string()
                    }
                    RepoOperationBadge::Reverting => crate::t!("hub.op_reverting").to_string(),
                    RepoOperationBadge::Bisecting => crate::t!("hub.op_bisecting").to_string(),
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
                        .gap(rems(0.125))
                        .px(rems(0.3125))
                        .py(rems(0.0625))
                        .rounded_sm()
                        .bg(colors.success.opacity(0.12))
                        .text_color(colors.success)
                        .text_size(rems(0.625))
                        .line_height(rems(0.875))
                        .font_medium()
                        .child(Icon::new(IconName::Check).size(rems(0.625)))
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
                .size(rems(1.875))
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
            let remote_pill = origin_meta.filter(|m| m.is_remote).and_then(|meta| {
                let label = meta
                    .badge_label
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())?
                    .to_owned();
                let pill_id = SharedString::from(format!("hub-repo-origin:{id}"));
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
                Some(
                    h_flex()
                        .id(pill_id)
                        .flex_shrink_0()
                        .items_center()
                        .gap(rems(0.25))
                        .px(rems(0.3125))
                        .py(rems(0.0625))
                        .rounded_sm()
                        .bg(colors.primary.opacity(0.12))
                        .text_color(colors.primary)
                        .text_size(rems(0.625))
                        .line_height(rems(0.875))
                        .font_medium()
                        .hoverable_tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(status_tooltip.clone())
                                .build(window, cx)
                        })
                        .child(div().size(rems(0.375)).rounded_full().bg(dot_color))
                        .child(
                            Icon::new(IconName::Globe)
                                .size(rems(0.625))
                                .text_color(colors.primary),
                        )
                        .child(label),
                )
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
                                    .hoverable_tooltip(move |window, cx| {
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
                                    .text_size(rems(0.625))
                                    .text_color(colors.muted_foreground.opacity(0.85))
                                    .hoverable_tooltip(move |window, cx| {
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
                .when_some(
                    preferred_action,
                    |row, (preferred_id, preferred_tooltip, preferred_icon)| {
                        let preferred_path = preferred_path.clone();
                        let preferred_cb = preferred_cb.clone();
                        let hover_group = hover_group.clone();
                        row.child(
                            Button::new(SharedString::from(format!("hub-repo-editor:{id}")))
                                .ghost()
                                .xsmall()
                                .tooltip(preferred_tooltip)
                                .opacity(0.0)
                                .group_hover(hover_group, |s| s.opacity(1.0))
                                .focus_visible(|s| s.opacity(1.0))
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
                    let hover_group = hover_group.clone();
                    row.child(
                        Button::new(SharedString::from(format!("hub-repo-browser:{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::ExternalLink).size_3p5())
                            .tooltip(browser_tooltip)
                            .opacity(0.0)
                            .group_hover(hover_group, |s| s.opacity(1.0))
                            .focus_visible(|s| s.opacity(1.0))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                url_cb(url.clone(), cx);
                            }),
                    )
                })
                .when(has_external_apps, |row| {
                    let finder_path = finder_path.clone();
                    let finder_cb = finder_cb.clone();
                    let hover_group = hover_group.clone();
                    row.child(
                        Button::new(SharedString::from(format!("hub-repo-finder:{id}")))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::FolderOpen).size_3p5())
                            .tooltip(finder_tooltip)
                            .opacity(0.0)
                            .group_hover(hover_group, |s| s.opacity(1.0))
                            .focus_visible(|s| s.opacity(1.0))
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
                        .opacity(0.0)
                        .group_hover(hover_group, |s| s.opacity(1.0))
                        .focus_visible(|s| s.opacity(1.0))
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
