use std::cell::RefCell;
use std::collections::BTreeMap;

use gpui_kit::assets::IconName;
use serde::Serialize;
use serde_json::Value;

/// Self-contained localized text carried by plugin settings and shortcut
/// declarations so plugins stay decoupled from host locale bundles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalizedText {
    Plain(String),
    Localized(BTreeMap<String, String>),
}

impl LocalizedText {
    pub fn plain(text: impl Into<String>) -> Self {
        Self::Plain(text.into())
    }

    pub fn bilingual(en: impl Into<String>, zh_cn: impl Into<String>) -> Self {
        let mut map = BTreeMap::new();
        map.insert("en".to_owned(), en.into());
        map.insert("zh-CN".to_owned(), zh_cn.into());
        Self::Localized(map)
    }

    pub fn with(mut self, locale: impl Into<String>, text: impl Into<String>) -> Self {
        match &mut self {
            Self::Plain(existing) => {
                let mut map = BTreeMap::new();
                map.insert("en".to_owned(), std::mem::take(existing));
                map.insert(locale.into(), text.into());
                self = Self::Localized(map);
            }
            Self::Localized(map) => {
                map.insert(locale.into(), text.into());
            }
        }
        self
    }

    /// Resolves the best matching string for `locale` (exact match, normalized
    /// case-insensitive match, primary language prefix match, `"en"` fallback,
    /// then first entry).
    pub fn resolve(&self, locale: &str) -> &str {
        match self {
            Self::Plain(text) => text.as_str(),
            Self::Localized(map) => {
                if let Some(exact) = map.get(locale) {
                    return exact.as_str();
                }
                let normalized = locale.replace('_', "-").to_ascii_lowercase();
                if let Some((_, val)) = map
                    .iter()
                    .find(|(k, _)| k.replace('_', "-").to_ascii_lowercase() == normalized)
                {
                    return val.as_str();
                }
                let primary = normalized.split('-').next().unwrap_or("");
                if !primary.is_empty()
                    && let Some((_, val)) = map.iter().find(|(k, _)| {
                        k.replace('_', "-").to_ascii_lowercase().split('-').next() == Some(primary)
                    })
                {
                    return val.as_str();
                }
                if let Some(en) = map.get("en") {
                    return en.as_str();
                }
                map.values().next().map(String::as_str).unwrap_or("")
            }
        }
    }

    /// Returns all localized variants for cross-language search indexing.
    pub fn all_texts(&self) -> Vec<String> {
        match self {
            Self::Plain(text) => vec![text.clone()],
            Self::Localized(map) => map.values().cloned().collect(),
        }
    }
}

impl From<&str> for LocalizedText {
    fn from(value: &str) -> Self {
        Self::Plain(value.to_owned())
    }
}

impl From<String> for LocalizedText {
    fn from(value: String) -> Self {
        Self::Plain(value)
    }
}

/// Target native settings page where a plugin's settings section is injected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SettingsPlacement {
    #[default]
    General,
    Repository,
    Shortcuts,
    /// Contributes a dedicated native top-level sidebar page (without exposing
    /// an internal "Plugins" bucket). Multiple sections sharing the same `id`
    /// merge into groups on that page in `order` sequence.
    Page {
        id: String,
        title: LocalizedText,
        description: Option<LocalizedText>,
        icon: Option<IconName>,
    },
}

/// Declarative option for a `Select` setting field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingOption {
    pub value: String,
    pub label: LocalizedText,
}

/// Supported declarative field types for auto-rendered plugin settings UI.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingFieldKind {
    Bool {
        default: bool,
    },
    String {
        default: String,
        placeholder: Option<LocalizedText>,
    },
    TextArea {
        default: String,
        placeholder: Option<LocalizedText>,
        rows: u32,
    },
    Select {
        default: String,
        options: Vec<SettingOption>,
    },
    Number {
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
    },
    Secret {
        placeholder: Option<LocalizedText>,
    },
    Directory {
        default: String,
        placeholder: Option<LocalizedText>,
    },
}

/// Single setting field declared by a plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingFieldSpec {
    pub key: String,
    pub label: LocalizedText,
    pub description: Option<LocalizedText>,
    pub kind: SettingFieldKind,
}

/// Declarative settings section contributed by a plugin into a native host
/// settings page or a dedicated native top-level sidebar page.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsSectionSpec {
    pub plugin_id: &'static str,
    pub placement: SettingsPlacement,
    pub order: i32,
    pub title: LocalizedText,
    pub description: Option<LocalizedText>,
    pub fields: Vec<SettingFieldSpec>,
}

/// Builds a namespace-isolated Keychain secret key for a plugin so plugins
/// never collide in [`githunk_platform::AppHost::get_secret`].
pub fn plugin_secret_key(plugin_id: &str, key: &str) -> String {
    format!("plugin:{plugin_id}:{key}")
}

/// Compile-time strongly-typed key for a plugin setting.
///
/// Binds the owning plugin namespace, setting key, and Rust value type
/// together so reading/writing plugin settings never suffers from string typos
/// or mismatched JSON value types.
pub trait SettingKey: 'static {
    const PLUGIN_ID: &'static str;
    const KEY: &'static str;
    type Value: Serialize + serde::de::DeserializeOwned;
}

use std::rc::Rc;

/// Read-only trait implemented by both [`PluginSettingsView`] and
/// [`PluginSettingsScope`] so helper functions like `load_*_settings` can
/// accept either a read-only view or a read-write scope without boilerplate.
pub trait PluginSettingsRead {
    fn plugin_id(&self) -> &'static str;
    fn get(&self, key: &str) -> Option<Value>;
    fn get_typed<K: SettingKey>(&self) -> Option<K::Value>;
    fn revision(&self) -> u64 {
        0
    }
}

/// Read-only, namespace-isolated view into a single plugin's settings
/// (`plugins.<plugin_id>`). Plugins cannot read or mutate other plugins'
/// namespaces or obtain the full host snapshot.
#[derive(Clone)]
pub struct PluginSettingsView {
    store: Rc<PluginSettingsStore>,
    plugin_id: &'static str,
}

impl PluginSettingsRead for PluginSettingsView {
    fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    fn get(&self, key: &str) -> Option<Value> {
        self.store.get(self.plugin_id, key)
    }

    fn get_typed<K: SettingKey>(&self) -> Option<K::Value> {
        PluginSettingsView::get_typed::<K>(self)
    }

    fn revision(&self) -> u64 {
        self.store.revision()
    }
}

impl PluginSettingsView {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.store.get(self.plugin_id, key)
    }

    pub fn get_typed<K: SettingKey>(&self) -> Option<K::Value> {
        if K::PLUGIN_ID != self.plugin_id {
            log::warn!(
                "plugin '{}' attempted to read setting '{}' belonging to '{}'",
                self.plugin_id,
                K::KEY,
                K::PLUGIN_ID
            );
            return None;
        }
        self.store.get_typed::<K>()
    }
}

/// Read-write, namespace-isolated handle into a single plugin's settings
/// (`plugins.<plugin_id>`). Plugins can only inspect and modify keys under
/// their own `plugin_id`.
#[derive(Clone)]
pub struct PluginSettingsScope {
    store: Rc<PluginSettingsStore>,
    plugin_id: &'static str,
    active_token: Option<std::rc::Rc<std::cell::Cell<bool>>>,
}

impl PluginSettingsRead for PluginSettingsScope {
    fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    fn get(&self, key: &str) -> Option<Value> {
        self.store.get(self.plugin_id, key)
    }

    fn get_typed<K: SettingKey>(&self) -> Option<K::Value> {
        PluginSettingsScope::get_typed::<K>(self)
    }

    fn revision(&self) -> u64 {
        self.store.revision()
    }
}

impl PluginSettingsScope {
    pub fn plugin_id(&self) -> &'static str {
        self.plugin_id
    }

    pub fn read_only(&self) -> PluginSettingsView {
        PluginSettingsView {
            store: Rc::clone(&self.store),
            plugin_id: self.plugin_id,
        }
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.store.get(self.plugin_id, key)
    }

    pub fn get_typed<K: SettingKey>(&self) -> Option<K::Value> {
        if K::PLUGIN_ID != self.plugin_id {
            log::warn!(
                "plugin '{}' attempted to read setting '{}' belonging to '{}'",
                self.plugin_id,
                K::KEY,
                K::PLUGIN_ID
            );
            return None;
        }
        self.store.get_typed::<K>()
    }

    pub(crate) fn with_active_token(
        mut self,
        active_token: std::rc::Rc<std::cell::Cell<bool>>,
    ) -> Self {
        self.active_token = Some(active_token);
        self
    }

    pub fn set(&self, key: &str, value: Value) {
        if self.active_token.as_ref().is_some_and(|t| !t.get()) {
            return;
        }
        self.store.set(self.plugin_id, key, value);
    }

    pub fn set_typed<K: SettingKey>(&self, value: &K::Value) -> Result<(), serde_json::Error> {
        if self.active_token.as_ref().is_some_and(|t| !t.get()) {
            return Ok(());
        }
        if K::PLUGIN_ID != self.plugin_id {
            log::warn!(
                "plugin '{}' attempted to write setting '{}' belonging to '{}'",
                self.plugin_id,
                K::KEY,
                K::PLUGIN_ID
            );
            return Ok(());
        }
        self.store.set_typed::<K>(value)
    }
}

/// Namespace-isolated runtime store for plugin settings (`plugins.<plugin_id>`),
/// backed by `BTreeMap<String, serde_json::Value>` for clean JSON persistence.
///
/// Owned by the host (`PluginHost` / `AppShell`); individual plugins receive
/// [`PluginSettingsScope`] or [`PluginSettingsView`] bound to their own
/// `plugin_id` so they cannot read or tamper with other plugins' settings.
#[derive(Default)]
pub struct PluginSettingsStore {
    values: RefCell<BTreeMap<String, Value>>,
    revision: std::cell::Cell<u64>,
}

impl PluginSettingsStore {
    pub fn new(initial: BTreeMap<String, Value>) -> Self {
        Self {
            values: RefCell::new(initial),
            revision: std::cell::Cell::new(0),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision.get()
    }

    /// Creates a read-write [`PluginSettingsScope`] restricted to `plugin_id`.
    pub fn scoped(self: &Rc<Self>, plugin_id: &'static str) -> PluginSettingsScope {
        PluginSettingsScope {
            store: Rc::clone(self),
            plugin_id,
            active_token: None,
        }
    }

    /// Creates a read-only [`PluginSettingsView`] restricted to `plugin_id`.
    pub fn read_view(self: &Rc<Self>, plugin_id: &'static str) -> PluginSettingsView {
        PluginSettingsView {
            store: Rc::clone(self),
            plugin_id,
        }
    }

    pub fn get(&self, plugin_id: &str, key: &str) -> Option<Value> {
        self.values
            .borrow()
            .get(plugin_id)
            .and_then(|obj| obj.get(key))
            .cloned()
    }

    pub fn get_typed<K: SettingKey>(&self) -> Option<K::Value> {
        self.get(K::PLUGIN_ID, K::KEY)
            .and_then(|val| serde_json::from_value::<K::Value>(val).ok())
    }

    pub fn set(&self, plugin_id: &str, key: &str, value: Value) {
        let mut guard = self.values.borrow_mut();
        let entry = guard
            .entry(plugin_id.to_owned())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(serde_json::Map::new());
        }
        if let Some(map) = entry.as_object_mut() {
            map.insert(key.to_owned(), value);
        }
        self.revision.set(self.revision.get().wrapping_add(1));
    }

    pub fn set_typed<K: SettingKey>(&self, value: &K::Value) -> Result<(), serde_json::Error> {
        let json = serde_json::to_value(value)?;
        self.set(K::PLUGIN_ID, K::KEY, json);
        Ok(())
    }

    pub fn snapshot(&self) -> BTreeMap<String, Value> {
        self.values.borrow().clone()
    }

    pub fn replace_all(&self, next: BTreeMap<String, Value>) {
        *self.values.borrow_mut() = next;
        self.revision.set(self.revision.get().wrapping_add(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AutoFetchEnabled;
    impl SettingKey for AutoFetchEnabled {
        const PLUGIN_ID: &'static str = "demo";
        const KEY: &'static str = "auto_fetch";
        type Value = bool;
    }

    struct OtherPluginFlag;
    impl SettingKey for OtherPluginFlag {
        const PLUGIN_ID: &'static str = "other";
        const KEY: &'static str = "flag";
        type Value = bool;
    }

    #[test]
    fn typed_setting_key_roundtrips_cleanly() {
        let store = PluginSettingsStore::default();
        assert_eq!(store.get_typed::<AutoFetchEnabled>(), None);
        store.set_typed::<AutoFetchEnabled>(&true).unwrap();
        assert_eq!(store.get_typed::<AutoFetchEnabled>(), Some(true));
    }

    #[test]
    fn scoped_settings_isolates_plugin_namespaces() {
        let store = Rc::new(PluginSettingsStore::default());
        store.set_typed::<OtherPluginFlag>(&true).unwrap();

        let demo_scope = store.scoped("demo");
        demo_scope.set("token_mode", Value::String("oauth".into()));
        assert_eq!(
            demo_scope.get("token_mode"),
            Some(Value::String("oauth".into()))
        );
        assert_eq!(demo_scope.get("flag"), None);

        // Cross-plugin typed read/write must be rejected without touching "other".
        assert_eq!(demo_scope.get_typed::<OtherPluginFlag>(), None);
        demo_scope.set_typed::<OtherPluginFlag>(&false).unwrap();
        assert_eq!(store.get_typed::<OtherPluginFlag>(), Some(true));

        let demo_view = demo_scope.read_only();
        assert_eq!(
            demo_view.get("token_mode"),
            Some(Value::String("oauth".into()))
        );
        assert_eq!(demo_view.get_typed::<OtherPluginFlag>(), None);
    }

    #[test]
    fn localized_text_resolves_exact_prefix_and_english_fallback() {
        let text = LocalizedText::bilingual("Code Review", "代码审查");
        assert_eq!(text.resolve("zh-CN"), "代码审查");
        assert_eq!(text.resolve("zh_cn"), "代码审查");
        assert_eq!(text.resolve("zh-Hans"), "代码审查");
        assert_eq!(text.resolve("en"), "Code Review");
        assert_eq!(text.resolve("en-US"), "Code Review");
        assert_eq!(text.resolve("ja-JP"), "Code Review");

        let all = text.all_texts();
        assert!(all.contains(&"Code Review".to_owned()));
        assert!(all.contains(&"代码审查".to_owned()));

        let plain = LocalizedText::plain("Custom");
        assert_eq!(plain.resolve("zh-CN"), "Custom");
    }
}
