use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_api::{DiffAnchor, DiffLineSide};
use githunk_plugin_review_api::{ReviewUiSnapshot, ReviewWorkbenchBridge};
use gpui_kit::component::diff::{DiffLineRange, DiffSide};
use gpui_kit::{App, WeakEntity, Window};

use crate::shell::{AppShell, review};

/// Workbench-side implementation of [`ReviewWorkbenchBridge`].
///
/// Bridges the decoupled `ReviewPlugin` to `AppShell` review state using a
/// borrow-safe [`RefCell<ReviewUiSnapshot>`] for read-time menu collection and
/// `window.defer` / `cx.defer` for action dispatch so GPUI entity leases never
/// collide re-entrantly.
pub(crate) struct WorkbenchReviewBridge {
    app: WeakEntity<AppShell>,
    ui_snapshot: Rc<RefCell<ReviewUiSnapshot>>,
    target_branch: Rc<RefCell<Option<String>>>,
}

impl WorkbenchReviewBridge {
    pub(crate) fn new(app: WeakEntity<AppShell>) -> Self {
        Self {
            app,
            ui_snapshot: Rc::new(RefCell::new(ReviewUiSnapshot::default())),
            target_branch: Rc::new(RefCell::new(None)),
        }
    }

    pub(crate) fn set_ui_snapshot(&self, snapshot: ReviewUiSnapshot) {
        *self.ui_snapshot.borrow_mut() = snapshot;
    }

    pub(crate) fn set_target_branch(&self, branch: Option<String>) {
        *self.target_branch.borrow_mut() = branch;
    }
}

fn anchor_to_diff_range(anchor: &DiffAnchor) -> DiffLineRange {
    let side = match anchor.side {
        DiffLineSide::Original => DiffSide::Original,
        DiffLineSide::Modified => DiffSide::Modified,
    };
    let start = anchor.start_line.max(1) as usize;
    let end = anchor.end_line.max(1).max(anchor.start_line) as usize;
    DiffLineRange::new(anchor.file_path.clone(), side, start, end)
}

impl ReviewWorkbenchBridge for WorkbenchReviewBridge {
    fn ui_snapshot(&self) -> ReviewUiSnapshot {
        self.ui_snapshot.borrow().clone()
    }

    fn take_target_branch(&self) -> Option<String> {
        self.target_branch.borrow_mut().take()
    }

    fn begin_comment_for_anchor(&self, anchor: &DiffAnchor, window: &mut Window, cx: &mut App) {
        let range = anchor_to_diff_range(anchor);
        let app = self.app.clone();
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                app.begin_review_comment_for_range(&range, window, cx);
            });
        });
    }

    fn append_snippet_for_anchor(&self, anchor: &DiffAnchor, window: &mut Window, cx: &mut App) {
        let range = anchor_to_diff_range(anchor);
        let app = self.app.clone();
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                app.append_review_snippet_for_range(&range, window, cx);
            });
        });
    }

    fn begin_comment_for_active_file(&self, window: &mut Window, cx: &mut App) {
        let app = self.app.clone();
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                if let Some(path) = app.active_code_file_path(cx) {
                    app.begin_review_comment(
                        review::CommentSelection {
                            path,
                            side: None,
                            start_line: None,
                            end_line: None,
                        },
                        window,
                        cx,
                    );
                }
            });
        });
    }

    fn start_branch_review(&self, branch: String, compare_base: bool, cx: &mut App) {
        let mode = if compare_base {
            review::BranchReviewMode::Base
        } else {
            review::BranchReviewMode::Incremental
        };
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.start_branch_review(branch, mode, cx);
            });
        });
    }

    fn clear_branch_bookmark(&self, branch: String, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.clear_branch_bookmark(branch, cx);
            });
        });
    }

    fn open_multi_repo_export_dialog(&self, window: &mut Window, cx: &mut App) {
        let app = self.app.clone();
        window.defer(cx, move |window, cx| {
            let _ = app.update(cx, |app, cx| {
                app.open_multi_repo_review_export_dialog(None, window, cx);
            });
        });
    }

    fn toggle_annotations_visible(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.toggle_annotations_visible(cx);
            });
        });
    }

    fn on_plugin_deactivated(&self, cx: &mut App) {
        *self.ui_snapshot.borrow_mut() = ReviewUiSnapshot::default();
        *self.target_branch.borrow_mut() = None;
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.clear_active_review_overlays(cx);
            });
        });
    }
}
