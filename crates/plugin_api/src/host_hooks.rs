use std::rc::Rc;

use gpui_kit::{App, Window};

use crate::{
    CommandSpec, DiffOverlayLayer, PluginCloseGuardReport, PluginCloseGuardScope, PluginHost,
    PluginReadContext, PluginStatus, ViewContribution, ViewSlot, WorkbenchPlugin,
};

impl PluginHost {
    /// Returns all views registered for `slot` whose owning plugin reports
    /// [`WorkbenchPlugin::is_view_visible`] as `true` for `ctx`.
    pub fn visible_views_for_slot(
        &self,
        slot: ViewSlot,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<ViewContribution> {
        self.views
            .iter()
            .filter(|v| {
                if v.slot != slot {
                    return false;
                }
                let Some(entry) = self.entries.iter().find(|e| e.plugin.id() == v.plugin_id) else {
                    return true;
                };
                if !Self::is_entry_callable(&entry.status) {
                    return false;
                }
                let scoped_ctx = ctx.with_settings(self.settings_store.read_view(v.plugin_id));
                entry.plugin.is_view_visible(v.id, &scoped_ctx)
            })
            .cloned()
            .collect()
    }

    /// Collects dynamic query-matched commands across all callable plugins for
    /// the current Command Palette query string.
    pub fn collect_query_commands(
        &self,
        query: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<CommandSpec> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.query_commands(query, &scoped_ctx));
        }
        out
    }

    /// Synchronizes window-bound plugin UI state once per workbench render frame.
    pub fn sync_render_frame(&self, window: &mut Window, cx: &mut App) {
        let active: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active {
            plugin.sync_render_frame(window, cx);
        }
    }

    /// Returns `true` if any active plugin currently blocks keyboard code-cursor
    /// navigation (e.g. an open inline diff popover).
    pub fn blocks_code_cursor_navigation(&self, cx: &App) -> bool {
        self.entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .any(|e| e.plugin.blocks_code_cursor_navigation(cx))
    }

    /// Dismisses any active inline overlay owned by an active plugin.
    /// Returns `true` if a plugin handled and consumed the dismissal.
    pub fn dismiss_plugin_overlay(&self, cx: &mut App) -> bool {
        let active: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active {
            if plugin.dismiss_overlay(cx) {
                return true;
            }
        }
        false
    }

    /// Aggregates unsaved draft/item counts across all active plugins for the
    /// given tab-close scope.
    pub fn check_close_guard(
        &self,
        scope: &PluginCloseGuardScope,
        cx: &App,
    ) -> PluginCloseGuardReport {
        let mut total = PluginCloseGuardReport::default();
        for entry in &self.entries {
            if entry.status != PluginStatus::Active {
                continue;
            }
            let report = entry.plugin.check_close_guard(scope, cx);
            total.unsaved_draft_count += report.unsaved_draft_count;
            total.unsaved_item_count += report.unsaved_item_count;
        }
        total
    }

    /// Notifies all active plugins that the user confirmed discarding unsaved
    /// drafts for the closed tabs in `scope`.
    pub fn notify_close_guard_discarded(&self, scope: &PluginCloseGuardScope, cx: &mut App) {
        let active: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active {
            plugin.on_close_guard_discarded(scope, cx);
        }
    }

    /// Collects and merges [`DiffOverlayLayer`] contributions from all active
    /// plugins for the currently active Diff or Blame view.
    pub fn collect_diff_overlay(&self, cx: &mut App) -> Option<DiffOverlayLayer> {
        let active: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        let layers: Vec<DiffOverlayLayer> = active
            .into_iter()
            .filter_map(|plugin| plugin.diff_overlay(cx))
            .collect();
        DiffOverlayLayer::merge(layers)
    }
}
