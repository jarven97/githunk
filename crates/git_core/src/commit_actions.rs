pub use crate::error::CommitActionError;
pub use crate::remote::{
    branch_url_from_remote, commit_url_from_remote, load_remote_url, remote_web_url,
    tag_url_from_remote,
};

use crate::cli_runner::GitCli;
use crate::commit_store::CommitInfo;
use crate::context::RepoContext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitPatchKind {
    FormatPatch,
    ParentDiff,
}

pub fn commit_branch_name(commit: &CommitInfo) -> Option<&str> {
    commit
        .refs
        .iter()
        .find_map(|reference| {
            branch_ref_name(reference)
                .filter(|name| !name.starts_with("origin/") && !name.contains(" -> "))
        })
        .or_else(|| {
            commit
                .refs
                .iter()
                .find_map(|reference| branch_ref_name(reference))
        })
}

fn branch_ref_name(reference: &str) -> Option<&str> {
    let name = reference.strip_prefix("HEAD -> ").unwrap_or(reference);
    if !name.starts_with("tag:") && name != "HEAD" {
        Some(name)
    } else {
        None
    }
}

pub fn load_commit_patch(
    context: &RepoContext,
    cli: &GitCli,
    oid: [u8; 20],
    kind: CommitPatchKind,
) -> Result<String, CommitActionError> {
    let oid = crate::commit_store::oid_hex(&oid);
    let args: &[&str] = match kind {
        CommitPatchKind::FormatPatch => &["format-patch", "-1", "--stdout", &oid],
        CommitPatchKind::ParentDiff => &["show", "--format=", "--binary", &oid],
    };
    let output = cli.output(&context.work_dir, args, None)?;
    std::str::from_utf8(&output.stdout)
        .map(str::to_owned)
        .map_err(|_| CommitActionError::InvalidPatch)
}

pub fn commit_worktree_files(
    context: &RepoContext,
    cli: &GitCli,
    oid: [u8; 20],
) -> Result<Vec<crate::status::FileChange>, crate::error::HistoryError> {
    let oid = crate::commit_store::oid_hex(&oid);
    let output = cli.output(
        &context.work_dir,
        &[
            "diff",
            "--name-status",
            "-z",
            "-M",
            "--ignore-submodules=all",
            &oid,
            "--",
        ],
        None,
    )?;
    crate::commit_store::parse_commit_files(&output.stdout)
}

#[cfg(test)]
mod tests {
    use crate::context::RepoContextExt;
    use std::path::{Path, PathBuf};

    use super::*;

    struct TempRepo(PathBuf);

    impl TempRepo {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "githunk-commit-actions-{label}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn branch_name_prefers_local_branches_and_ignores_tags() {
        let mut commit = CommitInfo {
            oid: [0; 20],
            parents: Default::default(),
            author: Default::default(),
            authored_at: Default::default(),
            subject: "".into(),
            body: Default::default(),
            refs: vec![
                "tag: v1".into(),
                "origin/main".into(),
                "HEAD -> feature".into(),
            ]
            .into(),
        };
        assert_eq!(commit_branch_name(&commit), Some("feature"));
        commit.refs = vec!["tag: v1".to_owned()].into();
        assert_eq!(commit_branch_name(&commit), None);
    }

    #[test]
    fn remote_commit_urls_support_common_hosts() {
        let oid = [0xab; 20];
        let sha = "ab".repeat(20);
        assert_eq!(
            commit_url_from_remote("git@github.com:owner/repo.git", &oid).as_deref(),
            Some(format!("https://github.com/owner/repo/commit/{sha}").as_str())
        );
        assert_eq!(
            commit_url_from_remote("https://gitlab.com/group/repo.git", &oid).as_deref(),
            Some(format!("https://gitlab.com/group/repo/-/commit/{sha}").as_str())
        );
        assert_eq!(
            commit_url_from_remote("ssh://git@bitbucket.org/team/repo.git", &oid).as_deref(),
            Some(format!("https://bitbucket.org/team/repo/commits/{sha}").as_str())
        );
        assert!(commit_url_from_remote("/tmp/repo.git", &oid).is_none());
    }

    #[test]
    fn remote_web_url_normalizes_ssh_and_http_remotes() {
        assert_eq!(
            remote_web_url("git@github.com:owner/repo.git").as_deref(),
            Some("https://github.com/owner/repo")
        );
        assert_eq!(
            remote_web_url("https://gitlab.com/group/sub/repo.git/").as_deref(),
            Some("https://gitlab.com/group/sub/repo")
        );
        assert_eq!(
            remote_web_url("ssh://git@git.company.internal:2222/team/app.git").as_deref(),
            Some("https://git.company.internal/team/app")
        );
        assert_eq!(
            remote_web_url("http://user@code.local/org/repo").as_deref(),
            Some("http://code.local/org/repo")
        );
        assert!(remote_web_url("/tmp/bare-repo.git").is_none());
    }

    #[test]
    fn patches_and_worktree_files_are_generated_in_temporary_repository() {
        let temp = TempRepo::new("patches");
        let cli = GitCli::default();
        cli.run(&temp.0, &["init", "-q", "-b", "main"]).unwrap();
        cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
            .unwrap();
        cli.run(&temp.0, &["config", "user.email", "tests@example.com"])
            .unwrap();
        cli.run(
            &temp.0,
            &["remote", "add", "origin", "git@github.com:owner/repo.git"],
        )
        .unwrap();
        std::fs::write(temp.0.join("file.txt"), "before\n").unwrap();
        cli.run(&temp.0, &["add", "file.txt"]).unwrap();
        cli.run(&temp.0, &["commit", "-qm", "initial"]).unwrap();
        std::fs::write(temp.0.join("file.txt"), "committed\n").unwrap();
        cli.run(&temp.0, &["commit", "-qam", "change"]).unwrap();
        let context = RepoContext::open(&temp.0).unwrap();
        let oid = crate::commit_store::head_oid(&context, &cli)
            .unwrap()
            .unwrap();
        let format_patch =
            load_commit_patch(&context, &cli, oid, CommitPatchKind::FormatPatch).unwrap();
        let parent_diff =
            load_commit_patch(&context, &cli, oid, CommitPatchKind::ParentDiff).unwrap();
        assert!(format_patch.starts_with("From "));
        assert!(format_patch.contains("+committed"));
        assert!(parent_diff.contains("diff --git"));
        assert!(!parent_diff.contains("\ncommit "));
        assert_eq!(
            load_remote_url(&context, &cli).unwrap().as_deref(),
            Some("git@github.com:owner/repo.git")
        );
        std::fs::write(temp.0.join("file.txt"), "working\n").unwrap();
        let files = commit_worktree_files(&context, &cli, oid).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, Path::new("file.txt"));
    }
}
