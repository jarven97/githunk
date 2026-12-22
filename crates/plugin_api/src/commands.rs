use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, App, Window};
use serde::{Deserialize, Serialize};

use crate::{LocalizedText, PluginContext, PluginReadContext, PluginSettingsStore, ServiceKey};

/// Context predicate where a command's default keybinding is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeybindingContext {
    #[default]
    Global,
    ActiveRepo,
    DiffFocus,
    BottomPanelOpen,
    SidebarFocus,
}

/// Declarative keybinding specification attached to a registered command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindingSpec {
    /// Keystroke sequence in GPUI syntax (e.g. `"cmd-shift-p"`, `"ctrl-`"`).
    pub keystroke: String,
    /// Optional platform override for Windows/Linux when different from macOS.
    pub non_macos_keystroke: Option<String>,
    pub context: KeybindingContext,
}

impl KeybindingSpec {
    pub fn new(keystroke: impl Into<String>, context: KeybindingContext) -> Self {
        Self {
            keystroke: keystroke.into(),
            non_macos_keystroke: None,
            context,
        }
    }

    pub fn with_non_macos(mut self, keystroke: impl Into<String>) -> Self {
        self.non_macos_keystroke = Some(keystroke.into());
        self
    }

    pub fn effective_keystroke(&self, is_macos: bool) -> &str {
        if !is_macos && let Some(ref alt) = self.non_macos_keystroke {
            return alt.as_str();
        }
        self.keystroke.as_str()
    }
}

/// Compile-time strongly-typed marker for a command ID.
///
/// Defining a zero-sized marker type per command eliminates string-literal
/// typos when registering, referencing, or dispatching commands from Rust code,
/// while serializing to [`Self::ID`] at the Command Palette / `keymap.json`
/// boundary.
pub trait CommandMarker: 'static {
    const ID: &'static str;
}

/// Customizable keyboard shortcut contributed by a plugin and displayed in the
/// native Shortcuts settings page grouped by [`Self::category`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginShortcutSpec {
    pub plugin_id: &'static str,
    pub command_id: String,
    pub category: LocalizedText,
    pub label: LocalizedText,
    pub default_keybinding: Option<KeybindingSpec>,
    pub context: KeybindingContext,
}

impl PluginShortcutSpec {
    pub fn for_marker<M: CommandMarker>(
        plugin_id: &'static str,
        category: LocalizedText,
        label: LocalizedText,
    ) -> Self {
        Self {
            plugin_id,
            command_id: M::ID.to_owned(),
            category,
            label,
            default_keybinding: None,
            context: KeybindingContext::Global,
        }
    }

    pub fn with_default_keybinding(mut self, keybinding: KeybindingSpec) -> Self {
        self.context = keybinding.context;
        self.default_keybinding = Some(keybinding);
        self
    }

    pub fn with_context(mut self, context: KeybindingContext) -> Self {
        self.context = context;
        self
    }
}

/// Unified command descriptor registered statically or emitted dynamically by
/// plugins for both Command Palette and Keymap Engine consumption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: String,
    pub category: String,
    pub label: String,
    pub detail: Option<String>,
    pub icon: IconName,
    /// Optional custom SVG asset path (e.g. `"icons/gitlab.svg"`) overriding [`Self::icon`].
    pub icon_path: Option<String>,
    pub keywords: Vec<String>,
    pub disabled: bool,
    pub default_keybinding: Option<KeybindingSpec>,
    /// When `true`, executing this command from the Command Palette keeps the
    /// palette open in a loading state until the plugin invokes
    /// [`crate::PluginContext::finish_command_palette`].
    pub async_keep_open: bool,
}

impl CommandSpec {
    /// Constructs a [`CommandSpec`] whose ID is guaranteed at compile time to
    /// match the strongly-typed [`CommandMarker`] `M`.
    pub fn for_marker<M: CommandMarker>(
        category: impl Into<String>,
        label: impl Into<String>,
        icon: IconName,
    ) -> Self {
        Self::dynamic(M::ID, category, label, icon)
    }

    /// Constructs a [`CommandSpec`] with a runtime-generated command ID (for
    /// example, dynamic query-dependent command palette entries).
    pub fn dynamic(
        id: impl Into<String>,
        category: impl Into<String>,
        label: impl Into<String>,
        icon: IconName,
    ) -> Self {
        Self {
            id: id.into(),
            category: category.into(),
            label: label.into(),
            detail: None,
            icon,
            icon_path: None,
            keywords: Vec::new(),
            disabled: false,
            default_keybinding: None,
            async_keep_open: false,
        }
    }

    pub fn with_detail(mut self, detail: Option<String>) -> Self {
        self.detail = detail;
        self
    }

    pub fn with_icon_path(mut self, icon_path: impl Into<String>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    pub fn with_keywords(mut self, keywords: Vec<String>) -> Self {
        self.keywords = keywords;
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn with_default_keybinding(mut self, keybinding: KeybindingSpec) -> Self {
        self.default_keybinding = Some(keybinding);
        self
    }

    pub fn with_async_keep_open(mut self, async_keep_open: bool) -> Self {
        self.async_keep_open = async_keep_open;
        self
    }
}

/// Target surface for context menu contributions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuTarget {
    BranchItem,
}

/// Named UI extension slots where plugins may contribute action items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSlot {
    /// Action buttons rendered in the Hub header toolbar.
    HubHeader,
    /// Dropdown menu entries attached to the Hub "Open repository" split button
    /// (e.g. GitHub, GitLab, Remote SSH).
    HubOpenRepoDropdown,
    /// Action buttons rendered on the right side of the repository toolbar.
    RepoToolbar,
    /// Action items rendered inside a contextual popup menu.
    ContextMenu(MenuTarget),
}

/// Action button or menu item contributed to a [`UiSlot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiItemContribution {
    pub id: String,
    pub label: String,
    pub icon: IconName,
    /// Optional custom SVG asset path (e.g. `"icons/gitlab.svg"`) overriding [`Self::icon`].
    pub icon_path: Option<String>,
    pub tooltip: Option<String>,
    pub badge: Option<String>,
}

impl UiItemContribution {
    pub fn new(id: impl Into<String>, label: impl Into<String>, icon: IconName) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            icon_path: None,
            tooltip: None,
            badge: None,
        }
    }

    pub fn with_icon_path(mut self, icon_path: impl Into<String>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }
}

/// Container slots where plugins may mount full GPUI views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewSlot {
    /// Full-page navigation destination reachable from the left navigation rail (e.g. Activity).
    NavigationPage,
    /// Collapsible section inside the repository sidebar (e.g. PRs, Issues).
    SidebarSection,
    /// Custom widget rendered on the right side of the status bar (e.g. Desktop Pet).
    StatusBarWidget,
    /// Extra card rendered inside the Activity dashboard (e.g. Pet Growth Card).
    ActivityExtraCard,
    /// Custom header widget rendered at the top of a plugin-contributed settings page.
    SettingsPageHeader { page_id: &'static str },
    /// Dedicated section inside the commit/diff inspector header or panel (e.g. Review Bar).
    InspectorSection,
}

/// Callback rendering a plugin-contributed GPUI view inside a [`ViewSlot`].
pub type ViewRenderFn = Rc<dyn Fn(&PluginReadContext<'_>, &mut Window, &mut App) -> AnyElement>;

/// Optional predicate controlling whether a [`ViewContribution`] is currently
/// visible for the active read context. Defaults to always visible when `None`.
pub type ViewVisibilityFn = Rc<dyn Fn(&PluginReadContext<'_>) -> bool>;

/// Full GPUI view contribution registered into a [`ViewSlot`].
#[derive(Clone)]
pub struct ViewContribution {
    pub id: &'static str,
    pub plugin_id: &'static str,
    pub slot: ViewSlot,
    pub title: String,
    pub icon: IconName,
    pub order: i32,
    pub render: ViewRenderFn,
    pub is_visible: Option<ViewVisibilityFn>,
}

impl ViewContribution {
    pub fn with_visibility(
        mut self,
        predicate: impl Fn(&PluginReadContext<'_>) -> bool + 'static,
    ) -> Self {
        self.is_visible = Some(Rc::new(predicate));
        self
    }
}

/// Callback executing a registered command ID in O(1) dispatch time.
pub type CommandHandler = Rc<dyn Fn(PluginContext, &mut Window, &mut App)>;

/// Callback synthesizing context-dependent [`CommandSpec`]s for the Command Palette.
pub type DynamicCommandsFn = Rc<dyn Fn(&PluginReadContext<'_>) -> Vec<CommandSpec>>;

/// Optional 1-to-many extension trait for plugins that synthesize dynamic
/// Command Palette entries in response to the user's live query string (e.g.
/// pasting a GitHub/GitLab URL) and optionally execute them directly.
pub trait QueryCommandProvider: 'static {
    fn query_commands(&self, query: &str, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec>;

    fn execute_query_command(
        &self,
        _command_id: &str,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }
}

struct CommandSpecEntry {
    owner: Option<&'static str>,
    is_runtime: bool,
    spec: CommandSpec,
}

struct CommandHandlerEntry {
    owner: &'static str,
    is_runtime: bool,
    handler: CommandHandler,
}

struct DynamicCommandsEntry {
    owner: &'static str,
    is_runtime: bool,
    provider: DynamicCommandsFn,
}

struct QueryProviderEntry {
    owner: &'static str,
    is_runtime: bool,
    provider: Rc<dyn QueryCommandProvider>,
}

/// Host-provided 1-to-many command registry unifying static commands, dynamic
/// command providers, O(1) command handlers, and live query-command providers.
///
/// Exposed through [`crate::ServiceRegistry`] via [`CommandServiceKey`].
#[derive(Default)]
pub struct CommandRegistry {
    commands: RefCell<Vec<CommandSpecEntry>>,
    handlers: RefCell<HashMap<String, CommandHandlerEntry>>,
    dynamic_providers: RefCell<Vec<DynamicCommandsEntry>>,
    query_providers: RefCell<Vec<QueryProviderEntry>>,
}

/// Compatibility alias pointing at [`CommandRegistry`].
pub type CommandBus = CommandRegistry;

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, spec: CommandSpec) {
        self.insert_spec(spec, None, false);
    }

    /// Registers a static command spec attributed to `owner` (survives disable
    /// so wake-up commands and `ActivationPolicy::OnCommand` remain available).
    pub fn register_owned(&self, owner: &'static str, spec: CommandSpec) {
        self.insert_spec(spec, Some(owner), false);
    }

    /// Registers a runtime command spec attributed to `owner` (automatically
    /// reclaimed on deactivate).
    pub fn register_runtime(&self, owner: &'static str, spec: CommandSpec) {
        self.insert_spec(spec, Some(owner), true);
    }

    fn insert_spec(&self, spec: CommandSpec, owner: Option<&'static str>, is_runtime: bool) {
        let mut commands = self.commands.borrow_mut();
        if let Some(existing) = commands.iter_mut().find(|e| e.spec.id == spec.id) {
            existing.owner = owner;
            existing.is_runtime = is_runtime;
            existing.spec = spec;
        } else {
            commands.push(CommandSpecEntry {
                owner,
                is_runtime,
                spec,
            });
        }
    }

    /// Registers a static O(1) command handler (survives disable, e.g. wake commands).
    pub fn register_handler(
        &self,
        owner: &'static str,
        command_id: impl Into<String>,
        handler: CommandHandler,
    ) {
        self.handlers.borrow_mut().insert(
            command_id.into(),
            CommandHandlerEntry {
                owner,
                is_runtime: false,
                handler,
            },
        );
    }

    /// Registers a runtime O(1) command handler (reclaimed on deactivate).
    pub fn register_runtime_handler(
        &self,
        owner: &'static str,
        command_id: impl Into<String>,
        handler: CommandHandler,
    ) {
        self.handlers.borrow_mut().insert(
            command_id.into(),
            CommandHandlerEntry {
                owner,
                is_runtime: true,
                handler,
            },
        );
    }

    /// Registers a static dynamic-commands provider (survives disable).
    pub fn register_dynamic_provider(&self, owner: &'static str, provider: DynamicCommandsFn) {
        self.dynamic_providers
            .borrow_mut()
            .push(DynamicCommandsEntry {
                owner,
                is_runtime: false,
                provider,
            });
    }

    /// Registers a runtime dynamic-commands provider (reclaimed on deactivate).
    pub fn register_runtime_dynamic_provider(
        &self,
        owner: &'static str,
        provider: DynamicCommandsFn,
    ) {
        self.dynamic_providers
            .borrow_mut()
            .push(DynamicCommandsEntry {
                owner,
                is_runtime: true,
                provider,
            });
    }

    /// Registers a runtime [`QueryCommandProvider`] (reclaimed on deactivate).
    pub fn register_query_provider(
        &self,
        owner: &'static str,
        provider: Rc<dyn QueryCommandProvider>,
    ) {
        let mut providers = self.query_providers.borrow_mut();
        if let Some(existing) = providers.iter_mut().find(|e| e.owner == owner) {
            existing.is_runtime = true;
            existing.provider = provider;
        } else {
            providers.push(QueryProviderEntry {
                owner,
                is_runtime: true,
                provider,
            });
        }
    }

    /// Removes all runtime specs, handlers, dynamic providers, and query
    /// providers owned by `owner`, returning how many command specs were dropped.
    pub fn remove_runtime_by_owner(&self, owner: &str) -> usize {
        let mut commands = self.commands.borrow_mut();
        let before = commands.len();
        commands.retain(|e| !(e.owner == Some(owner) && e.is_runtime));
        let removed_specs = before - commands.len();
        drop(commands);

        self.handlers
            .borrow_mut()
            .retain(|_, e| !(e.owner == owner && e.is_runtime));
        self.dynamic_providers
            .borrow_mut()
            .retain(|e| !(e.owner == owner && e.is_runtime));
        self.query_providers
            .borrow_mut()
            .retain(|e| !(e.owner == owner && e.is_runtime));
        removed_specs
    }

    pub fn get(&self, id: &str) -> Option<CommandSpec> {
        self.commands
            .borrow()
            .iter()
            .find(|e| e.spec.id == id)
            .map(|e| e.spec.clone())
    }

    pub fn all(&self) -> Vec<CommandSpec> {
        self.commands
            .borrow()
            .iter()
            .map(|e| e.spec.clone())
            .collect()
    }

    pub fn keybindings(&self) -> Vec<(String, KeybindingSpec)> {
        self.commands
            .borrow()
            .iter()
            .filter_map(|e| {
                e.spec
                    .default_keybinding
                    .as_ref()
                    .map(|kb| (e.spec.id.clone(), kb.clone()))
            })
            .collect()
    }

    /// Collects static/runtime registered commands merged with all dynamic
    /// command providers (dynamic specs override static specs with the same ID).
    pub fn collect_commands(
        &self,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
        is_owner_callable: impl Fn(&str, bool) -> bool,
    ) -> Vec<CommandSpec> {
        let mut out: Vec<CommandSpec> = self
            .commands
            .borrow()
            .iter()
            .filter(|e| match e.owner {
                Some(owner) => is_owner_callable(owner, e.is_runtime),
                None => true,
            })
            .map(|e| e.spec.clone())
            .collect();
        let mut index_by_id: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(idx, c)| (c.id.clone(), idx))
            .collect();
        let providers: Vec<(&'static str, bool, DynamicCommandsFn)> = self
            .dynamic_providers
            .borrow()
            .iter()
            .map(|e| (e.owner, e.is_runtime, Rc::clone(&e.provider)))
            .collect();
        for (owner, is_runtime, provider) in providers {
            if !is_owner_callable(owner, is_runtime) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            for cmd in provider(&scoped_ctx) {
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

    /// Collects dynamic query-matched commands across all registered
    /// [`QueryCommandProvider`]s.
    pub fn collect_query_commands(
        &self,
        query: &str,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
    ) -> Vec<CommandSpec> {
        let providers: Vec<(&'static str, Rc<dyn QueryCommandProvider>)> = self
            .query_providers
            .borrow()
            .iter()
            .map(|e| (e.owner, Rc::clone(&e.provider)))
            .collect();
        let mut out = Vec::new();
        for (owner, provider) in providers {
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            out.extend(provider.query_commands(query, &scoped_ctx));
        }
        out
    }

    /// Dispatches `command_id` via O(1) handler lookup first, then falls back
    /// to registered [`QueryCommandProvider::execute_query_command`] handlers.
    pub fn dispatch(
        &self,
        command_id: &str,
        ctx: PluginContext,
        settings_store: &Rc<PluginSettingsStore>,
        is_owner_dispatchable: impl Fn(&str) -> bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let exact = self
            .handlers
            .borrow()
            .get(command_id)
            .map(|e| (e.owner, Rc::clone(&e.handler)));
        if let Some((owner, handler)) = exact {
            if is_owner_dispatchable(owner) {
                let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
                handler(scoped_ctx, window, cx);
                return true;
            }
            return false;
        }
        let query_providers: Vec<(&'static str, Rc<dyn QueryCommandProvider>)> = self
            .query_providers
            .borrow()
            .iter()
            .map(|e| (e.owner, Rc::clone(&e.provider)))
            .collect();
        for (owner, provider) in query_providers {
            if !is_owner_dispatchable(owner) {
                continue;
            }
            let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
            if provider.execute_query_command(command_id, scoped_ctx, window, cx) {
                return true;
            }
        }
        false
    }
}

/// [`ServiceKey`] for discovering the host's [`CommandRegistry`].
pub struct CommandServiceKey;
impl ServiceKey for CommandServiceKey {
    type Service = CommandRegistry;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PluginMenuContext, ServiceRegistry};
    use githunk_backend::{BackendRouter, CompositeBackendRouter};
    use githunk_core::RepoOrigin;
    use githunk_platform::{AppHost, NoopAppHost};
    use std::sync::Arc;

    struct DummyQueryProvider {
        prefix: &'static str,
        cmd_id: &'static str,
    }

    impl QueryCommandProvider for DummyQueryProvider {
        fn query_commands(&self, query: &str, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            if query.starts_with(self.prefix) {
                vec![CommandSpec::dynamic(
                    self.cmd_id,
                    "Test",
                    format!("Run {}", self.cmd_id),
                    IconName::Terminal,
                )]
            } else {
                Vec::new()
            }
        }
    }

    #[test]
    fn command_registry_merges_static_dynamic_and_query_commands_and_reclaims_runtime() {
        let reg = CommandRegistry::new();
        let store = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn AppHost> = Arc::new(NoopAppHost);
        let router: Rc<dyn BackendRouter> =
            Rc::new(CompositeBackendRouter::new(RepoOrigin::Local));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: &services,
            settings: store.read_view("host"),
            menu_context: PluginMenuContext::default(),
        };

        reg.register_owned(
            "p1",
            CommandSpec::dynamic("p1.static", "Cat", "Static", IconName::Globe),
        );
        reg.register_runtime(
            "p1",
            CommandSpec::dynamic("p1.rt", "Cat", "Runtime", IconName::Globe),
        );
        reg.register_runtime_dynamic_provider(
            "p1",
            Rc::new(|_| vec![CommandSpec::dynamic("p1.dyn", "Cat", "Dynamic", IconName::Globe)]),
        );
        reg.register_query_provider(
            "p1",
            Rc::new(DummyQueryProvider {
                prefix: "https://",
                cmd_id: "p1.url",
            }),
        );

        let all = reg.collect_commands(&ctx, &store, |_, _| true);
        let ids: Vec<&str> = all.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["p1.static", "p1.rt", "p1.dyn"]);
        assert_eq!(
            reg.collect_query_commands("https://example.com", &ctx, &store)
                .len(),
            1
        );

        assert_eq!(reg.remove_runtime_by_owner("p1"), 1);
        let after = reg.collect_commands(&ctx, &store, |_, _| true);
        let after_ids: Vec<&str> = after.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(after_ids, vec!["p1.static"]);
        assert!(
            reg.collect_query_commands("https://example.com", &ctx, &store)
                .is_empty()
        );
    }
}
