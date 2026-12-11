use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "repositories.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RecentRepositories {
    version: u8,
    repositories: Vec<PathBuf>,
    active: Option<PathBuf>,
    #[serde(default)]
    open_tabs: Option<Vec<PathBuf>>,
}

impl Default for RecentRepositories {
    fn default() -> Self {
        Self {
            version: 1,
            repositories: Vec::new(),
            active: None,
            open_tabs: None,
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
                record.version = 1;
                record.repositories.retain(|path| path.is_absolute());
                record.repositories = deduplicated(record.repositories);
                record.open_tabs = record.open_tabs.map(|paths| {
                    deduplicated(
                        paths
                            .into_iter()
                            .filter(|path| path.is_absolute() && record.repositories.contains(path))
                            .collect(),
                    )
                });
                record.active = record.active.filter(|path| {
                    path.is_absolute()
                        && (record.repositories.contains(path)
                            || record
                                .open_tabs
                                .as_ref()
                                .is_some_and(|tabs| tabs.contains(path)))
                });
                record
            }
            Err(error) => {
                log::warn!("Could not parse {}: {error}", path.display());
                Self::default()
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.repositories.is_empty()
    }

    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.repositories.clone()
    }

    pub(crate) fn tab_paths(&self) -> Vec<PathBuf> {
        self.open_tabs.clone().unwrap_or_else(|| self.paths())
    }

    pub(crate) fn set_tab_order(&mut self, paths: &[PathBuf]) {
        self.open_tabs = Some(deduplicated(
            paths
                .iter()
                .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
                .filter(|path| path.is_absolute() && self.repositories.contains(path))
                .collect(),
        ));
    }

    pub(crate) fn active_path(&self) -> Option<PathBuf> {
        self.active.clone()
    }

    pub(crate) fn record(&mut self, path: &Path) {
        let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.repositories.retain(|stored| stored != &path);
        self.repositories.push(path);
    }

    pub(crate) fn set_active(&mut self, path: &Path) {
        self.record(path);
        self.active = fs::canonicalize(path)
            .ok()
            .or_else(|| Some(path.to_path_buf()));
    }

    pub(crate) fn contains(&self, path: &Path) -> bool {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.repositories
            .iter()
            .any(|stored| stored == path || stored == &canonical)
    }

    pub(crate) fn remove(&mut self, path: &Path) {
        self.repositories.retain(|stored| stored != path);
        if let Some(open_tabs) = &mut self.open_tabs {
            open_tabs.retain(|stored| stored != path);
        }
        if self.active.as_deref() == Some(path) {
            self.active = None;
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
            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos();
            Self(std::env::temp_dir().join(format!(
                "githunk-recent-{}-{timestamp}.json",
                std::process::id()
            )))
        }
    }

    impl Drop for TestPath {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn records_are_deduplicated_and_the_active_repository_restores_last() {
        let first = PathBuf::from("/repos/first");
        let second = PathBuf::from("/repos/second");
        let mut record = RecentRepositories::default();
        record.record(&first);
        record.record(&second);
        record.record(&first);
        record.set_active(&second);

        assert_eq!(record.repositories, vec![first.clone(), second.clone()]);
        assert_eq!(record.active, Some(second));
    }

    #[test]
    fn tab_order_is_independent_from_recent_repository_order() {
        let first = PathBuf::from("/repos/first");
        let second = PathBuf::from("/repos/second");
        let mut record = RecentRepositories::default();
        record.record(&first);
        record.record(&second);
        record.set_tab_order(&[second.clone(), first.clone()]);
        record.set_active(&first);

        assert_eq!(record.repositories, vec![second.clone(), first.clone()]);
        assert_eq!(record.tab_paths(), vec![second, first]);
    }

    #[test]
    fn an_explicitly_empty_tab_order_does_not_restore_recent_repositories() {
        let path = PathBuf::from("/repos/first");
        let mut record = RecentRepositories::default();
        record.record(&path);
        assert_eq!(record.tab_paths(), vec![path]);
        record.set_tab_order(&[]);
        assert!(record.tab_paths().is_empty());
    }

    #[test]
    fn saving_and_loading_round_trips_and_removes_stale_entries() {
        let path = TestPath::new();
        let first = PathBuf::from("/repos/first");
        let second = PathBuf::from("/repos/second");
        let mut record = RecentRepositories::default();
        record.record(&first);
        record.record(&second);
        record.set_tab_order(&[second.clone(), first.clone()]);
        record.set_active(&first);
        save(&path.0, &record).expect("save recent repositories");

        let mut loaded = RecentRepositories::load(&path.0);
        assert_eq!(loaded.repositories, record.repositories);
        assert_eq!(loaded.active, record.active);
        assert_eq!(loaded.tab_paths(), vec![second.clone(), first.clone()]);
        loaded.remove(&first);
        assert_eq!(loaded.repositories, vec![second]);
        assert_eq!(loaded.active, None);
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
}
