use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use crate::error::CliError;

pub use githunk_git_types::repo::RemoteInfo;
pub use githunk_git_types::{
    branch_url_from_remote, commit_url_from_remote, remote_web_url, tag_url_from_remote,
};

/// Resolves the primary browsable remote URL from already-loaded `gix` remotes
/// without spawning any `git remote` subprocesses.
///
/// Follows the same precedence as [`load_remote_url`] (`origin`, `upstream`,
/// then remaining remotes), preferring each remote's explicit `push_url` when
/// configured and falling back to `fetch_url`.
pub fn remote_url_from_remotes(remotes: &[RemoteInfo]) -> Option<String> {
    let ordered = remotes
        .iter()
        .filter(|remote| remote.name == "origin")
        .chain(remotes.iter().filter(|remote| remote.name == "upstream"))
        .chain(
            remotes
                .iter()
                .filter(|remote| remote.name != "origin" && remote.name != "upstream"),
        );
    for remote in ordered {
        let candidate = remote
            .push_url
            .as_deref()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or(remote.fetch_url.as_str())
            .trim();
        if !candidate.is_empty() && commit_url_from_remote(candidate, &[0; 20]).is_some() {
            return Some(candidate.to_owned());
        }
    }
    None
}

pub fn load_remote_url(context: &RepoContext, cli: &GitCli) -> Result<Option<String>, CliError> {
    if let Ok(repo) = crate::open_repo_cached(&context.work_dir) {
        let remotes = crate::repository::refs::remotes(&repo);
        return Ok(remote_url_from_remotes(&remotes));
    }
    let remotes = cli.output(&context.work_dir, &["remote"], None)?;
    let remote_output = String::from_utf8_lossy(&remotes.stdout);
    let names = remote_output
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let ordered = names
        .iter()
        .filter(|&name| *name == "origin")
        .cloned()
        .chain(names.iter().filter(|&name| *name == "upstream").cloned())
        .chain(
            names
                .iter()
                .filter(|&name| *name != "origin" && *name != "upstream")
                .cloned(),
        );
    for name in ordered {
        let output = cli.output(
            &context.work_dir,
            &["remote", "get-url", "--push", name.as_str()],
            None,
        )?;
        let url = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if commit_url_from_remote(&url, &[0; 20]).is_some() {
            return Ok(Some(url));
        }
    }
    Ok(None)
}
