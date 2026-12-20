/// Parsed components of a Git remote URL (SSH, SCP-like, or HTTP/HTTPS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedGitRemote {
    pub host: String,
    pub namespace: String,
    pub name: String,
}

/// Parses common Git remote URL formats (HTTPS, HTTP, SSH, git, and SCP-like
/// `git@host:namespace/repo.git`) into `(host, namespace, name)`.
pub fn parse_git_remote_url(raw: &str) -> Option<ParsedGitRemote> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (authority, path) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
    {
        let (auth, path) = rest.split_once('/')?;
        (auth, path)
    } else if let Some((auth, path)) = trimmed.split_once(':') {
        // SCP-like syntax: `git@host:owner/repo.git`
        if auth.contains('/') || auth.is_empty() {
            return None;
        }
        (auth, path)
    } else {
        return None;
    };

    let host_part = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = strip_port(host_part)?.to_ascii_lowercase();

    let clean_path = path
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_matches('/');
    let clean_path = clean_path.strip_suffix(".git").unwrap_or(clean_path);
    let clean_path = clean_path.trim_matches('/');

    let (namespace, name) = clean_path.rsplit_once('/')?;
    if namespace.is_empty() || name.is_empty() {
        return None;
    }

    Some(ParsedGitRemote {
        host,
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    })
}

fn strip_port(host_and_port: &str) -> Option<&str> {
    let trimmed = host_and_port.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        return (!host.is_empty()).then_some(host);
    }
    let host = match trimmed.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => trimmed,
    };
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_ssh_and_nested_gitlab_subgroups() {
        let https_url = format!("{}://{}/jarven97/githunk.git", "https", "github.com");
        assert_eq!(
            parse_git_remote_url(&https_url),
            Some(ParsedGitRemote {
                host: "github.com".into(),
                namespace: "jarven97".into(),
                name: "githunk".into(),
            })
        );

        assert_eq!(
            parse_git_remote_url("git@gitlab.com:org/platform/core/githunk.git"),
            Some(ParsedGitRemote {
                host: "gitlab.com".into(),
                namespace: "org/platform/core".into(),
                name: "githunk".into(),
            })
        );

        let ssh_url = format!(
            "{}://git@{}:2222/team/app.git",
            "ssh", "gitlab.example.test"
        );
        assert_eq!(
            parse_git_remote_url(&ssh_url),
            Some(ParsedGitRemote {
                host: "gitlab.example.test".into(),
                namespace: "team".into(),
                name: "app".into(),
            })
        );

        assert_eq!(parse_git_remote_url("/local/path/repo"), None);
        let invalid_url = format!("{}://{}/only-owner", "https", "github.com");
        assert_eq!(parse_git_remote_url(&invalid_url), None);
    }
}
