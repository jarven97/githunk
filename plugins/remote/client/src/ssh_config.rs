use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const MAX_INCLUDE_DEPTH: usize = 4;

/// A concrete host entry parsed from `~/.ssh/config` (or an included config file).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
    pub proxy_jump: Option<String>,
    pub source_file: Option<PathBuf>,
}

impl SshConfigHost {
    /// Returns a compact human-readable subtitle such as `user@host:2222`.
    pub fn display_subtitle(&self) -> Option<String> {
        let host = self.host_name.as_deref().unwrap_or(self.alias.as_str());
        let mut out = String::new();
        if let Some(user) = self.user.as_deref().filter(|u| !u.is_empty()) {
            out.push_str(user);
            out.push('@');
        }
        out.push_str(host);
        if let Some(port) = self.port.filter(|&p| p != 22) {
            out.push(':');
            out.push_str(&port.to_string());
        }
        if out == self.alias { None } else { Some(out) }
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Returns the default path to the user's `~/.ssh/config`.
pub fn ssh_config_path() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".ssh").join("config"))
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

/// Loads all concrete (non-wildcard, non-negated) `Host` entries from `~/.ssh/config`.
/// Returns an empty list if the file does not exist or cannot be read.
pub fn load_ssh_config_hosts() -> Vec<SshConfigHost> {
    let Some(path) = ssh_config_path() else {
        return Vec::new();
    };
    let Ok(content) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let base_dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    parse_ssh_config(&content, &base_dir, Some(&path), 0)
}

/// Parses OpenSSH config content, expanding `Include` directives up to a bounded depth,
/// filtering out wildcard/negation `Host` patterns (`*`, `?`, `!`), and deduplicating
/// aliases (first occurrence wins).
pub fn parse_ssh_config(
    content: &str,
    base_dir: &Path,
    source_file: Option<&Path>,
    depth: usize,
) -> Vec<SshConfigHost> {
    let mut hosts = Vec::new();
    let mut seen = HashSet::new();
    parse_ssh_config_inner(content, base_dir, source_file, depth, &mut seen, &mut hosts);
    hosts
}

fn parse_ssh_config_inner(
    content: &str,
    base_dir: &Path,
    source_file: Option<&Path>,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<SshConfigHost>,
) {
    let mut active_indices: Vec<usize> = Vec::new();

    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_key_value(line) else {
            continue;
        };
        let key_lower = key.to_ascii_lowercase();
        match key_lower.as_str() {
            "include" => {
                if depth >= MAX_INCLUDE_DEPTH {
                    continue;
                }
                for token in split_tokens(value) {
                    for include_path in resolve_include_paths(&token, base_dir) {
                        if let Ok(included) = fs::read_to_string(&include_path) {
                            let child_base = include_path
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or_else(|| base_dir.to_path_buf());
                            parse_ssh_config_inner(
                                &included,
                                &child_base,
                                Some(&include_path),
                                depth + 1,
                                seen,
                                out,
                            );
                        }
                    }
                }
            }
            "match" => {
                // Stop applying subsequent directives to the previous Host block.
                active_indices.clear();
            }
            "host" => {
                active_indices.clear();
                for token in split_tokens(value) {
                    if !is_concrete_host_pattern(&token) {
                        continue;
                    }
                    if seen.insert(token.clone()) {
                        let idx = out.len();
                        out.push(SshConfigHost {
                            alias: token,
                            host_name: None,
                            user: None,
                            port: None,
                            identity_file: None,
                            proxy_jump: None,
                            source_file: source_file.map(Path::to_path_buf),
                        });
                        active_indices.push(idx);
                    }
                }
            }
            "hostname" => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    for &idx in &active_indices {
                        if out[idx].host_name.is_none() {
                            out[idx].host_name = Some(val.clone());
                        }
                    }
                }
            }
            "user" => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    for &idx in &active_indices {
                        if out[idx].user.is_none() {
                            out[idx].user = Some(val.clone());
                        }
                    }
                }
            }
            "port" => {
                if let Ok(port) = unquote(value.trim()).parse::<u16>()
                    && port > 0
                {
                    for &idx in &active_indices {
                        if out[idx].port.is_none() {
                            out[idx].port = Some(port);
                        }
                    }
                }
            }
            "identityfile" => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    let expanded = expand_tilde(&val);
                    for &idx in &active_indices {
                        if out[idx].identity_file.is_none() {
                            out[idx].identity_file = Some(expanded.clone());
                        }
                    }
                }
            }
            "proxyjump" => {
                let val = unquote(value.trim());
                if !val.is_empty() {
                    for &idx in &active_indices {
                        if out[idx].proxy_jump.is_none() {
                            out[idx].proxy_jump = Some(val.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn is_concrete_host_pattern(pattern: &str) -> bool {
    !pattern.is_empty()
        && !pattern.starts_with('!')
        && !pattern.contains('*')
        && !pattern.contains('?')
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let split_idx = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..split_idx].trim();
    let rest = line[split_idx..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim_start();
    if key.is_empty() || rest.is_empty() {
        return None;
    }
    Some((key, rest))
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn unquote(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

fn resolve_include_paths(pattern: &str, base_dir: &Path) -> Vec<PathBuf> {
    let raw = expand_tilde(pattern);
    let full = if raw.is_absolute() {
        raw
    } else {
        base_dir.join(raw)
    };
    let full_str = full.to_string_lossy();
    if !full_str.contains('*') && !full_str.contains('?') {
        return vec![full];
    }
    let Some(parent) = full.parent() else {
        return Vec::new();
    };
    let Some(file_glob) = full.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut matched: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|name| simple_glob_match(file_glob, name))
        })
        .collect();
    matched.sort();
    matched
}

fn simple_glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Appends a new `Host` block to `~/.ssh/config` after checking for duplicates and
/// enforcing `0700` on `~/.ssh` and `0600` on `~/.ssh/config` (Unix).
pub fn append_ssh_config_host(entry: &SshConfigHost) -> io::Result<PathBuf> {
    let path = ssh_config_path().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "could not determine user home directory for ~/.ssh/config",
        )
    })?;
    append_ssh_config_host_to(&path, entry)
}

/// Appends a new `Host` block to the given SSH config file path.
pub fn append_ssh_config_host_to(path: &Path, entry: &SshConfigHost) -> io::Result<PathBuf> {
    let alias = entry.alias.trim();
    if alias.is_empty()
        || !is_concrete_host_pattern(alias)
        || alias.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid SSH host alias: {alias:?}"),
        ));
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }

    let existing = fs::read_to_string(path).unwrap_or_default();
    let base_dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let existing_hosts = parse_ssh_config(&existing, &base_dir, Some(path), 0);
    if existing_hosts.iter().any(|h| h.alias == alias) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("SSH config already contains Host {alias}"),
        ));
    }

    fn validate_ssh_value(field: &str, value: &str, allow_spaces: bool) -> io::Result<()> {
        if value.chars().any(|c| {
            c.is_control() || c == '\0' || (!allow_spaces && c.is_whitespace()) || c == '"'
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid characters in SSH {field}: {value:?}"),
            ));
        }
        Ok(())
    }

    let mut block = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        block.push('\n');
    }
    if !existing.trim().is_empty() {
        block.push('\n');
    }
    block.push_str(&format!("Host {alias}\n"));
    if let Some(host_name) = entry
        .host_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        validate_ssh_value("HostName", host_name, false)?;
        block.push_str(&format!("    HostName {host_name}\n"));
    }
    if let Some(user) = entry
        .user
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        validate_ssh_value("User", user, false)?;
        block.push_str(&format!("    User {user}\n"));
    }
    if let Some(port) = entry.port.filter(|&p| p > 0) {
        block.push_str(&format!("    Port {port}\n"));
    }
    if let Some(identity) = &entry.identity_file {
        let s = identity.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            validate_ssh_value("IdentityFile", trimmed, true)?;
            if trimmed.contains(' ') {
                block.push_str(&format!("    IdentityFile \"{trimmed}\"\n"));
            } else {
                block.push_str(&format!("    IdentityFile {trimmed}\n"));
            }
        }
    }
    if let Some(proxy_jump) = entry
        .proxy_jump
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        validate_ssh_value("ProxyJump", proxy_jump, false)?;
        block.push_str(&format!("    ProxyJump {proxy_jump}\n"));
    }

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(block.as_bytes())?;
    file.flush()?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }

    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ssh_config_filters_wildcards_deduplicates_and_parses_fields() {
        let sample = r#"
# Global defaults should be ignored
Host *
    ServerAliveInterval 60

Host dev-box !excluded prod-*
    HostName 10.0.0.42
    User jarven
    Port 2222
    IdentityFile ~/.ssh/id_ed25519
    ProxyJump bastion

Host staging
    HostName=staging.example.com
    User=deploy

# Duplicate alias should not override first definition
Host dev-box
    HostName 10.0.0.99
"#;
        let hosts = parse_ssh_config(sample, Path::new("/tmp"), None, 0);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "dev-box");
        assert_eq!(hosts[0].host_name.as_deref(), Some("10.0.0.42"));
        assert_eq!(hosts[0].user.as_deref(), Some("jarven"));
        assert_eq!(hosts[0].port, Some(2222));
        assert!(hosts[0].identity_file.is_some());
        assert_eq!(hosts[0].proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(
            hosts[0].display_subtitle().as_deref(),
            Some("jarven@10.0.0.42:2222")
        );

        assert_eq!(hosts[1].alias, "staging");
        assert_eq!(hosts[1].host_name.as_deref(), Some("staging.example.com"));
        assert_eq!(hosts[1].user.as_deref(), Some("deploy"));
    }

    #[test]
    fn parse_ssh_config_expands_include_glob_with_depth_limit() {
        let dir =
            std::env::temp_dir().join(format!("githunk-ssh-config-inc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let conf_d = dir.join("config.d");
        fs::create_dir_all(&conf_d).unwrap();
        fs::write(
            conf_d.join("work.conf"),
            "Host work-gpu\n  HostName gpu.internal\n  User ml\n",
        )
        .unwrap();
        // Self-including file should stop at MAX_INCLUDE_DEPTH without infinite recursion.
        fs::write(
            conf_d.join("loop.conf"),
            "Include loop.conf\nHost loop-box\n  HostName loop.local\n",
        )
        .unwrap();

        let root_content = "Include config.d/*.conf\nHost local-vm\n  HostName 127.0.0.1\n";
        let hosts = parse_ssh_config(root_content, &dir, None, 0);
        let aliases: Vec<&str> = hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(aliases, vec!["loop-box", "work-gpu", "local-vm"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_ssh_config_host_writes_block_prevents_duplicates_and_sets_permissions() {
        let dir =
            std::env::temp_dir().join(format!("githunk-ssh-config-append-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg_path = dir.join("ssh").join("config");

        let entry = SshConfigHost {
            alias: "my-prod".to_owned(),
            host_name: Some("192.168.1.10".to_owned()),
            user: Some("ubuntu".to_owned()),
            port: Some(2200),
            identity_file: Some(PathBuf::from("~/.ssh/prod_key")),
            proxy_jump: None,
            source_file: None,
        };

        append_ssh_config_host_to(&cfg_path, &entry).unwrap();
        let written = fs::read_to_string(&cfg_path).unwrap();
        assert!(written.contains("Host my-prod"));
        assert!(written.contains("HostName 192.168.1.10"));
        assert!(written.contains("User ubuntu"));
        assert!(written.contains("Port 2200"));
        assert!(written.contains("IdentityFile ~/.ssh/prod_key"));

        // Re-appending the same alias must fail with AlreadyExists.
        let dup_err = append_ssh_config_host_to(&cfg_path, &entry).unwrap_err();
        assert_eq!(dup_err.kind(), io::ErrorKind::AlreadyExists);

        // Newline injection in any SSH config field must be rejected.
        let injected = SshConfigHost {
            alias: "evil-prod".to_owned(),
            host_name: Some("192.168.1.10\nProxyCommand sh -c id".to_owned()),
            user: Some("ubuntu".to_owned()),
            port: Some(22),
            identity_file: None,
            proxy_jump: None,
            source_file: None,
        };
        assert_eq!(
            append_ssh_config_host_to(&cfg_path, &injected)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        let injected_jump = SshConfigHost {
            alias: "evil-jump".to_owned(),
            host_name: Some("10.0.0.1".to_owned()),
            user: Some("root".to_owned()),
            port: None,
            identity_file: None,
            proxy_jump: Some("bastion\nLocalCommand id".to_owned()),
            source_file: None,
        };
        assert_eq!(
            append_ssh_config_host_to(&cfg_path, &injected_jump)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&cfg_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
