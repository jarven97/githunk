//! Generic inspector/overlay runtime contract allowing `githunk-workbench`
//! to render plugin inspector sections, comment inputs, and export dialogs
//! without depending on `githunk-plugin-review-api`.

use githunk_plugin_api::ServiceKey;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyElement, App, Entity, Window};

/// Service implemented by inspector/review plugins (such as `ReviewPlugin`).
pub trait InspectorRuntimeService: 'static {
    fn render_inspector_pane_parts(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(AnyElement, AnyElement)>;

    fn is_panel_collapsed(&self, cx: &App) -> bool;

    fn toggle_panel_collapsed(&self, cx: &mut App);

    fn comment_input_entity(&self, cx: &App) -> Option<Entity<TextareaState>>;

    fn open_multi_repo_export_dialog(
        &self,
        workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    );

    fn on_repo_history_loaded(&self, tab_id: u64, cx: &mut App);
}

pub struct InspectorRuntimeServiceKey;

impl ServiceKey for InspectorRuntimeServiceKey {
    type Service = dyn InspectorRuntimeService;
}
