use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "repositories.json";

/// Caches successful `fs::canonicalize` resolutions so frequent tab switches
/// and session syncs do not hit the filesystem repeatedly for the same paths.
pub(crate) fn canonicalize_cached(path: &Path) -> PathBuf {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(path)
    {
        return cached.clone();
    }
    match fs::canonicalize(path) {
        Ok(canonical) => {
            if let Ok(mut guard) = cache.lock() {
                guard.insert(path.to_path_buf(), canonical.clone());
                if canonical != path {
                    guard.insert(canonical.clone(), canonical.clone());
                }
            }
            canonical
        }
        Err(_) => path.to_path_buf(),
    }
}

pub(crate) fn new_repo_tab_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("repo-{ts}-{seq}")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum PersistedSessionTab {
    Repository { id: String, path: PathBuf },
    Hub { id: String },
    Settings { id: String },
    Activity { id: String },
}

impl PersistedSessionTab {
    pub(crate) const HUB_ID: &'static str = "hub";
    pub(crate) const SETTINGS_ID: &'static str = "settings";
    pub(crate) const ACTIVITY_ID: &'static str = "activity";

    pub(crate) fn hub() -> Self {
        Self::Hub {
            id: Self::HUB_ID.to_owned(),
        }
    }

    pub(crate) fn settings() -> Self {
        Self::Settings {
            id: Self::SETTINGS_ID.to_owned(),
        }
    }

    pub(crate) fn activity() -> Self {
        Self::Activity {
            id: Self::ACTIVITY_ID.to_owned(),
        }
    }

    pub(crate) fn repository(id: impl Into<String>, path: PathBuf) -> Self {
        Self::Repository {
            id: id.into(),
            path,
        }
    }

    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Repository { id, .. }
            | Self::Hub { id }
            | Self::Settings { id }
            | Self::Activity { id } => id.as_str(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct RecentRepositories {
    version: u8,
    repositories: Vec<PathBuf>,
    active: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session_tabs: Option<Vec<PersistedSessionTab>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_tab_id: Option<String>,
}

impl Default for RecentRepositories {
    fn default() -> Self {
        Self {
            version: 2,
            repositories: Vec::new(),
            active: None,
            session_tabs: None,
            active_tab_id: None,
        }
    }
}

impl RecentRepositories {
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
            Ok(mut record) => {
                record.version = 2;
                record.repositories.retain(|path| path.is_absolute());
                record.repositories = deduplicated(record.repositories);
                record.active = record
                    .active
                    .filter(|path| path.is_absolute() && record.repositories.contains(path));
                record.session_tabs = record.session_tabs.map(|tabs| {
                    deduplicated_session_tabs(
                        tabs.into_iter()
                            .filter(|tab| match tab {
                                PersistedSessionTab::Repository { id, path } => {
                                    !id.is_empty()
                                        && path.is_absolute()
                                        && record.repositories.contains(path)
                                }
                                PersistedSessionTab::Hub { id }
                                | PersistedSessionTab::Settings { id }
                                | PersistedSessionTab::Activity { id } => !id.is_empty(),
                            })
                            .collect(),
                    )
                });
                record.active_tab_id = record.active_tab_id.filter(|active_id| {
                    record
                        .session_tabs
                        .as_ref()
                        .is_some_and(|tabs| tabs.iter().any(|tab| tab.id() == active_id))
                });
                record
            }
            Err(error) => {
                log::warn!("Could not parse {}: {error}", path.display());
                Self::default()
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.repositories.is_empty()
    }

    pub(crate) fn has_saved_session(&self) -> bool {
        self.session_tabs
            .as_ref()
            .is_some_and(|tabs| !tabs.is_empty())
            || !self.repositories.is_empty()
    }

    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.repositories.clone()
    }

    pub(crate) fn session_tabs(&self) -> Vec<PersistedSessionTab> {
        self.session_tabs.clone().unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn active_path(&self) -> Option<PathBuf> {
        self.active.clone()
    }

    pub(crate) fn active_tab_id(&self) -> Option<&str> {
        self.active_tab_id.as_deref()
    }

    pub(crate) fn set_session_tabs(
        &mut self,
        tabs: Vec<PersistedSessionTab>,
        active_tab_id: Option<String>,
    ) {
        let normalized = deduplicated_session_tabs(
            tabs.into_iter()
                .filter_map(|tab| match tab {
                    PersistedSessionTab::Repository { id, path } => {
                        if id.is_empty() {
                            return None;
                        }
                        let canonical = canonicalize_cached(&path);
                        (canonical.is_absolute() && self.repositories.contains(&canonical))
                            .then_some(PersistedSessionTab::Repository {
                                id,
                                path: canonical,
                            })
                    }
                    other => (!other.id().is_empty()).then_some(other),
                })
                .collect(),
        );
        let normalized_active =
            active_tab_id.filter(|active_id| normalized.iter().any(|tab| tab.id() == active_id));
        self.session_tabs = Some(normalized);
        self.active_tab_id = normalized_active;
    }

    pub(crate) fn record(&mut self, path: &Path) {
        let path = canonicalize_cached(path);
        self.repositories.retain(|stored| stored != &path);
        self.repositories.push(path);
    }

    pub(crate) fn set_active(&mut self, path: &Path) {
        self.record(path);
        self.active = Some(canonicalize_cached(path));
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        let canonical = canonicalize_cached(path);
        self.repositories
            .iter()
            .any(|stored| stored == path || stored == &canonical)
    }

    pub(crate) fn remove(&mut self, path: &Path) {
        self.repositories.retain(|stored| stored != path);
        let mut removed_ids = Vec::new();
        if let Some(session_tabs) = &mut self.session_tabs {
            session_tabs.retain(|tab| match tab {
                PersistedSessionTab::Repository { id, path: stored } if stored == path => {
                    removed_ids.push(id.clone());
                    false
                }
                _ => true,
            });
        }
        if self.active.as_deref() == Some(path) {
            self.active = None;
        }
        if self
            .active_tab_id
            .as_ref()
            .is_some_and(|active_id| removed_ids.iter().any(|id| id == active_id))
        {
            self.active_tab_id = None;
        }
    }
}

pub(crate) fn default_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base.join(FILE_NAME)
}

pub(crate) fn save(path: &Path, record: &RecentRepositories) -> std::io::Result<()> {
    crate::settings::save_json(path, record)
}

fn deduplicated(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

fn deduplicated_session_tabs(tabs: Vec<PersistedSessionTab>) -> Vec<PersistedSessionTab> {
    let mut unique: Vec<PersistedSessionTab> = Vec::with_capacity(tabs.len());
    for tab in tabs {
        let dup_id = unique.iter().any(|existing| existing.id() == tab.id());
        let dup_repo = matches!(&tab, PersistedSessionTab::Repository { path, .. } if unique.iter().any(|existing| {
            matches!(existing, PersistedSessionTab::Repository { path: existing_path, .. } if existing_path == path)
        }));
        if !dup_id && !dup_repo {
            unique.push(tab);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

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
                "githunk-recent-save-{}-{timestamp}-{id}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("create test directory");
            Self(path)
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

    struct TestPath(PathBuf);

    impl TestPath {
        fn new() -> Self {
            static NEXT_PATH: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_PATH.fetch_add(1, Ordering::Relaxed);
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos();
            Self(std::env::temp_dir().join(format!(
                "githunk-recent-{}-{timestamp}-{id}.json",
                std::process::id()
            )))
        }
    }

    impl Drop for TestPath {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn test_repo_path(name: &str) -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(format!(r"C:\repos\{name}"))
        }
        #[cfg(not(windows))]
        {
            PathBuf::from(format!("/repos/{name}"))
        }
    }

    #[test]
    fn records_are_deduplicated_and_the_active_repository_restores_last() {
        let first = test_repo_path("first");
        let second = test_repo_path("second");
        let mut record = RecentRepositories::default();
        record.record(&first);
        record.record(&second);
        record.record(&first);
        record.set_active(&second);

        assert_eq!(record.repositories, vec![first.clone(), second.clone()]);
        assert_eq!(record.active, Some(second));
    }

    #[test]
    fn saving_and_loading_round_trips_and_removes_stale_entries() {
        let path = TestPath::new();
        let first = test_repo_path("first");
        let second = test_repo_path("second");
        let mut record = RecentRepositories::default();
        record.record(&first);
        record.record(&second);
        let tabs = vec![
            PersistedSessionTab::repository("tab-2", second.clone()),
            PersistedSessionTab::repository("tab-1", first.clone()),
        ];
        record.set_session_tabs(tabs.clone(), Some("tab-1".to_owned()));
        record.set_active(&first);
        save(&path.0, &record).expect("save recent repositories");

        let mut loaded = RecentRepositories::load(&path.0);
        assert_eq!(loaded.repositories, record.repositories);
        assert_eq!(loaded.active, record.active);
        assert_eq!(loaded.session_tabs(), tabs);
        assert_eq!(loaded.active_tab_id(), Some("tab-1"));
        loaded.remove(&first);
        assert_eq!(loaded.repositories, vec![second.clone()]);
        assert_eq!(loaded.active, None);
        assert_eq!(loaded.active_tab_id(), None);
        assert_eq!(
            loaded.session_tabs(),
            vec![PersistedSessionTab::repository("tab-2", second)]
        );
    }

    #[test]
    fn failed_save_cleans_up_its_temporary_file() {
        let directory = TestDirectory::new();
        let path = directory.0.join(FILE_NAME);
        fs::create_dir(&path).expect("create destination directory");

        assert!(save(&path, &RecentRepositories::default()).is_err());
        let entries: Vec<_> = fs::read_dir(&directory.0)
            .expect("read test directory")
            .map(|entry| entry.expect("read directory entry").file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from(FILE_NAME)]);
    }

    #[test]
    fn session_tabs_preserve_tool_tabs_order_and_active_tab_id() {
        let path = TestPath::new();
        let repo = test_repo_path("first");
        let mut record = RecentRepositories::default();
        record.record(&repo);
        let tabs = vec![
            PersistedSessionTab::hub(),
            PersistedSessionTab::repository("tab-repo-1", repo.clone()),
            PersistedSessionTab::activity(),
            PersistedSessionTab::settings(),
        ];
        record.set_session_tabs(
            tabs.clone(),
            Some(PersistedSessionTab::ACTIVITY_ID.to_owned()),
        );
        save(&path.0, &record).expect("save session tabs");

        let loaded = RecentRepositories::load(&path.0);
        assert!(loaded.has_saved_session());
        assert_eq!(loaded.session_tabs(), tabs);
        assert_eq!(loaded.active_tab_id(), Some(PersistedSessionTab::ACTIVITY_ID));
    }
}
