use super::*;

pub(super) fn refresh_changed_files(app: &WeakEntity<AppShell>, cx: &mut App) {
    app.update(cx, |app, cx| {
        if let Some(tab) = app.active_tab() {
            app.refresh_tab_manual(tab, cx);
        }
    })
    .ok();
}

pub(super) fn set_diff_mode(
    app: &WeakEntity<AppShell>,
    state: &Entity<DiffState>,
    mode: DiffMode,
    cx: &mut App,
) {
    app.update(cx, |app, cx| app.set_diff_mode(state, mode, cx))
        .ok();
}

pub(super) fn set_diff_split_ratio(
    app: &WeakEntity<AppShell>,
    ratio: f32,
    persist: bool,
    cx: &mut App,
) {
    app.update(cx, |app, cx| app.set_diff_split_ratio(ratio, persist, cx))
        .ok();
}

pub(super) fn toggle_diff_full_context(
    app: &WeakEntity<AppShell>,
    state: &Entity<DiffState>,
    cx: &mut App,
) {
    app.update(cx, |app, cx| app.toggle_diff_full_context(state, cx))
        .ok();
}

pub(super) fn set_diff_inline_mode(
    app: &WeakEntity<AppShell>,
    state: &Entity<DiffState>,
    mode: githunk_ui::settings::DiffInlineMode,
    cx: &mut App,
) {
    app.update(cx, |app, cx| app.set_diff_inline_mode(state, mode, cx))
        .ok();
}

pub(super) fn enter_submodule_from_diff(app: &WeakEntity<AppShell>, path: PathBuf, cx: &mut App) {
    app.update(cx, |app, cx| {
        if let Some(tab) = app.active_tab() {
            let tab_id = tab.read(cx).id;
            app.enter_submodule(tab_id, path, cx);
        }
    })
    .ok();
}

pub(super) fn resolve_submodule_conflict(
    app: &WeakEntity<AppShell>,
    path: PathBuf,
    resolution: githunk_core::SubmoduleConflictResolution,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.resolve_submodule_conflict(path, resolution, cx);
    })
    .ok();
}

pub(super) fn save_resolved_conflict(
    app: &WeakEntity<AppShell>,
    path: PathBuf,
    content: String,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.save_and_stage_resolved_conflict(path, content, cx);
    })
    .ok();
}

pub(super) fn set_commit_no_verify(
    app: &WeakEntity<AppShell>,
    tab_id: u64,
    checked: bool,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.update_tab(
            tab_id,
            |tab, cx| {
                tab.set_no_verify(checked);
                cx.notify();
            },
            cx,
        );
    })
    .ok();
}

pub(super) fn set_commit_amend(
    app: &WeakEntity<AppShell>,
    tab_id: u64,
    checked: bool,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.set_amend(tab_id, checked, cx);
        cx.notify();
    })
    .ok();
}

pub(super) fn set_commit_push_after_commit(
    app: &WeakEntity<AppShell>,
    tab_id: u64,
    checked: bool,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.update_tab(
            tab_id,
            |tab, cx| {
                tab.set_push_after_commit(checked);
                cx.notify();
            },
            cx,
        );
    })
    .ok();
}

pub(super) fn commit_multiline_paste(
    app: &WeakEntity<AppShell>,
    summary: String,
    description: String,
    window: &mut Window,
    cx: &mut App,
) {
    app.update(cx, |app, cx| {
        app.apply_commit_inputs(summary, description, true, window, cx);
    })
    .ok();
}

pub(super) fn toggle_commit_detail_commits_collapsed(app: &WeakEntity<AppShell>, cx: &mut App) {
    app.update(cx, |app, cx| {
        app.file_tree_diff.cd_commits_collapsed = !app.file_tree_diff.cd_commits_collapsed;
        cx.notify();
    })
    .ok();
}

pub(super) fn toggle_commit_detail_files_collapsed(app: &WeakEntity<AppShell>, cx: &mut App) {
    app.update(cx, |app, cx| {
        app.file_tree_diff.commit_files_collapsed = !app.file_tree_diff.commit_files_collapsed;
        cx.notify();
    })
    .ok();
}

pub(super) fn stage_diff_patch(
    app: &WeakEntity<AppShell>,
    patch: String,
    kind: PartialPatchKind,
    cx: &mut App,
) {
    app.update(cx, |app, cx| app.apply_partial_patch(patch, kind, cx))
        .ok();
}
