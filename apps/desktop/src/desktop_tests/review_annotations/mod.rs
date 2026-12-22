mod context_menu_and_close_guard;
mod gutter_and_popover;
mod plugin_lifecycle;
mod selection_and_export;

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use githunk_core::layout_graph;
use githunk_git_core::{
    CommitHistory, FileChange, GitCli, RepoSnapshot, load_commit_files, load_history, load_snapshot,
};
use githunk_plugin_review_api::{
    ReviewAnnotationData, ReviewCategory, ReviewRuntimeService, ReviewRuntimeServiceKey,
    ReviewSeverity,
};
use githunk_ui::state::repo_tab::RepoTab;
use gpui_kit::component::Theme;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity};

static NEXT_REVIEW_REPO: AtomicU64 = AtomicU64::new(0);

struct ReviewTestRepo {
    path: PathBuf,
    snapshot: RepoSnapshot,
    history: CommitHistory,
    graph: githunk_core::GraphLayout,
    commit_files: Vec<FileChange>,
}

impl Drop for ReviewTestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn review_commit_repo() -> ReviewTestRepo {
    let nonce = NEXT_REVIEW_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-review-desktop-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).expect("create test repository");
    let cli = GitCli::default();
    cli.run(&path, &["init", "-b", "main"]).expect("init");
    cli.run(&path, &["config", "user.name", "GitHunk Tests"])
        .expect("user.name");
    cli.run(&path, &["config", "user.email", "githunk@example.invalid"])
        .expect("user.email");
    cli.run(&path, &["config", "commit.gpgsign", "false"])
        .expect("gpgsign");
    cli.run(&path, &["config", "core.autocrlf", "false"])
        .expect("autocrlf");
    fs::write(path.join("notes.txt"), "one\n").expect("write notes");
    fs::write(path.join("README.md"), "readme\n").expect("write readme");
    cli.run(&path, &["add", "."]).expect("stage initial");
    cli.run(&path, &["commit", "-m", "Initial commit"])
        .expect("initial commit");
    fs::create_dir_all(path.join("src")).expect("create src dir");
    fs::write(
        path.join("src/app.rs"),
        "fn l1() {}\nfn l2() {}\nfn l3() {}\nfn l4() {}\nfn l5() {}\nfn l6() {}\n",
    )
    .expect("write src/app.rs");
    cli.run(&path, &["add", "."]).expect("stage clean");
    cli.run(&path, &["commit", "-m", "Reviewable multi-line commit"])
        .expect("commit reviewable file");

    let snapshot = load_snapshot(&path, &cli).expect("load snapshot");
    let context = snapshot.context.clone();
    let history = load_history(&context, &cli).expect("load history");
    let graph = layout_graph(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    let oid = history.head.expect("head oid");
    let commit_files = load_commit_files(&context, &cli, oid).expect("load commit files");
    ReviewTestRepo {
        path,
        snapshot,
        history,
        graph,
        commit_files,
    }
}

fn reload_review_repo(repo: &mut ReviewTestRepo) {
    let cli = GitCli::default();
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload history");
    repo.graph = layout_graph(
        repo.history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    let oid = repo.history.head.expect("head oid");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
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

fn mount_repo_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &ReviewTestRepo,
) -> (Entity<crate::GitHunk>, &'a mut gpui_kit::VisualTestContext) {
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
        let app = cx.new(|cx| super::new_test_desktop_app(window, cx));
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
            app.push_test_repository_tab(1, tab.clone(), cx);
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

fn with_app<R>(cx: &mut gpui_kit::VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

fn review_runtime(
    app: &Entity<crate::GitHunk>,
    cx: &gpui_kit::App,
) -> Rc<dyn ReviewRuntimeService> {
    app.read(cx)
        .plugins
        .services()
        .get::<ReviewRuntimeServiceKey>()
        .expect("review runtime service")
}

fn click_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
    cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
}

fn right_click_point(cx: &mut gpui_kit::VisualTestContext, pt: gpui_kit::Point<gpui_kit::Pixels>) {
    cx.simulate_mouse_move(pt, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.pointer_down(pt, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(pt, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn make_annotation(
    id: &str,
    line: usize,
    end_line: usize,
    severity: ReviewSeverity,
    resolved: bool,
) -> ReviewAnnotationData {
    ReviewAnnotationData {
        id: id.to_string(),
        path: "src/app.rs".to_string(),
        side: githunk_plugin_api::DiffSide::Modified,
        line,
        end_line,
        severity,
        category: ReviewCategory::General,
        resolved,
        body: format!("Comment {id}"),
    }
}
