//! A cached copy of the login shell environment.
//!
//! Git commands run with the environment of a login shell, because a GUI
//! application is not started with the user's `PATH`. Reading that environment
//! costs a full shell startup (~0.5s on a machine with a plugin-heavy `zshrc`),
//! which used to be paid before the first repository could even start loading.
//!
//! The environment is written to disk once it has been captured, so the next
//! launch can restore repositories immediately and refresh the cache in the
//! background.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_git_core::ShellEnvironment;
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "shell-env.json";
const VERSION: u8 = 1;

/// The shell-supplied variables that decide where git is found and how it
/// formats text. Volatile session sockets (`SSH_AUTH_SOCK`) and IDE-injected
/// askpass helpers (`GIT_ASKPASS`, `SSH_ASKPASS`) are intentionally excluded
/// so stale sockets or external askpass scripts cannot stall git commands.
const CACHED_VARIABLES: &[&str] = &["PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE"];

#[derive(Debug, Deserialize, Serialize)]
struct Record {
    version: u8,
    /// The shell the environment was read from; a different shell means the
    /// cached `PATH` and friends belong to a shell that is no longer used.
    shell: PathBuf,
    variables: BTreeMap<String, String>,
}

pub(crate) fn default_path() -> PathBuf {
    crate::settings::default_path()
        .parent()
        .map(|directory| directory.join(FILE_NAME))
        .unwrap_or_else(|| PathBuf::from(FILE_NAME))
}

/// Reads the environment cached for `shell`, if it is still usable.
pub(crate) fn load(path: &Path, shell: &Path) -> Option<ShellEnvironment> {
    let text = std::fs::read_to_string(path).ok()?;
    let record = match serde_json::from_str::<Record>(&text) {
        Ok(record) => record,
        Err(error) => {
            log::warn!("Could not parse {}: {error}", path.display());
            return None;
        }
    };
    if record.version != VERSION || record.shell != shell {
        return None;
    }
    let variables = record
        .variables
        .into_iter()
        .collect::<HashMap<String, String>>();
    (!variables.is_empty()).then(|| ShellEnvironment(Arc::new(variables)))
}

pub(crate) fn save(
    path: &Path,
    shell: &Path,
    environment: &ShellEnvironment,
) -> std::io::Result<()> {
    let record = Record {
        version: VERSION,
        shell: shell.to_path_buf(),
        variables: environment
            .0
            .iter()
            .filter(|(name, _)| CACHED_VARIABLES.contains(&name.as_str()))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    };
    crate::settings::save_json(path, &record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_path() -> PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "githunk-shell-env-{}-{timestamp}.json",
            std::process::id()
        ))
    }

    fn environment(pairs: &[(&str, &str)]) -> ShellEnvironment {
        ShellEnvironment(Arc::new(
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        ))
    }

    #[test]
    fn a_captured_environment_round_trips() {
        let path = test_path();
        let shell = Path::new("/bin/zsh");
        let captured = environment(&[("PATH", "/opt/homebrew/bin:/usr/bin"), ("HOME", "/home/x")]);

        save(&path, shell, &captured).expect("save shell environment");
        let loaded = load(&path, shell).expect("load shell environment");

        assert_eq!(&*loaded.0, &*captured.0);
        std::fs::remove_file(path).expect("remove shell environment");
    }

    #[test]
    fn only_the_variables_git_needs_are_written_to_disk() {
        let path = test_path();
        let shell = Path::new("/bin/zsh");
        let captured = environment(&[
            ("PATH", "/opt/homebrew/bin:/usr/bin"),
            ("SSH_AUTH_SOCK", "/tmp/agent.sock"),
            ("GIT_ASKPASS", "/tmp/ide-askpass.sh"),
            ("SSH_ASKPASS", "/tmp/ide-ssh-askpass.sh"),
            ("AWS_SECRET_ACCESS_KEY", "secret"),
            ("GITHUB_TOKEN", "ghp_secret"),
        ]);

        save(&path, shell, &captured).expect("save shell environment");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read shell environment"))
                .expect("parse shell environment");

        let variables = saved["variables"].as_object().expect("variables object");
        assert!(variables.contains_key("PATH"));
        assert!(!variables.contains_key("SSH_AUTH_SOCK"));
        assert!(!variables.contains_key("GIT_ASKPASS"));
        assert!(!variables.contains_key("SSH_ASKPASS"));
        assert!(!variables.contains_key("AWS_SECRET_ACCESS_KEY"));
        assert!(!variables.contains_key("GITHUB_TOKEN"));

        let loaded = load(&path, shell).expect("load shell environment");
        assert_eq!(
            loaded.0.get("PATH").map(String::as_str),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        std::fs::remove_file(path).expect("remove shell environment");
    }

    #[test]
    fn an_environment_for_another_shell_is_ignored() {
        let path = test_path();
        save(
            &path,
            Path::new("/bin/zsh"),
            &environment(&[("PATH", "/usr/bin")]),
        )
        .expect("save shell environment");

        assert!(load(&path, Path::new("/bin/bash")).is_none());
        std::fs::remove_file(path).expect("remove shell environment");
    }

    #[test]
    fn missing_and_corrupt_caches_are_ignored() {
        let path = test_path();
        assert!(load(&path, Path::new("/bin/zsh")).is_none());

        std::fs::write(&path, b"{not json").expect("write corrupt cache");
        assert!(load(&path, Path::new("/bin/zsh")).is_none());

        std::fs::write(&path, br#"{"version":1,"shell":"/bin/zsh","variables":{}}"#)
            .expect("write empty cache");
        assert!(load(&path, Path::new("/bin/zsh")).is_none());
        std::fs::remove_file(path).expect("remove shell environment");
    }

    #[test]
    fn the_default_path_sits_next_to_the_settings_file() {
        let settings = crate::settings::default_path();
        assert_eq!(
            default_path(),
            settings
                .parent()
                .expect("settings directory")
                .join(FILE_NAME)
        );
    }
}
