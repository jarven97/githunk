use super::*;
use std::cell::RefCell;

#[derive(Default)]
struct RecordingHost {
    events: Rc<RefCell<Vec<&'static str>>>,
}

impl WorkspaceHost for RecordingHost {
    fn notify(&self, _cx: &mut App) {
        self.events.borrow_mut().push("notify");
    }
    fn select_working_tree(&self, _cx: &mut App) {
        self.events.borrow_mut().push("select_working_tree");
    }
    fn checkout_local_branch(&self, _branch: String, _cx: &mut App) {
        self.events.borrow_mut().push("checkout_local_branch");
    }
    fn checkout_remote_branch(&self, _branch: String, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("checkout_remote_branch");
    }
    fn select_commit(&self, _oid: [u8; 20], _cx: &mut App) {
        self.events.borrow_mut().push("select_commit");
    }
    fn stage_all(&self, _cx: &mut App) {
        self.events.borrow_mut().push("stage_all");
    }
    fn unstage_all(&self, _cx: &mut App) {
        self.events.borrow_mut().push("unstage_all");
    }
    fn run_sidebar_git_action(
        &self,
        _tab: Entity<RepoTab>,
        _action: SidebarGitAction,
        _path: PathBuf,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.events.borrow_mut().push("run_sidebar_git_action");
    }
    fn reveal_commit(&self, _tab_id: u64, _oid: [u8; 20], _cx: &mut App) {
        self.events.borrow_mut().push("reveal_commit");
    }
    fn run_commit_operation(
        &self,
        _tab: Entity<RepoTab>,
        _oid: [u8; 20],
        _action: CommitHistoryAction,
        _cx: &mut App,
    ) -> bool {
        self.events.borrow_mut().push("run_commit_operation");
        true
    }
    fn select_commit_path(&self, _path: PathBuf, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("select_commit_path");
    }
    fn close_commit_detail(&self, _cx: &mut App) {
        self.events.borrow_mut().push("close_commit_detail");
    }
    fn close_diff(&self, _event: &ClickEvent, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("close_diff");
    }
    fn set_file_tree_view(&self, _view: FileTreeView, _cx: &mut App) {
        self.events.borrow_mut().push("set_file_tree_view");
    }
    fn stage_file_path(&self, _path: PathBuf, _unstage: bool, _cx: &mut App) {
        self.events.borrow_mut().push("stage_file_path");
    }
    fn select_working_tree_path(&self, _path: PathBuf, _staged: bool, _cx: &mut App) {
        self.events.borrow_mut().push("select_working_tree_path");
    }
    fn toggle_commit_box_collapsed(&self, _tab_id: u64, _cx: &mut App) {
        self.events.borrow_mut().push("toggle_commit_box_collapsed");
    }
    fn set_commit_no_verify(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {
        self.events.borrow_mut().push("set_commit_no_verify");
    }
    fn set_commit_amend(&self, _tab_id: u64, _checked: bool, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("set_commit_amend");
    }
    fn set_commit_push_after_commit(&self, _tab_id: u64, _checked: bool, _cx: &mut App) {
        self.events
            .borrow_mut()
            .push("set_commit_push_after_commit");
    }
    fn apply_commit_preset(
        &self,
        _tab_id: u64,
        _kind: &'static str,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.events.borrow_mut().push("apply_commit_preset");
    }
    fn load_commit_template(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("load_commit_template");
    }
    fn commit_multiline_paste(
        &self,
        _tab_id: u64,
        _summary: String,
        _description: String,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.events.borrow_mut().push("commit_multiline_paste");
    }
    fn submit_commit(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("submit_commit");
    }
    fn abort_merge(&self, _tab_id: u64, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("abort_merge");
    }
    fn select_diff_hunk(&self, _hunk_index: usize, _window: &mut Window, _cx: &mut App) {
        self.events.borrow_mut().push("select_diff_hunk");
    }
}

#[gpui_kit::test]
fn workspace_host_adapter_routes_all_component_bundles(cx: &mut gpui_kit::TestAppContext) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let adapter = WorkspaceHostAdapter::new(RecordingHost {
        events: Rc::clone(&events),
    });

    let sidebar = adapter.sidebar_host();
    let graph = adapter.commit_graph_callbacks();
    let detail = adapter.commit_detail_callbacks();
    let diff = adapter.diff_viewer_callbacks_default();
    let file_tree = adapter.file_tree_callbacks();
    let commit_box = adapter.commit_box_callbacks(1);

    cx.update(|cx| {
        (sidebar.on_notify)(cx);
        (sidebar.on_reveal_commit)(1, [1u8; 20], cx);
        (graph.body_host.on_select_working_tree)(cx);
        (graph.body_host.on_select_commit)([2u8; 20], cx);
        (graph.body_host.on_checkout_local_branch)("main".to_owned(), cx);
        (graph.body_host.on_stage_all)(cx);
        (graph.body_host.on_unstage_all)(cx);
        (detail.on_close)(cx);
        if let Some(redraw) = diff.on_request_redraw.as_ref() {
            redraw(cx);
        }
        (file_tree.on_set_view)(FileTreeView::List, cx);
        (file_tree.on_stage_path)(PathBuf::from("src/main.rs"), false, cx);
        (file_tree.on_select_path)(PathBuf::from("src/main.rs"), false, cx);
    });

    let window_cx = cx.add_empty_window();
    window_cx.update(|window, cx| {
        let click = ClickEvent::default();
        (diff.on_select_hunk)(2, window, cx);
        (diff.on_close)(&click, window, cx);
        (commit_box.on_toggle_collapsed)(&click, window, cx);
        (commit_box.on_no_verify_change)(&true, window, cx);
        (commit_box.on_amend_change)(&true, window, cx);
        (commit_box.on_push_after_commit_change)(&true, window, cx);
        (commit_box.on_apply_preset)("feat", window, cx);
        (commit_box.on_load_template)(&click, window, cx);
        (commit_box.on_multiline_paste)("summary".to_owned(), "body".to_owned(), window, cx);
        (commit_box.on_commit)(&click, window, cx);
        (commit_box.on_abort_merge)(&click, window, cx);
    });

    assert_eq!(
        events.borrow().as_slice(),
        &[
            "notify",
            "reveal_commit",
            "select_working_tree",
            "select_commit",
            "checkout_local_branch",
            "stage_all",
            "unstage_all",
            "close_commit_detail",
            "notify",
            "set_file_tree_view",
            "stage_file_path",
            "select_working_tree_path",
            "select_diff_hunk",
            "close_diff",
            "toggle_commit_box_collapsed",
            "set_commit_no_verify",
            "set_commit_amend",
            "set_commit_push_after_commit",
            "apply_commit_preset",
            "load_commit_template",
            "commit_multiline_paste",
            "submit_commit",
            "abort_merge",
        ]
    );
}

#[gpui_kit::test]
fn shell_platform_callbacks_default_are_safe_noops(cx: &mut gpui_kit::TestAppContext) {
    let callbacks = ShellPlatformCallbacks::default();
    cx.update(|cx| {
        (callbacks.on_sync_recent_repos)(&[], &HashMap::new(), None, cx);
        (callbacks.on_refresh_native_menus)(&[], cx);
        assert_eq!(
            (callbacks.on_update_global_hotkey)(Some("cmd-shift-g"), cx).unwrap(),
            None
        );
        assert!(callbacks.on_warmup_environment.is_none());
    });
}
