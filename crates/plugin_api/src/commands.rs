use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{AnyElement, App, Window};
use serde::{Deserialize, Serialize};

use crate::{LocalizedText, PluginReadContext};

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
    FileTreeItem,
    CommitRow,
    DiffSelection,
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
    /// Status items rendered on the left side of the status bar.
    StatusBarLeft,
    /// Action buttons / status items rendered on the right side of the status bar.
    StatusBarRight,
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
    /// Tab hosted inside the bottom panel dock (e.g. Terminal, AppLog, RepoLog, Reflog).
    BottomPanelTab,
    /// Full-page navigation destination reachable from the left navigation rail (e.g. Activity).
    NavigationPage,
    /// Collapsible section inside the repository sidebar (e.g. PRs, Issues).
    SidebarSection,
    /// Floating overlay layered above the main window (e.g. Desktop Pet FreeRoam).
    WindowOverlay,
    /// Custom widget rendered on the right side of the status bar (e.g. Desktop Pet).
    StatusBarWidget,
    /// Extra card rendered inside the Activity dashboard (e.g. Pet Growth Card).
    ActivityExtraCard,
    /// Custom header widget rendered at the top of a plugin-contributed settings page.
    SettingsPageHeader { page_id: &'static str },
    /// Dedicated section inside the commit/diff inspector header or panel (e.g. Review Bar).
    InspectorSection,
    /// Contextual banner displayed above the repository workspace (e.g. Branch Review Banner).
    RepoContextBanner,
}

/// Callback rendering a plugin-contributed GPUI view inside a [`ViewSlot`].
pub type ViewRenderFn = Rc<dyn Fn(&PluginReadContext<'_>, &mut Window, &mut App) -> AnyElement>;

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
}

/// Central command registry indexing statically declared plugin commands and
/// their default keybindings.
#[derive(Default)]
pub struct CommandBus {
    commands: Vec<CommandSpec>,
    index_by_id: HashMap<String, usize>,
    owners: HashMap<String, (&'static str, bool)>,
}

impl CommandBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: CommandSpec) {
        self.insert_with_owner(spec, None);
    }

    /// Registers a static command attributed to `owner`.
    pub fn register_owned(&mut self, owner: &'static str, spec: CommandSpec) {
        self.insert_with_owner(spec, Some((owner, false)));
    }

    /// Registers a runtime command attributed to `owner` that will be removed
    /// automatically when the plugin is deactivated.
    pub fn register_runtime(&mut self, owner: &'static str, spec: CommandSpec) {
        self.insert_with_owner(spec, Some((owner, true)));
    }

    fn insert_with_owner(&mut self, spec: CommandSpec, meta: Option<(&'static str, bool)>) {
        let id = spec.id.clone();
        if let Some(&idx) = self.index_by_id.get(&id) {
            self.commands[idx] = spec;
        } else {
            let idx = self.commands.len();
            self.index_by_id.insert(id.clone(), idx);
            self.commands.push(spec);
        }
        if let Some(m) = meta {
            self.owners.insert(id, m);
        } else {
            self.owners.remove(&id);
        }
    }

    /// Removes all runtime commands owned by `owner`, returning how many were removed.
    pub fn remove_runtime_by_owner(&mut self, owner: &str) -> usize {
        let mut removed = 0;
        self.commands.retain(|cmd| {
            let drop_it = self
                .owners
                .get(&cmd.id)
                .is_some_and(|(o, is_runtime)| *o == owner && *is_runtime);
            if drop_it {
                self.owners.remove(&cmd.id);
                removed += 1;
            }
            !drop_it
        });
        if removed > 0 {
            self.index_by_id.clear();
            for (idx, cmd) in self.commands.iter().enumerate() {
                self.index_by_id.insert(cmd.id.clone(), idx);
            }
        }
        removed
    }

    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.index_by_id.get(id).map(|&idx| &self.commands[idx])
    }

    pub fn all(&self) -> &[CommandSpec] {
        &self.commands
    }

    pub fn keybindings(&self) -> Vec<(&str, &KeybindingSpec)> {
        self.commands
            .iter()
            .filter_map(|cmd| {
                cmd.default_keybinding
                    .as_ref()
                    .map(|kb| (cmd.id.as_str(), kb))
            })
            .collect()
    }
}
