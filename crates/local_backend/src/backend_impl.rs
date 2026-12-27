use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use githunk_backend::{
    ActivityBackend, ActivityBranchScope, ActivityCommitDetail, ActivityRepoEntry, BackendError,
    CommitLineStats, IncrementalHeaderScanOutcome, RepoActivityHeaderScan, RepoBackend,
};
use githunk_core::{
    ChangeKind, CommitSummary, FileChange, FileDiffData, RefInfo, RefKind, RepoContext, StashEntry,
    SubmoduleInfo, WorkbenchWorktreeEntry,
};

use githunk_git_core::activity::{
    load_activity_commits_summary, read_configured_user_emails, resolve_activity_repositories,
    scan_repo_activity_headers_incremental, scan_repo_line_stats_for_oids,
    scan_repo_line_stats_since,
};
use githunk_git_core::cli_runner::GitCli;
use githunk_git_core::error::ActivityError;
use githunk_git_core::operations::{
    checkout_branch, commit, discard_file_changes, resolve_head_hex, stage_file, unstage_file,
};
use githunk_git_core::status::list_changes;

const MAX_DIFF_BLOB_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct LocalActivityBackend {
    cli: GitCli,
}

impl LocalActivityBackend {
    pub fn new(cli: GitCli) -> Self {
        Self { cli }
    }
}

fn map_activity_error(error: ActivityError) -> BackendError {
    match error {
        ActivityError::InvalidRef(value) => BackendError::InvalidInput(value),
        other => BackendError::Git(other.to_string()),
    }
}

impl ActivityBackend for LocalActivityBackend {
    fn resolve_repositories(&self, roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
        resolve_activity_repositories(roots)
    }

    fn read_configured_user_emails(&self, repo_roots: &[PathBuf]) -> HashSet<String> {
        read_configured_user_emails(repo_roots, &self.cli)
    }

    fn scan_headers_incremental(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        use_mailmap: bool,
        cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<IncrementalHeaderScanOutcome, BackendError> {
        scan_repo_activity_headers_incremental(context, &self.cli, scope, use_mailmap, cached)
            .map_err(map_activity_error)
    }

    fn scan_line_stats_for_oids(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        scan_repo_line_stats_for_oids(context, &self.cli, oids).map_err(map_activity_error)
    }

    fn scan_line_stats_since(
        &self,
        context: &RepoContext,
        scope: &ActivityBranchScope,
        since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], CommitLineStats>, BackendError> {
        scan_repo_line_stats_since(context, &self.cli, scope, since_ts).map_err(map_activity_error)
    }

    fn load_commits_summary(
        &self,
        context: &RepoContext,
        oids: &[[u8; 20]],
        use_mailmap: bool,
    ) -> Result<Vec<ActivityCommitDetail>, BackendError> {
        load_activity_commits_summary(context, &self.cli, oids, use_mailmap)
            .map_err(map_activity_error)
    }
}

#[derive(Clone, Debug)]
pub struct LocalRepoBackend {
    context: RepoContext,
    cli: GitCli,
}

impl LocalRepoBackend {
    pub fn new(context: RepoContext, cli: GitCli) -> Self {
        Self { context, cli }
    }

    fn git_show_blob(&self, spec: &str) -> Result<Option<Vec<u8>>, BackendError> {
        let size_out = self
            .cli
            .output_unchecked(
                &self.context.work_dir,
                &["cat-file", "-s", "--", spec],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !size_out.status.success() {
            return Ok(None);
        }
        let size_bytes = String::from_utf8_lossy(&size_out.stdout)
            .trim()
            .parse::<usize>()
            .unwrap_or(0);
        if size_bytes > MAX_DIFF_BLOB_BYTES {
            return Ok(Some(vec![0u8; 1]));
        }
        let out = self
            .cli
            .output_unchecked(
                &self.context.work_dir,
                &["cat-file", "blob", "--", spec],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(out.stdout))
    }

    fn read_worktree_diff_bytes(&self, path: &Path) -> Result<Option<Vec<u8>>, BackendError> {
        use std::io::Read as _;

        let resolved = githunk_git_core::resolve_worktree_path(&self.context.work_dir, path)
            .map_err(|e| BackendError::InvalidInput(e.to_string()))?;
        let meta = match std::fs::symlink_metadata(&resolved) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(BackendError::Io(err.to_string())),
        };
        if meta.file_type().is_symlink() {
            // Only read symlink target path text when the target itself stays inside
            // work_dir, or reject escaping symlinks.
            if githunk_git_core::resolve_worktree_open_target(&self.context.work_dir, path).is_err()
            {
                return Err(BackendError::InvalidInput(format!(
                    "symlink target escapes repository: {}",
                    path.display()
                )));
            }
            let target =
                std::fs::read_link(&resolved).map_err(|e| BackendError::Io(e.to_string()))?;
            return Ok(Some(target.to_string_lossy().into_owned().into_bytes()));
        }
        if !meta.file_type().is_file() {
            return Ok(None);
        }
        if meta.len() > MAX_DIFF_BLOB_BYTES as u64 {
            return Ok(Some(vec![0u8; 1]));
        }
        let file = std::fs::File::open(&resolved).map_err(|e| BackendError::Io(e.to_string()))?;
        let mut buf = Vec::new();
        file.take((MAX_DIFF_BLOB_BYTES as u64).saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| BackendError::Io(e.to_string()))?;
        Ok(Some(buf))
    }
}

fn bytes_to_text_or_binary(bytes: Option<Vec<u8>>) -> (Option<String>, bool) {
    let Some(raw) = bytes else {
        return (None, false);
    };
    if raw.len() > MAX_DIFF_BLOB_BYTES || raw.iter().take(8192).any(|&b| b == 0) {
        return (None, true);
    }
    (Some(String::from_utf8_lossy(&raw).into_owned()), false)
}

fn parse_track_counts(track: &str) -> (u32, u32) {
    let mut ahead = 0;
    let mut behind = 0;
    let trimmed = track.trim().trim_start_matches('[').trim_end_matches(']');
    for part in trimmed.split(',') {
        let part = part.trim();
        if let Some(rest) = part.strip_prefix("ahead ") {
            ahead = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = part.strip_prefix("behind ") {
            behind = rest.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

impl RepoBackend for LocalRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        let repo = githunk_git_core::open_repo_uncached(&self.context.work_dir)
            .map_err(|e| BackendError::Git(e.to_string()))?;
        list_changes(&repo).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        Ok(resolve_head_hex(&self.context))
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        stage_file(&self.cli, &self.context, path).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        unstage_file(&self.cli, &self.context, path).map_err(|e| BackendError::Git(e.to_string()))
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        commit(&self.cli, &self.context, message, false, false)
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn list_refs(&self) -> Result<Vec<RefInfo>, BackendError> {
        let format = "%(refname)\x1f%(refname:short)\x1f%(objectname)\x1f%(HEAD)\x1f%(upstream:short)\x1f%(upstream:track)";
        let out = self
            .cli
            .output(
                &self.context.work_dir,
                &[
                    "for-each-ref",
                    "--sort=-committerdate",
                    &format!("--format={format}"),
                    "refs/heads",
                    "refs/remotes",
                    "refs/tags",
                ],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut refs = Vec::new();
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\x1f').collect();
            if parts.len() < 6 {
                continue;
            }
            let full_name = parts[0];
            let short_name = parts[1];
            let target_oid = parts[2];
            if full_name.ends_with("/HEAD") {
                continue;
            }
            let kind = if full_name.starts_with("refs/heads/") {
                RefKind::LocalBranch
            } else if full_name.starts_with("refs/remotes/") {
                RefKind::RemoteBranch
            } else if full_name.starts_with("refs/tags/") {
                RefKind::Tag
            } else {
                continue;
            };
            let is_head = parts[3].trim() == "*";
            let upstream = (!parts[4].is_empty()).then(|| parts[4].to_owned());
            let (ahead, behind) = parse_track_counts(parts[5]);
            refs.push(RefInfo {
                name: short_name.to_owned(),
                full_name: full_name.to_owned(),
                kind,
                target_oid: target_oid.to_owned(),
                is_head,
                upstream,
                ahead,
                behind,
            });
        }
        Ok(refs)
    }

    fn list_stashes(&self) -> Result<Vec<StashEntry>, BackendError> {
        let out = self
            .cli
            .output_unchecked(
                &self.context.work_dir,
                &["stash", "list", "--format=%H\x1f%gs"],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut stashes = Vec::new();
        for (index, line) in text.lines().enumerate() {
            if let Some((oid, message)) = line.split_once('\x1f') {
                stashes.push(StashEntry {
                    index,
                    oid: oid.to_owned(),
                    message: message.to_owned(),
                });
            }
        }
        Ok(stashes)
    }

    fn list_worktrees(&self) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        let out = self
            .cli
            .output_unchecked(
                &self.context.work_dir,
                &["worktree", "list", "--porcelain"],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut worktrees = Vec::new();
        let mut current_path: Option<String> = None;
        let mut current_head: Option<String> = None;
        let mut current_branch: Option<String> = None;
        for line in text.lines().chain(std::iter::once("")) {
            if line.is_empty() {
                if let Some(path) = current_path.take() {
                    let is_main = worktrees.is_empty();
                    worktrees.push(WorkbenchWorktreeEntry {
                        path,
                        branch: current_branch.take(),
                        head_oid: current_head.take(),
                        is_main,
                    });
                }
            } else if let Some(path) = line.strip_prefix("worktree ") {
                current_path = Some(path.to_owned());
            } else if let Some(head) = line.strip_prefix("HEAD ") {
                current_head = Some(head.to_owned());
            } else if let Some(branch) = line.strip_prefix("branch ") {
                current_branch = Some(
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_owned(),
                );
            }
        }
        Ok(worktrees)
    }

    fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, BackendError> {
        let out = self
            .cli
            .output_unchecked(&self.context.work_dir, &["submodule", "status"], None)
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut submodules = Vec::new();
        for line in text.lines() {
            if line.len() < 42 {
                continue;
            }
            let status_char = line.chars().next().unwrap_or(' ');
            let status = match status_char {
                '-' => "uninitialized",
                '+' => "modified",
                'U' => "conflict",
                _ => "clean",
            };
            let rest = &line[1..];
            let mut parts = rest.split_whitespace();
            let Some(oid) = parts.next() else { continue };
            let Some(path) = parts.next() else { continue };
            submodules.push(SubmoduleInfo {
                name: path.to_owned(),
                path: path.to_owned(),
                head_oid: Some(oid.to_owned()),
                status: status.to_owned(),
            });
        }
        Ok(submodules)
    }

    fn list_commits(&self, limit: usize) -> Result<Vec<CommitSummary>, BackendError> {
        let clamped = limit.clamp(1, 500);
        let limit_arg = format!("-n{clamped}");
        let format = "--format=%H\x1f%P\x1f%an\x1f%ae\x1f%ct\x1f%s\x1f%b\x1e";
        let out = self
            .cli
            .output_unchecked(
                &self.context.work_dir,
                &["log", "--all", &limit_arg, format],
                None,
            )
            .map_err(|e| BackendError::Git(e.to_string()))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut commits = Vec::new();
        for record in text.split('\x1e') {
            let record = record.trim_start_matches(['\r', '\n']);
            if record.is_empty() {
                continue;
            }
            let parts: Vec<&str> = record.split('\x1f').collect();
            if parts.len() < 7 {
                continue;
            }
            let parents = parts[1].split_whitespace().map(str::to_owned).collect();
            let timestamp = parts[4].trim().parse::<i64>().unwrap_or(0);
            commits.push(CommitSummary {
                oid: parts[0].trim().to_owned(),
                parents,
                author_name: parts[2].to_owned(),
                author_email: parts[3].to_owned(),
                timestamp,
                subject: parts[5].to_owned(),
                body: parts[6].trim().to_owned(),
            });
        }
        Ok(commits)
    }

    fn file_diff(&self, path: &Path, staged: bool) -> Result<FileDiffData, BackendError> {
        let rel = path.to_string_lossy().replace('\\', "/");
        if staged {
            let old_bytes = self.git_show_blob(&format!("HEAD:{rel}"))?;
            let new_bytes = self.git_show_blob(&format!(":{rel}"))?;
            let (old_content, old_bin) = bytes_to_text_or_binary(old_bytes);
            let (new_content, new_bin) = bytes_to_text_or_binary(new_bytes);
            Ok(FileDiffData {
                path: rel,
                old_content,
                new_content,
                is_binary: old_bin || new_bin,
            })
        } else {
            let index_bytes = self.git_show_blob(&format!(":{rel}"))?;
            let old_bytes = match index_bytes {
                Some(b) => Some(b),
                None => self.git_show_blob(&format!("HEAD:{rel}"))?,
            };
            let full_path_bytes = self.read_worktree_diff_bytes(path)?;
            let new_bytes = full_path_bytes;
            let (old_content, old_bin) = bytes_to_text_or_binary(old_bytes);
            let (new_content, new_bin) = bytes_to_text_or_binary(new_bytes);
            Ok(FileDiffData {
                path: rel,
                old_content,
                new_content,
                is_binary: old_bin || new_bin,
            })
        }
    }

    fn commit_changes(&self, oid: &str) -> Result<Vec<FileChange>, BackendError> {
        let trimmed = oid.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            return Err(BackendError::InvalidInput(format!("invalid oid: {oid}")));
        }
        let parsed = if let Some(parsed) = githunk_core::parse_oid(trimmed) {
            parsed
        } else {
            let out = self
                .cli
                .output(
                    &self.context.work_dir,
                    &["rev-parse", "--verify", &format!("{trimmed}^{{commit}}")],
                    None,
                )
                .map_err(|e| BackendError::Git(e.to_string()))?;
            let resolved = String::from_utf8_lossy(&out.stdout);
            githunk_core::parse_oid(resolved.trim())
                .ok_or_else(|| BackendError::InvalidInput(format!("invalid oid: {oid}")))?
        };
        githunk_git_core::load_commit_files(&self.context, &self.cli, parsed)
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn commit_file_diff(&self, oid: &str, path: &Path) -> Result<FileDiffData, BackendError> {
        if oid.is_empty() || oid.starts_with('-') {
            return Err(BackendError::InvalidInput(format!("invalid oid: {oid}")));
        }
        let rel = path.to_string_lossy().replace('\\', "/");
        let old_bytes = self.git_show_blob(&format!("{oid}^:{rel}"))?;
        let new_bytes = self.git_show_blob(&format!("{oid}:{rel}"))?;
        let (old_content, old_bin) = bytes_to_text_or_binary(old_bytes);
        let (new_content, new_bin) = bytes_to_text_or_binary(new_bytes);
        Ok(FileDiffData {
            path: rel,
            old_content,
            new_content,
            is_binary: old_bin || new_bin,
        })
    }

    fn checkout_ref(&self, ref_name: &str) -> Result<(), BackendError> {
        checkout_branch(&self.cli, &self.context, ref_name)
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn discard_file(&self, path: &Path) -> Result<(), BackendError> {
        let is_untracked = self
            .list_changes()?
            .iter()
            .any(|c| c.path == path && c.unstaged == Some(ChangeKind::Untracked));
        discard_file_changes(&self.cli, &self.context, path, is_untracked)
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn fetch(&self, prune: bool) -> Result<(), BackendError> {
        let args: &[&str] = if prune {
            &["fetch", "--prune"]
        } else {
            &["fetch"]
        };
        self.cli
            .output(&self.context.work_dir, args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn pull(&self, rebase: bool) -> Result<(), BackendError> {
        let args: &[&str] = if rebase {
            &["pull", "--rebase"]
        } else {
            &["pull"]
        };
        self.cli
            .output(&self.context.work_dir, args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn push(&self, force_with_lease: bool) -> Result<(), BackendError> {
        let args: &[&str] = if force_with_lease {
            &["push", "--force-with-lease"]
        } else {
            &["push"]
        };
        self.cli
            .output(&self.context.work_dir, args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn create_branch(&self, name: &str, start_point: Option<&str>) -> Result<(), BackendError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            return Err(BackendError::InvalidInput(format!(
                "invalid branch name: {name}"
            )));
        }
        let mut args = vec!["branch", "--", trimmed];
        if let Some(start) = start_point.map(str::trim).filter(|s| !s.is_empty()) {
            if start.starts_with('-') {
                return Err(BackendError::InvalidInput(format!(
                    "invalid start point: {start}"
                )));
            }
            args.push(start);
        }
        self.cli
            .output(&self.context.work_dir, &args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn delete_branch(&self, name: &str, force: bool) -> Result<(), BackendError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            return Err(BackendError::InvalidInput(format!(
                "invalid branch name: {name}"
            )));
        }
        let flag = if force { "-D" } else { "-d" };
        self.cli
            .output(
                &self.context.work_dir,
                &["branch", flag, "--", trimmed],
                None,
            )
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn rename_branch(&self, from: &str, to: &str) -> Result<(), BackendError> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || from.starts_with('-') || to.is_empty() || to.starts_with('-') {
            return Err(BackendError::InvalidInput(
                "invalid branch name for rename".to_owned(),
            ));
        }
        self.cli
            .output(
                &self.context.work_dir,
                &["branch", "-m", "--", from, to],
                None,
            )
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn stash_save(
        &self,
        message: Option<&str>,
        include_untracked: bool,
    ) -> Result<(), BackendError> {
        let mut args = vec!["stash", "push"];
        if include_untracked {
            args.push("-u");
        }
        if let Some(msg) = message.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("-m");
            args.push(msg);
        }
        self.cli
            .output(&self.context.work_dir, &args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn stash_pop(&self, index: Option<usize>) -> Result<(), BackendError> {
        let stash_ref = index.map(|idx| format!("stash@{{{idx}}}"));
        let mut args = vec!["stash", "pop"];
        if let Some(ref s) = stash_ref {
            args.push(s.as_str());
        }
        self.cli
            .output(&self.context.work_dir, &args, None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn stash_apply(&self, index: usize) -> Result<(), BackendError> {
        let stash_ref = format!("stash@{{{index}}}");
        self.cli
            .output(
                &self.context.work_dir,
                &["stash", "apply", &stash_ref],
                None,
            )
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }

    fn stash_drop(&self, index: usize) -> Result<(), BackendError> {
        let stash_ref = format!("stash@{{{index}}}");
        self.cli
            .output(&self.context.work_dir, &["stash", "drop", &stash_ref], None)
            .map(|_| ())
            .map_err(|e| BackendError::Git(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_git_core::context::RepoContextExt;
    use std::process::Command;

    fn make_temp_repo(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "githunk-backend-impl-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(dir.join("tracked.txt"), "hello\n").unwrap();
        assert!(
            Command::new("git")
                .args(["add", "tracked.txt"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-q",
                    "-m",
                    "init"
                ])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        dir
    }

    #[test]
    fn file_diff_rejects_dot_git_traversal_and_escaping_symlinks() {
        let repo = make_temp_repo("safety");
        let outside = std::env::temp_dir().join(format!(
            "githunk-backend-outside-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&outside, "top-secret\n").unwrap();

        let ctx = RepoContext::open(&repo).unwrap();
        let backend = LocalRepoBackend::new(ctx, GitCli::restricted());

        assert!(backend.file_diff(Path::new(".git/config"), false).is_err());
        assert!(backend.file_diff(Path::new("../outside"), false).is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, repo.join("escape_link")).unwrap();
            assert!(backend.file_diff(Path::new("escape_link"), false).is_err());
        }

        let _ = std::fs::remove_file(&outside);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn commit_changes_loads_root_and_child_commits() {
        let repo = make_temp_repo("commit-changes");
        let ctx = RepoContext::open(&repo).unwrap();
        let backend = LocalRepoBackend::new(ctx, GitCli::default());

        let root_oid = backend.head_hex().unwrap().expect("HEAD exists");
        let root_changes = backend
            .commit_changes(&root_oid)
            .expect("root commit changes should load");
        assert_eq!(root_changes.len(), 1);
        assert_eq!(root_changes[0].path, Path::new("tracked.txt"));

        std::fs::write(repo.join("tracked.txt"), "hello\nworld\n").unwrap();
        std::fs::write(repo.join("added.txt"), "new\n").unwrap();
        assert!(
            Command::new("git")
                .args(["add", "."])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-q",
                    "-m",
                    "second"
                ])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );

        let second_oid = backend.head_hex().unwrap().expect("second HEAD exists");
        let second_changes = backend
            .commit_changes(&second_oid)
            .expect("child commit changes should load");
        let paths: Vec<&Path> = second_changes.iter().map(|c| c.path.as_path()).collect();
        assert!(paths.contains(&Path::new("tracked.txt")));
        assert!(paths.contains(&Path::new("added.txt")));

        let short_changes = backend
            .commit_changes(&second_oid[..7])
            .expect("short oid should also resolve");
        assert_eq!(short_changes.len(), second_changes.len());

        let _ = std::fs::remove_dir_all(&repo);
    }
}
