use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use smallvec::SmallVec;

use super::{CommitInfo, CompactAuthor, CompactSubject};
#[cfg(test)]
use super::{CommitRefs, CompactBody, CompactTimestamp};
use crate::error::HistoryError;
use crate::status::{ChangeKind, FileChange};

pub(super) fn attach_stash_refs(
    commits: &mut [CommitInfo],
    stash_entries: &[(String, [u8; 20], String)],
) {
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

pub(super) fn is_stash_helper_ref(reference: &str) -> bool {
    reference.starts_with("ugit-stash/") || reference.starts_with("refs/ugit-stash/")
}

pub(super) fn is_stash_commit_info(commit: &CommitInfo) -> bool {
    commit
        .refs
        .iter()
        .any(|r| r == "refs/stash" || r.starts_with("stash@{") || r.starts_with("refs/stash@{"))
}

/// Strips synthetic index/untracked helper parent commits created by `git stash`
/// so stash entries branch cleanly off their real base commit without rendering
/// extra parallel loops for Git's internal `index on …` / `untracked files on …` trees.
pub(super) fn normalize_stash_commits(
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
#[cfg(test)]
#[derive(Default)]
pub(super) struct HistoryParser {
    pending: Vec<u8>,
    commits: Vec<CommitInfo>,
    authors: HashMap<u64, SmallVec<[CompactAuthor; 1]>>,
    subject_buf: String,
    subject_chunk_start: usize,
    error: Option<HistoryError>,
}

pub(super) fn intern_author(
    authors: &mut HashMap<u64, SmallVec<[CompactAuthor; 1]>>,
    name: &str,
    email: &str,
) -> CompactAuthor {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    email.hash(&mut hasher);
    let key = hasher.finish();
    let bucket = authors.entry(key).or_default();
    if let Some(existing) = bucket
        .iter()
        .find(|author| author.name() == name && author.email() == email)
    {
        return existing.clone();
    }
    let interned = CompactAuthor::new(name, email);
    bucket.push(interned.clone());
    interned
}

pub(super) fn seal_subject_chunk(
    commits: &mut [CommitInfo],
    chunk_start: usize,
    subject_buf: &mut String,
) {
    if chunk_start >= commits.len() || subject_buf.is_empty() {
        subject_buf.clear();
        return;
    }
    let mut buf = std::mem::take(subject_buf);
    buf.shrink_to_fit();
    let arena = Arc::new(buf);
    for commit in &mut commits[chunk_start..] {
        if commit.subject.has_slice() {
            commit.subject.set_arena(Arc::clone(&arena));
        }
    }
}

pub(super) fn push_subject_to_arena(
    commits: &mut [CommitInfo],
    chunk_start: &mut usize,
    subject_buf: &mut String,
    subject: &str,
) -> CompactSubject {
    if subject.is_empty() {
        return CompactSubject::default();
    }
    if subject_buf.len().saturating_add(subject.len()) > u32::MAX as usize {
        if subject.len() > u32::MAX as usize {
            return CompactSubject::from(subject);
        }
        seal_subject_chunk(commits, *chunk_start, subject_buf);
        *chunk_start = commits.len();
    }
    let start = subject_buf.len() as u32;
    subject_buf.push_str(subject);
    CompactSubject::from_arena(CompactSubject::empty_arena(), start, subject.len() as u32)
}

#[cfg(test)]
impl HistoryParser {
    pub(super) fn push(&mut self, chunk: &[u8]) {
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
                    let authors = &mut self.authors;
                    let commits = &mut self.commits;
                    let chunk_start = &mut self.subject_chunk_start;
                    let subject_buf = &mut self.subject_buf;
                    parse_commit_with_interner(
                        &text,
                        &mut |name, email| intern_author(authors, name, email),
                        &mut |value| {
                            push_subject_to_arena(commits, chunk_start, subject_buf, value)
                        },
                    )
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
        if start >= pending.len() {
            pending.clear();
        } else if start > 0 {
            pending.drain(..start);
        }
        self.pending = pending;
    }

    pub(super) fn finish(mut self) -> Result<Vec<CommitInfo>, HistoryError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        // A trailing record without its separator still counts.
        let pending = std::mem::take(&mut self.pending);
        let text = String::from_utf8_lossy(&pending);
        if !text.trim().is_empty() {
            let authors = &mut self.authors;
            let commits = &mut self.commits;
            let chunk_start = &mut self.subject_chunk_start;
            let subject_buf = &mut self.subject_buf;
            let commit = parse_commit_with_interner(
                &text,
                &mut |name, email| intern_author(authors, name, email),
                &mut |value| push_subject_to_arena(commits, chunk_start, subject_buf, value),
            )?;
            self.commits.push(commit);
        }
        seal_subject_chunk(
            &mut self.commits,
            self.subject_chunk_start,
            &mut self.subject_buf,
        );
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
pub(super) fn topologically_order(commits: Vec<CommitInfo>) -> Vec<CommitInfo> {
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
pub(super) fn parse_commit(record: &str) -> Result<CommitInfo, HistoryError> {
    parse_commit_with_interner(
        record,
        &mut |name, email| CompactAuthor::new(name, email),
        &mut |value| CompactSubject::from(value),
    )
}

#[cfg(test)]
pub(super) fn parse_commit_with_interner(
    record: &str,
    intern: &mut impl FnMut(&str, &str) -> CompactAuthor,
    push_subject: &mut impl FnMut(&str) -> CompactSubject,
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
    let author_name = fields.next().ok_or(HistoryError::InvalidRecord)?;
    let author_email = fields.next().ok_or(HistoryError::InvalidRecord)?;
    let author = intern(author_name, author_email);
    let authored_at = CompactTimestamp::from(fields.next().ok_or(HistoryError::InvalidRecord)?);
    let subject = push_subject(fields.next().ok_or(HistoryError::InvalidRecord)?);
    let seventh = fields.next().ok_or(HistoryError::InvalidRecord)?;
    let (body, refs_raw) = match fields.next() {
        Some(eighth) => {
            if fields.next().is_some() {
                return Err(HistoryError::InvalidRecord);
            }
            (CompactBody::from(seventh.trim_end()), eighth)
        }
        None => (CompactBody::default(), seventh),
    };
    let refs = refs_raw
        .split(", ")
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<CommitRefs>();
    Ok(CommitInfo {
        oid,
        parents,
        author,
        authored_at,
        subject,
        body,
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

pub(crate) fn parse_oid(value: &str) -> Option<[u8; 20]> {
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
