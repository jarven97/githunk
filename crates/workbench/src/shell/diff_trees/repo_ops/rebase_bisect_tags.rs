use super::*;

impl AppShell {
    pub fn open_interactive_rebase(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: [u8; 20],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let base_hex = githunk_core::oid_hex(&base_oid);
        let app = cx.weak_entity();
        let window_handle = window.window_handle();
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.loading_plan").to_string());
            tab.error = None;
            cx.notify();
            tab.begin_operation()
        });
        cx.spawn(async move |_, cx| {
            let base_for_load = base_hex.clone();
            let result = bundle
                .advanced
                .load_rebase_plan(context, base_for_load)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            if window_handle
                .update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        let Some(current) = app.repository_tab(id, cx) else {
                            return;
                        };
                        let accepted = current.update(cx, |tab, _cx| {
                            if tab.active_worktree != worktree
                                || !tab.accepts_operation(operation_generation)
                            {
                                return false;
                            }
                            tab.finish_operation(operation_generation)
                        });
                        if !accepted {
                            return;
                        }
                        match result {
                            Ok(items) => {
                                let app_weak = cx.weak_entity();
                                let tab_for_submit = current.clone();
                                ui::open_interactive_rebase_dialog(
                                    base_hex,
                                    items,
                                    std::rc::Rc::new(move |base, plan, cx| {
                                        app_weak
                                            .update(cx, |app, cx| {
                                                app.execute_interactive_rebase_plan(
                                                    tab_for_submit.clone(),
                                                    base,
                                                    plan,
                                                    cx,
                                                );
                                            })
                                            .ok();
                                    }),
                                    window,
                                    cx,
                                );
                            }
                            Err(err) => {
                                current.update(cx, |tab, cx| {
                                    tab.error = Some(err.to_string());
                                    cx.notify();
                                });
                            }
                        }
                    });
                })
                .is_err()
            {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
            }
        })
        .detach();
    }

    pub fn execute_interactive_rebase_plan(
        &mut self,
        tab: Entity<RepoTab>,
        base_oid: String,
        plan: Vec<githunk_core::RebasePlanItem>,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("rebase.running").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let started = Instant::now();
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .execute_interactive_rebase(context, Some(base_oid), plan)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (accepted, succeeded) = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return (false, false);
                    }
                    match result {
                        Ok(()) => {
                            app_log::timed(
                                "git",
                                "interactive-rebase",
                                "completed".to_string(),
                                started,
                            );
                            tab.notice = Some(t!("rebase.completed").to_string());
                            let finished = tab.finish_operation(operation_generation);
                            (finished, finished)
                        }
                        Err(err) => {
                            app_log::timed_level(
                                app_log::AppLogLevel::Error,
                                "git",
                                "interactive-rebase",
                                err.to_string(),
                                started,
                            );
                            if !tab.finish_operation(operation_generation) {
                                return (false, false);
                            }
                            tab.error = Some(err.to_string());
                            cx.notify();
                            (true, false)
                        }
                    }
                });
                if accepted {
                    if succeeded {
                        app.suppress_watcher_after_internal_op();
                    }
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn continue_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), false, cx);
    }

    pub fn skip_rebase_tab(&mut self, tab: &Entity<RepoTab>, cx: &mut Context<Self>) {
        self.run_rebase_step(tab.clone(), true, cx);
    }

    pub(crate) fn run_rebase_step(
        &mut self,
        tab: Entity<RepoTab>,
        skip: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if skip {
            t!("rebase.skipping").to_string()
        } else {
            t!("rebase.continuing").to_string()
        };
        let done_label = if skip {
            t!("rebase.skipped").to_string()
        } else {
            t!("rebase.continued").to_string()
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.active_toolbar_op = Some(if skip {
                state::ActiveToolbarOperation::SkipRebase
            } else {
                state::ActiveToolbarOperation::ContinueRebase
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = if skip {
                bundle.advanced.skip_rebase(context).await
            } else {
                bundle.advanced.continue_rebase(context).await
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let (accepted, succeeded) = current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return (false, false);
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(done_label);
                            cx.notify();
                            (true, true)
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                            cx.notify();
                            (true, false)
                        }
                    }
                });
                if accepted {
                    if succeeded {
                        app.emit_git_operation_event(
                            githunk_plugin_api::GitOperationKind::RebaseSuccess,
                            cx,
                        );
                        app.suppress_watcher_after_internal_op();
                    }
                    app.refresh_tab(current, cx);
                }
            });
        })
        .detach();
    }

    pub fn ensure_reflog_loaded(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            self.bottom_panel.reflog_entries.clear();
            self.bottom_panel.reflog_error = None;
            self.bottom_panel.reflog_loading = false;
            self.bottom_panel.reflog_loaded_scope = None;
            return;
        };
        let Some((id, origin, context, worktree, generation)) =
            tab.read(cx).snapshot.as_ref().map(|s| {
                let tab_ref = tab.read(cx);
                (
                    tab_ref.id,
                    tab_ref.origin.clone(),
                    s.context.clone(),
                    tab_ref.active_worktree.clone(),
                    tab_ref.generation,
                )
            })
        else {
            return;
        };
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let scope = (id, worktree.clone(), generation);
        if !force
            && (self.bottom_panel.reflog_loading
                || self.bottom_panel.reflog_loaded_scope.as_ref() == Some(&scope))
        {
            return;
        }
        self.bottom_panel.reflog_loading = true;
        self.bottom_panel.reflog_error = None;
        self.bottom_panel.reflog_loaded_scope = Some(scope.clone());
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.load_reflog(context, 100).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, _| {
                    if app.bottom_panel.reflog_loaded_scope.as_ref() == Some(&scope) {
                        app.bottom_panel.reflog_loading = false;
                    }
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                if app.bottom_panel.reflog_loaded_scope.as_ref() != Some(&scope) {
                    return;
                }
                app.bottom_panel.reflog_loading = false;
                match result {
                    Ok(entries) => {
                        app.bottom_panel.reflog_entries = entries;
                        app.bottom_panel.reflog_error = None;
                    }
                    Err(err) => {
                        app.bottom_panel.reflog_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn recover_reflog_entry(
        &mut self,
        oid: [u8; 20],
        action: ui::ReflogRecoveryAction,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("reflog.recovering").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let oid_hex = githunk_core::oid_hex(&oid);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = match action {
                ui::ReflogRecoveryAction::Checkout => {
                    bundle.write.checkout_commit(context, oid_hex).await
                }
                ui::ReflogRecoveryAction::CreateBranch(name) => {
                    bundle.write.create_branch(context, name, oid_hex).await
                }
                ui::ReflogRecoveryAction::ResetMixed => {
                    bundle
                        .advanced
                        .reset_commit(context, oid_hex, githunk_core::ResetMode::Mixed)
                        .await
                }
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            tab.notice = Some(t!("reflog.recovered").to_string());
                            app.bottom_panel.reflog_loaded_scope = None;
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
                if app.bottom_panel.bottom_panel_tab == BottomPanelTab::Reflog
                    && !app.bottom_panel.log_panel_minimized
                {
                    app.ensure_reflog_loaded(true, cx);
                }
            });
        })
        .detach();
    }

    pub fn start_bisect_good(
        &mut self,
        tab: Entity<RepoTab>,
        good_oid: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.starting").to_string());
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let good_hex = githunk_core::oid_hex(&good_oid);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle
                .advanced
                .bisect_start(context, "HEAD".to_owned(), good_hex)
                .await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_plugin_api::GitOperationKind> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_plugin_api::GitOperationKind::BisectFound
                            } else {
                                githunk_plugin_api::GitOperationKind::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.emit_git_operation_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn bisect_mark_active(&mut self, mark: githunk_core::BisectMark, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.marking").to_string());
            tab.active_toolbar_op = Some(match mark {
                githunk_core::BisectMark::Good => state::ActiveToolbarOperation::BisectGood,
                githunk_core::BisectMark::Bad => state::ActiveToolbarOperation::BisectBad,
                githunk_core::BisectMark::Skip => state::ActiveToolbarOperation::BisectSkip,
            });
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.bisect_mark(context, mark).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                let mut bisect_event: Option<githunk_plugin_api::GitOperationKind> = None;
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(msg) => {
                            let is_found =
                                msg.to_ascii_lowercase().contains("is the first bad commit");
                            bisect_event = Some(if is_found {
                                githunk_plugin_api::GitOperationKind::BisectFound
                            } else {
                                githunk_plugin_api::GitOperationKind::BisectMarked
                            });
                            let summary = msg.lines().next().unwrap_or("").to_owned();
                            tab.notice = Some(summary.clone());
                            app.graph_ui.bisect_last_message = Some(summary);
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                if let Some(event) = bisect_event {
                    app.emit_git_operation_event(event, cx);
                }
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn bisect_reset_active(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(t!("bisect.resetting").to_string());
            tab.active_toolbar_op = Some(state::ActiveToolbarOperation::BisectReset);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.advanced.bisect_reset(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => {
                            app.graph_ui.bisect_last_message = None;
                            tab.notice = Some(t!("bisect.reset_done").to_string());
                        }
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }

    pub fn render_bisect_banner(
        &self,
        tab: &Entity<RepoTab>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab_ref = tab.read(cx);
        let snapshot = tab_ref.snapshot.as_ref()?;
        if !snapshot.bisect_in_progress {
            return None;
        }
        let head_short = tab_ref
            .snapshot
            .as_ref()
            .and_then(|s| s.head)
            .map(|oid| githunk_core::oid_hex(&oid)[..7].to_owned())
            .unwrap_or_else(|| "HEAD".to_owned());
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let colors = cx.theme().colors;
        let detail = self.graph_ui.bisect_last_message.clone();
        Some(
            div()
                .debug_selector(|| "graph-bisect-banner".into())
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .py_1p5()
                .px_3()
                .bg(colors.warning.opacity(0.12))
                .border_b_1()
                .border_color(colors.border)
                .text_xs()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.warning)
                        .child(t!("bisect.banner_title", oid = head_short).to_string()),
                )
                .when_some(detail, |row, msg| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(msg),
                    )
                })
                .when(self.graph_ui.bisect_last_message.is_none(), |row| {
                    row.child(div().flex_1())
                })
                .child(
                    Button::new("bisect-mark-good")
                        .label(t!("bisect.good").to_string())
                        .secondary()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectGood))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_core::BisectMark::Good, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-bad")
                        .label(t!("bisect.bad").to_string())
                        .danger()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectBad))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_core::BisectMark::Bad, cx);
                        })),
                )
                .child(
                    Button::new("bisect-mark-skip")
                        .label(t!("bisect.skip").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectSkip))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_mark_active(githunk_core::BisectMark::Skip, cx);
                        })),
                )
                .child(
                    Button::new("bisect-reset")
                        .label(t!("bisect.reset").to_string())
                        .ghost()
                        .compact()
                        .loading(active_op == Some(state::ActiveToolbarOperation::BisectReset))
                        .disabled(busy)
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bisect_reset_active(cx);
                        })),
                )
                .into_any_element(),
        )
    }

    pub fn apply_conventional_commit_preset(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            let (summary, description) = ui::split_commit_message(tab.commit_message());
            let next_summary = ui::apply_conventional_commit_type(&summary, kind);
            let joined = ui::join_commit_message(&next_summary, &description);
            tab.set_commit_message(joined);
            cx.notify();
        });
        cx.notify();
    }

    pub fn load_commit_template_into_box(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = bundle.read.load_commit_template(context).await;
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree {
                        return;
                    }
                    match result {
                        Ok(Some(template)) => {
                            tab.set_commit_message(template);
                            tab.notice = Some(t!("commit.template_loaded").to_string());
                        }
                        Ok(None) => {
                            tab.notice = Some(t!("commit.template_missing").to_string());
                        }
                        Err(err) => {
                            tab.error = Some(err.to_string());
                        }
                    }
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_local_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, None, false, cx);
    }

    pub fn delete_remote_tag_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), false, cx);
    }

    pub fn delete_tag_everywhere_tab(
        &mut self,
        tab: Entity<RepoTab>,
        remote: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        self.run_tag_delete_op(tab, tag, Some(remote), true, cx);
    }

    pub(crate) fn run_tag_delete_op(
        &mut self,
        tab: Entity<RepoTab>,
        tag: String,
        remote: Option<String>,
        delete_local_too: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let Some((id, context, worktree)) = tab.update(cx, |tab, _| {
            if tab.busy.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.snapshot.as_ref()?.context.clone(),
                tab.active_worktree.clone(),
            ))
        }) else {
            return;
        };
        let busy_label = if remote.is_some() {
            t!("commit_menu.deleting_remote_tag").to_string()
        } else {
            t!("sidebar_menu.deleting_tag").to_string()
        };
        let done_label = match (&remote, delete_local_too) {
            (Some(_), true) => t!("commit_menu.tag_deleted_everywhere", name = &tag).to_string(),
            (Some(remote), false) => t!(
                "commit_menu.remote_tag_deleted",
                name = &tag,
                remote = remote
            )
            .to_string(),
            (None, _) => t!("sidebar_menu.tag_deleted", name = &tag).to_string(),
        };
        let operation_generation = tab.update(cx, |tab, cx| {
            tab.busy = Some(busy_label);
            tab.error = None;
            tab.generation += 1;
            cx.notify();
            tab.begin_operation()
        });
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let result = match (remote, delete_local_too) {
                (Some(remote), true) => {
                    match bundle
                        .write
                        .delete_remote_tag(context.clone(), remote, tag.clone())
                        .await
                    {
                        Ok(()) => bundle.write.delete_tag(context, tag).await,
                        Err(err) => Err(err),
                    }
                }
                (Some(remote), false) => bundle.write.delete_remote_tag(context, remote, tag).await,
                (None, _) => bundle.write.delete_tag(context, tag).await,
            };
            if matches!(result, Err(githunk_backend::BackendError::Cancelled)) {
                let _ = app.update(cx, |app, cx| {
                    app.finish_aborted_tab_operation(id, &worktree, operation_generation, cx);
                });
                return;
            }
            let _ = app.update(cx, |app, cx| {
                let Some(current) = app.repository_tab(id, cx) else {
                    return;
                };
                current.update(cx, |tab, cx| {
                    if tab.active_worktree != worktree
                        || !tab.accepts_operation(operation_generation)
                    {
                        return;
                    }
                    let _ = tab.finish_operation(operation_generation);
                    match result {
                        Ok(()) => tab.notice = Some(done_label),
                        Err(err) => tab.error = Some(err.to_string()),
                    }
                    cx.notify();
                });
                app.suppress_watcher_after_internal_op();
                app.refresh_tab(current, cx);
            });
        })
        .detach();
    }
}
