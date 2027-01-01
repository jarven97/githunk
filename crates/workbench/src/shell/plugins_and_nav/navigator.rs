use super::*;

/// [`crate::plugin::ShellNavigator`] implementation backed by a weak handle to
/// [`AppShell`], letting CLI and workbench plugins drive navigation without
/// coupling to `AppShell` internals.
pub(crate) struct AppShellNavigator {
    app: WeakEntity<AppShell>,
    bottom_panel_maximized: Rc<std::cell::Cell<bool>>,
}

impl AppShellNavigator {
    pub(crate) fn new(
        app: WeakEntity<AppShell>,
        bottom_panel_maximized: Rc<std::cell::Cell<bool>>,
    ) -> Self {
        Self {
            app,
            bottom_panel_maximized,
        }
    }
}

impl crate::plugin::ShellNavigator for AppShellNavigator {
    fn open_repositories(&self, paths: Vec<PathBuf>, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.open_repositories(paths, cx);
            });
        });
    }

    fn open_and_reveal_commit(
        &self,
        repo_path: PathBuf,
        rev: String,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_and_reveal_revision(repo_path, rev, cx)
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_file_blame(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        line: Option<usize>,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.diff_blame_enabled = true;
                app.file_tree_diff.blame_rev_override = None;
                app.file_tree_diff.blame_rev_stack.clear();
                if let Some(line_no) = line {
                    let pos = DiffLinePosition::new(rel_path, DiffSide::Modified, line_no.max(1));
                    app.set_code_cursor(pos.clone(), cx);
                    app.file_tree_diff.blame_expanded_line = Some(pos);
                } else {
                    app.file_tree_diff.blame_expanded_line = None;
                }
                app.ensure_active_blame_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_file_history(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                app.file_tree_diff.file_history_open = true;
                app.file_tree_diff.file_history_range = None;
                app.file_tree_diff.file_history_expanded_oid = None;
                app.ensure_active_file_history_loaded(cx);
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_repo_file_at(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        line: Option<usize>,
        cx: &mut App,
    ) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                let Some(tab) = app.active_tab() else {
                    return Err("could not open repository tab".to_owned());
                };
                let path = PathBuf::from(&rel_path);
                if tab.read(cx).snapshot.is_some() {
                    app.open_repo_file(path, cx);
                } else {
                    tab.update(cx, |tab, cx| {
                        tab.open_file_preview(path);
                        tab.error = None;
                        cx.notify();
                    });
                }
                if let Some(line_no) = line {
                    let pos = DiffLinePosition::new(rel_path, DiffSide::Modified, line_no.max(1));
                    app.set_code_cursor(pos, cx);
                }
                cx.notify();
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn open_workspace(&self, id_or_name: &str, cx: &mut App) -> Result<(), String> {
        self.app
            .update(cx, |app, cx| {
                let matched_id = app
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .find(|ws| ws.id == id_or_name)
                    .or_else(|| {
                        app.tab_state
                            .workspaces
                            .workspaces()
                            .iter()
                            .find(|ws| ws.name.eq_ignore_ascii_case(id_or_name))
                    })
                    .map(|ws| ws.id.clone());
                let Some(workspace_id) = matched_id else {
                    return Err(format!("workspace not found: {id_or_name}"));
                };
                app.open_workspace_repositories(&workspace_id, cx);
                Ok(())
            })
            .map_err(|_| "workbench window is unavailable".to_owned())?
    }

    fn list_workspaces(&self, cx: &App) -> Vec<crate::plugin::WorkspaceSummary> {
        self.app
            .upgrade()
            .map(|entity| {
                entity
                    .read(cx)
                    .tab_state
                    .workspaces
                    .workspaces()
                    .iter()
                    .map(|ws| crate::plugin::WorkspaceSummary {
                        id: ws.id.clone(),
                        name: ws.name.clone(),
                        repo_count: ws.repositories.len(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn open_settings_page(&self, page_id: &str, cx: &mut App) {
        let app = self.app.clone();
        let page_id = page_id.to_owned();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.open_plugin_settings_page(&page_id, cx));
        });
    }

    fn open_center_view(
        &self,
        view_id: String,
        render: githunk_plugin_api::CenterViewRenderFn,
        cx: &mut App,
    ) {
        self.open_center_view_with_inspector(view_id, render, None, cx);
    }

    fn open_center_view_with_inspector(
        &self,
        view_id: String,
        render: githunk_plugin_api::CenterViewRenderFn,
        inspector: Option<githunk_plugin_api::CenterViewRenderFn>,
        cx: &mut App,
    ) {
        let app = self.app.clone();
        let has_inspector = inspector.is_some();
        cx.defer(move |cx| {
            let opened = app
                .update(cx, |app, cx| {
                    if let Some(tab) = app.active_tab() {
                        let tab_id = tab.read(cx).id;
                        app.file_tree_diff.active_plugin_center_view =
                            Some(ActivePluginCenterView {
                                tab_id,
                                view_id,
                                render,
                                inspector,
                            });
                        tab.update(cx, |t, cx| {
                            t.open_plugin_center_view();
                            cx.notify();
                        });
                        cx.notify();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if opened
                && has_inspector
                && let Some(win) = cx
                    .active_window()
                    .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.ensure_inspector_expanded(window, cx);
                    });
                });
            }
        });
    }

    fn close_center_view(&self, view_id: Option<&str>, cx: &mut App) {
        let app = self.app.clone();
        let view_id = view_id.map(ToOwned::to_owned);
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                let matches = app
                    .file_tree_diff
                    .active_plugin_center_view
                    .as_ref()
                    .is_some_and(|active| view_id.as_deref().is_none_or(|id| id == active.view_id));
                if matches {
                    let tab_id = app
                        .file_tree_diff
                        .active_plugin_center_view
                        .take()
                        .map(|active| active.tab_id);
                    if let Some(tab_id) = tab_id
                        && let Some(tab) = app.repository_tab(tab_id, cx)
                    {
                        tab.update(cx, |t, cx| {
                            t.close_plugin_center_view();
                            cx.notify();
                        });
                    }
                    cx.notify();
                }
            });
        });
    }

    fn execute_command(&self, command_id: &str, cx: &mut App) {
        let app = self.app.clone();
        let command_id = command_id.to_owned();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.execute_plugin_command(&command_id, window, cx);
                    });
                });
            }
        });
    }

    fn persist_plugin_settings(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.settings_form.settings.plugins = app.plugins.settings_store().snapshot();
                app.save_settings();
                cx.notify();
            });
        });
    }

    fn set_plugin_enabled(&self, plugin_id: &'static str, enabled: bool, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.set_plugin_enabled(plugin_id, enabled, cx));
        });
    }

    fn refresh_active_repository(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    app.refresh_tab(tab, cx);
                }
            });
        });
    }

    fn open_hub(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                let prev_plugin = app.active_plugin_page_id();
                app.tab_state.hub_section = HubSection::Workspaces;
                app.ensure_hub_repo_statuses(false, cx);
                if let Some(plugin_id) = prev_plugin {
                    app.emit_plugin_event(
                        crate::plugin::WorkbenchEvent::PluginPageVisibilityChanged {
                            plugin_id: plugin_id.to_owned(),
                            visible: false,
                        },
                        cx,
                    );
                }
                app.open_hub(cx);
            });
        });
    }

    fn open_hub_navigation_view(&self, view_id: &'static str, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.activate_hub_navigation_view(view_id, window, cx);
                    });
                });
            } else {
                let _ = app.update(cx, |app, cx| {
                    app.tab_state.hub_section = HubSection::Plugin(view_id);
                    app.open_tool_tab(AppTabId::Hub, cx);
                });
            }
        });
    }

    fn open_repo_and_filter_author(&self, repo_path: PathBuf, emails: Vec<String>, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.open_repository(repo_path, cx);
                if let Some(tab) = app.active_tab() {
                    let lower_emails: HashSet<String> =
                        emails.iter().map(|e| e.trim().to_lowercase()).collect();
                    let identities: Vec<String> = tab
                        .read(cx)
                        .commit_authors()
                        .iter()
                        .filter(|author| lower_emails.contains(&author.email.trim().to_lowercase()))
                        .map(|author| author.identity.clone())
                        .collect();
                    if !identities.is_empty() {
                        tab.update(cx, |tab, _| tab.set_commit_author_filter(&identities));
                    }
                    cx.notify();
                }
            });
        });
    }

    fn open_repo_for_target(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        cx: &mut App,
    ) -> Option<(u64, bool)> {
        self.app
            .update(cx, |app, cx| {
                app.open_repo_for_report_target(repo_id, submodule_path, cx)
            })
            .ok()
            .flatten()
    }

    fn render_views_for_slot(
        &self,
        slot: crate::plugin::ViewSlot,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let Some(entity) = self.app.upgrade() else {
            return Vec::new();
        };
        let (views, active_repo, host, router, services, settings_store) = {
            let shell = entity.read(cx);
            (
                shell.visible_plugin_views_for_slot(slot, cx),
                shell.active_repo_info(cx),
                Arc::clone(&shell.host),
                Rc::clone(&shell.services.router),
                shell.plugins.services().read_view(),
                Rc::clone(shell.plugins.settings_store()),
            )
        };
        views
            .into_iter()
            .map(|view| {
                let read_ctx = crate::plugin::PluginReadContext {
                    active_repo: active_repo.clone(),
                    host: &host,
                    router: &router,
                    services: services.clone(),
                    settings: settings_store.read_view(view.plugin_id),
                    menu_context: Default::default(),
                };
                view.render_isolated(&read_ctx, window, cx)
            })
            .collect()
    }

    fn emit_event(&self, event: crate::plugin::WorkbenchEvent, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.emit_plugin_event(event, cx);
            });
        });
    }
}

fn parse_bottom_panel_tab_id(tab_id: &str) -> Option<BottomPanelTab> {
    let trimmed = tab_id.trim();
    (!trimmed.is_empty()).then(|| BottomPanelTab::from_owned(trimmed.to_owned()))
}

impl githunk_shell_services::BuiltinPanelNavigator for AppShellNavigator {
    fn open_hub_plugin_section(&self, plugin_id: &'static str, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.tab_state.hub_section = HubSection::Plugin(plugin_id);
                app.open_tool_tab(AppTabId::Hub, cx);
            });
        });
    }

    fn open_bottom_panel_tab(&self, tab_id: &str, cx: &mut App) {
        let Some(tab) = parse_bottom_panel_tab_id(tab_id) else {
            return;
        };
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.set_log_panel_open(true, window, cx);
                        app.set_bottom_panel_tab(tab, window, cx);
                    });
                });
            }
        });
    }

    fn toggle_bottom_panel_tab(&self, tab_id: &str, cx: &mut App) {
        let Some(tab) = parse_bottom_panel_tab_id(tab_id) else {
            return;
        };
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.is_active_log_panel_open()
                            && !app.is_active_log_panel_minimized()
                            && app.bottom_panel.bottom_panel_tab == tab
                        {
                            app.set_log_panel_minimized(true, window, cx);
                        } else {
                            app.set_log_panel_open(true, window, cx);
                            app.set_bottom_panel_tab(tab, window, cx);
                        }
                    });
                });
            }
        });
    }

    fn toggle_bottom_panel(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.is_active_log_panel_open() && !app.is_active_log_panel_minimized() {
                            app.set_log_panel_minimized(true, window, cx);
                        } else {
                            app.set_log_panel_open(true, window, cx);
                        }
                    });
                });
            }
        });
    }

    fn close_bottom_panel_if_tab(&self, tab_id: &str, cx: &mut App) {
        let Some(tab) = parse_bottom_panel_tab_id(tab_id) else {
            return;
        };
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if app.is_active_log_panel_open()
                            && app.bottom_panel.bottom_panel_tab == tab
                        {
                            app.set_log_panel_open(false, window, cx);
                        }
                    });
                });
            }
        });
    }

    fn toggle_bottom_panel_maximized(&self, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            if let Some(win) = cx
                .active_window()
                .or_else(|| cx.windows().into_iter().next())
            {
                let _ = win.update(cx, |_, window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.toggle_log_panel_maximized(window, cx);
                    });
                });
            }
        });
    }

    fn is_bottom_panel_maximized(&self, _cx: &App) -> bool {
        self.bottom_panel_maximized.get()
    }
}

pub(crate) fn parse_hex_oid(hex: &str) -> Option<[u8; 20]> {
    githunk_core::parse_oid(hex)
}

pub(crate) fn validate_revision_spec(rev: &str) -> Result<&str, String> {
    let trimmed = rev.trim();
    if trimmed.is_empty() {
        return Err("revision must not be empty".to_owned());
    }
    if trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err(format!("invalid revision '{trimmed}'"));
    }
    Ok(trimmed)
}

impl AppShell {
    /// Opens `work_dir` and reveals the commit denoted by `rev` (full 40-char
    /// SHA, short SHA, branch, tag, or rev expression). Full SHAs reveal
    /// immediately; symbolic/short revisions resolve asynchronously via the
    /// active backend's `AsyncRepoReadService::resolve_ref_hex` so the UI
    /// thread never blocks on a synchronous `git` subprocess and Remote/Web
    /// origins work uniformly.
    pub fn open_and_reveal_revision(
        &mut self,
        work_dir: PathBuf,
        rev: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let trimmed = validate_revision_spec(&rev)?.to_owned();
        if let Some(oid) = parse_hex_oid(&trimmed) {
            self.open_and_reveal_commit(work_dir, oid, cx);
            return Ok(());
        }

        self.open_repository(work_dir.clone(), cx);
        let tab = self.active_tab();
        let existing_context = tab
            .as_ref()
            .and_then(|t| t.read(cx).snapshot.as_ref().map(|s| s.context.clone()));
        let bundle = tab
            .as_ref()
            .and_then(|t| self.bundle_for_tab(t, cx))
            .or_else(|| self.bundle_for_origin(&githunk_core::RepoOrigin::Local))
            .ok_or_else(|| "no backend available to resolve revision".to_owned())?;
        let target_tab_id = tab.as_ref().map(|t| t.read(cx).id);
        let commit_spec = format!("{trimmed}^{{commit}}");

        cx.spawn(async move |this, cx| {
            let context = match existing_context {
                Some(ctx) => Ok(ctx),
                None => bundle
                    .read
                    .open_repo_context(work_dir.clone())
                    .await
                    .map_err(|err| err.to_string()),
            };
            let resolved = match context {
                Ok(ctx) => match bundle.read.resolve_ref_hex(ctx.clone(), commit_spec).await {
                    Ok(Some(hex)) => Ok(Some(hex)),
                    Ok(None) => bundle
                        .read
                        .resolve_ref_hex(ctx, trimmed.clone())
                        .await
                        .map_err(|err| err.to_string()),
                    Err(err) => Err(err.to_string()),
                },
                Err(err) => Err(err),
            };

            let _ = this.update(cx, |app, cx| match resolved {
                Ok(Some(hex)) => {
                    if let Some(oid) = parse_hex_oid(&hex) {
                        app.open_and_reveal_commit(work_dir, oid, cx);
                    } else {
                        let msg = format!("unexpected revision output for '{trimmed}': {hex}");
                        app_log::warn("nav", "resolve-rev", msg.clone());
                        if let Some(id) = target_tab_id
                            && let Some(tab) = app.repository_tab(id, cx)
                        {
                            tab.update(cx, |tab, cx| {
                                tab.error = Some(msg);
                                cx.notify();
                            });
                        }
                    }
                }
                Ok(None) => {
                    let msg = format!("unknown revision '{trimmed}' in {}", work_dir.display());
                    app_log::warn("nav", "resolve-rev", msg.clone());
                    if let Some(id) = target_tab_id
                        && let Some(tab) = app.repository_tab(id, cx)
                    {
                        tab.update(cx, |tab, cx| {
                            tab.error = Some(msg);
                            cx.notify();
                        });
                    }
                }
                Err(err) => {
                    let msg = format!("failed to resolve revision '{trimmed}': {err}");
                    app_log::warn("nav", "resolve-rev", msg.clone());
                    if let Some(id) = target_tab_id
                        && let Some(tab) = app.repository_tab(id, cx)
                    {
                        tab.update(cx, |tab, cx| {
                            tab.error = Some(msg);
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();

        Ok(())
    }
}

#[cfg(test)]
mod nav_rev_tests {
    use super::{parse_hex_oid, validate_revision_spec};

    #[test]
    fn validate_revision_spec_rejects_empty_flag_and_nul() {
        assert!(validate_revision_spec("").is_err());
        assert!(validate_revision_spec("   ").is_err());
        assert!(validate_revision_spec("--all").is_err());
        assert!(validate_revision_spec("HEAD\0bad").is_err());
        assert_eq!(
            validate_revision_spec("  HEAD~1  ").as_deref(),
            Ok("HEAD~1")
        );
    }

    #[test]
    fn parse_hex_oid_accepts_40_hex_and_rejects_short_or_invalid() {
        let hex = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        let parsed = parse_hex_oid(hex).expect("valid 40-char hex");
        assert_eq!(parsed[0], 0xa1);
        assert_eq!(parsed[19], 0x78);
        assert!(parse_hex_oid("a1b2c3d").is_none());
        assert!(parse_hex_oid("z1b2c3d4e5f60718293a4b5c6d7e8f9012345678").is_none());
    }
}
