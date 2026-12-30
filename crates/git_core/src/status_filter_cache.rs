//! MRU cache for `repo_uses_clean_smudge_filters`, keyed by
//! `(common_dir, git_dir)` so linked worktrees keep independent entries while
//! eviction by `common_dir` clears all worktrees of a closed repository.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use parking_lot::Mutex;

const FILTER_CACHE_CAPACITY: usize = 16;

type OptionalFileStamp = Option<crate::FileStamp>;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedFilterCheck {
    common_dir: PathBuf,
    git_dir: PathBuf,
    config_stamp: OptionalFileStamp,
    index_stamp: OptionalFileStamp,
    root_attrs_stamp: OptionalFileStamp,
    uses_filters: bool,
}

#[derive(Default)]
struct FilterCacheTable {
    entries: Vec<CachedFilterCheck>,
}

impl FilterCacheTable {
    fn get(
        &mut self,
        common_dir: &Path,
        git_dir: &Path,
        config_stamp: OptionalFileStamp,
        index_stamp: OptionalFileStamp,
        root_attrs_stamp: OptionalFileStamp,
    ) -> Option<bool> {
        let pos = self.entries.iter().position(|e| {
            githunk_util::path::paths_equivalent_lexical(&e.common_dir, common_dir)
                && githunk_util::path::paths_equivalent_lexical(&e.git_dir, git_dir)
        })?;
        let entry = &self.entries[pos];
        if entry.config_stamp == config_stamp
            && entry.index_stamp == index_stamp
            && entry.root_attrs_stamp == root_attrs_stamp
        {
            let res = entry.uses_filters;
            let moved = self.entries.remove(pos);
            self.entries.push(moved);
            return Some(res);
        }
        self.entries.remove(pos);
        None
    }

    fn insert(&mut self, entry: CachedFilterCheck) {
        if let Some(pos) = self.entries.iter().position(|e| {
            githunk_util::path::paths_equivalent_lexical(&e.common_dir, &entry.common_dir)
                && githunk_util::path::paths_equivalent_lexical(&e.git_dir, &entry.git_dir)
        }) {
            self.entries.remove(pos);
        } else if self.entries.len() >= FILTER_CACHE_CAPACITY {
            self.entries.remove(0);
        }
        self.entries.push(entry);
    }

    fn evict_common_dir(&mut self, common_dir: &Path) {
        self.entries
            .retain(|e| !githunk_util::path::paths_equivalent(&e.common_dir, common_dir));
    }
}

fn filter_cache() -> &'static Mutex<FilterCacheTable> {
    static CACHE: OnceLock<Mutex<FilterCacheTable>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(FilterCacheTable::default()))
}

pub(crate) fn evict_filter_cache(common_dir: Option<&Path>) {
    let Some(cd) = common_dir else {
        return;
    };
    filter_cache().lock().evict_common_dir(cd);
}

pub(crate) fn repo_uses_clean_smudge_filters(repo: &gix::Repository) -> bool {
    let common_dir = repo.common_dir().to_path_buf();
    let git_dir = repo.git_dir().to_path_buf();
    let config_stamp = crate::file_stamp(&common_dir.join("config"));
    let index_stamp = crate::file_stamp(&repo.index_path());
    let root_attrs_stamp = repo
        .workdir()
        .and_then(|wd| crate::file_stamp(&wd.join(".gitattributes")));
    if let Some(cached) = filter_cache().lock().get(
        &common_dir,
        &git_dir,
        config_stamp,
        index_stamp,
        root_attrs_stamp,
    ) {
        return cached;
    }
    let uses_filters = crate::status::compute_repo_uses_clean_smudge_filters(repo);
    filter_cache().lock().insert(CachedFilterCheck {
        common_dir,
        git_dir,
        config_stamp,
        index_stamp,
        root_attrs_stamp,
        uses_filters,
    });
    uses_filters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_cache_isolates_linked_worktrees_and_evicts_by_common_dir() {
        let mut table = FilterCacheTable::default();
        let common = PathBuf::from("/tmp/repo/.git");
        let main_git = common.clone();
        let wt_git = common.join("worktrees").join("wt-a");
        let other_common = PathBuf::from("/tmp/other/.git");

        table.insert(CachedFilterCheck {
            common_dir: common.clone(),
            git_dir: main_git.clone(),
            config_stamp: None,
            index_stamp: None,
            root_attrs_stamp: None,
            uses_filters: false,
        });
        table.insert(CachedFilterCheck {
            common_dir: common.clone(),
            git_dir: wt_git.clone(),
            config_stamp: None,
            index_stamp: None,
            root_attrs_stamp: None,
            uses_filters: true,
        });
        table.insert(CachedFilterCheck {
            common_dir: other_common.clone(),
            git_dir: other_common.clone(),
            config_stamp: None,
            index_stamp: None,
            root_attrs_stamp: None,
            uses_filters: true,
        });

        assert_eq!(table.entries.len(), 3);
        assert_eq!(table.get(&common, &main_git, None, None, None), Some(false));
        assert_eq!(table.get(&common, &wt_git, None, None, None), Some(true));

        table.evict_common_dir(&common);
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.entries[0].common_dir, other_common);
    }
}
