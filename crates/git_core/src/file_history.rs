//! Single-file history (`git log --follow`) and line-range / selection history
//! (`git log -L <start>,<end>:<path>`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

pub use githunk_core::ops::FileHistoryEntry;

const RECORD_SEP: char = '\x1e';
const FIELD_SEP: char = '\x1f';
const MAX_FILE_HISTORY_OUTPUT_BYTES: usize = 32 * 1024 * 1024;

/// Loads commit history for a single file, following renames (`git log --follow`).
pub fn load_file_history(
    context: &RepoContext,
    cli: &GitCli,
    path: &Path,
    limit: usize,
) -> Result<Vec<FileHistoryEntry>, CliError> {
    let limit_arg = format!("-n{}", limit.clamp(1, 500));
    let format_arg =
        format!("--format={RECORD_SEP}%H{FIELD_SEP}%h{FIELD_SEP}%an{FIELD_SEP}%at{FIELD_SEP}%s");
    let output = cli.output_capped(
        &context.work_dir,
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("log"),
            OsStr::new("--follow"),
            OsStr::new("--name-only"),
            OsStr::new(&limit_arg),
            OsStr::new(&format_arg),
            OsStr::new("--"),
            path.as_os_str(),
        ],
        None,
        MAX_FILE_HISTORY_OUTPUT_BYTES,
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for record in stdout.split(RECORD_SEP) {
        let trimmed = record.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut lines = trimmed.lines();
        let Some(header) = lines.next() else {
            continue;
        };
        let parts: Vec<&str> = header.split(FIELD_SEP).collect();
        if parts.len() < 5 {
            continue;
        }
        let Some(oid) = githunk_core::parse_oid(parts[0]) else {
            continue;
        };
        let short_oid = parts[1].to_owned();
        let author = parts[2].to_owned();
        let author_time = parts[3].parse::<i64>().unwrap_or(0);
        let summary = parts[4].to_owned();
        let commit_path = lines
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| path.to_path_buf());
        entries.push(FileHistoryEntry {
            oid,
            short_oid,
            author,
            author_time,
            summary,
            path: commit_path,
            patch: None,
        });
    }
    Ok(entries)
}

/// Loads commit history for a specific 1-based line range using `git log -L`.
pub fn load_line_history(
    context: &RepoContext,
    cli: &GitCli,
    path: &Path,
    start_line: usize,
    end_line: usize,
    limit: usize,
) -> Result<Vec<FileHistoryEntry>, CliError> {
    let canon_work_dir = githunk_util::path::canonicalize_path(&context.work_dir)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(&context.work_dir));
    let resolved =
        crate::resolve_worktree_path(&canon_work_dir, path).map_err(|source| CliError::Output {
            program: format!("git log -L {}", path.display()),
            source,
        })?;
    let rel_str = githunk_util::path::strip_path_prefix_posix_lexical(&resolved, &canon_work_dir)
        .unwrap_or_else(|| githunk_util::path::to_posix_path_string(path));
    if rel_str
        .chars()
        .any(|c| matches!(c, '\0' | '\r' | '\n' | ':'))
    {
        return Err(CliError::Output {
            program: format!("git log -L {}", path.display()),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid characters in line-history path",
            ),
        });
    }
    let lo = start_line.min(end_line).max(1);
    let hi = start_line.max(end_line).max(1);
    let limit_arg = format!("-n{}", limit.clamp(1, 200));
    let format_arg = format!(
        "--format={RECORD_SEP}%H{FIELD_SEP}%h{FIELD_SEP}%an{FIELD_SEP}%at{FIELD_SEP}%s{FIELD_SEP}"
    );
    let range_spec = format!("{lo},{hi}:{rel_str}");
    let mut args: Vec<&OsStr> = vec![
        OsStr::new("log"),
        OsStr::new(&limit_arg),
        OsStr::new(&format_arg),
    ];
    if cli.is_restricted() {
        args.push(OsStr::new("--no-ext-diff"));
        args.push(OsStr::new("--no-textconv"));
    }
    args.push(OsStr::new("-L"));
    args.push(OsStr::new(&range_spec));
    let output = cli.output_capped(
        &context.work_dir,
        &args,
        None,
        MAX_FILE_HISTORY_OUTPUT_BYTES,
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for record in stdout.split(RECORD_SEP) {
        let trimmed = record.trim_start_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let Some((header, rest)) = trimmed.split_once('\n') else {
            continue;
        };
        let parts: Vec<&str> = header.split(FIELD_SEP).collect();
        if parts.len() < 5 {
            continue;
        }
        let Some(oid) = githunk_core::parse_oid(parts[0]) else {
            continue;
        };
        let short_oid = parts[1].to_owned();
        let author = parts[2].to_owned();
        let author_time = parts[3].parse::<i64>().unwrap_or(0);
        let summary = parts[4].to_owned();
        let patch_text = rest.trim().to_owned();
        entries.push(FileHistoryEntry {
            oid,
            short_oid,
            author,
            author_time,
            summary,
            path: path.to_path_buf(),
            patch: (!patch_text.is_empty()).then_some(patch_text),
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::RepoContextExt;
    use std::process::Command;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-file-history-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn file_history_follows_renames_and_line_history_tracks_range() {
        let dir = TempDir::new("follow");
        let run = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Alice"]);
        run(&["config", "user.email", "alice@example.com"]);
        run(&["config", "core.autocrlf", "false"]);
        run(&["config", "commit.gpgsign", "false"]);

        std::fs::write(dir.path().join("old.rs"), "fn a() {}\nfn b() {}\n").unwrap();
        run(&["add", "old.rs"]);
        run(&["commit", "-m", "initial old.rs"]);

        run(&["mv", "old.rs", "new.rs"]);
        run(&["commit", "-m", "rename to new.rs"]);

        std::fs::write(dir.path().join("new.rs"), "fn a() {}\nfn b() { 42 }\n").unwrap();
        run(&["add", "new.rs"]);
        run(&["commit", "-m", "update fn b"]);

        let ctx = RepoContext::open(dir.path()).unwrap();
        let cli = GitCli::default();

        let history = load_file_history(&ctx, &cli, Path::new("new.rs"), 50).unwrap();
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].summary, "update fn b");
        assert_eq!(history[0].path, PathBuf::from("new.rs"));
        assert_eq!(history[1].summary, "rename to new.rs");
        assert_eq!(history[2].summary, "initial old.rs");
        assert_eq!(history[2].path, PathBuf::from("old.rs"));

        let line_hist = load_line_history(&ctx, &cli, Path::new("new.rs"), 2, 2, 50).unwrap();
        assert_eq!(line_hist.len(), 2);
        assert_eq!(line_hist[0].summary, "update fn b");
        assert!(
            line_hist[0]
                .patch
                .as_deref()
                .is_some_and(|p| p.contains("fn b() { 42 }"))
        );
        assert_eq!(line_hist[1].summary, "initial old.rs");
    }
}
