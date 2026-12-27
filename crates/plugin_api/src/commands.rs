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

/// Declarative keybinding specification attached to a shortcut or command.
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
pub trait CommandMarker: 'static {
    const ID: &'static str;
}

/// Customizable keyboard shortcut contributed by a plugin and displayed in the
/// native Shortcuts settings page grouped by [`Self::category`].
///
/// `plugin_id` is populated automatically by `PluginRegistrar::register_shortcut`
/// and `ActivePluginRegistrar::register_shortcut`.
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
    pub fn for_marker<M: CommandMarker>(category: LocalizedText, label: LocalizedText) -> Self {
        Self {
            plugin_id: "",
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

/// Unified command descriptor emitted by [`CommandProvider`]s for Command
/// Palette consumption.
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
    /// Optional stable MRU key override (for preserving legacy Command Palette
    /// MRU ordering when commands migrate from shell actions to plugins).
    pub mru_key: Option<String>,
    /// When `true`, executing this command from the Command Palette keeps the
    /// palette open in a loading state until the plugin invokes
    /// [`crate::PluginContext::finish_command_palette`].
    pub async_keep_open: bool,
}

impl CommandSpec {
    pub fn for_marker<M: CommandMarker>(
        category: impl Into<String>,
        label: impl Into<String>,
        icon: IconName,
    ) -> Self {
        Self::dynamic(M::ID, category, label, icon)
    }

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
            mru_key: None,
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

    pub fn with_mru_key(mut self, mru_key: impl Into<String>) -> Self {
        self.mru_key = Some(mru_key.into());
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
    Commit,
    WorkspaceItem,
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
    pub primary_in_code_menu: bool,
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
            primary_in_code_menu: false,
        }
    }

    pub fn with_icon_path(mut self, icon_path: impl Into<String>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    pub fn with_primary_in_code_menu(mut self, primary: bool) -> Self {
        self.primary_in_code_menu = primary;
        self
    }
}

/// Container slots where plugins may mount full GPUI views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewSlot {
    /// Full-page navigation destination reachable from the Hub left navigation rail (e.g. Activity).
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
    /// Tab mounted in the bottom drawer alongside RepoLog / Reflog / AppLog.
    BottomPanelTab,
}

/// Callback rendering a plugin-contributed GPUI view inside a [`ViewSlot`].
pub type ViewRenderFn = Rc<dyn Fn(&PluginReadContext<'_>, &mut Window, &mut App) -> AnyElement>;

/// Optional callback invoked when the host activates or restores focus to a
/// contributed view (for example, switching to a [`ViewSlot::BottomPanelTab`]).
pub type ViewActivateFn = Rc<dyn Fn(&PluginReadContext<'_>, &mut Window, &mut App)>;

/// Optional predicate controlling whether a [`ViewContribution`] is currently
/// visible for the active read context. Defaults to always visible when `None`.
pub type ViewVisibilityFn = Rc<dyn Fn(&PluginReadContext<'_>) -> bool>;

/// Header + body pair returned by a collapsible pane view (such as a
/// [`ViewSlot::InspectorSection`] plugin participating in the host's accordion
/// pane stack).
pub struct ViewPaneParts {
    pub header: AnyElement,
    pub body: AnyElement,
    pub expanded: bool,
    pub min_height: f32,
}

/// Callback rendering a [`ViewContribution`] as a collapsible accordion pane.
/// Returning `None` hides the pane for the current context.
pub type ViewPaneRenderFn =
    Rc<dyn Fn(&PluginReadContext<'_>, &mut Window, &mut App) -> Option<ViewPaneParts>>;

/// Optional header controls contributed by a [`ViewSlot::NavigationPage`] when
/// hosted inside a unified window title bar (e.g. vertical tab bar mode).
pub struct ViewHeaderParts {
    pub subtitle: Option<String>,
    pub actions: Vec<AnyElement>,
}

/// Callback invoked by the host when rendering a [`ViewSlot::NavigationPage`]
/// to hoist its top toolbar into the unified title bar (`hoisted = true`) or
/// restore its in-page header (`hoisted = false`).
pub type ViewHeaderRenderFn =
    Rc<dyn Fn(bool, &PluginReadContext<'_>, &mut Window, &mut App) -> Option<ViewHeaderParts>>;

/// Full GPUI view contribution registered into a [`ViewSlot`].
///
/// `plugin_id` is populated automatically by `PluginRegistrar::register_view`
/// and `ActivePluginRegistrar::register_view`.
#[derive(Clone)]
pub struct ViewContribution {
    pub id: &'static str,
    pub plugin_id: &'static str,
    pub slot: ViewSlot,
    pub title: String,
    pub localized_title: Option<LocalizedText>,
    pub debug_selector: Option<&'static str>,
    pub icon: IconName,
    pub order: i32,
    pub render: ViewRenderFn,
    pub on_activate: Option<ViewActivateFn>,
    pub pane_render: Option<ViewPaneRenderFn>,
    pub header_render: Option<ViewHeaderRenderFn>,
    pub is_visible: Option<ViewVisibilityFn>,
}

impl ViewContribution {
    pub fn new(
        id: &'static str,
        slot: ViewSlot,
        title: impl Into<String>,
        icon: IconName,
        render: ViewRenderFn,
    ) -> Self {
        Self {
            id,
            plugin_id: "",
            slot,
            title: title.into(),
            localized_title: None,
            debug_selector: None,
            icon,
            order: 0,
            render,
            on_activate: None,
            pane_render: None,
            header_render: None,
            is_visible: None,
        }
    }

    pub fn with_debug_selector(mut self, selector: &'static str) -> Self {
        self.debug_selector = Some(selector);
        self
    }

    pub fn with_on_activate(mut self, on_activate: ViewActivateFn) -> Self {
        self.on_activate = Some(on_activate);
        self
    }

    pub fn with_pane_render(mut self, render: ViewPaneRenderFn) -> Self {
        self.pane_render = Some(render);
        self
    }

    pub fn with_header_render(mut self, render: ViewHeaderRenderFn) -> Self {
        self.header_render = Some(render);
        self
    }

    pub fn with_localized_title(mut self, title: LocalizedText) -> Self {
        self.localized_title = Some(title);
        self
    }

    pub fn resolved_title<'a>(&'a self, locale: &str) -> &'a str {
        if let Some(localized) = &self.localized_title {
            localized.resolve(locale)
        } else {
            &self.title
        }
    }

    pub fn render_isolated(
        &self,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        use gpui_kit::IntoElement as _;

        crate::host::run_isolated(self.plugin_id, "view.render", || {
            (self.render)(ctx, window, cx)
        })
        .unwrap_or_else(|_| gpui_kit::div().into_any_element())
    }

    pub fn activate_isolated(
        &self,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(on_activate) = self.on_activate.as_ref() {
            let _ = crate::host::run_isolated(self.plugin_id, "view.on_activate", || {
                on_activate(ctx, window, cx)
            });
        }
    }

    pub fn render_pane_isolated(
        &self,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<ViewPaneParts> {
        let render = self.pane_render.as_ref()?;
        crate::host::run_isolated(self.plugin_id, "view.pane_render", || {
            render(ctx, window, cx)
        })
        .ok()
        .flatten()
    }

    pub fn render_header_isolated(
        &self,
        hoisted: bool,
        ctx: &PluginReadContext<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<ViewHeaderParts> {
        let render = self.header_render.as_ref()?;
        crate::host::run_isolated(self.plugin_id, "view.header_render", || {
            render(hoisted, ctx, window, cx)
        })
        .ok()
        .flatten()
    }

    pub fn with_order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn with_visibility(
        mut self,
        predicate: impl Fn(&PluginReadContext<'_>) -> bool + 'static,
    ) -> Self {
        self.is_visible = Some(Rc::new(predicate));
        self
    }
}

/// Unified 1-to-many command extension point implemented by plugins to both
/// expose commands (static, context-dependent, or live-query) and execute them.
///
/// Registered via `PluginRegistrar::register_command_provider` (static,
/// survives disable) or `ActivePluginRegistrar::register_command_provider`
/// (runtime, automatically reclaimed on deactivate).
pub trait CommandProvider: 'static {
    /// Commands shown in the Command Palette for the current read context.
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Live query-matched commands synthesized from the user's Command Palette
    /// input (for example, pasting a remote repository URL).
    fn query_commands(&self, _query: &str, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        Vec::new()
    }

    /// Executes `command_id` (from Command Palette, keybindings, [`UiSlot`],
    /// or context menus). Returns `true` if handled.
    fn execute(
        &self,
        _command_id: &str,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        false
    }
}

#[derive(Default)]
struct PluginCommandProviders {
    static_provider: Option<Rc<dyn CommandProvider>>,
    runtime_provider: Option<Rc<dyn CommandProvider>>,
}

/// Host-provided 1-to-many command registry backed by O(1) `plugin_id` and
/// `command_id -> owner` indices.
///
/// Exposed through [`crate::ServiceRegistry`] via [`CommandServiceKey`].
#[derive(Default)]
pub struct CommandRegistry {
    providers_by_plugin: RefCell<HashMap<&'static str, PluginCommandProviders>>,
    plugin_order: RefCell<Vec<&'static str>>,
    owner_by_command_id: RefCell<HashMap<String, &'static str>>,
}

/// Compatibility alias pointing at [`CommandRegistry`].
pub type CommandBus = CommandRegistry;

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static [`CommandProvider`] attributed to `owner` (survives
    /// disable so wake-up commands and `ActivationPolicy::OnCommand` remain available).
    pub(crate) fn register_static_provider(
        &self,
        owner: &'static str,
        provider: Rc<dyn CommandProvider>,
    ) {
        let mut map = self.providers_by_plugin.borrow_mut();
        if !map.contains_key(owner) {
            self.plugin_order.borrow_mut().push(owner);
        }
        map.entry(owner).or_default().static_provider = Some(provider);
    }

    /// Registers a runtime [`CommandProvider`] attributed to `owner`
    /// (automatically reclaimed on deactivate or failed activation).
    pub(crate) fn register_runtime_provider(
        &self,
        owner: &'static str,
        provider: Rc<dyn CommandProvider>,
    ) {
        let mut map = self.providers_by_plugin.borrow_mut();
        if !map.contains_key(owner) {
            self.plugin_order.borrow_mut().push(owner);
        }
        map.entry(owner).or_default().runtime_provider = Some(provider);
    }

    /// Removes the runtime [`CommandProvider`] owned by `owner` and invalidates
    /// cached command-ID routing entries attributed to `owner`.
    pub(crate) fn remove_runtime_by_owner(&self, owner: &str) -> bool {
        let removed = self
            .providers_by_plugin
            .borrow_mut()
            .get_mut(owner)
            .and_then(|slot| slot.runtime_provider.take())
            .is_some();
        self.owner_by_command_id
            .borrow_mut()
            .retain(|_, cached_owner| *cached_owner != owner);
        removed
    }

    /// Removes both static and runtime [`CommandProvider`]s owned by `owner`.
    pub(crate) fn remove_all_by_owner(&self, owner: &str) -> bool {
        let removed = self
            .providers_by_plugin
            .borrow_mut()
            .remove(owner)
            .is_some();
        if removed {
            self.plugin_order.borrow_mut().retain(|&id| id != owner);
            self.owner_by_command_id
                .borrow_mut()
                .retain(|_, cached_owner| *cached_owner != owner);
        }
        removed
    }

    /// Returns `true` if `owner` has a registered static or runtime provider.
    pub fn has_provider(&self, owner: &str) -> bool {
        self.providers_by_plugin
            .borrow()
            .get(owner)
            .is_some_and(|p| p.static_provider.is_some() || p.runtime_provider.is_some())
    }

    /// Returns `true` if `command_id` is currently cached in the O(1) owner index.
    pub fn cached_owner(&self, command_id: &str) -> Option<&'static str> {
        self.owner_by_command_id.borrow().get(command_id).copied()
    }

    fn snapshot_providers(&self) -> Vec<(&'static str, PluginCommandProviders)> {
        let order = self.plugin_order.borrow();
        let map = self.providers_by_plugin.borrow();
        order
            .iter()
            .filter_map(|&owner| {
                let entry = map.get(owner)?;
                Some((
                    owner,
                    PluginCommandProviders {
                        static_provider: entry.static_provider.as_ref().map(Rc::clone),
                        runtime_provider: entry.runtime_provider.as_ref().map(Rc::clone),
                    },
                ))
            })
            .collect()
    }

    /// Collects commands across all registered [`CommandProvider`]s whose owner
    /// passes `is_owner_callable(owner, is_runtime)`, automatically populating
    /// the O(1) `command_id -> owner` routing index.
    pub fn collect_commands(
        &self,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
        is_owner_callable: impl Fn(&str, bool) -> bool,
    ) -> Vec<CommandSpec> {
        let snapshot = self.snapshot_providers();
        let mut out: Vec<CommandSpec> = Vec::new();
        let mut index_by_id: HashMap<String, usize> = HashMap::new();
        let mut new_owner_links: Vec<(String, &'static str)> = Vec::new();

        for (owner, entry) in snapshot {
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            if let Some(provider) = entry.static_provider
                && is_owner_callable(owner, false)
            {
                for cmd in std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    provider.commands(&scoped_ctx)
                }))
                .unwrap_or_else(|payload| {
                    log::error!(
                        "plugin '{owner}' panicked during CommandProvider::commands: {}",
                        panic_message(payload)
                    );
                    Vec::new()
                }) {
                    if let Some(&idx) = index_by_id.get(&cmd.id) {
                        let existing_owner = new_owner_links
                            .iter()
                            .find(|(id, _)| id == &cmd.id)
                            .map(|(_, o)| *o);
                        if existing_owner != Some(owner) {
                            log::warn!(
                                "plugin '{owner}' tried to register duplicate command id '{}' owned by '{}'; keeping first",
                                cmd.id,
                                existing_owner.unwrap_or("unknown")
                            );
                            continue;
                        }
                        out[idx] = cmd;
                    } else {
                        new_owner_links.push((cmd.id.clone(), owner));
                        let idx = out.len();
                        index_by_id.insert(cmd.id.clone(), idx);
                        out.push(cmd);
                    }
                }
            }
            if let Some(provider) = entry.runtime_provider
                && is_owner_callable(owner, true)
            {
                for cmd in std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    provider.commands(&scoped_ctx)
                }))
                .unwrap_or_else(|payload| {
                    log::error!(
                        "plugin '{owner}' panicked during CommandProvider::commands: {}",
                        panic_message(payload)
                    );
                    Vec::new()
                }) {
                    if let Some(&idx) = index_by_id.get(&cmd.id) {
                        let existing_owner = new_owner_links
                            .iter()
                            .find(|(id, _)| id == &cmd.id)
                            .map(|(_, o)| *o);
                        if existing_owner != Some(owner) {
                            log::warn!(
                                "plugin '{owner}' tried to register duplicate command id '{}' owned by '{}'; keeping first",
                                cmd.id,
                                existing_owner.unwrap_or("unknown")
                            );
                            continue;
                        }
                        out[idx] = cmd;
                    } else {
                        new_owner_links.push((cmd.id.clone(), owner));
                        let idx = out.len();
                        index_by_id.insert(cmd.id.clone(), idx);
                        out.push(cmd);
                    }
                }
            }
        }

        let mut owner_index = self.owner_by_command_id.borrow_mut();
        for (id, owner) in new_owner_links {
            owner_index.insert(id, owner);
        }
        out
    }

    /// Collects live query-matched commands across all callable
    /// [`CommandProvider`]s, caching each emitted `command_id -> owner` for O(1)
    /// subsequent execution.
    pub fn collect_query_commands(
        &self,
        query: &str,
        ctx: &PluginReadContext<'_>,
        settings_store: &Rc<PluginSettingsStore>,
        is_owner_callable: impl Fn(&str, bool) -> bool,
    ) -> Vec<CommandSpec> {
        let snapshot = self.snapshot_providers();
        let mut out = Vec::new();
        let mut new_owner_links: Vec<(String, &'static str)> = Vec::new();
        for (owner, entry) in snapshot {
            let scoped_ctx = ctx.with_settings(settings_store.read_view(owner));
            if let Some(provider) = entry.runtime_provider
                && is_owner_callable(owner, true)
            {
                for cmd in std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    provider.query_commands(query, &scoped_ctx)
                }))
                .unwrap_or_else(|payload| {
                    log::error!(
                        "plugin '{owner}' panicked during CommandProvider::query_commands: {}",
                        panic_message(payload)
                    );
                    Vec::new()
                }) {
                    new_owner_links.push((cmd.id.clone(), owner));
                    out.push(cmd);
                }
            }
            if let Some(provider) = entry.static_provider
                && is_owner_callable(owner, false)
            {
                for cmd in std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    provider.query_commands(query, &scoped_ctx)
                }))
                .unwrap_or_else(|payload| {
                    log::error!(
                        "plugin '{owner}' panicked during CommandProvider::query_commands: {}",
                        panic_message(payload)
                    );
                    Vec::new()
                }) {
                    new_owner_links.push((cmd.id.clone(), owner));
                    out.push(cmd);
                }
            }
        }
        let mut owner_index = self.owner_by_command_id.borrow_mut();
        for (id, owner) in new_owner_links {
            owner_index.insert(id, owner);
        }
        out
    }

    fn try_execute_for_owner(
        &self,
        owner: &'static str,
        command_id: &str,
        ctx: &PluginContext,
        settings_store: &Rc<PluginSettingsStore>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let (runtime_p, static_p) = {
            let map = self.providers_by_plugin.borrow();
            let Some(entry) = map.get(owner) else {
                return false;
            };
            (
                entry.runtime_provider.as_ref().map(Rc::clone),
                entry.static_provider.as_ref().map(Rc::clone),
            )
        };
        if let Some(provider) = runtime_p {
            let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                provider.execute(command_id, scoped_ctx, window, cx)
            }))
            .unwrap_or_else(|payload| {
                log::error!(
                    "plugin '{owner}' panicked during CommandProvider::execute('{command_id}'): {}",
                    panic_message(payload)
                );
                false
            });
            if handled {
                return true;
            }
        }
        if let Some(provider) = static_p {
            let scoped_ctx = ctx.with_settings(settings_store.scoped(owner));
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                provider.execute(command_id, scoped_ctx, window, cx)
            }))
            .unwrap_or_else(|payload| {
                log::error!(
                    "plugin '{owner}' panicked during CommandProvider::execute('{command_id}'): {}",
                    panic_message(payload)
                );
                false
            });
            if handled {
                return true;
            }
        }
        false
    }

    /// Dispatches `command_id` using O(1) routing:
    /// 1. Cached `owner_by_command_id` lookup -> O(1) `providers_by_plugin[owner]`
    /// 2. Namespace prefix `command_id.split_once('.')` -> O(1) `providers_by_plugin[prefix]`
    /// 3. Fallback scan across remaining providers (caches owner on hit so
    ///    subsequent invocations are O(1)).
    pub fn dispatch(
        &self,
        command_id: &str,
        ctx: PluginContext,
        settings_store: &Rc<PluginSettingsStore>,
        is_owner_dispatchable: impl Fn(&str) -> bool,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let mut tried_a: Option<&'static str> = None;
        let mut tried_b: Option<&'static str> = None;

        // 1. O(1) cached owner lookup.
        if let Some(owner) = self.owner_by_command_id.borrow().get(command_id).copied() {
            tried_a = Some(owner);
            if is_owner_dispatchable(owner)
                && self.try_execute_for_owner(owner, command_id, &ctx, settings_store, window, cx)
            {
                return true;
            }
        }

        // 2. O(1) namespace prefix lookup (`<plugin_id>.<action>`).
        if let Some((prefix, _)) = command_id.split_once('.') {
            let prefix_owner = self
                .providers_by_plugin
                .borrow()
                .get_key_value(prefix)
                .map(|(&k, _)| k);
            if let Some(owner) = prefix_owner
                && tried_a != Some(owner)
            {
                tried_b = Some(owner);
                if is_owner_dispatchable(owner)
                    && self.try_execute_for_owner(
                        owner,
                        command_id,
                        &ctx,
                        settings_store,
                        window,
                        cx,
                    )
                {
                    self.owner_by_command_id
                        .borrow_mut()
                        .insert(command_id.to_owned(), owner);
                    return true;
                }
            }
        }

        // 3. Fallback scan for non-prefixed command IDs (cached on first hit).
        let owners: Vec<&'static str> = self.plugin_order.borrow().clone();
        for owner in owners {
            if tried_a == Some(owner) || tried_b == Some(owner) || !is_owner_dispatchable(owner) {
                continue;
            }
            if self.try_execute_for_owner(owner, command_id, &ctx, settings_store, window, cx) {
                self.owner_by_command_id
                    .borrow_mut()
                    .insert(command_id.to_owned(), owner);
                return true;
            }
        }

        log::debug!("unhandled plugin command: {command_id}");
        false
    }
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_owned()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "unknown plugin panic".to_owned()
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

    struct DummyProvider {
        static_id: Option<&'static str>,
        query_prefix: Option<&'static str>,
        query_id: Option<&'static str>,
    }

    impl CommandProvider for DummyProvider {
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            self.static_id
                .into_iter()
                .map(|id| CommandSpec::dynamic(id, "Test", id, IconName::Globe))
                .collect()
        }

        fn query_commands(&self, query: &str, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            if let (Some(prefix), Some(id)) = (self.query_prefix, self.query_id)
                && query.starts_with(prefix)
            {
                return vec![CommandSpec::dynamic(
                    id,
                    "Test",
                    format!("Run {id}"),
                    IconName::Terminal,
                )];
            }
            Vec::new()
        }
    }

    #[test]
    fn command_registry_merges_static_runtime_and_query_commands_and_caches_owners() {
        let reg = CommandRegistry::new();
        let store = Rc::new(PluginSettingsStore::default());
        let host: Arc<dyn AppHost> = Arc::new(NoopAppHost);
        let router: Rc<dyn BackendRouter> = Rc::new(CompositeBackendRouter::new(RepoOrigin::Local));
        let services = Rc::new(ServiceRegistry::new());
        let ctx = PluginReadContext {
            active_repo: None,
            host: &host,
            router: &router,
            services: services.read_view(),
            settings: store.read_view("host"),
            menu_context: PluginMenuContext::default(),
        };

        reg.register_static_provider(
            "p1",
            Rc::new(DummyProvider {
                static_id: Some("p1.static"),
                query_prefix: None,
                query_id: None,
            }),
        );
        reg.register_runtime_provider(
            "p1",
            Rc::new(DummyProvider {
                static_id: Some("p1.rt"),
                query_prefix: Some("https://"),
                query_id: Some("p1.url"),
            }),
        );

        let all = reg.collect_commands(&ctx, &store, |_, _| true);
        let ids: Vec<&str> = all.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["p1.static", "p1.rt"]);
        assert_eq!(reg.cached_owner("p1.rt"), Some("p1"));
        assert_eq!(
            reg.collect_query_commands("https://example.com", &ctx, &store, |_, _| true)
                .len(),
            1
        );
        assert_eq!(reg.cached_owner("p1.url"), Some("p1"));

        assert!(reg.remove_runtime_by_owner("p1"));
        assert_eq!(reg.cached_owner("p1.rt"), None);
        let after = reg.collect_commands(&ctx, &store, |_, _| true);
        let after_ids: Vec<&str> = after.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(after_ids, vec!["p1.static"]);
        assert!(
            reg.collect_query_commands("https://example.com", &ctx, &store, |_, _| true)
                .is_empty()
        );
    }
}
