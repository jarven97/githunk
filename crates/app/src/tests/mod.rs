use githunk_review_model::layout_graph;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use githunk_review_model::DiffRow;
use gpui_kit::component::Theme;
use gpui_kit::component::diff::DiffMode;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, Entity, Focusable, InputEvent, VisualContext};

use super::{
    ActiveDiff, AppTab, AppTabId, CommitGraphColumn, GitHunk, RecentRepositories, RepoTab,
    combine_change_diffs, custom_command_result_is_stale, layout_history_graph, rems,
    repository_tab_label, stage_all_changes, unstage_all_changes,
};
use crate::custom_commands::CustomCommand;
use crate::state::repo_tab::CenterView;
use crate::state::repo_tab::Comparison;
use crate::state::repo_tab::SidebarGroup;
use githunk_git_core::{
    CommitHistory, FileChange, FileDiff, GitCli, RepoSnapshot, ShellEnvironment, load_commit_files,
    load_history, load_history_page, load_snapshot,
};

mod bottom_panel;
mod commit_graph;
mod diff_and_commit;
mod sidebar;
mod tabs_and_worktree;

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

struct TestRepo {
    path: PathBuf,
    snapshot: RepoSnapshot,
    history: CommitHistory,
    graph: githunk_review_model::GraphLayout,
    commit_files: Vec<FileChange>,
    extra_paths: Vec<PathBuf>,
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        for path in &self.extra_paths {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn test_repo() -> TestRepo {
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-ui-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).expect("create test repository");
    let cli = GitCli::default();
    cli.run(&path, &["init", "-b", "main"])
        .expect("initialize test repository");
    cli.run(&path, &["config", "user.name", "GitHunk Tests"])
        .expect("configure test user.name");
    cli.run(&path, &["config", "user.email", "githunk@example.invalid"])
        .expect("configure test user.email");
    fs::write(path.join("notes.txt"), "one\n").expect("write notes");
    fs::write(path.join("README.md"), "readme\n").expect("write readme");
    cli.run(&path, &["add", "."]).expect("stage initial files");
    cli.output(
        &path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Initial commit",
        ],
        None,
    )
    .expect("create initial commit");
    fs::write(path.join("notes.txt"), "one\ntwo\n").expect("modify notes");
    fs::write(path.join("README.md"), "readme\nupdated\n").expect("modify readme");

    let snapshot = load_snapshot(&path, &cli).expect("load test snapshot");
    let context = snapshot.context.clone();
    let history = load_history(&context, &cli).expect("load test history");
    let graph = layout_graph(history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = history.head.expect("test repository has a commit");
    let commit_files = load_commit_files(&context, &cli, oid).expect("load commit files");
    TestRepo {
        path,
        snapshot,
        history,
        graph,
        commit_files,
        extra_paths: Vec::new(),
    }
}

fn test_repo_with_parent() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\n")
        .expect("write second commit content");
    cli.run(&repo.path, &["add", "notes.txt"])
        .expect("stage second commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Second commit",
        ],
        None,
    )
    .expect("create second commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload test history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("test repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
    repo
}

/// Third commit on top of [`test_repo_with_parent`], touching a file of its
/// own so dropping or reordering the middle commit applies cleanly.
fn test_repo_with_three_commits() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::write(repo.path.join("extra.txt"), "extra\n").expect("write third commit content");
    cli.run(&repo.path, &["add", "extra.txt"])
        .expect("stage third commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Third commit",
        ],
        None,
    )
    .expect("create third commit");
    reload_test_repo(&mut repo);
    repo
}

/// [`test_repo_with_parent`] plus a local bare `origin`, so remote
/// operations run against a real repository without a network.
fn test_repo_with_remote() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    let remote = repo.path.with_extension("remote.git");
    let _ = fs::remove_dir_all(&remote);
    cli.run(
        &repo.path,
        &[
            "init",
            "--bare",
            remote.to_str().expect("utf-8 remote path"),
        ],
    )
    .expect("create bare remote");
    cli.run(
        &repo.path,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("utf-8 remote path"),
        ],
    )
    .expect("add the remote");
    cli.run(&repo.path, &["push", "-u", "origin", "main"])
        .expect("publish main");
    repo.extra_paths.push(remote);
    reload_test_repo(&mut repo);
    repo
}

fn remote_of(repo: &TestRepo) -> &std::path::Path {
    repo.extra_paths.last().expect("the test repo has a remote")
}

/// Three commits that all edit the same lines, so rewriting the middle one
/// stops on a conflict exactly like a real repository would.
fn test_repo_with_conflicting_commits() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nfour\n")
        .expect("write third commit content");
    cli.run(&repo.path, &["add", "notes.txt"])
        .expect("stage third commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Third commit",
        ],
        None,
    )
    .expect("create third commit");
    reload_test_repo(&mut repo);
    repo
}

fn reload_test_repo(repo: &mut TestRepo) {
    let cli = GitCli::default();
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload test history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("test repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
}

fn test_repo_with_directory_history() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src/nested")).expect("create nested source directory");
    fs::write(repo.path.join("src/one.rs"), "one\n").expect("write first source file");
    fs::write(repo.path.join("src/nested/two.rs"), "two\n").expect("write second source file");
    cli.run(&repo.path, &["add", "."])
        .expect("stage source directory");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Add source directory",
        ],
        None,
    )
    .expect("create source directory commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload source snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload source history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("source repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload source files");
    repo
}

fn unborn_repo() -> PathBuf {
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-unborn-ui-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).expect("create unborn test repository");
    let cli = GitCli::default();
    cli.run(&path, &["init", "-q", "-b", "main"])
        .expect("initialize unborn test repository");
    fs::write(path.join("first.txt"), "first\n").expect("write first file");
    cli.run(&path, &["add", "first.txt"])
        .expect("stage first file");
    path
}

fn sidebar_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    cli.run(&repo.path, &["branch", "feature/review"])
        .expect("create sidebar local branch");
    cli.run(&repo.path, &["tag", "v1.0.0"])
        .expect("create sidebar tag");
    cli.run(
        &repo.path,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    )
    .expect("create sidebar remote branch");
    cli.run(
        &repo.path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )
    .expect("create sidebar symbolic remote HEAD");
    cli.run(&repo.path, &["stash", "push", "-m", "WIP sidebar refs"])
        .expect("create sidebar stash");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload sidebar snapshot");
    repo
}

fn many_branch_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    for index in 0..40 {
        cli.run(
            &repo.path,
            &["branch", &format!("feature/branch-{index:02}")],
        )
        .expect("create many local branches");
    }
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload many-branch snapshot");
    repo
}

fn submodule_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let module = std::env::temp_dir().join(format!(
        "githunk-ui-module-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&module).expect("create module repository");
    cli.run(&module, &["init", "-b", "main"])
        .expect("initialize module repository");
    fs::write(module.join("module.txt"), "module\n").expect("write module file");
    cli.run(&module, &["add", "."]).expect("stage module file");
    cli.output(
        &module,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Module commit",
        ],
        None,
    )
    .expect("create module commit");
    let module_path = module.to_string_lossy().into_owned();
    cli.run(
        &repo.path,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            module_path.as_str(),
            "vendor/lib",
        ],
    )
    .expect("add submodule");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload submodule snapshot");
    repo.extra_paths.push(module);
    repo
}

fn search_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let commits = [
        ("notes.txt", "one\ntwo\nthree\n", "Add graph search"),
        (
            "notes.txt",
            "one\ntwo\nthree\nfour\n",
            "Improve graph lanes",
        ),
        ("README.md", "readme\ngraph colors\n", "Review graph colors"),
    ];
    for (path, content, message) in commits {
        fs::write(repo.path.join(path), content).expect("write search fixture");
        cli.run(&repo.path, &["add", "."])
            .expect("stage search fixture");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("create search fixture commit");
    }
    for index in 0..12 {
        fs::write(
            repo.path.join("notes.txt"),
            format!("one\ntwo\nrow-{index}\n"),
        )
        .expect("write search fixture row");
        cli.run(&repo.path, &["add", "."])
            .expect("stage search fixture row");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                &format!("Refine commit row {index}"),
            ],
            None,
        )
        .expect("create search fixture row commit");
    }
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload search snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload search history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("search repository has a commit");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("load search files");
    repo
}

/// A repository with enough history for a sidebar jump to scroll, plus an
/// old branch, an old annotated tag and a stash to jump to.
fn sidebar_jump_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    for (key, value) in [
        ("user.name", "GitHunk Tests"),
        ("user.email", "githunk@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        cli.run(&repo.path, &["config", key, value])
            .expect("configure jump fixture");
    }
    // `test_repo` leaves the worktree dirty; stashing it gives the sidebar
    // a stash row to jump to.
    cli.run(&repo.path, &["stash", "push", "-m", "jump stash"])
        .expect("stash the dirty fixture");
    for index in 0..30 {
        fs::write(
            repo.path.join("notes.txt"),
            format!("one\ntwo\njump-{index}\n"),
        )
        .expect("write jump fixture row");
        cli.run(&repo.path, &["add", "."])
            .expect("stage jump fixture row");
        cli.output(
            &repo.path,
            &["commit", "-m", &format!("Jump commit {index}")],
            None,
        )
        .expect("create jump fixture commit");
    }
    cli.run(&repo.path, &["branch", "old-line", "HEAD~27"])
        .expect("branch at an old commit");
    cli.run(
        &repo.path,
        &["tag", "-a", "v-early", "-m", "early release", "HEAD~26"],
    )
    .expect("tag an old commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload jump snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload jump history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("jump repository has a commit");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("load jump files");
    repo
}

fn author_filter_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src")).expect("create author fixture directory");
    for (name, email, message) in [
        ("Alice", "alice@example.invalid", "Alice review"),
        ("Bob", "bob@example.invalid", "Bob review"),
    ] {
        fs::write(
            repo.path.join("src/lib.rs"),
            format!("pub const AUTHOR: &str = \"{name}\";\n"),
        )
        .expect("write author fixture source");
        fs::write(repo.path.join("notes.txt"), format!("{message}\n"))
            .expect("write author fixture");
        cli.run(&repo.path, &["add", "."])
            .expect("stage author fixture");
        cli.output(
            &repo.path,
            &[
                "-c",
                &format!("user.name={name}"),
                "-c",
                &format!("user.email={email}"),
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("create author fixture commit");
    }
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload author snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload author history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    repo.commit_files.clear();
    repo
}

fn replace_search_input(cx: &mut gpui_kit::VisualTestContext, query: &str) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a backspace");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(query);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn focus_commit_search_shortcut(cx: &mut gpui_kit::VisualTestContext) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn mount_repo<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let path = repo.path.clone();
    let snapshot = repo.snapshot.clone();
    let history = repo.history.clone();
    let graph = repo.graph.clone();
    let commit_files = repo.commit_files.clone();
    let oid = history.head;
    let (app, cx) = cx.add_window_view(move |window, cx| {
        let mut app = GitHunk::new(window, cx);
        let tab = cx.new(|_| RepoTab::new(1, path));
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            tab.apply_history(history, graph);
            if let Some(oid) = oid {
                tab.apply_commit_files(oid, commit_files);
            }
            cx.notify();
        });
        app.tab_state.tabs.push(AppTab::repository(1, tab.clone()));
        app.tab_state.active_tab = Some(0);
        app.sync_file_tree(cx);
        app.sync_commit_file_tree(cx);
        app
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

fn mount_repo_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let path = repo.path.clone();
    let snapshot = repo.snapshot.clone();
    let history = repo.history.clone();
    let graph = repo.graph.clone();
    let commit_files = repo.commit_files.clone();
    let oid = history.head;
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| GitHunk::new(window, cx));
        let tab = cx.new(|_| RepoTab::new(1, path));
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            tab.apply_history(history, graph);
            if let Some(oid) = oid {
                tab.apply_commit_files(oid, commit_files);
            }
            cx.notify();
        });
        app.update(cx, |app, cx| {
            app.tab_state.tabs.push(AppTab::repository(1, tab.clone()));
            app.tab_state.active_tab = Some(0);
            app.sync_file_tree(cx);
            app.sync_commit_file_tree(cx);
        });
        built = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = built.expect("window builder creates the app entity");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

fn width(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) -> f32 {
    f32::from(
        cx.debug_bounds(selector)
            .expect("workspace column is laid out")
            .size
            .width,
    )
}

fn with_app<R>(cx: &mut gpui_kit::VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

fn sidebar_header(tab_id: u64, group: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedInteger(format!("sidebar-header-{group}").into(), tab_id)
}

fn rail_sidebar_id(id: gpui_kit::ElementId) -> gpui_kit::ElementId {
    match id {
        gpui_kit::ElementId::Name(name) => {
            gpui_kit::ElementId::Name(format!("sidebar-rail:{name}").into())
        }
        gpui_kit::ElementId::NamedInteger(name, value) => {
            gpui_kit::ElementId::Name(format!("sidebar-rail:{name}:{value}").into())
        }
        id => gpui_kit::ElementId::Name(format!("sidebar-rail:{id:?}").into()),
    }
}

fn element_exists(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn drag(
    cx: &mut gpui_kit::VisualTestContext,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    delta: gpui_kit::Pixels,
) {
    let to = gpui_kit::point(from.x + delta, from.y);
    cx.update(|window, cx| window.drag(from, to, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn active_graph_wip_offset(cx: &mut gpui_kit::VisualTestContext) -> usize {
    usize::from(cx.debug_bounds("commit-history-wip-row").is_some())
}

fn click_graph_visual_row(
    cx: &mut gpui_kit::VisualTestContext,
    visual_row: usize,
    modifiers: gpui_kit::Modifiers,
) {
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let position = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(f32::from(bounds.size.width) / 2.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    cx.update(|window, cx| {
        let previous = window.modifiers();
        window.change_modifiers(modifiers, cx);
        window.pointer_down(position, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Left, cx);
        window.change_modifiers(previous, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn click_graph_row(
    cx: &mut gpui_kit::VisualTestContext,
    row: usize,
    modifiers: gpui_kit::Modifiers,
) {
    let visual_row = row + active_graph_wip_offset(cx);
    click_graph_visual_row(cx, visual_row, modifiers);
}

fn right_click_graph_row(cx: &mut gpui_kit::VisualTestContext, row: usize) {
    let visual_row = row + active_graph_wip_offset(cx);
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let position = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(f32::from(bounds.size.width) / 2.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    cx.update(|window, cx| {
        window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn click_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
    cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
}

/// Checkout now lives in a submenu: the commit item detaches HEAD.
fn click_checkout_detached(cx: &mut gpui_kit::VisualTestContext) {
    hover_label(cx, crate::t!("commit_menu.checkout").as_ref());
    click_label(cx, crate::t!("commit_menu.checkout_detached").as_ref());
}

fn hover_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
    cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

/// Narrows the graph to `branch` through the commit context menu.
fn enter_solo(cx: &mut gpui_kit::VisualTestContext, branch: &str) {
    hover_label(cx, crate::t!("commit_menu.solo").as_ref());
    click_label(
        cx,
        crate::t!("commit_menu.solo_named", name = branch).as_ref(),
    );
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

/// The tracking branch of `branch`, or the empty string when it has none
/// (git exits non-zero in that case).
fn upstream_of(path: &std::path::Path, branch: &str) -> String {
    let output = GitCli::default()
        .output(
            path,
            &[
                "rev-parse",
                "--abbrev-ref",
                &format!("{branch}@{{upstream}}"),
            ],
            None,
        )
        .ok();
    output
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn commit_subjects(path: &std::path::Path) -> Vec<String> {
    let output = GitCli::default()
        .output(path, &["log", "--format=%s"], None)
        .expect("read the commit subjects");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn branch_exists(path: &std::path::Path, branch: &str) -> bool {
    let output = GitCli::default()
        .output(path, &["branch", "--list", branch], None)
        .expect("list branches");
    !String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

fn mount_empty(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    cx.add_window_view(GitHunk::new)
}

fn with_test_context(name: &'static str, test: fn(&mut gpui_kit::TestAppContext)) {
    gpui_kit::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let mut cx = gpui_kit::TestAppContext::build(dispatcher.clone(), Some(name));
            let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
            test(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
            drop(cx);
            dispatcher.drain_tasks();
        }),
    );
}

fn diff_mode(cx: &mut gpui_kit::VisualTestContext, app: &Entity<GitHunk>) -> DiffMode {
    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("active repository tab").read(cx);
        let target = tab.active_diff_target().expect("active diff target");
        app.file_tree_diff
            .diff_states
            .peek(&(tab.id, tab.active_worktree.clone(), target))
            .expect("diff state is cached for the active target")
            .read(cx)
            .mode()
    })
}

fn right_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
    let position = cx.update(|window, _| window.find(id).bounds().center());
    cx.update(|window, cx| {
        window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn sidebar_entry(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-{group}-{identity}").into())
}

fn menu_has_label(cx: &mut gpui_kit::VisualTestContext, label: &str) -> bool {
    cx.update(|window, _| window.try_find_by_label(label).is_some())
}

fn double_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
    let position = cx.update(|window, _| window.find(id).bounds().center());
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_move(position, None, modifiers);
    for click_count in 1..=2 {
        cx.simulate_event(gpui_kit::MouseDownEvent {
            button: gpui_kit::MouseButton::Left,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui_kit::MouseUpEvent {
            button: gpui_kit::MouseButton::Left,
            position,
            modifiers,
            click_count,
        });
    }
    cx.run_until_parked();
}

fn sidebar_menu_button(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(
        format!("sidebar-entry-menu:sidebar-entry-{tab_id}-{group}-{identity}").into(),
    )
}

fn commit_menu_labels() -> [String; 6] {
    [
        crate::t!("commit_menu.checkout").to_string(),
        crate::t!("commit_menu.create_branch").to_string(),
        crate::t!("commit_menu.cherry_pick").to_string(),
        crate::t!("commit_menu.reset_named", name = "main").to_string(),
        crate::t!("commit_menu.revert").to_string(),
        crate::t!("commit_menu.create_tag").to_string(),
    ]
}

/// Clicks a sidebar row and checks that the graph selected the commit the
/// row points at and scrolled its row to the middle of the viewport.
fn assert_sidebar_commit_jump(
    cx: &mut gpui_kit::VisualTestContext,
    app: &Entity<GitHunk>,
    tab_id: u64,
    group: &str,
    identity: &str,
    oid: [u8; 20],
) {
    let entry = sidebar_entry(tab_id, group, identity);
    cx.update(|window, cx| window.click(entry, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let (selected, offset, expected) = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("repository tab");
        let tab = tab.read(cx);
        let index = tab
            .commit_index_by_oid(oid)
            .unwrap_or_else(|| panic!("{identity} points at a commit in the graph"));
        let wip_offset = crate::ui::commit_row_offset_for_tab(tab);
        let total_rows = tab.history().expect("graph history").commits.len() + wip_offset;
        let viewport = f32::from(app.graph_ui.commit_graph_scroll.bounds().size.height);
        let content_height = app.graph_ui.commit_graph_row_height * total_rows as f32;
        let expected = ((index + wip_offset) as f32 * app.graph_ui.commit_graph_row_height
            - (viewport - app.graph_ui.commit_graph_row_height) * 0.5)
            .clamp(0.0, (content_height - viewport).max(0.0));
        (
            tab.selected_commit(),
            app.graph_ui.commit_graph_offset_y,
            expected,
        )
    });
    assert_eq!(
        selected,
        Some(oid),
        "clicking {identity} selects its commit"
    );
    assert!(
        expected > 0.0,
        "{identity} should sit far enough down the graph to scroll"
    );
    assert!(
        (offset - expected).abs() < 1.0,
        "clicking {identity} should center its commit: {offset} vs {expected}"
    );
}

fn commit_oid_by_subject(tab: &RepoTab, subject: &str) -> [u8; 20] {
    tab.history()
        .expect("graph history")
        .commits
        .iter()
        .find(|commit| commit.subject == subject)
        .unwrap_or_else(|| panic!("history has {subject}"))
        .oid
}

fn clear_and_type_into(cx: &mut gpui_kit::VisualTestContext, element_id: &'static str, text: &str) {
    let bounds = cx.update(|window, _| window.find(element_id).bounds());
    let target = gpui_kit::point(bounds.left() + gpui_kit::px(32.), bounds.center().y);
    cx.simulate_click(target, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a backspace");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(text);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn double_click_at(
    cx: &mut gpui_kit::VisualTestContext,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) {
    let modifiers = gpui_kit::Modifiers::default();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 2,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 2,
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}
