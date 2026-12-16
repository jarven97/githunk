//! Git reflog reader for inspecting HEAD history and recovering lost commits.

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReflogEntry {
    pub oid: [u8; 20],
    pub short_oid: String,
    pub selector: String,
    pub action: String,
    pub subject: String,
    pub timestamp: i64,
}

fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    let trimmed = hex.trim();
    if trimmed.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Loads up to `limit` entries from the `HEAD` reflog, reading `.git/logs/HEAD`
/// directly via `gix` and falling back to `git reflog show` only if needed.
pub fn load_reflog(
    context: &RepoContext,
    cli: &GitCli,
    limit: usize,
) -> Result<Vec<ReflogEntry>, CliError> {
    let capped = limit.clamp(1, 500);
    if let Some(entries) = load_reflog_gix(context, capped) {
        return Ok(entries);
    }
    let limit_arg = format!("-n{capped}");
    let output = cli.output(
        &context.work_dir,
        &[
            "reflog",
            "show",
            &limit_arg,
            "--format=%H%x1f%h%x1f%gd%x1f%gs%x1f%s%x1f%ct",
            "HEAD",
        ],
        None,
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut entries = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() < 6 {
            continue;
        }
        let Some(oid) = parse_oid_hex(parts[0]) else {
            continue;
        };
        entries.push(ReflogEntry {
            oid,
            short_oid: parts[1].trim().to_owned(),
            selector: parts[2].trim().to_owned(),
            action: parts[3].trim().to_owned(),
            subject: parts[4].trim().to_owned(),
            timestamp: parts[5].trim().parse::<i64>().unwrap_or(0),
        });
    }
    Ok(entries)
}

fn load_reflog_gix(context: &RepoContext, limit: usize) -> Option<Vec<ReflogEntry>> {
    use gix::bstr::ByteSlice;

    let repo = crate::open_repo_cached(&context.work_dir).ok()?;
    let head = repo.head().ok()?;
    let mut platform = head.log_iter();
    let iter = platform.rev().ok()??;
    let mut entries = Vec::with_capacity(limit.min(128));
    for (idx, line_res) in iter.enumerate() {
        if entries.len() >= limit {
            break;
        }
        let line = line_res.ok()?;
        let new_id = line.new_oid;
        let oid: [u8; 20] = new_id.as_slice().try_into().ok()?;
        let hex = crate::commit_store::oid_hex(&oid);
        let short_oid = hex[..7].to_owned();
        let action = line.message.to_str_lossy().trim().to_owned();
        let (subject, timestamp) = repo
            .find_object(new_id)
            .ok()
            .and_then(|obj| obj.try_into_commit().ok())
            .map(|commit| {
                let subj = commit
                    .message_raw_sloppy()
                    .to_str_lossy()
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let ts = commit
                    .committer()
                    .ok()
                    .map(|sig| sig.seconds())
                    .unwrap_or(0);
                (subj, ts)
            })
            .unwrap_or_else(|| (String::new(), line.signature.time.seconds));
        entries.push(ReflogEntry {
            oid,
            short_oid,
            selector: format!("HEAD@{{{idx}}}"),
            action,
            subject,
            timestamp,
        });
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::RepoContextExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("githunk-reflog-{label}-{}-{n}", std::process::id()));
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
    fn reflog_records_reset_and_preserves_dropped_commit_oid() {
        let dir = TempDir::new("recover");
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

        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        run(&["add", "a.txt"]);
        run(&["commit", "-m", "first commit"]);

        std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
        run(&["add", "a.txt"]);
        run(&["commit", "-m", "second commit"]);

        run(&["reset", "--hard", "HEAD~1"]);

        let ctx = RepoContext::open(dir.path()).unwrap();
        let cli = GitCli::default();
        let entries = load_reflog(&ctx, &cli, 20).unwrap();
        assert!(entries.len() >= 3);
        assert!(entries[0].action.contains("reset"));
        assert!(entries.iter().any(|e| e.subject == "second commit"));
    }
}
