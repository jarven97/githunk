#![cfg(not(target_family = "wasm"))]

mod context_menu_and_close_guard;
mod gutter_and_popover;
mod plugin_lifecycle;
mod selection_and_export;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use githunk_core::layout_graph;
use githunk_git_core::{
    CommitHistory, FileChange, GitCli, RepoSnapshot, load_commit_files, load_history, load_snapshot,
};
use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_plugin_api::{DiffLinePosition, DiffSide};
use githunk_plugin_review_ui::{
    ReviewAnnotationData, ReviewRuntimeService, ReviewRuntimeServiceKey,
};
use githunk_ui::state::repo_tab::RepoTab;
use githunk_workbench::AppShell;
use gpui_kit::component::Theme;
use gpui_kit::test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity};

static NEXT_REVIEW_REPO: AtomicU64 = AtomicU64::new(0);
static NEXT_TEST_APP_DIR: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default)]
struct TestDesktopAppHost;

impl AppHost for TestDesktopAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::desktop()
    }

    fn normalize_path(&self, path: &Path) -> PathBuf {
        githunk_platform::canonicalize_path(path).unwrap_or_else(|_| path.to_path_buf())
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn read_workspace_file(&self, root: &Path, rel_path: &Path) -> Result<Vec<u8>, PlatformError> {
        githunk_platform::read_workspace_file_native(root, rel_path)
    }

    fn write_workspace_file(
        &self,
        root: &Path,
        rel_path: &Path,
        contents: &[u8],
    ) -> Result<(), PlatformError> {
        githunk_platform::write_workspace_file_native(root, rel_path, contents)
    }
}

struct ReviewTestRepo {
    path: PathBuf,
    reviews_dir: PathBuf,
    snapshot: RepoSnapshot,
    history: CommitHistory,
    graph: githunk_core::GraphLayout,
    commit_files: Vec<FileChange>,
}

impl Drop for ReviewTestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        let _ = fs::remove_dir_all(&self.reviews_dir);
    }
}

fn review_commit_repo() -> ReviewTestRepo {
    let nonce = NEXT_REVIEW_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-review-plugin-test-{}-{timestamp}-{nonce}",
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
    let reviews_dir = std::env::temp_dir().join(format!(
        "githunk-review-store-test-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    ReviewTestRepo {
        path,
        reviews_dir,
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

fn new_test_review_app(
    reviews_dir: PathBuf,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<AppShell>,
) -> AppShell {
    let id = NEXT_TEST_APP_DIR.fetch_add(1, Ordering::Relaxed);
    let base = std::env::temp_dir().join(format!(
        "githunk-review-app-test-{}-{id}",
        std::process::id()
    ));
    let paths = githunk_workbench::shell::AppBootstrapPaths {
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    };

    let settings_store_path = base.join("settings.json");
    let keymap_store_path = base.join("keymap.json");
    let workspaces_store_path = base.join("workspaces.json");
    let review_ledger_store = githunk_plugin_review_api::LocalReviewStore::new(reviews_dir);

    let bg = cx.background_executor().clone();
    let runner: githunk_backend::AsyncDeliveryRunner = Arc::new(move |deliver| {
        bg.spawn(async move {
            deliver();
        })
        .detach();
    });
    let local_git_service = Rc::new(githunk_local_backend::LocalAsyncGitService::with_runner(
        GitCli::default(),
        Arc::clone(&runner),
    ));
    let review_store: Rc<dyn githunk_plugin_review_api::AsyncReviewStore> = Rc::new(
        githunk_plugin_review_api::LocalAsyncReviewStore::with_runner(
            review_ledger_store,
            Arc::clone(&runner),
        ),
    );
    let persistence_store: Rc<dyn githunk_backend::AsyncPersistenceStore> = Rc::new(
        githunk_local_backend::local_stores::LocalFileAsyncPersistenceStore::with_runner(
            settings_store_path,
            keymap_store_path,
            workspaces_store_path,
            runner,
        ),
    );

    let activity: Option<Rc<dyn githunk_backend::AsyncActivityBackend>> =
        Some(local_git_service.activity_backend());
    let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
        githunk_backend::CompositeBackendRouter::new(githunk_core::RepoOrigin::Local)
            .with_provider(Rc::new(githunk_backend::StaticOriginBackendProvider::new(
                "local",
                Rc::clone(&local_git_service).into_bundle(),
                githunk_backend::OriginConnectionState::Local,
            ))),
    );
    let services = githunk_backend::AppServices {
        router,
        persistence: persistence_store,
        activity,
        terminal: None,
    };
    let host: Arc<dyn AppHost> = Arc::new(TestDesktopAppHost);
    let mut app = AppShell::new_with_services(
        githunk_workbench::shell::StartupConfig {
            settings: githunk_ui::settings::AppSettings::default(),
            workspaces: githunk_core::WorkspaceStore::default(),
            keymap: githunk_ui::keymap::KeymapStore::default(),
        },
        paths,
        services,
        host,
        githunk_ui::ShellPlatformCallbacks::default(),
        window,
        cx,
    )
    .with_plugin(Rc::new(FakeCloseBlockerPlugin(Rc::new(
        std::cell::RefCell::new(None),
    ))))
    .with_plugin(Rc::new(githunk_plugin_review_ui::ReviewPlugin::new(
        review_store,
    )));
    app.mount_plugins(cx);
    app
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
) -> (Entity<AppShell>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let path = repo.path.clone();
    let reviews_dir = repo.reviews_dir.clone();
    let snapshot = repo.snapshot.clone();
    let history = repo.history.clone();
    let graph = repo.graph.clone();
    let commit_files = repo.commit_files.clone();
    let oid = history.head;
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| new_test_review_app(reviews_dir, window, cx));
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

fn review_runtime(app: &Entity<AppShell>, cx: &gpui_kit::App) -> Rc<dyn ReviewRuntimeService> {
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

fn make_annotation(id: &str, line: usize, end_line: usize, resolved: bool) -> ReviewAnnotationData {
    ReviewAnnotationData {
        id: id.to_string(),
        path: "src/app.rs".to_string(),
        side: DiffSide::Modified,
        line,
        end_line,
        resolved,
        body: format!("Comment {id}"),
        original_lines: Vec::new(),
    }
}

struct FakeBlockerState(Rc<std::cell::RefCell<Option<String>>>);

struct FakeBlockerStateKey;

impl githunk_plugin_api::ServiceKey for FakeBlockerStateKey {
    type Service = FakeBlockerState;
}

struct FakeCloseBlockerGuard(Rc<std::cell::RefCell<Option<String>>>);

impl githunk_plugin_api::CloseGuard for FakeCloseBlockerGuard {
    fn check(
        &self,
        _scope: &githunk_plugin_api::CloseGuardScope,
        _cx: &gpui_kit::App,
    ) -> Vec<githunk_plugin_api::CloseBlocker> {
        self.0
            .borrow()
            .as_ref()
            .map(|msg| {
                vec![githunk_plugin_api::CloseBlocker {
                    source_id: "fake.blocker".to_owned(),
                    message: msg.clone(),
                }]
            })
            .unwrap_or_default()
    }
}

struct FakeCloseBlockerPlugin(Rc<std::cell::RefCell<Option<String>>>);

impl githunk_plugin_api::WorkbenchPlugin for FakeCloseBlockerPlugin {
    fn id(&self) -> &'static str {
        "fake.blocker"
    }

    fn display_name(&self) -> String {
        "Fake Blocker".to_owned()
    }

    fn manifest(&self) -> githunk_plugin_api::PluginManifest {
        githunk_plugin_api::PluginManifest {
            id: "fake.blocker",
            display_name: "Fake Blocker",
            version: "0.0.1",
            dependencies: &[],
            activation: githunk_plugin_api::ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn on_activate(
        &self,
        registrar: &mut githunk_plugin_api::ActivePluginRegistrar<'_>,
        _cx: &mut gpui_kit::App,
    ) -> Result<(), githunk_plugin_api::PluginError> {
        registrar
            .provide_service::<FakeBlockerStateKey>(Rc::new(FakeBlockerState(Rc::clone(&self.0))));
        registrar.register_close_guard(Rc::new(FakeCloseBlockerGuard(Rc::clone(&self.0))));
        Ok(())
    }
}
