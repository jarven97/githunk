use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_git_types::{ActivityBranchScope, CommitLineStats, RepoActivityHeaderScan};

const MAX_CACHED_REPOS: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskCacheSummary {
    pub files: usize,
    pub commits: usize,
    pub total_bytes: u64,
}

#[derive(Default)]
pub struct ActivityMemoryCache {
    headers: HashMap<(PathBuf, ActivityBranchScope, bool), Arc<RepoActivityHeaderScan>>,
    line_stats: HashMap<PathBuf, Arc<HashMap<[u8; 20], CommitLineStats>>>,
    repo_order: VecDeque<PathBuf>,
}

impl ActivityMemoryCache {
    fn touch_repo(&mut self, common_dir: &Path) {
        if let Some(ix) = self.repo_order.iter().position(|dir| dir == common_dir) {
            self.repo_order.remove(ix);
        }
        self.repo_order.push_back(common_dir.to_path_buf());
        while self.repo_order.len() > MAX_CACHED_REPOS {
            if let Some(evicted) = self.repo_order.pop_front() {
                self.headers.retain(|(dir, _, _), _| dir != &evicted);
                self.line_stats.remove(&evicted);
            }
        }
    }
    pub fn get_headers(
        &self,
        common_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        refs_fingerprint: u64,
    ) -> Option<&RepoActivityHeaderScan> {
        let key = (common_dir.to_path_buf(), scope.clone(), use_mailmap);
        self.headers
            .get(&key)
            .filter(|scan| scan.refs_fingerprint == refs_fingerprint)
            .map(Arc::as_ref)
    }

    pub fn get_headers_fingerprint(
        &self,
        common_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
    ) -> Option<u64> {
        let key = (common_dir.to_path_buf(), scope.clone(), use_mailmap);
        self.headers.get(&key).map(|scan| scan.refs_fingerprint)
    }

    pub fn get_headers_any_fp(
        &self,
        common_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
    ) -> Option<&RepoActivityHeaderScan> {
        let key = (common_dir.to_path_buf(), scope.clone(), use_mailmap);
        self.headers.get(&key).map(Arc::as_ref)
    }

    pub fn get_headers_any_fp_arc(
        &self,
        common_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
    ) -> Option<Arc<RepoActivityHeaderScan>> {
        let key = (common_dir.to_path_buf(), scope.clone(), use_mailmap);
        self.headers.get(&key).cloned()
    }

    pub fn put_headers(
        &mut self,
        scope: ActivityBranchScope,
        use_mailmap: bool,
        scan: RepoActivityHeaderScan,
    ) {
        let common_dir = scan.common_dir.clone();
        // Evict previous (scope, use_mailmap) snapshots for the same repo so
        // toggling options doesn't pin multiple full-history commit vectors.
        self.headers.retain(|(dir, _, _), _| dir != &common_dir);
        let key = (common_dir.clone(), scope, use_mailmap);
        self.headers.insert(key, Arc::new(scan));
        self.touch_repo(&common_dir);
    }

    pub fn line_stats_for(&self, common_dir: &Path) -> Option<&HashMap<[u8; 20], CommitLineStats>> {
        self.line_stats.get(common_dir).map(Arc::as_ref)
    }

    pub fn line_stats_arc(
        &self,
        common_dir: &Path,
    ) -> Option<Arc<HashMap<[u8; 20], CommitLineStats>>> {
        self.line_stats.get(common_dir).cloned()
    }

    pub fn merge_line_stats(
        &mut self,
        common_dir: &Path,
        stats: HashMap<[u8; 20], CommitLineStats>,
    ) {
        let entry = self
            .line_stats
            .entry(common_dir.to_path_buf())
            .or_insert_with(|| Arc::new(HashMap::new()));
        Arc::make_mut(entry).extend(stats);
        self.touch_repo(common_dir);
    }

    pub fn invalidate_repo(&mut self, common_dir: &Path) {
        self.headers.retain(|(dir, _, _), _| dir != common_dir);
        if !self.line_stats.contains_key(common_dir) {
            self.repo_order.retain(|dir| dir != common_dir);
        }
    }

    pub fn clear(&mut self) {
        self.headers.clear();
        self.line_stats.clear();
        self.repo_order.clear();
    }
}

#[cfg(not(target_family = "wasm"))]
mod disk {
    use super::*;
    use githunk_git_types::{ActivityCommitRecord, RawActivityAuthor};
    use sha2::{Digest, Sha256};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, ErrorKind, Read, Write};
    use std::sync::atomic::{AtomicU64, Ordering};

    const CACHE_MAGIC: &[u8; 8] = b"GHACT001";
    const HEADERS_CACHE_MAGIC: &[u8; 8] = b"GHHDR001";
    const HEADER_BYTES: usize = 16;
    const RECORD_BYTES: usize = 32;
    const COMMIT_HEADER_RECORD_BYTES: usize = 41;

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    pub fn default_activity_cache_dir() -> PathBuf {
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
        base.join("cache").join("activity")
    }

    fn repo_cache_key_prefix(common_dir: &Path) -> String {
        let mut hasher = Sha256::new();
        hasher.update(common_dir.to_string_lossy().as_bytes());
        let digest = hasher.finalize();
        let mut prefix = String::with_capacity(16);
        for byte in &digest[..8] {
            prefix.push_str(&format!("{byte:02x}"));
        }
        prefix
    }

    pub fn repo_cache_file_path(cache_dir: &Path, common_dir: &Path) -> PathBuf {
        cache_dir.join(format!("{}.bin", repo_cache_key_prefix(common_dir)))
    }

    pub fn repo_headers_cache_file_path(cache_dir: &Path, common_dir: &Path) -> PathBuf {
        cache_dir.join(format!("{}.hdr", repo_cache_key_prefix(common_dir)))
    }

    pub fn load_line_stats_cache(
        cache_dir: &Path,
        common_dir: &Path,
    ) -> HashMap<[u8; 20], CommitLineStats> {
        let path = repo_cache_file_path(cache_dir, common_dir);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return HashMap::new(),
            Err(error) => {
                log::warn!("Could not open activity cache {}: {error}", path.display());
                return HashMap::new();
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = file.read_to_end(&mut bytes) {
            log::warn!("Could not read activity cache {}: {error}", path.display());
            return HashMap::new();
        }
        decode_line_stats_bytes(&bytes).unwrap_or_else(|| {
            log::warn!(
                "Corrupt or outdated activity cache {}, rebuilding on demand",
                path.display()
            );
            HashMap::new()
        })
    }

    fn decode_line_stats_bytes(bytes: &[u8]) -> Option<HashMap<[u8; 20], CommitLineStats>> {
        if bytes.len() < HEADER_BYTES || &bytes[..8] != CACHE_MAGIC {
            return None;
        }
        let count = u64::from_le_bytes(bytes[8..16].try_into().ok()?) as usize;
        let expected_len = HEADER_BYTES.checked_add(count.checked_mul(RECORD_BYTES)?)?;
        if bytes.len() != expected_len {
            return None;
        }
        let mut map = HashMap::with_capacity(count);
        let (chunks, _) = bytes[HEADER_BYTES..].as_chunks::<RECORD_BYTES>();
        for chunk in chunks {
            let oid: [u8; 20] = chunk[0..20].try_into().ok()?;
            let insertions = u32::from_le_bytes(chunk[20..24].try_into().ok()?);
            let deletions = u32::from_le_bytes(chunk[24..28].try_into().ok()?);
            let files_changed = u32::from_le_bytes(chunk[28..32].try_into().ok()?);
            map.insert(
                oid,
                CommitLineStats {
                    insertions,
                    deletions,
                    files_changed,
                },
            );
        }
        Some(map)
    }

    pub fn save_line_stats_cache(
        cache_dir: &Path,
        common_dir: &Path,
        stats: &HashMap<[u8; 20], CommitLineStats>,
    ) -> io::Result<()> {
        let path = repo_cache_file_path(cache_dir, common_dir);
        let parent = path.parent().unwrap_or(cache_dir);
        fs::create_dir_all(parent)?;
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidInput, "Cache path has no file name")
        })?;
        let (temp_path, mut file) = create_unique_file(parent, file_name, "tmp")?;
        let temp = TempFileGuard::new(temp_path);

        let mut buffer = Vec::with_capacity(HEADER_BYTES + stats.len() * RECORD_BYTES);
        buffer.extend_from_slice(CACHE_MAGIC);
        buffer.extend_from_slice(&(stats.len() as u64).to_le_bytes());
        for (oid, entry) in stats {
            buffer.extend_from_slice(oid);
            buffer.extend_from_slice(&entry.insertions.to_le_bytes());
            buffer.extend_from_slice(&entry.deletions.to_le_bytes());
            buffer.extend_from_slice(&entry.files_changed.to_le_bytes());
        }

        file.write_all(&buffer)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp.path, &path)?;
        Ok(())
    }

    pub fn load_headers_cache(
        cache_dir: &Path,
        common_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
    ) -> Option<RepoActivityHeaderScan> {
        let path = repo_headers_cache_file_path(cache_dir, common_dir);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn!(
                    "Could not open activity headers cache {}: {error}",
                    path.display()
                );
                return None;
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = file.read_to_end(&mut bytes) {
            log::warn!(
                "Could not read activity headers cache {}: {error}",
                path.display()
            );
            return None;
        }
        decode_headers_bytes(&bytes, common_dir, scope, use_mailmap)
    }

    fn read_bytes<'a>(cursor: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        if cursor.len() < len {
            return None;
        }
        let (head, rest) = cursor.split_at(len);
        *cursor = rest;
        Some(head)
    }

    fn read_u8(cursor: &mut &[u8]) -> Option<u8> {
        read_bytes(cursor, 1).map(|b| b[0])
    }

    fn read_u32(cursor: &mut &[u8]) -> Option<u32> {
        let b = read_bytes(cursor, 4)?;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }

    fn read_u64(cursor: &mut &[u8]) -> Option<u64> {
        let b = read_bytes(cursor, 8)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }

    fn read_str<'a>(cursor: &mut &'a [u8]) -> Option<&'a str> {
        let len = read_u32(cursor)? as usize;
        let raw = read_bytes(cursor, len)?;
        std::str::from_utf8(raw).ok()
    }

    fn decode_headers_bytes(
        bytes: &[u8],
        common_dir: &Path,
        expected_scope: &ActivityBranchScope,
        expected_mailmap: bool,
    ) -> Option<RepoActivityHeaderScan> {
        let mut cursor = bytes;
        if read_bytes(&mut cursor, 8)? != HEADERS_CACHE_MAGIC {
            return None;
        }
        let use_mailmap = match read_u8(&mut cursor)? {
            0 => false,
            1 => true,
            _ => return None,
        };
        if use_mailmap != expected_mailmap {
            return None;
        }
        let scope = match read_u8(&mut cursor)? {
            0 => ActivityBranchScope::LocalBranchesAndHead,
            1 => ActivityBranchScope::HeadOnly,
            2 => ActivityBranchScope::AllRefs,
            3 => ActivityBranchScope::SingleRef(read_str(&mut cursor)?.to_owned()),
            _ => return None,
        };
        if &scope != expected_scope {
            return None;
        }
        let refs_fingerprint = read_u64(&mut cursor)?;

        let tip_count = read_u32(&mut cursor)? as usize;
        let tip_bytes = read_bytes(&mut cursor, tip_count.checked_mul(20)?)?;
        let mut tip_oids = Vec::with_capacity(tip_count);
        for chunk in tip_bytes.as_chunks::<20>().0 {
            tip_oids.push(*chunk);
        }

        let author_count = read_u32(&mut cursor)? as usize;
        // Each author entry stores at least two u32 string length prefixes (8 bytes).
        if author_count > cursor.len() / 8 {
            return None;
        }
        let mut authors = Vec::with_capacity(author_count);
        for _ in 0..author_count {
            let name: Arc<str> = Arc::from(read_str(&mut cursor)?);
            let email: Arc<str> = Arc::from(read_str(&mut cursor)?);
            authors.push(RawActivityAuthor { name, email });
        }

        let commit_count = read_u32(&mut cursor)? as usize;
        let commit_bytes = read_bytes(
            &mut cursor,
            commit_count.checked_mul(COMMIT_HEADER_RECORD_BYTES)?,
        )?;
        if !cursor.is_empty() {
            return None;
        }
        let mut commits = Vec::with_capacity(commit_count);
        let author_len = authors.len() as u32;
        for chunk in commit_bytes.as_chunks::<COMMIT_HEADER_RECORD_BYTES>().0 {
            let oid: [u8; 20] = chunk[0..20].try_into().ok()?;
            let author_ix = u32::from_le_bytes(chunk[20..24].try_into().ok()?);
            if author_ix >= author_len {
                return None;
            }
            let authored_ts = i64::from_le_bytes(chunk[24..32].try_into().ok()?);
            let committed_ts = i64::from_le_bytes(chunk[32..40].try_into().ok()?);
            let is_merge = match chunk[40] {
                0 => false,
                1 => true,
                _ => return None,
            };
            commits.push(ActivityCommitRecord {
                oid,
                author_ix,
                authored_ts,
                committed_ts,
                is_merge,
            });
        }

        Some(RepoActivityHeaderScan {
            common_dir: common_dir.to_path_buf(),
            refs_fingerprint,
            tip_oids,
            authors,
            commits,
        })
    }

    pub fn save_headers_cache(
        cache_dir: &Path,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        scan: &RepoActivityHeaderScan,
    ) -> io::Result<()> {
        let path = repo_headers_cache_file_path(cache_dir, &scan.common_dir);
        let parent = path.parent().unwrap_or(cache_dir);
        fs::create_dir_all(parent)?;
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidInput, "Cache path has no file name")
        })?;
        let (temp_path, mut file) = create_unique_file(parent, file_name, "tmp")?;
        let temp = TempFileGuard::new(temp_path);

        let est_size = 64
            + scan.tip_oids.len() * 20
            + scan.authors.len() * 48
            + scan.commits.len() * COMMIT_HEADER_RECORD_BYTES;
        let mut buffer = Vec::with_capacity(est_size);
        buffer.extend_from_slice(HEADERS_CACHE_MAGIC);
        buffer.push(u8::from(use_mailmap));
        match scope {
            ActivityBranchScope::LocalBranchesAndHead => buffer.push(0),
            ActivityBranchScope::HeadOnly => buffer.push(1),
            ActivityBranchScope::AllRefs => buffer.push(2),
            ActivityBranchScope::SingleRef(name) => {
                buffer.push(3);
                buffer.extend_from_slice(&(name.len() as u32).to_le_bytes());
                buffer.extend_from_slice(name.as_bytes());
            }
        }
        buffer.extend_from_slice(&scan.refs_fingerprint.to_le_bytes());

        buffer.extend_from_slice(&(scan.tip_oids.len() as u32).to_le_bytes());
        for oid in &scan.tip_oids {
            buffer.extend_from_slice(oid);
        }

        buffer.extend_from_slice(&(scan.authors.len() as u32).to_le_bytes());
        for author in &scan.authors {
            let name_bytes = author.name.as_bytes();
            let email_bytes = author.email.as_bytes();
            buffer.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            buffer.extend_from_slice(name_bytes);
            buffer.extend_from_slice(&(email_bytes.len() as u32).to_le_bytes());
            buffer.extend_from_slice(email_bytes);
        }

        buffer.extend_from_slice(&(scan.commits.len() as u32).to_le_bytes());
        for commit in &scan.commits {
            buffer.extend_from_slice(&commit.oid);
            buffer.extend_from_slice(&commit.author_ix.to_le_bytes());
            buffer.extend_from_slice(&commit.authored_ts.to_le_bytes());
            buffer.extend_from_slice(&commit.committed_ts.to_le_bytes());
            buffer.push(u8::from(commit.is_merge));
        }

        file.write_all(&buffer)?;
        file.sync_all()?;
        drop(file);
        replace_file(&temp.path, &path)?;
        Ok(())
    }

    pub fn clear_line_stats_cache(cache_dir: &Path) -> io::Result<usize> {
        let entries = match fs::read_dir(cache_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("bin" | "hdr")
            ) {
                fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn line_stats_cache_summary(cache_dir: &Path) -> DiskCacheSummary {
        let entries = match fs::read_dir(cache_dir) {
            Ok(entries) => entries,
            Err(_) => return DiskCacheSummary::default(),
        };
        let mut summary = DiskCacheSummary::default();
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path.extension().and_then(|ext| ext.to_str());
            if !matches!(ext, Some("bin" | "hdr")) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let bytes = meta.len();
            summary.files += 1;
            summary.total_bytes = summary.total_bytes.saturating_add(bytes);
            if ext == Some("bin") && bytes >= HEADER_BYTES as u64 {
                summary.commits += ((bytes - HEADER_BYTES as u64) / RECORD_BYTES as u64) as usize;
            }
        }
        summary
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
                Err(error) if path.exists() => {
                    let parent = path.parent().unwrap_or_else(|| Path::new("."));
                    let file_name = path.file_name().ok_or_else(|| {
                        io::Error::new(ErrorKind::InvalidInput, "Cache path has no file name")
                    })?;
                    let (backup_path, backup_file) = create_unique_file(parent, file_name, "bak")?;
                    drop(backup_file);
                    let mut backup = TempFileGuard::new(backup_path);
                    fs::copy(path, &backup.path)?;
                    fs::remove_file(path)?;
                    if let Err(rename_err) = fs::rename(temporary, path) {
                        if fs::rename(&backup.path, path).is_err() {
                            backup.keep = true;
                        }
                        return Err(rename_err);
                    }
                    let _ = error;
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
    }

    struct TempFileGuard {
        path: PathBuf,
        keep: bool,
    }

    impl TempFileGuard {
        fn new(path: PathBuf) -> Self {
            Self { path, keep: false }
        }
    }

    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            if !self.keep {
                let _ = fs::remove_file(&self.path);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn unique_temp_dir(label: &str) -> PathBuf {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "githunk-activity-cache-{label}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        #[test]
        fn headers_cache_roundtrips_and_validates_scope_and_mailmap() {
            let cache_dir = unique_temp_dir("hdr-roundtrip");
            let common_dir = PathBuf::from("/tmp/example-repo/.git");
            let scan = RepoActivityHeaderScan {
                common_dir: common_dir.clone(),
                refs_fingerprint: 0xdead_beef_cafe_babe,
                tip_oids: vec![[1u8; 20], [2u8; 20]],
                authors: vec![
                    RawActivityAuthor {
                        name: Arc::from("Alice"),
                        email: Arc::from("alice@example.com"),
                    },
                    RawActivityAuthor {
                        name: Arc::from("Bob"),
                        email: Arc::from("bob@example.com"),
                    },
                ],
                commits: vec![
                    ActivityCommitRecord {
                        oid: [9u8; 20],
                        author_ix: 0,
                        authored_ts: 1_700_000_000,
                        committed_ts: 1_700_000_010,
                        is_merge: false,
                    },
                    ActivityCommitRecord {
                        oid: [8u8; 20],
                        author_ix: 1,
                        authored_ts: 1_700_000_100,
                        committed_ts: 1_700_000_120,
                        is_merge: true,
                    },
                ],
            };

            save_headers_cache(
                &cache_dir,
                &ActivityBranchScope::LocalBranchesAndHead,
                true,
                &scan,
            )
            .unwrap();

            let loaded = load_headers_cache(
                &cache_dir,
                &common_dir,
                &ActivityBranchScope::LocalBranchesAndHead,
                true,
            )
            .expect("saved headers cache must load");
            assert_eq!(loaded.common_dir, common_dir);
            assert_eq!(loaded.refs_fingerprint, scan.refs_fingerprint);
            assert_eq!(loaded.tip_oids, scan.tip_oids);
            assert_eq!(loaded.authors, scan.authors);
            assert_eq!(loaded.commits, scan.commits);

            // Mismatched scope or mailmap must not load
            assert!(
                load_headers_cache(
                    &cache_dir,
                    &common_dir,
                    &ActivityBranchScope::HeadOnly,
                    true
                )
                .is_none()
            );
            assert!(
                load_headers_cache(
                    &cache_dir,
                    &common_dir,
                    &ActivityBranchScope::LocalBranchesAndHead,
                    false
                )
                .is_none()
            );

            // Summary and clear include .hdr files
            let summary = line_stats_cache_summary(&cache_dir);
            assert_eq!(summary.files, 1);
            assert!(summary.total_bytes > 0);
            assert_eq!(summary.commits, 0);

            let removed = clear_line_stats_cache(&cache_dir).unwrap();
            assert_eq!(removed, 1);
            assert_eq!(line_stats_cache_summary(&cache_dir).files, 0);

            let _ = fs::remove_dir_all(&cache_dir);
        }

        #[test]
        fn corrupt_headers_cache_with_huge_author_count_returns_none_without_oom() {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(HEADERS_CACHE_MAGIC);
            bytes.push(0); // use_mailmap = false
            bytes.push(0); // scope = LocalBranchesAndHead
            bytes.extend_from_slice(&0u64.to_le_bytes()); // refs_fingerprint
            bytes.extend_from_slice(&0u32.to_le_bytes()); // tip_count
            bytes.extend_from_slice(&u32::MAX.to_le_bytes()); // forged author_count

            assert!(
                decode_headers_bytes(
                    &bytes,
                    Path::new("/tmp/repo/.git"),
                    &ActivityBranchScope::LocalBranchesAndHead,
                    false,
                )
                .is_none()
            );
        }

        #[test]
        fn activity_memory_cache_evicts_oldest_repos_beyond_cap() {
            let mut cache = ActivityMemoryCache::default();
            let total = super::MAX_CACHED_REPOS + 4;
            for ix in 0..total {
                let dir = PathBuf::from(format!("/tmp/activity-repo-{ix}/.git"));
                let scan = RepoActivityHeaderScan {
                    common_dir: dir.clone(),
                    refs_fingerprint: ix as u64,
                    tip_oids: Vec::new(),
                    authors: Vec::new(),
                    commits: Vec::new(),
                };
                cache.put_headers(ActivityBranchScope::LocalBranchesAndHead, false, scan);
                let mut stats = HashMap::new();
                stats.insert(
                    [ix as u8; 20],
                    CommitLineStats {
                        insertions: ix as u32 + 1,
                        deletions: 0,
                        files_changed: 1,
                    },
                );
                cache.merge_line_stats(&dir, stats);
            }

            assert!(cache.repo_order.len() <= super::MAX_CACHED_REPOS);
            assert_eq!(cache.headers.len(), super::MAX_CACHED_REPOS);
            assert_eq!(cache.line_stats.len(), super::MAX_CACHED_REPOS);

            for ix in 0..4 {
                let evicted = PathBuf::from(format!("/tmp/activity-repo-{ix}/.git"));
                assert!(
                    cache
                        .get_headers_any_fp(
                            &evicted,
                            &ActivityBranchScope::LocalBranchesAndHead,
                            false
                        )
                        .is_none()
                );
                assert!(cache.line_stats_for(&evicted).is_none());
            }
            for ix in 4..total {
                let retained = PathBuf::from(format!("/tmp/activity-repo-{ix}/.git"));
                assert!(
                    cache
                        .get_headers_any_fp(
                            &retained,
                            &ActivityBranchScope::LocalBranchesAndHead,
                            false
                        )
                        .is_some()
                );
                assert!(cache.line_stats_for(&retained).is_some());
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub use disk::*;

#[cfg(target_family = "wasm")]
pub fn clear_line_stats_cache(_cache_dir: &Path) -> std::io::Result<usize> {
    Ok(0)
}

#[cfg(target_family = "wasm")]
pub fn line_stats_cache_summary(_cache_dir: &Path) -> DiskCacheSummary {
    DiskCacheSummary::default()
}
