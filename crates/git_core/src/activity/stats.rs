use crate::cli_runner::GitCli;
use crate::commit_store::{oid_hex, parse_oid};
use crate::context::RepoContext;
use crate::error::ActivityError;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::*;

#[derive(Default)]
struct NumstatStreamParser {
    pending: Vec<u8>,
    stats: HashMap<[u8; 20], CommitLineStats>,
    current_oid: Option<[u8; 20]>,
}

impl NumstatStreamParser {
    fn push(&mut self, chunk: &[u8]) {
        let mut start = 0;
        while let Some(pos) = chunk[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + pos;
            if self.pending.is_empty() {
                self.consume_line(&chunk[start..end]);
            } else {
                self.pending.extend_from_slice(&chunk[start..end]);
                let owned = std::mem::take(&mut self.pending);
                self.consume_line(&owned);
            }
            start = end + 1;
        }
        if start < chunk.len() {
            self.pending.extend_from_slice(&chunk[start..]);
        }
    }

    fn consume_line(&mut self, line_bytes: &[u8]) {
        let line = String::from_utf8_lossy(line_bytes);
        let trimmed = line.trim_end_matches('\r');
        if let Some(oid_part) = trimmed.strip_prefix('\x1e') {
            self.current_oid = parse_oid(oid_part.trim());
            if let Some(oid) = self.current_oid {
                self.stats.entry(oid).or_default();
            }
            return;
        }
        let Some(oid) = self.current_oid else {
            return;
        };
        if trimmed.is_empty() {
            return;
        }
        let mut parts = trimmed.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(_path)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let add = if add_str == "-" {
            0
        } else {
            add_str.parse::<u32>().unwrap_or(0)
        };
        let del = if del_str == "-" {
            0
        } else {
            del_str.parse::<u32>().unwrap_or(0)
        };
        let entry = self.stats.entry(oid).or_default();
        entry.insertions = entry.insertions.saturating_add(add);
        entry.deletions = entry.deletions.saturating_add(del);
        entry.files_changed = entry.files_changed.saturating_add(1);
    }

    fn finish(mut self) -> HashMap<[u8; 20], CommitLineStats> {
        if !self.pending.is_empty() {
            let owned = std::mem::take(&mut self.pending);
            self.consume_line(&owned);
        }
        self.stats
    }
}

pub fn scan_repo_line_stats_for_oids(
    context: &RepoContext,
    cli: &GitCli,
    oids: &[[u8; 20]],
) -> Result<HashMap<[u8; 20], CommitLineStats>, ActivityError> {
    let mut results = HashMap::with_capacity(oids.len());
    if oids.is_empty() {
        return Ok(results);
    }

    for batch in oids.chunks(OID_BATCH_SIZE) {
        let mut owned_args = vec![
            "log".to_owned(),
            "--no-walk".to_owned(),
            "--no-color".to_owned(),
            "--no-show-signature".to_owned(),
            "--numstat".to_owned(),
            "--format=%x1e%H".to_owned(),
        ];
        for oid in batch {
            owned_args.push(oid_hex(oid));
        }
        let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
        let mut parser = NumstatStreamParser::default();
        cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
        let batch_stats = parser.finish();
        for oid in batch {
            results.insert(*oid, batch_stats.get(oid).copied().unwrap_or_default());
        }
    }

    Ok(results)
}

pub fn scan_repo_line_stats_since(
    context: &RepoContext,
    cli: &GitCli,
    scope: &ActivityBranchScope,
    since_ts: Option<i64>,
) -> Result<HashMap<[u8; 20], CommitLineStats>, ActivityError> {
    let repo = crate::open_repo_uncached(&context.work_dir)?;
    let availability = inspect_scope_refs(&repo, scope)?;

    let mut owned_args = vec![
        "log".to_owned(),
        "--no-color".to_owned(),
        "--no-show-signature".to_owned(),
        "--numstat".to_owned(),
        "--format=%x1e%H".to_owned(),
    ];
    if let Some(ts) = since_ts {
        owned_args.push(format!("--since={ts}"));
    }
    if !push_scope_args(&mut owned_args, scope, &availability)? {
        return Ok(HashMap::new());
    }

    let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
    let mut parser = NumstatStreamParser::default();
    cli.stream_stdout(&context.work_dir, &args, |chunk| parser.push(chunk))?;
    Ok(parser.finish())
}

pub fn load_activity_commits_summary(
    context: &RepoContext,
    cli: &GitCli,
    oids: &[[u8; 20]],
    use_mailmap: bool,
) -> Result<Vec<ActivityCommitDetail>, ActivityError> {
    if oids.is_empty() {
        return Ok(Vec::new());
    }
    let mut details = Vec::with_capacity(oids.len());
    for batch in oids.chunks(OID_BATCH_SIZE) {
        let mut owned_args = vec![
            "log".to_owned(),
            "--no-walk".to_owned(),
            "--no-color".to_owned(),
            "--no-show-signature".to_owned(),
        ];
        owned_args.push(if use_mailmap {
            DETAIL_FORMAT_MAILMAP.to_owned()
        } else {
            DETAIL_FORMAT_RAW.to_owned()
        });
        for oid in batch {
            owned_args.push(oid_hex(oid));
        }
        let args = owned_args.iter().map(String::as_str).collect::<Vec<_>>();
        let output = cli.output(&context.work_dir, &args, None)?;
        let text = String::from_utf8_lossy(&output.stdout);
        for record in text.split('\x1e') {
            let trimmed = record.trim_matches(['\r', '\n']);
            if trimmed.is_empty() {
                continue;
            }
            let mut fields = trimmed.split('\x1f');
            let Some(oid_str) = fields.next() else {
                return Err(ActivityError::InvalidRecord);
            };
            let Some(oid) = parse_oid(oid_str.trim()) else {
                return Err(ActivityError::InvalidRecord);
            };
            let author_name = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            let author_email = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            let authored_ts = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .trim()
                .parse::<i64>()
                .map_err(|_| ActivityError::InvalidRecord)?;
            let subject = fields
                .next()
                .ok_or(ActivityError::InvalidRecord)?
                .to_owned();
            details.push(ActivityCommitDetail {
                oid,
                author_name,
                author_email,
                authored_ts,
                subject,
            });
        }
    }
    Ok(details)
}

pub fn merge_base_oid(
    context: &RepoContext,
    cli: &GitCli,
    left: &str,
    right: &str,
) -> Result<Option<[u8; 20]>, ActivityError> {
    let left = left.trim();
    let right = right.trim();
    if left.is_empty() || left.starts_with('-') {
        return Err(ActivityError::InvalidRef(left.to_owned()));
    }
    if right.is_empty() || right.starts_with('-') {
        return Err(ActivityError::InvalidRef(right.to_owned()));
    }
    if let Ok(repo) = crate::open_repo_uncached(&context.work_dir) {
        let left_id = repo
            .rev_parse_single(left)
            .ok()
            .and_then(|spec| spec.object().ok())
            .and_then(|obj| obj.peel_to_commit().ok())
            .map(|c| c.id);
        let right_id = repo
            .rev_parse_single(right)
            .ok()
            .and_then(|spec| spec.object().ok())
            .and_then(|obj| obj.peel_to_commit().ok())
            .map(|c| c.id);
        if let (Some(left_id), Some(right_id)) = (left_id, right_id) {
            return Ok(repo
                .merge_base(left_id, right_id)
                .ok()
                .flatten()
                .and_then(|id| id.detach().as_slice().try_into().ok()));
        }
    }
    let left = left.trim();
    let right = right.trim();
    if left.is_empty()
        || left.starts_with('-')
        || left.chars().any(char::is_whitespace)
        || right.is_empty()
        || right.starts_with('-')
        || right.chars().any(char::is_whitespace)
    {
        return Ok(None);
    }
    let output =
        cli.output_unchecked(&context.work_dir, &["merge-base", "--", left, right], None)?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_oid(text.trim()))
}

pub fn is_ancestor_oid(
    context: &RepoContext,
    cli: &GitCli,
    ancestor: [u8; 20],
    descendant: [u8; 20],
) -> Result<bool, ActivityError> {
    if ancestor == descendant {
        return Ok(true);
    }
    if let Ok(repo) = crate::open_repo_uncached(&context.work_dir) {
        let anc_id = gix::ObjectId::from(ancestor);
        let desc_id = gix::ObjectId::from(descendant);
        return Ok(repo
            .merge_base(anc_id, desc_id)
            .ok()
            .flatten()
            .is_some_and(|base| base.detach() == anc_id));
    }
    let anc_hex = oid_hex(&ancestor);
    let desc_hex = oid_hex(&descendant);
    let output = cli.output_unchecked(
        &context.work_dir,
        &["merge-base", "--is-ancestor", &anc_hex, &desc_hex],
        None,
    )?;
    Ok(output.status.success())
}

pub fn load_range_author_summary(
    context: &RepoContext,
    cli: &GitCli,
    base_oid: [u8; 20],
    target_oid: [u8; 20],
    use_mailmap: bool,
) -> Result<RangeAuthorSummary, ActivityError> {
    let range = format!("{}..{}", oid_hex(&base_oid), oid_hex(&target_oid));
    let format_arg = if use_mailmap {
        "--format=%x1e%aN%x1f%aE"
    } else {
        "--format=%x1e%an%x1f%ae"
    };
    let args = [
        "-c",
        "core.quotePath=false",
        "log",
        "--no-merges",
        "--no-renames",
        "--no-color",
        "--no-show-signature",
        "--numstat",
        format_arg,
        &range,
    ];

    let output = cli.output(&context.work_dir, &args, None)?;
    let text = String::from_utf8_lossy(&output.stdout);

    let mut summary = RangeAuthorSummary::default();
    let mut author_counts: HashMap<(String, String), u32> = HashMap::new();
    let mut file_author_sets: HashMap<PathBuf, HashSet<(String, String)>> = HashMap::new();
    let mut current_author: Option<(String, String)> = None;

    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(header) = line.strip_prefix('\x1e') {
            let Some((name, email)) = header.split_once('\x1f') else {
                return Err(ActivityError::InvalidRecord);
            };
            let key = (name.trim().to_owned(), email.trim().to_owned());
            summary.commit_count = summary.commit_count.saturating_add(1);
            *author_counts.entry(key.clone()).or_insert(0) += 1;
            current_author = Some(key);
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(path_str)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let add = if add_str == "-" {
            0
        } else {
            add_str.parse::<u64>().unwrap_or(0)
        };
        let del = if del_str == "-" {
            0
        } else {
            del_str.parse::<u64>().unwrap_or(0)
        };
        summary.insertions = summary.insertions.saturating_add(add);
        summary.deletions = summary.deletions.saturating_add(del);
        if let Some(author) = &current_author {
            file_author_sets
                .entry(PathBuf::from(path_str))
                .or_default()
                .insert(author.clone());
        }
    }

    let mut authors = author_counts
        .into_iter()
        .map(|((name, email), commit_count)| RangeAuthorInfo {
            name,
            email,
            commit_count,
        })
        .collect::<Vec<_>>();
    authors.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.email.cmp(&right.email))
    });
    summary.authors = authors;

    for (path, set) in file_author_sets {
        let mut list = set.into_iter().collect::<Vec<_>>();
        list.sort();
        summary.file_authors.insert(path, list);
    }

    Ok(summary)
}
