use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use chrono::{Datelike, Duration, Local, TimeZone, Utc};
use serde::{Serialize, de::DeserializeOwned};

use crate::model::{
    BranchReviewBookmark, ReviewLedgerError, ReviewLedgerStore, ReviewQuery, ReviewRecord,
    ReviewRecordSource, ReviewStoreStats, ReviewTarget,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn store_lock_for(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let registry = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = registry
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

const BOOKMARKS_FILE: &str = "bookmarks.json";

pub fn default_reviews_dir() -> PathBuf {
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
    base.join("reviews")
}

#[derive(Clone, Debug)]
pub struct LocalReviewStore {
    root: PathBuf,
}

impl LocalReviewStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_location() -> Self {
        Self::new(default_reviews_dir())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn save_record(&self, record: &ReviewRecord) -> Result<(), ReviewLedgerError> {
        let lock = store_lock_for(&self.root);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (year, month) = month_for_timestamp(record.created_at);
        let path = self.month_shard_path(year, month);
        let mut records: Vec<ReviewRecord> = load_json_list_strict(&path)?;
        if let Some(existing) = records.iter_mut().find(|item| item.id == record.id) {
            *existing = record.clone();
        } else {
            records.push(record.clone());
        }
        records.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        save_json(&path, &records)?;
        Ok(())
    }

    pub fn delete_record(&self, id: &str, created_at: i64) -> Result<bool, ReviewLedgerError> {
        let lock = store_lock_for(&self.root);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (year, month) = month_for_timestamp(created_at);
        let path = self.month_shard_path(year, month);
        if !path.exists() {
            return Ok(false);
        }
        let mut records: Vec<ReviewRecord> = load_json_list_strict(&path)?;
        let before = records.len();
        records.retain(|item| item.id != id);
        if records.len() == before {
            return Ok(false);
        }
        save_json(&path, &records)?;
        Ok(true)
    }

    pub fn load_records_for_month(
        &self,
        year: i32,
        month: u32,
    ) -> Result<Vec<ReviewRecord>, ReviewLedgerError> {
        load_json_list_lenient(&self.month_shard_path(year, month))
    }

    pub fn load_all_records(&self) -> Result<Vec<ReviewRecord>, ReviewLedgerError> {
        let mut all = Vec::new();
        for (year, month) in self.list_record_months()? {
            all.extend(self.load_records_for_month(year, month)?);
        }
        all.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(all)
    }

    pub fn find_latest_record_for_target(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        target: &ReviewTarget,
    ) -> Result<Option<ReviewRecord>, ReviewLedgerError> {
        let records = self.load_all_records()?;
        Ok(records.into_iter().find(|record| {
            record.repo_id == repo_id
                && record.submodule_path.as_deref() == submodule_path
                && &record.target == target
        }))
    }

    pub fn load_bookmarks(&self) -> Result<Vec<BranchReviewBookmark>, ReviewLedgerError> {
        load_json_list_lenient(&self.root.join(BOOKMARKS_FILE))
    }

    pub fn bookmark_for(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<Option<BranchReviewBookmark>, ReviewLedgerError> {
        let bookmarks = self.load_bookmarks()?;
        Ok(bookmarks.into_iter().find(|bookmark| {
            bookmark.repo_common_dir == common_dir && bookmark.branch_ref == branch_ref
        }))
    }

    pub fn upsert_bookmark(&self, bookmark: BranchReviewBookmark) -> Result<(), ReviewLedgerError> {
        let lock = store_lock_for(&self.root);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = self.root.join(BOOKMARKS_FILE);
        let mut bookmarks: Vec<BranchReviewBookmark> = load_json_list_strict(&path)?;
        if let Some(existing) = bookmarks.iter_mut().find(|item| {
            item.repo_common_dir == bookmark.repo_common_dir
                && item.branch_ref == bookmark.branch_ref
        }) {
            *existing = bookmark;
        } else {
            bookmarks.push(bookmark);
        }
        save_json(&path, &bookmarks)?;
        Ok(())
    }

    pub fn remove_bookmark(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<bool, ReviewLedgerError> {
        let lock = store_lock_for(&self.root);
        let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = self.root.join(BOOKMARKS_FILE);
        if !path.exists() {
            return Ok(false);
        }
        let mut bookmarks: Vec<BranchReviewBookmark> = load_json_list_strict(&path)?;
        let before = bookmarks.len();
        bookmarks
            .retain(|item| !(item.repo_common_dir == common_dir && item.branch_ref == branch_ref));
        if bookmarks.len() == before {
            return Ok(false);
        }
        save_json(&path, &bookmarks)?;
        Ok(true)
    }

    pub fn stats(&self) -> ReviewStoreStats {
        let total_records = self.load_all_records().map(|list| list.len()).unwrap_or(0);
        let total_bookmarks = self.load_bookmarks().map(|list| list.len()).unwrap_or(0);
        ReviewStoreStats {
            total_records,
            total_bookmarks,
        }
    }

    fn month_shard_path(&self, year: i32, month: u32) -> PathBuf {
        self.root.join(format!("records-{year:04}-{month:02}.json"))
    }

    fn list_record_months(&self) -> Result<Vec<(i32, u32)>, ReviewLedgerError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut months = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some((year, month)) = parse_month_shard_name(name) {
                months.push((year, month));
            }
        }
        months.sort();
        months.dedup();
        Ok(months)
    }
}

impl ReviewRecordSource for LocalReviewStore {
    fn source_id(&self) -> &'static str {
        "local"
    }

    fn query_records(&self, query: &ReviewQuery) -> Result<Vec<ReviewRecord>, ReviewLedgerError> {
        let mut records = match (query.since_ts, query.until_ts) {
            (Some(since), Some(until)) if since <= until => {
                // Pad both ends by 1 day so local-vs-UTC shard boundary differences never skip a record.
                let padded_since = since.saturating_sub(86_400);
                let padded_until = until.saturating_add(86_400);
                let target_months = months_between(padded_since, padded_until);
                let mut combined = Vec::new();
                for (year, month) in target_months {
                    combined.extend(self.load_records_for_month(year, month)?);
                }
                combined
            }
            _ => self.load_all_records()?,
        };

        let mut seen = HashSet::new();
        records.retain(|record| {
            if !seen.insert(record.id.clone()) {
                return false;
            }
            if let Some(since) = query.since_ts
                && record.created_at < since
            {
                return false;
            }
            if let Some(until) = query.until_ts
                && record.created_at > until
            {
                return false;
            }
            if let Some(repo_ids) = &query.repo_ids
                && !repo_ids.contains(&record.repo_id)
            {
                return false;
            }
            true
        });
        records.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(records)
    }
}

impl ReviewLedgerStore for LocalReviewStore {
    fn save_record(&self, record: &ReviewRecord) -> Result<(), ReviewLedgerError> {
        LocalReviewStore::save_record(self, record)
    }

    fn delete_record(&self, id: &str, created_at: i64) -> Result<bool, ReviewLedgerError> {
        LocalReviewStore::delete_record(self, id, created_at)
    }

    fn load_all_records(&self) -> Result<Vec<ReviewRecord>, ReviewLedgerError> {
        LocalReviewStore::load_all_records(self)
    }

    fn find_latest_record_for_target(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        target: &ReviewTarget,
    ) -> Result<Option<ReviewRecord>, ReviewLedgerError> {
        LocalReviewStore::find_latest_record_for_target(self, repo_id, submodule_path, target)
    }

    fn load_bookmarks(&self) -> Result<Vec<BranchReviewBookmark>, ReviewLedgerError> {
        LocalReviewStore::load_bookmarks(self)
    }

    fn bookmark_for(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<Option<BranchReviewBookmark>, ReviewLedgerError> {
        LocalReviewStore::bookmark_for(self, common_dir, branch_ref)
    }

    fn upsert_bookmark(&self, bookmark: BranchReviewBookmark) -> Result<(), ReviewLedgerError> {
        LocalReviewStore::upsert_bookmark(self, bookmark)
    }

    fn remove_bookmark(
        &self,
        common_dir: &Path,
        branch_ref: &str,
    ) -> Result<bool, ReviewLedgerError> {
        LocalReviewStore::remove_bookmark(self, common_dir, branch_ref)
    }

    fn stats(&self) -> ReviewStoreStats {
        LocalReviewStore::stats(self)
    }
}

fn month_for_timestamp(ts: i64) -> (i32, u32) {
    if let Some(dt) = Local.timestamp_opt(ts, 0).single() {
        return (dt.year(), dt.month());
    }
    if let Some(dt) = Utc.timestamp_opt(ts, 0).single() {
        return (dt.year(), dt.month());
    }
    (1970, 1)
}

fn months_between(start_ts: i64, end_ts: i64) -> Vec<(i32, u32)> {
    let (start_y, start_m) = month_for_timestamp(start_ts);
    let (end_y, end_m) = month_for_timestamp(end_ts);
    let mut months = Vec::new();
    let mut y = start_y;
    let mut m = start_m;
    while (y, m) <= (end_y, end_m) {
        months.push((y, m));
        if m == 12 {
            y += 1;
            m = 1;
        } else {
            m += 1;
        }
    }
    // Also ensure UTC month boundaries are covered for records written near midnight.
    if let (Some(utc_start), Some(utc_end)) = (
        Utc.timestamp_opt(start_ts, 0).single(),
        Utc.timestamp_opt(end_ts, 0).single(),
    ) {
        let mut cursor = utc_start.date_naive();
        let last = utc_end.date_naive();
        while cursor <= last {
            let pair = (cursor.year(), cursor.month());
            if !months.contains(&pair) {
                months.push(pair);
            }
            cursor = match cursor.checked_add_signed(Duration::days(15)) {
                Some(next) => next,
                None => break,
            };
        }
        let end_pair = (last.year(), last.month());
        if !months.contains(&end_pair) {
            months.push(end_pair);
        }
    }
    months.sort();
    months.dedup();
    months
}

fn parse_month_shard_name(name: &str) -> Option<(i32, u32)> {
    let inner = name.strip_prefix("records-")?.strip_suffix(".json")?;
    let (year_str, month_str) = inner.split_once('-')?;
    if year_str.len() != 4 || month_str.len() != 2 {
        return None;
    }
    let year: i32 = year_str.parse().ok()?;
    let month: u32 = month_str.parse().ok()?;
    (1..=12).contains(&month).then_some((year, month))
}

fn load_json_list_strict<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, ReviewLedgerError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    Ok(serde_json::from_str::<Vec<T>>(&text)?)
}

fn load_json_list_lenient<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, ReviewLedgerError> {
    match load_json_list_strict(path) {
        Ok(list) => Ok(list),
        Err(ReviewLedgerError::Json(error)) => {
            log::warn!("Could not parse {}: {error}", path.display());
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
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

fn create_unique_file(
    parent: &Path,
    file_name: &std::ffi::OsStr,
    extension: &str,
) -> io::Result<(PathBuf, File)> {
    loop {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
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
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Path has no file name"))?;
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
