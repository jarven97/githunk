use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use githunk_backend::NoopActivityBackend;
use githunk_plugin_api::{
    ActivitySummaryScope, ActivitySummaryService, HostActivityBackendKey, HostWorkspaceCatalogKey,
    MailmapPreferenceProvider, MarkdownPreviewLabels, PluginSettingsScope, ServiceKey,
    ServiceRegistryView, ShellNavigatorKey, ViewSlot, WorkbenchDiffHostKey, WorkbenchEvent,
    export_file_bytes_with_host, open_markdown_preview_dialog,
};
use githunk_shell_services::{ActivityMonthlyReportHostService, ActivityReportRendererServiceKey};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Task, Window, div,
};
use web_time::Instant;

use crate::model::ActivityDimension;
use crate::plugin::ACTIVITY_PLUGIN_ID;
use crate::preferences::{ActivityPreferences, AuthorAliasGroupConfig, DiskCacheSummary};
use crate::settings::{
    load_activity_preferences, new_alias_group_id, normalize_alias_groups,
    save_activity_preferences, save_author_alias_groups,
};
use crate::settings_view::ActivitySettingsPanelView;
use crate::summary_cache::{ActivityHeaderCache, scan_activity_summary_with_cache_impl};
use crate::{ActivityHost, ActivityLaunchTarget, ActivityRepoSnapshotInput, ActivityView};

pub const ACTIVITY_VIEW_IDLE_TTL: Duration = Duration::from_secs(10 * 60);

/// Crate-scoped runtime inspection and launch service exposed by
/// [`crate::ActivityPlugin`] for sibling plugins and integration tests.
pub trait ActivityControllerService: 'static {
    fn open_target(&self, target: Option<ActivityLaunchTarget>, window: &mut Window, cx: &mut App);
    fn select_dimension(&self, dimension: ActivityDimension, window: &mut Window, cx: &mut App);
    fn current_dimension(&self, cx: &App) -> Option<ActivityDimension>;
    fn enabled_dimensions(&self) -> Vec<ActivityDimension>;
    fn has_mounted_view(&self) -> bool;
    fn has_summary_cache(&self) -> bool;
}

/// [`ServiceKey`] for discovering [`ActivityControllerService`].
pub struct ActivityControllerServiceKey;

impl ServiceKey for ActivityControllerServiceKey {
    type Service = dyn ActivityControllerService;
}

struct ActivityHeaderBarView {
    view: Entity<ActivityView>,
    _subscription: Subscription,
}

impl ActivityHeaderBarView {
    fn new(view: Entity<ActivityView>, cx: &mut Context<Self>) -> Self {
        let _subscription = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _subscription,
        }
    }
}

impl Render for ActivityHeaderBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view
            .update(cx, |view, cx| view.render_header_controls(true, window, cx))
    }
}

#[derive(Default)]
struct ActivityRuntimeState {
    view: Option<Entity<ActivityView>>,
    header_bar: Option<Entity<ActivityHeaderBarView>>,
    settings_panel: Option<Entity<ActivitySettingsPanelView>>,
    last_active_at: Option<Instant>,
    visible: bool,
    pending_target: Option<ActivityLaunchTarget>,
}

pub(crate) struct ActivityRuntimeController {
    settings: PluginSettingsScope,
    services: ServiceRegistryView,
    cache_dir: PathBuf,
    state: RefCell<ActivityRuntimeState>,
    summary_cache: Rc<RefCell<ActivityHeaderCache>>,
    summary_scan_gen: Cell<u64>,
    summary_scan_task: RefCell<Option<Task<()>>>,
}

impl ActivityRuntimeController {
    pub(crate) fn new(
        settings: PluginSettingsScope,
        services: ServiceRegistryView,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            settings,
            services,
            cache_dir: cache_dir.unwrap_or_else(Self::fallback_cache_dir),
            state: RefCell::new(ActivityRuntimeState::default()),
            summary_cache: Rc::new(RefCell::new(ActivityHeaderCache::default())),
            summary_scan_gen: Cell::new(0),
            summary_scan_task: RefCell::new(None),
        }
    }

    pub(crate) fn enabled_dimensions(&self) -> Vec<ActivityDimension> {
        let mut dims = vec![
            ActivityDimension::AllRepositories,
            ActivityDimension::Author,
        ];
        if self.services.has::<ActivityReportRendererServiceKey>() {
            dims.push(ActivityDimension::MonthlyReport);
        }
        dims
    }

    pub(crate) fn sync_report_renderer_state(&self, cx: &mut App) {
        let has_report = self.services.has::<ActivityReportRendererServiceKey>();
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| {
                view.on_review_plugin_state_changed(has_report, cx);
            });
        }
    }

    pub(crate) fn notify_data_invalidated(&self, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.notify_data_invalidated(cx));
        }
    }

    pub(crate) fn invalidate_repo(&self, common_dir: &Path, cx: &mut App) {
        let (view, visible) = {
            let state = self.state.borrow();
            (state.view.clone(), state.visible)
        };
        if let Some(view) = view {
            if visible {
                view.update(cx, |view, cx| view.invalidate_repo(common_dir, cx));
            } else {
                view.update(cx, |view, _| view.mark_repo_dirty(common_dir));
            }
        }
    }

    pub(crate) fn current_preferences(&self) -> ActivityPreferences {
        load_activity_preferences(&self.settings)
    }

    fn fallback_cache_dir() -> PathBuf {
        #[cfg(not(target_family = "wasm"))]
        {
            crate::cache::default_activity_cache_dir()
        }
        #[cfg(target_family = "wasm")]
        {
            PathBuf::new()
        }
    }

    pub(crate) fn current_disk_cache_summary(&self) -> DiskCacheSummary {
        crate::cache::line_stats_cache_summary(&self.cache_dir)
    }

    pub(crate) fn clear_configured_caches(&self, cx: &mut App) {
        self.clear_caches(&self.cache_dir, cx);
    }

    pub(crate) fn save_alias_groups(&self, groups: Vec<AuthorAliasGroupConfig>, cx: &mut App) {
        let normalized = normalize_alias_groups(groups);
        save_author_alias_groups(&self.settings, &normalized);
        if let Some(nav) = self.services.get::<ShellNavigatorKey>() {
            nav.0.persist_plugin_settings(cx);
        }
        self.reload_preferences(cx);
    }

    pub(crate) fn ensure_settings_panel_element(
        self: &Rc<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let existing = self.state.borrow().settings_panel.clone();
        let panel = if let Some(panel) = existing {
            panel
        } else {
            let ctrl = Rc::clone(self);
            let panel = cx.new(|cx| ActivitySettingsPanelView::new(ctrl, window, cx));
            self.state.borrow_mut().settings_panel = Some(panel.clone());
            panel
        };
        div().w_full().child(panel).into_any_element()
    }

    fn build_activity_host(self: &Rc<Self>) -> ActivityHost {
        let services_sources = self.services.clone();
        let services_backend = self.services.clone();
        let services_hub = self.services.clone();
        let services_open_repo = self.services.clone();
        let services_reveal = self.services.clone();
        let services_filter = self.services.clone();
        let services_export = self.services.clone();
        let services_preview = self.services.clone();
        let services_cards = self.services.clone();
        let services_summary = self.services.clone();
        let services_report = self.services.clone();
        let ctrl_open = Rc::clone(self);
        let ctrl_create = Rc::clone(self);
        let ctrl_update = Rc::clone(self);
        let ctrl_dims = Rc::clone(self);

        ActivityHost {
            repo_sources: Rc::new(move |_| {
                services_sources
                    .get::<HostWorkspaceCatalogKey>()
                    .map(|catalog| ActivityRepoSnapshotInput::from(catalog.repo_sources()))
                    .unwrap_or_default()
            }),
            activity_backend: Rc::new(|_| Arc::new(NoopActivityBackend)),
            async_activity_backend: Some(Rc::new(move |_| {
                services_backend
                    .get::<HostActivityBackendKey>()
                    .and_then(|slot| slot.get())
            })),
            on_open_hub: Rc::new(move |_, cx| {
                let services = services_hub.clone();
                cx.defer(move |cx| {
                    if let Some(nav) = services.get::<ShellNavigatorKey>() {
                        nav.0.open_hub(cx);
                    }
                });
            }),
            on_open_repo: Rc::new(move |work_dir, _, cx| {
                let services = services_open_repo.clone();
                cx.defer(move |cx| {
                    if let Some(nav) = services.get::<ShellNavigatorKey>() {
                        nav.0.open_repositories(vec![work_dir], cx);
                    }
                });
            }),
            on_reveal_commit: Rc::new(move |work_dir, oid, _, cx| {
                let services = services_reveal.clone();
                let mut hex = String::with_capacity(40);
                for byte in oid {
                    let _ = write!(&mut hex, "{byte:02x}");
                }
                cx.defer(move |cx| {
                    if let Some(nav) = services.get::<ShellNavigatorKey>() {
                        let _ = nav.0.open_and_reveal_commit(work_dir, hex, cx);
                    }
                });
            }),
            on_filter_author_in_repo: Rc::new(move |work_dir, emails, _, cx| {
                let services = services_filter.clone();
                cx.defer(move |cx| {
                    if let Some(nav) = services.get::<ShellNavigatorKey>() {
                        nav.0.open_repo_and_filter_author(work_dir, emails, cx);
                    }
                });
            }),
            on_open_alias_settings: Rc::new(move |_, cx| {
                let ctrl = Rc::clone(&ctrl_open);
                cx.defer(move |cx| {
                    if let Some(nav) = ctrl.services.get::<ShellNavigatorKey>() {
                        nav.0.open_settings_page(ACTIVITY_PLUGIN_ID, cx);
                    }
                });
            }),
            on_create_alias_group: Rc::new(move |name, emails, window, cx| {
                let ctrl = Rc::clone(&ctrl_create);
                window.defer(cx, move |window, cx| {
                    let panel = ctrl.state.borrow().settings_panel.clone();
                    if let Some(panel) = panel {
                        panel.update(cx, |panel, cx| {
                            panel.add_alias_group_with_values(name, emails, window, cx);
                        });
                    } else {
                        let mut groups = ctrl.current_preferences().author_alias_groups;
                        groups.push(AuthorAliasGroupConfig {
                            id: new_alias_group_id(),
                            display_name: name,
                            emails,
                        });
                        ctrl.save_alias_groups(groups, cx);
                    }
                    if let Some(nav) = ctrl.services.get::<ShellNavigatorKey>() {
                        nav.0.open_settings_page(ACTIVITY_PLUGIN_ID, cx);
                    }
                });
            }),
            on_update_preferences: Rc::new(move |prefs, _, cx| {
                let ctrl = Rc::clone(&ctrl_update);
                cx.defer(move |cx| {
                    save_activity_preferences(&ctrl.settings, &prefs);
                    if let Some(nav) = ctrl.services.get::<ShellNavigatorKey>() {
                        nav.0.persist_plugin_settings(cx);
                    }
                });
            }),
            on_export_file: Rc::new(move |filename, bytes, _, cx| {
                if let Some(diff_host) = services_export.get::<WorkbenchDiffHostKey>() {
                    export_file_bytes_with_host(
                        ACTIVITY_PLUGIN_ID,
                        filename,
                        bytes,
                        diff_host.host(),
                        cx,
                    );
                    diff_host.notify_shell(cx);
                }
            }),
            on_preview_markdown: Rc::new(move |title, filename, markdown, window, cx| {
                if let Some(diff_host) = services_preview.get::<WorkbenchDiffHostKey>() {
                    open_markdown_preview_dialog(
                        "activity",
                        ACTIVITY_PLUGIN_ID,
                        filename,
                        markdown,
                        MarkdownPreviewLabels {
                            dialog_title: title,
                            copy: rust_i18n::t!("common.copy").into_owned(),
                            export: rust_i18n::t!("common.export").into_owned(),
                            close: rust_i18n::t!("common.close").into_owned(),
                        },
                        diff_host.host(),
                        window,
                        cx,
                    );
                }
            }),
            on_notify_toast: Rc::new(move |msg, _, _| {
                log::info!("[{ACTIVITY_PLUGIN_ID}] notice: {msg}");
            }),
            render_extra_cards: Some(Rc::new(move |window, cx| {
                services_cards
                    .get::<ShellNavigatorKey>()
                    .map(|nav| {
                        nav.0
                            .render_views_for_slot(ViewSlot::ActivityExtraCard, window, cx)
                    })
                    .unwrap_or_default()
            })),
            on_activity_summary: Some(Rc::new(move |summary, cx| {
                let services = services_summary.clone();
                cx.defer(move |cx| {
                    if let Some(nav) = services.get::<ShellNavigatorKey>() {
                        nav.0
                            .emit_event(WorkbenchEvent::ActivitySummaryUpdated { summary }, cx);
                    }
                });
            })),
            enabled_nav_dimensions: Some(Rc::new(move |_| ctrl_dims.enabled_dimensions())),
            render_monthly_report: Some(Rc::new(move |props, activity_callbacks, window, cx| {
                let renderer = services_report.get::<ActivityReportRendererServiceKey>()?;
                Some(renderer.render_report(props, activity_callbacks, window, cx))
            })),
        }
    }

    fn ensure_view(self: &Rc<Self>, window: &mut Window, cx: &mut App) -> Entity<ActivityView> {
        let existing = {
            let mut state = self.state.borrow_mut();
            state.last_active_at = Some(Instant::now());
            state.view.clone()
        };
        if let Some(view) = existing {
            return view;
        }
        let host = self.build_activity_host();
        let prefs = self.current_preferences();
        let cache_dir = self.cache_dir.clone();
        let view = cx.new(|cx| ActivityView::new(prefs, cache_dir, host, window, cx));
        view.update(cx, |view, cx| view.refresh(false, cx));
        let pending_target = {
            let mut state = self.state.borrow_mut();
            state.view = Some(view.clone());
            state.last_active_at = Some(Instant::now());
            state.pending_target.take()
        };
        if let Some(target) = pending_target {
            view.update(cx, |view, cx| {
                view.set_visible(true, cx);
                view.open_target(target, cx);
            });
        }
        view
    }

    pub(crate) fn open_target(
        self: &Rc<Self>,
        target: Option<ActivityLaunchTarget>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.ensure_view(window, cx);
        self.state.borrow_mut().visible = true;
        view.update(cx, |view, cx| {
            view.set_visible(true, cx);
            if let Some(target) = target {
                view.open_target(target, cx);
            } else {
                view.refresh_if_needed(cx);
            }
        });
    }

    pub(crate) fn select_dimension(
        self: &Rc<Self>,
        dimension: ActivityDimension,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.ensure_view(window, cx);
        self.state.borrow_mut().visible = true;
        view.update(cx, |view, cx| {
            view.set_visible(true, cx);
            view.select_dimension(dimension, window, cx);
            view.refresh_if_needed(cx);
        });
    }

    pub(crate) fn request_summary_scan(self: &Rc<Self>, scope: ActivitySummaryScope, cx: &mut App) {
        let Some(backend) = self
            .services
            .get::<HostActivityBackendKey>()
            .and_then(|slot| slot.get())
        else {
            *self.summary_scan_task.borrow_mut() = None;
            return;
        };
        let Some(catalog) = self.services.get::<HostWorkspaceCatalogKey>() else {
            *self.summary_scan_task.borrow_mut() = None;
            return;
        };
        let (raw_open_paths, recent_paths) = catalog.local_repo_sources();
        if raw_open_paths.is_empty() && recent_paths.is_empty() {
            *self.summary_scan_task.borrow_mut() = None;
            return;
        }
        let scope_repo = match scope {
            ActivitySummaryScope::CurrentRepository => catalog.active_local_repo_common_dir(),
            ActivitySummaryScope::AllRepositories => None,
        };
        let host = self
            .services
            .get::<WorkbenchDiffHostKey>()
            .map(|diff_host| diff_host.host());
        let scan_gen = self.summary_scan_gen.get().wrapping_add(1);
        self.summary_scan_gen.set(scan_gen);

        let prefs = self.current_preferences();
        let cache_dir = (!self.cache_dir.as_os_str().is_empty()).then(|| self.cache_dir.clone());
        let cache = self.summary_cache.borrow().clone();
        let cache_slot = Rc::clone(&self.summary_cache);
        let ctrl_weak = Rc::downgrade(self);

        let task = cx.spawn(async move |cx| {
            let bg = cx.background_executor().clone();
            let open_paths = bg
                .spawn(async move {
                    let mut paths = Vec::with_capacity(raw_open_paths.len());
                    for (root, extra_worktree) in raw_open_paths {
                        let normalized = match host.as_ref() {
                            Some(host) => host.normalize_path(&root),
                            None => root,
                        };
                        paths.push(normalized);
                        if let Some(worktree) = extra_worktree {
                            paths.push(worktree);
                        }
                    }
                    paths
                })
                .await;
            let (summary, next_cache, _rescanned) = scan_activity_summary_with_cache_impl(
                backend.as_ref(),
                cache_dir.as_deref(),
                &open_paths,
                &recent_paths,
                scope_repo.as_ref(),
                &prefs,
                &cache,
                Some(&bg),
            )
            .await;
            *cache_slot.borrow_mut() = next_cache;
            cx.update(|cx| {
                let Some(ctrl) = ctrl_weak.upgrade() else {
                    return;
                };
                if ctrl.summary_scan_gen.get() != scan_gen {
                    return;
                }
                if let Some(nav) = ctrl.services.get::<ShellNavigatorKey>() {
                    nav.0
                        .emit_event(WorkbenchEvent::ActivitySummaryUpdated { summary }, cx);
                }
            });
        });
        *self.summary_scan_task.borrow_mut() = Some(task);
    }

    pub(crate) fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.view = None;
        state.header_bar = None;
        state.settings_panel = None;
        state.last_active_at = None;
        state.visible = false;
        state.pending_target = None;
        *self.summary_scan_task.borrow_mut() = None;
        *self.summary_cache.borrow_mut() = ActivityHeaderCache::default();
    }

    pub(crate) fn ensure_view_element(
        self: &Rc<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = self.ensure_view(window, cx);
        div().size_full().child(view).into_any_element()
    }

    pub(crate) fn render_header_parts(
        self: &Rc<Self>,
        hoisted: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<githunk_plugin_api::ViewHeaderParts> {
        if !hoisted {
            let view = self.state.borrow().view.clone();
            if let Some(view) = view {
                view.update(cx, |v, cx| v.set_show_header(true, cx));
            }
            return None;
        }
        let view = self.ensure_view(window, cx);
        view.update(cx, |v, cx| v.set_show_header(false, cx));
        let existing = self.state.borrow().header_bar.clone();
        let header_bar = if let Some(bar) = existing {
            bar
        } else {
            let bar = cx.new(|cx| ActivityHeaderBarView::new(view.clone(), cx));
            self.state.borrow_mut().header_bar = Some(bar.clone());
            bar
        };
        Some(githunk_plugin_api::ViewHeaderParts {
            subtitle: None,
            actions: vec![header_bar.into_any_element()],
        })
    }

    pub(crate) fn set_visible(&self, visible: bool, cx: &mut App) {
        let view = {
            let mut state = self.state.borrow_mut();
            state.visible = visible;
            if visible {
                state.last_active_at = Some(Instant::now());
            }
            state.view.clone()
        };
        if let Some(view) = view {
            if !visible {
                self.state.borrow_mut().last_active_at = Some(Instant::now());
            }
            view.update(cx, |view, cx| view.set_visible(visible, cx));
        }
    }

    pub(crate) fn refresh_if_needed(&self, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_if_needed(cx));
        }
    }

    pub(crate) fn refresh_locale(&self, window: &mut Window, cx: &mut App) {
        let (view, panel) = {
            let state = self.state.borrow();
            (state.view.clone(), state.settings_panel.clone())
        };
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_locale(window, cx));
        }
        if let Some(panel) = panel {
            panel.update(cx, |panel, cx| panel.refresh_locale(window, cx));
        }
    }

    pub(crate) fn clear_view(&self) {
        let mut state = self.state.borrow_mut();
        state.view = None;
        state.header_bar = None;
        state.last_active_at = None;
        state.visible = false;
    }

    pub(crate) fn evict_if_idle(&self, now: Instant, ttl: Duration) -> bool {
        let mut state = self.state.borrow_mut();
        if !state.visible
            && state.view.is_some()
            && state
                .last_active_at
                .is_some_and(|at| now.saturating_duration_since(at) >= ttl)
        {
            state.view = None;
            state.header_bar = None;
            state.last_active_at = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn page_sidebar_collapsed(&self, cx: &App) -> bool {
        let view = self.state.borrow().view.clone();
        view.map(|v| v.read(cx).is_sidebar_collapsed())
            .unwrap_or_else(|| self.current_preferences().sidebar_collapsed)
    }

    pub(crate) fn toggle_page_sidebar(self: &Rc<Self>, window: &mut Window, cx: &mut App) -> bool {
        let collapsed = self.page_sidebar_collapsed(cx);
        let view = self.ensure_view(window, cx);
        view.update(cx, |view, cx| {
            view.set_sidebar_collapsed(!collapsed, window, cx);
        });
        true
    }

    pub(crate) fn reload_preferences(&self, cx: &mut App) {
        let prefs = self.current_preferences();
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.update_preferences(prefs, cx));
        }
    }

    pub(crate) fn clear_caches(&self, cache_dir: &Path, cx: &mut App) {
        if let Err(error) = crate::cache::clear_line_stats_cache(cache_dir) {
            log::warn!(
                "Failed to clear activity cache {}: {error}",
                cache_dir.display()
            );
        }
        *self.summary_cache.borrow_mut() = ActivityHeaderCache::default();
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.clear_caches(cx));
        }
    }
}

pub(crate) struct ActivityControllerHandle(pub(crate) Rc<ActivityRuntimeController>);

impl ActivityControllerService for ActivityControllerHandle {
    fn open_target(&self, target: Option<ActivityLaunchTarget>, window: &mut Window, cx: &mut App) {
        self.0.open_target(target, window, cx);
    }

    fn select_dimension(&self, dimension: ActivityDimension, window: &mut Window, cx: &mut App) {
        self.0.select_dimension(dimension, window, cx);
    }

    fn current_dimension(&self, cx: &App) -> Option<ActivityDimension> {
        let view = self.0.state.borrow().view.clone();
        view.map(|v| v.read(cx).current_dimension())
    }

    fn enabled_dimensions(&self) -> Vec<ActivityDimension> {
        self.0.enabled_dimensions()
    }

    fn has_mounted_view(&self) -> bool {
        self.0.state.borrow().view.is_some()
    }

    fn has_summary_cache(&self) -> bool {
        !self.0.summary_cache.borrow().repos.is_empty()
    }
}

impl ActivitySummaryService for ActivityControllerHandle {
    fn request_summary(&self, scope: ActivitySummaryScope, cx: &mut App) {
        let ctrl = Rc::clone(&self.0);
        cx.defer(move |cx| ctrl.request_summary_scan(scope, cx));
    }
}

impl MailmapPreferenceProvider for ActivityControllerHandle {
    fn use_mailmap(&self) -> bool {
        self.0.current_preferences().use_mailmap
    }
}

impl ActivityMonthlyReportHostService for ActivityControllerHandle {
    fn activate_monthly_report(&self, window: &mut Window, cx: &mut App) {
        self.0
            .select_dimension(ActivityDimension::MonthlyReport, window, cx);
    }

    fn render_monthly_report_page(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        self.0.ensure_view_element(window, cx)
    }

    fn render_monthly_report_header(
        &self,
        hoisted: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<githunk_plugin_api::ViewHeaderParts> {
        self.0.render_header_parts(hoisted, window, cx)
    }
}
