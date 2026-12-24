use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_forge_api::{
    CiState, ForgeItemState, ForgeRepoRef, ForgeUser, PullRequestSummary, ReviewDecision,
};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext, div, prelude::*};

use super::DummyForgeProvider;
use crate::review_dialog::open_push_review_dialog;

struct EmptyHost;

impl gpui_kit::Render for EmptyHost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div().size_full()
    }
}

fn sample_repo() -> ForgeRepoRef {
    ForgeRepoRef {
        provider_id: "dummy".into(),
        host: "dummy.example".into(),
        namespace: "org".into(),
        name: "app".into(),
    }
}

fn sample_pr(number: u64) -> PullRequestSummary {
    PullRequestSummary {
        number,
        title: "Polish review dialog".into(),
        state: ForgeItemState::Open,
        is_draft: false,
        author: ForgeUser {
            login: "alice".into(),
            display_name: Some("Alice".into()),
            avatar_url: None,
        },
        source_branch: "feat/review-ui".into(),
        target_branch: "main".into(),
        url: format!("https://dummy.example/org/app/pull/{number}"),
        labels: Vec::new(),
        ci_state: CiState::Success,
        comments_count: 0,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
async fn push_review_dialog_validates_and_submits_approve(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let submitted: Rc<RefCell<Vec<(u64, ReviewDecision)>>> = Rc::new(RefCell::new(Vec::new()));
    let submitted_cb = Rc::clone(&submitted);

    let (_root, cx) = cx.add_window_view(|window, cx| {
        let inner = cx.new(|_| EmptyHost);
        Root::new(inner, window, cx)
    });
    let cx: &mut VisualTestContext = cx;

    cx.update(|window, cx| {
        open_push_review_dialog(
            Rc::new(DummyForgeProvider::new()),
            sample_repo(),
            sample_pr(42),
            true,
            Rc::new(|_, _| {}),
            Rc::new(move |number, decision, _| submitted_cb.borrow_mut().push((number, decision))),
            window,
            cx,
        );
    });
    pump(cx);

    for id in [
        "forge-review-decision-comment",
        "forge-review-decision-approve",
        "forge-review-decision-request-changes",
        "forge-review-submit",
    ] {
        assert!(
            cx.update(|window, _| window.try_find(id).is_some()),
            "expected button {id} to render"
        );
    }

    // Default verdict is Comment, which requires a non-empty body.
    let submit_btn = cx
        .update(|window, _| window.try_find("forge-review-submit"))
        .expect("submit button bounds");
    cx.simulate_click(submit_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert!(
        submitted.borrow().is_empty(),
        "empty Comment review must not submit"
    );

    // Switching to Approve permits an empty body and submits.
    let approve_btn = cx
        .update(|window, _| window.try_find("forge-review-decision-approve"))
        .expect("approve button bounds");
    cx.simulate_click(approve_btn.bounds().center(), Modifiers::default());
    pump(cx);

    let submit_btn = cx
        .update(|window, _| window.try_find("forge-review-submit"))
        .expect("submit button bounds after selecting approve");
    cx.simulate_click(submit_btn.bounds().center(), Modifiers::default());
    pump(cx);
    assert_eq!(*submitted.borrow(), vec![(42, ReviewDecision::Approve)]);
}

#[gpui_kit::test]
async fn push_review_dialog_shows_auth_banner_when_unauthenticated(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let inner = cx.new(|_| EmptyHost);
        Root::new(inner, window, cx)
    });
    let cx: &mut VisualTestContext = cx;

    cx.update(|window, cx| {
        open_push_review_dialog(
            Rc::new(DummyForgeProvider::new()),
            sample_repo(),
            sample_pr(7),
            false,
            Rc::new(|_, _| {}),
            Rc::new(|_, _, _| {}),
            window,
            cx,
        );
    });
    pump(cx);

    assert!(
        cx.update(|window, _| window.try_find("forge-review-open-auth").is_some()),
        "unauthenticated review dialog must show sign-in banner button"
    );
}
