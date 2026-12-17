use std::fs;
use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub(crate) use githunk_git_types::workspace::WorkspaceStore;
#[cfg(test)]
pub(crate) use githunk_git_types::workspace::{HUB_TAB_ID, WorkspaceColor};

const FILE_NAME: &str = "workspaces.json";

/// Caches successful `fs::canonicalize` resolutions so frequent tab switches
/// and session syncs do not hit the filesystem repeatedly for the same paths.
pub(crate) fn canonicalize_cached(path: &Path) -> PathBuf {
    static CACHE: OnceLock<Mutex<lru::LruCache<PathBuf, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new(lru::LruCache::new(
            NonZeroUsize::new(256).expect("non-zero canonicalize cache cap"),
        ))
    });
    if let Ok(mut guard) = cache.lock()
        && let Some(cached) = guard.get(path)
    {
        return cached.clone();
    }
    match fs::canonicalize(path) {
        Ok(canonical) => {
            if let Ok(mut guard) = cache.lock() {
                guard.put(path.to_path_buf(), canonical.clone());
                if canonical != path {
                    guard.put(canonical.clone(), canonical.clone());
                }
            }
            canonical
        }
        Err(_) => path.to_path_buf(),
    }
}

pub(crate) fn load(path: &Path) -> WorkspaceStore {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                log::warn!("Could not read {}: {error}", path.display());
            }
            return WorkspaceStore::default();
        }
    };
    match serde_json::from_str::<WorkspaceStore>(&text) {
        Ok(mut store) => {
            store.normalize_with(canonicalize_cached);
            store
        }
        Err(error) => {
            log::warn!("Could not parse {}: {error}", path.display());
            WorkspaceStore::default()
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

#[cfg(test)]
pub(crate) fn save(path: &Path, store: &WorkspaceStore) -> std::io::Result<()> {
    crate::settings::save_json(path, store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_store_round_trips_tabs_active_id_and_cascades_repo_removal() {
        let file =
            std::env::temp_dir().join(format!("githunk-unified-ws-{}.json", std::process::id()));
        let repo_a = std::env::temp_dir().join("githunk-unified-repo-a");
        let repo_b = std::env::temp_dir().join("githunk-unified-repo-b");
        let mut store = WorkspaceStore::default();
        let id_a = store.record_repository(&repo_a, Some("repo-a"));
        let id_b = store.record_repository(&repo_b, Some("repo-b"));
        let ws_id = store.create_workspace(
            "Main".into(),
            WorkspaceColor::Blue,
            None,
            vec![repo_a.clone(), repo_b.clone()],
        );
        store.set_session_tabs(
            vec![HUB_TAB_ID.to_owned(), id_a.clone(), id_b.clone()],
            Some(id_b.clone()),
        );
        save(&file, &store).expect("save unified store");

        let mut loaded = load(&file);
        assert_eq!(loaded.tabs(), &[HUB_TAB_ID, "repo-a", "repo-b"]);
        assert_eq!(loaded.active_tab_id(), Some("repo-b"));
        assert_eq!(
            loaded.get(&ws_id).unwrap().repositories,
            vec![id_a.clone(), id_b.clone()]
        );

        loaded.remove_repository(&repo_b);
        assert_eq!(loaded.repository_paths(), vec![repo_a]);
        assert_eq!(loaded.get(&ws_id).unwrap().repositories, vec![id_a]);
        assert_eq!(loaded.tabs(), &[HUB_TAB_ID, "repo-a"]);
        assert_eq!(loaded.active_tab_id(), None);
        let _ = fs::remove_file(file);
    }

    #[test]
    fn custom_repository_display_name_round_trips_and_resets_to_default() {
        let dir = std::env::temp_dir().join(format!("githunk-ws-alias-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("workspaces.json");
        let repo = PathBuf::from("/tmp/githunk-alias-repo");

        let mut store = WorkspaceStore::default();
        store.record_repository(&repo, None);
        assert_eq!(store.display_name_for_path(&repo), None);

        assert!(store.set_display_name(&repo, Some("  Payments API  ".to_owned())));
        assert_eq!(store.display_name_for_path(&repo), Some("Payments API"));
        assert_eq!(
            store.display_names_map().get(&repo).map(String::as_str),
            Some("Payments API")
        );

        store.record_repository(&repo, None);
        assert_eq!(store.display_name_for_path(&repo), Some("Payments API"));

        save(&file, &store).expect("save alias");
        let mut loaded = load(&file);
        assert_eq!(loaded.display_name_for_path(&repo), Some("Payments API"));

        assert!(loaded.set_display_name(&repo, Some("   ".to_owned())));
        assert_eq!(loaded.display_name_for_path(&repo), None);
        assert!(loaded.display_names_map().is_empty());

        let _ = fs::remove_file(file);
    }
}
