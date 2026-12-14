use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gix::bstr::ByteSlice;

use crate::cli_runner::GitCli;
use crate::commit_store::{oid_hex, parse_oid};
use crate::context::RepoContext;
use crate::error::ActivityError;

const HEADER_FORMAT_RAW: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ct%x1e";
const HEADER_FORMAT_MAILMAP: &str = "--format=%H%x1f%P%x1f%aN%x1f%aE%x1f%at%x1f%ct%x1e";
const DETAIL_FORMAT_RAW: &str = "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%s%x1e";
const DETAIL_FORMAT_MAILMAP: &str = "--format=%H%x1f%aN%x1f%aE%x1f%at%x1f%s%x1e";
const OID_BATCH_SIZE: usize = 512;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityBranchScope {
    #[default]
    LocalBranchesAndHead,
    HeadOnly,
    AllRefs,
    SingleRef(String),
}

#[derive(Clone, Debug)]
pub enum ActivityRepoStatus {
    Ready {
        context: RepoContext,
        display_name: String,
        local_branches: Vec<String>,
    },
    Missing,
    Invalid(String),
}

#[derive(Clone, Debug)]
pub struct ActivityRepoEntry {
    pub input_path: PathBuf,
    pub status: ActivityRepoStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawActivityAuthor {
    pub name: Arc<str>,
    pub email: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityCommitRecord {
    pub oid: [u8; 20],
    pub author_ix: u32,
    pub authored_ts: i64,
    pub committed_ts: i64,
    pub is_merge: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommitLineStats {
    pub insertions: u32,
    pub deletions: u32,
    pub files_changed: u32,
}

#[derive(Clone, Debug)]
pub struct RepoActivityHeaderScan {
    pub common_dir: PathBuf,
    pub refs_fingerprint: u64,
    pub tip_oids: Vec<[u8; 20]>,
    pub authors: Vec<RawActivityAuthor>,
    pub commits: Vec<ActivityCommitRecord>,
}

#[derive(Clone, Debug)]
pub enum IncrementalHeaderScanOutcome {
    Unchanged,
    Updated(RepoActivityHeaderScan),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityCommitDetail {
    pub oid: [u8; 20],
    pub author_name: String,
    pub author_email: String,
    pub authored_ts: i64,
    pub subject: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeAuthorInfo {
    pub name: String,
    pub email: String,
    pub commit_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RangeAuthorSummary {
    pub commit_count: u32,
    pub insertions: u64,
    pub deletions: u64,
    pub authors: Vec<RangeAuthorInfo>,
    pub file_authors: HashMap<PathBuf, Vec<(String, String)>>,
}

pub fn resolve_activity_repositories(paths: &[PathBuf]) -> Vec<ActivityRepoEntry> {
    let mut entries = Vec::with_capacity(paths.len());
    let mut seen_common_dirs: HashMap<PathBuf, usize> = HashMap::new();

    for input_path in paths {
        if !input_path.exists() {
            entries.push(ActivityRepoEntry {
                input_path: input_path.clone(),
                status: ActivityRepoStatus::Missing,
            });
            continue;
        }
        let context = match RepoContext::open(input_path) {
            Ok(context) => context,
            Err(error) => {
                entries.push(ActivityRepoEntry {
                    input_path: input_path.clone(),
                    status: ActivityRepoStatus::Invalid(error.to_string()),
                });
                continue;
            }
        };

        let local_branches = match read_local_branches(&context.work_dir) {
            Ok(branches) => branches,
            Err(error) => {
                entries.push(ActivityRepoEntry {
                    input_path: input_path.clone(),
                    status: ActivityRepoStatus::Invalid(error.to_string()),
                });
                continue;
            }
        };

        let is_main_worktree = context.git_dir == context.common_dir;
        if let Some(&existing_ix) = seen_common_dirs.get(&context.common_dir) {
            if is_main_worktree
                && let Some(ActivityRepoEntry {
                    status:
                        ActivityRepoStatus::Ready {
                            context: existing_context,
                            ..
                        },
                    ..
                }) = entries.get(existing_ix)
                && existing_context.git_dir != existing_context.common_dir
            {
                let display_name = repo_display_name(&context);
                entries[existing_ix] = ActivityRepoEntry {
                    input_path: input_path.clone(),
                    status: ActivityRepoStatus::Ready {
                        context,
                        display_name,
                        local_branches,
                    },
                };
            }
            continue;
        }

        let display_name = repo_display_name(&context);
        let idx = entries.len();
        seen_common_dirs.insert(context.common_dir.clone(), idx);
        entries.push(ActivityRepoEntry {
            input_path: input_path.clone(),
            status: ActivityRepoStatus::Ready {
                context,
                display_name,
                local_branches,
            },
        });
    }

    entries
}

fn repo_display_name(context: &RepoContext) -> String {
    if context.git_dir == context.common_dir {
        context
            .work_dir
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| context.work_dir.display().to_string())
    } else {
        context
            .common_dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| context.work_dir.display().to_string())
    }
}

fn read_local_branches(work_dir: &Path) -> Result<Vec<String>, ActivityError> {
    let repo = crate::open_repo_uncached(work_dir)?;
    let mut branches = Vec::new();
    for reference in repo.references()?.all()? {
        let reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok() else {
            continue;
        };
        if let Some(branch) = name.strip_prefix("refs/heads/") {
            branches.push(branch.to_owned());
        }
    }
    branches.sort();
    branches.dedup();
    Ok(branches)
}

struct ScopeWalkAvailability {
    refs_fingerprint: u64,
    tip_oids: Vec<[u8; 20]>,
    has_head: bool,
    has_local_branches: bool,
    has_any_non_stash_ref: bool,
}

fn oid_to_bytes20(id: gix::ObjectId) -> Option<[u8; 20]> {
    id.as_bytes().try_into().ok()
}

fn inspect_scope_refs(
    repo: &gix::Repository,
    scope: &ActivityBranchScope,
) -> Result<ScopeWalkAvailability, ActivityError> {
    let mut hasher = DefaultHasher::new();
    let mut tip_oids: Vec<[u8; 20]> = Vec::new();
    let head_oid = repo.head_id().ok().map(|id| id.detach());
    let has_head = head_oid.is_some();
    if let Some(head) = head_oid {
        b"HEAD".hash(&mut hasher);
        head.as_bytes().hash(&mut hasher);
        if matches!(
            scope,
            ActivityBranchScope::LocalBranchesAndHead
                | ActivityBranchScope::HeadOnly
                | ActivityBranchScope::AllRefs
        ) && let Some(bytes) = oid_to_bytes20(head)
        {
            tip_oids.push(bytes);
        }
    }

    let mut has_local_branches = false;
    let mut has_any_non_stash_ref = false;
    let single_ref_candidates = match scope {
        ActivityBranchScope::SingleRef(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return Err(ActivityError::InvalidRef(name.clone()));
            }
            Some((
                trimmed.to_owned(),
                if trimmed.starts_with("refs/") {
                    trimmed.to_owned()
                } else {
                    format!("refs/heads/{trimmed}")
                },
            ))
        }
        _ => None,
    };

    for reference in repo.references()?.all()? {
        let mut reference = reference?;
        let Some(name) = reference.name().as_bstr().to_str().ok().map(str::to_owned) else {
            continue;
        };
        if name == "refs/stash"
            || name.starts_with("refs/ugit-stash/")
            || name.starts_with("refs/stash@{")
        {
            continue;
        }
        if name.starts_with("refs/heads/") {
            has_local_branches = true;
        }
        has_any_non_stash_ref = true;

        let include = match scope {
            ActivityBranchScope::LocalBranchesAndHead => name.starts_with("refs/heads/"),
            ActivityBranchScope::HeadOnly => false,
            ActivityBranchScope::AllRefs => true,
            ActivityBranchScope::SingleRef(_) => single_ref_candidates
                .as_ref()
                .is_some_and(|(raw, full)| name == *raw || name == *full),
        };
        if include {
            name.hash(&mut hasher);
            reference.target().hash(&mut hasher);
            let tip_commit = if name.starts_with("refs/heads/") {
                reference.target().try_id().map(|id| id.to_owned())
            } else {
                reference
                    .peel_to_id()
                    .ok()
                    .and_then(|id| repo.find_object(id).ok())
                    .and_then(|obj| obj.peel_to_commit().ok())
                    .map(|c| c.id)
            };
            if let Some(bytes) = tip_commit.and_then(oid_to_bytes20) {
                tip_oids.push(bytes);
            }
        }
    }

    if let Some((raw, _)) = &single_ref_candidates
        && tip_oids.is_empty()
        && let Ok(spec) = repo.rev_parse_single(raw.as_str())
        && let Ok(obj) = spec.object()
        && let Ok(commit) = obj.peel_to_commit()
        && let Some(bytes) = oid_to_bytes20(commit.id)
    {
        tip_oids.push(bytes);
    }

    tip_oids.sort_unstable();
    tip_oids.dedup();

    Ok(ScopeWalkAvailability {
        refs_fingerprint: hasher.finish(),
        tip_oids,
        has_head,
        has_local_branches,
        has_any_non_stash_ref,
    })
}

pub fn compute_activity_refs_fingerprint(
    context: &RepoContext,
    scope: &ActivityBranchScope,
) -> Result<u64, ActivityError> {
    let repo = crate::open_repo_uncached(&context.work_dir)?;
    Ok(inspect_scope_refs(&repo, scope)?.refs_fingerprint)
}

pub fn read_configured_user_emails(repo_dirs: &[PathBuf], cli: &GitCli) -> HashSet<String> {
    let mut emails = HashSet::new();

    if let Ok(global_config) = gix::config::File::from_globals() {
        if let Some(email) = global_config.string("user.email") {
            let normalized = email.to_str_lossy().trim().to_lowercase();
            if !normalized.is_empty() {
                emails.insert(normalized);
            }
        }
    } else if let Ok(output) = cli.output_unchecked(
        &std::env::temp_dir(),
        &["config", "--global", "--get", "user.email"],
        None,
    ) && output.status.success()
    {
        let email = String::from_utf8_lossy(&output.stdout)
            .trim()
            .to_lowercase();
        if !email.is_empty() {
            emails.insert(email);
        }
    }

    for dir in repo_dirs {
        let Ok(repo) = crate::open_repo_uncached(dir) else {
            continue;
        };
        let config = repo.config_snapshot();
        if let Some(email) = config.string_by("user", None, "email") {
            let normalized = email.to_str_lossy().trim().to_lowercase();
            if !normalized.is_empty() {
                emails.insert(normalized);
            }
        }
    }

    emails
}

fn push_scope_args(
    args: &mut Vec<String>,
    scope: &ActivityBranchScope,
    availability: &ScopeWalkAvailability,
) -> Result<bool, ActivityError> {
    match scope {
        ActivityBranchScope::LocalBranchesAndHead => {
            if !availability.has_head && !availability.has_local_branches {
                return Ok(false);
            }
            args.push("--exclude=refs/stash".to_owned());
            args.push("--exclude=refs/ugit-stash/*".to_owned());
            if availability.has_local_branches {
                args.push("--branches".to_owned());
            }
            if availability.has_head {
                args.push("HEAD".to_owned());
            }
            Ok(true)
        }
        ActivityBranchScope::HeadOnly => {
            if !availability.has_head {
                return Ok(false);
            }
            args.push("HEAD".to_owned());
            Ok(true)
        }
        ActivityBranchScope::AllRefs => {
            if !availability.has_head && !availability.has_any_non_stash_ref {
                return Ok(false);
            }
            args.push("--exclude=refs/stash".to_owned());
            args.push("--exclude=refs/ugit-stash/*".to_owned());
            args.push("--all".to_owned());
            Ok(true)
        }
        ActivityBranchScope::SingleRef(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return Err(ActivityError::InvalidRef(name.clone()));
            }
            if !availability.has_head && !availability.has_any_non_stash_ref {
                return Ok(false);
            }
            args.push(trimmed.to_owned());
            Ok(true)
        }
    }
}

#[derive(Default)]
struct ActivityHeaderParser {
    pending: Vec<u8>,
    authors: Vec<RawActivityAuthor>,
    author_map: HashMap<(Arc<str>, Arc<str>), u32>,
    string_pool: HashSet<Arc<str>>,
    commits: Vec<ActivityCommitRecord>,
    error: Option<ActivityError>,
}

impl ActivityHeaderParser {
    fn intern_str(&mut self, value: &str) -> Arc<str> {
        if let Some(existing) = self.string_pool.get(value) {
            return Arc::clone(existing);
        }
        let interned: Arc<str> = Arc::from(value);
        self.string_pool.insert(Arc::clone(&interned));
        interned
    }

    fn intern_author(&mut self, name: &str, email: &str) -> u32 {
        let name_arc = self.intern_str(name);
        let email_arc = self.intern_str(email);
        let key = (name_arc, email_arc);
        if let Some(&idx) = self.author_map.get(&key) {
            return idx;
        }
        let idx = self.authors.len() as u32;
        self.authors.push(RawActivityAuthor {
            name: Arc::clone(&key.0),
            email: Arc::clone(&key.1),
        });
        self.author_map.insert(key, idx);
        idx
    }

    fn push(&mut self, chunk: &[u8]) {
        if self.error.is_some() {
            return;
        }
        let mut start = 0;
        while let Some(pos) = chunk[start..].iter().position(|byte| *byte == b'\x1e') {
            let end = start + pos;
            if self.pending.is_empty() {
                self.consume_record(&chunk[start..end]);
            } else {
                self.pending.extend_from_slice(&chunk[start..end]);
                let owned = std::mem::take(&mut self.pending);
                self.consume_record(&owned);
            }
            if self.error.is_some() {
                return;
            }
            start = end + 1;
        }
        if start < chunk.len() {
            self.pending.extend_from_slice(&chunk[start..]);
        }
    }

    fn consume_record(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let trimmed = text.trim_matches(['\r', '\n', ' ']);
        if trimmed.is_empty() {
            return;
        }
        let mut fields = trimmed.split('\x1f');
        let Some(oid_str) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(oid) = parse_oid(oid_str.trim()) else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(parents_str) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(author_name) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(author_email) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(authored_ts_str) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Some(committed_ts_str) = fields.next() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        if fields.next().is_some() {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        }
        let Ok(authored_ts) = authored_ts_str.trim().parse::<i64>() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let Ok(committed_ts) = committed_ts_str.trim().parse::<i64>() else {
            self.error = Some(ActivityError::InvalidRecord);
            return;
        };
        let is_merge = parents_str.trim().contains(' ');
        let author_ix = self.intern_author(author_name, author_email);
        self.commits.push(ActivityCommitRecord {
            oid,
            author_ix,
            authored_ts,
            committed_ts,
            is_merge,
        });
    }

    fn finish(
        mut self,
    ) -> Result<(Vec<RawActivityAuthor>, Vec<ActivityCommitRecord>), ActivityError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if !self.pending.is_empty() {
            let owned = std::mem::take(&mut self.pending);
            self.consume_record(&owned);
            if let Some(error) = self.error {
                return Err(error);
            }
        }
        self.authors.shrink_to_fit();
        self.commits.shrink_to_fit();
        Ok((self.authors, self.commits))
    }
}

const MAX_INCREMENTAL_NOT_TIPS: usize = 256;
const MAX_INCREMENTAL_NEW_TIPS: usize = 64;
const MAX_INCREMENTAL_ANCESTOR_CHECKS: usize = 16;
const MAX_INCREMENTAL_FALLBACK_TIPS: usize = 32;

fn scan_repo_activity_headers_with_availability(
    context: &RepoContext,
    cli: &GitCli,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
    availability: &ScopeWalkAvailability,
) -> Result<RepoActivityHeaderScan, ActivityError> {
    let mut owned_args = vec![
        "log".to_owned(),
        "--no-color".to_owned(),
        "--no-show-signature".to_owned(),
    ];
    if !push_scope_args(&mut owned_args, scope, availability)? {
        return Ok(RepoActivityHeaderScan {
            common_dir: context.common_dir.clone(),
            refs_fingerprint: availability.refs_fingerprint,
            tip_oids: availability.tip_oids.clone(),
            authors: Vec::new(),
            commits: Vec::new(),
        });
    }
    owned_args.push(if use_mailmap {
        HEADER_FORMAT_MAILMAP.to_owned()
    } else {
        HEADER_FORMAT_RAW.to_owned()
    });

    let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut parser = ActivityHeaderParser::default();
    cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
    let (authors, commits) = parser.finish()?;

    Ok(RepoActivityHeaderScan {
        common_dir: context.common_dir.clone(),
        refs_fingerprint: availability.refs_fingerprint,
        tip_oids: availability.tip_oids.clone(),
        authors,
        commits,
    })
}

fn is_gix_ancestor(repo: &gix::Repository, ancestor: [u8; 20], descendant: [u8; 20]) -> bool {
    if ancestor == descendant {
        return true;
    }
    let anc_id = gix::ObjectId::from(ancestor);
    let desc_id = gix::ObjectId::from(descendant);
    repo.merge_base(anc_id, desc_id)
        .ok()
        .flatten()
        .is_some_and(|base| base.detach() == anc_id)
}

/// Returns `Some(new_only_tips)` when every commit reachable from `old_tips`
/// remains reachable from `new_tips` (fast-forward, new commits, new branches,
/// or deleting an already-merged branch). Returns `None` when commits may have
/// been dropped (reset/rebase/force-push/unmerged branch deletion) or tip sets
/// exceed safe CLI argument bounds.
fn compute_incremental_new_tips(
    repo: &gix::Repository,
    old_tips: &[[u8; 20]],
    new_tips: &[[u8; 20]],
) -> Option<Vec<[u8; 20]>> {
    if old_tips.is_empty() || old_tips.len() > MAX_INCREMENTAL_NOT_TIPS {
        return None;
    }
    let old_set: HashSet<[u8; 20]> = old_tips.iter().copied().collect();
    let new_set: HashSet<[u8; 20]> = new_tips.iter().copied().collect();

    let new_only: Vec<[u8; 20]> = new_tips
        .iter()
        .copied()
        .filter(|oid| !old_set.contains(oid))
        .collect();
    if new_only.len() > MAX_INCREMENTAL_NEW_TIPS {
        return None;
    }

    let removed: Vec<[u8; 20]> = old_tips
        .iter()
        .copied()
        .filter(|oid| !new_set.contains(oid))
        .collect();
    if removed.len() > MAX_INCREMENTAL_ANCESTOR_CHECKS {
        return None;
    }

    for old_tip in removed {
        let covered_by_new_only = new_only
            .iter()
            .any(|&new_tip| is_gix_ancestor(repo, old_tip, new_tip));
        if covered_by_new_only {
            continue;
        }
        if new_tips.len() <= MAX_INCREMENTAL_FALLBACK_TIPS
            && new_tips.iter().any(|&new_tip| {
                !new_only.contains(&new_tip) && is_gix_ancestor(repo, old_tip, new_tip)
            })
        {
            continue;
        }
        return None;
    }

    Some(new_only)
}

fn merge_activity_header_scan(
    base: &RepoActivityHeaderScan,
    refs_fingerprint: u64,
    tip_oids: Vec<[u8; 20]>,
    delta_authors: Vec<RawActivityAuthor>,
    delta_commits: Vec<ActivityCommitRecord>,
) -> RepoActivityHeaderScan {
    let mut authors = base.authors.clone();
    let mut author_map: HashMap<(Arc<str>, Arc<str>), u32> = authors
        .iter()
        .enumerate()
        .map(|(ix, a)| ((Arc::clone(&a.name), Arc::clone(&a.email)), ix as u32))
        .collect();

    let author_remap: Vec<u32> = delta_authors
        .into_iter()
        .map(|author| {
            let key = (Arc::clone(&author.name), Arc::clone(&author.email));
            if let Some(&existing_ix) = author_map.get(&key) {
                existing_ix
            } else {
                let idx = authors.len() as u32;
                authors.push(author);
                author_map.insert(key, idx);
                idx
            }
        })
        .collect();

    let existing_oids: HashSet<[u8; 20]> = base.commits.iter().map(|c| c.oid).collect();
    let mut commits = Vec::with_capacity(base.commits.len() + delta_commits.len());
    for mut commit in delta_commits {
        if !existing_oids.contains(&commit.oid) {
            commit.author_ix = author_remap[commit.author_ix as usize];
            commits.push(commit);
        }
    }
    commits.extend_from_slice(&base.commits);

    RepoActivityHeaderScan {
        common_dir: base.common_dir.clone(),
        refs_fingerprint,
        tip_oids,
        authors,
        commits,
    }
}

pub fn scan_repo_activity_headers(
    context: &RepoContext,
    cli: &GitCli,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
) -> Result<RepoActivityHeaderScan, ActivityError> {
    let repo = crate::open_repo_uncached(&context.work_dir)?;
    let availability = inspect_scope_refs(&repo, scope)?;
    scan_repo_activity_headers_with_availability(context, cli, scope, use_mailmap, &availability)
}

/// Scans commit headers incrementally when `cached` is provided and all
/// previously scanned tips remain reachable from the current scope refs.
/// Falls back to a full scan when commits may have been removed or rewritten.
pub fn scan_repo_activity_headers_incremental(
    context: &RepoContext,
    cli: &GitCli,
    scope: &ActivityBranchScope,
    use_mailmap: bool,
    cached: Option<&RepoActivityHeaderScan>,
) -> Result<IncrementalHeaderScanOutcome, ActivityError> {
    let repo = crate::open_repo_uncached(&context.work_dir)?;
    let availability = inspect_scope_refs(&repo, scope)?;

    if let Some(prev) = cached {
        if prev.refs_fingerprint == availability.refs_fingerprint {
            return Ok(IncrementalHeaderScanOutcome::Unchanged);
        }
        if let Some(new_only_tips) =
            compute_incremental_new_tips(&repo, &prev.tip_oids, &availability.tip_oids)
        {
            if new_only_tips.is_empty() {
                let mut updated = prev.clone();
                updated.refs_fingerprint = availability.refs_fingerprint;
                updated.tip_oids = availability.tip_oids;
                return Ok(IncrementalHeaderScanOutcome::Updated(updated));
            }

            let mut owned_args = vec![
                "log".to_owned(),
                "--no-color".to_owned(),
                "--no-show-signature".to_owned(),
                if use_mailmap {
                    HEADER_FORMAT_MAILMAP.to_owned()
                } else {
                    HEADER_FORMAT_RAW.to_owned()
                },
            ];
            for oid in &new_only_tips {
                owned_args.push(oid_hex(oid));
            }
            owned_args.push("--not".to_owned());
            for oid in &prev.tip_oids {
                owned_args.push(oid_hex(oid));
            }

            let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
            let mut parser = ActivityHeaderParser::default();
            if cli
                .stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))
                .is_ok()
                && let Ok((delta_authors, delta_commits)) = parser.finish()
            {
                let merged = merge_activity_header_scan(
                    prev,
                    availability.refs_fingerprint,
                    availability.tip_oids,
                    delta_authors,
                    delta_commits,
                );
                return Ok(IncrementalHeaderScanOutcome::Updated(merged));
            }
        }
    }

    let full = scan_repo_activity_headers_with_availability(
        context,
        cli,
        scope,
        use_mailmap,
        &availability,
    )?;
    Ok(IncrementalHeaderScanOutcome::Updated(full))
}

#[derive(Default)]
struct NumstatStreamParser {
    pending: Vec<u8>,
    stats: HashMap<[u8; 20], CommitLineStats>,
    current_oid: Option<[u8; 20]>,
}

impl NumstatStreamParser {
    fn push(&mut self, chunk: &[u8]) {
        let mut start = 0;
        while let Some(pos) = chunk[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + pos;
            if self.pending.is_empty() {
                self.consume_line(&chunk[start..end]);
            } else {
                self.pending.extend_from_slice(&chunk[start..end]);
                let owned = std::mem::take(&mut self.pending);
                self.consume_line(&owned);
            }
            start = end + 1;
        }
        if start < chunk.len() {
            self.pending.extend_from_slice(&chunk[start..]);
        }
    }

    fn consume_line(&mut self, line_bytes: &[u8]) {
        let line = String::from_utf8_lossy(line_bytes);
        let trimmed = line.trim_end_matches('\r');
        if let Some(oid_part) = trimmed.strip_prefix('\x1e') {
            self.current_oid = parse_oid(oid_part.trim());
            if let Some(oid) = self.current_oid {
                self.stats.entry(oid).or_default();
            }
            return;
        }
        let Some(oid) = self.current_oid else {
            return;
        };
        if trimmed.is_empty() {
            return;
        }
        let mut parts = trimmed.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(_path)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let add = if add_str == "-" {
            0
        } else {
            add_str.parse::<u32>().unwrap_or(0)
        };
        let del = if del_str == "-" {
            0
        } else {
            del_str.parse::<u32>().unwrap_or(0)
        };
        let entry = self.stats.entry(oid).or_default();
        entry.insertions = entry.insertions.saturating_add(add);
        entry.deletions = entry.deletions.saturating_add(del);
        entry.files_changed = entry.files_changed.saturating_add(1);
    }

    fn finish(mut self) -> HashMap<[u8; 20], CommitLineStats> {
        if !self.pending.is_empty() {
            let owned = std::mem::take(&mut self.pending);
            self.consume_line(&owned);
        }
        self.stats
    }
}

pub fn scan_repo_line_stats_for_oids(
    context: &RepoContext,
    cli: &GitCli,
    oids: &[[u8; 20]],
) -> Result<HashMap<[u8; 20], CommitLineStats>, ActivityError> {
    let mut results = HashMap::with_capacity(oids.len());
    if oids.is_empty() {
        return Ok(results);
    }

    for batch in oids.chunks(OID_BATCH_SIZE) {
        let mut owned_args = vec![
            "log".to_owned(),
            "--no-walk".to_owned(),
            "--no-color".to_owned(),
            "--no-show-signature".to_owned(),
            "--numstat".to_owned(),
            "--format=%x1e%H".to_owned(),
        ];
        for oid in batch {
            owned_args.push(oid_hex(oid));
        }
        let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
        let mut parser = NumstatStreamParser::default();
        cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
        let batch_stats = parser.finish();
        for oid in batch {
            results.insert(*oid, batch_stats.get(oid).copied().unwrap_or_default());
        }
    }

    Ok(results)
}

pub fn scan_repo_line_stats_since(
    context: &RepoContext,
    cli: &GitCli,
    scope: &ActivityBranchScope,
    since_ts: Option<i64>,
) -> Result<HashMap<[u8; 20], CommitLineStats>, ActivityError> {
    let repo = crate::open_repo_uncached(&context.work_dir)?;
    let availability = inspect_scope_refs(&repo, scope)?;

    let mut owned_args = vec![
        "log".to_owned(),
        "--no-color".to_owned(),
        "--no-show-signature".to_owned(),
        "--numstat".to_owned(),
        "--format=%x1e%H".to_owned(),
    ];
    if let Some(ts) = since_ts {
        owned_args.push(format!("--since={ts}"));
    }
    if !push_scope_args(&mut owned_args, scope, &availability)? {
        return Ok(HashMap::new());
    }

    let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut parser = NumstatStreamParser::default();
    cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
    Ok(parser.finish())
}

pub fn load_activity_commits_summary(
    context: &RepoContext,
    cli: &GitCli,
    oids: &[[u8; 20]],
    use_mailmap: bool,
) -> Result<Vec<ActivityCommitDetail>, ActivityError> {
    if oids.is_empty() {
        return Ok(Vec::new());
    }
    let mut details = Vec::with_capacity(oids.len());
    for batch in oids.chunks(OID_BATCH_SIZE) {
        let mut owned_args = vec![
            "log".to_owned(),
            "--no-walk".to_owned(),
            "--no-color".to_owned(),
            "--no-show-signature".to_owned(),
        ];
        owned_args.push(if use_mailmap {
            DETAIL_FORMAT_MAILMAP.to_owned()
        } else {
            DETAIL_FORMAT_RAW.to_owned()
        });
        for oid in batch {
            owned_args.push(oid_hex(oid));
        }
        let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = cli.output(&context.work_dir, &args, None)?;
        let text = String::from_utf8_lossy(&output.stdout);
        for record in text.split('\x1e') {
            let trimmed = record.trim_matches(['\r', '\n']);
            if trimmed.is_empty() {
                continue;
            }
            let mut fields = trimmed.split('\x1f');
            let Some(oid_str) = fields.next() else {
                return Err(ActivityError::InvalidRecord);
            };
            let Some(oid) = parse_oid(oid_str.trim()) else {
                return Err(ActivityError::InvalidRecord);
            };
            let author_name = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            let author_email = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            let authored_ts = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .trim()
                .parse::<i64>()
                .map_err(|_| ActivityError::InvalidRecord)?;
            let subject = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            details.push(ActivityCommitDetail {
                oid,
                author_name,
                author_email,
                authored_ts,
                subject,
            });
        }
    }
    Ok(details)
}

pub fn merge_base_oid(
    context: &RepoContext,
    cli: &GitCli,
    left: &str,
    right: &str,
) -> Result<Option<[u8; 20]>, ActivityError> {
    let left = left.trim();
    let right = right.trim();
    if left.is_empty() || left.starts_with('-') {
        return Err(ActivityError::InvalidRef(left.to_owned()));
    }
    if right.is_empty() || right.starts_with('-') {
        return Err(ActivityError::InvalidRef(right.to_owned()));
    }
    if let Ok(repo) = crate::open_repo_uncached(&context.work_dir) {
        let left_id = repo
            .rev_parse_single(left)
            .ok()
            .and_then(|spec| spec.object().ok())
            .and_then(|obj| obj.peel_to_commit().ok())
            .map(|c| c.id);
        let right_id = repo
            .rev_parse_single(right)
            .ok()
            .and_then(|spec| spec.object().ok())
            .and_then(|obj| obj.peel_to_commit().ok())
            .map(|c| c.id);
        if let (Some(left_id), Some(right_id)) = (left_id, right_id) {
            return Ok(repo
                .merge_base(left_id, right_id)
                .ok()
                .flatten()
                .and_then(|id| id.detach().as_slice().try_into().ok()));
        }
    }
    let output = cli.output_unchecked(&context.work_dir, &["merge-base", left, right], None)?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_oid(text.trim()))
}

pub fn is_ancestor_oid(
    context: &RepoContext,
    cli: &GitCli,
    ancestor: [u8; 20],
    descendant: [u8; 20],
) -> Result<bool, ActivityError> {
    if ancestor == descendant {
        return Ok(true);
    }
    if let Ok(repo) = crate::open_repo_uncached(&context.work_dir) {
        let anc_id = gix::ObjectId::from(ancestor);
        let desc_id = gix::ObjectId::from(descendant);
        return Ok(repo
            .merge_base(anc_id, desc_id)
            .ok()
            .flatten()
            .is_some_and(|base| base.detach() == anc_id));
    }
    let anc_hex = oid_hex(&ancestor);
    let desc_hex = oid_hex(&descendant);
    let output = cli.output_unchecked(
        &context.work_dir,
        &["merge-base", "--is-ancestor", &anc_hex, &desc_hex],
        None,
    )?;
    Ok(output.status.success())
}

pub fn default_review_base_branch<S: AsRef<str>>(branches: &[S]) -> Option<String> {
    for candidate in ["main", "master", "develop"] {
        if branches.iter().any(|branch| branch.as_ref() == candidate) {
            return Some(candidate.to_owned());
        }
    }
    branches.first().map(|branch| branch.as_ref().to_owned())
}

pub fn load_range_author_summary(
    context: &RepoContext,
    cli: &GitCli,
    base_oid: [u8; 20],
    target_oid: [u8; 20],
    use_mailmap: bool,
) -> Result<RangeAuthorSummary, ActivityError> {
    let range = format!("{}..{}", oid_hex(&base_oid), oid_hex(&target_oid));
    let format_arg = if use_mailmap {
        "--format=%x1e%aN%x1f%aE"
    } else {
        "--format=%x1e%an%x1f%ae"
    };
    let args = [
        "-c",
        "core.quotePath=false",
        "log",
        "--no-merges",
        "--no-renames",
        "--no-color",
        "--no-show-signature",
        "--numstat",
        format_arg,
        &range,
    ];

    let output = cli.output(&context.work_dir, &args, None)?;
    let text = String::from_utf8_lossy(&output.stdout);

    let mut summary = RangeAuthorSummary::default();
    let mut author_counts: HashMap<(String, String), u32> = HashMap::new();
    let mut file_author_sets: HashMap<PathBuf, HashSet<(String, String)>> = HashMap::new();
    let mut current_author: Option<(String, String)> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(header) = line.strip_prefix('\x1e') {
            let Some((name, email)) = header.split_once('\x1f') else {
                return Err(ActivityError::InvalidRecord);
            };
            let key = (name.trim().to_owned(), email.trim().to_owned());
            summary.commit_count = summary.commit_count.saturating_add(1);
            *author_counts.entry(key.clone()).or_insert(0) += 1;
            current_author = Some(key);
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(path_str)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let add = if add_str == "-" {
            0
        } else {
            add_str.parse::<u64>().unwrap_or(0)
        };
        let del = if del_str == "-" {
            0
        } else {
            del_str.parse::<u64>().unwrap_or(0)
        };
        summary.insertions = summary.insertions.saturating_add(add);
        summary.deletions = summary.deletions.saturating_add(del);
        if let Some(author) = &current_author {
            file_author_sets
                .entry(PathBuf::from(path_str))
                .or_default()
                .insert(author.clone());
        }
    }

    let mut authors = author_counts
        .into_iter()
        .map(|((name, email), commit_count)| RangeAuthorInfo {
            name,
            email,
            commit_count,
        })
        .collect::<Vec<_>>();
    authors.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.email.cmp(&right.email))
    });
    summary.authors = authors;

    for (path, set) in file_author_sets {
        let mut list = set.into_iter().collect::<Vec<_>>();
        list.sort();
        summary.file_authors.insert(path, list);
    }

    Ok(summary)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    struct TestRepo(PathBuf);

    impl TestRepo {
        fn new(label: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "githunk-activity-test-{label}-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            let path = std::fs::canonicalize(path).unwrap();
            let status = Command::new("git")
                .args(["init", "-q", "-b", "main"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            Self(path)
        }

        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .args(args)
                .current_dir(&self.0)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }

        fn commit_as(
            &self,
            name: &str,
            email: &str,
            date: &str,
            message: &str,
            file: &str,
            content: &str,
        ) -> [u8; 20] {
            std::fs::write(self.0.join(file), content).unwrap();
            self.git(&["add", file]);
            let output = Command::new("git")
                .args([
                    "-c",
                    &format!("user.name={name}"),
                    "-c",
                    &format!("user.email={email}"),
                    "commit",
                    "-qm",
                    message,
                ])
                .env("GIT_AUTHOR_DATE", date)
                .env("GIT_COMMITTER_DATE", date)
                .current_dir(&self.0)
                .output()
                .unwrap();
            assert!(output.status.success());
            let hex = self.git(&["rev-parse", "HEAD"]);
            parse_oid(&hex).unwrap()
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git_path(path: &Path) -> PathBuf {
        #[cfg(windows)]
        if let Some(stripped) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            return PathBuf::from(stripped);
        }
        path.to_path_buf()
    }

    #[test]
    fn deduplicates_linked_worktrees_preferring_main_worktree() {
        let repo = TestRepo::new("worktree");
        repo.commit_as(
            "Alice",
            "alice@example.com",
            "2026-12-12T10:00:00+00:00",
            "init",
            "README.md",
            "hello\n",
        );
        let wt_path = repo.0.join("linked-wt");
        let wt_git = git_path(&wt_path);
        let wt_str = wt_git.to_str().unwrap();
        repo.git(&["worktree", "add", "-qb", "feat", wt_str]);

        let missing = repo.0.join("does-not-exist");
        let entries = resolve_activity_repositories(&[wt_path.clone(), repo.0.clone(), missing]);
        assert_eq!(entries.len(), 2);
        match &entries[0].status {
            ActivityRepoStatus::Ready { context, .. } => {
                assert_eq!(context.work_dir, repo.0);
                assert_eq!(context.git_dir, context.common_dir);
            }
            other => panic!("expected main worktree entry, got {other:?}"),
        }
        assert!(matches!(entries[1].status, ActivityRepoStatus::Missing));

        // Cleanup linked worktree before Drop
        repo.git(&["worktree", "remove", "--force", wt_str]);
    }

    #[test]
    fn handles_empty_repo_stashes_branch_scopes_and_mailmap() {
        let repo = TestRepo::new("scopes");
        let cli = GitCli::default();
        let ctx = RepoContext::open(&repo.0).unwrap();

        // Unborn empty repo returns empty scan without failing
        let empty_scan = scan_repo_activity_headers(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
        )
        .unwrap();
        assert!(empty_scan.commits.is_empty());

        repo.git(&["config", "user.email", "LocalMe@Example.com"]);
        let emails = read_configured_user_emails(std::slice::from_ref(&repo.0), &cli);
        assert!(emails.contains("localme@example.com"));

        // Root commit + mailmap
        std::fs::write(
            repo.0.join(".mailmap"),
            "Alice Canonical <alice@canon.dev> <alice@old.dev>\n",
        )
        .unwrap();
        repo.git(&["add", ".mailmap"]);
        repo.commit_as(
            "Alice Old",
            "alice@old.dev",
            "2026-12-12T10:00:00+00:00",
            "root",
            "a.txt",
            "one\ntwo\n",
        );

        // Create a stash that must be excluded
        std::fs::write(repo.0.join("a.txt"), "dirty\n").unwrap();
        repo.git(&["stash", "push", "-qm", "wip-stash"]);

        // Feature branch commit
        repo.git(&["checkout", "-qb", "feature"]);
        let feat_oid = repo.commit_as(
            "Bob",
            "bob@example.com",
            "2026-12-12T12:00:00+00:00",
            "feat",
            "b.txt",
            "x\ny\nz\n",
        );

        // Switch back to main
        repo.git(&["checkout", "-q", "main"]);

        let head_only =
            scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::HeadOnly, true).unwrap();
        assert_eq!(head_only.commits.len(), 1);
        assert_eq!(head_only.authors[0].email.as_ref(), "alice@canon.dev");

        let local_and_head = scan_repo_activity_headers(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
        )
        .unwrap();
        assert_eq!(local_and_head.commits.len(), 2);
        assert!(local_and_head.commits.iter().any(|c| c.oid == feat_oid));

        let without_mailmap =
            scan_repo_activity_headers(&ctx, &cli, &ActivityBranchScope::HeadOnly, false).unwrap();
        assert_eq!(without_mailmap.authors[0].email.as_ref(), "alice@old.dev");
    }

    #[test]
    fn parses_root_binary_rename_and_merge_numstats_and_range_summary() {
        let repo = TestRepo::new("numstat");
        let cli = GitCli::default();
        let ctx = RepoContext::open(&repo.0).unwrap();

        let root_oid = repo.commit_as(
            "Alice",
            "alice@example.com",
            "2026-12-12T09:00:00+00:00",
            "root",
            "file.txt",
            "a\nb\nc\n",
        );

        // Binary commit
        std::fs::write(repo.0.join("img.bin"), [0_u8, 1, 2, 3, 0]).unwrap();
        repo.git(&["add", "img.bin"]);
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=Alice",
                "-c",
                "user.email=alice@example.com",
                "commit",
                "-qm",
                "add binary",
            ])
            .current_dir(&repo.0)
            .output()
            .unwrap();
        assert!(output.status.success());
        let bin_oid = parse_oid(&repo.git(&["rev-parse", "HEAD"])).unwrap();

        // Branch + commit + merge back to main
        repo.git(&["checkout", "-qb", "feat", "HEAD~1"]);
        let feat_oid = repo.commit_as(
            "Bob",
            "bob@example.com",
            "2026-12-12T11:00:00+00:00",
            "feat change",
            "feat.txt",
            "1\n2\n3\n4\n",
        );
        repo.git(&["checkout", "-q", "main"]);
        repo.git(&[
            "-c",
            "user.name=Alice",
            "-c",
            "user.email=alice@example.com",
            "merge",
            "--no-ff",
            "-qm",
            "merge feat",
            "feat",
        ]);
        let merge_oid = parse_oid(&repo.git(&["rev-parse", "HEAD"])).unwrap();

        let scan = scan_repo_activity_headers(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
        )
        .unwrap();
        let merge_rec = scan.commits.iter().find(|c| c.oid == merge_oid).unwrap();
        assert!(merge_rec.is_merge);

        let stats =
            scan_repo_line_stats_for_oids(&ctx, &cli, &[root_oid, bin_oid, feat_oid, merge_oid])
                .unwrap();
        assert_eq!(
            stats[&root_oid],
            CommitLineStats {
                insertions: 3,
                deletions: 0,
                files_changed: 1,
            }
        );
        assert_eq!(
            stats[&bin_oid],
            CommitLineStats {
                insertions: 0,
                deletions: 0,
                files_changed: 1,
            }
        );
        assert_eq!(
            stats[&feat_oid],
            CommitLineStats {
                insertions: 4,
                deletions: 0,
                files_changed: 1,
            }
        );
        // Merge commits do not double-count child branch lines
        assert_eq!(stats[&merge_oid], CommitLineStats::default());

        assert!(is_ancestor_oid(&ctx, &cli, root_oid, merge_oid).unwrap());
        assert!(!is_ancestor_oid(&ctx, &cli, merge_oid, root_oid).unwrap());
        assert_eq!(
            merge_base_oid(&ctx, &cli, "main", "feat").unwrap(),
            Some(feat_oid)
        );

        let range_summary =
            load_range_author_summary(&ctx, &cli, root_oid, merge_oid, true).unwrap();
        assert_eq!(range_summary.commit_count, 2); // excludes merge commit
        assert_eq!(range_summary.insertions, 4);
        assert_eq!(range_summary.authors.len(), 2);
        assert!(
            range_summary
                .file_authors
                .contains_key(Path::new("feat.txt"))
        );

        let details = load_activity_commits_summary(&ctx, &cli, &[feat_oid], true).unwrap();
        assert_eq!(details.len(), 1);
        assert_eq!(details[0].subject, "feat change");
    }

    #[test]
    fn prefers_conventional_review_base_branch() {
        let branches = |names: &[&str]| {
            names
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            default_review_base_branch(&branches(&["feat", "main"])).as_deref(),
            Some("main")
        );
        assert_eq!(
            default_review_base_branch(&branches(&["feat", "master", "develop"])).as_deref(),
            Some("master")
        );
        assert_eq!(
            default_review_base_branch(&branches(&["feat", "release"])).as_deref(),
            Some("feat")
        );
        assert_eq!(default_review_base_branch::<&str>(&[]), None);
    }

    #[test]
    fn incremental_header_scan_appends_new_commits_and_falls_back_on_reset() {
        let repo = TestRepo::new("incremental");
        let cli = GitCli::default();
        let ctx = RepoContext::open(&repo.0).unwrap();

        let c1 = repo.commit_as(
            "Alice",
            "alice@example.com",
            "2026-12-12T10:00:00+00:00",
            "first",
            "a.txt",
            "1\n",
        );
        let initial = scan_repo_activity_headers(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
        )
        .unwrap();
        assert_eq!(initial.commits.len(), 1);
        assert_eq!(initial.tip_oids, vec![c1]);

        // Unchanged repo returns Unchanged without rescanning
        let unchanged = scan_repo_activity_headers_incremental(
            &ctx,
            &cli,
            &ActivityBranchScope::LocalBranchesAndHead,
            true,
            Some(&initial),
        )
        .unwrap();
        assert!(matches!(unchanged, IncrementalHeaderScanOutcome::Unchanged));

        // Fast-forward commit is merged incrementally
        let c2 = repo.commit_as(
            "Bob",
            "bob@example.com",
            "2026-12-12T11:00:00+00:00",
            "second",
            "b.txt",
            "2\n",
        );
        let IncrementalHeaderScanOutcome::Updated(after_c2) =
            scan_repo_activity_headers_incremental(
                &ctx,
                &cli,
                &ActivityBranchScope::LocalBranchesAndHead,
                true,
                Some(&initial),
            )
            .unwrap()
        else {
            panic!("expected Updated after new commit");
        };
        assert_eq!(after_c2.commits.len(), 2);
        assert!(after_c2.commits.iter().any(|c| c.oid == c1));
        assert!(after_c2.commits.iter().any(|c| c.oid == c2));
        assert_eq!(after_c2.authors.len(), 2);
        assert_eq!(after_c2.tip_oids, vec![c2]);

        // Creating a branch pointing to an existing commit needs no new commits
        repo.git(&["branch", "alias-branch"]);
        let IncrementalHeaderScanOutcome::Updated(after_branch) =
            scan_repo_activity_headers_incremental(
                &ctx,
                &cli,
                &ActivityBranchScope::LocalBranchesAndHead,
                true,
                Some(&after_c2),
            )
            .unwrap()
        else {
            panic!("expected Updated when refs_fingerprint changes");
        };
        assert_eq!(after_branch.commits.len(), 2);

        // Resetting HEAD~1 drops c2 -> must fall back to full scan and drop c2
        repo.git(&["branch", "-D", "alias-branch"]);
        repo.git(&["reset", "--hard", "HEAD~1"]);
        let IncrementalHeaderScanOutcome::Updated(after_reset) =
            scan_repo_activity_headers_incremental(
                &ctx,
                &cli,
                &ActivityBranchScope::LocalBranchesAndHead,
                true,
                Some(&after_branch),
            )
            .unwrap()
        else {
            panic!("expected Updated after reset");
        };
        assert_eq!(after_reset.commits.len(), 1);
        assert_eq!(after_reset.commits[0].oid, c1);
        assert_eq!(after_reset.tip_oids, vec![c1]);
    }

    #[test]
    fn range_author_summary_does_not_emit_rename_arrow_paths() {
        let repo = TestRepo::new("rename-no-arrow");
        let ctx = RepoContext::open(&repo.0).unwrap();
        let cli = GitCli::default();
        std::fs::create_dir_all(repo.0.join("src")).unwrap();
        let base = repo.commit_as(
            "Alice",
            "alice@example.com",
            "2026-01-01T10:00:00Z",
            "init",
            "src/old_name.rs",
            "fn a() {}\nfn b() {}\n",
        );
        repo.git(&["mv", "src/old_name.rs", "src/new_name.rs"]);
        std::fs::write(
            repo.0.join("src/new_name.rs"),
            "fn a() {}\nfn b() {}\nfn c() {}\n",
        )
        .unwrap();
        repo.git(&["add", "src/new_name.rs"]);
        repo.git(&[
            "-c",
            "user.name=Alice",
            "-c",
            "user.email=alice@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "rename file",
        ]);
        let head = crate::head_oid(&ctx, &cli).unwrap().unwrap();
        let summary = load_range_author_summary(&ctx, &cli, base, head, false).unwrap();
        assert!(!summary.file_authors.is_empty());
        for path in summary.file_authors.keys() {
            assert!(
                !path.to_string_lossy().contains("=>"),
                "unexpected rename arrow in file_authors key: {}",
                path.display()
            );
        }
    }
}
