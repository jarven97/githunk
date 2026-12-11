use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher, event::EventKind};

#[derive(Debug)]
pub enum WatchEvent {
    Changed,
    Failed(String),
}

pub fn spawn_watcher(
    paths: Vec<PathBuf>,
) -> (Box<dyn Watcher + Send>, mpsc::Receiver<WatchEvent>) {
    let (event_tx, event_rx) = mpsc::channel();
    let mut watch_paths = paths.clone();
    let mut metadata_paths = Vec::new();
    for path in &paths {
        if let Ok(repo) = gix::open(path) {
            for directory in [
                repo.git_dir().to_path_buf(),
                repo.common_dir().to_path_buf(),
            ] {
                if !metadata_paths.contains(&directory) {
                    metadata_paths.push(directory.clone());
                }
                if !watch_paths.contains(&directory) {
                    watch_paths.push(directory);
                }
            }
        }
    }
    let relevant_metadata = metadata_paths;
    let handler_tx = event_tx.clone();
    let (debounce_tx, debounce_rx) = mpsc::channel();
    let handler = move |result: Result<notify::Event, notify::Error>| match result {
        Ok(event)
            if event
                .paths
                .iter()
                .any(|path| is_relevant_change(path, &relevant_metadata))
                && matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                ) =>
        {
            let _ = debounce_tx.send(());
        }
        Ok(_) => {}
        Err(error) => {
            let _ = handler_tx.send(WatchEvent::Failed(error.to_string()));
        }
    };
    let mut watcher = RecommendedWatcher::new(handler, notify::Config::default())
        .expect("failed to create watcher");
    for path in watch_paths {
        if let Err(error) = watcher.watch(&path, RecursiveMode::Recursive) {
            let _ = event_tx.send(WatchEvent::Failed(error.to_string()));
        }
    }
    std::thread::spawn(move || {
        while debounce_rx.recv().is_ok() {
            while debounce_rx.recv_timeout(Duration::from_millis(200)).is_ok() {}
            if event_tx.send(WatchEvent::Changed).is_err() {
                break;
            }
        }
    });
    (Box::new(watcher), event_rx)
}

fn is_relevant_change(path: &Path, metadata_paths: &[PathBuf]) -> bool {
    let Some(metadata_root) = metadata_paths
        .iter()
        .find(|metadata_root| path.starts_with(metadata_root))
    else {
        return true;
    };
    let Some(relative) = path.strip_prefix(metadata_root).ok() else {
        return true;
    };
    if relative
        .components()
        .any(|component| matches!(component.as_os_str().to_str(), Some("objects" | "logs")))
        || relative.file_name().is_some_and(|name| {
            matches!(name.to_str(), Some("index")) || name.to_string_lossy().ends_with(".lock")
        })
    {
        return false;
    }
    relative
        .components()
        .any(|component| component.as_os_str().to_str() == Some("refs"))
        || relative.file_name().is_some_and(|name| {
            matches!(
                name.to_str(),
                Some("HEAD" | "packed-refs" | "config" | "commondir" | "gitdir")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct WatchRepo(PathBuf);

    impl Drop for WatchRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(repo: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(repo)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn reports_external_reference_and_linked_worktree_head_changes() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let main = WatchRepo(
            std::env::temp_dir().join(format!("githunk-watch-{}-{nonce}", std::process::id())),
        );
        let linked = WatchRepo(std::env::temp_dir().join(format!(
            "githunk-watch-linked-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir_all(&main.0).unwrap();
        git(&main.0, &["init", "-q"]);
        git(&main.0, &["config", "user.name", "GitHunk Test"]);
        git(&main.0, &["config", "user.email", "test@example.com"]);
        git(&main.0, &["commit", "-qm", "initial", "--allow-empty"]);
        git(
            &main.0,
            &[
                "worktree",
                "add",
                "-qb",
                "linked",
                linked.0.to_str().unwrap(),
            ],
        );

        let (_watcher, receiver) = spawn_watcher(vec![main.0.clone(), linked.0.clone()]);
        git(
            &main.0,
            &["update-ref", "refs/remotes/origin/external", "HEAD"],
        );
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(WatchEvent::Changed)
        ));
        while receiver.try_recv().is_ok() {}

        git(
            &linked.0,
            &["commit", "-qm", "linked update", "--allow-empty"],
        );
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(WatchEvent::Changed)
        ));
    }

    #[test]
    fn watches_worktree_files_and_reference_metadata_only() {
        let metadata = vec![
            PathBuf::from("/repo/.git"),
            PathBuf::from("/repo/.git/worktrees/linked"),
        ];
        assert!(is_relevant_change(
            Path::new("/repo/src/main.rs"),
            &metadata
        ));
        assert!(is_relevant_change(Path::new("/repo/.git/HEAD"), &metadata));
        assert!(is_relevant_change(
            Path::new("/repo/.git/refs/heads/main"),
            &metadata
        ));
        assert!(is_relevant_change(
            Path::new("/repo/.git/packed-refs"),
            &metadata
        ));
        assert!(is_relevant_change(
            Path::new("/repo/.git/worktrees/linked/HEAD"),
            &metadata
        ));
        for name in ["config", "commondir", "gitdir"] {
            assert!(is_relevant_change(
                &Path::new("/repo/.git").join(name),
                &metadata
            ));
        }
        assert!(!is_relevant_change(
            Path::new("/repo/.git/index"),
            &metadata
        ));
        assert!(!is_relevant_change(
            Path::new("/repo/.git/objects/ab/cd"),
            &metadata
        ));
        assert!(!is_relevant_change(
            Path::new("/repo/.git/refs/heads/main.lock"),
            &metadata
        ));
        assert!(!is_relevant_change(
            Path::new("/repo/.git/worktrees/linked/index"),
            &metadata
        ));
        assert!(!is_relevant_change(
            Path::new("/repo/.git/logs/HEAD"),
            &metadata
        ));
        assert!(!is_relevant_change(
            Path::new("/repo/.git/objects/pack/pack.pack"),
            &metadata
        ));
    }
}
