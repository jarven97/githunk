mod compact;
mod parser;
mod visibility;

pub use crate::error::HistoryError;
pub use compact::{CommitRefs, CompactAuthor, CompactBody, CompactSubject, CompactTimestamp};
pub use parser::oid_hex;
pub use visibility::{HistoryVisibility, VisibilityTarget};

#[cfg(test)]
use crate::status::ChangeKind;
use parser::attach_stash_refs;
pub(crate) use parser::parse_commit_files;
pub(crate) use parser::parse_oid;
#[cfg(test)]
use parser::{HistoryParser, normalize_stash_commits, parse_commit, topologically_order};
#[cfg(not(test))]
use parser::{HistoryParser, normalize_stash_commits, topologically_order};
#[cfg(test)]
use std::collections::HashMap;

use std::collections::HashSet;

use smallvec::SmallVec;

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use crate::status::FileChange;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub oid: [u8; 20],
    pub parents: SmallVec<[[u8; 20]; 1]>,
    pub author: CompactAuthor,
    pub authored_at: CompactTimestamp,
    pub subject: CompactSubject,
    pub body: CompactBody,
    pub refs: CommitRefs,
}

impl CommitInfo {
    pub fn short_oid(&self) -> String {
        oid_hex(&self.oid)[..7].to_owned()
    }

    #[inline]
    pub fn author_name(&self) -> &str {
        self.author.name()
    }

    #[inline]
    pub fn author_email(&self) -> &str {
        self.author.email()
    }
}

#[derive(Clone, Debug, Default)]
pub struct CommitHistory {
    pub head: Option<[u8; 20]>,
    pub commits: Vec<CommitInfo>,
    /// True when the query was capped at a page limit and reached that limit
    /// before post-processing (such as filtering stash helper commits).
    pub truncated: bool,
}

impl CommitHistory {
    pub fn is_complete(&self) -> bool {
        !self.truncated
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommitPair {
    pub base: [u8; 20],
    pub target: [u8; 20],
}

impl CommitPair {
    pub fn new(base: [u8; 20], target: [u8; 20]) -> Self {
        Self { base, target }
    }

    pub fn reversed(self) -> Self {
        Self::new(self.target, self.base)
    }
}

/// Default number of commits loaded for the first paint. Keeping this small
/// avoids walking the entire object graph before the history view is usable.
pub const HISTORY_FIRST_PAGE_SIZE: usize = 200;

/// Default maximum commit window loaded automatically after the first paint.
/// Repositories with fewer commits complete in one pass; larger repositories
/// expand progressively on demand (scroll, search, filter, or ref jump).
pub const HISTORY_INITIAL_WINDOW: usize = 2_500;

/// Returns the next expanded commit window size after `current`, or `None` to
/// load the complete unbounded repository history.
pub const fn next_history_window(current: usize) -> Option<usize> {
    if current < 10_000 {
        Some(10_000)
    } else if current < 30_000 {
        Some(30_000)
    } else {
        None
    }
}

/// Compact `git log` format omitting `%b` (commit body) so 100k+ commit
/// repositories do not stream and retain tens of megabytes of unused commit
/// bodies in memory. Individual commit bodies are read on demand via `gix`.
const HISTORY_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%s%x1f%D%x1e";

pub fn load_history(context: &RepoContext, cli: &GitCli) -> Result<CommitHistory, HistoryError> {
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, None, &empty, false)
}

/// Loads the history of one reference instead of every branch, which is what
/// narrowing the graph to a single branch (Solo) asks git for.
pub fn load_history_for(
    context: &RepoContext,
    cli: &GitCli,
    reference: Option<&str>,
) -> Result<CommitHistory, HistoryError> {
    let visibility = reference.map_or_else(HistoryVisibility::default, |name| {
        HistoryVisibility::single_solo(VisibilityTarget::LocalBranch(name.to_owned()))
    });
    let mut args_override = reference;
    if let Some(name) = reference
        && !name.starts_with("refs/")
    {
        args_override = Some(name);
    }
    if let Some(reference) = args_override {
        return load_history_single_ref(context, cli, None, reference);
    }
    load_history_limited(context, cli, None, None, &visibility, false)
}

pub fn load_history_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, None, visibility, false)
}

/// Same as [`load_history_with_visibility`], but reuses an already-known
/// `HEAD` oid to avoid spawning an extra `git rev-parse --verify HEAD` process.
pub fn load_history_at_head_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, Some(head), None, visibility, false)
}

/// Load at most `limit` commits for a fast first paint.
///
/// `git log --topo-order` must walk the whole repository even when only a few
/// commits are requested, because it needs generation numbers for every
/// commit. On a large repository that costs hundreds of milliseconds even for
/// a 200-commit page. Both this and [`load_history`] therefore use git's
/// default (date) order, which streams commits as it walks them, and restore
/// the parent-after-child ordering that `layout_graph` relies on locally.
///
/// Using one ordering strategy for both calls also means the first page is an
/// exact prefix of the full history, so the graph the user is already looking
/// at does not reorder when the background load finishes.
pub fn load_history_page(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
) -> Result<CommitHistory, HistoryError> {
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, Some(limit), &empty, false)
}

pub fn load_history_page_for(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
    reference: Option<&str>,
) -> Result<CommitHistory, HistoryError> {
    if let Some(reference) = reference {
        return load_history_single_ref(context, cli, Some(limit), reference);
    }
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, Some(limit), &empty, false)
}

pub fn load_history_page_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, Some(limit), visibility, false)
}

/// Same as [`load_history_page_with_visibility`], but skips the `git rev-parse`
/// that looks up `HEAD` when the caller already knows it — a snapshot read
/// seconds earlier carries the same oid, and on a first paint that subprocess
/// is a fifth of the whole page load.
pub fn load_history_page_at_head(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, Some(head), Some(limit), visibility, false)
}

/// Fast first-page history loader designed for repositories with 100k+ refs.
///
/// When no custom visibility filter is active, walks `--branches` and `HEAD`
/// (plus stashes) instead of `--all`, preventing Git from loading 100k remote
/// branches and tags into its rev-walk queue before painting the first 200
/// commits. The full `--all` history streams in right behind it.
pub fn load_history_first_page_fast(
    context: &RepoContext,
    cli: &GitCli,
    head: [u8; 20],
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    let local_only = visibility.solo.is_empty() && visibility.hidden.is_empty();
    load_history_limited(
        context,
        cli,
        Some(head),
        Some(limit),
        visibility,
        local_only,
    )
}

fn resolve_head_oid_fast(
    context: &RepoContext,
    cli: &GitCli,
) -> Result<Option<[u8; 20]>, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        return Ok(repo
            .head_id()
            .ok()
            .and_then(|id| id.detach().as_slice().try_into().ok()));
    }
    let output =
        cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(parse_oid(String::from_utf8_lossy(&output.stdout).trim()))
}

fn load_history_single_ref(
    context: &RepoContext,
    cli: &GitCli,
    limit: Option<usize>,
    reference: &str,
) -> Result<CommitHistory, HistoryError> {
    let Some(head) = resolve_head_oid_fast(context, cli)? else {
        return Ok(CommitHistory::default());
    };
    let limit_arg = limit.map(|limit| limit.to_string());
    let mut args = vec![
        "log",
        "--no-color",
        "--no-show-signature",
        HISTORY_FORMAT,
        reference,
    ];
    if let Some(limit_arg) = limit_arg.as_deref() {
        args.push("-n");
        args.push(limit_arg);
    }
    let mut parser = HistoryParser::default();
    cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
    let raw_commits = parser.finish()?;
    let truncated = limit.is_some_and(|limit| raw_commits.len() >= limit);
    let commits = normalize_stash_commits(raw_commits, Some(head));
    let mut ordered = topologically_order(commits);
    ordered.shrink_to_fit();
    Ok(CommitHistory {
        head: Some(head),
        commits: ordered,
        truncated,
    })
}

fn load_history_limited(
    context: &RepoContext,
    cli: &GitCli,
    known_head: Option<[u8; 20]>,
    limit: Option<usize>,
    visibility: &HistoryVisibility,
    local_branches_only: bool,
) -> Result<CommitHistory, HistoryError> {
    let head = match known_head {
        Some(head) => head,
        None => match crate::open_repo_cached(&context.work_dir)
            .ok()
            .and_then(|repo| {
                repo.head_id()
                    .ok()
                    .and_then(|id| id.detach().as_slice().try_into().ok())
            }) {
            Some(head) => head,
            None => {
                let output = cli.output_unchecked(
                    &context.work_dir,
                    &["rev-parse", "--verify", "HEAD"],
                    None,
                )?;
                if !output.status.success() {
                    return Ok(CommitHistory::default());
                }
                let head_text = String::from_utf8_lossy(&output.stdout);
                parse_oid(head_text.trim()).ok_or(HistoryError::InvalidRecord)?
            }
        },
    };
    let stash_entries = if visibility.solo.is_empty() {
        load_stash_reflog_entries(context)
    } else {
        Vec::new()
    };
    let limit_arg = limit.map(|limit| limit.to_string());
    // `--all` walks every reference; `--exclude` filters must precede `--all`
    // or `--remotes=...` so git applies them to the ref walk that follows.
    let mut owned_args = vec![
        "log".to_owned(),
        "--no-color".to_owned(),
        "--no-show-signature".to_owned(),
        HISTORY_FORMAT.to_owned(),
    ];
    if !visibility.solo.is_empty() {
        for hidden in &visibility.hidden {
            owned_args.push(hidden.exclude_arg());
        }
        for solo in &visibility.solo {
            owned_args.push(solo.ref_arg());
        }
    } else if !visibility.hidden.is_empty() {
        let head_branch = crate::open_repo_cached(&context.work_dir)
            .ok()
            .and_then(|repo| {
                repo.head_name()
                    .ok()
                    .flatten()
                    .map(|name| name.shorten().to_string())
            })
            .or_else(|| {
                cli.output_unchecked(
                    &context.work_dir,
                    &["symbolic-ref", "--quiet", "--short", "HEAD"],
                    None,
                )
                .ok()
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            });
        if let Some(head_branch) = head_branch
            && visibility
                .hidden
                .contains(&VisibilityTarget::LocalBranch(head_branch))
        {
            owned_args.push("--exclude=HEAD".to_owned());
        }
        for hidden in &visibility.hidden {
            owned_args.push(hidden.exclude_arg());
        }
        owned_args.push("--all".to_owned());
    } else if local_branches_only {
        owned_args.push("--branches".to_owned());
        owned_args.push("HEAD".to_owned());
    } else {
        owned_args.push("--all".to_owned());
    }
    if !stash_entries.is_empty() {
        let mut seen_stash_hex = HashSet::with_capacity(stash_entries.len());
        for (hex, _, _) in &stash_entries {
            if seen_stash_hex.insert(hex.clone()) {
                owned_args.push(hex.clone());
            }
        }
    }
    if let Some(limit_arg) = limit_arg {
        owned_args.push("-n".to_owned());
        owned_args.push(limit_arg);
    }
    let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    // Stream the log instead of buffering it: on a repository with tens of
    // thousands of commits the raw output is tens of megabytes, and parsing
    // while git writes overlaps the two.
    let mut parser = HistoryParser::default();
    cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
    let mut raw_commits = parser.finish()?;
    let truncated = limit.is_some_and(|limit| raw_commits.len() >= limit);
    if !stash_entries.is_empty() {
        attach_stash_refs(&mut raw_commits, &stash_entries);
    }
    let commits = normalize_stash_commits(raw_commits, Some(head));
    let mut ordered = topologically_order(commits);
    ordered.shrink_to_fit();
    Ok(CommitHistory {
        head: Some(head),
        commits: ordered,
        truncated,
    })
}

/// Reads `.git/logs/refs/stash` directly in-process instead of spawning a
/// `git stash list` subprocess on every history page and full history load.
fn load_stash_reflog_entries(context: &RepoContext) -> Vec<(String, [u8; 20], String)> {
    let reflog_path = context.common_dir.join("logs").join("refs").join("stash");
    let Ok(text) = std::fs::read_to_string(&reflog_path) else {
        return Vec::new();
    };
    let mut oids = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_ascii_whitespace();
        let _old = parts.next();
        let Some(new_hex) = parts.next() else {
            continue;
        };
        if let Some(oid) = parse_oid(new_hex) {
            oids.push((new_hex.to_owned(), oid));
        }
    }
    // Git reflog appends newest entries at the end; `stash@{0}` is the last line.
    oids.into_iter()
        .rev()
        .enumerate()
        .map(|(idx, (hex, oid))| (hex, oid, format!("stash@{{{idx}}}")))
        .collect()
}

pub fn matching_commit_indexes(history: &CommitHistory, query: &str) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut since: Option<&str> = None;
    let mut until: Option<&str> = None;
    let mut author_terms: Vec<&str> = Vec::new();
    let mut ref_terms: Vec<&str> = Vec::new();
    let mut merges_filter: Option<bool> = None;
    let mut free_tokens: Vec<&str> = Vec::new();

    for token in trimmed.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if lower == "no-merges" || lower == "-merge" || lower == "is:no-merge" {
            merges_filter = Some(false);
        } else if lower == "merges" || lower == "is:merge" {
            merges_filter = Some(true);
        } else if let Some(rest) = token
            .strip_prefix("since:")
            .or_else(|| token.strip_prefix("after:"))
            .filter(|v| !v.is_empty())
        {
            since = Some(rest);
        } else if let Some(rest) = token
            .strip_prefix("until:")
            .or_else(|| token.strip_prefix("before:"))
            .filter(|v| !v.is_empty())
        {
            until = Some(rest);
        } else if let Some(rest) = token.strip_prefix("author:").filter(|v| !v.is_empty()) {
            author_terms.push(rest);
        } else if let Some(rest) = token
            .strip_prefix("ref:")
            .or_else(|| token.strip_prefix("branch:"))
            .filter(|v| !v.is_empty())
        {
            ref_terms.push(rest);
        } else {
            free_tokens.push(token);
        }
    }

    let free_query = free_tokens.join(" ");
    let parsed_free = crate::fuzzy::ParsedSubstringQuery::new(&free_query);
    let parsed_authors: Vec<crate::fuzzy::ParsedSubstringQuery> = author_terms
        .iter()
        .filter_map(|term| crate::fuzzy::ParsedSubstringQuery::new(term))
        .collect();
    let parsed_refs: Vec<crate::fuzzy::ParsedSubstringQuery> = ref_terms
        .iter()
        .filter_map(|term| crate::fuzzy::ParsedSubstringQuery::new(term))
        .collect();
    let hex_query = free_query.to_ascii_lowercase();
    let hex_bytes = (!hex_query.is_empty()
        && hex_query.len() <= 40
        && hex_query.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(hex_query.as_bytes());

    history
        .commits
        .iter()
        .enumerate()
        .filter_map(|(index, commit)| {
            if let Some(want_merges) = merges_filter {
                let is_merge = commit.parents.len() > 1;
                if is_merge != want_merges {
                    return None;
                }
            }
            if let Some(since_date) = since {
                let commit_date = commit
                    .authored_at
                    .get(..since_date.len())
                    .unwrap_or(commit.authored_at.as_str());
                if commit_date < since_date {
                    return None;
                }
            }
            if let Some(until_date) = until {
                let commit_date = commit
                    .authored_at
                    .get(..until_date.len())
                    .unwrap_or(commit.authored_at.as_str());
                if commit_date > until_date {
                    return None;
                }
            }
            for term in &parsed_authors {
                if !term.matches(commit.author_name()) && !term.matches(commit.author_email()) {
                    return None;
                }
            }
            for term in &parsed_refs {
                if !commit.refs.iter().any(|reference| term.matches(reference)) {
                    return None;
                }
            }
            let Some(free) = &parsed_free else {
                return Some(index);
            };
            let matches_text = free.matches_across(|token| {
                token.matches(&commit.subject)
                    || token.matches(commit.author_name())
                    || token.matches(commit.author_email())
                    || commit.refs.iter().any(|reference| token.matches(reference))
            });
            let matches_oid = hex_bytes.is_some_and(|hex| oid_contains(&commit.oid, hex));
            (matches_text || matches_oid).then_some(index)
        })
        .collect()
}

fn oid_contains(oid: &[u8; 20], query: &[u8]) -> bool {
    if query.is_empty() || !query.iter().all(u8::is_ascii_hexdigit) {
        return false;
    }
    oid.iter()
        .flat_map(|byte| {
            [
                char::from(hex_digit(byte >> 4)),
                char::from(hex_digit(byte & 0xf)),
            ]
        })
        .zip(query.iter())
        .take_while(|(hex, query)| *hex as u8 == **query)
        .count()
        == query.len()
}

fn hex_digit(value: u8) -> u8 {
    if value < 10 {
        b'0' + value
    } else {
        b'a' + value - 10
    }
}

pub fn load_commit_files(
    context: &RepoContext,
    cli: &GitCli,
    oid: [u8; 20],
) -> Result<Vec<FileChange>, HistoryError> {
    let oid_hex_str = oid_hex(&oid);
    let output = cli.output_unchecked(
        &context.work_dir,
        &[
            "diff-tree",
            "--root",
            "--diff-merges=first-parent",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &oid_hex_str,
        ],
        None,
    )?;
    if output.status.success() {
        let mut files = parse_commit_files(&output.stdout)?;
        append_stash_untracked_files(context, oid, &mut files);
        return Ok(files);
    }

    // Preserve compatibility and error details on Git versions without this option.
    let parent = format!("{oid_hex_str}^");
    let output = cli.output_unchecked(
        &context.work_dir,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &parent,
            &oid_hex_str,
        ],
        None,
    )?;
    let output = if output.status.success() {
        output
    } else {
        cli.output(
            &context.work_dir,
            &[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "--name-status",
                "-r",
                "-M",
                "-z",
                &oid_hex_str,
            ],
            None,
        )?
    };
    let mut files = parse_commit_files(&output.stdout)?;
    append_stash_untracked_files(context, oid, &mut files);
    Ok(files)
}

/// If `oid` is a Git stash commit created with `--include-untracked` (`-u`),
/// its 3rd parent (`<oid>^3`) is a root commit whose tree holds the stashed
/// untracked files. Checks parents in-process via `gix` so ordinary commits
/// pay zero `git rev-list` / `git ls-tree` subprocess cost.
fn append_stash_untracked_files(context: &RepoContext, oid: [u8; 20], files: &mut Vec<FileChange>) {
    let Ok(repo) = crate::open_repo_cached(&context.work_dir) else {
        return;
    };
    let Ok(obj) = repo.find_object(oid) else {
        return;
    };
    let Ok(commit) = obj.try_into_commit() else {
        return;
    };
    let mut parents = commit.parent_ids();
    let (Some(_p1), Some(_p2), Some(p3), None) = (
        parents.next(),
        parents.next(),
        parents.next(),
        parents.next(),
    ) else {
        return;
    };
    let Ok(p3_obj) = p3.object() else {
        return;
    };
    let Ok(p3_commit) = p3_obj.try_into_commit() else {
        return;
    };
    if p3_commit.parent_ids().next().is_some() {
        return;
    }
    let Ok(p3_tree) = p3_commit.tree() else {
        return;
    };
    let mut existing: HashSet<std::path::PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    let mut recorder = gix::traverse::tree::Recorder::default();
    if p3_tree.traverse().breadthfirst(&mut recorder).is_err() {
        return;
    }
    for entry in recorder.records {
        if entry.mode.is_tree() {
            continue;
        }
        let Ok(path) = gix::path::from_byte_slice(entry.filepath.as_ref()) else {
            continue;
        };
        let path = path.to_path_buf();
        if existing.insert(path.clone()) {
            files.push(FileChange {
                path,
                old_path: None,
                staged: Some(crate::status::ChangeKind::Added),
                unstaged: None,
            });
        }
    }
}

pub fn load_commit_pair_files(
    context: &RepoContext,
    cli: &GitCli,
    pair: CommitPair,
) -> Result<Vec<FileChange>, HistoryError> {
    let base = oid_hex(&pair.base);
    let target = oid_hex(&pair.target);
    let output = cli.output(
        &context.work_dir,
        &[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "-z",
            &base,
            &target,
        ],
        None,
    )?;
    parse_commit_files(&output.stdout)
}

pub fn head_oid(context: &RepoContext, cli: &GitCli) -> Result<Option<[u8; 20]>, CliError> {
    resolve_head_oid_fast(context, cli)
}

/// Reads the trimmed commit message body (everything after the subject line)
/// for a single commit directly from the object database via `gix`.
pub fn load_commit_body(context: &RepoContext, oid: [u8; 20]) -> Option<String> {
    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let commit = repo.find_object(oid).ok()?.try_into_commit().ok()?;
    let msg = commit.message().ok()?;
    let body = msg.body()?;
    let trimmed = String::from_utf8_lossy(body.as_ref()).trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[cfg(test)]
mod tests;
