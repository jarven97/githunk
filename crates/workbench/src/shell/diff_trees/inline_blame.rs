use super::*;
use githunk_core::{BlameLine, ChangeKind, FileChange};

impl AppShell {
    /// Returns the revision argument to pass to `load_file_blame` for a diff
    /// `side`, or `None` when the active view has no blameable revision.
    pub(crate) fn inline_blame_rev_for_diff(
        &self,
        side: DiffSide,
        cx: &App,
    ) -> Option<Option<String>> {
        let tab = self.active_tab()?;
        let target = tab.read(cx).active_diff_target()?;
        match target {
            ActiveDiff::WorkingTree { .. } => match side {
                DiffSide::Original => Some(Some("HEAD".to_owned())),
                DiffSide::Modified => Some(None),
            },
            ActiveDiff::Commit { oid, .. } => match side {
                DiffSide::Original => Some(Some(format!("{}^", githunk_core::oid_hex(&oid)))),
                DiffSide::Modified => Some(Some(githunk_core::oid_hex(&oid))),
            },
            ActiveDiff::Comparison { comparison, .. } => match comparison {
                Comparison::Commits(pair) => match side {
                    DiffSide::Original => Some(Some(githunk_core::oid_hex(&pair.base))),
                    DiffSide::Modified => Some(Some(githunk_core::oid_hex(&pair.target))),
                },
                Comparison::WorkingTree { oid } => match side {
                    DiffSide::Original => Some(Some(githunk_core::oid_hex(&oid))),
                    DiffSide::Modified => Some(None),
                },
            },
        }
    }

    /// Returns the revision name for a conflict side (`HEAD` or `MERGE_HEAD`).
    pub(crate) fn inline_blame_rev_for_conflict(
        &self,
        side: ui::ConflictSide,
        _cx: &App,
    ) -> String {
        match side {
            ui::ConflictSide::Current => "HEAD".to_owned(),
            ui::ConflictSide::Incoming => "MERGE_HEAD".to_owned(),
        }
    }

    pub(crate) fn ensure_inline_blame_detail_loaded(
        &mut self,
        oid: [u8; 20],
        path: PathBuf,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let Some((tab_id, origin, worktree, generation, context)) =
            self.active_tab().and_then(|tab| {
                let tab = tab.read(cx);
                let context = tab.snapshot.as_ref()?.context.clone();
                Some((
                    tab.id,
                    tab.origin.clone(),
                    tab.active_worktree.clone(),
                    tab.generation,
                    context,
                ))
            })
        else {
            return;
        };
        let cache_key = (tab_id, oid, path.clone());
        if self
            .file_tree_diff
            .inline_blame_detail_cache
            .contains(&cache_key)
        {
            return;
        }
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let cancel_token = self.tab_cancel_token(tab_id);
        self.file_tree_diff
            .inline_blame_detail_cache
            .put(cache_key.clone(), InlineBlameDetailCacheEntry::Loading);
        let read_service = Rc::clone(&bundle.read);
        let app = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            if cancel_token.is_cancelled() {
                let _ = app.update(cx, |app, cx| {
                    app.file_tree_diff.inline_blame_detail_cache.pop(&cache_key);
                    cx.notify();
                });
                return;
            }
            let body_res = read_service.load_commit_body(context.clone(), oid).await;
            let body = body_res.ok().flatten();
            let changes = vec![FileChange {
                path: path.clone(),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            }];
            let diffs_res = read_service
                .load_commit_file_diffs(context, oid, changes)
                .await;
            let snippet = diffs_res
                .ok()
                .and_then(|diffs| diffs.into_iter().next())
                .map(|diff| ui::extract_mini_diff_snippet(diff.patch.as_ref(), line, 6))
                .unwrap_or_default();
            if cancel_token.is_cancelled() {
                let _ = app.update(cx, |app, _| {
                    app.file_tree_diff.inline_blame_detail_cache.pop(&cache_key);
                });
                return;
            }
            let detail = ui::InlineBlameDetail {
                body,
                snippet,
                loading: false,
            };
            let _ = app.update(cx, |app, cx| {
                let still_current = app.repository_tab(tab_id, cx).is_some_and(|tab| {
                    let tab = tab.read(cx);
                    tab.active_worktree == worktree && tab.generation == generation
                });
                if !still_current {
                    app.file_tree_diff.inline_blame_detail_cache.pop(&cache_key);
                    return;
                }
                app.file_tree_diff
                    .inline_blame_detail_cache
                    .put(cache_key, InlineBlameDetailCacheEntry::Loaded(detail));
                cx.notify();
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inline_blame_for_entry(
        &self,
        id_key: &str,
        tab_id: u64,
        path: PathBuf,
        line_no: usize,
        entry: &BlameLine,
        row_height: gpui_kit::Pixels,
        cx: &App,
        app_weak: gpui_kit::WeakEntity<AppShell>,
    ) -> AnyElement {
        let oid = entry.oid;
        let detail = oid
            .and_then(|o| {
                let key = (tab_id, o, path.clone());
                match self.file_tree_diff.inline_blame_detail_cache.peek(&key) {
                    Some(InlineBlameDetailCacheEntry::Loaded(d)) => Some(d.clone()),
                    Some(InlineBlameDetailCacheEntry::Loading) => Some(ui::InlineBlameDetail {
                        body: None,
                        snippet: Vec::new(),
                        loading: true,
                    }),
                    _ => None,
                }
            })
            .unwrap_or_default();
        let branch = oid.and_then(|o| {
            let tab_ref = self.repository_tab(tab_id, cx)?.read(cx);
            tab_ref
                .history()
                .and_then(|h| h.commits.iter().find(|c| c.oid == o))
                .and_then(|c| commit_branch_name(c).map(str::to_owned))
                .or_else(|| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .map(|s| s.branch.clone())
                        .filter(|b| !b.is_empty())
                })
        });
        let data = ui::InlineBlameData {
            oid,
            short_oid: entry.short_oid.clone(),
            previous_oid: entry.previous_oid.clone(),
            branch,
            author: entry.author.clone(),
            is_current_user: false,
            author_time: entry.author_time,
            summary: entry.summary.clone(),
            detail,
        };
        let path_hover = path.clone();
        let path_compare = path;
        let callbacks = ui::InlineBlameCallbacks {
            on_hover_open: oid.map(|o| {
                let app = app_weak.clone();
                let path = path_hover;
                Rc::new(move |_window: &mut Window, cx: &mut App| {
                    let _ = app.update(cx, |app, cx| {
                        app.ensure_inline_blame_detail_loaded(o, path.clone(), line_no, cx);
                    });
                }) as _
            }),
            on_open_commit: Some({
                let app = app_weak.clone();
                Rc::new(move |o, _window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.open_blame_commit(o, cx);
                    });
                })
            }),
            on_open_file_history: Some({
                let app = app_weak.clone();
                Rc::new(move |_window, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.file_tree_diff.file_history_open = true;
                        app.file_tree_diff.file_history_range = None;
                        app.ensure_active_file_history_loaded(cx);
                        cx.notify();
                    });
                })
            }),
            on_compare_previous: Some({
                let app = app_weak.clone();
                Rc::new(move |o, _window, cx| {
                    let path = path_compare.clone();
                    let _ = app.update(cx, |app, cx| {
                        app.compare_file_history_with_worktree(o, path, cx);
                    });
                })
            }),
            on_notify_copied: Some({
                let app = app_weak;
                Rc::new(move |msg, cx| {
                    let _ = app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.notice = Some(msg);
                                cx.notify();
                            });
                        }
                    });
                })
            }),
        };
        let mono_font = cx.theme().mono_font_family.clone();
        ui::render_inline_blame_trailing(id_key, data, callbacks, row_height, mono_font, cx)
    }

    fn blame_line_from_cache(&self, key: &BlameCacheKey, line_no: usize) -> Option<BlameLine> {
        let Some(BlameCacheEntry::Loaded(blame)) = self.file_tree_diff.blame_cache.peek(key) else {
            return None;
        };
        blame
            .lines
            .get(line_no.saturating_sub(1))
            .filter(|l| l.line == line_no)
            .or_else(|| blame.lines.iter().find(|l| l.line == line_no))
            .cloned()
    }

    pub(crate) fn build_diff_inline_blame_trailing(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<githunk_diff::LineTrailingRenderFn> {
        if !self.settings_form.settings.inline_blame_enabled {
            return None;
        }
        let cursor = self
            .peek_active_multi_file_diff(cx)
            .and_then(|(multi_state, _)| multi_state.read(cx).cursor().cloned())
            .or_else(|| self.active_code_cursor(cx))?;
        let tab = self.active_tab()?;
        let (tab_id, worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.id, tab_ref.active_worktree.clone())
        };
        let rev = self.inline_blame_rev_for_diff(cursor.side(), cx)?;
        let key: BlameCacheKey = (tab_id, worktree.clone(), PathBuf::from(cursor.path()), rev);
        self.ensure_blame_loaded_for_key(key, cx);
        let app_weak = cx.weak_entity();
        Some(Rc::new(move |pos, row_height, _window, cx| {
            let app = app_weak.upgrade()?;
            let app_ref = app.read(cx);
            if app_ref.file_tree_diff.inline_blame_revealed_pos.as_ref() != Some(pos) {
                return None;
            }
            let rev = app_ref.inline_blame_rev_for_diff(pos.side(), cx)?;
            let path = PathBuf::from(pos.path());
            let key: BlameCacheKey = (tab_id, worktree.clone(), path.clone(), rev);
            let entry = app_ref.blame_line_from_cache(&key, pos.line())?;
            let id_key = format!(
                "diff:{tab_id}:{}:{}:{}",
                pos.path(),
                pos.side().as_str(),
                pos.line()
            );
            Some(app_ref.render_inline_blame_for_entry(
                &id_key,
                tab_id,
                path,
                pos.line(),
                &entry,
                row_height,
                cx,
                app_weak.clone(),
            ))
        }))
    }

    pub(crate) fn build_conflict_inline_blame_trailing(
        &mut self,
        path: PathBuf,
        cursor: Option<(ui::ConflictSide, usize)>,
        cx: &mut Context<Self>,
    ) -> Option<githunk_diff::ConflictLineTrailingRenderFn> {
        if !self.settings_form.settings.inline_blame_enabled {
            return None;
        }
        let tab = self.active_tab()?;
        let (tab_id, worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.id, tab_ref.active_worktree.clone())
        };
        if let Some((side, _)) = cursor {
            let rev = self.inline_blame_rev_for_conflict(side, cx);
            let key: BlameCacheKey = (tab_id, worktree.clone(), path.clone(), Some(rev));
            self.ensure_blame_loaded_for_key(key, cx);
        }
        let app_weak = cx.weak_entity();
        Some(Rc::new(move |side, line_no, row_height, _window, cx| {
            let app = app_weak.upgrade()?;
            let app_ref = app.read(cx);
            let diff_side = match side {
                ui::ConflictSide::Current => DiffSide::Original,
                ui::ConflictSide::Incoming => DiffSide::Modified,
            };
            let path_str = path.display().to_string();
            let expected = DiffLinePosition::new(path_str, diff_side, line_no);
            if app_ref.file_tree_diff.inline_blame_revealed_pos.as_ref() != Some(&expected) {
                return None;
            }
            let rev = app_ref.inline_blame_rev_for_conflict(side, cx);
            let key: BlameCacheKey = (tab_id, worktree.clone(), path.clone(), Some(rev));
            let entry = app_ref.blame_line_from_cache(&key, line_no)?;
            let id_key = format!("conflict:{tab_id}:{}:{side:?}:{line_no}", path.display());
            Some(app_ref.render_inline_blame_for_entry(
                &id_key,
                tab_id,
                path.clone(),
                line_no,
                &entry,
                row_height,
                cx,
                app_weak.clone(),
            ))
        }))
    }

    pub(crate) fn build_file_preview_inline_blame_trailing(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Option<ui::FilePreviewLineTrailingRenderFn> {
        if !self.settings_form.settings.inline_blame_enabled {
            return None;
        }
        let tab = self.active_tab()?;
        let (tab_id, worktree) = {
            let tab_ref = tab.read(cx);
            (tab_ref.id, tab_ref.active_worktree.clone())
        };
        let key: BlameCacheKey = (tab_id, worktree, path.clone(), None);
        self.ensure_blame_loaded_for_key(key.clone(), cx);
        let Some(BlameCacheEntry::Loaded(blame_arc)) = self.file_tree_diff.blame_cache.peek(&key)
        else {
            return None;
        };
        let blame = Arc::clone(blame_arc);
        // Snapshot the detail for the currently positioned editor line so rendering
        // never re-entrantly borrows `AppShell` while `render_file_preview` executes.
        let active_line = self
            .file_tree_diff
            .file_preview_editor
            .as_ref()
            .map(|ed| ed.read(cx).cursor_position().line as usize + 1);
        let active_detail = active_line.and_then(|line_no| {
            let entry = blame
                .lines
                .get(line_no.saturating_sub(1))
                .filter(|l| l.line == line_no)
                .or_else(|| blame.lines.iter().find(|l| l.line == line_no))?;
            let oid = entry.oid?;
            let detail_key = (tab_id, oid, path.clone());
            let detail = match self
                .file_tree_diff
                .inline_blame_detail_cache
                .peek(&detail_key)
            {
                Some(InlineBlameDetailCacheEntry::Loaded(d)) => d.clone(),
                Some(InlineBlameDetailCacheEntry::Loading) => ui::InlineBlameDetail {
                    body: None,
                    snippet: Vec::new(),
                    loading: true,
                },
                None => ui::InlineBlameDetail::default(),
            };
            Some((oid, detail))
        });
        let active_branch = {
            let tab_ref = tab.read(cx);
            let history_branch = active_line
                .and_then(|line_no| {
                    blame
                        .lines
                        .get(line_no.saturating_sub(1))
                        .filter(|l| l.line == line_no)
                        .or_else(|| blame.lines.iter().find(|l| l.line == line_no))
                })
                .and_then(|entry| entry.oid)
                .and_then(|o| {
                    tab_ref
                        .history()
                        .and_then(|h| h.commits.iter().find(|c| c.oid == o))
                        .and_then(|c| commit_branch_name(c).map(str::to_owned))
                });
            history_branch.or_else(|| {
                tab_ref
                    .snapshot
                    .as_ref()
                    .map(|s| s.branch.clone())
                    .filter(|b| !b.is_empty())
            })
        };
        let app_weak = cx.weak_entity();
        Some(Rc::new(move |line_no, row_height, _window, cx| {
            let entry = blame
                .lines
                .get(line_no.saturating_sub(1))
                .filter(|l| l.line == line_no)
                .or_else(|| blame.lines.iter().find(|l| l.line == line_no))?;
            let oid = entry.oid;
            let detail = active_detail
                .as_ref()
                .filter(|(d_oid, _)| oid == Some(*d_oid))
                .map(|(_, d)| d.clone())
                .unwrap_or_default();
            let id_key = format!("preview:{tab_id}:{}:{line_no}", path.display());
            let data = ui::InlineBlameData {
                oid,
                short_oid: entry.short_oid.clone(),
                previous_oid: entry.previous_oid.clone(),
                branch: active_branch.clone(),
                author: entry.author.clone(),
                is_current_user: false,
                author_time: entry.author_time,
                summary: entry.summary.clone(),
                detail,
            };
            let path_hover = path.clone();
            let path_compare = path.clone();
            let callbacks = ui::InlineBlameCallbacks {
                on_hover_open: oid.map(|o| {
                    let app = app_weak.clone();
                    let path = path_hover;
                    Rc::new(move |_window: &mut Window, cx: &mut App| {
                        let _ = app.update(cx, |app, cx| {
                            app.ensure_inline_blame_detail_loaded(o, path.clone(), line_no, cx);
                        });
                    }) as _
                }),
                on_open_commit: Some({
                    let app = app_weak.clone();
                    Rc::new(move |o, _window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.open_blame_commit(o, cx);
                        });
                    })
                }),
                on_open_file_history: Some({
                    let app = app_weak.clone();
                    Rc::new(move |_window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.file_tree_diff.file_history_open = true;
                            app.file_tree_diff.file_history_range = None;
                            app.ensure_active_file_history_loaded(cx);
                            cx.notify();
                        });
                    })
                }),
                on_compare_previous: Some({
                    let app = app_weak.clone();
                    Rc::new(move |o, _window, cx| {
                        let path = path_compare.clone();
                        let _ = app.update(cx, |app, cx| {
                            app.compare_file_history_with_worktree(o, path, cx);
                        });
                    })
                }),
                on_notify_copied: Some({
                    let app = app_weak.clone();
                    Rc::new(move |msg, cx| {
                        let _ = app.update(cx, |app, cx| {
                            if let Some(tab) = app.active_tab() {
                                tab.update(cx, |tab, cx| {
                                    tab.notice = Some(msg);
                                    cx.notify();
                                });
                            }
                        });
                    })
                }),
            };
            let mono_font = cx.theme().mono_font_family.clone();
            Some(ui::render_inline_blame_trailing(
                &id_key, data, callbacks, row_height, mono_font, cx,
            ))
        }))
    }
}
