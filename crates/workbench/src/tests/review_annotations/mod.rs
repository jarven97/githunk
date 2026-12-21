mod gutter_and_popover;
mod plugin_lifecycle;
mod selection_and_export;

use githunk_plugin_review_api::{ReviewCategory, ReviewSeverity};

use gpui_kit::component::ThemeColor;

use gpui_kit::component::diff::{DiffLinePosition, DiffSide};

use super::*;

use githunk_plugin_review_api::{
    ActiveReviewPopover, ReviewPopoverMode, ReviewRuntimeService, ReviewRuntimeServiceKey,
};

fn review_runtime(
    app: &Entity<crate::shell::AppShell>,
    cx: &gpui_kit::App,
) -> std::rc::Rc<dyn ReviewRuntimeService> {
    app.read(cx)
        .plugins
        .services()
        .get::<ReviewRuntimeServiceKey>()
        .expect("review runtime service")
}

use crate::ui::{
    ReviewAnnotationData, ReviewGutterMarkerKind, build_review_decorations,
    build_review_gutter_markers, classify_review_gutter_marker,
};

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
        side: DiffSide::Modified,
        line,
        end_line,
        severity,
        category: ReviewCategory::General,
        resolved,
        body: format!("Comment {id}"),
    }
}

pub(super) fn review_commit_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src")).expect("create src dir");
    fs::write(
        repo.path.join("src/app.rs"),
        "fn l1() {}\nfn l2() {}\nfn l3() {}\nfn l4() {}\nfn l5() {}\nfn l6() {}\n",
    )
    .expect("write src/app.rs");
    cli.run(&repo.path, &["add", "."]).expect("stage clean");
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
            "Reviewable multi-line commit",
        ],
        None,
    )
    .expect("commit reviewable file");
    reload_test_repo(&mut repo);
    repo
}
