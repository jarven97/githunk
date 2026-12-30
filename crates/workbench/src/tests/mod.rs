use githunk_core::layout_graph;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use githunk_core::DiffRow;
use githunk_diff::DiffMode;
use gpui_kit::component::Theme;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, Entity, Focusable, InputEvent, VisualContext};

use super::{
    ActiveDiff, AppTabId, CommitGraphColumn, GitHunk, RepoTab, combine_change_diffs,
    layout_history_graph, rems, repository_tab_label,
};
use crate::state::repo_tab::CenterView;
use crate::state::repo_tab::Comparison;
use crate::state::repo_tab::SidebarGroup;
use githunk_git_core::{
    CommitHistory, FileChange, FileDiff, GitCli, RepoSnapshot, ShellEnvironment, load_commit_files,
    load_history, load_history_page, load_snapshot, stage_all_changes, unstage_all_changes,
};

mod bottom_panel;
mod code_context_menu;
mod code_cursor;
mod code_selection;
mod command_palette;
mod commit_graph;
mod diff_and_commit;
mod layout_modes;
mod nav_popover;
pub(crate) mod platform_host;
mod sidebar;
mod tabs_and_worktree;

mod fixtures;
use fixtures::*;

fn replace_search_input(cx: &mut gpui_kit::VisualTestContext, query: &str) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a backspace");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(query);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn focus_commit_search_shortcut(cx: &mut gpui_kit::VisualTestContext) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn mount_repo<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let path = repo.path.clone();
    let snapshot = repo.snapshot.clone();
    let history = repo.history.clone();
    let graph = repo.graph.clone();
    let commit_files = repo.commit_files.clone();
    let oid = history.head;
    let (app, cx) = cx.add_window_view(move |window, cx| {
        let mut app = crate::platform_host::new_test_desktop_app(window, cx);
        let tab = cx.new(|_| RepoTab::new(1, path));
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            tab.apply_history(history, graph);
            if let Some(oid) = oid {
                tab.apply_commit_files(oid, commit_files);
            }
            cx.notify();
        });
        app.push_test_repository_tab(1, tab.clone(), cx);
        app.tab_state.active_tab = Some(0);
        app.sync_file_tree(cx);
        app.sync_commit_file_tree(cx);
        app
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

fn mount_repo_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let path = repo.path.clone();
    let snapshot = repo.snapshot.clone();
    let history = repo.history.clone();
    let graph = repo.graph.clone();
    let commit_files = repo.commit_files.clone();
    let oid = history.head;
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| crate::platform_host::new_test_desktop_app(window, cx));
        let tab = cx.new(|_| RepoTab::new(1, path));
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            tab.apply_history(history, graph);
            if let Some(oid) = oid {
                tab.apply_commit_files(oid, commit_files);
            }
            cx.notify();
        });
        app.update(cx, |app, cx| {
            app.push_test_repository_tab(1, tab.clone(), cx);
            app.tab_state.active_tab = Some(0);
            app.sync_file_tree(cx);
            app.sync_commit_file_tree(cx);
        });
        built = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = built.expect("window builder creates the app entity");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

fn width(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) -> f32 {
    f32::from(
        cx.debug_bounds(selector)
            .expect("workspace column is laid out")
            .size
            .width,
    )
}

fn with_app<R>(cx: &mut gpui_kit::VisualTestContext, read: impl FnOnce(&gpui_kit::App) -> R) -> R {
    cx.update(|_, cx| read(cx))
}

fn element_exists(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn drag(
    cx: &mut gpui_kit::VisualTestContext,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    delta: gpui_kit::Pixels,
) {
    let to = gpui_kit::point(from.x + delta, from.y);
    cx.update(|window, cx| window.drag(from, to, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn active_graph_wip_offset(cx: &mut gpui_kit::VisualTestContext) -> usize {
    usize::from(cx.debug_bounds("commit-history-wip-row").is_some())
}

fn click_graph_visual_row(
    cx: &mut gpui_kit::VisualTestContext,
    visual_row: usize,
    modifiers: gpui_kit::Modifiers,
) {
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let position = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(f32::from(bounds.size.width) / 2.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    cx.update(|window, cx| {
        let previous = window.modifiers();
        window.change_modifiers(modifiers, cx);
        window.pointer_down(position, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Left, cx);
        window.change_modifiers(previous, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn click_graph_row(
    cx: &mut gpui_kit::VisualTestContext,
    row: usize,
    modifiers: gpui_kit::Modifiers,
) {
    let visual_row = row + active_graph_wip_offset(cx);
    click_graph_visual_row(cx, visual_row, modifiers);
}

fn right_click_graph_row(cx: &mut gpui_kit::VisualTestContext, row: usize) {
    let visual_row = row + active_graph_wip_offset(cx);
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let row_height = f32::from(rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let position = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(f32::from(bounds.size.width) * 0.55),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    cx.update(|window, cx| {
        window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn click_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
    cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
    cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
}

/// Clicks `Checkout this commit`, opening the `Checkout` submenu first when branches share the row.
fn click_checkout_detached(cx: &mut gpui_kit::VisualTestContext) {
    let detached = crate::t!("commit_menu.checkout_detached").to_string();
    if cx.update(|window, _| {
        window
            .within("popup-menu")
            .try_find_by_label(&detached)
            .is_none()
    }) {
        hover_label(cx, crate::t!("commit_menu.checkout").as_ref());
    }
    click_label(cx, &detached);
}

fn hover_label(cx: &mut gpui_kit::VisualTestContext, label: &str) {
    let bounds = cx.update(|window, _| window.find_by_label(label).bounds());
    cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

/// Narrows the graph to `branch` through the commit context menu.
fn enter_solo(cx: &mut gpui_kit::VisualTestContext, branch: &str) {
    let named = crate::t!("commit_menu.solo_named", name = branch).to_string();
    if cx.update(|window, _| window.try_find_by_label(&named).is_none()) {
        hover_label(cx, crate::t!("commit_menu.solo").as_ref());
    }
    click_label(cx, &named);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

/// The tracking branch of `branch`, or the empty string when it has none
/// (git exits non-zero in that case).
fn upstream_of(path: &std::path::Path, branch: &str) -> String {
    let output = GitCli::default()
        .output(
            path,
            &[
                "rev-parse",
                "--abbrev-ref",
                &format!("{branch}@{{upstream}}"),
            ],
            None,
        )
        .ok();
    output
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn commit_subjects(path: &std::path::Path) -> Vec<String> {
    let output = GitCli::default()
        .output(path, &["log", "--format=%s"], None)
        .expect("read the commit subjects");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn branch_exists(path: &std::path::Path, branch: &str) -> bool {
    let output = GitCli::default()
        .output(path, &["branch", "--list", branch], None)
        .expect("list branches");
    !String::from_utf8_lossy(&output.stdout).trim().is_empty()
}

fn mount_empty(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    cx.add_window_view(crate::platform_host::new_test_desktop_app)
}

fn with_test_context(name: &'static str, test: fn(&mut gpui_kit::TestAppContext)) {
    gpui_kit::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let mut cx = gpui_kit::TestAppContext::build(dispatcher.clone(), Some(name));
            let _entity_refcounts = cx.app.borrow().ref_counts_drop_handle();
            test(&mut cx);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
            drop(cx);
            dispatcher.drain_tasks();
        }),
    );
}

fn diff_mode(cx: &mut gpui_kit::VisualTestContext, app: &Entity<GitHunk>) -> DiffMode {
    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("active repository tab").read(cx);
        let target = tab.active_diff_target().expect("active diff target");
        app.file_tree_diff
            .diff_states
            .peek(&(tab.id, tab.active_worktree.clone(), target))
            .expect("diff state is cached for the active target")
            .read(cx)
            .mode()
    })
}

fn right_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
    let position = cx.update(|window, _| window.find(id).bounds().center());
    cx.update(|window, cx| {
        window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn sidebar_entry(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("sidebar-entry-{tab_id}-{group}-{identity}").into())
}

fn menu_has_label(cx: &mut gpui_kit::VisualTestContext, label: &str) -> bool {
    cx.update(|window, _| window.try_find_by_label(label).is_some())
}

fn double_click_element(cx: &mut gpui_kit::VisualTestContext, id: gpui_kit::ElementId) {
    let position = cx.update(|window, _| window.find(id).bounds().center());
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_move(position, None, modifiers);
    for click_count in 1..=2 {
        cx.simulate_event(gpui_kit::MouseDownEvent {
            button: gpui_kit::MouseButton::Left,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui_kit::MouseUpEvent {
            button: gpui_kit::MouseButton::Left,
            position,
            modifiers,
            click_count,
        });
    }
    cx.run_until_parked();
}

fn sidebar_menu_button(tab_id: u64, group: &str, identity: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(
        format!("sidebar-entry-menu:sidebar-entry-{tab_id}-{group}-{identity}").into(),
    )
}

#[allow(dead_code)]
fn commit_menu_labels() -> [String; 6] {
    [
        crate::t!("commit_menu.checkout").to_string(),
        crate::t!("commit_menu.create_branch").to_string(),
        crate::t!("commit_menu.cherry_pick").to_string(),
        crate::t!("commit_menu.reset_named", name = "main").to_string(),
        crate::t!("commit_menu.revert").to_string(),
        crate::t!("commit_menu.create_tag").to_string(),
    ]
}

/// Clicks a sidebar row and checks that the graph selected the commit the
/// row points at and scrolled its row to the middle of the viewport.
fn assert_sidebar_commit_jump(
    cx: &mut gpui_kit::VisualTestContext,
    app: &Entity<GitHunk>,
    tab_id: u64,
    group: &str,
    identity: &str,
    oid: [u8; 20],
) {
    let entry = sidebar_entry(tab_id, group, identity);
    cx.update(|window, cx| window.click(entry, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let (selected, offset, expected) = with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = app.active_tab().expect("repository tab");
        let tab = tab.read(cx);
        let index = tab
            .commit_index_by_oid(oid)
            .unwrap_or_else(|| panic!("{identity} points at a commit in the graph"));
        let wip_offset = crate::ui::commit_row_offset_for_tab(tab);
        let total_rows = tab.history().expect("graph history").commits.len() + wip_offset;
        let viewport = f32::from(app.graph_ui.commit_graph_scroll.bounds().size.height);
        let content_height = app.graph_ui.commit_graph_row_height * total_rows as f32;
        let expected = ((index + wip_offset) as f32 * app.graph_ui.commit_graph_row_height
            - (viewport - app.graph_ui.commit_graph_row_height) * 0.5)
            .clamp(0.0, (content_height - viewport).max(0.0));
        (
            tab.selected_commit(),
            app.graph_ui.commit_graph_offset_y,
            expected,
        )
    });
    assert_eq!(
        selected,
        Some(oid),
        "clicking {identity} selects its commit"
    );
    assert!(
        expected > 0.0,
        "{identity} should sit far enough down the graph to scroll"
    );
    assert!(
        (offset - expected).abs() < 1.0,
        "clicking {identity} should center its commit: {offset} vs {expected}"
    );
}

fn commit_oid_by_subject(tab: &RepoTab, subject: &str) -> [u8; 20] {
    tab.history()
        .expect("graph history")
        .commits
        .iter()
        .find(|commit| *commit.subject == *subject)
        .unwrap_or_else(|| panic!("history has {subject}"))
        .oid
}

fn clear_and_type_into(cx: &mut gpui_kit::VisualTestContext, element_id: &'static str, text: &str) {
    let bounds = cx.update(|window, _| window.find(element_id).bounds());
    let target = gpui_kit::point(bounds.left() + gpui_kit::px(32.), bounds.center().y);
    cx.simulate_click(target, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a backspace");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input(text);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn double_click_at(
    cx: &mut gpui_kit::VisualTestContext,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) {
    let modifiers = gpui_kit::Modifiers::default();
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 2,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                position,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 2,
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}
