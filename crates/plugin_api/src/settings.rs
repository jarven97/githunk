use std::cell::RefCell;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Declarative option for a `Select` setting field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingOption {
    pub value: String,
    pub label: String,
}

/// Supported declarative field types for auto-rendered plugin settings UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingFieldKind {
    Bool {
        default: bool,
    },
    String {
        default: String,
        placeholder: Option<String>,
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
        placeholder: Option<String>,
    },
}

/// Single setting field declared by a plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingFieldSpec {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub kind: SettingFieldKind,
}

/// Declarative settings section contributed by a plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSectionSpec {
    pub plugin_id: &'static str,
    pub title: String,
    pub description: Option<String>,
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

/// Namespace-isolated runtime store for plugin settings (`plugins.<plugin_id>`),
/// backed by `BTreeMap<String, serde_json::Value>` for clean JSON persistence.
#[derive(Default)]
pub struct PluginSettingsStore {
    values: RefCell<BTreeMap<String, Value>>,
}

impl PluginSettingsStore {
    pub fn new(initial: BTreeMap<String, Value>) -> Self {
        Self {
            values: RefCell::new(initial),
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

    #[test]
    fn typed_setting_key_roundtrips_cleanly() {
        let store = PluginSettingsStore::default();
        assert_eq!(store.get_typed::<AutoFetchEnabled>(), None);
        store.set_typed::<AutoFetchEnabled>(&true).unwrap();
        assert_eq!(store.get_typed::<AutoFetchEnabled>(), Some(true));
    }
}
