use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use smallvec::SmallVec;
use thiserror::Error;

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use crate::repository::RemoteInfo;
use crate::status::{ChangeKind, FileChange};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitInfo {
    pub oid: [u8; 20],
    pub parents: SmallVec<[[u8; 20]; 2]>,
    pub author_name: Arc<str>,
    pub author_email: Arc<str>,
    pub authored_at: String,
    pub subject: String,
    pub refs: Vec<String>,
}

impl CommitInfo {
    pub fn short_oid(&self) -> String {
        oid_hex(&self.oid)[..7].to_owned()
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

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error(transparent)]
    Cli(#[from] CliError),
    #[error("invalid commit record from git log")]
    InvalidRecord,
}

/// Default number of commits loaded for the first paint. Keeping this small
/// avoids walking the entire object graph before the history view is usable.
pub const HISTORY_FIRST_PAGE_SIZE: usize = 200;

const HISTORY_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%aI%x1f%s%x1f%D%x1e";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VisibilityTarget {
    LocalBranch(String),
    RemoteBranch(String),
    Remote(String),
}

impl VisibilityTarget {
    pub fn label(&self) -> &str {
        match self {
            Self::LocalBranch(name) | Self::RemoteBranch(name) | Self::Remote(name) => name,
        }
    }

    fn ref_arg(&self) -> String {
        match self {
            Self::LocalBranch(name) => format!("refs/heads/{name}"),
            Self::RemoteBranch(name) => format!("refs/remotes/{name}"),
            Self::Remote(name) => format!("--remotes={name}"),
        }
    }

    fn exclude_arg(&self) -> String {
        match self {
            Self::LocalBranch(name) => format!("--exclude=refs/heads/{name}"),
            Self::RemoteBranch(name) => format!("--exclude=refs/remotes/{name}"),
            Self::Remote(name) => format!("--exclude=refs/remotes/{name}/*"),
        }
    }

    fn exists_in(
        &self,
        branches: &[String],
        remote_branches: &[String],
        remotes: &[RemoteInfo],
    ) -> bool {
        match self {
            Self::LocalBranch(name) => branches.iter().any(|branch| branch == name),
            Self::RemoteBranch(name) => remote_branches.iter().any(|branch| branch == name),
            Self::Remote(name) => {
                remotes.iter().any(|remote| remote.name == *name)
                    || remote_branches.iter().any(|branch| {
                        branch
                            .strip_prefix(name)
                            .is_some_and(|rest| rest.starts_with('/'))
                    })
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HistoryVisibility {
    pub solo: Vec<VisibilityTarget>,
    pub hidden: Vec<VisibilityTarget>,
}

impl HistoryVisibility {
    pub fn single_solo(target: VisibilityTarget) -> Self {
        Self {
            solo: vec![target],
            hidden: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.solo.is_empty() && self.hidden.is_empty()
    }

    pub fn is_soloed(&self, target: &VisibilityTarget) -> bool {
        self.solo.contains(target)
    }

    pub fn is_hidden(&self, target: &VisibilityTarget) -> bool {
        self.hidden.contains(target)
    }

    pub fn toggle_solo(&mut self, target: VisibilityTarget) -> bool {
        if let Some(pos) = self.solo.iter().position(|existing| existing == &target) {
            self.solo.remove(pos);
            return true;
        }
        self.hidden.retain(|existing| existing != &target);
        self.solo.push(target);
        self.solo.sort();
        self.solo.dedup();
        true
    }

    pub fn add_solo_targets(
        &mut self,
        targets: impl IntoIterator<Item = VisibilityTarget>,
    ) -> bool {
        let before = self.clone();
        for target in targets {
            self.hidden.retain(|existing| existing != &target);
            if !self.solo.contains(&target) {
                self.solo.push(target);
            }
        }
        self.solo.sort();
        self.solo.dedup();
        *self != before
    }

    pub fn toggle_hide(&mut self, target: VisibilityTarget) -> bool {
        if let Some(pos) = self.hidden.iter().position(|existing| existing == &target) {
            self.hidden.remove(pos);
            return true;
        }
        self.solo.retain(|existing| existing != &target);
        self.hidden.push(target);
        self.hidden.sort();
        self.hidden.dedup();
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.is_empty() {
            return false;
        }
        self.solo.clear();
        self.hidden.clear();
        true
    }

    pub fn prune(
        &mut self,
        branches: &[String],
        remote_branches: &[String],
        remotes: &[RemoteInfo],
    ) -> bool {
        let before_solo = self.solo.len();
        let before_hidden = self.hidden.len();
        self.solo
            .retain(|target| target.exists_in(branches, remote_branches, remotes));
        self.hidden
            .retain(|target| target.exists_in(branches, remote_branches, remotes));
        self.solo.len() != before_solo || self.hidden.len() != before_hidden
    }

    pub fn rename_remote(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return false;
        }
        let mut changed = false;
        let old_prefix = format!("{old}/");
        let new_prefix = format!("{new}/");
        for list in [&mut self.solo, &mut self.hidden] {
            for target in list.iter_mut() {
                match target {
                    VisibilityTarget::Remote(name) if name == old => {
                        *name = new.to_owned();
                        changed = true;
                    }
                    VisibilityTarget::RemoteBranch(branch) => {
                        if let Some(rest) = branch.strip_prefix(&old_prefix) {
                            *branch = format!("{new_prefix}{rest}");
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            list.sort();
            list.dedup();
        }
        changed
    }
}

pub fn load_history(context: &RepoContext, cli: &GitCli) -> Result<CommitHistory, HistoryError> {
    let empty = HistoryVisibility::default();
    load_history_limited(context, cli, None, None, &empty)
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
    load_history_limited(context, cli, None, None, &visibility)
}

pub fn load_history_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, None, visibility)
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
    load_history_limited(context, cli, None, Some(limit), &empty)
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
    load_history_limited(context, cli, None, Some(limit), &empty)
}

pub fn load_history_page_with_visibility(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    load_history_limited(context, cli, None, Some(limit), visibility)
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
    load_history_limited(context, cli, Some(head), Some(limit), visibility)
}

fn load_history_single_ref(
    context: &RepoContext,
    cli: &GitCli,
    limit: Option<usize>,
    reference: &str,
) -> Result<CommitHistory, HistoryError> {
    let output =
        cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?;
    if !output.status.success() {
        return Ok(CommitHistory::default());
    }
    let head_text = String::from_utf8_lossy(&output.stdout);
    let head = parse_oid(head_text.trim()).ok_or(HistoryError::InvalidRecord)?;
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
    Ok(CommitHistory {
        head: Some(head),
        commits: topologically_order(commits),
        truncated,
    })
}

fn load_history_limited(
    context: &RepoContext,
    cli: &GitCli,
    known_head: Option<[u8; 20]>,
    limit: Option<usize>,
    visibility: &HistoryVisibility,
) -> Result<CommitHistory, HistoryError> {
    let head = match known_head {
        Some(head) => head,
        None => {
            let output =
                cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?;
            if !output.status.success() {
                return Ok(CommitHistory::default());
            }
            let head_text = String::from_utf8_lossy(&output.stdout);
            parse_oid(head_text.trim()).ok_or(HistoryError::InvalidRecord)?
        }
    };
    let stash_entries = if visibility.solo.is_empty() {
        load_stash_reflog_entries(&context.work_dir, cli)?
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
        let symbolic_head = cli.output_unchecked(
            &context.work_dir,
            &["symbolic-ref", "--quiet", "--short", "HEAD"],
            None,
        )?;
        if symbolic_head.status.success() {
            let head_branch = String::from_utf8_lossy(&symbolic_head.stdout)
                .trim()
                .to_owned();
            if visibility
                .hidden
                .contains(&VisibilityTarget::LocalBranch(head_branch))
            {
                owned_args.push("--exclude=HEAD".to_owned());
            }
        }
        for hidden in &visibility.hidden {
            owned_args.push(hidden.exclude_arg());
        }
        owned_args.push("--all".to_owned());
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
    Ok(CommitHistory {
        head: Some(head),
        commits: topologically_order(commits),
        truncated,
    })
}

fn load_stash_reflog_entries(
    work_dir: &Path,
    cli: &GitCli,
) -> Result<Vec<(String, [u8; 20], String)>, HistoryError> {
    let output = cli.output_unchecked(work_dir, &["stash", "list", "--format=%H%x00%gd"], None)?;
    if !output.status.success() {
        return Ok(Vec::new());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for line in text.lines() {
        let Some((hex, reference)) = line.split_once('\0') else {
            continue;
        };
        let hex = hex.trim();
        let Some(oid) = parse_oid(hex) else {
            continue;
        };
        let reference = reference.trim();
        if reference.is_empty() {
            continue;
        }
        entries.push((hex.to_owned(), oid, reference.to_owned()));
    }
    Ok(entries)
}

fn attach_stash_refs(commits: &mut [CommitInfo], stash_entries: &[(String, [u8; 20], String)]) {
    let mut stash_refs_by_oid: HashMap<[u8; 20], Vec<String>> = HashMap::new();
    for (_, oid, reference) in stash_entries {
        let tag = if reference == "stash@{0}" {
            "refs/stash".to_owned()
        } else if reference.starts_with("refs/") {
            reference.clone()
        } else {
            format!("refs/{reference}")
        };
        stash_refs_by_oid.entry(*oid).or_default().push(tag);
    }
    for commit in commits {
        if let Some(tags) = stash_refs_by_oid.get(&commit.oid) {
            for tag in tags {
                let already = commit.refs.iter().any(|existing| {
                    existing == tag
                        || (tag == "refs/stash" && existing == "stash@{0}")
                        || tag
                            .strip_prefix("refs/")
                            .is_some_and(|short| existing == short)
                });
                if !already {
                    commit.refs.push(tag.clone());
                }
            }
        }
    }
}

fn is_stash_helper_ref(reference: &str) -> bool {
    reference.starts_with("ugit-stash/") || reference.starts_with("refs/ugit-stash/")
}

fn is_stash_commit_info(commit: &CommitInfo) -> bool {
    commit
        .refs
        .iter()
        .any(|r| r == "refs/stash" || r.starts_with("stash@{") || r.starts_with("refs/stash@{"))
}

/// Strips synthetic index/untracked helper parent commits created by `git stash`
/// so stash entries branch cleanly off their real base commit without rendering
/// extra parallel loops for Git's internal `index on …` / `untracked files on …` trees.
fn normalize_stash_commits(
    mut commits: Vec<CommitInfo>,
    head: Option<[u8; 20]>,
) -> Vec<CommitInfo> {
    let mut helper_oids = HashSet::new();
    let mut normal_parents = HashSet::new();
    for commit in &mut commits {
        if is_stash_commit_info(commit) {
            if commit.parents.len() > 1 {
                helper_oids.extend(commit.parents.iter().skip(1).copied());
                commit.parents.truncate(1);
            }
        } else {
            normal_parents.extend(commit.parents.iter().copied());
        }
    }
    commits.retain(|commit| {
        if head == Some(commit.oid) || normal_parents.contains(&commit.oid) {
            return true;
        }
        let only_helper_or_no_refs = commit
            .refs
            .iter()
            .all(|reference| is_stash_helper_ref(reference));
        if !only_helper_or_no_refs {
            return true;
        }
        if helper_oids.contains(&commit.oid) {
            return false;
        }
        let has_stash_helper_ref = commit
            .refs
            .iter()
            .any(|reference| is_stash_helper_ref(reference));
        !(has_stash_helper_ref
            && (commit.subject.starts_with("index on ")
                || commit.subject.starts_with("untracked files on ")))
    });
    commits
}

/// Incremental `HISTORY_FORMAT` parser. Records are separated by `\x1e` and a
/// chunk boundary can land anywhere, including inside a record.
#[derive(Default)]
struct HistoryParser {
    pending: Vec<u8>,
    commits: Vec<CommitInfo>,
    authors: HashSet<Arc<str>>,
    error: Option<HistoryError>,
}

impl HistoryParser {
    fn intern_author(&mut self, value: &str) -> Arc<str> {
        if let Some(existing) = self.authors.get(value) {
            return Arc::clone(existing);
        }
        let interned: Arc<str> = Arc::from(value);
        self.authors.insert(Arc::clone(&interned));
        interned
    }

    fn push(&mut self, chunk: &[u8]) {
        if self.error.is_some() {
            return;
        }
        self.pending.extend_from_slice(chunk);
        let mut start = 0;
        let mut pending = std::mem::take(&mut self.pending);
        while let Some(offset) = pending[start..].iter().position(|byte| *byte == 0x1e) {
            let end = start + offset;
            let parsed = {
                let text = String::from_utf8_lossy(&pending[start..end]);
                if text.trim().is_empty() {
                    Ok(None)
                } else {
                    parse_commit_with_interner(&text, &mut |value| self.intern_author(value))
                        .map(Some)
                }
            };
            match parsed {
                Ok(Some(commit)) => self.commits.push(commit),
                Ok(None) => {}
                Err(error) => {
                    self.pending = pending;
                    self.error = Some(error);
                    return;
                }
            }
            start = end + 1;
        }
        pending.drain(..start);
        self.pending = pending;
    }

    fn finish(mut self) -> Result<Vec<CommitInfo>, HistoryError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        // A trailing record without its separator still counts.
        let pending = std::mem::take(&mut self.pending);
        let text = String::from_utf8_lossy(&pending);
        if !text.trim().is_empty() {
            let commit = parse_commit_with_interner(&text, &mut |value| self.intern_author(value))?;
            self.commits.push(commit);
        }
        Ok(self.commits)
    }
}

/// Reorders commits so every parent appears after its children, while
/// otherwise preserving git's date order. `git log`'s default order already
/// satisfies this for the overwhelming majority of commits; the explicit
/// reorder handles clock skew and interleaved branches robustly.
///
/// Ready slots are kept in a min-heap of original indexes so the pass stays
/// O(n log n); a linear scan per commit is fine for a 200-commit page but takes
/// seconds on a repository with tens of thousands of commits.
fn topologically_order(commits: Vec<CommitInfo>) -> Vec<CommitInfo> {
    let indexes: HashMap<[u8; 20], usize> = commits
        .iter()
        .enumerate()
        .map(|(index, commit)| (commit.oid, index))
        .collect();
    let already_ordered = commits.iter().enumerate().all(|(index, commit)| {
        commit.parents.iter().all(|parent| {
            indexes
                .get(parent)
                .is_none_or(|&parent_index| parent_index > index)
        })
    });
    if already_ordered {
        return commits;
    }
    let mut remaining_children = vec![0usize; commits.len()];
    for commit in &commits {
        for parent in &commit.parents {
            if let Some(&index) = indexes.get(parent) {
                remaining_children[index] += 1;
            }
        }
    }
    let mut ready: BinaryHeap<Reverse<usize>> = remaining_children
        .iter()
        .enumerate()
        .filter(|(_, count)| **count == 0)
        .map(|(index, _)| Reverse(index))
        .collect();
    let mut slots: Vec<Option<CommitInfo>> = commits.into_iter().map(Some).collect();
    let mut ordered = Vec::with_capacity(slots.len());
    while let Some(Reverse(index)) = ready.pop() {
        let Some(commit) = slots[index].take() else {
            continue;
        };
        for parent in &commit.parents {
            if let Some(&parent_index) = indexes.get(parent) {
                remaining_children[parent_index] =
                    remaining_children[parent_index].saturating_sub(1);
                if remaining_children[parent_index] == 0 {
                    ready.push(Reverse(parent_index));
                }
            }
        }
        ordered.push(commit);
    }
    // Broken or looping parent links: keep the remaining ones in input order.
    ordered.extend(slots.into_iter().flatten());
    ordered
}

pub fn matching_commit_indexes(history: &CommitHistory, query: &str) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let hex_query = trimmed.to_ascii_lowercase();

    history
        .commits
        .iter()
        .enumerate()
        .filter_map(|(index, commit)| {
            let matches_text = crate::fuzzy::fuzzy_matches(&commit.subject, trimmed)
                || crate::fuzzy::fuzzy_matches(&commit.author_name, trimmed)
                || crate::fuzzy::fuzzy_matches(&commit.author_email, trimmed)
                || commit
                    .refs
                    .iter()
                    .any(|reference| crate::fuzzy::fuzzy_matches(reference, trimmed));
            (matches_text || oid_contains(&commit.oid, hex_query.as_bytes())).then_some(index)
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
    let oid = oid_hex(&oid);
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
            &oid,
        ],
        None,
    )?;
    if output.status.success() {
        return parse_commit_files(&output.stdout);
    }

    // Preserve compatibility and error details on Git versions without this option.
    let parent = format!("{oid}^");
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
            &oid,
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
                &oid,
            ],
            None,
        )?
    };
    parse_commit_files(&output.stdout)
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

pub(crate) fn parse_commit_files(output: &[u8]) -> Result<Vec<FileChange>, HistoryError> {
    let mut fields = output.split(|byte| *byte == 0);
    let mut changes = Vec::new();
    while let Some(status) = fields.next() {
        if status.is_empty() {
            continue;
        }
        let status = std::str::from_utf8(status).map_err(|_| HistoryError::InvalidRecord)?;
        let status_kind = status.chars().next().ok_or(HistoryError::InvalidRecord)?;
        let valid_score = match status_kind {
            'A' | 'D' | 'T' | 'M' => status.len() == 1,
            'R' | 'C' => {
                status.len() >= 2
                    && status[1..].bytes().all(|byte| byte.is_ascii_digit())
                    && status[1..].parse::<u16>().is_ok_and(|score| score <= 100)
            }
            _ => false,
        };
        if !valid_score {
            return Err(HistoryError::InvalidRecord);
        }
        let old_path = if matches!(status_kind, 'R' | 'C') {
            let old_path = fields
                .next()
                .filter(|path| !path.is_empty())
                .ok_or(HistoryError::InvalidRecord)?;
            Some(
                gix::path::from_byte_slice(old_path)
                    .map(std::path::PathBuf::from)
                    .map_err(|_| HistoryError::InvalidRecord)?,
            )
        } else {
            None
        };
        let kind = match status_kind {
            'A' => ChangeKind::Added,
            'D' => ChangeKind::Deleted,
            'T' => ChangeKind::TypeChanged,
            _ => ChangeKind::Modified,
        };
        let path = fields
            .next()
            .filter(|path| !path.is_empty())
            .ok_or(HistoryError::InvalidRecord)?;
        let path = gix::path::from_byte_slice(path)
            .map(std::path::PathBuf::from)
            .map_err(|_| HistoryError::InvalidRecord)?;
        changes.push(FileChange {
            path,
            old_path,
            staged: Some(kind),
            unstaged: None,
        });
    }
    Ok(changes)
}

#[cfg(test)]
fn parse_commit(record: &str) -> Result<CommitInfo, HistoryError> {
    parse_commit_with_interner(record, &mut |value| Arc::from(value))
}

fn parse_commit_with_interner(
    record: &str,
    intern: &mut impl FnMut(&str) -> Arc<str>,
) -> Result<CommitInfo, HistoryError> {
    let record = record
        .trim_start_matches(['\r', '\n'])
        .trim_end_matches(['\r', '\n', '\x1e']);
    let mut fields = record.split('\x1f');
    let oid = parse_oid(fields.next().ok_or(HistoryError::InvalidRecord)?)
        .ok_or(HistoryError::InvalidRecord)?;
    let parents = fields
        .next()
        .ok_or(HistoryError::InvalidRecord)?
        .split_whitespace()
        .map(|parent| parse_oid(parent).ok_or(HistoryError::InvalidRecord))
        .collect::<Result<SmallVec<_>, _>>()?;
    let author_name = intern(fields.next().ok_or(HistoryError::InvalidRecord)?);
    let author_email = intern(fields.next().ok_or(HistoryError::InvalidRecord)?);
    let authored_at = fields.next().ok_or(HistoryError::InvalidRecord)?.to_owned();
    let subject = fields.next().ok_or(HistoryError::InvalidRecord)?.to_owned();
    let refs = fields
        .next()
        .ok_or(HistoryError::InvalidRecord)?
        .split(", ")
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect();
    if fields.next().is_some() {
        return Err(HistoryError::InvalidRecord);
    }
    Ok(CommitInfo {
        oid,
        parents,
        author_name,
        author_email,
        authored_at,
        subject,
        refs,
    })
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_oid(value: &str) -> Option<[u8; 20]> {
    let bytes = value.as_bytes();
    if bytes.len() != 40 {
        return None;
    }
    let mut oid = [0; 20];
    for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        oid[index] = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
    }
    Some(oid)
}

pub fn oid_hex(oid: &[u8; 20]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut value = String::with_capacity(40);
    for byte in oid {
        value.push(HEX[(byte >> 4) as usize] as char);
        value.push(HEX[(byte & 0x0f) as usize] as char);
    }
    value
}

pub fn head_oid(context: &RepoContext, cli: &GitCli) -> Result<Option<[u8; 20]>, CliError> {
    let output =
        cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", "HEAD"], None)?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(parse_oid(String::from_utf8_lossy(&output.stdout).trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    struct TempRepo(PathBuf);

    impl TempRepo {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after the Unix epoch")
                .as_nanos();
            let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-history-{label}-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn initialized_repo(label: &str) -> (TempRepo, RepoContext, GitCli) {
        let temp = TempRepo::new(label);
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-q", "-b", "main"])
            .expect("initialize test repository");
        cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
            .expect("configure test user");
        cli.run(
            &temp.0,
            &["config", "user.email", "githunk@example.invalid"],
        )
        .expect("configure test email");
        cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "initial"])
            .expect("create initial commit");
        let context = RepoContext::open(&temp.0).expect("open test repository");
        (temp, context, cli)
    }

    fn tip(cli: &GitCli, repo: &TempRepo, revision: &str) -> [u8; 20] {
        let output = cli
            .output(&repo.0, &["rev-parse", revision], None)
            .expect("resolve test revision");
        parse_oid(String::from_utf8_lossy(&output.stdout).trim())
            .expect("parse resolved test revision")
    }

    #[test]
    fn first_page_is_limited_and_parents_follow_children() {
        let (temp, context, cli) = initialized_repo("first-page");
        cli.run(&temp.0, &["checkout", "-qb", "feature"])
            .expect("create feature branch");
        for index in 0..6 {
            cli.run(
                &temp.0,
                &[
                    "commit",
                    "--allow-empty",
                    "-qm",
                    &format!("feature {index}"),
                ],
            )
            .expect("create feature commit");
        }
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("return to main");
        cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "main tip"])
            .expect("create main commit");

        let page = load_history_page(&context, &cli, 4).expect("load first page");
        assert_eq!(page.commits.len(), 4);
        assert_eq!(page.head, Some(tip(&cli, &temp, "HEAD")));

        let positions: HashMap<[u8; 20], usize> = page
            .commits
            .iter()
            .enumerate()
            .map(|(index, commit)| (commit.oid, index))
            .collect();
        for (index, commit) in page.commits.iter().enumerate() {
            for parent in &commit.parents {
                if let Some(&parent_index) = positions.get(parent) {
                    assert!(
                        parent_index > index,
                        "parent must appear after its child in a first page"
                    );
                }
            }
        }

        let full = load_history(&context, &cli).expect("load full history");
        assert_eq!(full.commits.len(), 8);
    }

    #[test]
    fn first_page_is_a_prefix_of_the_full_history() {
        let (temp, context, cli) = initialized_repo("first-page-prefix");
        // Distinct committer dates keep git's date order deterministic; equal
        // timestamps make the first row depend on walk order alone.
        let commit_at = |when: &str, message: &str| {
            cli.run_program(
                &temp.0,
                "env",
                &[
                    &format!("GIT_AUTHOR_DATE={when}"),
                    &format!("GIT_COMMITTER_DATE={when}"),
                    "git",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    message,
                ],
            )
            .expect("create dated commit");
        };
        cli.run(&temp.0, &["checkout", "-qb", "feature"])
            .expect("create feature branch");
        for index in 0..5 {
            commit_at(
                &format!("2030-01-01T00:00:0{index}"),
                &format!("feature {index}"),
            );
        }
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("return to main");
        commit_at("2030-01-01T00:00:10", "main tip");
        cli.run_program(
            &temp.0,
            "env",
            &[
                "GIT_AUTHOR_DATE=2030-01-01T00:00:20",
                "GIT_COMMITTER_DATE=2030-01-01T00:00:20",
                "git",
                "merge",
                "--no-ff",
                "-qm",
                "merge feature",
                "feature",
            ],
        )
        .expect("merge feature branch");

        let full = load_history(&context, &cli).expect("load full history");
        for limit in [1, 3, 6] {
            let page = load_history_page(&context, &cli, limit).expect("load first page");
            let page_oids = page
                .commits
                .iter()
                .map(|commit| commit.oid)
                .collect::<Vec<_>>();
            let full_prefix = full
                .commits
                .iter()
                .take(page_oids.len())
                .map(|commit| commit.oid)
                .collect::<Vec<_>>();
            assert_eq!(
                page_oids, full_prefix,
                "a {limit}-commit first page must stay a prefix of the full history"
            );
        }
    }

    #[test]
    fn loads_remote_branch_tips_outside_the_current_head_history() {
        let (temp, context, cli) = initialized_repo("all-refs");
        cli.run(&temp.0, &["checkout", "-qb", "feature/review"])
            .expect("create feature branch");
        cli.run(
            &temp.0,
            &["commit", "--allow-empty", "-qm", "remote-only tip"],
        )
        .expect("create feature-only commit");
        let feature_tip = tip(&cli, &temp, "HEAD");
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("return to main");
        cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "main tip"])
            .expect("advance main");
        let main_tip = tip(&cli, &temp, "HEAD");
        let feature_tip_text = oid_hex(&feature_tip);
        let main_tip_text = oid_hex(&main_tip);
        cli.run(
            &temp.0,
            &[
                "update-ref",
                "refs/remotes/origin/feature/review",
                &feature_tip_text,
            ],
        )
        .expect("create remote-only branch");
        cli.run(
            &temp.0,
            &["update-ref", "refs/remotes/origin/master", &main_tip_text],
        )
        .expect("create remote main branch");

        let history = load_history(&context, &cli).expect("load all-ref history");

        assert_eq!(history.head, Some(main_tip));
        assert_eq!(history.commits.len(), 3);
        let feature = history
            .commits
            .iter()
            .find(|commit| commit.oid == feature_tip)
            .expect("include commit reachable only from a remote branch");
        assert!(feature.refs.iter().any(|value| value == "feature/review"));
        assert!(
            feature
                .refs
                .iter()
                .any(|value| value == "origin/feature/review")
        );
        let main = history
            .commits
            .iter()
            .find(|commit| commit.oid == main_tip)
            .expect("include current head");
        assert!(main.refs.iter().any(|value| value == "origin/master"));
    }

    #[test]
    fn loads_root_commit_files_without_a_parent() {
        let temp = TempRepo::new("root-files");
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-q", "-b", "main"])
            .expect("initialize test repository");
        cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
            .expect("configure test user");
        cli.run(
            &temp.0,
            &["config", "user.email", "githunk@example.invalid"],
        )
        .expect("configure test email");
        std::fs::write(temp.0.join("root.txt"), "root\n").expect("write root file");
        cli.run(&temp.0, &["add", "root.txt"])
            .expect("stage root file");
        cli.run(&temp.0, &["commit", "-qm", "root file"])
            .expect("create root commit");
        let context = RepoContext::open(&temp.0).expect("open test repository");

        let changes = load_commit_files(&context, &cli, tip(&cli, &temp, "HEAD")).unwrap();

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, PathBuf::from("root.txt"));
        assert_eq!(changes[0].staged, Some(ChangeKind::Added));
    }

    #[test]
    fn loads_merge_files_against_the_first_parent() {
        let (temp, context, cli) = initialized_repo("merge-files");
        cli.run(&temp.0, &["checkout", "-qb", "side"])
            .expect("create side branch");
        std::fs::write(temp.0.join("side.txt"), "side\n").expect("write side file");
        cli.run(&temp.0, &["add", "side.txt"])
            .expect("stage side file");
        cli.run(&temp.0, &["commit", "-qm", "side"])
            .expect("create side change");
        cli.run(&temp.0, &["checkout", "-q", "main"])
            .expect("return to main");
        cli.run(&temp.0, &["merge", "--no-ff", "-m", "merge", "side"])
            .expect("create merge commit");

        let changes = load_commit_files(&context, &cli, tip(&cli, &temp, "HEAD")).unwrap();

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, PathBuf::from("side.txt"));
        assert_eq!(changes[0].staged, Some(ChangeKind::Added));
    }

    #[test]
    fn preserves_commit_file_failure_details() {
        let (_temp, context, cli) = initialized_repo("missing-commit-files");
        let oid = [0xaa; 20];
        let error = load_commit_files(&context, &cli, oid).expect_err("missing object must fail");

        match error {
            HistoryError::Cli(CliError::Failed {
                program, stderr, ..
            }) => {
                assert_eq!(
                    program,
                    format!(
                        "git diff-tree --root --no-commit-id --name-status -r -M -z {}",
                        oid_hex(&oid)
                    )
                );
                assert!(!stderr.is_empty());
            }
            other => panic!("expected CliError::Failed, got {other:?}"),
        }
    }

    #[test]
    fn parses_nul_safe_git_log_record() {
        let oid = "a".repeat(40);
        let parent = "b".repeat(40);
        let record = format!(
            "{oid}\x1f{parent}\x1fAda\x1fada@example.com\x1f2026-11-28T10:00:00+08:00\x1fFix graph\x1fHEAD -> main, origin/main\x1e"
        );
        let commit = parse_commit(&record).unwrap();
        assert_eq!(commit.short_oid(), "aaaaaaa");
        assert_eq!(commit.parents.len(), 1);
        assert_eq!(commit.subject, "Fix graph");
        assert_eq!(commit.refs, ["HEAD -> main", "origin/main"]);
    }

    #[test]
    fn rejects_malformed_oid() {
        assert!(parse_oid("not-a-full-oid").is_none());
        assert!(parse_oid(&"z".repeat(40)).is_none());
    }

    fn log_record(oid: char, parent: Option<char>, subject: &str, refs: &str) -> String {
        let parents = parent
            .map(|parent| parent.to_string().repeat(40))
            .unwrap_or_default();
        format!(
            "{}\x1f{parents}\x1fAda\x1fada@example.com\x1f2026-11-28T10:00:00+08:00\x1f{subject}\x1f{refs}\x1e",
            oid.to_string().repeat(40)
        )
    }

    fn two_record_log() -> Vec<u8> {
        let mut output = log_record('a', Some('c'), "Fix graph", "HEAD -> main");
        output.push_str(&log_record('b', Some('a'), "Add lanes", ""));
        output.into_bytes()
    }

    fn parse_in_chunks(chunks: &[&[u8]]) -> Result<Vec<CommitInfo>, HistoryError> {
        let mut parser = HistoryParser::default();
        for chunk in chunks {
            parser.push(chunk);
        }
        parser.finish()
    }

    /// `stream_stdout` hands out whatever the pipe returns, so a record can be
    /// split anywhere — including inside an OID or a multi-byte subject.
    #[test]
    fn streaming_parser_accepts_a_boundary_at_every_offset() {
        let output = two_record_log();
        let whole = parse_in_chunks(&[&output]).expect("parse whole output");
        assert_eq!(whole.len(), 2);
        assert_eq!(whole[0].subject, "Fix graph");
        assert_eq!(whole[1].subject, "Add lanes");
        assert!(whole[1].refs.is_empty());

        for split in 0..=output.len() {
            let (head, tail) = output.split_at(split);
            let parsed = parse_in_chunks(&[head, tail]).expect("parse split output");
            assert_eq!(
                parsed, whole,
                "a chunk boundary at byte {split} must not change the result"
            );
        }
    }

    #[test]
    fn streaming_parser_handles_byte_at_a_time_chunks() {
        let output = two_record_log();
        let chunks = output.chunks(1).collect::<Vec<_>>();
        let parsed = parse_in_chunks(&chunks).expect("parse byte at a time");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].short_oid(), "aaaaaaa");
    }

    #[test]
    fn streaming_parser_keeps_a_trailing_record_without_its_separator() {
        let output = log_record('a', None, "Only commit", "HEAD -> main");
        let truncated = output.trim_end_matches('\x1e').as_bytes().to_vec();
        let parsed = parse_in_chunks(&[&truncated]).expect("parse trailing record");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].subject, "Only commit");
    }

    #[test]
    fn streaming_parser_reports_a_malformed_record_after_valid_ones() {
        let mut output = log_record('a', None, "Good", "");
        output.push_str("not-a-record\x1e");
        let error = parse_in_chunks(&[output.as_bytes()]).expect_err("malformed record fails");
        assert!(matches!(error, HistoryError::InvalidRecord));
    }

    #[test]
    fn streaming_parser_ignores_empty_records_between_separators() {
        let mut output = log_record('a', None, "Good", "");
        output.push('\n');
        output.push('\x1e');
        output.push_str(&log_record('b', Some('a'), "Also good", ""));
        let parsed = parse_in_chunks(&[output.as_bytes()]).expect("parse padded output");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1].subject, "Also good");
    }

    #[test]
    fn matches_commit_message_author_and_hash_case_insensitively() {
        let oid = "abcdef0123456789abcdef0123456789abcdef01";
        let history = CommitHistory {
            head: Some(parse_oid(oid).unwrap()),
            commits: vec![
                CommitInfo {
                    oid: parse_oid(oid).unwrap(),
                    parents: SmallVec::new(),
                    author_name: "Ada Lovelace".into(),
                    author_email: "ada@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Fix graph scrolling".into(),
                    refs: vec!["HEAD -> main".into(), "tag: v1.2.0".into()],
                },
                CommitInfo {
                    oid: [2; 20],
                    parents: SmallVec::new(),
                    author_name: "Grace Hopper".into(),
                    author_email: "grace@example.com".into(),
                    authored_at: "2026-11-29T00:00:00Z".into(),
                    subject: "Add command palette".into(),
                    refs: vec!["origin/feat/login".into()],
                },
            ],
            truncated: false,
        };

        assert_eq!(matching_commit_indexes(&history, "GRAPH"), [0]);
        assert_eq!(matching_commit_indexes(&history, "fgs"), [0]);
        assert_eq!(matching_commit_indexes(&history, "fix scr"), [0]);
        assert_eq!(matching_commit_indexes(&history, "v1.2"), [0]);
        assert_eq!(matching_commit_indexes(&history, "feat/login"), [1]);
        assert_eq!(matching_commit_indexes(&history, "lovelace"), [0]);
        assert_eq!(matching_commit_indexes(&history, "GRACE@EXAMPLE"), [1]);
        assert_eq!(matching_commit_indexes(&history, "ABCDEF01"), [0]);
        assert_eq!(matching_commit_indexes(&history, &oid.to_uppercase()), [0]);
        assert!(matching_commit_indexes(&history, "not-a-hash").is_empty());
        assert!(matching_commit_indexes(&history, "   ").is_empty());
    }

    #[test]
    fn parses_commit_file_status_records() {
        let output = b"M\0src/a b.rs\0A\0src/new.rs\0R100\0old.rs\0renamed.rs\0";
        let changes = parse_commit_files(output).unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, std::path::Path::new("src/a b.rs"));
        assert_eq!(changes[0].staged, Some(ChangeKind::Modified));
        assert_eq!(changes[1].staged, Some(ChangeKind::Added));
        assert_eq!(changes[2].path, std::path::Path::new("renamed.rs"));
        assert_eq!(
            changes[2].old_path,
            Some(std::path::PathBuf::from("old.rs"))
        );
    }

    #[test]
    fn rejects_malformed_commit_records() {
        let oid = "a".repeat(40);
        let valid = format!(
            "{oid}\x1f\x1fAda\x1fada@example.com\x1f2026-11-29T00:00:00Z\x1fSubject\x1f\x1e"
        );
        assert!(parse_commit(&valid).is_ok());
        for record in [
            format!("{oid}\x1f\x1fAda\x1fada@example.com\x1fdate\x1e"),
            format!(
                "{oid}\x1f{}\x1fAda\x1fada@example.com\x1fdate\x1fSubject\x1f\x1e",
                "z".repeat(40)
            ),
            format!("{oid}\x1f\x1fAda\x1fada@example.com\x1fdate\x1fSubject\x1f\x1fextra\x1e"),
        ] {
            assert!(parse_commit(&record).is_err(), "accepted {record:?}");
        }
    }

    #[test]
    fn rejects_malformed_commit_file_records() {
        for output in [
            b"X\0file.txt\0".as_slice(),
            b"R100\0old.txt\0".as_slice(),
            b"C100\0old.txt\0".as_slice(),
            b"\xff\0file.txt\0".as_slice(),
            b"M\0".as_slice(),
            b"M\0\0".as_slice(),
            b"R101\0old.txt\0new.txt\0".as_slice(),
            b"R100x\0old.txt\0new.txt\0".as_slice(),
            b"MX\0file.txt\0".as_slice(),
            b"R100\0\0new.txt\0".as_slice(),
        ] {
            assert!(parse_commit_files(output).is_err(), "accepted {output:?}");
        }
    }

    #[test]
    fn parses_root_commits_and_uppercase_oids() {
        let oid = "ABCDEF0123456789ABCDEF0123456789ABCDEF01";
        let record = format!(
            "{oid}\x1f\x1f李雷\x1fli@example.com\x1f2026-11-29T00:00:00+08:00\x1f修复 Graph\x1f\x1e"
        );
        let commit = parse_commit(&record).unwrap();
        assert!(commit.parents.is_empty());
        assert!(commit.refs.is_empty());
        assert_eq!(commit.author_name.as_ref(), "李雷");
        assert_eq!(commit.subject, "修复 Graph");
        assert_eq!(commit.oid, parse_oid(oid).unwrap());
    }

    #[test]
    fn loads_history_with_multi_target_solo_and_hide() {
        let (temp, context, cli) = initialized_repo("visibility-filters");
        let base_oid = tip(&cli, &temp, "HEAD");

        // Commit on side branch
        cli.run(&temp.0, &["checkout", "-qb", "feature/local"])
            .unwrap();
        std::fs::write(temp.0.join("local.txt"), "local\n").unwrap();
        cli.run(&temp.0, &["add", "local.txt"]).unwrap();
        cli.run(&temp.0, &["commit", "-qm", "local branch commit"])
            .unwrap();
        let local_oid = tip(&cli, &temp, "HEAD");

        // Return to main and add a commit on main
        cli.run(&temp.0, &["checkout", "-q", "main"]).unwrap();
        std::fs::write(temp.0.join("main.txt"), "main\n").unwrap();
        cli.run(&temp.0, &["add", "main.txt"]).unwrap();
        cli.run(&temp.0, &["commit", "-qm", "main commit"]).unwrap();
        let main_oid = tip(&cli, &temp, "HEAD");

        // Remote branch commit diverging from base
        cli.run(
            &temp.0,
            &["checkout", "-qb", "tmp-remote", &oid_hex(&base_oid)],
        )
        .unwrap();
        std::fs::write(temp.0.join("remote.txt"), "remote\n").unwrap();
        cli.run(&temp.0, &["add", "remote.txt"]).unwrap();
        cli.run(&temp.0, &["commit", "-qm", "remote commit"])
            .unwrap();
        let remote_oid = tip(&cli, &temp, "HEAD");
        cli.run(
            &temp.0,
            &[
                "update-ref",
                "refs/remotes/origin/feature/remote",
                &oid_hex(&remote_oid),
            ],
        )
        .unwrap();
        cli.run(&temp.0, &["checkout", "-q", "main"]).unwrap();
        cli.run(&temp.0, &["branch", "-D", "tmp-remote"]).unwrap();

        // 1. Multi-target solo: local branch + remote branch omits main-only commit.
        let mut vis = HistoryVisibility::default();
        vis.toggle_solo(VisibilityTarget::LocalBranch("feature/local".into()));
        vis.toggle_solo(VisibilityTarget::RemoteBranch(
            "origin/feature/remote".into(),
        ));
        let soloed = load_history_with_visibility(&context, &cli, &vis).unwrap();
        let soloed_oids: Vec<[u8; 20]> = soloed.commits.iter().map(|c| c.oid).collect();
        assert!(soloed_oids.contains(&local_oid));
        assert!(soloed_oids.contains(&remote_oid));
        assert!(soloed_oids.contains(&base_oid));
        assert!(!soloed_oids.contains(&main_oid));

        // 2. Remote-wide solo: origin includes remote_oid and base_oid, excludes main & local.
        let remote_vis = HistoryVisibility::single_solo(VisibilityTarget::Remote("origin".into()));
        let remote_only = load_history_with_visibility(&context, &cli, &remote_vis).unwrap();
        let remote_oids: Vec<[u8; 20]> = remote_only.commits.iter().map(|c| c.oid).collect();
        assert!(remote_oids.contains(&remote_oid));
        assert!(!remote_oids.contains(&main_oid));
        assert!(!remote_oids.contains(&local_oid));

        // 3. Empty remote solo returns 0 commits without failing.
        let empty_vis = HistoryVisibility::single_solo(VisibilityTarget::Remote("upstream".into()));
        let empty_history = load_history_with_visibility(&context, &cli, &empty_vis).unwrap();
        assert!(empty_history.commits.is_empty());

        // 4. Hide currently checked out branch (`main`) and hide entire `origin` remote.
        let mut hide_vis = HistoryVisibility::default();
        hide_vis.toggle_hide(VisibilityTarget::LocalBranch("main".into()));
        hide_vis.toggle_hide(VisibilityTarget::Remote("origin".into()));
        let hidden = load_history_with_visibility(&context, &cli, &hide_vis).unwrap();
        let hidden_oids: Vec<[u8; 20]> = hidden.commits.iter().map(|c| c.oid).collect();
        assert!(hidden_oids.contains(&local_oid));
        assert!(!hidden_oids.contains(&main_oid));
        assert!(!hidden_oids.contains(&remote_oid));
    }

    #[test]
    fn stash_with_untracked_files_hides_internal_index_and_untracked_parents() {
        let (temp, context, cli) = initialized_repo("stash-normalize");
        let base_oid = tip(&cli, &temp, "HEAD");
        std::fs::write(temp.0.join("tracked.txt"), "modified\n").unwrap();
        std::fs::write(temp.0.join("untracked.txt"), "untracked\n").unwrap();
        cli.run(&temp.0, &["stash", "push", "-u", "-qm", "with untracked"])
            .unwrap();
        let stash_oid = tip(&cli, &temp, "refs/stash");

        let history = load_history(&context, &cli).unwrap();
        let stash = history
            .commits
            .iter()
            .find(|commit| commit.oid == stash_oid)
            .expect("stash commit is loaded");
        assert_eq!(stash.parents.as_slice(), &[base_oid]);
        assert!(!history.commits.iter().any(|commit| {
            commit.subject.starts_with("index on ")
                || commit.subject.starts_with("untracked files on ")
        }));
    }

    #[test]
    fn first_page_stays_marked_truncated_after_stripping_stash_helpers() {
        let (temp, context, cli) = initialized_repo("stash-truncated-page");
        for i in 0..4 {
            cli.run(
                &temp.0,
                &["commit", "--allow-empty", "-qm", &format!("commit {i}")],
            )
            .unwrap();
        }
        std::fs::write(temp.0.join("tracked.txt"), "modified\n").unwrap();
        std::fs::write(temp.0.join("untracked.txt"), "untracked\n").unwrap();
        cli.run(&temp.0, &["stash", "push", "-u", "-qm", "paged stash"])
            .unwrap();

        let limit = 4;
        let page = load_history_page(&context, &cli, limit).expect("load first page");
        assert!(
            page.commits.len() < limit,
            "stripping stash helpers shrinks visible count below raw limit ({} vs {limit})",
            page.commits.len()
        );
        assert!(
            page.truncated,
            "page hit raw limit so it must remain truncated"
        );
        assert!(!page.is_complete());

        let full = load_history(&context, &cli).expect("load full history");
        assert!(full.is_complete());
        assert!(full.commits.len() > page.commits.len());
    }

    #[test]
    fn loads_all_stashes_beyond_stash_zero_and_normalizes_their_helpers() {
        let (temp, context, cli) = initialized_repo("all-stashes");
        std::fs::write(temp.0.join("tracked.txt"), "base\n").unwrap();
        cli.run(&temp.0, &["add", "tracked.txt"]).unwrap();
        cli.run(&temp.0, &["commit", "-qm", "track base"]).unwrap();

        std::fs::write(temp.0.join("tracked.txt"), "first stash\n").unwrap();
        std::fs::write(temp.0.join("untracked-1.txt"), "u1\n").unwrap();
        cli.run(&temp.0, &["stash", "push", "-u", "-qm", "first stash"])
            .unwrap();

        std::fs::write(temp.0.join("tracked.txt"), "second stash\n").unwrap();
        cli.run(&temp.0, &["stash", "push", "-qm", "second stash"])
            .unwrap();

        std::fs::write(temp.0.join("tracked.txt"), "third stash\n").unwrap();
        cli.run(&temp.0, &["stash", "push", "-qm", "third stash"])
            .unwrap();

        let third_oid = tip(&cli, &temp, "stash@{0}");
        let second_oid = tip(&cli, &temp, "stash@{1}");
        let first_oid = tip(&cli, &temp, "stash@{2}");

        for history in [
            load_history_page(&context, &cli, 30).expect("load paged history"),
            load_history(&context, &cli).expect("load full history"),
        ] {
            for (expected_oid, expected_ref) in [
                (third_oid, "refs/stash"),
                (second_oid, "refs/stash@{1}"),
                (first_oid, "refs/stash@{2}"),
            ] {
                let commit = history
                    .commits
                    .iter()
                    .find(|commit| commit.oid == expected_oid)
                    .unwrap_or_else(|| panic!("missing stash {expected_ref}"));
                assert!(
                    commit
                        .refs
                        .iter()
                        .any(|reference| reference == expected_ref),
                    "expected ref {expected_ref} in {:?}",
                    commit.refs
                );
                assert_eq!(
                    commit.parents.len(),
                    1,
                    "stash {expected_ref} helpers should be stripped"
                );
            }
            assert!(!history.commits.iter().any(|commit| {
                commit.subject.starts_with("index on ")
                    || commit.subject.starts_with("untracked files on ")
            }));
        }
    }
}
