use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use crate::error::CliError;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct RemoteInfo {
    pub name: String,
    pub fetch_url: String,
    pub push_url: Option<String>,
}

fn format_oid_hex(oid: &[u8; 20]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut value = String::with_capacity(40);
    for byte in oid {
        value.push(HEX[(byte >> 4) as usize] as char);
        value.push(HEX[(byte & 0x0f) as usize] as char);
    }
    value
}

fn parse_remote_host_path(remote: &str) -> Option<(String, String)> {
    let remote = remote.trim();
    let (scheme, host, path) = if let Some(rest) = remote.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        ("https", host, path)
    } else {
        let (scheme, rest) = if let Some(rest) = remote.strip_prefix("https://") {
            ("https", rest)
        } else if let Some(rest) = remote.strip_prefix("http://") {
            ("http", rest)
        } else {
            let rest = remote.strip_prefix("ssh://")?;
            ("https", rest)
        };
        let authority_end = rest.find('/')?;
        let authority = &rest[..authority_end];
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let host = host.split(':').next().unwrap_or(host);
        (scheme, host, &rest[authority_end + 1..])
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = path
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    Some((format!("{scheme}://{host}/{path}"), host))
}

pub fn remote_web_url(remote: &str) -> Option<String> {
    parse_remote_host_path(remote).map(|(url, _)| url)
}

pub fn commit_url_from_remote(remote: &str, oid: &[u8; 20]) -> Option<String> {
    let (base_url, host) = parse_remote_host_path(remote)?;
    let commit_path = if host == "github.com" || host.contains("github.") {
        "commit"
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        "-/commit"
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        "commits"
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        "commit"
    } else {
        return None;
    };
    Some(format!("{base_url}/{commit_path}/{}", format_oid_hex(oid)))
}

pub fn tag_url_from_remote(remote: &str, tag: &str) -> Option<String> {
    let tag = tag.trim();
    if tag.is_empty() {
        return None;
    }
    let (base_url, host) = parse_remote_host_path(remote)?;
    if host == "github.com" || host.contains("github.") {
        Some(format!("{base_url}/releases/tag/{tag}"))
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        Some(format!("{base_url}/-/tags/{tag}"))
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        Some(format!("{base_url}/src/{tag}"))
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        Some(format!("{base_url}?version=GT{tag}"))
    } else {
        None
    }
}

pub fn branch_url_from_remote(remote: &str, branch: &str) -> Option<String> {
    let branch = branch.trim();
    if branch.is_empty() {
        return None;
    }
    let (base_url, host) = parse_remote_host_path(remote)?;
    if host == "github.com" || host.contains("github.") {
        Some(format!("{base_url}/tree/{branch}"))
    } else if host == "gitlab.com" || host.contains("gitlab.") {
        Some(format!("{base_url}/-/tree/{branch}"))
    } else if host == "bitbucket.org" || host.contains("bitbucket.") {
        Some(format!("{base_url}/src/{branch}"))
    } else if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        Some(format!("{base_url}?version=GB{branch}"))
    } else {
        None
    }
}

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
