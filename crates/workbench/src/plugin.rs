use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{BackendRouter, OriginBackendProvider};
use githunk_git_types::RepoOrigin;
use githunk_platform::AppHost;
use githunk_ui::ui::{PluginActionItem, PluginCommandItem};
use gpui_kit::{App, Window};

/// Named UI extension slots where plugins may contribute action items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSlot {
    /// Action buttons rendered in the Hub header toolbar.
    HubHeader,
    /// Action buttons rendered on the right side of the repository toolbar.
    RepoToolbar,
    /// Action buttons rendered in the status bar.
    StatusBarRight,
}

/// Read-only summary of the currently active repository tab passed to plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveRepoInfo {
    pub origin: RepoOrigin,
    pub worktree_path: PathBuf,
    pub remotes: Vec<(String, String)>,
    pub head_branch: Option<String>,
}

/// Read-only context supplied to plugins when collecting commands, UI slot
/// items, or text decorations.
pub struct PluginReadContext<'a> {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: &'a Arc<dyn AppHost>,
    pub router: &'a Rc<dyn BackendRouter>,
}

/// Execution context supplied to [`WorkbenchPlugin::execute_command`].
pub struct PluginContext {
    pub active_repo: Option<ActiveRepoInfo>,
    pub host: Arc<dyn AppHost>,
    pub router: Rc<dyn BackendRouter>,
    pub reviews_dir: PathBuf,
    pub open_repository: Rc<dyn Fn(RepoOrigin, PathBuf, &mut App)>,
    pub refresh_active_tab: Rc<dyn Fn(&mut App)>,
    pub notify: Rc<dyn Fn(&mut App)>,
}

/// Inline decoration emitted by a plugin for commit messages or review text
/// (for example, `#123` / `!45` autolinks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextDecoration {
    pub range: Range<usize>,
    pub label: String,
    pub url: Option<String>,
    pub command_id: Option<String>,
}

/// Unified extension point for feature plugins (e.g. Remote-SSH, GitHub/GitLab
/// Forge) registered into [`crate::AppShell::with_plugin`].
///
/// Plugins can optionally contribute:
/// - a backend [`OriginBackendProvider`] automatically registered into the
///   shell's [`BackendRouter`],
/// - Command Palette entries ([`WorkbenchPlugin::commands`]),
/// - UI slot buttons ([`WorkbenchPlugin::ui_items`]),
/// - command execution ([`WorkbenchPlugin::execute_command`]), and
/// - text decorations ([`WorkbenchPlugin::decorate_text`]).
pub trait WorkbenchPlugin: 'static {
    fn id(&self) -> &'static str;

    fn display_name(&self) -> String;

    fn origin_backend(&self) -> Option<Rc<dyn OriginBackendProvider>> {
        None
    }

    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<PluginCommandItem> {
        Vec::new()
    }

    fn ui_items(&self, _slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<PluginActionItem> {
        Vec::new()
    }

    fn execute_command(
        &self,
        _command_id: &str,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }

    fn decorate_text(&self, _text: &str, _ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        Vec::new()
    }
}

/// Registry owning all host-registered [`WorkbenchPlugin`] instances.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<Rc<dyn WorkbenchPlugin>>,
}

impl PluginRegistry {
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
        }
    }

    pub fn register(&mut self, plugin: Rc<dyn WorkbenchPlugin>) {
        let id = plugin.id();
        if let Some(existing) = self.plugins.iter_mut().find(|p| p.id() == id) {
            *existing = plugin;
        } else {
            self.plugins.push(plugin);
        }
    }

    pub fn plugins(&self) -> &[Rc<dyn WorkbenchPlugin>] {
        &self.plugins
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    pub fn get(&self, id: &str) -> Option<Rc<dyn WorkbenchPlugin>> {
        self.plugins.iter().find(|p| p.id() == id).cloned()
    }

    pub fn collect_commands(&self, ctx: &PluginReadContext<'_>) -> Vec<PluginCommandItem> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            out.extend(plugin.commands(ctx));
        }
        out
    }

    pub fn collect_ui_items(
        &self,
        slot: UiSlot,
        ctx: &PluginReadContext<'_>,
    ) -> Vec<PluginActionItem> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            out.extend(plugin.ui_items(slot, ctx));
        }
        out
    }

    pub fn dispatch_command(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        for plugin in &self.plugins {
            let sub_ctx = PluginContext {
                active_repo: ctx.active_repo.clone(),
                host: Arc::clone(&ctx.host),
                router: Rc::clone(&ctx.router),
                reviews_dir: ctx.reviews_dir.clone(),
                open_repository: Rc::clone(&ctx.open_repository),
                refresh_active_tab: Rc::clone(&ctx.refresh_active_tab),
                notify: Rc::clone(&ctx.notify),
            };
            if plugin.execute_command(command_id, sub_ctx, window, cx) {
                return true;
            }
        }
        false
    }

    pub fn decorate_text(&self, text: &str, ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            out.extend(plugin.decorate_text(text, ctx));
        }
        out.sort_by_key(|d| (d.range.start, d.range.end));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    struct DummyPlugin {
        id: &'static str,
        cmd_id: &'static str,
        label: &'static str,
    }

    impl WorkbenchPlugin for DummyPlugin {
        fn id(&self) -> &'static str {
            self.id
        }

        fn display_name(&self) -> String {
            self.label.to_owned()
        }

        fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<PluginCommandItem> {
            vec![PluginCommandItem {
                id: self.cmd_id.to_owned(),
                category: "Plugin".to_owned(),
                label: self.label.to_owned(),
                detail: ctx
                    .active_repo
                    .as_ref()
                    .and_then(|r| r.head_branch.clone()),
                icon: IconName::Globe,
                keywords: vec!["dummy".to_owned(), self.id.to_owned()],
                disabled: ctx.active_repo.is_none(),
            }]
        }

        fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<PluginActionItem> {
            if slot == UiSlot::HubHeader {
                vec![PluginActionItem {
                    id: self.cmd_id.to_owned(),
                    label: self.label.to_owned(),
                    icon: IconName::Globe,
                }]
            } else {
                Vec::new()
            }
        }

        fn decorate_text(&self, text: &str, _ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
            if let Some(pos) = text.find("#42") {
                vec![TextDecoration {
                    range: pos..pos + 3,
                    label: format!("{}:#42", self.id),
                    url: None,
                    command_id: Some(self.cmd_id.to_owned()),
                }]
            } else {
                Vec::new()
            }
        }
    }

    struct TestHost;

    impl AppHost for TestHost {
        fn capabilities(&self) -> githunk_platform::HostCapabilities {
            githunk_platform::HostCapabilities::desktop()
        }
    }

    #[test]
    fn registry_collects_commands_ui_items_and_deduplicates_by_id() {
        let host: Arc<dyn AppHost> = Arc::new(TestHost);
        let router: Rc<dyn BackendRouter> =
            Rc::new(githunk_backend::CompositeBackendRouter::new(RepoOrigin::Local));
        let read_ctx = PluginReadContext {
            active_repo: Some(ActiveRepoInfo {
                origin: RepoOrigin::Local,
                worktree_path: PathBuf::from("/tmp/repo"),
                remotes: vec![("origin".into(), "git@example.test:org/repo.git".into())],
                head_branch: Some("main".into()),
            }),
            host: &host,
            router: &router,
        };

        let mut registry = PluginRegistry::new();
        assert!(registry.is_empty());

        registry.register(Rc::new(DummyPlugin {
            id: "alpha",
            cmd_id: "alpha.open",
            label: "Alpha v1",
        }));
        registry.register(Rc::new(DummyPlugin {
            id: "alpha",
            cmd_id: "alpha.open",
            label: "Alpha v2",
        }));
        registry.register(Rc::new(DummyPlugin {
            id: "beta",
            cmd_id: "beta.open",
            label: "Beta",
        }));

        assert_eq!(registry.len(), 2);
        let cmds = registry.collect_commands(&read_ctx);
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].label, "Alpha v2");
        assert_eq!(cmds[0].detail.as_deref(), Some("main"));
        assert!(!cmds[0].disabled);
        assert_eq!(cmds[1].label, "Beta");

        let hub_items = registry.collect_ui_items(UiSlot::HubHeader, &read_ctx);
        assert_eq!(hub_items.len(), 2);
        assert!(
            registry
                .collect_ui_items(UiSlot::RepoToolbar, &read_ctx)
                .is_empty()
        );

        let decorations = registry.decorate_text("Fixes #42 today", &read_ctx);
        assert_eq!(decorations.len(), 2);
        assert_eq!(decorations[0].range, 6..9);
    }
}
