use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{
    ChangeKind, CommitInfo, CommitRefs, CompactAuthor, CompactBody, CompactSubject,
    CompactTimestamp, FileChange, FileDiff,
};
use githunk_core::{DiffRow, LineKind};
use githunk_plugin_forge_api::{ForgeCommit, ForgeCompareFile};
use smallvec::SmallVec;

use crate::VirtualFileChange;

pub(super) fn virtual_change_to_kind(change: &VirtualFileChange) -> ChangeKind {
    match change {
        VirtualFileChange::Create { .. } => ChangeKind::Added,
        VirtualFileChange::Modify { .. } => ChangeKind::Modified,
        VirtualFileChange::Delete { .. } => ChangeKind::Deleted,
    }
}

pub(super) fn forge_commit_to_info(
    commit: &ForgeCommit,
    oid: [u8; 20],
    parents: SmallVec<[[u8; 20]; 1]>,
    refs: Option<Vec<String>>,
) -> CommitInfo {
    let mut lines = commit.message.lines();
    let subject = lines.next().unwrap_or("").trim().to_owned();
    let body = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    CommitInfo {
        oid,
        parents,
        author: CompactAuthor::new(commit.author_name.as_str(), commit.author_email.as_str()),
        authored_at: CompactTimestamp::from(commit.timestamp.as_str()),
        subject: CompactSubject::from(subject),
        body: CompactBody::from(body),
        refs: CommitRefs::from(refs.unwrap_or_default()),
    }
}

pub(super) fn compare_file_to_change(file: &ForgeCompareFile) -> FileChange {
    let kind = match file.status.as_str() {
        "added" | "new" => ChangeKind::Added,
        "removed" | "deleted" => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    FileChange {
        path: PathBuf::from(&file.path),
        old_path: file.previous_path.as_ref().map(PathBuf::from),
        staged: Some(kind),
        unstaged: None,
    }
}

pub(super) fn normalize_unified_patch(
    path: &Path,
    old_path: Option<&Path>,
    status: Option<&str>,
    patch: &str,
) -> String {
    if patch.trim().is_empty() {
        return String::new();
    }
    let trimmed = patch.trim_start_matches('\u{feff}');
    if trimmed.starts_with("diff --git ") || trimmed.starts_with("--- ") {
        let mut out = trimmed.to_owned();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        return out;
    }
    let new_str = path.to_string_lossy().replace('\\', "/");
    let old_str = old_path
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| new_str.clone());
    let status_lower = status.map(|s| s.to_ascii_lowercase());
    let is_added = matches!(status_lower.as_deref(), Some("added" | "new"));
    let is_deleted = matches!(status_lower.as_deref(), Some("removed" | "deleted"));
    let from_header = if is_added {
        "/dev/null".to_owned()
    } else {
        format!("a/{old_str}")
    };
    let to_header = if is_deleted {
        "/dev/null".to_owned()
    } else {
        format!("b/{new_str}")
    };
    let mut out = format!(
        "diff --git a/{old_str} b/{new_str}\n--- {from_header}\n+++ {to_header}\n{trimmed}"
    );
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub(super) fn build_blob_file_diff(
    path: PathBuf,
    old_path: Option<PathBuf>,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Option<FileDiff> {
    let blob_diff = githunk_core::diff_blobs_with_presence(&path, before, after).ok()?;
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    blob_diff.patch.hash(&mut hasher);
    blob_diff.full_patch.hash(&mut hasher);
    Some(FileDiff {
        path,
        old_path,
        rows: blob_diff.rows,
        patch: Arc::new(blob_diff.patch),
        full_patch: Arc::new(blob_diff.full_patch),
        added: blob_diff.added,
        removed: blob_diff.removed,
        fingerprint: hasher.finish(),
        submodule: None,
        image: None,
        binary: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
        encoding: blob_diff.encoding,
        raw_before: None,
        raw_after: None,
    })
}

pub(super) fn build_file_diff(
    path: PathBuf,
    old_path: Option<PathBuf>,
    status: Option<&str>,
    patch: &str,
    added: u32,
    removed: u32,
) -> FileDiff {
    let normalized = normalize_unified_patch(&path, old_path.as_deref(), status, patch);
    let rows = parse_unified_patch_rows(&path, &normalized, added, removed);
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    normalized.hash(&mut hasher);
    let patch_arc = Arc::new(normalized);
    FileDiff {
        path,
        old_path,
        rows: Arc::new(rows),
        patch: Arc::clone(&patch_arc),
        full_patch: patch_arc,
        added,
        removed,
        fingerprint: hasher.finish(),
        submodule: None,
        image: None,
        binary: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
        encoding: githunk_core::TextEncoding::Utf8,
        raw_before: None,
        raw_after: None,
    }
}

pub(super) fn parse_unified_patch_rows(
    path: &Path,
    patch: &str,
    added: u32,
    removed: u32,
) -> Vec<DiffRow> {
    let mut rows = vec![DiffRow::FileHeader {
        path: path.to_path_buf(),
        added,
        removed,
        is_viewed: false,
    }];
    let mut old_line: u32 = 0;
    let mut new_line: u32 = 0;
    let mut hunk_idx: usize = 0;

    for line in patch.lines() {
        if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("diff --git") {
            continue;
        }
        if line.starts_with("@@") {
            if let Some((o, n)) = parse_hunk_header_starts(line) {
                old_line = o;
                new_line = n;
            }
            rows.push(DiffRow::HunkHeader {
                hunk_idx,
                header_text: line.to_owned(),
                can_stage: false,
            });
            hunk_idx += 1;
        } else if let Some(rest) = line.strip_prefix('+') {
            rows.push(DiffRow::CodeLine {
                old_line: None,
                new_line: Some(new_line),
                kind: LineKind::Added,
                content: Arc::from(rest),
                word_highlights: SmallVec::new(),
            });
            new_line = new_line.saturating_add(1);
        } else if let Some(rest) = line.strip_prefix('-') {
            rows.push(DiffRow::CodeLine {
                old_line: Some(old_line),
                new_line: None,
                kind: LineKind::Removed,
                content: Arc::from(rest),
                word_highlights: SmallVec::new(),
            });
            old_line = old_line.saturating_add(1);
        } else {
            let content = line.strip_prefix(' ').unwrap_or(line);
            rows.push(DiffRow::CodeLine {
                old_line: Some(old_line),
                new_line: Some(new_line),
                kind: LineKind::Context,
                content: Arc::from(content),
                word_highlights: SmallVec::new(),
            });
            old_line = old_line.saturating_add(1);
            new_line = new_line.saturating_add(1);
        }
    }
    rows
}

pub(super) fn parse_hunk_header_starts(header: &str) -> Option<(u32, u32)> {
    let inner = header.strip_prefix("@@")?.split("@@").next()?.trim();
    let mut parts = inner.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;
    let old_start = old_part.split(',').next()?.parse::<u32>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<u32>().ok()?;
    Some((old_start, new_start))
}
