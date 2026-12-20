use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlameLine {
    /// 1-based line number in the blamed file.
    pub line: usize,
    /// 20-byte commit OID (`None` for uncommitted working tree lines).
    pub oid: Option<[u8; 20]>,
    /// Short 7-character commit hash (`"0000000"` for uncommitted lines).
    pub short_oid: String,
    pub author: String,
    pub author_mail: String,
    /// Author timestamp in Unix seconds.
    pub author_time: i64,
    pub summary: String,
    /// Parent commit 40-char hex SHA from `previous <sha> <filename>`, if any.
    pub previous_oid: Option<String>,
    /// File path in the parent commit from `previous <sha> <filename>`, if any.
    pub previous_filename: Option<PathBuf>,
    /// Exact source line text emitted by `git blame --line-porcelain`.
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileBlame {
    pub lines: Vec<BlameLine>,
    pub min_time: i64,
    pub max_time: i64,
}

impl FileBlame {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Looks up blame metadata for a 1-based line number.
    pub fn line(&self, line_number: usize) -> Option<&BlameLine> {
        if line_number == 0 {
            return None;
        }
        if let Some(entry) = self.lines.get(line_number - 1)
            && entry.line == line_number
        {
            return Some(entry);
        }
        self.lines
            .binary_search_by_key(&line_number, |entry| entry.line)
            .ok()
            .and_then(|idx| self.lines.get(idx))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rewrite {
    /// Replaces the commit message, keeping the tree and the parents.
    Message,
    /// Removes the commit from the history.
    Drop,
    /// Swaps the commit with its parent, so it moves one step away from HEAD.
    MoveDown,
    /// Swaps the commit with its child, so it moves one step closer to HEAD.
    MoveUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RebaseAction {
    Pick,
    Reword,
    Squash,
    Fixup,
    Drop,
}

impl RebaseAction {
    pub fn todo_verb(self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Reword => "reword",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebasePlanItem {
    pub oid: String,
    pub short_oid: String,
    pub summary: String,
    pub author: String,
    pub action: RebaseAction,
    pub new_message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PullMode {
    FetchAll,
    #[default]
    FastForwardIfPossible,
    FastForwardOnly,
    Rebase,
}

/// Strategy used when batch-pulling repositories inside a Workbench workspace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchPullStrategy {
    /// Safe default: only fast-forward clean branches (`git pull --ff-only`).
    #[default]
    FastForwardOnly,
    /// Rebase local commits on top of upstream with `--autostash`.
    RebaseAutostash,
}

/// Per-repository outcome reported by batch-pulling a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchPullOutcome {
    Updated,
    UpToDate,
    SkippedDirty,
    SkippedOperationInProgress,
    SkippedDetachedOrUnborn,
    SkippedNoUpstream,
    Diverged(String),
    Failed(String),
}

/// History truncation strategy for shallow `git clone`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShallowHistoryLimit {
    /// `--depth <n>` (must be >= 1).
    Depth(u32),
    /// `--shallow-since=<date>` (ISO date or git approxidate).
    SinceDate(String),
}

/// Advanced options passed to `git clone`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneOptions {
    pub branch: Option<String>,
    pub recursive: bool,
    pub shallow: bool,
    pub history_limit: Option<ShallowHistoryLimit>,
    pub custom_flags: Vec<String>,
    pub sparse_checkout: bool,
    pub blobless: bool,
    pub sparse_paths: Vec<String>,
}

/// Parses shell-style custom `git clone` flags into individual CLI arguments.
/// Supports single/double quotes and backslash escaping; rejects unclosed quotes
/// and control characters (`\0`, `\r`, `\n`).
pub fn parse_clone_custom_flags(input: &str) -> Result<Vec<String>, String> {
    if input.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return Err("Custom flags cannot contain newlines or control characters.".to_owned());
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                in_single = false;
            } else {
                current.push(ch);
            }
        } else if in_double {
            if ch == '"' {
                in_double = false;
            } else if ch == '\\' {
                if let Some(&next) = chars.peek()
                    && matches!(next, '"' | '\\' | '$' | '`')
                    && let Some(escaped) = chars.next()
                {
                    current.push(escaped);
                } else {
                    current.push(ch);
                }
            } else {
                current.push(ch);
            }
        } else {
            match ch {
                '\'' => {
                    in_single = true;
                    in_token = true;
                }
                '"' => {
                    in_double = true;
                    in_token = true;
                }
                '\\' => {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        current.push(next);
                    } else {
                        return Err("Trailing backslash in custom flags.".to_owned());
                    }
                }
                c if c.is_whitespace() => {
                    if in_token {
                        args.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                _ => {
                    in_token = true;
                    current.push(ch);
                }
            }
        }
    }
    if in_single || in_double {
        return Err("Unclosed quote in custom flags.".to_owned());
    }
    if in_token {
        args.push(current);
    }
    Ok(args)
}

/// Parses newline-separated sparse-checkout paths, trimming whitespace and
/// skipping empty lines.
pub fn parse_sparse_checkout_paths(input: &str) -> Vec<String> {
    input
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains('\0'))
        .map(ToOwned::to_owned)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorktreeRemovalBlocker {
    Changes,
    Submodules,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryEntry {
    pub oid: [u8; 20],
    pub short_oid: String,
    pub author: String,
    pub author_time: i64,
    pub summary: String,
    /// Path of the file at this commit (tracks renames under `--follow`).
    pub path: PathBuf,
    /// Optional unified diff patch (populated for `-L` line-range history).
    pub patch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflogEntry {
    pub oid: [u8; 20],
    pub short_oid: String,
    pub selector: String,
    pub action: String,
    pub subject: String,
    pub timestamp: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BisectMark {
    Good,
    Bad,
    Skip,
}

impl BisectMark {
    pub fn as_arg(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Skip => "skip",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BisectStatus {
    pub active: bool,
    pub current_short_oid: Option<String>,
    pub start_branch: Option<String>,
    pub last_message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommitPatchKind {
    FormatPatch,
    ParentDiff,
}

/// Bitmask describing which parts of a repository changed since the last
/// watcher notification, so callers can run a targeted incremental refresh
/// instead of rescanning refs, remotes, submodules, stashes, and linked
/// worktrees on every ordinary file save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchScope(u8);

impl WatchScope {
    pub const EMPTY: Self = Self(0);
    pub const WORKTREE_FILES: Self = Self(1 << 0);
    pub const REFS_OR_HEAD: Self = Self(1 << 1);
    pub const CONFIG: Self = Self(1 << 2);
    pub const SUBMODULES: Self = Self(1 << 3);
    pub const WORKTREES_META: Self = Self(1 << 4);
    pub const STASH: Self = Self(1 << 5);
    pub const ALL: Self = Self(
        Self::WORKTREE_FILES.0
            | Self::REFS_OR_HEAD.0
            | Self::CONFIG.0
            | Self::SUBMODULES.0
            | Self::WORKTREES_META.0
            | Self::STASH.0,
    );

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn is_worktree_files_only(self) -> bool {
        self.0 == Self::WORKTREE_FILES.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatchEvent {
    Changed(WatchScope),
    Failed(String),
}

pub fn commit_branch_name(commit: &crate::commit::CommitInfo) -> Option<&str> {
    commit
        .refs
        .iter()
        .find_map(|reference| {
            branch_ref_name(reference)
                .filter(|name| !name.starts_with("origin/") && !name.contains(" -> "))
        })
        .or_else(|| {
            commit
                .refs
                .iter()
                .find_map(|reference| branch_ref_name(reference))
        })
}

fn branch_ref_name(reference: &str) -> Option<&str> {
    let name = reference.strip_prefix("HEAD -> ").unwrap_or(reference);
    if !name.starts_with("tag:") && name != "HEAD" {
        Some(name)
    } else {
        None
    }
}

/// Extracts a safe default directory name from a Git clone URL or path
/// (e.g. `https://github.com/org/repo.git` -> `repo`, `git@host:org/repo.git` -> `repo`).
pub fn infer_repo_name_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return None;
    }
    let last_segment = trimmed
        .rsplit(['/', '\\', ':'])
        .next()
        .map(str::trim)
        .filter(|segment| !segment.is_empty())?;
    let stripped = last_segment
        .strip_suffix(".git")
        .or_else(|| last_segment.strip_suffix(".GIT"))
        .unwrap_or(last_segment)
        .trim();
    if stripped.is_empty()
        || stripped == "."
        || stripped == ".."
        || stripped.contains(['/', '\\', '\0'])
    {
        return None;
    }
    Some(stripped.to_owned())
}

pub fn is_push_rejected_non_fast_forward_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("tip of your current branch is behind")
        || (lower.contains("[rejected]") && lower.contains("updates were rejected"))
}

pub fn is_pull_no_tracking_information_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("there is no tracking information for the current branch")
        || lower.contains("no tracking information")
}

pub fn error_mentions_git_lfs_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("git-lfs")
        || lower.contains("git lfs")
        || lower.contains("'lfs' is not a git command")
}

pub fn is_push_no_upstream_branch_stderr(stderr: &str) -> bool {
    stderr
        .to_ascii_lowercase()
        .contains("has no upstream branch")
}

pub fn is_push_upstream_branch_mismatch_stderr(stderr: &str) -> bool {
    stderr
        .to_ascii_lowercase()
        .contains("the upstream branch of your current branch does not match")
}

pub fn default_review_base_branch<S: AsRef<str>>(branches: &[S]) -> Option<String> {
    for candidate in ["main", "master", "develop"] {
        if branches.iter().any(|branch| branch.as_ref() == candidate) {
            return Some(candidate.to_owned());
        }
    }
    branches.first().map(|branch| branch.as_ref().to_owned())
}

pub fn classify_worktree_removal_blocker_stderr(stderr: &str) -> Option<WorktreeRemovalBlocker> {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("contains modified or untracked files, use --force to delete it") {
        Some(WorktreeRemovalBlocker::Changes)
    } else if lower.contains("working trees containing submodules cannot be moved or removed") {
        Some(WorktreeRemovalBlocker::Submodules)
    } else {
        None
    }
}

/// Returns `true` when Git stderr indicates a transport authentication failure
/// (SSH key/host-key rejection or HTTPS credential/token error).
pub fn is_git_auth_error_stderr(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "host key verification failed",
        "invalid username or password",
        "invalid username or token",
        "support for password authentication was removed",
        "401 unauthorized",
        "403 forbidden",
        "authentication prompt required",
        "no such identity",
        "publickey,keyboard-interactive",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod clone_options_tests {
    use super::*;

    #[test]
    fn parse_clone_custom_flags_handles_quotes_and_escapes() {
        let flags = parse_clone_custom_flags(
            r#"--config core.symlinks=true -c "user.name=Jane Doe" --single-branch"#,
        )
        .expect("valid flags");
        assert_eq!(
            flags,
            vec![
                "--config",
                "core.symlinks=true",
                "-c",
                "user.name=Jane Doe",
                "--single-branch"
            ]
        );
        assert!(parse_clone_custom_flags("--config \"unterminated").is_err());
    }

    #[test]
    fn parse_sparse_checkout_paths_trims_and_skips_blank_lines() {
        let paths = parse_sparse_checkout_paths("  src/\n\n  docs/ \nREADME.md\n");
        assert_eq!(paths, vec!["src/", "docs/", "README.md"]);
    }

    #[test]
    fn is_git_auth_error_stderr_detects_ssh_and_https_auth_failures() {
        assert!(is_git_auth_error_stderr(
            "git@github.com: Permission denied (publickey)."
        ));
        assert!(is_git_auth_error_stderr(
            "Host key verification failed.\nfatal: Could not read from remote repository."
        ));
        assert!(is_git_auth_error_stderr(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        ));
        assert!(is_git_auth_error_stderr(
            "remote: Invalid username or token.\nfatal: Authentication failed for 'https://github.com/org/repo.git/'"
        ));
        assert!(!is_git_auth_error_stderr(
            "fatal: unable to access 'https://github.com/org/repo.git/': Could not resolve host: github.com"
        ));
        assert!(!is_git_auth_error_stderr(
            "error: failed to push some refs to 'origin' (non-fast-forward)"
        ));
    }
}
