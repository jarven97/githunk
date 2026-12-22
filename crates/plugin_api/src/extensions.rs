use std::cell::RefCell;
use std::rc::Rc;

use githunk_backend::OriginBackendProvider;
use githunk_core::RepoOrigin;
use githunk_core::workspace::WorkspaceColor;
use gpui_kit::{App, Window};

use crate::{
    ActiveDiffTarget, DiffAnchor, DiffOverlayLayer, PluginContext, PluginReadContext,
    PluginSettingsStore, PluginSettingsView, ServiceKey, TextDecoration, UiItemContribution,
};

/// Context-menu metadata supplied to [`CodeViewExtension::context_menu_items`]
/// when opening a Diff, Blame, or Conflict context menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeMenuContext {
    /// Human-readable line range label (e.g. `"L12"` or `"L12-L18"`).
    pub diff_selection_range_label: Option<String>,
    /// Whether a concrete line/range selection is available.
    pub diff_selection_available: bool,
    /// Whether the active code view is a merge conflict editor.
    pub diff_is_conflict: bool,
    /// Whether appending a snippet to an existing comment is allowed (false in blame).
    pub allow_append_snippet: bool,
    /// Active diff target when opening the menu.
    pub active_diff_target: Option<ActiveDiffTarget>,
}

/// Optional 1-to-many extension trait for plugins that participate in Diff,
/// Blame, or code-viewer surfaces (gutter overlays, line decorations, code
/// context menus, selection actions, and inline popovers).
pub trait CodeViewExtension: 'static {
    /// Optional diff/blame overlay layer (gutter markers + line decorations).
    fn diff_overlay(&self, _window: &mut Window, _cx: &mut App) -> Option<DiffOverlayLayer> {
        None
    }

    /// Context menu action items contributed for the active code selection.
    fn context_menu_items(
        &self,
        _menu: &CodeMenuContext,
        _ctx: &PluginReadContext<'_>,
    ) -> Vec<UiItemContribution> {
        Vec::new()
    }

    /// Handles an action triggered on a selected line range in the diff viewer.
    fn on_diff_selection_action(
        &self,
        _action_id: &str,
        _anchor: &DiffAnchor,
        _code_excerpt: Option<&str>,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }

    /// Returns `true` when this extension displays an inline overlay that
    /// should suspend keyboard line-cursor navigation.
    fn blocks_code_cursor_navigation(&self, _cx: &App) -> bool {
        false
    }

    /// Dismisses any active inline overlay owned by this extension (e.g. on Escape).
    /// Returns `true` if an overlay was dismissed and the key should be consumed.
    fn dismiss_overlay(&self, _cx: &mut App) -> bool {
        false
    }
}

/// Host-provided 1-to-many registry of [`CodeViewExtension`]s, exposed through
/// [`crate::ServiceRegistry`] via [`CodeViewExtensionServiceKey`].
#[derive(Default)]
pub struct CodeViewExtensionRegistry {
    entries: RefCell<Vec<(&'static str, Rc<dyn CodeViewExtension>)>>,
}

impl CodeViewExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the [`CodeViewExtension`] owned by `owner`.
    pub(crate) fn register(&self, owner: &'static str, ext: Rc<dyn CodeViewExtension>) {
        let mut entries = self.entries.borrow_mut();
        if let Some((_, existing)) = entries.iter_mut().find(|(id, _)| *id == owner) {
            *existing = ext;
        } else {
            entries.push((owner, ext));
        }
    }

    /// Removes all extensions owned by `owner`, returning how many were dropped.
    pub(crate) fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|(id, _)| *id != owner);
        before - entries.len()
    }

    pub fn len(&self) -> usize {
        self.entries.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    /// Collects and merges [`DiffOverlayLayer`]s across all registered extensions.
    pub fn collect_diff_overlay(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<DiffOverlayLayer> {
        let exts: Vec<(&'static str, Rc<dyn CodeViewExtension>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, ext)| (*owner, Rc::clone(ext)))
            .collect();
        let layers: Vec<DiffOverlayLayer> = exts
            .into_iter()
            .filter_map(|(owner, ext)| {
                crate::host::run_isolated(owner, "code_view.diff_overlay", || {
                    ext.diff_overlay(window, cx)
                })
                .ok()
                .flatten()
            })
            .collect();
        DiffOverlayLayer::merge(layers)
    }

    /// Collects code-surface context menu items across all registered extensions.
    pub fn collect_context_menu_items(
        &self,
        menu: &CodeMenuContext,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
    ) -> Vec<UiItemContribution> {
        let exts: Vec<(&'static str, Rc<dyn CodeViewExtension>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, ext)| (*owner, Rc::clone(ext)))
            .collect();
        let mut out = Vec::new();
        for (owner, ext) in exts {
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            if let Ok(items) =
                crate::host::run_isolated(owner, "code_view.context_menu_items", || {
                    ext.context_menu_items(menu, &scoped_ctx)
                })
            {
                out.extend(items);
            }
        }
        out
    }

    /// Dispatches a diff selection action across registered extensions.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_diff_selection_action(
        &self,
        action_id: &str,
        anchor: &DiffAnchor,
        code_excerpt: Option<&str>,
        ctx: PluginContext,
        settings_store: &Rc<PluginSettingsStore>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let exts: Vec<(&'static str, Rc<dyn CodeViewExtension>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, ext)| (*owner, Rc::clone(ext)))
            .collect();
        for (owner, ext) in exts {
            let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
            if crate::host::run_isolated(owner, "code_view.on_diff_selection_action", || {
                ext.on_diff_selection_action(
                    action_id,
                    anchor,
                    code_excerpt,
                    scoped_ctx,
                    window,
                    cx,
                )
            })
            .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }

    /// Returns `true` if any registered extension currently blocks code-cursor navigation.
    pub fn blocks_code_cursor_navigation(&self, cx: &App) -> bool {
        let exts: Vec<(&'static str, Rc<dyn CodeViewExtension>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, ext)| (*owner, Rc::clone(ext)))
            .collect();
        exts.into_iter().any(|(owner, ext)| {
            crate::host::run_isolated(owner, "code_view.blocks_code_cursor_navigation", || {
                ext.blocks_code_cursor_navigation(cx)
            })
            .unwrap_or(false)
        })
    }

    /// Dismisses any active inline overlay owned by a registered extension.
    pub fn dismiss_overlay(&self, cx: &mut App) -> bool {
        let exts: Vec<(&'static str, Rc<dyn CodeViewExtension>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, ext)| (*owner, Rc::clone(ext)))
            .collect();
        for (owner, ext) in exts {
            if crate::host::run_isolated(owner, "code_view.dismiss_overlay", || {
                ext.dismiss_overlay(cx)
            })
            .unwrap_or(false)
            {
                return true;
            }
        }
        false
    }
}

/// [`ServiceKey`] for discovering the host's [`CodeViewExtensionRegistry`].
pub struct CodeViewExtensionServiceKey;
impl ServiceKey for CodeViewExtensionServiceKey {
    type Service = CodeViewExtensionRegistry;
}

/// Optional 1-to-many extension trait for plugins that contribute custom
/// repository origins (such as Remote-SSH, WebSocket, or Forge VFS).
pub trait OriginExtension: 'static {
    /// Optional repository origin backend automatically registered into the
    /// shell's [`githunk_backend::BackendRouter`].
    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        None
    }

    /// Optional SVG icon asset path and tooltip rendered in repository tabs.
    fn origin_tab_icon(&self, _origin: &RepoOrigin) -> Option<(String, Option<String>)> {
        None
    }

    /// Optional default workspace group `(name, color)` for repositories opened
    /// with this origin.
    fn origin_default_workspace(
        &self,
        _origin: &RepoOrigin,
        _settings: &PluginSettingsView,
    ) -> Option<(String, WorkspaceColor)> {
        None
    }

    /// Optional human-readable display path (e.g. canonical HTTPS URL).
    fn origin_display_path(&self, _origin: &RepoOrigin) -> Option<String> {
        None
    }
}

struct OriginExtensionSlot {
    owner: &'static str,
    static_ext: Option<Rc<dyn OriginExtension>>,
    runtime_ext: Option<Rc<dyn OriginExtension>>,
}

/// Host-provided 1-to-many registry of [`OriginExtension`]s, exposed through
/// [`crate::ServiceRegistry`] via [`OriginExtensionServiceKey`].
#[derive(Default)]
pub struct OriginExtensionRegistry {
    entries: RefCell<Vec<OriginExtensionSlot>>,
}

impl OriginExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static origin extension (persists across disable/re-enable).
    pub(crate) fn register(&self, owner: &'static str, ext: Rc<dyn OriginExtension>) {
        let mut entries = self.entries.borrow_mut();
        if let Some(existing) = entries.iter_mut().find(|e| e.owner == owner) {
            existing.static_ext = Some(ext);
        } else {
            entries.push(OriginExtensionSlot {
                owner,
                static_ext: Some(ext),
                runtime_ext: None,
            });
        }
    }

    /// Registers a runtime origin extension (automatically reclaimed on deactivate
    /// without clobbering any static extension registered by the same owner).
    pub(crate) fn register_runtime(&self, owner: &'static str, ext: Rc<dyn OriginExtension>) {
        let mut entries = self.entries.borrow_mut();
        if let Some(existing) = entries.iter_mut().find(|e| e.owner == owner) {
            existing.runtime_ext = Some(ext);
        } else {
            entries.push(OriginExtensionSlot {
                owner,
                static_ext: None,
                runtime_ext: Some(ext),
            });
        }
    }

    /// Removes runtime origin extensions owned by `owner`.
    pub(crate) fn unregister_runtime_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let mut removed = 0;
        entries.retain_mut(|e| {
            if e.owner == owner && e.runtime_ext.take().is_some() {
                removed += 1;
            }
            e.static_ext.is_some() || e.runtime_ext.is_some()
        });
        removed
    }

    /// Removes all origin extensions (static and runtime) owned by `owner`.
    pub(crate) fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|e| e.owner != owner);
        before - entries.len()
    }

    pub fn len(&self) -> usize {
        self.entries
            .borrow()
            .iter()
            .map(|e| usize::from(e.static_ext.is_some()) + usize::from(e.runtime_ext.is_some()))
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    fn snapshot_exts(&self) -> Vec<(&'static str, Rc<dyn OriginExtension>)> {
        let entries = self.entries.borrow();
        let mut out = Vec::with_capacity(entries.len());
        for slot in entries.iter() {
            if let Some(ext) = &slot.runtime_ext {
                out.push((slot.owner, Rc::clone(ext)));
            }
            if let Some(ext) = &slot.static_ext {
                out.push((slot.owner, Rc::clone(ext)));
            }
        }
        out
    }

    pub fn origin_tab_icon(&self, origin: &RepoOrigin) -> Option<(String, Option<String>)> {
        for (owner, ext) in self.snapshot_exts() {
            if let Ok(Some(icon)) =
                crate::host::run_isolated(owner, "origin.origin_tab_icon", || {
                    ext.origin_tab_icon(origin)
                })
            {
                return Some(icon);
            }
        }
        None
    }

    pub fn origin_default_workspace(
        &self,
        origin: &RepoOrigin,
        settings_store: &Rc<PluginSettingsStore>,
    ) -> Option<(String, WorkspaceColor)> {
        for (owner, ext) in self.snapshot_exts() {
            let settings_view = settings_store.read_view(owner);
            if let Ok(Some(ws)) =
                crate::host::run_isolated(owner, "origin.origin_default_workspace", || {
                    ext.origin_default_workspace(origin, &settings_view)
                })
            {
                return Some(ws);
            }
        }
        None
    }

    pub fn origin_display_path(&self, origin: &RepoOrigin) -> Option<String> {
        for (owner, ext) in self.snapshot_exts() {
            if let Ok(Some(path)) =
                crate::host::run_isolated(owner, "origin.origin_display_path", || {
                    ext.origin_display_path(origin)
                })
            {
                return Some(path);
            }
        }
        None
    }
}

/// [`ServiceKey`] for discovering the host's [`OriginExtensionRegistry`].
pub struct OriginExtensionServiceKey;
impl ServiceKey for OriginExtensionServiceKey {
    type Service = OriginExtensionRegistry;
}

/// Optional 1-to-many extension trait for plugins that decorate inline text
/// (such as `#123` / `!45` autolinks in commit messages and review text).
pub trait TextDecorator: 'static {
    fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration>;
}

/// Host-provided 1-to-many registry of [`TextDecorator`]s, exposed through
/// [`crate::ServiceRegistry`] via [`TextDecorationServiceKey`].
#[derive(Default)]
pub struct TextDecorationRegistry {
    entries: RefCell<Vec<(&'static str, Rc<dyn TextDecorator>)>>,
}

impl TextDecorationRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn register(&self, owner: &'static str, decorator: Rc<dyn TextDecorator>) {
        let mut entries = self.entries.borrow_mut();
        if let Some((_, existing)) = entries.iter_mut().find(|(id, _)| *id == owner) {
            *existing = decorator;
        } else {
            entries.push((owner, decorator));
        }
    }

    pub(crate) fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|(id, _)| *id != owner);
        before - entries.len()
    }

    pub fn len(&self) -> usize {
        self.entries.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    /// Collects and sorts inline text decorations across all registered decorators.
    pub fn decorate_text(
        &self,
        text: &str,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
    ) -> Vec<TextDecoration> {
        let decorators: Vec<(&'static str, Rc<dyn TextDecorator>)> = self
            .entries
            .borrow()
            .iter()
            .map(|(owner, dec)| (*owner, Rc::clone(dec)))
            .collect();
        let mut out = Vec::new();
        for (owner, dec) in decorators {
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            if let Ok(items) =
                crate::host::run_isolated(owner, "text_decorator.decorate_text", || {
                    dec.decorate_text(text, &scoped_ctx)
                })
            {
                out.extend(items);
            }
        }
        out.sort_by_key(|d| (d.range.start, d.range.end));
        out
    }
}

/// [`ServiceKey`] for discovering the host's [`TextDecorationRegistry`].
pub struct TextDecorationServiceKey;
impl ServiceKey for TextDecorationServiceKey {
    type Service = TextDecorationRegistry;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PluginMenuContext, ServiceRegistry};
    use githunk_backend::{BackendRouter, CompositeBackendRouter};
    use githunk_platform::{AppHost, NoopAppHost};
    use gpui_kit::assets::IconName;
    use std::sync::Arc;

    fn make_read_ctx<'a>(
        host: &'a Arc<dyn AppHost>,
        router: &'a Rc<dyn BackendRouter>,
        services: &'a Rc<ServiceRegistry>,
        store: &Rc<PluginSettingsStore>,
    ) -> PluginReadContext<'a> {
        PluginReadContext {
            active_repo: None,
            host,
            router,
            services: services.read_view(),
            settings: store.read_view("host"),
            menu_context: PluginMenuContext::default(),
        }
    }

    struct StaticOriginExt {
        match_provider: &'static str,
        icon: &'static str,
        ws_name: &'static str,
        display_prefix: &'static str,
    }

    impl OriginExtension for StaticOriginExt {
        fn origin_tab_icon(&self, origin: &RepoOrigin) -> Option<(String, Option<String>)> {
            match origin {
                RepoOrigin::Virtual { provider_id, .. } if provider_id == self.match_provider => {
                    Some((self.icon.to_owned(), Some(self.ws_name.to_owned())))
                }
                _ => None,
            }
        }

        fn origin_default_workspace(
            &self,
            origin: &RepoOrigin,
            _settings: &PluginSettingsView,
        ) -> Option<(String, WorkspaceColor)> {
            match origin {
                RepoOrigin::Virtual { provider_id, .. } if provider_id == self.match_provider => {
                    Some((self.ws_name.to_owned(), WorkspaceColor::Blue))
                }
                _ => None,
            }
        }

        fn origin_display_path(&self, origin: &RepoOrigin) -> Option<String> {
            match origin {
                RepoOrigin::Virtual {
                    provider_id,
                    locator,
                    ..
                } if provider_id == self.match_provider => {
                    Some(format!("{}{locator}", self.display_prefix))
                }
                _ => None,
            }
        }
    }

    struct DummyDecorator {
        token: &'static str,
        url: &'static str,
    }

    impl TextDecorator for DummyDecorator {
        fn decorate_text(&self, text: &str, _ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
            let Some(start) = text.find(self.token) else {
                return Vec::new();
            };
            vec![TextDecoration {
                range: start..start + self.token.len(),
                label: self.token.to_owned(),
                url: Some(self.url.to_owned()),
                command_id: None,
            }]
        }
    }

    struct DummyCodeExt {
        id: &'static str,
    }

    impl CodeViewExtension for DummyCodeExt {
        fn context_menu_items(
            &self,
            menu: &CodeMenuContext,
            _ctx: &PluginReadContext<'_>,
        ) -> Vec<UiItemContribution> {
            if !menu.diff_selection_available {
                return Vec::new();
            }
            vec![UiItemContribution::new(
                self.id,
                self.id.to_owned(),
                IconName::MessageSquare,
            )]
        }
    }

    #[test]
    fn origin_extension_registry_supports_multiple_owners_and_runtime_reclaim() {
        let reg = OriginExtensionRegistry::new();
        let store = Rc::new(PluginSettingsStore::default());
        reg.register(
            "forge",
            Rc::new(StaticOriginExt {
                match_provider: "forge",
                icon: "icons/github.svg",
                ws_name: "GitHub",
                display_prefix: "https://",
            }),
        );
        reg.register_runtime(
            "custom_vfs",
            Rc::new(StaticOriginExt {
                match_provider: "custom",
                icon: "icons/custom.svg",
                ws_name: "Custom",
                display_prefix: "custom://",
            }),
        );
        assert_eq!(reg.len(), 2);

        let forge_origin = RepoOrigin::Virtual {
            provider_id: "forge".to_owned(),
            locator: "github.com/org/repo".to_owned(),
            display_name: Some("repo".to_owned()),
        };
        let custom_origin = RepoOrigin::Virtual {
            provider_id: "custom".to_owned(),
            locator: "bucket/repo".to_owned(),
            display_name: Some("repo".to_owned()),
        };

        assert_eq!(
            reg.origin_tab_icon(&forge_origin),
            Some(("icons/github.svg".to_owned(), Some("GitHub".to_owned())))
        );
        assert_eq!(
            reg.origin_default_workspace(&custom_origin, &store),
            Some(("Custom".to_owned(), WorkspaceColor::Blue))
        );
        assert_eq!(
            reg.origin_display_path(&custom_origin),
            Some("custom://bucket/repo".to_owned())
        );

        // Static registration survives runtime reclaim; runtime registration is removed.
        assert_eq!(reg.unregister_runtime_by_owner("forge"), 0);
        assert_eq!(reg.unregister_runtime_by_owner("custom_vfs"), 1);
        assert_eq!(reg.len(), 1);
        assert!(reg.origin_tab_icon(&custom_origin).is_none());
        assert!(reg.origin_tab_icon(&forge_origin).is_some());
    }

    #[test]
    fn text_decoration_registry_merges_and_sorts_across_owners() {
        let reg = TextDecorationRegistry::new();
        let store = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn AppHost> = Arc::new(NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(CompositeBackendRouter::new(RepoOrigin::Local));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = make_read_ctx(&host, &router, &services, &store);

        // Register out of positional order to verify sorting by range.
        reg.register(
            "forge",
            Rc::new(DummyDecorator {
                token: "#42",
                url: "https://github.com/org/repo/issues/42",
            }),
        );
        reg.register(
            "jira",
            Rc::new(DummyDecorator {
                token: "PROJ-7",
                url: "https://jira.example.com/browse/PROJ-7",
            }),
        );

        let decs = reg.decorate_text("Fix PROJ-7 and #42", &ctx, &store);
        assert_eq!(decs.len(), 2);
        assert_eq!(decs[0].label, "PROJ-7");
        assert_eq!(decs[1].label, "#42");

        assert_eq!(reg.unregister_by_owner("jira"), 1);
        let decs_after = reg.decorate_text("Fix PROJ-7 and #42", &ctx, &store);
        assert_eq!(decs_after.len(), 1);
        assert_eq!(decs_after[0].label, "#42");
    }

    #[test]
    fn code_view_extension_registry_collects_context_menu_items_and_reclaims() {
        let reg = CodeViewExtensionRegistry::new();
        let store = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn AppHost> = Arc::new(NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(CompositeBackendRouter::new(RepoOrigin::Local));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = make_read_ctx(&host, &router, &services, &store);

        reg.register("review", Rc::new(DummyCodeExt { id: "review.add" }));
        reg.register("ai", Rc::new(DummyCodeExt { id: "ai.explain" }));

        let menu = CodeMenuContext {
            diff_selection_available: true,
            ..Default::default()
        };
        let items = reg.collect_context_menu_items(&menu, &ctx, &store);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "review.add");
        assert_eq!(items[1].id, "ai.explain");

        assert_eq!(reg.unregister_by_owner("ai"), 1);
        let items_after = reg.collect_context_menu_items(&menu, &ctx, &store);
        assert_eq!(items_after.len(), 1);
        assert_eq!(items_after[0].id, "review.add");
    }
}
