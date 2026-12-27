use gpui_kit::{App, Window};
use std::rc::Rc;

use super::PluginHost;
use crate::*;

impl PluginHost {
    /// Broadcasts a [`WorkbenchEvent`] to all active plugins and records it in
    /// the [`EventBus`].
    pub fn emit_event(&mut self, event: WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        self.emit_event_inner(event, ctx, true, cx);
    }

    /// Broadcasts a [`WorkbenchEvent`] to all active plugins without recording
    /// a duplicate entry in the [`EventBus`].
    pub fn emit_event_silent(&mut self, event: WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        self.emit_event_inner(event, ctx, false, cx);
    }

    fn emit_event_inner(
        &mut self,
        event: WorkbenchEvent,
        ctx: &PluginContext,
        record: bool,
        cx: &mut App,
    ) {
        // Lazily activate OnOriginKind plugins when a matching repo opens.
        if let WorkbenchEvent::RepoOpened { ref origin, .. } = event {
            let kind = origin.kind_id();
            let to_activate: Vec<&'static str> = self
                .entries
                .iter()
                .filter(|e| {
                    e.status == PluginStatus::Mounted
                        && matches!(
                            e.manifest.activation,
                            ActivationPolicy::OnOriginKind(expected) if expected == kind
                        )
                        && !self.disabled_plugins.contains(e.plugin.id())
                        && Self::run_isolated(e.plugin.id(), "should_activate", || {
                            e.plugin
                                .should_activate(&self.settings_store.read_view(e.plugin.id()))
                        })
                        .unwrap_or(false)
                })
                .map(|e| e.plugin.id())
                .collect();
            for id in to_activate {
                let _ = self.activate_plugin_internal(id, cx);
            }
        }

        if record {
            self.event_bus.record(event.clone());
        }
        let active_plugins: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active_plugins {
            let id = plugin.id();
            let scoped_ctx = ctx.with_settings(self.settings_store.scoped(id));
            let _ = Self::run_isolated(id, "on_event", || plugin.on_event(&event, &scoped_ctx, cx));
        }
    }

    /// Collects static + dynamic commands from [`CommandRegistry`] across all
    /// callable plugins (static wake commands remain visible while disabled).
    pub fn collect_commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        self.command_registry
            .collect_commands(ctx, &self.settings_store, |owner, is_runtime| {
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
            let id = entry.plugin.id();
            let scoped_ctx = ctx.with_settings(self.settings_store.read_view(id));
            if let Ok(items) =
                Self::run_isolated(id, "ui_items", || entry.plugin.ui_items(slot, &scoped_ctx))
            {
                out.extend(items);
            }
        }
        out
    }

    pub(crate) fn is_view_eligible(&self, view: &ViewContribution) -> bool {
        let Some(entry) = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == view.plugin_id)
        else {
            return true;
        };
        if self.is_runtime_view(view.id) {
            Self::is_entry_callable(&entry.status)
        } else {
            Self::is_entry_static_callable(&entry.status)
        }
    }

    fn is_view_not_failed(&self, view: &ViewContribution) -> bool {
        let Some(entry) = self
            .entries
            .iter()
            .find(|e| e.plugin.id() == view.plugin_id)
        else {
            return true;
        };
        if self.is_runtime_view(view.id) {
            Self::is_entry_callable(&entry.status)
        } else {
            !matches!(
                entry.status,
                PluginStatus::Failed(_) | PluginStatus::Unmounted
            )
        }
    }

    /// Returns all view contributions registered for a [`ViewSlot`], sorted by `order`.
    pub fn views_for_slot(&self, slot: ViewSlot) -> Vec<ViewContribution> {
        self.views
            .iter()
            .filter(|v| v.slot == slot && self.is_view_not_failed(v))
            .cloned()
            .collect()
    }

    /// Returns all custom header view contributions registered for plugin settings pages.
    pub fn settings_page_header_views(&self) -> Vec<(&'static str, ViewContribution)> {
        self.views
            .iter()
            .filter_map(|v| match v.slot {
                ViewSlot::SettingsPageHeader { page_id } if self.is_view_not_failed(v) => {
                    Some((page_id, v.clone()))
                }
                _ => None,
            })
            .collect()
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

    /// Dispatches a command ID in O(1) via [`CommandRegistry`], activating any
    /// lazy `OnCommand` plugin matching `command_id` first.
    ///
    /// Note: Disabled plugins still receive dispatch for static wake commands
    /// registered during `on_mount` (e.g. `pet.wake`).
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
        self.command_registry.dispatch(
            command_id,
            ctx,
            &self.settings_store,
            |owner| {
                self.entries
                    .iter()
                    .find(|e| e.plugin.id() == owner)
                    .is_none_or(|e| {
                        !matches!(e.status, PluginStatus::Failed(_) | PluginStatus::Unmounted)
                    })
            },
            window,
            cx,
        )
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
    /// [`ActivationPolicy::OnCliCommand`] plugin, and snapshots the registered
    /// `(owner, handler)` so callers holding a GPUI entity lease can release it
    /// before executing plugin code (avoiding re-entrant borrow panics via
    /// [`ShellNavigator`]).
    pub fn prepare_cli_dispatch(
        &mut self,
        invocation: &CliInvocation,
        cx: &mut App,
    ) -> (CliInvocation, Option<(&'static str, CliCommandHandler)>) {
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
        let resolved = self
            .cli_registry
            .resolve_handler(&normalized.command)
            .and_then(|(owner, _, handler)| {
                let callable = self
                    .entries
                    .iter()
                    .find(|e| e.plugin.id() == owner)
                    .is_none_or(|e| Self::is_entry_static_callable(&e.status));
                callable.then_some((owner, handler))
            });
        (normalized, resolved)
    }

    /// Invokes a resolved CLI command handler with panic isolation so a
    /// panicking plugin converts into [`CliOutcome::error`] rather than
    /// unwinding into the workbench shell.
    pub fn invoke_cli_handler(
        owner: &'static str,
        handler: &CliCommandHandler,
        invocation: &CliInvocation,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> CliOutcome {
        Self::run_isolated(owner, "cli_command", || {
            handler(invocation, ctx, window, cx)
        })
        .unwrap_or_else(|msg| CliOutcome::error(format!("plugin '{owner}' panicked: {msg}")))
    }

    /// Dispatches a CLI subcommand invocation via [`CliCommandRegistry`],
    /// resolving aliases to their canonical subcommand name and lazily
    /// activating any matching [`ActivationPolicy::OnCliCommand`] plugin.
    pub fn dispatch_cli_command(
        &mut self,
        invocation: &CliInvocation,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<CliOutcome> {
        let (normalized, resolved) = self.prepare_cli_dispatch(invocation, cx);
        let (owner, handler) = resolved?;
        let scoped_ctx = ctx.with_settings(self.settings_store.scoped(owner));
        Some(Self::invoke_cli_handler(
            owner,
            &handler,
            &normalized,
            scoped_ctx,
            window,
            cx,
        ))
    }

    /// Queries registered [`OriginExtension`]s for a repository tab SVG icon
    /// `(asset_path, tooltip)` for the given [`githunk_core::RepoOrigin`].
    pub fn origin_tab_icon(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, Option<String>)> {
        self.services
            .get::<OriginExtensionServiceKey>()
            .and_then(|reg| reg.origin_tab_icon(origin))
    }

    /// Queries registered [`OriginExtension`]s for a default workspace group
    /// `(name, color)` for a newly opened [`githunk_core::RepoOrigin`].
    pub fn origin_default_workspace(
        &self,
        origin: &githunk_core::RepoOrigin,
    ) -> Option<(String, githunk_core::workspace::WorkspaceColor)> {
        self.services
            .get::<OriginExtensionServiceKey>()
            .and_then(|reg| reg.origin_default_workspace(origin, &self.settings_store))
    }

    /// Queries registered [`OriginExtension`]s for a display path (e.g. HTTPS URL)
    /// for [`githunk_core::RepoOrigin`].
    pub fn origin_display_path(&self, origin: &githunk_core::RepoOrigin) -> Option<String> {
        self.services
            .get::<OriginExtensionServiceKey>()
            .and_then(|reg| reg.origin_display_path(origin))
    }

    /// Collects and sorts inline text decorations across all registered [`TextDecorator`]s.
    pub fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        self.services
            .get::<TextDecorationServiceKey>()
            .map(|reg| reg.decorate_text(text, ctx, &self.settings_store))
            .unwrap_or_default()
    }

    /// Dispatches an action triggered on a selected line range in the diff
    /// viewer across registered [`CodeViewExtension`]s, returning `true` if handled.
    pub fn dispatch_diff_selection_action(
        &mut self,
        action_id: &str,
        anchor: &DiffAnchor,
        code_excerpt: Option<&str>,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.services
            .get::<CodeViewExtensionServiceKey>()
            .is_some_and(|reg| {
                reg.dispatch_diff_selection_action(
                    action_id,
                    anchor,
                    code_excerpt,
                    ctx,
                    &self.settings_store,
                    window,
                    cx,
                )
            })
    }

    /// Invokes [`WorkbenchPlugin::on_locale_changed`] on all active plugins so
    /// live plugin views/inputs can refresh localized labels and placeholders.
    pub fn refresh_locale_views(&self, locale: &str, window: &mut Window, cx: &mut App) {
        let active_plugins: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        for plugin in active_plugins {
            let id = plugin.id();
            let _ = Self::run_isolated(id, "on_locale_changed", || {
                plugin.on_locale_changed(locale, window, cx)
            });
        }
    }

    /// Invokes [`WorkbenchPlugin::evict_idle_views`] on all active plugins and
    /// returns the total number of evicted views.
    pub fn evict_idle_views(&self, now: web_time::Instant, cx: &mut App) -> usize {
        let active_plugins: Vec<Rc<dyn WorkbenchPlugin>> = self
            .entries
            .iter()
            .filter(|e| e.status == PluginStatus::Active)
            .map(|e| Rc::clone(&e.plugin))
            .collect();
        let mut evicted = 0;
        for plugin in active_plugins {
            let id = plugin.id();
            if let Ok(count) =
                Self::run_isolated(id, "evict_idle_views", || plugin.evict_idle_views(now, cx))
            {
                evicted += count;
            }
        }
        evicted
    }

    /// Queries whether the active plugin `plugin_id` exposes a collapsible page
    /// sidebar and whether it is currently collapsed.
    pub fn plugin_page_sidebar_collapsed(&self, plugin_id: &str, cx: &App) -> Option<bool> {
        let plugin = self
            .entries
            .iter()
            .find(|e| e.status == PluginStatus::Active && e.plugin.id() == plugin_id)
            .map(|e| Rc::clone(&e.plugin))?;
        Self::run_isolated(plugin.id(), "page_sidebar_collapsed", || {
            plugin.page_sidebar_collapsed(cx)
        })
        .ok()
        .flatten()
    }

    /// Toggles the collapsible page sidebar for active plugin `plugin_id`.
    pub fn toggle_plugin_page_sidebar(
        &self,
        plugin_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(plugin) = self
            .entries
            .iter()
            .find(|e| e.status == PluginStatus::Active && e.plugin.id() == plugin_id)
            .map(|e| Rc::clone(&e.plugin))
        else {
            return false;
        };
        Self::run_isolated(plugin.id(), "toggle_page_sidebar", || {
            plugin.toggle_page_sidebar(window, cx)
        })
        .unwrap_or(false)
    }
}
