use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, SecondsFormat};
use gix::bstr::ByteSlice;
use gix::revision::walk::Sorting;
use gix::traverse::commit::simple::CommitTimeOrder;
use smallvec::SmallVec;

use super::parser::{
    attach_stash_refs, intern_author, normalize_stash_commits, push_subject_to_arena,
    seal_subject_chunk, topologically_order,
};
use super::{
    CommitHistory, CommitInfo, CommitRefs, CompactAuthor, CompactBody, CompactTimestamp,
    HistoryError, HistoryVisibility, VisibilityTarget, load_stash_reflog_entries,
};
use crate::context::RepoContext;

fn oid_to_bytes20(id: &gix::oid) -> Option<[u8; 20]> {
    id.as_bytes().try_into().ok()
}

fn format_iso8601(seconds: i64, offset_seconds: i32) -> CompactTimestamp {
    let Some(offset) = FixedOffset::east_opt(offset_seconds) else {
        return CompactTimestamp::default();
    };
    let Some(utc) = DateTime::from_timestamp(seconds, 0) else {
        return CompactTimestamp::default();
    };
    let formatted = utc
        .with_timezone(&offset)
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    CompactTimestamp::from(formatted.as_str())
}

fn is_commit_object(repo: &gix::Repository, id: gix::ObjectId) -> bool {
    repo.find_header(id)
        .is_ok_and(|header| header.kind() == gix::object::Kind::Commit)
}

fn peel_ref_to_commit_id(
    repo: &gix::Repository,
    reference: &gix::Reference<'_>,
    is_tag: bool,
) -> Option<gix::ObjectId> {
    let mut id = if is_tag {
        reference.inner().peeled.or_else(|| {
            let mut cloned = reference.clone();
            cloned.peel_to_id().ok().map(|id| id.detach())
        })?
    } else {
        match reference.target() {
            gix::refs::TargetRef::Object(id) => id.to_owned(),
            gix::refs::TargetRef::Symbolic(_) => {
                let mut cloned = reference.clone();
                cloned.peel_to_id().ok()?.detach()
            }
        }
    };
    // Any ref under `refs/` (not just tags) can point to a tree, blob, or
    // nested tag object (for example the empty tree 4b825dc6...). Verify and
    // peel to a commit object before passing it to `rev_walk`.
    let header = repo.find_header(id).ok()?;
    match header.kind() {
        gix::object::Kind::Commit => Some(id),
        gix::object::Kind::Tag => {
            let mut cloned = reference.clone();
            id = cloned.peel_to_id().ok()?.detach();
            is_commit_object(repo, id).then_some(id)
        }
        _ => None,
    }
}

fn is_ref_hidden(ref_name: &str, hidden: &[VisibilityTarget]) -> bool {
    hidden
        .iter()
        .any(|target| target.matches_ref_name(ref_name))
}

fn is_ref_soloed(ref_name: &str, solo: &[VisibilityTarget]) -> bool {
    solo.iter().any(|target| target.matches_ref_name(ref_name))
}

fn push_decoration(
    decorations: &mut HashMap<[u8; 20], Vec<(u8, String)>>,
    oid: [u8; 20],
    rank: u8,
    label: String,
) {
    let entry = decorations.entry(oid).or_default();
    if !entry.iter().any(|(_, existing)| existing == &label) {
        entry.push((rank, label));
    }
}

type DecorationMap = HashMap<[u8; 20], Vec<String>>;

fn finalize_decorations(decorations: HashMap<[u8; 20], Vec<(u8, String)>>) -> DecorationMap {
    decorations
        .into_iter()
        .map(|(oid, mut items)| {
            items.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let labels = items.into_iter().map(|(_, label)| label).collect();
            (oid, labels)
        })
        .collect()
}

fn collect_refs_and_tips(
    repo: &gix::Repository,
    head: [u8; 20],
    visibility: &HistoryVisibility,
    local_branches_only: bool,
    stash_entries: &[(String, [u8; 20], String)],
) -> Result<(Vec<gix::ObjectId>, DecorationMap), HistoryError> {
    let mut tips: Vec<gix::ObjectId> = Vec::new();
    let mut seen_tips: HashSet<gix::ObjectId> = HashSet::new();
    let mut push_tip = |id: gix::ObjectId| {
        if seen_tips.insert(id) {
            tips.push(id);
        }
    };

    let mut decorations: HashMap<[u8; 20], Vec<(u8, String)>> = HashMap::new();

    let attached_branch = repo.head_name().ok().flatten().and_then(|name| {
        name.as_bstr()
            .strip_prefix(b"refs/heads/")
            .map(|branch| branch.to_str_lossy().into_owned())
    });

    if let Some(ref branch) = attached_branch {
        push_decoration(&mut decorations, head, 0, format!("HEAD -> {branch}"));
    } else {
        push_decoration(&mut decorations, head, 0, "HEAD".to_owned());
    }

    let head_hidden = attached_branch.as_ref().is_some_and(|branch| {
        visibility
            .hidden
            .contains(&VisibilityTarget::LocalBranch(branch.clone()))
    });

    if visibility.solo.is_empty() && !head_hidden {
        let head_id = gix::ObjectId::from(head);
        if is_commit_object(repo, head_id) {
            push_tip(head_id);
        }
    }

    let refs = repo.references()?;

    if local_branches_only {
        for reference in refs.prefixed("refs/heads/")? {
            let Ok(reference) = reference else {
                continue;
            };
            let Some(full_name) = reference.name().as_bstr().to_str().ok() else {
                continue;
            };
            let Some(branch) = full_name.strip_prefix("refs/heads/") else {
                continue;
            };
            if branch.is_empty() {
                continue;
            }
            let Some(id) = peel_ref_to_commit_id(repo, &reference, false) else {
                continue;
            };
            if let Some(oid) = oid_to_bytes20(&id)
                && attached_branch.as_deref() != Some(branch)
            {
                push_decoration(&mut decorations, oid, 1, branch.to_owned());
            }
            push_tip(id);
        }
    } else {
        for reference in refs.all()? {
            let Ok(reference) = reference else {
                continue;
            };
            let Some(full_name) = reference.name().as_bstr().to_str().ok() else {
                continue;
            };

            let (rank, label, is_tag, is_remote_head) =
                if let Some(branch) = full_name.strip_prefix("refs/heads/") {
                    if branch.is_empty() {
                        continue;
                    }
                    let label = if attached_branch.as_deref() == Some(branch) {
                        None
                    } else {
                        Some(branch.to_owned())
                    };
                    (1u8, label, false, false)
                } else if let Some(remote_branch) = full_name.strip_prefix("refs/remotes/") {
                    if remote_branch.is_empty() {
                        continue;
                    }
                    let is_head = remote_branch.ends_with("/HEAD");
                    (
                        2u8,
                        (!is_head).then(|| remote_branch.to_owned()),
                        false,
                        is_head,
                    )
                } else if let Some(tag) = full_name.strip_prefix("refs/tags/") {
                    if tag.is_empty() {
                        continue;
                    }
                    (3u8, Some(format!("tag: {tag}")), true, false)
                } else if full_name == "refs/stash" {
                    (4u8, Some("refs/stash".to_owned()), false, false)
                } else {
                    let short = full_name.strip_prefix("refs/").unwrap_or(full_name);
                    (4u8, Some(short.to_owned()), false, false)
                };

            let Some(id) = peel_ref_to_commit_id(repo, &reference, is_tag) else {
                continue;
            };
            if let (Some(oid), Some(label)) = (oid_to_bytes20(&id), label) {
                push_decoration(&mut decorations, oid, rank, label);
            }

            if is_remote_head {
                continue;
            }

            let include_as_tip = if !visibility.solo.is_empty() {
                !is_ref_hidden(full_name, &visibility.hidden)
                    && is_ref_soloed(full_name, &visibility.solo)
            } else if !visibility.hidden.is_empty() {
                !is_ref_hidden(full_name, &visibility.hidden)
            } else {
                true
            };

            if include_as_tip {
                push_tip(id);
            }
        }
    }

    for (_, stash_oid, _) in stash_entries {
        let id = gix::ObjectId::from(*stash_oid);
        if is_commit_object(repo, id) {
            push_tip(id);
        }
    }

    // Sort tips deterministically so paged and full walks always start from
    // the exact same priority queue order on equal commit timestamps.
    tips.sort_unstable();

    Ok((tips, finalize_decorations(decorations)))
}

fn walk_commits_gix(
    repo: &gix::Repository,
    tips: Vec<gix::ObjectId>,
    limit: Option<usize>,
    decorations: &DecorationMap,
) -> Result<(Vec<CommitInfo>, bool), HistoryError> {
    if tips.is_empty() {
        return Ok((Vec::new(), false));
    }

    let walk = repo
        .rev_walk(tips)
        .sorting(Sorting::ByCommitTime(CommitTimeOrder::NewestFirst))
        .all()?;

    let mut commits = Vec::with_capacity(limit.unwrap_or(256).min(4096));
    let mut authors: HashMap<u64, SmallVec<[CompactAuthor; 1]>> = HashMap::new();
    let mut subject_buf = String::new();
    let mut subject_chunk_start = 0usize;

    for info in walk {
        if let Some(max) = limit
            && commits.len() >= max
        {
            break;
        }
        let info = info?;
        let Some(oid) = oid_to_bytes20(&info.id()) else {
            continue;
        };
        let commit = info.object()?;
        let commit_ref = commit.decode()?;

        let mut parents: SmallVec<[[u8; 20]; 1]> = SmallVec::new();
        for parent_id in commit_ref.parents() {
            if let Some(parent_bytes) = oid_to_bytes20(&parent_id) {
                parents.push(parent_bytes);
            }
        }

        let (author, authored_at) = match commit_ref.author() {
            Ok(sig) => {
                let name = sig.name.to_str_lossy();
                let email = sig.email.to_str_lossy();
                let author = intern_author(&mut authors, &name, &email);
                let authored_at = match sig.time() {
                    Ok(time) => format_iso8601(time.seconds, time.offset),
                    Err(_) => CompactTimestamp::default(),
                };
                (author, authored_at)
            }
            Err(_) => (CompactAuthor::empty(), CompactTimestamp::default()),
        };

        let summary = commit_ref.message_summary();
        let summary_str = summary.to_str_lossy();
        let subject = push_subject_to_arena(
            &mut commits,
            &mut subject_chunk_start,
            &mut subject_buf,
            &summary_str,
        );

        let refs = decorations
            .get(&oid)
            .cloned()
            .map(CommitRefs::from)
            .unwrap_or_default();

        commits.push(CommitInfo {
            oid,
            parents,
            author,
            authored_at,
            subject,
            body: CompactBody::default(),
            refs,
        });
    }

    seal_subject_chunk(&mut commits, subject_chunk_start, &mut subject_buf);
    let truncated = limit.is_some_and(|max| commits.len() >= max);
    Ok((commits, truncated))
}

pub(super) fn load_history_limited_gix(
    context: &RepoContext,
    known_head: Option<[u8; 20]>,
    limit: Option<usize>,
    visibility: &HistoryVisibility,
    local_branches_only: bool,
) -> Result<CommitHistory, HistoryError> {
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let head = match known_head {
        Some(head) => head,
        None => match repo
            .head_id()
            .ok()
            .and_then(|id| oid_to_bytes20(&id.detach()))
        {
            Some(head) => head,
            None => return Ok(CommitHistory::default()),
        },
    };

    let stash_entries = if visibility.solo.is_empty() {
        load_stash_reflog_entries(context)
    } else {
        Vec::new()
    };

    let (tips, decorations) =
        collect_refs_and_tips(&repo, head, visibility, local_branches_only, &stash_entries)?;
    let (mut raw_commits, truncated) = walk_commits_gix(&repo, tips, limit, &decorations)?;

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

pub(super) fn load_history_single_ref_gix(
    context: &RepoContext,
    limit: Option<usize>,
    reference: &str,
) -> Result<CommitHistory, HistoryError> {
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let Some(head) = repo
        .head_id()
        .ok()
        .and_then(|id| oid_to_bytes20(&id.detach()))
    else {
        return Ok(CommitHistory::default());
    };

    let spec = repo.rev_parse_single(reference)?;
    let commit = spec.object()?.peel_to_commit()?;
    let target_id = commit.id;

    let empty = HistoryVisibility::default();
    let (_, decorations) = collect_refs_and_tips(&repo, head, &empty, false, &[])?;
    let (raw_commits, truncated) = walk_commits_gix(&repo, vec![target_id], limit, &decorations)?;

    let commits = normalize_stash_commits(raw_commits, Some(head));
    let mut ordered = topologically_order(commits);
    ordered.shrink_to_fit();

    Ok(CommitHistory {
        head: Some(head),
        commits: ordered,
        truncated,
    })
}
