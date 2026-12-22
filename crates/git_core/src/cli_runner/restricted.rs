use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const RESTRICTED_OVERRIDE_CACHE_CAP: usize = 16;

struct CachedRestrictedOverrides {
    dir: PathBuf,
    common_dir: PathBuf,
    config_path: PathBuf,
    config_stamp: Option<(SystemTime, u64)>,
    worktree_config_path: PathBuf,
    worktree_config_stamp: Option<(SystemTime, u64)>,
    flags: Vec<String>,
    blocked_reason: Option<String>,
}

fn override_cache() -> &'static Mutex<Vec<CachedRestrictedOverrides>> {
    static CACHE: OnceLock<Mutex<Vec<CachedRestrictedOverrides>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::with_capacity(RESTRICTED_OVERRIDE_CACHE_CAP)))
}

fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub(crate) fn evict_restricted_cache(work_dir: &Path, common_dir: Option<&Path>) {
    let mut entries = override_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    entries.retain(|entry| {
        entry.dir != work_dir && common_dir.is_none_or(|cd| entry.common_dir != cd)
    });
}

fn is_safe_subsection_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['\0', '=', '\r', '\n'])
}

/// Returns per-repository `-c` overrides neutralizing repo-local config keys
/// that can execute arbitrary commands (credentials, remotes, submodules, diff
/// drivers/textconv, merge drivers, and custom filters), cached by
/// `(dir, .git/config stamp)` so spawning restricted Git commands avoids
/// re-parsing `.git/config` on every invocation.
pub(super) fn restricted_repo_overrides(dir: &Path) -> Result<Vec<String>, String> {
    {
        let mut entries = override_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(pos) = entries.iter().position(|e| e.dir == dir) {
            let fresh = file_stamp(&entries[pos].config_path) == entries[pos].config_stamp
                && file_stamp(&entries[pos].worktree_config_path)
                    == entries[pos].worktree_config_stamp;
            if fresh {
                let entry = entries.remove(pos);
                let res = match &entry.blocked_reason {
                    Some(reason) => Err(reason.clone()),
                    None => Ok(entry.flags.clone()),
                };
                entries.push(entry);
                return res;
            }
            entries.remove(pos);
        }
    }

    let Ok(repo) = crate::open_repo_uncached(dir) else {
        return Ok(Vec::new());
    };
    let common_dir = repo.common_dir().to_path_buf();
    let config_path = common_dir.join("config");
    let config_stamp = file_stamp(&config_path);
    let worktree_config_path = repo.git_dir().join("config.worktree");
    let worktree_config_stamp = file_stamp(&worktree_config_path);
    let (flags, blocked_reason) = collect_restricted_flags(&repo);

    let res = match &blocked_reason {
        Some(reason) => Err(reason.clone()),
        None => Ok(flags.clone()),
    };

    {
        let mut entries = override_cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(pos) = entries.iter().position(|e| e.dir == dir) {
            entries.remove(pos);
        } else if entries.len() >= RESTRICTED_OVERRIDE_CACHE_CAP {
            entries.remove(0);
        }
        entries.push(CachedRestrictedOverrides {
            dir: dir.to_path_buf(),
            common_dir,
            config_path,
            config_stamp,
            worktree_config_path,
            worktree_config_stamp,
            flags,
            blocked_reason,
        });
    }
    res
}

fn collect_restricted_flags(repo: &gix::Repository) -> (Vec<String>, Option<String>) {
    let mut flags = Vec::new();
    let mut blocked_reason: Option<String> = None;
    let config = repo.config_snapshot();
    let plumbing = config.plumbing();
    let is_repo_local = |source: gix::config::Source| {
        matches!(
            source,
            gix::config::Source::Local | gix::config::Source::Worktree
        )
    };
    let has_local_value = |section: &str, key: &str| {
        plumbing
            .sections_by_name(section)
            .into_iter()
            .flatten()
            .filter(|s| s.header().subsection_name().is_none() && is_repo_local(s.meta().source))
            .any(|s| s.value(key).is_some())
    };
    let mut push_override = |kv: String| {
        flags.push("-c".to_owned());
        flags.push(kv);
    };
    let mut block_subsection = |section: &str| {
        if blocked_reason.is_none() {
            blocked_reason = Some(format!(
                "repository config contains un-neutralizable dangerous subsection in [{section}]"
            ));
        }
    };

    if has_local_value("core", "sshCommand") {
        push_override("core.sshCommand=false".to_owned());
    }
    if has_local_value("credential", "helper") {
        push_override("credential.helper=".to_owned());
    }
    if let Some(sections) = plumbing.sections_by_name("credential") {
        let mut seen = HashSet::new();
        for section in sections {
            if !is_repo_local(section.meta().source) || section.value("helper").is_none() {
                continue;
            }
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            if !is_safe_subsection_name(&name) {
                block_subsection("credential");
                continue;
            }
            if seen.insert(name.clone()) {
                push_override(format!("credential.{name}.helper="));
            }
        }
    }
    if let Some(sections) = plumbing.sections_by_name("remote") {
        let mut seen = HashSet::new();
        for section in sections {
            if !is_repo_local(section.meta().source) {
                continue;
            }
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            let has_dangerous =
                section.value("uploadpack").is_some() || section.value("receivepack").is_some();
            if !is_safe_subsection_name(&name) {
                if has_dangerous {
                    block_subsection("remote");
                }
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            if section.value("uploadpack").is_some() {
                push_override(format!("remote.{name}.uploadpack=git-upload-pack"));
            }
            if section.value("receivepack").is_some() {
                push_override(format!("remote.{name}.receivepack=git-receive-pack"));
            }
        }
    }
    if let Some(sections) = plumbing.sections_by_name("submodule") {
        let mut seen = HashSet::new();
        for section in sections {
            if !is_repo_local(section.meta().source) {
                continue;
            }
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            if !is_safe_subsection_name(&name) {
                if section.value("update").is_some() {
                    block_subsection("submodule");
                }
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            if section.value("update").is_some() {
                push_override(format!("submodule.{name}.update=none"));
            }
        }
    }
    if let Some(sections) = plumbing.sections_by_name("diff") {
        let mut seen = HashSet::new();
        for section in sections {
            if !is_repo_local(section.meta().source) {
                continue;
            }
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            let has_dangerous =
                section.value("command").is_some() || section.value("textconv").is_some();
            if !is_safe_subsection_name(&name) {
                if has_dangerous {
                    block_subsection("diff");
                }
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            if section.value("command").is_some() {
                push_override(format!("diff.{name}.command=false"));
            }
            if section.value("textconv").is_some() {
                push_override(format!("diff.{name}.textconv=false"));
            }
        }
    }
    if let Some(sections) = plumbing.sections_by_name("merge") {
        let mut seen = HashSet::new();
        for section in sections {
            if !is_repo_local(section.meta().source) {
                continue;
            }
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            if !is_safe_subsection_name(&name) {
                if section.value("driver").is_some() {
                    block_subsection("merge");
                }
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            if section.value("driver").is_some() {
                push_override(format!("merge.{name}.driver=false"));
            }
        }
    }
    if let Some(sections) = plumbing.sections_by_name("filter") {
        let mut seen = HashSet::new();
        for section in sections {
            let Some(sub) = section.header().subsection_name() else {
                continue;
            };
            let name = sub.to_string();
            if name.eq_ignore_ascii_case("lfs") {
                continue;
            }
            if !is_safe_subsection_name(&name) {
                if is_repo_local(section.meta().source)
                    && (section.value("clean").is_some()
                        || section.value("smudge").is_some()
                        || section.value("process").is_some())
                {
                    block_subsection("filter");
                }
                continue;
            }
            if !seen.insert(name.clone()) {
                continue;
            }
            push_override(format!("filter.{name}.clean="));
            push_override(format!("filter.{name}.smudge="));
            push_override(format!("filter.{name}.process="));
            push_override(format!("filter.{name}.required=false"));
        }
    }
    (flags, blocked_reason)
}
