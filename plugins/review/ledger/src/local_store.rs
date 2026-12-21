use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::{
    BranchReviewBookmark, ReviewLedgerError, ReviewLedgerStore, ReviewQuery, ReviewRecord,
    ReviewRecordSource, ReviewStoreStats, ReviewTarget,
};
use chrono::{Datelike, Local, TimeZone, Utc};
use serde::{Serialize, de::DeserializeOwned};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn canonicalize_store_key(root: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(root) {
        return canon;
    }
    let mut suffix = Vec::new();
    let mut cur = Some(root);
    while let Some(p) = cur {
        if let Ok(canon) = fs::canonicalize(p) {
            let mut res = canon;
            for part in suffix.into_iter().rev() {
                res.push(part);
            }
            return res;
        }
        if let Some(name) = p.file_name() {
            suffix.push(name.to_os_string());
            cur = p.parent().filter(|parent| !parent.as_os_str().is_empty());
        } else {
            break;
        }
    }
    root.to_path_buf()
}

fn store_lock_for(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = canonicalize_store_key(root);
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
                // Pad both ends by 1 day so local-vs-UTC shard boundary differences never skip a record,
                // and intersect against existing shard files so wide timestamp bounds remain O(existing shards).
                let padded_since = since.saturating_sub(86_400);
                let padded_until = until.saturating_add(86_400);
                let existing_months = self.list_record_months()?;
                let mut combined = Vec::new();
                for (year, month) in existing_months {
                    if month_shard_overlaps(year, month, padded_since, padded_until) {
                        combined.extend(self.load_records_for_month(year, month)?);
                    }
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

fn month_shard_overlaps(year: i32, month: u32, start_ts: i64, end_ts: i64) -> bool {
    let Some(month_start) = Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0).single() else {
        return true;
    };
    let (next_year, next_month) = if month == 12 {
        (year.saturating_add(1), 1)
    } else {
        (year, month + 1)
    };
    let Some(next_start) = Utc
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .single()
    else {
        return true;
    };
    // Pad each UTC month by 1 day on both sides to account for local timezone offsets
    // when shards are named from Local timestamps.
    let shard_low = month_start.timestamp().saturating_sub(86_400);
    let shard_high = next_start.timestamp().saturating_add(86_400);
    start_ts <= shard_high && end_ts >= shard_low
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

    match fs::copy(path, &backup.path) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if fs::rename(temporary, path).is_ok() {
                return Ok(());
            }
            return Err(original_error);
        }
        Err(error) => return Err(error),
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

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
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::{
        ReviewAuthorRef, ReviewCategory, ReviewComment, ReviewSeverity, ReviewSource, ReviewVerdict,
    };
    use chrono::{Local, TimeZone};

    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "githunk-review-ledger-{label}-{}-{ts}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sample_author(name: &str, email: &str) -> ReviewAuthorRef {
        ReviewAuthorRef {
            name: name.to_owned(),
            email: email.to_owned(),
        }
    }

    fn sample_record(id: &str, repo_id: &str, created_at: i64) -> ReviewRecord {
        ReviewRecord {
            id: id.to_owned(),
            source: ReviewSource::Local,
            repo_id: repo_id.to_owned(),
            submodule_path: None,
            target: ReviewTarget::CommitRange {
                base_oid: "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2".to_owned(),
                target_oid: "b8f12c90e5f6a1b2c3d4e5f6a1b2c3d4e5f6b8f1".to_owned(),
                branch_name: Some("feat-pay".to_owned()),
            },
            reviewer: sample_author("Jarven", "jarven@example.com"),
            reviewees: vec![sample_author("Alice", "alice@example.com")],
            verdict: ReviewVerdict::ChangesRequested,
            summary: "需要补齐幂等校验".to_owned(),
            comments: vec![
                ReviewComment {
                    id: "c1".to_owned(),
                    path: "crates/pay/src/checkout.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(42),
                    end_line: Some(48),
                    code_excerpt: None,
                    extra_snippets: Vec::new(),
                    severity: ReviewSeverity::Blocker,
                    category: ReviewCategory::Bug,
                    body: "扣款重试路径未做幂等键校验。".to_owned(),
                    target_author: Some(sample_author("Alice", "alice@example.com")),
                    resolved: false,
                    created_at,
                },
                ReviewComment {
                    id: "c2".to_owned(),
                    path: "crates/pay/src/checkout.rs".to_owned(),
                    side: Some("modified".to_owned()),
                    start_line: Some(91),
                    end_line: Some(91),
                    code_excerpt: None,
                    extra_snippets: Vec::new(),
                    severity: ReviewSeverity::Note,
                    category: ReviewCategory::General,
                    body: "这里命名很清晰。".to_owned(),
                    target_author: None,
                    resolved: false,
                    created_at: created_at + 1,
                },
            ],
            total_files: 3,
            covered_commits: 4,
            covered_insertions: 120,
            covered_deletions: 18,
            created_at,
            updated_at: created_at,
        }
    }

    #[test]
    fn saves_upserts_queries_across_monthly_shards_and_deletes_records() {
        let dir = TempDir::new("records");
        let store = LocalReviewStore::new(&dir.0);

        let nov_ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let oct_ts = Local
            .with_ymd_and_hms(2026, 12, 15, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp();

        let mut rec_nov = sample_record("r-nov", "repo-githunk", nov_ts);
        let rec_oct = sample_record("r-oct", "repo-other", oct_ts);
        store.save_record(&rec_nov).unwrap();
        store.save_record(&rec_oct).unwrap();

        // Compact JSON: no pretty-printing newlines
        let raw_shard = std::fs::read_to_string(dir.0.join("records-2027-01.json")).unwrap();
        assert!(!raw_shard.contains('\n'));
        assert!(!raw_shard.contains("\"resolved\":false"));
        assert!(!raw_shard.contains("submodule_path"));

        // Upsert existing record in same shard
        rec_nov.summary = "updated".to_owned();
        store.save_record(&rec_nov).unwrap();

        let all = store.load_all_records().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, "r-nov");
        assert_eq!(all[0].summary, "updated");

        let counts = all[0].issue_counts();
        assert_eq!(counts.blockers, 1);
        assert_eq!(counts.notes, 1);
        assert_eq!(counts.total_issues(), 1);

        let mut repo_ids = HashSet::new();
        repo_ids.insert("repo-githunk".to_owned());
        let queried = store
            .query_records(&ReviewQuery {
                since_ts: Some(nov_ts - 3600),
                until_ts: Some(nov_ts + 3600),
                repo_ids: Some(repo_ids),
            })
            .unwrap();
        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0].id, "r-nov");

        // find_latest_record_for_target distinguishes submodule_path
        let found = store
            .find_latest_record_for_target("repo-githunk", None, &rec_nov.target)
            .unwrap();
        assert_eq!(found.as_ref().map(|r| r.id.as_str()), Some("r-nov"));
        let found_sub = store
            .find_latest_record_for_target("repo-githunk", Some("crates/sub"), &rec_nov.target)
            .unwrap();
        assert!(found_sub.is_none());

        assert!(store.delete_record("r-oct", oct_ts).unwrap());
        assert!(!store.delete_record("r-oct", oct_ts).unwrap());
        assert_eq!(store.load_all_records().unwrap().len(), 1);
    }

    #[test]
    fn bookmarks_persist_and_remove_cleanly() {
        let dir = TempDir::new("bookmarks");
        let store = LocalReviewStore::new(&dir.0);
        let common_dir = PathBuf::from("/repos/githunk/.git");

        let bookmark = BranchReviewBookmark {
            repo_common_dir: common_dir.clone(),
            branch_ref: "refs/heads/feat-pay".to_owned(),
            last_reviewed_oid: "b8f12c90".to_owned(),
            base_branch: Some("main".to_owned()),
            last_review_id: "r1".to_owned(),
            updated_at: 200,
        };
        store.upsert_bookmark(bookmark.clone()).unwrap();
        assert_eq!(
            store
                .bookmark_for(&common_dir, "refs/heads/feat-pay")
                .unwrap(),
            Some(bookmark)
        );
        assert_eq!(store.stats().total_bookmarks, 1);

        assert!(
            store
                .remove_bookmark(&common_dir, "refs/heads/feat-pay")
                .unwrap()
        );
        assert_eq!(store.stats().total_bookmarks, 0);
    }

    #[test]
    fn corrupt_shard_refuses_overwrite_and_preserves_original_bytes() {
        let dir = TempDir::new("corrupt-shard");
        let store = LocalReviewStore::new(&dir.0);
        let ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        let shard = dir.0.join("records-2027-01.json");
        let corrupt = "{not valid json";
        std::fs::write(&shard, corrupt).unwrap();

        let rec = sample_record("r-new", "repo-githunk", ts);
        assert!(matches!(
            store.save_record(&rec),
            Err(ReviewLedgerError::Json(_))
        ));
        assert_eq!(std::fs::read_to_string(&shard).unwrap(), corrupt);
    }

    #[test]
    fn concurrent_saves_preserve_all_records() {
        let dir = TempDir::new("concurrent-records");
        let store = LocalReviewStore::new(&dir.0);
        let ts = Local
            .with_ymd_and_hms(2027, 1, 18, 15, 0, 0)
            .single()
            .unwrap()
            .timestamp();
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = store.clone();
                scope.spawn(move || {
                    let rec = sample_record(&format!("r-{i}"), "repo-githunk", ts);
                    store.save_record(&rec).unwrap();
                });
            }
        });
        assert_eq!(store.load_all_records().unwrap().len(), 8);
    }

    #[test]
    fn wide_query_finds_saved_records_across_large_bounds() {
        let dir = TempDir::new("wide-query");
        let store = LocalReviewStore::new(&dir.0);
        let rec = sample_record("r-wide", "repo|one", 1_700_000_000);
        store.save_record(&rec).unwrap();
        let found = store
            .query_records(&ReviewQuery {
                since_ts: Some(0),
                until_ts: Some(i64::MAX / 2),
                ..ReviewQuery::default()
            })
            .unwrap();
        assert_eq!(found.len(), 1);
    }
}
