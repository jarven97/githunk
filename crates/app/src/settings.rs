use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::diff::DiffMode;
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::custom_commands::CustomCommand;

const FILE_NAME: &str = "settings.json";
const SETTINGS_VERSION: u8 = 1;
pub(crate) const GROUPING_CACHE_PREFIX: &str = "githunk-branch-grouping-v1:";
static NEXT_FILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) enum ThemePreference {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
}

impl ThemePreference {
    #[cfg(test)]
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(crate) fn from_str(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) enum LanguagePreference {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "zh-CN")]
    SimplifiedChinese,
    #[serde(rename = "en")]
    English,
}

impl LanguagePreference {
    #[cfg(test)]
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::SimplifiedChinese => "zh-CN",
            Self::English => "en",
        }
    }

    pub(crate) fn from_str(value: &str) -> Self {
        match value {
            "zh-CN" => Self::SimplifiedChinese,
            "en" => Self::English,
            _ => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct BranchGroupingRule {
    pub id: String,
    pub pattern: String,
}

impl BranchGroupingRule {
    fn empty() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Self {
            id: format!("{nanos}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            pattern: String::new(),
        }
    }

    fn migrated(separator: &str) -> Self {
        Self {
            id: "migrated".to_owned(),
            pattern: regex::escape(separator),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BranchGroupingRules {
    rules: Vec<BranchGroupingRule>,
    errors: Vec<Option<String>>,
    revision: u64,
    cache_key: String,
}

impl BranchGroupingRules {
    pub(crate) fn from_rules(rules: Vec<BranchGroupingRule>) -> Self {
        let mut settings = Self {
            rules,
            errors: Vec::new(),
            revision: 0,
            cache_key: String::new(),
        };
        settings.invalidate();
        settings
    }

    pub(crate) fn migrated(separator: &str) -> Self {
        Self::from_rules(vec![BranchGroupingRule::migrated(separator)])
    }

    pub(crate) fn rules(&self) -> &[BranchGroupingRule] {
        &self.rules
    }

    pub(crate) fn error(&self, id: &str) -> Option<&str> {
        let index = self.rules.iter().position(|rule| rule.id == id)?;
        self.errors.get(index)?.as_deref()
    }

    pub(crate) fn set_pattern(&mut self, id: &str, pattern: String) -> bool {
        let Some(rule) = self.rules.iter_mut().find(|rule| rule.id == id) else {
            return false;
        };
        if rule.pattern == pattern {
            return false;
        }
        rule.pattern = pattern;
        self.invalidate();
        true
    }

    pub(crate) fn add_rule(&mut self) -> String {
        let rule = BranchGroupingRule::empty();
        let id = rule.id.clone();
        self.rules.push(rule);
        self.invalidate();
        id
    }

    pub(crate) fn remove_rule(&mut self, id: &str) -> bool {
        let Some(index) = self.rules.iter().position(|rule| rule.id == id) else {
            return false;
        };
        self.rules.remove(index);
        self.invalidate();
        true
    }

    pub(crate) fn cache_key(&self) -> &str {
        &self.cache_key
    }

    fn invalidate(&mut self) {
        self.revision += 1;
        self.errors = self
            .rules
            .iter()
            .map(|rule| {
                if rule.pattern.is_empty() {
                    None
                } else {
                    Regex::new(&rule.pattern)
                        .err()
                        .map(|error| error.to_string())
                }
            })
            .collect();
        let rules = serde_json::to_string(&self.rules).expect("branch grouping rules serialize");
        self.cache_key = format!("{GROUPING_CACHE_PREFIX}{}:{rules}", self.revision);
    }
}

impl PartialEq for BranchGroupingRules {
    fn eq(&self, other: &Self) -> bool {
        self.rules == other.rules
    }
}

impl Eq for BranchGroupingRules {}

impl Default for BranchGroupingRules {
    fn default() -> Self {
        Self::migrated("/")
    }
}

// Preserve the sidebar's string seam while carrying a settings-revision-owned cache key.
impl Deref for BranchGroupingRules {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        self.cache_key()
    }
}

fn serialize_branch_grouping_rules<S>(
    rules: &BranchGroupingRules,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    rules.rules().serialize(serializer)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct AppSettings {
    #[serde(default = "settings_version")]
    pub version: u8,
    #[serde(default, deserialize_with = "deserialize_theme")]
    pub theme: ThemePreference,
    #[serde(default, deserialize_with = "deserialize_language")]
    pub language: LanguagePreference,
    #[serde(
        rename = "branch_grouping_rules",
        serialize_with = "serialize_branch_grouping_rules"
    )]
    pub branch_grouping_separator: BranchGroupingRules,
    #[serde(default)]
    pub custom_commands: Vec<CustomCommand>,
    /// How the diff viewer lays out its two sides. Saved so the choice outlives
    /// the window and the file the reader happened to toggle it on.
    #[serde(default, serialize_with = "serialize_diff_mode")]
    pub diff_mode: DiffMode,
}

#[derive(Deserialize)]
struct AppSettingsWire {
    #[serde(default = "settings_version")]
    version: u8,
    #[serde(default, deserialize_with = "deserialize_theme")]
    theme: ThemePreference,
    #[serde(default, deserialize_with = "deserialize_language")]
    language: LanguagePreference,
    branch_grouping_rules: Option<Vec<BranchGroupingRule>>,
    branch_grouping_separator: Option<String>,
    #[serde(default)]
    custom_commands: Vec<CustomCommand>,
    #[serde(default)]
    diff_mode: Option<String>,
}

impl<'de> Deserialize<'de> for AppSettings {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = AppSettingsWire::deserialize(deserializer)?;
        let branch_grouping_separator =
            match (wire.branch_grouping_rules, wire.branch_grouping_separator) {
                (Some(rules), _) => BranchGroupingRules::from_rules(rules),
                (None, Some(separator)) => BranchGroupingRules::migrated(&separator),
                (None, None) => BranchGroupingRules::default(),
            };
        Ok(Self {
            version: wire.version,
            theme: wire.theme,
            language: wire.language,
            branch_grouping_separator,
            custom_commands: wire.custom_commands,
            diff_mode: diff_mode_from_wire(wire.diff_mode.as_deref()),
        })
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemePreference::System,
            language: LanguagePreference::Auto,
            branch_grouping_separator: BranchGroupingRules::default(),
            custom_commands: Vec::new(),
            diff_mode: DiffMode::Unified,
        }
    }
}

impl AppSettings {
    pub(crate) fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    log::warn!("Could not read {}: {error}", path.display());
                }

                return Self::default();
            }
        };

        match serde_json::from_str::<Self>(&text) {
            Ok(mut settings) => {
                settings.version = SETTINGS_VERSION;
                settings
            }
            Err(error) => {
                log::warn!("Could not parse {}: {error}", path.display());
                Self::default()
            }
        }
    }
}

pub(crate) fn save(path: &Path, settings: &AppSettings) -> io::Result<()> {
    save_json(path, settings)
}

pub(crate) fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Path has no file name"))?;

    fs::create_dir_all(parent)?;
    let (temporary_path, mut file) = create_unique_file(parent, file_name, "tmp")?;
    let temporary = TemporaryFile::new(temporary_path);

    file.write_all(&serde_json::to_vec(value)?)?;
    file.sync_all()?;
    drop(file);

    replace_file(&temporary.path, path)?;
    Ok(())
}

pub(crate) fn default_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base.join(FILE_NAME)
}

fn settings_version() -> u8 {
    SETTINGS_VERSION
}

fn deserialize_theme<'de, D>(deserializer: D) -> Result<ThemePreference, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .map(ThemePreference::from_str)
        .unwrap_or_else(|| {
            log::warn!("Unknown theme preference {value}; using system");
            ThemePreference::System
        }))
}

fn deserialize_language<'de, D>(deserializer: D) -> Result<LanguagePreference, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value
        .as_str()
        .map(LanguagePreference::from_str)
        .unwrap_or_else(|| {
            log::warn!("Unknown language preference {value}; using auto");
            LanguagePreference::Auto
        }))
}

fn serialize_diff_mode<S>(mode: &DiffMode, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(match mode {
        DiffMode::Split => "split",
        _ => "unified",
    })
}

fn diff_mode_from_wire(value: Option<&str>) -> DiffMode {
    match value {
        Some("split") => DiffMode::Split,
        Some("unified") | None => DiffMode::Unified,
        Some(unknown) => {
            log::warn!("Unknown diff mode {unknown}; using unified");
            DiffMode::Unified
        }
    }
}

fn create_unique_file(
    parent: &Path,
    file_name: &std::ffi::OsStr,
    extension: &str,
) -> io::Result<(PathBuf, File)> {
    loop {
        let id = NEXT_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let mut name = file_name.to_os_string();
        name.push(format!(".{}.{id}.{extension}", std::process::id()));
        let path = parent.join(name);

        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn replace_file(temporary: &Path, path: &Path) -> io::Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(temporary, path)
    }

    #[cfg(target_os = "windows")]
    {
        match fs::rename(temporary, path) {
            Ok(()) => Ok(()),
            Err(error) if path.exists() => replace_existing_on_windows(temporary, path, error),
            Err(error) => Err(error),
        }
    }
}

#[cfg(target_os = "windows")]
fn replace_existing_on_windows(
    temporary: &Path,
    path: &Path,
    original_error: io::Error,
) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Settings path has no file name"))?;
    let (backup_path, file) = create_unique_file(parent, file_name, "bak")?;
    drop(file);
    let mut backup = TemporaryFile::new(backup_path);

    fs::copy(path, &backup.path)?;
    fs::remove_file(path)?;

    if let Err(error) = fs::rename(temporary, path) {
        if let Err(restore_error) = fs::rename(&backup.path, path) {
            backup.remove_on_drop = false;
            log::warn!(
                "Could not replace {} or restore its backup at {}: {restore_error}",
                path.display(),
                backup.path.display()
            );
        }

        return Err(error);
    }

    log::warn!(
        "Could not rename over {} directly: {original_error}; replaced it using a backup",
        path.display()
    );
    Ok(())
}

struct TemporaryFile {
    path: PathBuf,
    remove_on_drop: bool,
}

impl TemporaryFile {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            remove_on_drop: true,
        }
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if !self.remove_on_drop {
            return;
        }

        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => log::warn!(
                "Could not remove temporary file {}: {error}",
                self.path.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn patterns(rules: &BranchGroupingRules) -> Vec<&str> {
        rules
            .rules()
            .iter()
            .map(|rule| rule.pattern.as_str())
            .collect()
    }

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos();

            let path = std::env::temp_dir().join(format!(
                "githunk-settings-{}-{timestamp}-{id}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("create test directory");
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0)
                && error.kind() != ErrorKind::NotFound
            {
                log::warn!(
                    "Could not remove test directory {}: {error}",
                    self.0.display()
                );
            }
        }
    }

    #[test]
    fn default_path_uses_the_platform_settings_location() {
        #[cfg(target_os = "windows")]
        let expected = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("GitHunk")
            .join(FILE_NAME);
        #[cfg(not(target_os = "windows"))]
        let expected = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(".githunk"))
            .unwrap_or_else(std::env::temp_dir)
            .join(FILE_NAME);

        assert_eq!(default_path(), expected);
    }

    #[test]
    fn defaults_and_preference_strings_are_stable() {
        let settings = AppSettings::default();
        assert_eq!(settings.version, 1);
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(settings.language, LanguagePreference::Auto);
        assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

        for (preference, value) in [
            (ThemePreference::System, "system"),
            (ThemePreference::Light, "light"),
            (ThemePreference::Dark, "dark"),
        ] {
            assert_eq!(preference.as_str(), value);
            assert_eq!(ThemePreference::from_str(value), preference);
        }

        for (preference, value) in [
            (LanguagePreference::Auto, "auto"),
            (LanguagePreference::SimplifiedChinese, "zh-CN"),
            (LanguagePreference::English, "en"),
        ] {
            assert_eq!(preference.as_str(), value);
            assert_eq!(LanguagePreference::from_str(value), preference);
        }

        assert_eq!(
            ThemePreference::from_str("unknown"),
            ThemePreference::System
        );
        assert_eq!(
            LanguagePreference::from_str("unknown"),
            LanguagePreference::Auto
        );
    }

    #[test]
    fn three_theme_and_language_preferences_round_trip() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");

        for _ in 0..3 {
            for theme in [
                ThemePreference::System,
                ThemePreference::Light,
                ThemePreference::Dark,
            ] {
                for language in [
                    LanguagePreference::Auto,
                    LanguagePreference::SimplifiedChinese,
                    LanguagePreference::English,
                ] {
                    let settings = AppSettings {
                        version: 1,
                        theme,
                        language,
                        branch_grouping_separator: BranchGroupingRules::migrated(
                            if language == LanguagePreference::English {
                                "::"
                            } else {
                                ""
                            },
                        ),
                        custom_commands: Vec::new(),
                        diff_mode: DiffMode::Split,
                    };
                    save(&path, &settings).expect("save settings");
                    assert_eq!(AppSettings::load(&path), settings);

                    let json: serde_json::Value =
                        serde_json::from_slice(&fs::read(&path).expect("read settings"))
                            .expect("parse saved settings");
                    assert_eq!(json["theme"], theme.as_str());
                    assert_eq!(json["language"], language.as_str());
                    assert_eq!(
                        json["branch_grouping_rules"],
                        serde_json::to_value(settings.branch_grouping_separator.rules())
                            .expect("serialize grouping rules")
                    );
                    assert!(json.get("branch_grouping_separator").is_none());
                }
            }
        }
    }

    #[test]
    fn missing_and_unknown_fields_are_compatible() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");

        fs::write(&path, br#"{"theme":"dark","future_field":true}"#).expect("write settings");
        let settings = AppSettings::load(&path);
        assert_eq!(settings.version, 1);
        assert_eq!(settings.theme, ThemePreference::Dark);
        assert_eq!(settings.language, LanguagePreference::Auto);
        assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

        fs::write(&path, br#"{"language":"en"}"#).expect("write settings");
        let settings = AppSettings::load(&path);
        assert_eq!(settings.version, 1);
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(settings.language, LanguagePreference::English);

        fs::write(&path, b"{}").expect("write settings");
        assert_eq!(AppSettings::load(&path), AppSettings::default());
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");
        fs::write(&path, b"{not valid json").expect("write settings");

        assert_eq!(AppSettings::load(&path), AppSettings::default());
    }

    #[test]
    fn unknown_preferences_fall_back_independently() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");

        fs::write(&path, br#"{"version":1,"theme":"sepia","language":"en"}"#)
            .expect("write settings");
        let settings = AppSettings::load(&path);
        assert_eq!(settings.theme, ThemePreference::System);
        assert_eq!(settings.language, LanguagePreference::English);

        fs::write(&path, br#"{"version":1,"theme":"dark","language":"fr"}"#)
            .expect("write settings");
        let settings = AppSettings::load(&path);
        assert_eq!(settings.theme, ThemePreference::Dark);
        assert_eq!(settings.language, LanguagePreference::Auto);
        assert_eq!(patterns(&settings.branch_grouping_separator), ["/"]);

        fs::write(&path, br#"{"theme":null,"language":42}"#).expect("write settings");
        assert_eq!(AppSettings::load(&path), AppSettings::default());
    }

    #[test]
    fn save_creates_parent_directories_and_leaves_no_temporary_files() {
        let directory = TestDirectory::new();
        let path = directory.path("nested/config/settings.json");
        let settings = AppSettings {
            version: 1,
            theme: ThemePreference::Dark,
            language: LanguagePreference::SimplifiedChinese,
            branch_grouping_separator: BranchGroupingRules::migrated("::"),
            custom_commands: Vec::new(),
            diff_mode: DiffMode::Unified,
        };

        save(&path, &settings).expect("save settings");
        save(&path, &AppSettings::default()).expect("replace settings");

        assert_eq!(AppSettings::load(&path), AppSettings::default());
        let entries: Vec<_> = fs::read_dir(path.parent().expect("settings parent"))
            .expect("read settings directory")
            .map(|entry| entry.expect("read directory entry").file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from(FILE_NAME)]);
    }

    #[test]
    fn failed_save_cleans_up_its_temporary_file() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");
        fs::create_dir(&path).expect("create destination directory");

        assert!(save(&path, &AppSettings::default()).is_err());
        let entries: Vec<_> = fs::read_dir(&directory.0)
            .expect("read test directory")
            .map(|entry| entry.expect("read directory entry").file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from(FILE_NAME)]);
    }

    #[test]
    fn legacy_grouping_separator_migrates_as_one_literal_rule() {
        let settings: AppSettings =
            serde_json::from_slice(br#"{"branch_grouping_separator":"[x]"}"#)
                .expect("parse legacy settings");

        assert_eq!(patterns(&settings.branch_grouping_separator), [r"\[x\]"]);
        assert_eq!(settings.branch_grouping_separator.rules()[0].id, "migrated");
    }

    #[test]
    fn new_grouping_rules_take_precedence_and_round_trip() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");
        fs::write(
            &path,
            br#"{"branch_grouping_rules":[{"id":"first","pattern":"/"},{"id":"second","pattern":"::"}],"branch_grouping_separator":"legacy"}"#,
        )
        .expect("write settings");
        let mut settings = AppSettings::load(&path);
        assert_eq!(patterns(&settings.branch_grouping_separator), ["/", "::"]);

        let id = settings.branch_grouping_separator.add_rule();
        assert!(
            settings
                .branch_grouping_separator
                .set_pattern(&id, "[-_.]+".to_owned())
        );
        save(&path, &settings).expect("save settings");
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded, settings);
        assert_eq!(
            patterns(&loaded.branch_grouping_separator),
            ["/", "::", "[-_.]+"]
        );

        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read settings"))
                .expect("parse saved settings");
        assert!(json.get("branch_grouping_rules").is_some());
        assert!(json.get("branch_grouping_separator").is_none());
    }

    #[test]
    fn grouping_rule_edits_validate_and_invalidate_the_cache_key() {
        let mut rules = BranchGroupingRules::from_rules(vec![
            BranchGroupingRule {
                id: "first".to_owned(),
                pattern: "/".to_owned(),
            },
            BranchGroupingRule {
                id: "second".to_owned(),
                pattern: String::new(),
            },
        ]);
        let initial_key = rules.cache_key().to_owned();
        assert_eq!(rules.error("first"), None);
        assert_eq!(rules.error("second"), None);

        assert!(!rules.set_pattern("first", "/".to_owned()));
        assert!(!rules.set_pattern("missing", "::".to_owned()));
        assert_eq!(rules.cache_key(), initial_key);

        assert!(rules.set_pattern("first", "::".to_owned()));
        let edited_key = rules.cache_key().to_owned();
        assert_ne!(edited_key, initial_key);
        assert!(edited_key.starts_with(GROUPING_CACHE_PREFIX));

        assert!(rules.set_pattern("first", "[".to_owned()));
        assert!(rules.error("first").is_some());
        assert_eq!(rules.error("second"), None);
        let invalid_key = rules.cache_key().to_owned();
        assert_ne!(invalid_key, edited_key);

        let added_id = rules.add_rule();
        assert_eq!(rules.rules().len(), 3);
        let added_key = rules.cache_key().to_owned();
        assert_ne!(added_key, invalid_key);
        assert!(rules.remove_rule(&added_id));
        assert!(!rules.remove_rule(&added_id));
        assert_eq!(rules.rules().len(), 2);
        assert_ne!(rules.cache_key(), added_key);
        assert_ne!(rules.cache_key(), initial_key);
    }

    #[test]
    fn diff_mode_round_trips_and_unknown_values_fall_back() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");

        let mut settings = AppSettings::default();
        assert_eq!(settings.diff_mode, DiffMode::Unified);
        save(&path, &settings).expect("save default settings");
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).expect("read settings"))
                .expect("parse saved settings");
        assert_eq!(json["diff_mode"], "unified");

        settings.diff_mode = DiffMode::Split;
        save(&path, &settings).expect("save split mode");
        assert_eq!(AppSettings::load(&path).diff_mode, DiffMode::Split);

        fs::write(&path, br#"{"theme":"dark","diff_mode":"sideways"}"#).expect("write settings");
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded.diff_mode, DiffMode::Unified);
        assert_eq!(loaded.theme, ThemePreference::Dark);
    }

    #[test]
    fn custom_commands_round_trip_and_legacy_json_are_compatible() {
        let directory = TestDirectory::new();
        let path = directory.path("settings.json");
        fs::write(&path, br#"{"theme":"dark"}"#).expect("write legacy settings");
        assert!(AppSettings::load(&path).custom_commands.is_empty());

        let expected = AppSettings {
            version: SETTINGS_VERSION,
            theme: ThemePreference::Light,
            language: LanguagePreference::English,
            branch_grouping_separator: BranchGroupingRules::default(),
            custom_commands: vec![
                CustomCommand {
                    id: "first".into(),
                    name: "Open file".into(),
                    program: "/usr/bin/true".into(),
                    args: "\"{file}\" {short_commit}".into(),
                },
                CustomCommand {
                    id: "second".into(),
                    name: "Log commit".into(),
                    program: "/usr/bin/echo".into(),
                    args: "{commit} {{literal}}".into(),
                },
            ],
            diff_mode: DiffMode::Split,
        };
        save(&path, &expected).expect("save custom commands");
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded, expected);
        assert_eq!(
            loaded
                .custom_commands
                .iter()
                .map(|command| command.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
    }
}
