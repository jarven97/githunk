use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(feature = "plugin-remote")]
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity};

use crate::app::{AppTabId, StartupConfig};

#[cfg(feature = "plugin-remote")]
fn with_app<R>(cx: &mut gpui_kit::VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

struct TestRepo {
    path: PathBuf,
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn run_git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn test_repo() -> TestRepo {
    let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("githunk-desktop-test-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create test repo dir");
    run_git(&path, &["init", "-b", "main"]);
    run_git(&path, &["config", "user.name", "Test User"]);
    run_git(&path, &["config", "user.email", "test@example.com"]);
    fs::write(path.join("README.md"), "# Test\n").expect("write README");
    run_git(&path, &["add", "README.md"]);
    run_git(&path, &["commit", "-m", "initial commit"]);
    TestRepo { path }
}

fn new_test_desktop_app(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::GitHunk>,
) -> crate::GitHunk {
    let mut app = crate::platform_host::new_desktop_app(
        StartupConfig {
            settings: crate::settings::AppSettings::default(),
            workspaces: crate::workspaces::WorkspaceStore::default(),
            keymap: crate::keymap::KeymapStore::default(),
        },
        window,
        cx,
    );
    app.mount_plugins(cx);
    app
}


mod window_and_pet;
mod mixed_local_and_ssh;
