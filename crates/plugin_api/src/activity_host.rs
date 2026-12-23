//! Runtime contract allowing `githunk-workbench` to host the Activity page,
//! navigation rail, disk cache management, and background summary scans
//! without depending on `githunk-activity`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use githunk_backend::AsyncActivityBackend;
use githunk_core::{ActivityPreferences, DiskCacheSummary};
use gpui_kit::{AnyElement, App, Window};
use web_time::Instant;

use crate::{
    ActivityReportHostCallbacks, ActivityReportProps, ActivitySummarySnapshot, ServiceKey,
};

pub const ACTIVITY_PLUGIN_ID: &str = "activity";
pub const ACTIVITY_ALL_REPOS_VIEW_ID: &str = "activity.all_repos";
pub const ACTIVITY_AUTHOR_VIEW_ID: &str = "activity.author";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivityDimension {
    #[default]
    AllRepositories,
    Repository,
    Author,
    MonthlyReport,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActivityLaunchTarget {
    AllRepositories,
    Repository(PathBuf),
    Author { email: String, name: String },
    MonthlyReport { year: i32, month: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityRepoSnapshotInput {
    pub open_paths: Vec<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
}

pub type ActivityHostRepoSourcesFn = Rc<dyn Fn(&App) -> ActivityRepoSnapshotInput>;
pub type ActivityHostAsyncBackendFn = Rc<dyn Fn(&App) -> Option<Rc<dyn AsyncActivityBackend>>>;
pub type ActivityHostWindowActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ActivityHostOpenRepoFn = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type ActivityHostRevealCommitFn = Rc<dyn Fn(PathBuf, [u8; 20], &mut Window, &mut App)>;
pub type ActivityHostFilterAuthorFn = Rc<dyn Fn(PathBuf, Vec<String>, &mut Window, &mut App)>;
pub type ActivityHostCreateAliasFn = Rc<dyn Fn(String, Vec<String>, &mut Window, &mut App)>;
pub type ActivityHostUpdatePrefsFn = Rc<dyn Fn(ActivityPreferences, &mut Window, &mut App)>;
pub type ActivityHostExportFileFn = Rc<dyn Fn(String, Vec<u8>, &mut Window, &mut App)>;
pub type ActivityHostPreviewMdFn = Rc<dyn Fn(String, String, String, &mut Window, &mut App)>;
pub type ActivityHostNotifyToastFn = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub type ActivityHostExtraCardFn = Rc<dyn Fn(&mut Window, &mut App) -> Option<AnyElement>>;
pub type ActivityHostSelectDimensionFn = Rc<dyn Fn(ActivityDimension, &mut Window, &mut App)>;
pub type ActivityHostSummaryFn = Rc<dyn Fn(ActivitySummarySnapshot, &mut App)>;
pub type ActivityHostEnabledDimsFn = Rc<dyn Fn(&App) -> Vec<ActivityDimension>>;
pub type ActivityHostRenderReportFn = Rc<
    dyn Fn(
        ActivityReportProps<'_>,
        ActivityReportHostCallbacks,
        &mut Window,
        &mut App,
    ) -> Option<AnyElement>,
>;

#[derive(Clone)]
pub struct ActivityHostBridge {
    pub repo_sources: ActivityHostRepoSourcesFn,
    pub async_activity_backend: Option<ActivityHostAsyncBackendFn>,
    pub on_open_hub: ActivityHostWindowActionFn,
    pub on_open_repo: ActivityHostOpenRepoFn,
    pub on_reveal_commit: ActivityHostRevealCommitFn,
    pub on_filter_author_in_repo: ActivityHostFilterAuthorFn,
    pub on_open_alias_settings: ActivityHostWindowActionFn,
    pub on_create_alias_group: ActivityHostCreateAliasFn,
    pub on_update_preferences: ActivityHostUpdatePrefsFn,
    pub on_export_file: ActivityHostExportFileFn,
    pub on_preview_markdown: ActivityHostPreviewMdFn,
    pub on_notify_toast: ActivityHostNotifyToastFn,
    pub extra_card_renderers: Vec<ActivityHostExtraCardFn>,
    pub on_activity_summary: Option<ActivityHostSummaryFn>,
    pub enabled_nav_dimensions: Option<ActivityHostEnabledDimsFn>,
    pub render_monthly_report: Option<ActivityHostRenderReportFn>,
}

/// Service provided by `ActivityPlugin` when active.
pub trait ActivityRuntimeService: 'static {
    fn is_configured(&self) -> bool;
    fn configure_host(
        &self,
        cache_dir: PathBuf,
        prefs: ActivityPreferences,
        bridge: ActivityHostBridge,
    );
    fn update_preferences(&self, prefs: ActivityPreferences, cx: &mut App);
    fn ensure_view_element(&self, window: &mut Window, cx: &mut App) -> AnyElement;
    fn open_target(&self, target: Option<ActivityLaunchTarget>, window: &mut Window, cx: &mut App);
    fn select_dimension(&self, dimension: ActivityDimension, window: &mut Window, cx: &mut App);
    fn set_visible(&self, visible: bool, cx: &mut App);
    fn is_sidebar_collapsed(&self, cx: &App) -> Option<bool>;
    fn set_sidebar_collapsed(&self, collapsed: bool, window: &mut Window, cx: &mut App);
    fn refresh_if_needed(&self, cx: &mut App);
    fn refresh_locale(&self, window: &mut Window, cx: &mut App);
    fn invalidate_repo(&self, common_dir: &Path, is_visible: bool, cx: &mut App);
    fn notify_data_invalidated(&self, cx: &mut App);
    fn clear_caches(&self, cache_dir: &Path, cx: &mut App);
    fn clear_view(&self);
    fn evict_if_idle(&self, now: Instant, ttl: Duration) -> bool;
    fn has_mounted_view(&self) -> bool;
    fn has_summary_cache(&self) -> bool;
    fn current_dimension(&self, cx: &App) -> Option<ActivityDimension>;
    fn on_report_plugin_state_changed(
        &self,
        enabled: bool,
        activity_enabled: bool,
        cx: &mut App,
    ) -> bool;
    fn render_navigation_rail(
        &self,
        active_dimension: ActivityDimension,
        enabled_dimensions: &[ActivityDimension],
        on_select: ActivityHostSelectDimensionFn,
        cx: &App,
    ) -> AnyElement;
    fn disk_cache_summary(&self, cache_dir: &Path) -> DiskCacheSummary;
    fn disk_cache_summary_fn(&self) -> fn(&Path) -> DiskCacheSummary;
    fn clear_disk_cache(&self, cache_dir: &Path) -> std::io::Result<usize>;
    #[allow(clippy::too_many_arguments)]
    fn request_summary_scan(
        &self,
        backend: Rc<dyn AsyncActivityBackend>,
        cache_dir: Option<PathBuf>,
        resolve_open_paths: Box<dyn FnOnce() -> Vec<PathBuf> + Send>,
        recent_paths: Vec<PathBuf>,
        scope_repo: Option<PathBuf>,
        prefs: ActivityPreferences,
        debounce: Option<Duration>,
        on_done: ActivityHostSummaryFn,
        cx: &mut App,
    ) -> gpui_kit::Task<()>;
}

pub struct ActivityRuntimeServiceKey;

impl ServiceKey for ActivityRuntimeServiceKey {
    type Service = dyn ActivityRuntimeService;
}
