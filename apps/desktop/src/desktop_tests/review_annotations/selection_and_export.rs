use super::*;

#[test]
fn review_code_text_multiline_drag_resolves_full_range_and_displays_in_popovers() {
    with_test_context(
        "review_code_text_multiline_drag_resolves_full_range_and_displays_in_popovers",
        |cx| {
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let line2_bounds =
                cx.update(|window, _| window.within(("new", 1usize)).find("source").bounds());
            let line4_bounds =
                cx.update(|window, _| window.within(("new", 3usize)).find("source").bounds());
            let start_pt = gpui_kit::point(
                line2_bounds.left() + gpui_kit::px(6.0),
                line2_bounds.center().y,
            );
            let end_pt = gpui_kit::point(
                line4_bounds.left() + gpui_kit::px(36.0),
                line4_bounds.center().y,
            );
            cx.update(|window, cx| window.drag(start_pt, end_pt, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let expected_range = gpui_kit::component::diff::DiffLineRange::new(
                "src/app.rs",
                DiffSide::Modified,
                2,
                4,
            );
            with_app(cx, |cx| {
                let app = app.read(cx);
                let state_text = app
                    .peek_active_diff_state(cx)
                    .map(|s| s.read(cx).selected_text(cx));
                assert_eq!(
                    app.active_code_selection_range(cx),
                    Some(expected_range.clone()),
                    "code text drag across L2..=L4 must resolve full multi-line range (selected_text={state_text:?}, anchor={:?}, focus={:?})",
                    app.file_tree_diff.code_text_drag_anchor,
                    app.file_tree_diff.code_text_drag_focus,
                );
            });

            // Open compose popover via right-click context menu while code-text selection is active.
            rust_i18n::set_locale("en");
            right_click_point(cx, end_pt);
            let add_label = crate::t!("code_menu.add_comment_range", range = "L2–L4").to_string();
            let add_bounds = cx.update(|window, _| window.find_by_label(&add_label).bounds());
            cx.simulate_mouse_move(add_bounds.center(), None, gpui_kit::Modifiers::default());
            cx.simulate_click(add_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(cx.debug_bounds("review-popover-compose-target").is_some());
            with_app(cx, |cx| {
                assert!(review_runtime(&app, cx).has_pending_comment(cx));
            });

            cx.update(|window, cx| window.input("Multi-line text selection comment", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let comments = review_runtime(&app, cx).active_draft_comments(cx);
                let saved = &comments[0];
                assert_eq!(saved.start_line, Some(2));
                assert_eq!(saved.end_line, Some(4));
            });

            // Open unified popover from L3 marker -> header displays full L2–L4 target range.
            let marker3 = cx
                .debug_bounds("review-gutter-marker-mod-3")
                .expect("marker on L3");
            cx.simulate_click(marker3.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());
            assert!(cx.debug_bounds("review-popover-compose-target").is_some());
            assert!(cx.debug_bounds("review-popover-input").is_some());
            with_app(cx, |cx| {
                let pos = githunk_plugin_api::DiffLinePosition::new(
                    "src/app.rs",
                    githunk_plugin_api::DiffSide::Modified,
                    3,
                );
                let comments = review_runtime(&app, cx).active_draft_comments(cx);
                let ann: Vec<_> = comments
                    .iter()
                    .map(|c| {
                        make_annotation(
                            &c.id,
                            c.start_line.unwrap() as usize,
                            c.end_line.unwrap() as usize,
                            c.severity,
                            c.resolved,
                        )
                    })
                    .collect();
                assert_eq!(
                    githunk_plugin_review_ui::diff_popover_header_label(&pos, &ann),
                    "L2–L4"
                );
            });
        },
    );
}

#[test]
fn review_panel_and_commit_box_collapse_independently() {
    with_test_context("review_panel_and_commit_box_collapse_independently", |cx| {
        let repo = review_commit_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));

        with_app(cx, |cx| {
            assert!(!review_runtime(&app, cx).is_panel_collapsed(cx));
            assert!(!app.read(cx).commit_box_collapsed);
        });

        // Collapsing review panel must not collapse commit box.
        app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx));
        with_app(cx, |cx| {
            assert!(review_runtime(&app, cx).is_panel_collapsed(cx));
            assert!(!app.read(cx).commit_box_collapsed);
        });

        // Collapsing commit box must not affect review panel.
        app.update(cx, |app, cx| app.toggle_commit_box_collapsed(cx));
        with_app(cx, |cx| {
            assert!(review_runtime(&app, cx).is_panel_collapsed(cx));
            assert!(app.read(cx).commit_box_collapsed);
        });

        // Expanding review panel leaves commit box collapsed.
        app.update(cx, |app, cx| app.toggle_review_panel_collapsed(cx));
        with_app(cx, |cx| {
            assert!(!review_runtime(&app, cx).is_panel_collapsed(cx));
            assert!(app.read(cx).commit_box_collapsed);
        });

        // Expanding commit box leaves review panel expanded.
        app.update(cx, |app, cx| app.toggle_commit_box_collapsed(cx));
        with_app(cx, |cx| {
            assert!(!review_runtime(&app, cx).is_panel_collapsed(cx));
            assert!(!app.read(cx).commit_box_collapsed);
        });
    });
}

#[test]
fn review_disabled_in_working_tree_and_enabled_on_commit() {
    with_test_context(
        "review_disabled_in_working_tree_and_enabled_on_commit",
        |cx| {
            let mut repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            // Create a working-tree modification so Working Tree diff is active.
            fs::write(
                repo.path.join("src/app.rs"),
                "fn l1() {}\nfn l2_modified() {}\nfn l3() {}\n",
            )
            .expect("modify src/app.rs in working tree");
            reload_review_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_path(PathBuf::from("src/app.rs"), false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // In Working Tree view, review context & panel state must be disabled.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                assert!(
                    !svc.has_active_context(cx),
                    "Working Tree must not provide a ReviewContext"
                );
                assert!(
                    svc.render_inspector_pane_parts(window, cx).is_none(),
                    "Working Tree must not render ReviewBar state"
                );
            });
            assert!(cx.debug_bounds("review-gutter-marker-mod-2").is_none());

            // Switching to the commit enables review context.
            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                assert!(
                    svc.has_active_context(cx),
                    "Commit view must provide a ReviewContext"
                );
                assert!(
                    svc.render_inspector_pane_parts(window, cx).is_some(),
                    "Commit view must provide ReviewBar state"
                );
            });
        },
    );
}

#[test]
fn review_save_auto_upserts_and_exports_on_demand_git_excerpt() {
    with_test_context(
        "review_save_auto_upserts_and_exports_on_demand_git_excerpt",
        |cx| {
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Add a multi-line comment on L2..=L4.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.begin_comment(
                    "src/app.rs".to_string(),
                    Some("modified".to_string()),
                    Some(2),
                    Some(4),
                    window,
                    cx,
                );
                window.render_frame(cx);
            });
            cx.update(|window, cx| window.input("Check lines 2-4", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx
                .debug_bounds("review-popover-save")
                .expect("popover save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // First save: verdict = Approved.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.set_verdict(githunk_plugin_review_api::ReviewVerdict::Approved, cx);
                svc.save_review(window, cx);
            });
            cx.run_until_parked();

            let (first_id, first_created_at, record, bundle) = with_app(cx, |cx| {
                let app = app.read(cx);
                let store =
                    githunk_plugin_review_api::LocalReviewStore::new(app.reviews_dir.clone());
                let records = store.load_all_records().expect("load all records");
                assert_eq!(records.len(), 1, "first save should persist 1 record");
                let record = records[0].clone();
                assert_eq!(
                    record.verdict,
                    githunk_plugin_review_api::ReviewVerdict::Approved
                );
                assert_eq!(record.comments.len(), 1);

                // Verify compact JSON on disk has no code_excerpt / viewed_files and no drafts.json.
                let reviews_root = store.root();
                assert!(
                    !reviews_root.join("drafts.json").exists(),
                    "drafts must remain in-memory only"
                );
                let mut json_files = Vec::new();
                for entry in fs::read_dir(reviews_root)
                    .expect("read reviews dir")
                    .flatten()
                {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with("records-") && name.ends_with(".json") {
                        json_files.push(fs::read_to_string(entry.path()).expect("read shard"));
                    }
                }
                assert_eq!(json_files.len(), 1);
                assert!(
                    json_files[0].contains("code_excerpt"),
                    "persisted comments should retain selected code excerpts for offline export"
                );
                assert!(!json_files[0].contains("viewed_files"));
                assert!(
                    !json_files[0].contains('\n'),
                    "persisted shard JSON should be compact"
                );

                let bundle = app
                    .bundle_for_origin(&githunk_core::RepoOrigin::Local)
                    .expect("local bundle");
                (record.id.clone(), record.created_at, record, bundle)
            });

            // Verify on-demand Git diff excerpt extraction during Markdown export.
            let md_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
            let md_slot_bg = md_slot.clone();
            let repo_work_dir = repo.path.clone();
            cx.spawn(move |_| async move {
                let excerpts = githunk_workbench::shell::tabs::extract_review_excerpts_async(
                    &bundle,
                    Some(&repo_work_dir),
                    &record.target,
                    &record.comments,
                )
                .await;
                let md =
                    githunk_plugin_review_api::format_review_markdown(&record, "repo", &excerpts);
                *md_slot_bg.borrow_mut() = Some(md);
            })
            .detach();
            cx.run_until_parked();
            let markdown = md_slot
                .borrow()
                .clone()
                .expect("async markdown export finished");

            assert!(
                markdown.contains("fn l2() {}")
                    && markdown.contains("fn l3() {}")
                    && markdown.contains("fn l4() {}"),
                "on-demand Markdown export should include extracted Git diff excerpt:\n{markdown}"
            );

            // Second save for the same commit: verdict = ChangesRequested -> must auto-upsert in place.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.set_verdict(
                    githunk_plugin_review_api::ReviewVerdict::ChangesRequested,
                    cx,
                );
                svc.save_review(window, cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let app = app.read(cx);
                let store =
                    githunk_plugin_review_api::LocalReviewStore::new(app.reviews_dir.clone());
                let records = store.load_all_records().expect("load all records");
                assert_eq!(
                    records.len(),
                    1,
                    "second save on same target must auto-upsert without duplicating records"
                );
                let updated = &records[0];
                assert_eq!(updated.id, first_id, "auto-upsert must preserve record id");
                assert_eq!(
                    updated.created_at, first_created_at,
                    "auto-upsert must preserve created_at"
                );
                assert_eq!(
                    updated.verdict,
                    githunk_plugin_review_api::ReviewVerdict::ChangesRequested
                );
            });
        },
    );
}

#[test]
fn review_comment_supports_appending_and_removing_multiple_code_snippets() {
    with_test_context(
        "review_comment_supports_appending_and_removing_multiple_code_snippets",
        |cx| {
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Create an initial comment on L1..=L2.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.begin_comment(
                    "src/app.rs".to_owned(),
                    Some("modified".to_owned()),
                    Some(1),
                    Some(2),
                    window,
                    cx,
                );
                svc.comment_input_entity(cx)
                    .expect("comment input")
                    .update(cx, |input, cx| {
                        input.set_value("Merge two related blocks", window, cx);
                    });
                svc.save_active_comment(window, cx);
            });
            cx.run_until_parked();

            // 2. Append a second code block L4..=L5 to the saved comment via the plugin action.
            let anchor2 = githunk_workbench::plugin::DiffAnchor {
                file_path: "src/app.rs".to_owned(),
                side: githunk_plugin_api::DiffSide::Modified,
                start_line: 4,
                end_line: 5,
            };
            cx.update(|window, cx| {
                use githunk_workbench::plugin::CommandMarker as _;
                let menu_snap = app
                    .update(cx, |app, cx| app.prepare_diff_context_menu(window, cx))
                    .expect("diff context menu snapshot");
                assert!(
                    menu_snap.can_append_review_snippet,
                    "context menu should offer appending to an existing comment"
                );
                let handled = app.update(cx, |app, cx| {
                    app.dispatch_plugin_diff_selection_action(
                        githunk_plugin_review_api::ReviewAppendCommentCommand::ID,
                        &anchor2,
                        None,
                        window,
                        cx,
                    )
                });
                assert!(handled, "review plugin should handle append snippet action");
            });
            cx.run_until_parked();

            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                let comments = svc.active_draft_comments(cx);
                assert_eq!(comments.len(), 1);
                let comment = &comments[0];
                assert_eq!(comment.snippet_count(), 2);
                assert_eq!(comment.extra_snippets.len(), 1);
                assert_eq!(comment.extra_snippets[0].start_line, Some(4));
                assert_eq!(comment.extra_snippets[0].end_line, Some(5));
                assert!(comment.covers_line("src/app.rs", "modified", 1));
                assert!(comment.covers_line("src/app.rs", "modified", 4));

                let layer = svc.build_diff_overlay(window, cx).expect("review diff overlay");
                let lines: Vec<usize> = layer.marker_positions.iter().map(|p| p.line()).collect();
                assert_eq!(
                    lines,
                    vec![1, 2, 4, 5],
                    "both primary (L1..=L2) and extra (L4..=L5) snippets must project gutter markers"
                );
                assert_eq!(
                    svc.active_popover(cx).map(|p| p.mode),
                    Some(githunk_plugin_review_api::DiffPopoverMode::Compose),
                    "composer stays open editing the comment after appending"
                );
            });

            // 3. Remove the extra snippet button via the rendered popover UI and verify only the primary snippet remains.
            cx.update(|window, cx| window.render_frame(cx));
            let remove_btn = cx
                .debug_bounds("review-popover-snippet-remove-0")
                .expect("remove extra snippet button");
            cx.simulate_click(remove_btn.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();

            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                let comments = svc.active_draft_comments(cx);
                assert_eq!(comments[0].snippet_count(), 1);
                svc.close_popover(cx);
                let layer = svc
                    .build_diff_overlay(window, cx)
                    .expect("review diff overlay");
                let lines: Vec<usize> = layer.marker_positions.iter().map(|p| p.line()).collect();
                assert_eq!(lines, vec![1, 2]);
            });
        },
    );
}

#[test]
fn review_template_editor_creates_previews_and_persists_named_templates() {
    with_test_context(
        "review_template_editor_creates_previews_and_persists_named_templates",
        |cx| {
            let repo = review_commit_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Opening the live Markdown template editor dialog must render cleanly.
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.open_template_editor(window, cx);
                window.render_frame(cx);
            });
            cx.run_until_parked();

            // 2. Drive ReviewTemplateEditorView state: create, insert variable, preview, persist.
            let editor = cx.update(|window, cx| {
                cx.new(|cx| {
                    githunk_plugin_review_ui::ReviewTemplateEditorView::new(
                        Vec::new(),
                        None,
                        githunk_plugin_review_api::DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned(),
                        "{{index}}. {{locations}}\n{{body}}".to_owned(),
                        true,
                        true,
                        githunk_plugin_review_api::MarkdownLocale::En,
                        window,
                        cx,
                    )
                })
            });

            let (templates, active_id, report_tpl, comment_tpl, preview) =
                cx.update(|window, cx| {
                    editor.update(cx, |ed, cx| {
                        ed.create_new_template(window, cx);
                        ed.insert_variable("{{repo}}", window, cx);
                        ed.duplicate_active_template(window, cx);
                        ed.delete_active_template(window, cx);
                    });
                    let preview = editor.read(cx).live_preview_markdown(cx);
                    let (templates, active_id, report_tpl, comment_tpl) =
                        editor.read(cx).snapshot(cx);
                    (templates, active_id, report_tpl, comment_tpl, preview)
                });

            assert_eq!(templates.len(), 2);
            assert!(
                preview.contains("GitHunk") && preview.contains("src/checkout.rs"),
                "live preview should render realistic sample review:\n{preview}"
            );

            // 3. Persist into plugin settings and verify markdown_export_options_from_settings picks up the named template.
            cx.update(|_window, cx| {
                app.update(cx, |app, cx| {
                    use githunk_plugin_review_api::*;
                    app.set_plugin_setting(
                        REVIEW_PLUGIN_ID,
                        SETTING_EXPORT_CUSTOM_TEMPLATES,
                        serde_json::to_value(&templates).unwrap_or_default(),
                        cx,
                    );
                    app.set_plugin_setting(
                        REVIEW_PLUGIN_ID,
                        SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID,
                        serde_json::Value::String(active_id.clone()),
                        cx,
                    );
                    app.set_plugin_setting(
                        REVIEW_PLUGIN_ID,
                        SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE,
                        serde_json::Value::String(report_tpl.clone()),
                        cx,
                    );
                    app.set_plugin_setting(
                        REVIEW_PLUGIN_ID,
                        SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE,
                        serde_json::Value::String(comment_tpl.clone()),
                        cx,
                    );
                    app.set_plugin_setting(
                        REVIEW_PLUGIN_ID,
                        SETTING_EXPORT_TEMPLATE_PRESET,
                        serde_json::Value::String("custom".to_owned()),
                        cx,
                    );
                    let view = app.plugins.settings_store().read_view(REVIEW_PLUGIN_ID);
                    let opts = markdown_export_options_from_settings(&view, "en");
                    assert_eq!(
                        opts.preset,
                        githunk_plugin_review_api::MarkdownTemplatePreset::Custom
                    );
                    assert_eq!(
                        opts.custom_report_template.as_deref(),
                        Some(report_tpl.as_str())
                    );
                    assert_eq!(
                        opts.custom_comment_template.as_deref(),
                        Some(comment_tpl.as_str())
                    );
                });
            });
        },
    );
}
