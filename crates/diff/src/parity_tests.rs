//! Unit tests adapted from `gpui-component-1.1.0/src/diff/*_tests.rs` to
//! guarantee feature parity across parsing, inline diff, highlight precedence,
//! review folding/collapse, selection lifecycle, copy, decorations, and headers.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::Theme;
use gpui_kit::{
    AppContext as _, Context, Entity, FontStyle, FontWeight, HighlightStyle, IntoElement,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
    rgb,
};

use crate::highlight::compute_line_highlights;
use crate::row_chrome::{line_decoration_bg, word_highlight_bg};
use crate::*;

const TWO_FILE_PATCH: &str = "\
diff --git a/first.txt b/first.txt
--- a/first.txt
+++ b/first.txt
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
diff --git a/second.txt b/second.txt
--- a/second.txt
+++ b/second.txt
@@ -10 +10 @@
-ten
+TEN
";

fn record_events(
    cx: &mut TestAppContext,
    state: &Entity<NativeDiffState>,
) -> (Rc<RefCell<Vec<NativeDiffEvent>>>, gpui_kit::Subscription) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let sub = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(state, move |_, event, _| {
            events.borrow_mut().push(event.clone());
        })
    });
    (events, sub)
}

fn code_rows(state: &NativeDiffState, file_ix: usize) -> usize {
    state
        .projected()
        .rows
        .iter()
        .filter(|row| {
            row.file_ix == file_ix
                && matches!(
                    row.kind,
                    DisplayRowKind::UnifiedLine { .. } | DisplayRowKind::SplitLine { .. }
                )
        })
        .count()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

#[test]
fn parser_handles_whitespace_stripped_empty_context_lines_and_file_boundaries() {
    let patch = "--- a/a\n+++ b/a\n@@ -1,3 +1,3 @@\n first\n\n-old\n+new\n";
    let files = DiffDocumentFile::parse(patch).expect("parse empty context line");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].hunks[0].lines.len(), 4);
    assert_eq!(files[0].hunks[0].lines[1].kind, LineKind::Context);
    assert_eq!(files[0].hunks[0].lines[1].text.as_ref(), "");
    assert_eq!(files[0].hunks[0].lines[1].old_line, Some(2));
    assert_eq!(files[0].hunks[0].lines[1].new_line, Some(2));

    let two_files =
        "--- a/a\n+++ b/a\n@@ -1 +1 @@\n-old\n+new\n\n--- a/b\n+++ b/b\n@@ -1 +1 @@\n-x\n+y\n";
    let parsed = DiffDocumentFile::parse(two_files).expect("parse two files separated by blank");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].path, "a");
    assert_eq!(parsed[1].path, "b");
}

#[test]
fn parser_decodes_quoted_utf8_git_paths_and_spaces_in_paths() {
    let quoted = concat!(
        "diff --git \"a/\\344\\270\\255.rs\" \"b/\\344\\270\\255.rs\"\n",
        "--- \"a/\\344\\270\\255.rs\"\n",
        "+++ \"b/\\344\\270\\255.rs\"\n",
        "@@ -1,2 +1,2 @@\n",
        " --- source text\n",
        "-old\n",
        "+new\n",
    );
    let files = DiffDocumentFile::parse(quoted).expect("parse quoted utf8 path");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "中.rs");
    assert_eq!(files[0].hunks[0].lines[0].text.as_ref(), "--- source text");

    let spaced = "diff --git a/dir with space/a.rs b/dir with space/a.rs\n\
index 1..2 100644\n\
--- a/dir with space/a.rs\n\
+++ b/dir with space/a.rs\n\
@@ -1 +1 @@\n\
-old\n\
+new\n";
    let files = DiffDocumentFile::parse(spaced).expect("parse path with spaces");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "dir with space/a.rs");
}

#[test]
fn parser_reports_all_git_statuses_including_copied_and_sparse_hunks() {
    let patch = concat!(
        "diff --git a/new b/new\nnew file mode 100644\n--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+a\n",
        "diff --git a/old b/old\ndeleted file mode 100644\n--- a/old\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n",
        "diff --git a/from b/to\nsimilarity index 100%\nrename from from\nrename to to\n",
        "diff --git a/src b/copy\nsimilarity index 100%\ncopy from src\ncopy to copy\n",
        "diff --git a/edit b/edit\n--- a/edit\n+++ b/edit\n@@ -5,2 +5,2 @@\n x\n-y\n+z\n@@ -20 +20 @@\n-p\n+q\n",
    );
    let files = DiffDocumentFile::parse(patch).expect("parse all statuses");
    assert_eq!(
        files
            .iter()
            .map(DiffDocumentFile::status)
            .collect::<Vec<_>>(),
        [
            DiffFileStatus::Added,
            DiffFileStatus::Deleted,
            DiffFileStatus::Renamed,
            DiffFileStatus::Copied,
            DiffFileStatus::Modified,
        ]
    );
    assert_eq!(files[2].old_path.as_deref(), Some("from"));
    assert_eq!(files[2].path, "to");
    assert_eq!(files[3].old_path.as_deref(), Some("src"));
    assert_eq!(files[3].path, "copy");
    assert_eq!(files[4].gap_bounds(0), Some((1, 1, 4)));
    assert_eq!(files[4].gap_bounds(1), Some((7, 7, 13)));
    assert_eq!(files[0].gap_bounds(0), Some((1, 1, 0)).filter(|t| t.2 > 0));
}

#[test]
fn parser_preserves_unicode_content_in_hunks() {
    let patch = "--- a/a\n+++ b/a\n@@ -1,2 +1,2 @@\n é\n-中\n+😀\n";
    let files = DiffDocumentFile::parse(patch).expect("parse unicode hunk");
    assert_eq!(files[0].hunks[0].lines[0].text.as_ref(), "é");
    assert_eq!(files[0].hunks[0].lines[1].text.as_ref(), "中");
    assert_eq!(files[0].hunks[0].lines[2].text.as_ref(), "😀");
}

#[test]
#[allow(clippy::single_range_in_vec_init)]
fn inline_highlights_pair_only_adjacent_change_blocks_and_unpaired_lines_stay_empty() {
    let separated = "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@\n-let total = price * count;\n same\n+let total = cost * count;\n+added\n";
    let mut file = DiffDocumentFile::parse(separated).unwrap().remove(0);
    file.recompute_inline_highlights(Some(DiffInlineUnit::Word));
    assert!(
        file.hunks[0]
            .lines
            .iter()
            .all(|l| l.word_highlights.is_empty()),
        "deletion and addition separated by context must not pair"
    );

    let paired = "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n-let total = price * count;\n+let total = cost * count;\n+added\n";
    let mut file = DiffDocumentFile::parse(paired).unwrap().remove(0);
    file.recompute_inline_highlights(Some(DiffInlineUnit::Word));
    assert_eq!(file.hunks[0].lines[0].word_highlights.as_slice(), &[12..17]);
    assert_eq!(file.hunks[0].lines[1].word_highlights.as_slice(), &[12..16]);
    assert!(file.hunks[0].lines[2].word_highlights.is_empty());

    file.recompute_inline_highlights(None);
    assert!(
        file.hunks[0]
            .lines
            .iter()
            .all(|l| l.word_highlights.is_empty())
    );
}

#[gpui_kit::test]
fn inline_max_line_length_and_presentation_options_preserve_selection_and_scroll_silently(
    cx: &mut TestAppContext,
) {
    let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-let total = price;\n+let total = cost;\n";
    let state = cx.new(|cx| NativeDiffState::from_patch(patch, cx).with_inline_max_line_length(5));
    let count_highlights = |state: &Entity<NativeDiffState>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            state.read(cx).files()[0].hunks[0]
                .lines
                .iter()
                .map(|l| l.word_highlights.len())
                .sum::<usize>()
        })
    };
    assert_eq!(count_highlights(&state, cx), 0);

    let range = DiffLineRange::new("a.txt", DiffSide::Modified, 1, 1);
    state.update(cx, |s, cx| {
        s.set_selected_lines(Some(range.clone()), cx);
    });
    let (events, _sub) = record_events(cx, &state);
    state.update(cx, |s, cx| {
        let top = s.list_state().logical_scroll_top().item_ix;
        s.set_inline_max_line_length(2048, cx);
        assert_eq!(s.inline_max_line_length(), 2048);
        s.set_inline_unit(Some(DiffInlineUnit::Character), cx);
        s.set_expansion_lines(5, cx);
        s.set_min_collapsed_lines(4, cx);
        assert_eq!(s.selected_lines(), Some(range));
        assert_eq!(s.list_state().logical_scroll_top().item_ix, top);
        assert_eq!(s.inline_unit(), Some(DiffInlineUnit::Character));
        assert_eq!(s.expansion_lines(), 5);
        assert_eq!(s.min_collapsed_lines(), 4);
    });
    assert!(count_highlights(&state, cx) > 0);
    assert!(events.borrow().is_empty());
}

#[gpui_kit::test]
fn overlapping_syntax_inline_search_and_selection_preserve_foreground_and_precedence(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let colors = cx.update(|cx| Theme::global(cx).colors);
    let text = "你好 world"; // 6 bytes CJK + 1 space + 5 bytes ASCII = 12 bytes
    let syntax_color = rgb(0x336699).into();
    let inline_bg = word_highlight_bg(LineKind::Added, &colors).expect("inline bg");
    let search_bg = colors.warning.opacity(0.6);

    let syntax = vec![
        (
            0..text.len(),
            HighlightStyle {
                color: Some(syntax_color),
                ..Default::default()
            },
        ),
        (
            7..12,
            HighlightStyle {
                font_weight: Some(FontWeight::BOLD),
                font_style: Some(FontStyle::Italic),
                ..Default::default()
            },
        ),
    ];
    let highlights = compute_line_highlights(
        text,
        &syntax,
        std::slice::from_ref(&(3..10)),
        &[(7..12, Some(search_bg), true)],
        Some(1..11), // deliberately mid-UTF8 on '你'
        Some(inline_bg),
        &colors,
    );
    assert!(!highlights.is_empty());
    for (range, style) in &highlights {
        assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        assert_eq!(style.color, Some(syntax_color));
    }
    // Nested syntax span preserves bold+italic alongside foreground color.
    let world_span = highlights
        .iter()
        .find(|(r, _)| r.start == 7)
        .expect("world span");
    assert_eq!(world_span.1.font_weight, Some(FontWeight::BOLD));
    assert_eq!(world_span.1.font_style, Some(FontStyle::Italic));
    // Selection overrides search overrides inline word highlight.
    assert_eq!(world_span.1.background_color, Some(colors.selection));
    let tail_search = highlights
        .iter()
        .find(|(r, _)| r.start == 11 && r.end == 12)
        .expect("search outside selection");
    assert_eq!(tail_search.1.background_color, Some(search_bg));
}

#[gpui_kit::test]
fn collapsed_files_survive_set_files_and_all_files_collapse_toggle(cx: &mut TestAppContext) {
    let state = cx.new(|cx| NativeDiffState::from_patch(TWO_FILE_PATCH, cx));
    state.update(cx, |s, cx| {
        assert!(code_rows(s, 0) > 0);
        assert!(s.set_file_collapsed("first.txt", true, cx));
        assert!(s.is_file_collapsed("first.txt"));
        assert_eq!(code_rows(s, 0), 0);

        // Replacement in reversed order still preserves collapsed state by path.
        let mut rev = DiffDocumentFile::parse(TWO_FILE_PATCH).unwrap();
        rev.reverse();
        s.set_files(rev, cx);
        assert!(s.is_file_collapsed("first.txt"));
        assert!(!s.is_file_collapsed("second.txt"));

        // Revealing a line expands its collapsed file.
        assert!(s.scroll_to_line(
            DiffLinePosition::new("first.txt", DiffSide::Modified, 2),
            cx
        ));
        assert!(!s.is_file_collapsed("first.txt"));

        s.set_all_files_collapsed(true, cx);
        assert!(s.is_file_collapsed("first.txt"));
        assert!(s.is_file_collapsed("second.txt"));
        assert_eq!(code_rows(s, 0) + code_rows(s, 1), 0);

        s.set_all_files_collapsed(false, cx);
        assert!(!s.is_file_collapsed("first.txt"));
        assert!(!s.is_file_collapsed("second.txt"));
        assert!(code_rows(s, 0) > 0 && code_rows(s, 1) > 0);
    });
}

#[gpui_kit::test]
fn line_selection_gesture_emits_lifecycle_and_copies_unicode_ranges(cx: &mut TestAppContext) {
    let state = cx.new(|cx| NativeDiffState::from_patch(TWO_FILE_PATCH, cx));
    let (events, _sub) = record_events(cx, &state);
    let pos = |side, line| DiffLinePosition::new("first.txt", side, line);
    state.update(cx, |s, cx| {
        s.begin_gutter_drag(pos(DiffSide::Original, 1), cx);
        s.update_gutter_drag(pos(DiffSide::Original, 2), cx);
        // Dragging into another file does not change selection.
        s.update_gutter_drag(
            DiffLinePosition::new("second.txt", DiffSide::Original, 10),
            cx,
        );
        let finished = s.finish_gutter_drag(cx);
        assert_eq!(
            finished,
            Some(DiffLineRange::new("first.txt", DiffSide::Original, 1, 2))
        );
    });
    let recorded = events.borrow();
    assert!(
        recorded
            .iter()
            .any(|e| matches!(e, NativeDiffEvent::GutterAddCommentRange(_)))
    );

    // Unicode / CJK / emoji selection across Added & Deleted files.
    let uni_patch = "\
diff --git a/uni.txt b/uni.txt
--- a/uni.txt
+++ b/uni.txt
@@ -1,2 +1,2 @@
-\t旧值 🦀
+\t新值 👩‍💻
 尾部
";
    let uni_doc = DiffDocument::from_patch(uni_patch);
    let orig_sel = DiffSelection::Lines(DiffLineRange::new("uni.txt", DiffSide::Original, 1, 2));
    assert_eq!(
        extract_selected_text(&uni_doc, &orig_sel),
        "\t旧值 🦀\n尾部"
    );
    let mod_sel = DiffSelection::Lines(DiffLineRange::new("uni.txt", DiffSide::Modified, 1, 1));
    assert_eq!(extract_selected_text(&uni_doc, &mod_sel), "\t新值 👩‍💻");
}

#[gpui_kit::test]
fn has_line_includes_folded_lines_and_excludes_absent_lines(cx: &mut TestAppContext) {
    let original: String = (1..=100).map(|i| format!("line {i}\n")).collect();
    let full_lines: std::sync::Arc<Vec<std::sync::Arc<str>>> =
        std::sync::Arc::new(original.lines().map(std::sync::Arc::from).collect());
    let patch = "\
diff --git a/long.txt b/long.txt
--- a/long.txt
+++ b/long.txt
@@ -1,2 +1,2 @@
-line 1
+first
 line 2
";
    let file = DiffDocumentFile::parse(patch)
        .unwrap()
        .remove(0)
        .with_full_lines(Some(full_lines.clone()), Some(full_lines));
    let state = cx.new(|cx| NativeDiffState::new(vec![file], cx));
    cx.update(|cx| {
        let s = state.read(cx);
        let far = DiffLinePosition::new("long.txt", DiffSide::Modified, 80);
        assert!(s.projected().row_for_line(&far).is_none());
        assert!(s.document().has_line(&far));
        assert!(!s.document().has_line(&DiffLinePosition::new(
            "long.txt",
            DiffSide::Modified,
            9000
        )));
        assert!(
            !s.document()
                .has_line(&DiffLinePosition::new("other.txt", DiffSide::Modified, 1))
        );
    });
}

#[gpui_kit::test]
fn decorations_last_supplied_wins_and_binary_notice_renders_painted_text(cx: &mut TestAppContext) {
    let red = gpui_kit::red();
    let blue = gpui_kit::blue();
    let decorations = vec![
        DiffDecoration::new(DiffLineRange::new("file.txt", DiffSide::Modified, 2, 4))
            .with_background(red),
        DiffDecoration::new(DiffLineRange::new("file.txt", DiffSide::Modified, 4, 4))
            .with_background(blue),
    ];
    let bg_at = |line| {
        line_decoration_bg(
            &DiffLinePosition::new("file.txt", DiffSide::Modified, line),
            &decorations,
        )
    };
    assert_eq!(bg_at(1), None);
    assert_eq!(bg_at(2), Some(red));
    assert_eq!(bg_at(4), Some(blue));
    assert_eq!(bg_at(5), None);

    // Binary file renders a notice row rather than empty content or +/- stats.
    struct Host(Entity<NativeDiffState>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(500.0))
                .h(px(240.0))
                .child(NativeDiff::new(&self.0))
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let binary_patch =
        "diff --git a/image.png b/image.png\nBinary files a/image.png and b/image.png differ\n";
    let state = cx.new(|cx| NativeDiffState::from_patch(binary_patch, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host(state)
    });
    for _ in 0..2 {
        draw(cx);
    }
    assert!(
        cx.debug_bounds("diff-notice-row").is_some(),
        "binary notice row should be rendered"
    );
    cx.update(|_, cx| {
        let s = state.read(cx);
        assert!(s.files()[0].is_binary());
        assert!(
            s.projected().rows.iter().any(|r| matches!(
                r.kind,
                DisplayRowKind::Notice {
                    is_binary: true,
                    ..
                }
            )),
            "binary file projects a Notice row"
        );
        assert!(
            !s.projected().rows.iter().any(|r| matches!(
                r.kind,
                DisplayRowKind::UnifiedLine { .. } | DisplayRowKind::SplitLine { .. }
            )),
            "binary file projects no code rows"
        );
    });
}
