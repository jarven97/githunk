use std::rc::Rc;

use gpui_kit::{App, Window};

use crate::{
    PluginCloseGuardReport, PluginCloseGuardScope, PluginHost, PluginStatus, WorkbenchPlugin,
};

impl PluginHost {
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
}
