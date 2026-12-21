use super::super::*;

#[test]
fn close_clean_tab_succeeds_immediately_without_prompt() {
    with_test_context(
        "close_clean_tab_succeeds_immediately_without_prompt",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    app.request_close_tab(tab_index, window, cx);
                    assert_eq!(
                        app.repository_tabs().count(),
                        0,
                        "clean repo tab must close immediately without blocking"
                    );
                    assert!(!app.tab_state.close_guard_in_flight);
                });
            });
        },
    );
}
