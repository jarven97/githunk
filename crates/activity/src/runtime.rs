use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use githunk_backend::{AsyncActivityBackend, NoopActivityBackend};
use githunk_core::{ActivityPreferences, AuthorAliasGroupConfig, DiskCacheSummary};
use githunk_plugin_api::{
    ActivitySummarySnapshot, PluginSettingsScope, ServiceRegistryView, ShellNavigatorKey,
};
use githunk_shell_services::{
    ACTIVITY_PLUGIN_ID, ActivityDimension, ActivityHostBridge, ActivityLaunchTarget,
    ActivityRuntimeService,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement as _, ParentElement as _, Styled as _,
    Window, div,
};
use web_time::Instant;

use crate::settings::{
    load_activity_preferences, new_alias_group_id, normalize_alias_groups,
    save_activity_preferences, save_author_alias_groups,
};
use crate::settings_view::ActivitySettingsPanelView;
use crate::summary_cache::{ActivityHeaderCache, scan_activity_summary_with_cache_impl};
use crate::{ActivityHost, ActivityLabels, ActivityView, render_navigation_rail};

struct ConfiguredHost {
    cache_dir: PathBuf,
    bridge: ActivityHostBridge,
}

#[derive(Default)]
struct ActivityRuntimeState {
    configured: Option<ConfiguredHost>,
    view: Option<Entity<ActivityView>>,
    settings_panel: Option<Entity<ActivitySettingsPanelView>>,
    last_active_at: Option<Instant>,
}

pub(crate) struct ActivityRuntimeController {
    settings: PluginSettingsScope,
    services: ServiceRegistryView,
    state: RefCell<ActivityRuntimeState>,
    summary_cache: Rc<RefCell<ActivityHeaderCache>>,
}

impl ActivityRuntimeController {
    pub(crate) fn new(settings: PluginSettingsScope, services: ServiceRegistryView) -> Self {
        Self {
            settings,
            services,
            state: RefCell::new(ActivityRuntimeState::default()),
            summary_cache: Rc::new(RefCell::new(ActivityHeaderCache::default())),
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
        let cache_dir = self
            .state
            .borrow()
            .configured
            .as_ref()
            .map(|c| c.cache_dir.clone())
            .unwrap_or_else(Self::fallback_cache_dir);
        crate::cache::line_stats_cache_summary(&cache_dir)
    }

    pub(crate) fn clear_configured_caches(&self, cx: &mut App) {
        let cache_dir = self
            .state
            .borrow()
            .configured
            .as_ref()
            .map(|c| c.cache_dir.clone())
            .unwrap_or_else(Self::fallback_cache_dir);
        self.clear_caches(&cache_dir, cx);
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

    fn build_activity_host(self: &Rc<Self>, bridge: &ActivityHostBridge) -> ActivityHost {
        let ctrl_open = Rc::clone(self);
        let ctrl_create = Rc::clone(self);
        let ctrl_update = Rc::clone(self);
        ActivityHost {
            repo_sources: Rc::clone(&bridge.repo_sources),
            activity_backend: Rc::new(|_| Arc::new(NoopActivityBackend)),
            async_activity_backend: bridge.async_activity_backend.clone(),
            on_open_hub: Rc::clone(&bridge.on_open_hub),
            on_open_repo: Rc::clone(&bridge.on_open_repo),
            on_reveal_commit: Rc::clone(&bridge.on_reveal_commit),
            on_filter_author_in_repo: Rc::clone(&bridge.on_filter_author_in_repo),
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
            on_export_file: Rc::clone(&bridge.on_export_file),
            on_preview_markdown: Rc::clone(&bridge.on_preview_markdown),
            on_notify_toast: Rc::clone(&bridge.on_notify_toast),
            extra_card_renderers: bridge.extra_card_renderers.clone(),
            on_activity_summary: bridge.on_activity_summary.clone(),
            enabled_nav_dimensions: bridge.enabled_nav_dimensions.clone(),
            render_monthly_report: bridge.render_monthly_report.clone(),
        }
    }

    fn ensure_view(
        self: &Rc<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<ActivityView>> {
        let existing = {
            let mut state = self.state.borrow_mut();
            state.last_active_at = Some(Instant::now());
            state.view.clone()
        };
        if let Some(view) = existing {
            return Some(view);
        }
        let (cache_dir, host) = {
            let state = self.state.borrow();
            let cfg = state.configured.as_ref()?;
            (cfg.cache_dir.clone(), self.build_activity_host(&cfg.bridge))
        };
        let prefs = self.current_preferences();
        let view = cx.new(|cx| ActivityView::new(prefs, cache_dir, host, window, cx));
        view.update(cx, |view, cx| view.refresh(false, cx));
        let mut state = self.state.borrow_mut();
        state.view = Some(view.clone());
        state.last_active_at = Some(Instant::now());
        Some(view)
    }

    pub(crate) fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.view = None;
        state.settings_panel = None;
        state.last_active_at = None;
        *self.summary_cache.borrow_mut() = ActivityHeaderCache::default();
    }
}

pub(crate) struct ActivityRuntimeHandle(pub(crate) Rc<ActivityRuntimeController>);

impl ActivityRuntimeService for ActivityRuntimeHandle {
    fn is_configured(&self) -> bool {
        self.0.state.borrow().configured.is_some()
    }

    fn configure_host(&self, cache_dir: PathBuf, bridge: ActivityHostBridge) {
        self.0.state.borrow_mut().configured = Some(ConfiguredHost { cache_dir, bridge });
    }

    fn reload_preferences(&self, cx: &mut App) {
        let prefs = self.0.current_preferences();
        let view = self.0.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.update_preferences(prefs, cx));
        }
    }

    fn ensure_view_element(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        match self.0.ensure_view(window, cx) {
            Some(view) => div().size_full().child(view).into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }

    fn open_target(&self, target: Option<ActivityLaunchTarget>, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.0.ensure_view(window, cx) {
            view.update(cx, |view, cx| {
                view.set_visible(true, cx);
                if let Some(target) = target {
                    view.open_target(target, cx);
                } else {
                    view.refresh_if_needed(cx);
                }
            });
        }
    }

    fn select_dimension(&self, dimension: ActivityDimension, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.0.ensure_view(window, cx) {
            view.update(cx, |view, cx| {
                view.set_visible(true, cx);
                view.select_dimension(dimension, window, cx);
                view.refresh_if_needed(cx);
            });
        }
    }

    fn set_visible(&self, visible: bool, cx: &mut App) {
        let view = {
            let mut state = self.0.state.borrow_mut();
            if visible {
                state.last_active_at = Some(Instant::now());
            }
            state.view.clone()
        };
        if let Some(view) = view {
            if !visible {
                self.0.state.borrow_mut().last_active_at = Some(Instant::now());
            }
            view.update(cx, |view, cx| view.set_visible(visible, cx));
        }
    }

    fn is_sidebar_collapsed(&self, cx: &App) -> Option<bool> {
        let view = self.0.state.borrow().view.clone();
        view.map(|v| v.read(cx).is_sidebar_collapsed())
    }

    fn stored_sidebar_collapsed(&self) -> bool {
        self.0.current_preferences().sidebar_collapsed
    }

    fn use_mailmap(&self) -> bool {
        self.0.current_preferences().use_mailmap
    }

    fn set_sidebar_collapsed(&self, collapsed: bool, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.0.ensure_view(window, cx) {
            view.update(cx, |view, cx| {
                view.set_sidebar_collapsed(collapsed, window, cx);
            });
        }
    }

    fn refresh_if_needed(&self, cx: &mut App) {
        let view = self.0.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_if_needed(cx));
        }
    }

    fn refresh_locale(&self, window: &mut Window, cx: &mut App) {
        let (view, panel) = {
            let state = self.0.state.borrow();
            (state.view.clone(), state.settings_panel.clone())
        };
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_locale(window, cx));
        }
        if let Some(panel) = panel {
            panel.update(cx, |panel, cx| panel.refresh_locale(window, cx));
        }
    }

    fn invalidate_repo(&self, common_dir: &Path, is_visible: bool, cx: &mut App) {
        let view = self.0.state.borrow().view.clone();
        if let Some(view) = view {
            if is_visible {
                view.update(cx, |view, cx| view.invalidate_repo(common_dir, cx));
            } else {
                view.update(cx, |view, _| view.mark_repo_dirty(common_dir));
            }
        }
    }

    fn notify_data_invalidated(&self, cx: &mut App) {
        let view = self.0.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.notify_data_invalidated(cx));
        }
    }

    fn clear_caches(&self, cache_dir: &Path, cx: &mut App) {
        self.0.clear_caches(cache_dir, cx);
    }

    fn clear_view(&self) {
        let mut state = self.0.state.borrow_mut();
        state.view = None;
        state.last_active_at = None;
    }

    fn evict_if_idle(&self, now: Instant, ttl: Duration) -> bool {
        let mut state = self.0.state.borrow_mut();
        if state.view.is_some()
            && state
                .last_active_at
                .is_some_and(|at| now.saturating_duration_since(at) >= ttl)
        {
            state.view = None;
            state.last_active_at = None;
            true
        } else {
            false
        }
    }

    fn has_mounted_view(&self) -> bool {
        self.0.state.borrow().view.is_some()
    }

    fn has_summary_cache(&self) -> bool {
        !self.0.summary_cache.borrow().repos.is_empty()
    }

    fn current_dimension(&self, cx: &App) -> Option<ActivityDimension> {
        let view = self.0.state.borrow().view.clone();
        view.map(|v| v.read(cx).current_dimension())
    }

    fn dimension_for_navigation_view_id(&self, view_id: &str) -> Option<ActivityDimension> {
        match view_id {
            crate::ACTIVITY_ALL_REPOS_VIEW_ID => Some(ActivityDimension::AllRepositories),
            crate::ACTIVITY_AUTHOR_VIEW_ID => Some(ActivityDimension::Author),
            _ => None,
        }
    }

    fn on_report_plugin_state_changed(
        &self,
        enabled: bool,
        activity_enabled: bool,
        cx: &mut App,
    ) -> bool {
        let view = self.0.state.borrow().view.clone();
        if let Some(view) = view {
            let was_report = view.read(cx).current_dimension() == ActivityDimension::MonthlyReport;
            view.update(cx, |view, cx| {
                view.on_review_plugin_state_changed(enabled, cx);
            });
            !enabled && was_report && !activity_enabled
        } else {
            false
        }
    }

    fn render_navigation_rail(
        &self,
        active_dimension: ActivityDimension,
        enabled_dimensions: &[ActivityDimension],
        on_select: Rc<dyn Fn(ActivityDimension, &mut Window, &mut App)>,
        cx: &App,
    ) -> AnyElement {
        let labels = ActivityLabels::localized();
        render_navigation_rail(
            true,
            active_dimension,
            enabled_dimensions,
            false,
            &labels,
            Rc::new(|_, _| {}),
            on_select,
            cx,
        )
    }

    fn disk_cache_summary(&self, cache_dir: &Path) -> DiskCacheSummary {
        crate::cache::line_stats_cache_summary(cache_dir)
    }

    fn disk_cache_summary_fn(&self) -> fn(&Path) -> DiskCacheSummary {
        crate::cache::line_stats_cache_summary
    }

    fn clear_disk_cache(&self, cache_dir: &Path) -> std::io::Result<usize> {
        crate::cache::clear_line_stats_cache(cache_dir)
    }

    fn request_summary_scan(
        &self,
        backend: Rc<dyn AsyncActivityBackend>,
        cache_dir: Option<PathBuf>,
        resolve_open_paths: Box<dyn FnOnce() -> Vec<PathBuf> + Send>,
        recent_paths: Vec<PathBuf>,
        scope_repo: Option<PathBuf>,
        debounce: Option<Duration>,
        on_done: Rc<dyn Fn(ActivitySummarySnapshot, &mut App)>,
        cx: &mut App,
    ) -> gpui_kit::Task<()> {
        let prefs = self.0.current_preferences();
        let cache = self.0.summary_cache.borrow().clone();
        let cache_slot = Rc::clone(&self.0.summary_cache);
        cx.spawn(async move |cx| {
            let bg = cx.background_executor().clone();
            if let Some(delay) = debounce {
                bg.timer(delay).await;
            }
            let open_paths = bg.spawn(async move { resolve_open_paths() }).await;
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
            cx.update(|cx| on_done(summary, cx));
        })
    }
}

impl ActivityRuntimeController {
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
