//! Git Bisect backend for binary-search bug hunting.

use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BisectMark {
    Good,
    Bad,
    Skip,
}

impl BisectMark {
    fn as_arg(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Bad => "bad",
            Self::Skip => "skip",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BisectStatus {
    pub active: bool,
    pub current_short_oid: Option<String>,
    pub start_branch: Option<String>,
    pub last_message: Option<String>,
}

/// Checks whether a `git bisect` session is currently active in `context`.
pub fn bisect_status(context: &RepoContext, cli: &GitCli) -> BisectStatus {
    let bisect_start = context.git_dir.join("BISECT_START");
    if !bisect_start.exists() {
        return BisectStatus::default();
    }
    let start_branch = std::fs::read_to_string(&bisect_start)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let current_short_oid = cli
        .output_unchecked(&context.work_dir, &["rev-parse", "--short", "HEAD"], None)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty());
    BisectStatus {
        active: true,
        current_short_oid,
        start_branch,
        last_message: None,
    }
}

fn validate_rev_arg(rev: &str) -> Result<(), CliError> {
    if rev.is_empty() || rev.starts_with('-') {
        return Err(CliError::Output {
            program: "git".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("invalid git revision argument: {rev}"),
            ),
        });
    }
    Ok(())
}

/// Starts a `git bisect` session with a known bad revision and good revision.
pub fn bisect_start(
    cli: &GitCli,
    context: &RepoContext,
    bad_rev: &str,
    good_rev: &str,
) -> Result<String, CliError> {
    validate_rev_arg(bad_rev)?;
    validate_rev_arg(good_rev)?;
    let output = cli.output(
        &context.work_dir,
        &["bisect", "start", bad_rev, good_rev, "--"],
        None,
    )?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Marks the current commit during an active bisect session as `good`, `bad`, or `skip`.
pub fn bisect_mark(
    cli: &GitCli,
    context: &RepoContext,
    mark: BisectMark,
) -> Result<String, CliError> {
    let output = cli.output(&context.work_dir, &["bisect", mark.as_arg()], None)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Ends the active bisect session and restores the original `HEAD`.
pub fn bisect_reset(cli: &GitCli, context: &RepoContext) -> Result<(), CliError> {
    cli.run(&context.work_dir, &["bisect", "reset"])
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
                .join(format!("githunk-bisect-{label}-{}-{n}", std::process::id()));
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
    fn bisect_finds_first_bad_commit_and_resets_cleanly() {
        let dir = TempDir::new("wizard");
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

        let mut oids = Vec::new();
        for i in 1..=5 {
            let content = if i >= 3 { "BUG" } else { "OK" };
            std::fs::write(dir.path().join("app.txt"), format!("{content} {i}\n")).unwrap();
            run(&["add", "app.txt"]);
            run(&["commit", "-m", &format!("commit {i}")]);
            let out = Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(dir.path())
                .output()
                .unwrap();
            oids.push(String::from_utf8_lossy(&out.stdout).trim().to_owned());
        }

        let ctx = RepoContext::open(dir.path()).unwrap();
        let cli = GitCli::default();
        assert!(!bisect_status(&ctx, &cli).active);

        let mut msg = bisect_start(&cli, &ctx, &oids[4], &oids[0]).unwrap();
        assert!(bisect_status(&ctx, &cli).active);

        for _ in 0..5 {
            if msg.contains("is the first bad commit") {
                break;
            }
            let text = std::fs::read_to_string(dir.path().join("app.txt")).unwrap();
            let mark = if text.starts_with("BUG") {
                BisectMark::Bad
            } else {
                BisectMark::Good
            };
            msg = bisect_mark(&cli, &ctx, mark).unwrap();
        }
        assert!(
            msg.contains(&oids[2]),
            "expected commit 3 ({}) as first bad commit, got: {msg}",
            oids[2]
        );

        bisect_reset(&cli, &ctx).unwrap();
        assert!(!bisect_status(&ctx, &cli).active);
    }

    #[test]
    fn bisect_start_rejects_flag_like_revisions() {
        let dir = TempDir::new("githunk-bisect-flag");
        let ctx = RepoContext {
            work_dir: dir.path().to_path_buf(),
            git_dir: dir.path().join(".git"),
            common_dir: dir.path().join(".git"),
            parent_stack: Vec::new(),
        };
        let cli = GitCli::default();
        assert!(bisect_start(&cli, &ctx, "--no-checkout", "HEAD").is_err());
        assert!(bisect_start(&cli, &ctx, "HEAD", "--first-parent").is_err());
    }
}
