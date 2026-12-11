use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffMode};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, ClickEvent, div};

use crate::GitHunk;
use crate::state::repo_tab::ActiveDiff;

pub(crate) fn render_diff(
    app: &mut GitHunk,
    cx: &mut gpui_kit::Context<GitHunk>,
) -> impl IntoElement {
    let Some(tab) = app.active_tab() else {
        return div();
    };
    let target = tab.read(cx).active_diff_target();
    let selected_path = target.as_ref().map(|target| target.path().to_path_buf());
    let has_diff = tab.read(cx).diff().is_some();
    let error = tab.read(cx).error.clone();
    let change = match target.as_ref() {
        Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
        _ => None,
    };
    let (added, removed, diff_state) = match target.as_ref() {
        Some(ActiveDiff::Comparison { comparison, path }) => {
            let stats = tab
                .read(cx)
                .comparison_diff()
                .map(|diff| (diff.added, diff.removed))
                .unwrap_or((0, 0));
            (
                stats.0,
                stats.1,
                app.comparison_diff_state(&tab, *comparison, path, cx),
            )
        }
        _ => {
            let stats = tab
                .read(cx)
                .diff()
                .map(|diff| (diff.added, diff.removed))
                .unwrap_or((0, 0));
            (stats.0, stats.1, app.diff_state(&tab, cx))
        }
    };
    let mode = diff_state.read(cx).mode();
    let busy = tab.read(cx).busy.is_some();
    let viewed = selected_path
        .as_ref()
        .is_some_and(|path| tab.read(cx).is_viewed(path));
    let colors = cx.theme().colors;

    let path_label = selected_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let action_id = selected_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();

    let content: AnyElement = if has_diff {
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(Diff::new(&diff_state).size_full())
            .into_any_element()
    } else if selected_path.is_some()
        && let Some(error) = error
    {
        div()
            .debug_selector(|| "diff-error".into())
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.danger)
            .child(crate::t!("diff.load_failed", error = error).to_string())
            .into_any_element()
    } else if selected_path.is_some() {
        div()
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.loading").to_string())
            .into_any_element()
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.select_file_hint").to_string())
            .into_any_element()
    };

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .debug_selector(|| "diff-view".into())
        .child(
            div()
                .h_11()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(path_label),
                )
                .when(has_diff, |toolbar| {
                    toolbar
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .text_xs()
                                .child(div().text_color(colors.success).child(format!("+{added}")))
                                .child(
                                    div().text_color(colors.danger).child(format!("−{removed}")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("diff-previous-change")
                                        .icon(Icon::new(AssetIconName::ArrowUp))
                                        .small()
                                        .ghost()
                                        .tooltip(crate::t!("diff.previous_change").to_string())
                                        .accessibility_label(
                                            crate::t!("diff.previous_change").to_string(),
                                        )
                                        .debug_selector(|| "diff-previous-change".into())
                                        .on_click({
                                            let state = diff_state.clone();
                                            cx.listener(move |_, _: &ClickEvent, _, cx| {
                                                state.update(cx, |state, cx| {
                                                    state.previous_change(cx)
                                                });
                                                cx.notify();
                                            })
                                        }),
                                )
                                .child(
                                    Button::new("diff-next-change")
                                        .icon(Icon::new(AssetIconName::ArrowDown))
                                        .small()
                                        .ghost()
                                        .tooltip(crate::t!("diff.next_change").to_string())
                                        .accessibility_label(
                                            crate::t!("diff.next_change").to_string(),
                                        )
                                        .debug_selector(|| "diff-next-change".into())
                                        .on_click({
                                            let state = diff_state.clone();
                                            cx.listener(move |_, _: &ClickEvent, _, cx| {
                                                state.update(cx, |state, cx| state.next_change(cx));
                                                cx.notify();
                                            })
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("diff-mode-split")
                                        .icon(Icon::new(AssetIconName::Columns2))
                                        .small()
                                        .when(mode == DiffMode::Split, |button| button.secondary())
                                        .when(mode != DiffMode::Split, |button| button.ghost())
                                        .toggled(mode == DiffMode::Split)
                                        .tooltip(crate::t!("diff.mode_split").to_string())
                                        .accessibility_label(
                                            crate::t!("diff.mode_split").to_string(),
                                        )
                                        .debug_selector(|| "diff-mode-split".into())
                                        .on_click({
                                            let state = diff_state.clone();
                                            cx.listener(move |app, _: &ClickEvent, _, cx| {
                                                app.set_diff_mode(&state, DiffMode::Split, cx);
                                            })
                                        }),
                                )
                                .child(
                                    Button::new("diff-mode-unified")
                                        .icon(Icon::new(AssetIconName::Rows3))
                                        .small()
                                        .when(mode == DiffMode::Unified, |button| {
                                            button.secondary()
                                        })
                                        .when(mode != DiffMode::Unified, |button| button.ghost())
                                        .toggled(mode == DiffMode::Unified)
                                        .tooltip(crate::t!("diff.mode_unified").to_string())
                                        .accessibility_label(
                                            crate::t!("diff.mode_unified").to_string(),
                                        )
                                        .debug_selector(|| "diff-mode-unified".into())
                                        .on_click({
                                            let state = diff_state.clone();
                                            cx.listener(move |app, _: &ClickEvent, _, cx| {
                                                app.set_diff_mode(&state, DiffMode::Unified, cx);
                                            })
                                        }),
                                ),
                        )
                })
                .when(
                    matches!(target, Some(ActiveDiff::Worktree { .. }))
                        && selected_path.is_some()
                        && change.is_some(),
                    |toolbar| {
                        toolbar
                            .child(
                                Button::new(format!("toggle-viewed:{action_id}"))
                                    .label(if viewed {
                                        crate::t!("diff.reviewed").to_string()
                                    } else {
                                        crate::t!("diff.mark_reviewed").to_string()
                                    })
                                    .small()
                                    .ghost()
                                    .disabled(busy)
                                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                        app.toggle_viewed(cx)
                                    })),
                            )
                            .child(
                                Button::new(format!("stage:{action_id}"))
                                    .label(
                                        if change.as_ref().is_some_and(|change| change.is_staged())
                                        {
                                            crate::t!("diff.unstage").to_string()
                                        } else {
                                            crate::t!("diff.stage").to_string()
                                        },
                                    )
                                    .small()
                                    .primary()
                                    .disabled(busy || change.is_none())
                                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                        app.stage_selected(cx);
                                    })),
                            )
                    },
                )
                .child(
                    Button::new("diff-close")
                        .icon(Icon::new(AssetIconName::X))
                        .small()
                        .ghost()
                        .tooltip(crate::t!("diff.close").to_string())
                        .accessibility_label(crate::t!("diff.close").to_string())
                        .debug_selector(|| "diff-close".into())
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.show_graph(cx);
                        })),
                ),
        )
        .child(content)
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext;
    use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
    use std::path::Path;

    #[test]
    fn empty_file_additions_and_deletions_are_accepted_by_native_diff() {
        for (before, after) in [(None, Some(b"".as_slice())), (Some(b"".as_slice()), None)] {
            let diff = review_model::diff_engine::diff_blobs_with_presence(
                Path::new("empty.txt"),
                before,
                after,
            )
            .unwrap();
            let files = DiffFile::parse(&diff.patch).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path(), "empty.txt");
        }
    }

    #[test]
    fn generated_patch_is_accepted_by_native_diff() {
        let diff = git_core::diff_contents(Path::new("src/a b.rs"), b"one\ntwo\n", b"one\nthree\n")
            .unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "src/a b.rs");
    }

    #[test]
    fn generated_binary_patch_is_accepted_by_native_diff() {
        let diff = git_core::diff_contents(Path::new("image.png"), b"abc", b"a\0c").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].is_binary());
    }

    #[gpui_kit::test]
    fn native_diff_state_switches_modes_without_replacing_files(cx: &mut gpui_kit::TestAppContext) {
        let diff = git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        let state = cx.new(|cx| DiffState::new(files, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Split, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Split);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Unified, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);
    }
}
