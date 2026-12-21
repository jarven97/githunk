use gpui_kit::{App, Window};
use std::collections::HashMap;
use std::rc::Rc;

use super::PluginHost;
use crate::*;

impl PluginHost {
    /// Broadcasts a [`WorkbenchEvent`] to all active plugins and records it in
    /// the [`EventBus`].
    pub fn emit_event(&mut self, event: WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        // Lazily activate OnOriginKind plugins when a matching repo opens.
        if let WorkbenchEvent::RepoOpened { ref origin, .. } = event {
            let kind = origin.kind_id();
            let to_activate: Vec<&'static str> = self
                .entries
                .iter()
                .filter(|e| {
                    e.status == PluginStatus::Mounted
                        && e.manifest.activation == ActivationPolicy::OnOriginKind(kind)
                        && !self.disabled_plugins.contains(e.plugin.id())
                        && e.plugin
                            .should_activate(&self.settings_store.read_view(e.plugin.id()))
                })
                .map(|e| e.plugin.id())
                .collect();
            for id in to_activate {
                let _ = self.activate_plugin_internal(id, cx);
            }
        }

        self.event_bus.record(event.clone());
        let active_plugins: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active_plugins {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            plugin.on_event(&event, &scoped_ctx, cx);
        }
    }

    /// Collects static + dynamic commands across all callable (non-failed,
    /// non-unmounted, non-disabled) plugins in O(N).
    pub fn collect_commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let mut out: Vec<CommandSpec> = self.command_bus.all().to_vec();
        let mut index_by_id: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.id.clone(), idx))
            .collect();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            for cmd in entry.plugin.commands(&scoped_ctx) {
                if let Some(&idx) = index_by_id.get(&cmd.id) {
                    out[idx] = cmd;
                } else {
                    let idx = out.len();
                    index_by_id.insert(cmd.id.clone(), idx);
                    out.push(cmd);
                }
            }
        }
        out
    }

    /// Collects UI action items for a [`UiSlot`].
    pub fn collect_ui_items(
        &self,
        slot: UiSlot,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<UiItemContribution> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.ui_items(slot, &scoped_ctx));
        }
        out
    }

    /// Returns all view contributions registered for a [`ViewSlot`], sorted by `order`.
    pub fn views_for_slot(&self, slot: ViewSlot) -> Vec<ViewContribution> {
        self.views
            .iter()
            .filter(|v| v.slot == slot)
            .cloned()
            .collect()
    }

    /// Returns all custom header view contributions registered for plugin settings pages.
    pub fn settings_page_header_views(&self) -> Vec<(&'static str, ViewContribution)> {
        self.views
            .iter()
            .filter_map(|v| match v.slot {
                ViewSlot::SettingsPageHeader { page_id } => Some((page_id, v.clone())),
                _ => None,
            })
            .collect()
    }

    /// Marks any `OnViewOpen(view_id)` plugin as active (and invokes `on_activate` if `cx` is used).
    pub fn notify_view_opened(&mut self, view_id: &str) {
        for entry in &mut self.entries {
            if entry.status == PluginStatus::Mounted
                && !self.disabled_plugins.contains(entry.plugin.id())
                && matches!(entry.manifest.activation, ActivationPolicy::OnViewOpen(id) if id == view_id)
            {
                entry.status = PluginStatus::Active;
            }
        }
    }

    /// Activates any lazy `OnViewOpen(view_id)` plugin including invoking `on_activate`.
    pub fn notify_view_opened_with_cx(&mut self, view_id: &str, cx: &mut App) {
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(e.manifest.activation, ActivationPolicy::OnViewOpen(id) if id == view_id)
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            let _ = self.activate_plugin_internal(id, cx);
        }
    }

    /// Dispatches a command ID to plugins, activating any lazy `OnCommand`
    /// plugin matching `command_id`.
    ///
    /// Note: Disabled plugins still receive command dispatch if the command is
    /// a static wake command registered during `on_mount` (e.g. `pet.wake`).
    pub fn dispatch_command(
        &mut self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(e.manifest.activation, ActivationPolicy::OnCommand(id) if id == command_id)
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            let _ = self.activate_plugin_internal(id, cx);
        }
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if plugin.execute_command(command_id, scoped_ctx, window, cx) {
                return true;
            }
        }
        false
    }

    /// Strongly-typed dispatch helper guaranteeing at compile time that the
    /// command ID matches [`CommandMarker::ID`].
    pub fn dispatch_typed<M: CommandMarker>(
        &mut self,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.dispatch_command(M::ID, ctx, window, cx)
    }

    /// Resolves alias -> canonical command name, lazily activates any matching
    /// [`ActivationPolicy::OnCliCommand`] plugin, and snapshots candidate
    /// plugins so callers holding a GPUI entity lease can release it before
    /// executing plugin code (avoiding re-entrant borrow panics via
    /// [`ShellNavigator`]).
    pub fn prepare_cli_dispatch(
        &mut self,
        invocation: &CliInvocation,
        cx: &mut App,
    ) -> (CliInvocation, Vec<Rc<dyn WorkbenchPlugin>>) {
        let canonical = self
            .cli_registry
            .canonical_name(&invocation.command)
            .unwrap_or(&invocation.command)
            .to_owned();
        let to_activate: Vec<&'static str> = self
            .entries
            .iter()
            .filter(|e| {
                e.status == PluginStatus::Mounted
                    && !self.disabled_plugins.contains(e.plugin.id())
                    && matches!(
                        e.manifest.activation,
                        ActivationPolicy::OnCliCommand(cmd) if cmd == canonical || cmd == invocation.command
                    )
            })
            .map(|e| e.plugin.id())
            .collect();
        for id in to_activate {
            if let Err(err) = self.activate_plugin_internal(id, cx) {
                log::warn!("lazy CLI plugin '{id}' failed to activate: {err}");
            }
        }
        let normalized = if canonical == invocation.command {
            invocation.clone()
        } else {
            CliInvocation {
                command: canonical,
                args: invocation.args.clone(),
                cwd: invocation.cwd.clone(),
            }
        };
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| Self::is_entry_callable(&e.status))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        (normalized, candidates)
    }

    /// Dispatches a CLI subcommand invocation to plugins, resolving aliases to
    /// their canonical subcommand name and lazily activating any
    /// [`ActivationPolicy::OnCliCommand`] plugin matching the subcommand.
    pub fn dispatch_cli_command(
        &mut self,
        invocation: &CliInvocation,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CliOutcome> {
        let (normalized, candidates) = self.prepare_cli_dispatch(invocation, cx);
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if let Some(outcome) = plugin.execute_cli_command(&normalized, scoped_ctx, window, cx) {
                return Some(outcome);
            }
        }
        None
    }

    /// Queries active plugins for a repository tab SVG icon `(asset_path, tooltip)`
    /// for the given [`githunk_core::RepoOrigin`].
    pub fn origin_tab_icon(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            if let Some(icon) = entry.plugin.origin_tab_icon(origin) {
                return Some(icon);
            }
        }
        None
    }

    /// Queries active plugins for a default workspace group `(name, color)` for
    /// a newly opened [`githunk_core::RepoOrigin`].
    pub fn origin_default_workspace(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, githunk_core::workspace::WorkspaceColor)> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let settings_view = self.settings_store.read_view(entry.plugin.id());
            if let Some(ws) = entry.plugin.origin_default_workspace(origin, &settings_view) {
                return Some(ws);
            }
        }
        None
    }

    /// Queries active plugins for a display path (e.g. HTTPS URL) for
    /// [`githunk_core::RepoOrigin`].
    pub fn origin_display_path(&self, origin: &githunk_core::RepoOrigin) -> Option<String> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            if let Some(path) = entry.plugin.origin_display_path(origin) {
                return Some(path);
            }
        }
        None
    }

    /// Collects and sorts inline text decorations across all active plugins.
    pub fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.decorate_text(text, &scoped_ctx));
        }
        out.sort_by_key(|d| (d.range.start, d.range.end));
        out
    }

    /// Collects line-level diff gutter annotations across all active plugins.
    pub fn collect_diff_annotations(
        &self,
        file_path: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<DiffGutterAnnotation> {
        let mut out = Vec::new();
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            out.extend(entry.plugin.diff_annotations(file_path, &scoped_ctx));
        }
        out.sort_by_key(|a| a.line);
        out
    }

    /// Queries active plugins for an inline diff popover anchored in `file_path`.
    pub fn active_diff_popover(
        &self,
        file_path: &str,
        ctx: &PluginReadContext<'_>,
    ) -> Option<DiffInlinePopoverSpec> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            if let Some(spec) = entry.plugin.active_diff_popover(file_path, &scoped_ctx) {
                return Some(spec);
            }
        }
        None
    }

    /// Renders an inline diff popover identified by `popover_key` from the
    /// first active plugin that recognizes it.
    pub fn render_diff_popover(
        &self,
        popover_key: &str,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        for entry in &self.entries {
            if !Self::is_entry_callable(&entry.status) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(entry.plugin.id()));
            if let Some(element) = entry
                .plugin
                .render_diff_popover(popover_key, &scoped_ctx, window, cx)
            {
                return Some(element);
            }
        }
        None
    }

    /// Dispatches an action triggered on a selected line range in the diff
    /// viewer to active plugins, returning `true` if any plugin handled it.
    pub fn dispatch_diff_selection_action(
        &mut self,
        action_id: &str,
        anchor: &DiffAnchor,
        code_excerpt: Option<&str>,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let candidates: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| Self::is_entry_callable(&e.status))
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in candidates {
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(plugin.id()));
            if plugin.on_diff_selection_action(
                action_id,
                anchor,
                code_excerpt,
                scoped_ctx,
                window,
                cx,
            ) {
                return true;
            }
        }
        false
    }
}
