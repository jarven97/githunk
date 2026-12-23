use std::path::PathBuf;

use crate::{ActiveDiffPopover, DiffPopoverMode, ReviewRuntimeService};
use githunk_plugin_api::{DiffLinePosition, DiffOverlayLayer};
use githunk_plugin_review_api::{ReviewComment, ReviewRecord, ReviewVerdict};
use githunk_shell_services::InspectorRuntimeService;
use gpui_kit::component::input::TextareaState;
use gpui_kit::{AnyElement, App, Entity, Window};

use super::{CommentSelection, ReviewController};

/// Plugin-owned runtime service backed by `Entity<ReviewController>`.
pub(crate) struct PluginReviewRuntimeService {
    controller: Entity<ReviewController>,
}

impl PluginReviewRuntimeService {
    pub(crate) fn new(controller: Entity<ReviewController>) -> Self {
        Self { controller }
    }
}

impl ReviewRuntimeService for PluginReviewRuntimeService {
    fn build_diff_overlay(&self, window: &mut Window, cx: &mut App) -> Option<DiffOverlayLayer> {
        self.controller
            .update(cx, |ctrl, cx| ctrl.build_diff_overlay(window, cx))
    }

    fn render_inspector_pane_parts(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(AnyElement, AnyElement)> {
        self.controller
            .update(cx, |ctrl, cx| ctrl.render_inspector_pane_parts(window, cx))
    }

    fn is_panel_collapsed(&self, cx: &App) -> bool {
        self.controller.read(cx).panel_collapsed
    }

    fn toggle_panel_collapsed(&self, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.toggle_panel_collapsed(cx));
    }

    fn active_review_total_files(&self, cx: &App) -> Option<u32> {
        self.controller
            .read(cx)
            .review_context(cx)
            .map(|ctx| ctx.diff.total_files)
    }

    fn comment_input_entity(&self, cx: &App) -> Option<Entity<TextareaState>> {
        self.controller.read(cx).comment_input.clone()
    }

    fn restore_record(&self, record: &ReviewRecord, first_path: Option<PathBuf>, cx: &mut App) {
        let record = record.clone();
        self.controller
            .update(cx, |ctrl, cx| ctrl.restore_record(&record, first_path, cx));
    }

    fn has_active_context(&self, cx: &App) -> bool {
        self.controller.read(cx).review_context(cx).is_some()
    }

    fn annotations_visible(&self, cx: &App) -> bool {
        self.controller.read(cx).annotations_visible
    }

    fn has_active_popover(&self, cx: &App) -> bool {
        self.controller.read(cx).active_popover.is_some()
    }

    fn has_pending_comment(&self, cx: &App) -> bool {
        self.controller.read(cx).pending.is_some()
    }

    fn begin_comment(
        &self,
        path: String,
        side: Option<String>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.controller.update(cx, |ctrl, cx| {
            ctrl.begin_comment(
                CommentSelection {
                    path,
                    side,
                    start_line,
                    end_line,
                },
                window,
                cx,
            );
        });
    }

    fn open_popover(
        &self,
        anchor: DiffLinePosition,
        mode: DiffPopoverMode,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.open_popover(anchor, mode, window, cx));
    }

    fn close_popover(&self, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.close_popover(cx));
    }

    fn save_active_comment(&self, window: &mut Window, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.save_comment(window, cx));
    }

    fn save_review(&self, window: &mut Window, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.save_review(window, cx));
    }

    fn set_verdict(&self, verdict: ReviewVerdict, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.set_verdict(verdict, cx));
    }

    fn delete_comment(&self, id: String, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.delete_comment(id, cx));
    }

    fn toggle_comment_resolved(&self, id: String, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.toggle_comment_resolved(id, cx));
    }

    fn copy_comment_markdown(&self, id: String, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.copy_comment_markdown(id, cx));
    }

    fn copy_review_markdown(&self, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.copy_review_markdown(cx));
    }

    fn open_template_editor(&self, window: &mut Window, cx: &mut App) {
        let (settings, nav) = {
            let ctrl = self.controller.read(cx);
            (ctrl.settings.clone(), ctrl.nav.clone())
        };
        crate::template_editor::open_review_template_editor(settings, nav, window, cx);
    }

    fn open_multi_repo_export_dialog(
        &self,
        workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.controller.update(cx, |ctrl, cx| {
            ctrl.open_multi_repo_export_dialog(workspace_id, window, cx);
        });
    }

    fn active_draft_comments(&self, cx: &App) -> Vec<ReviewComment> {
        let ctrl = self.controller.read(cx);
        let Some(context) = ctrl.review_context(cx) else {
            return Vec::new();
        };
        ctrl.drafts
            .get(&context.key)
            .map(|d| d.comments.clone())
            .unwrap_or_default()
    }

    fn active_popover(&self, cx: &App) -> Option<ActiveDiffPopover> {
        self.controller.read(cx).active_popover.clone()
    }
}

impl InspectorRuntimeService for PluginReviewRuntimeService {
    fn render_inspector_pane_parts(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(AnyElement, AnyElement)> {
        ReviewRuntimeService::render_inspector_pane_parts(self, window, cx)
    }

    fn is_panel_collapsed(&self, cx: &App) -> bool {
        ReviewRuntimeService::is_panel_collapsed(self, cx)
    }

    fn toggle_panel_collapsed(&self, cx: &mut App) {
        ReviewRuntimeService::toggle_panel_collapsed(self, cx);
    }

    fn comment_input_entity(&self, cx: &App) -> Option<Entity<TextareaState>> {
        ReviewRuntimeService::comment_input_entity(self, cx)
    }

    fn open_multi_repo_export_dialog(
        &self,
        workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        ReviewRuntimeService::open_multi_repo_export_dialog(self, workspace_id, window, cx);
    }

    fn on_repo_history_loaded(&self, tab_id: u64, cx: &mut App) {
        self.controller
            .update(cx, |ctrl, cx| ctrl.on_repo_history_loaded(tab_id, cx));
    }
}
