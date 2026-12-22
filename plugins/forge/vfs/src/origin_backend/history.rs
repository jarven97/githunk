use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::rc::Rc;

use githunk_backend::BackendError;
use githunk_core::{
    CommitHistory, CommitInfo, HistoryLoadTimings, HistoryVisibility, VisibilityTarget, oid_hex,
    parse_oid,
};
use githunk_plugin_forge_api::{ForgeBranch, ForgeCommit, ForgeError};
use smallvec::SmallVec;

use super::diff::forge_commit_to_info;
use super::remotes::{CommitSource, VirtualRemote};
use super::{ForgeVirtualBackendService, map_forge_err, parse_sha_or_zero};

pub(super) const FORGE_HISTORY_PER_PAGE: u32 = 100;
pub(super) const FORGE_HISTORY_MAX_UNBOUNDED_LIMIT: usize = 500;
pub(super) const FORGE_MULTI_BRANCH_REST_MAX_BRANCHES: usize = 12;
const FORGE_MULTI_BRANCH_REST_PER_PAGE: u32 = 30;

#[derive(Clone, Default)]
pub(super) struct HistoryPageCacheEntry {
    pub(super) commits: Vec<ForgeCommit>,
    pub(super) seen_shas: HashSet<String>,
    pub(super) next_page: u32,
    pub(super) exhausted: bool,
}

#[derive(Clone, Default)]
pub(super) struct AllCommitsCacheEntry {
    pub(super) commits: Vec<ForgeCommit>,
    pub(super) seen_shas: HashSet<String>,
    pub(super) next_cursor: Option<String>,
    pub(super) fetched_initial: bool,
    pub(super) exhausted: bool,
    pub(super) unsupported: bool,
}

struct SoloRefTarget {
    remote_name: String,
    source: CommitSource,
    git_ref: String,
}

struct HiddenSets {
    origin_branches: HashSet<String>,
    remote_branches: HashSet<String>,
    remotes: HashSet<String>,
    tags: HashSet<String>,
}

impl ForgeVirtualBackendService {
    async fn fetch_single_ref_commits_up_to(
        &self,
        remote_name: &str,
        source: &CommitSource,
        git_ref: &str,
        target: usize,
        per_page: u32,
    ) -> Result<(Vec<ForgeCommit>, bool), BackendError> {
        let cache_key = format!("{remote_name}\0{git_ref}");
        loop {
            let (cached_len, next_page, exhausted) = {
                let mut pages = self.history_pages.borrow_mut();
                match pages.get(&cache_key) {
                    Some(entry) => (entry.commits.len(), entry.next_page.max(1), entry.exhausted),
                    None => (0, 1, false),
                }
            };
            if cached_len >= target || exhausted {
                break;
            }
            let batch = source
                .provider
                .list_commits(&source.repo, git_ref, next_page, per_page)
                .await
                .map_err(map_forge_err)?;
            let fetched_len = batch.len();
            let mut pages = self.history_pages.borrow_mut();
            let entry = pages.get_or_insert_mut(cache_key.clone(), HistoryPageCacheEntry::default);
            let mut added = 0usize;
            for commit in batch {
                if entry.commits.len() >= super::FORGE_MAX_HISTORY_COMMITS_PER_REF {
                    entry.exhausted = true;
                    break;
                }
                if entry.seen_shas.insert(commit.sha.clone()) {
                    entry.commits.push(commit);
                    added += 1;
                }
            }
            entry.next_page = next_page.saturating_add(1);
            if fetched_len < per_page as usize || added == 0 {
                entry.exhausted = true;
            }
        }

        let mut pages = self.history_pages.borrow_mut();
        match pages.get(&cache_key) {
            Some(entry) => Ok((entry.commits.clone(), entry.exhausted)),
            None => Ok((Vec::new(), true)),
        }
    }

    async fn try_fetch_all_commits_via_provider(
        &self,
        remote_name: &str,
        source: &CommitSource,
        target: usize,
    ) -> Result<Option<(Vec<ForgeCommit>, bool)>, BackendError> {
        let is_origin = remote_name == "origin";
        let unsupported = if is_origin {
            self.all_commits_cache.borrow().unsupported
        } else {
            self.remote_all_commits_cache
                .borrow_mut()
                .get(remote_name)
                .is_some_and(|c| c.unsupported)
        };
        if unsupported {
            return Ok(None);
        }

        loop {
            let (cached_len, fetched_initial, next_cursor, exhausted) = if is_origin {
                let cache = self.all_commits_cache.borrow();
                (
                    cache.commits.len(),
                    cache.fetched_initial,
                    cache.next_cursor.clone(),
                    cache.exhausted,
                )
            } else {
                let mut map = self.remote_all_commits_cache.borrow_mut();
                match map.get(remote_name) {
                    Some(cache) => (
                        cache.commits.len(),
                        cache.fetched_initial,
                        cache.next_cursor.clone(),
                        cache.exhausted,
                    ),
                    None => (0, false, None, false),
                }
            };
            if cached_len >= target || exhausted {
                break;
            }
            if fetched_initial && next_cursor.is_none() {
                if is_origin {
                    self.all_commits_cache.borrow_mut().exhausted = true;
                } else {
                    self.remote_all_commits_cache
                        .borrow_mut()
                        .get_or_insert_mut(remote_name.to_owned(), AllCommitsCacheEntry::default)
                        .exhausted = true;
                }
                break;
            }
            let cursor_ref = if fetched_initial {
                next_cursor.as_deref()
            } else {
                None
            };
            match source
                .provider
                .list_all_commits(&source.repo, cursor_ref, FORGE_HISTORY_PER_PAGE)
                .await
            {
                Ok(page) => {
                    let update_entry = |cache: &mut AllCommitsCacheEntry, cap: usize| {
                        cache.fetched_initial = true;
                        let mut added = 0usize;
                        for commit in page.commits {
                            if cache.commits.len() >= cap {
                                cache.exhausted = true;
                                break;
                            }
                            if cache.seen_shas.insert(commit.sha.clone()) {
                                cache.commits.push(commit);
                                added += 1;
                            }
                        }
                        cache.next_cursor = page.next_cursor;
                        if cache.next_cursor.is_none() || (fetched_initial && added == 0) {
                            cache.exhausted = true;
                        }
                    };
                    if is_origin {
                        update_entry(
                            &mut self.all_commits_cache.borrow_mut(),
                            super::FORGE_MAX_ALL_COMMITS,
                        );
                    } else {
                        let mut map = self.remote_all_commits_cache.borrow_mut();
                        update_entry(
                            map.get_or_insert_mut(
                                remote_name.to_owned(),
                                AllCommitsCacheEntry::default,
                            ),
                            super::FORGE_MAX_REMOTE_ALL_COMMITS_PER_REMOTE,
                        );
                    }
                }
                Err(ForgeError::Unsupported(_)) => {
                    if is_origin {
                        self.all_commits_cache.borrow_mut().unsupported = true;
                    } else {
                        self.remote_all_commits_cache
                            .borrow_mut()
                            .get_or_insert_mut(
                                remote_name.to_owned(),
                                AllCommitsCacheEntry::default,
                            )
                            .unsupported = true;
                    }
                    return Ok(None);
                }
                Err(err) => return Err(map_forge_err(err)),
            }
        }

        if is_origin {
            let cache = self.all_commits_cache.borrow();
            Ok(Some((cache.commits.clone(), cache.exhausted)))
        } else {
            let mut map = self.remote_all_commits_cache.borrow_mut();
            match map.get(remote_name) {
                Some(cache) => Ok(Some((cache.commits.clone(), cache.exhausted))),
                None => Ok(Some((Vec::new(), true))),
            }
        }
    }

    fn select_multi_branch_refs(
        &self,
        branches: &[ForgeBranch],
        base_branch: &str,
        hidden_branches: &HashSet<String>,
    ) -> Vec<String> {
        let mut ordered = Vec::new();
        let mut seen = HashSet::new();

        let mut push_branch = |name: &str| {
            if ordered.len() < FORGE_MULTI_BRANCH_REST_MAX_BRANCHES
                && !name.is_empty()
                && !hidden_branches.contains(name)
                && seen.insert(name.to_owned())
            {
                ordered.push(name.to_owned());
            }
        };

        if !base_branch.is_empty() && branches.iter().any(|b| b.name == base_branch) {
            push_branch(base_branch);
        }
        for preferred in ["main", "master"] {
            if branches.iter().any(|b| b.name == preferred) {
                push_branch(preferred);
            }
        }
        for branch in branches {
            push_branch(&branch.name);
        }
        ordered
    }

    fn resolve_solo_refs(
        &self,
        visibility: &HistoryVisibility,
        extra_remotes: &[VirtualRemote],
    ) -> Vec<SoloRefTarget> {
        let branches = self.branches_cache.borrow();
        let tags = self.tags_cache.borrow();
        let origin_source = self.primary_source();
        let mut refs = Vec::new();
        let mut seen = HashSet::new();

        let mut push_ref = |remote_name: &str, source: CommitSource, r: String| {
            let key = format!("{remote_name}\0{r}");
            if !r.is_empty() && seen.insert(key) {
                refs.push(SoloRefTarget {
                    remote_name: remote_name.to_owned(),
                    source,
                    git_ref: r,
                });
            }
        };

        for target in &visibility.solo {
            match target {
                VisibilityTarget::LocalBranch(name) => {
                    push_ref("origin", origin_source.clone(), name.clone());
                }
                VisibilityTarget::RemoteBranch(name) => {
                    if let Some((remote_name, branch_name)) = name.split_once('/') {
                        if remote_name == "origin" {
                            push_ref("origin", origin_source.clone(), branch_name.to_owned());
                        } else if let Some(remote) =
                            extra_remotes.iter().find(|r| r.name == remote_name)
                        {
                            let src = CommitSource {
                                provider: Rc::clone(&remote.provider),
                                repo: remote.repo.clone(),
                            };
                            push_ref(&remote.name, src, branch_name.to_owned());
                        }
                    } else {
                        push_ref("origin", origin_source.clone(), name.clone());
                    }
                }
                VisibilityTarget::Remote(name) => {
                    if name == "origin" {
                        for b in branches.iter().take(FORGE_MULTI_BRANCH_REST_MAX_BRANCHES) {
                            push_ref("origin", origin_source.clone(), b.name.clone());
                        }
                    } else if let Some(remote) = extra_remotes.iter().find(|r| r.name == *name) {
                        let src = CommitSource {
                            provider: Rc::clone(&remote.provider),
                            repo: remote.repo.clone(),
                        };
                        for b in remote
                            .branches
                            .iter()
                            .take(FORGE_MULTI_BRANCH_REST_MAX_BRANCHES)
                        {
                            push_ref(&remote.name, src.clone(), b.name.clone());
                        }
                    }
                }
                VisibilityTarget::Tag(tag_name) => {
                    let git_ref = tags
                        .iter()
                        .find(|t| t.name == *tag_name)
                        .map(|t| t.commit_sha.clone())
                        .unwrap_or_else(|| tag_name.clone());
                    push_ref("origin", origin_source.clone(), git_ref);
                }
            }
        }
        refs
    }

    #[allow(clippy::too_many_arguments)]
    async fn fetch_remote_commits_for_history(
        &self,
        remote_name: &str,
        source: &CommitSource,
        branches: &[ForgeBranch],
        base_branch: &str,
        base_sha: &str,
        head_override: Option<[u8; 20]>,
        hidden_branch_names: &HashSet<String>,
        target: usize,
    ) -> Result<(Vec<ForgeCommit>, bool), BackendError> {
        if let Some((all_commits, exhausted)) = self
            .try_fetch_all_commits_via_provider(remote_name, source, target)
            .await?
        {
            return Ok((all_commits, exhausted));
        }

        let selected_branches =
            self.select_multi_branch_refs(branches, base_branch, hidden_branch_names);
        if selected_branches.len() <= 1 {
            let git_ref = if let Some(single) = selected_branches.first() {
                if remote_name == "origin" && single == base_branch {
                    head_override
                        .map(|oid| oid_hex(&oid))
                        .filter(|hex| !hex.is_empty())
                        .or_else(|| (!base_sha.is_empty()).then_some(base_sha.to_owned()))
                        .unwrap_or_else(|| single.clone())
                } else {
                    single.clone()
                }
            } else if !hidden_branch_names.is_empty() && !branches.is_empty() {
                return Ok((Vec::new(), true));
            } else if remote_name == "origin" {
                head_override
                    .map(|oid| oid_hex(&oid))
                    .filter(|hex| !hex.is_empty())
                    .or_else(|| (!base_sha.is_empty()).then_some(base_sha.to_owned()))
                    .unwrap_or_else(|| base_branch.to_owned())
            } else {
                return Ok((Vec::new(), true));
            };
            return self
                .fetch_single_ref_commits_up_to(
                    remote_name,
                    source,
                    &git_ref,
                    target,
                    FORGE_HISTORY_PER_PAGE,
                )
                .await;
        }

        let per_branch_target = ((target / selected_branches.len()) + 20)
            .min(target)
            .max(20);
        let mut merged = Vec::new();
        let mut seen = HashSet::new();
        let mut exhausted = true;
        for branch_name in &selected_branches {
            let (batch, ref_exhausted) = self
                .fetch_single_ref_commits_up_to(
                    remote_name,
                    source,
                    branch_name,
                    per_branch_target,
                    FORGE_MULTI_BRANCH_REST_PER_PAGE,
                )
                .await?;
            if !ref_exhausted {
                exhausted = false;
            }
            for c in batch {
                if seen.insert(c.sha.clone()) {
                    merged.push(c);
                }
            }
        }
        Ok((merged, exhausted))
    }

    pub(super) async fn load_history_inner(
        &self,
        head_override: Option<[u8; 20]>,
        limit: usize,
        visibility: &HistoryVisibility,
    ) -> Result<CommitHistory, BackendError> {
        let (base_branch, base_sha) = {
            let overlay = self.overlay.borrow();
            (overlay.base_branch.clone(), overlay.base_commit_sha.clone())
        };
        let branches = self.branches_cache.borrow().clone();
        let tags = self.tags_cache.borrow().clone();
        let extra_remotes = self.extra_remotes.borrow().clone();
        let target = limit.max(1);

        let hidden = collect_hidden_sets(visibility, &branches);
        let origin_source = self.primary_source();

        let (raw_commits, all_exhausted) = if !visibility.solo.is_empty() {
            let solo_refs = self.resolve_solo_refs(visibility, &extra_remotes);
            if solo_refs.is_empty() {
                (Vec::new(), true)
            } else {
                let per_ref_target = if solo_refs.len() == 1 {
                    target
                } else {
                    ((target / solo_refs.len()) + 20).min(target).max(20)
                };
                let per_page = if solo_refs.len() == 1 {
                    FORGE_HISTORY_PER_PAGE
                } else {
                    FORGE_MULTI_BRANCH_REST_PER_PAGE
                };
                let mut merged = Vec::new();
                let mut seen = HashSet::new();
                let mut exhausted = true;
                for solo_target in solo_refs {
                    let (batch, ref_exhausted) = self
                        .fetch_single_ref_commits_up_to(
                            &solo_target.remote_name,
                            &solo_target.source,
                            &solo_target.git_ref,
                            per_ref_target,
                            per_page,
                        )
                        .await?;
                    if !ref_exhausted {
                        exhausted = false;
                    }
                    for c in batch {
                        let oid = parse_sha_or_zero(&c.sha);
                        self.record_commit_source(oid, &solo_target.source);
                        if seen.insert(c.sha.clone()) {
                            merged.push(c);
                        }
                    }
                }
                (merged, exhausted)
            }
        } else {
            let mut merged = Vec::new();
            let mut seen = HashSet::new();
            let mut exhausted = true;

            if !hidden.remotes.contains("origin") {
                let (origin_commits, origin_exhausted) = self
                    .fetch_remote_commits_for_history(
                        "origin",
                        &origin_source,
                        &branches,
                        &base_branch,
                        &base_sha,
                        head_override,
                        &hidden.origin_branches,
                        target,
                    )
                    .await?;
                if !origin_exhausted {
                    exhausted = false;
                }
                for c in origin_commits {
                    let oid = parse_sha_or_zero(&c.sha);
                    self.record_commit_source(oid, &origin_source);
                    if seen.insert(c.sha.clone()) {
                        merged.push(c);
                    }
                }
            }

            for remote in &extra_remotes {
                if hidden.remotes.contains(&remote.name) {
                    continue;
                }
                let hidden_for_remote: HashSet<String> = remote
                    .branches
                    .iter()
                    .filter(|b| {
                        hidden
                            .remote_branches
                            .contains(&format!("{}/{}", remote.name, b.name))
                    })
                    .map(|b| b.name.clone())
                    .collect();
                let remote_source = CommitSource {
                    provider: Rc::clone(&remote.provider),
                    repo: remote.repo.clone(),
                };
                let (remote_commits, remote_exhausted) = self
                    .fetch_remote_commits_for_history(
                        &remote.name,
                        &remote_source,
                        &remote.branches,
                        "",
                        "",
                        None,
                        &hidden_for_remote,
                        target,
                    )
                    .await?;
                if !remote_exhausted {
                    exhausted = false;
                }
                for c in remote_commits {
                    let oid = parse_sha_or_zero(&c.sha);
                    self.record_commit_source(oid, &remote_source);
                    if seen.insert(c.sha.clone()) {
                        merged.push(c);
                    }
                }
            }

            (merged, exhausted)
        };

        let mut refs_by_oid: HashMap<[u8; 20], Vec<String>> = HashMap::new();
        for branch in &branches {
            if hidden.origin_branches.contains(&branch.name) {
                continue;
            }
            if let Some(oid) = parse_oid(&branch.commit_sha) {
                let entry = refs_by_oid.entry(oid).or_default();
                if branch.name == base_branch {
                    entry.push(format!("HEAD -> {}", branch.name));
                } else {
                    entry.push(branch.name.clone());
                }
                entry.push(format!("origin/{}", branch.name));
            }
        }
        for remote in &extra_remotes {
            if hidden.remotes.contains(&remote.name) {
                continue;
            }
            for branch in &remote.branches {
                let full_name = format!("{}/{}", remote.name, branch.name);
                if hidden.remote_branches.contains(&full_name) {
                    continue;
                }
                if let Some(oid) = parse_oid(&branch.commit_sha) {
                    refs_by_oid.entry(oid).or_default().push(full_name);
                }
            }
        }
        for tag in &tags {
            if hidden.tags.contains(&tag.name) {
                continue;
            }
            if let Some(oid) = parse_oid(&tag.commit_sha) {
                refs_by_oid
                    .entry(oid)
                    .or_default()
                    .push(format!("tag: {}", tag.name));
            }
        }

        let mut parents_map = self.commit_parents.borrow_mut();
        let mut mapped: Vec<CommitInfo> = raw_commits
            .iter()
            .map(|commit| {
                let oid = parse_sha_or_zero(&commit.sha);
                let parents: SmallVec<[[u8; 20]; 1]> =
                    commit.parents.iter().filter_map(|p| parse_oid(p)).collect();
                parents_map.put(oid, parents.to_vec());
                forge_commit_to_info(commit, oid, parents, refs_by_oid.remove(&oid))
            })
            .collect();
        drop(parents_map);

        if !visibility.hidden.is_empty() && visibility.solo.is_empty() {
            let visible_tips = collect_visible_tip_oids(&branches, &extra_remotes, &tags, &hidden);
            mapped = filter_commits_reachable_from_tips(mapped, &visible_tips);
        }

        let sorted = sort_commits_topologically(mapped);
        let total_available = sorted.len();
        let take_len = target.min(total_available);
        let page_commits = sorted.into_iter().take(take_len).collect::<Vec<_>>();

        let head = head_override
            .or_else(|| parse_oid(&base_sha))
            .or_else(|| page_commits.first().map(|c| c.oid));

        Ok(CommitHistory {
            head,
            truncated: !all_exhausted || total_available > page_commits.len(),
            commits: page_commits,
            timings: HistoryLoadTimings::default(),
        })
    }
}

fn collect_hidden_sets(visibility: &HistoryVisibility, branches: &[ForgeBranch]) -> HiddenSets {
    let mut origin_branches = HashSet::new();
    let mut remote_branches = HashSet::new();
    let mut remotes = HashSet::new();
    let mut tags = HashSet::new();
    for target in &visibility.hidden {
        match target {
            VisibilityTarget::LocalBranch(name) => {
                origin_branches.insert(name.clone());
            }
            VisibilityTarget::RemoteBranch(name) => {
                remote_branches.insert(name.clone());
                if let Some(stripped) = name.strip_prefix("origin/") {
                    origin_branches.insert(stripped.to_owned());
                } else if !name.contains('/') {
                    origin_branches.insert(name.clone());
                }
            }
            VisibilityTarget::Remote(name) => {
                remotes.insert(name.clone());
                if name == "origin" {
                    for b in branches {
                        origin_branches.insert(b.name.clone());
                    }
                }
            }
            VisibilityTarget::Tag(name) => {
                tags.insert(name.clone());
            }
        }
    }
    HiddenSets {
        origin_branches,
        remote_branches,
        remotes,
        tags,
    }
}

fn collect_visible_tip_oids(
    branches: &[ForgeBranch],
    extra_remotes: &[VirtualRemote],
    tags: &[githunk_plugin_forge_api::ForgeTag],
    hidden: &HiddenSets,
) -> Vec<[u8; 20]> {
    let mut tips = Vec::new();
    for b in branches {
        if !hidden.origin_branches.contains(&b.name)
            && let Some(oid) = parse_oid(&b.commit_sha)
        {
            tips.push(oid);
        }
    }
    for remote in extra_remotes {
        if hidden.remotes.contains(&remote.name) {
            continue;
        }
        for b in &remote.branches {
            let full = format!("{}/{}", remote.name, b.name);
            if !hidden.remote_branches.contains(&full)
                && let Some(oid) = parse_oid(&b.commit_sha)
            {
                tips.push(oid);
            }
        }
    }
    for t in tags {
        if !hidden.tags.contains(&t.name)
            && let Some(oid) = parse_oid(&t.commit_sha)
        {
            tips.push(oid);
        }
    }
    tips
}

fn filter_commits_reachable_from_tips(
    commits: Vec<CommitInfo>,
    visible_tips: &[[u8; 20]],
) -> Vec<CommitInfo> {
    if visible_tips.is_empty() {
        return Vec::new();
    }
    let by_oid: HashMap<[u8; 20], usize> = commits
        .iter()
        .enumerate()
        .map(|(idx, c)| (c.oid, idx))
        .collect();
    let mut reachable = HashSet::new();
    let mut queue = VecDeque::new();
    for &tip in visible_tips {
        if by_oid.contains_key(&tip) && reachable.insert(tip) {
            queue.push_back(tip);
        }
    }
    while let Some(oid) = queue.pop_front() {
        if let Some(&idx) = by_oid.get(&oid) {
            for &parent in &commits[idx].parents {
                if by_oid.contains_key(&parent) && reachable.insert(parent) {
                    queue.push_back(parent);
                }
            }
        }
    }
    commits
        .into_iter()
        .filter(|c| reachable.contains(&c.oid))
        .collect()
}

/// Topologically sorts commits (children always before parents) using Kahn's
/// algorithm, breaking ties by newest timestamp first and then input order.
pub(super) fn sort_commits_topologically(commits: Vec<CommitInfo>) -> Vec<CommitInfo> {
    let n = commits.len();
    if n <= 1 {
        return commits;
    }

    let mut oid_to_idx: HashMap<[u8; 20], usize> = HashMap::with_capacity(n);
    for (idx, commit) in commits.iter().enumerate() {
        oid_to_idx.entry(commit.oid).or_insert(idx);
    }

    let mut in_degree = vec![0usize; n];
    let mut parent_indices: Vec<Vec<usize>> = Vec::with_capacity(n);
    for commit in &commits {
        let mut parents = Vec::new();
        for parent_oid in &commit.parents {
            if let Some(&p_idx) = oid_to_idx.get(parent_oid)
                && !parents.contains(&p_idx)
            {
                parents.push(p_idx);
                in_degree[p_idx] += 1;
            }
        }
        parent_indices.push(parents);
    }

    let mut heap = BinaryHeap::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            heap.push((commits[idx].authored_at.clone(), Reverse(idx)));
        }
    }

    let mut order = Vec::with_capacity(n);
    let mut visited = vec![false; n];
    while let Some((_, Reverse(idx))) = heap.pop() {
        if visited[idx] {
            continue;
        }
        visited[idx] = true;
        order.push(idx);
        for &p_idx in &parent_indices[idx] {
            in_degree[p_idx] = in_degree[p_idx].saturating_sub(1);
            if in_degree[p_idx] == 0 && !visited[p_idx] {
                heap.push((commits[p_idx].authored_at.clone(), Reverse(p_idx)));
            }
        }
    }

    if order.len() < n {
        let mut remaining: Vec<usize> = (0..n).filter(|&i| !visited[i]).collect();
        remaining.sort_by(|&a, &b| {
            commits[b]
                .authored_at
                .cmp(&commits[a].authored_at)
                .then_with(|| a.cmp(&b))
        });
        order.extend(remaining);
    }

    let mut slots: Vec<Option<CommitInfo>> = commits.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|idx| slots[idx].take())
        .collect()
}
