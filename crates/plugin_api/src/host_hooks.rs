use gpui_kit::{App, Window};

use crate::{
    CodeMenuContext, CodeViewExtensionServiceKey, CommandServiceKey, CommandSpec, DiffOverlayLayer,
    PluginHost, PluginReadContext, PluginStatus, UiItemContribution, ViewContribution, ViewSlot,
};

impl PluginHost {
    /// Returns all views registered for `slot` whose owning plugin is eligible
    /// (static views on `Mounted | Active`, runtime views on `Active`)
    /// and whose [`ViewContribution::is_visible`] predicate (if any) returns `true`.
    pub fn visible_views_for_slot(
        &self,
        slot: ViewSlot,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<ViewContribution> {
        self.views
            .iter()
            .filter(|v| {
                if v.slot != slot || !self.is_view_eligible(v) {
                    return false;
                }
                let Some(is_visible) = &v.is_visible else {
                    return true;
                };
                let scoped_ctx = ctx.with_settings(self.settings_store.read_view(v.plugin_id));
                Self::run_isolated(v.plugin_id, "view.is_visible", || is_visible(&scoped_ctx))
                    .unwrap_or(false)
            })
            .cloned()
            .collect()
    }

    /// Collects live query-matched commands across all callable
    /// [`crate::CommandProvider`]s in [`crate::CommandRegistry`].
    pub fn collect_query_commands(
        &self,
        query: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<CommandSpec> {
        self.services()
            .get::<CommandServiceKey>()
            .map(|reg| {
                reg.collect_query_commands(query, ctx, &self.settings_store, |owner, is_runtime| {
                    let Some(entry) = self.entries.iter().find(|e| e.plugin.id() == owner) else {
                        return true;
                    };
                    if !is_runtime {
                        return !matches!(
                            entry.status,
                            PluginStatus::Failed(_) | PluginStatus::Unmounted
                        );
                    }
                    Self::is_entry_callable(&entry.status)
                })
            })
            .unwrap_or_default()
    }

    /// Collects code-surface context menu items across all registered
    /// [`crate::CodeViewExtension`]s.
    pub fn collect_code_menu_items(
        &self,
        menu: &CodeMenuContext,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<UiItemContribution> {
        self.services()
            .get::<CodeViewExtensionServiceKey>()
            .map(|reg| reg.collect_context_menu_items(menu, ctx, &self.settings_store))
            .unwrap_or_default()
    }

    /// Returns `true` if any registered [`crate::CodeViewExtension`] currently
    /// blocks keyboard code-cursor navigation (e.g. an open inline diff popover).
    pub fn blocks_code_cursor_navigation(&self, cx: &App) -> bool {
        self.services()
            .get::<CodeViewExtensionServiceKey>()
            .is_some_and(|reg| reg.blocks_code_cursor_navigation(cx))
    }

    /// Dismisses any active inline overlay owned by a registered
    /// [`crate::CodeViewExtension`]. Returns `true` if handled.
    pub fn dismiss_plugin_overlay(&self, cx: &mut App) -> bool {
        self.services()
            .get::<CodeViewExtensionServiceKey>()
            .is_some_and(|reg| reg.dismiss_overlay(cx))
    }

    /// Collects and merges [`DiffOverlayLayer`] contributions across all
    /// registered [`crate::CodeViewExtension`]s for the active Diff or Blame view.
    pub fn collect_diff_overlay(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<DiffOverlayLayer> {
        self.services()
            .get::<CodeViewExtensionServiceKey>()
            .and_then(|reg| reg.collect_diff_overlay(window, cx))
    }
}
