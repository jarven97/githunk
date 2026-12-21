use super::super::*;

#[test]
fn ctrl_click_sidebar_branch_compares_and_expands_collapsed_inspector() {
    with_test_context(
        "ctrl_click_sidebar_branch_compares_and_expands_collapsed_inspector",
        |cx| {
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_oid = repo.history.commits[1].oid;
            let head_oid = repo.history.commits[0].oid;
            let parent_hex = githunk_git_core::oid_hex(&parent_oid);
            cli.run(&repo.path, &["branch", "feature/compare", &parent_hex])
                .expect("create feature branch on parent commit");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.set_inspector_collapsed(true, window, cx));
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| assert!(app.read(cx).inspector_collapsed));
            assert!(cx.debug_bounds("workspace-inspector").is_none());

            let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
            let main_bounds =
                cx.update(|window, _| window.find(sidebar_entry(tab_id, "Local", "main")).bounds());
            cx.simulate_click(main_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();

            let feature_bounds = cx.update(|window, _| {
                window
                    .find(sidebar_entry(tab_id, "Local", "feature/compare"))
                    .bounds()
            });
            cx.simulate_click(feature_bounds.center(), gpui_kit::Modifiers::control());
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                assert!(!app.read(cx).inspector_collapsed);
                let tab = app.read(cx).active_tab().unwrap().read(cx);
                assert_eq!(tab.selected_commits(), &[head_oid, parent_oid]);
                assert_eq!(
                    tab.comparison_pair(),
                    Some(githunk_git_core::CommitPair::new(parent_oid, head_oid))
                );
            });
            assert!(cx.debug_bounds("workspace-inspector").is_some());
        },
    );
}
