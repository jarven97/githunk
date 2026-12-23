use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use githunk_backend::{AsyncActivityBackend, NoopActivityBackend};
use githunk_core::{ActivityPreferences, DiskCacheSummary};
use githunk_plugin_api::{
    ActivityDimension, ActivityHostBridge, ActivityLaunchTarget, ActivityRuntimeService,
    ActivitySummarySnapshot,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement as _, ParentElement as _, Styled as _,
    Window, div,
};
use web_time::Instant;

use crate::summary_cache::{ActivityHeaderCache, scan_activity_summary_with_cache_impl};
use crate::{ActivityHost, ActivityLabels, ActivityView, render_navigation_rail};

struct ConfiguredHost {
    cache_dir: PathBuf,
    prefs: ActivityPreferences,
    bridge: ActivityHostBridge,
}

#[derive(Default)]
struct ActivityRuntimeState {
    configured: Option<ConfiguredHost>,
    view: Option<Entity<ActivityView>>,
    last_active_at: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct ActivityRuntimeController {
    state: RefCell<ActivityRuntimeState>,
    summary_cache: Rc<RefCell<ActivityHeaderCache>>,
}

impl ActivityRuntimeController {
    fn build_activity_host(bridge: &ActivityHostBridge) -> ActivityHost {
        ActivityHost {
            repo_sources: Rc::clone(&bridge.repo_sources),
            activity_backend: Rc::new(|_| Arc::new(NoopActivityBackend)),
            async_activity_backend: bridge.async_activity_backend.clone(),
            on_open_hub: Rc::clone(&bridge.on_open_hub),
            on_open_repo: Rc::clone(&bridge.on_open_repo),
            on_reveal_commit: Rc::clone(&bridge.on_reveal_commit),
            on_filter_author_in_repo: Rc::clone(&bridge.on_filter_author_in_repo),
            on_open_alias_settings: Rc::clone(&bridge.on_open_alias_settings),
            on_create_alias_group: Rc::clone(&bridge.on_create_alias_group),
            on_update_preferences: Rc::clone(&bridge.on_update_preferences),
            on_export_file: Rc::clone(&bridge.on_export_file),
            on_preview_markdown: Rc::clone(&bridge.on_preview_markdown),
            on_notify_toast: Rc::clone(&bridge.on_notify_toast),
            extra_card_renderers: bridge.extra_card_renderers.clone(),
            on_activity_summary: bridge.on_activity_summary.clone(),
            enabled_nav_dimensions: bridge.enabled_nav_dimensions.clone(),
            render_monthly_report: bridge.render_monthly_report.clone(),
        }
    }

    fn ensure_view(&self, window: &mut Window, cx: &mut App) -> Option<Entity<ActivityView>> {
        let existing = {
            let mut state = self.state.borrow_mut();
            state.last_active_at = Some(Instant::now());
            state.view.clone()
        };
        if let Some(view) = existing {
            return Some(view);
        }
        let (prefs, cache_dir, host) = {
            let state = self.state.borrow();
            let cfg = state.configured.as_ref()?;
            (
                cfg.prefs.clone(),
                cfg.cache_dir.clone(),
                Self::build_activity_host(&cfg.bridge),
            )
        };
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
        state.last_active_at = None;
        *self.summary_cache.borrow_mut() = ActivityHeaderCache::default();
    }
}

impl ActivityRuntimeService for ActivityRuntimeController {
    fn is_configured(&self) -> bool {
        self.state.borrow().configured.is_some()
    }

    fn configure_host(
        &self,
        cache_dir: PathBuf,
        prefs: ActivityPreferences,
        bridge: ActivityHostBridge,
    ) {
        self.state.borrow_mut().configured = Some(ConfiguredHost {
            cache_dir,
            prefs,
            bridge,
        });
    }

    fn update_preferences(&self, prefs: ActivityPreferences, cx: &mut App) {
        let view = {
            let mut state = self.state.borrow_mut();
            if let Some(cfg) = state.configured.as_mut() {
                cfg.prefs = prefs.clone();
            }
            state.view.clone()
        };
        if let Some(view) = view {
            view.update(cx, |view, cx| view.update_preferences(prefs, cx));
        }
    }

    fn ensure_view_element(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        match self.ensure_view(window, cx) {
            Some(view) => div().size_full().child(view).into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }

    fn open_target(&self, target: Option<ActivityLaunchTarget>, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.ensure_view(window, cx) {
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
        if let Some(view) = self.ensure_view(window, cx) {
            view.update(cx, |view, cx| {
                view.set_visible(true, cx);
                view.select_dimension(dimension, window, cx);
                view.refresh_if_needed(cx);
            });
        }
    }

    fn set_visible(&self, visible: bool, cx: &mut App) {
        let view = {
            let mut state = self.state.borrow_mut();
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

    fn is_sidebar_collapsed(&self, cx: &App) -> Option<bool> {
        let view = self.state.borrow().view.clone();
        view.map(|v| v.read(cx).is_sidebar_collapsed())
    }

    fn set_sidebar_collapsed(&self, collapsed: bool, window: &mut Window, cx: &mut App) {
        if let Some(view) = self.ensure_view(window, cx) {
            view.update(cx, |view, cx| {
                view.set_sidebar_collapsed(collapsed, window, cx);
            });
        }
    }

    fn refresh_if_needed(&self, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_if_needed(cx));
        }
    }

    fn refresh_locale(&self, window: &mut Window, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.refresh_locale(window, cx));
        }
    }

    fn invalidate_repo(&self, common_dir: &Path, is_visible: bool, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            if is_visible {
                view.update(cx, |view, cx| view.invalidate_repo(common_dir, cx));
            } else {
                view.update(cx, |view, _| view.mark_repo_dirty(common_dir));
            }
        }
    }

    fn notify_data_invalidated(&self, cx: &mut App) {
        let view = self.state.borrow().view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.notify_data_invalidated(cx));
        }
    }

    fn clear_caches(&self, cache_dir: &Path, cx: &mut App) {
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

    fn clear_view(&self) {
        let mut state = self.state.borrow_mut();
        state.view = None;
        state.last_active_at = None;
    }

    fn evict_if_idle(&self, now: Instant, ttl: Duration) -> bool {
        let mut state = self.state.borrow_mut();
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
        self.state.borrow().view.is_some()
    }

    fn has_summary_cache(&self) -> bool {
        !self.summary_cache.borrow().repos.is_empty()
    }

    fn current_dimension(&self, cx: &App) -> Option<ActivityDimension> {
        let view = self.state.borrow().view.clone();
        view.map(|v| v.read(cx).current_dimension())
    }

    fn on_report_plugin_state_changed(
        &self,
        enabled: bool,
        activity_enabled: bool,
        cx: &mut App,
    ) -> bool {
        let view = self.state.borrow().view.clone();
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
        prefs: ActivityPreferences,
        debounce: Option<Duration>,
        on_done: Rc<dyn Fn(ActivitySummarySnapshot, &mut App)>,
        cx: &mut App,
    ) -> gpui_kit::Task<()> {
        let cache = self.summary_cache.borrow().clone();
        let cache_slot = Rc::clone(&self.summary_cache);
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
