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
mod tests;
