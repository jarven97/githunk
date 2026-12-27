pub use githunk_core::default_review_base_branch;
mod stats;

#[cfg(test)]
mod tests;

pub use self::stats::{
    is_ancestor_oid, load_activity_commits_summary, load_range_author_summary, merge_base_oid,
    scan_repo_line_stats_for_oids, scan_repo_line_stats_since,
};

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gix::bstr::ByteSlice;

use crate::cli_runner::GitCli;
use crate::commit_store::{oid_hex, parse_oid};
use crate::context::{RepoContext, RepoContextExt};
use crate::error::ActivityError;

const HEADER_FORMAT_RAW: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%ct%x1e";
const HEADER_FORMAT_MAILMAP: &str = "--format=%H%x1f%P%x1f%aN%x1f%aE%x1f%at%x1f%ct%x1e";
const DETAIL_FORMAT_RAW: &str = "--format=%H%x1f%an%x1f%ae%x1f%at%x1f%s%x1e";
const DETAIL_FORMAT_MAILMAP: &str = "--format=%H%x1f%aN%x1f%aE%x1f%at%x1f%s%x1e";
const OID_BATCH_SIZE: usize = 512;

pub use githunk_core::activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
};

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
    for reference in repo.references()?.prefixed("refs/heads/")? {
        let reference = match reference {
            Ok(reference) => reference,
            Err(err) => {
                return Err(ActivityError::InvalidRef(format!(
                    "failed to read local branch ref: {err}"
                )));
            }
        };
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
            args.push("--".to_owned());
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
