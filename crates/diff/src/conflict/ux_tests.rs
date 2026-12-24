use super::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Context, IntoElement, Modifiers, MouseButton, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, point, px,
};

struct InteractiveHost {
    model: ThreeWayConflictModel,
    result_editor: gpui_kit::Entity<gpui_kit::component::input::EditorState>,
    current_scroll: ConflictPaneScroll,
    incoming_scroll: ConflictPaneScroll,
    focus_handle: gpui_kit::FocusHandle,
    cursor: Option<(ConflictSide, usize)>,
    show_search_overlay: bool,
    search_input: gpui_kit::Entity<gpui_kit::component::input::InputState>,
}

impl Render for InteractiveHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = gpui_kit::component::ActiveTheme::theme(&**cx).colors;
        let overlay = self.show_search_overlay.then(|| {
            crate::render_editor_search_overlay(
                crate::EditorSearchBarProps {
                    id_prefix: "conflict-result",
                    input: self.search_input.clone(),
                    case_sensitive: false,
                    whole_word: false,
                    match_count: 1,
                    active_index: Some(0),
                },
                crate::EditorSearchBarCallbacks {
                    on_toggle_case_sensitive: Rc::new(|_, _| {}),
                    on_toggle_whole_word: Rc::new(|_, _| {}),
                    on_step: Rc::new(|_, _, _| {}),
                    on_close: Rc::new(|_, _| {}),
                },
                colors,
            )
        });
        div()
            .w(px(900.0))
            .h(px(480.0))
            .flex()
            .child(render_conflict_workspace(
                ConflictWorkspaceProps {
                    path: Some(Path::new("src/demo.rs")),
                    mode: ConflictViewMode::TwoPlusOne,
                    show_base: false,
                    inline_editing: false,
                    busy: false,
                    model: &self.model,
                    result_textarea: &self.result_editor,
                    cursor: self.cursor,
                    focus_handle: Some(&self.focus_handle),
                    current_scroll: &self.current_scroll,
                    incoming_scroll: &self.incoming_scroll,
                    span_highlights: &[],
                    search_overlays: Vec::new(),
                    result_search_overlay: overlay,
                    font_size: px(12.0),
                    ui_zoom: 1.0,
                    labels: &ConflictEditorLabels::default(),
                    render_line_trailing: None,
                },
                ConflictWorkspaceCallbacks {
                    on_toggle_side: Rc::new(|_, _, _, _| {}),
                    on_set_choice: Rc::new(|_, _, _, _| {}),
                    on_sync_result_from_choices: Rc::new(|_, _, _| {}),
                    on_toggle_inline_editing: Rc::new(|_, _, _| {}),
                    on_click_line: Rc::new(|_, _, _, _| {}),
                    on_select_word: Rc::new(|_, _, _, _, _, _| {}),
                    on_line_context_menu: None,
                    on_request_redraw: None,
                },
                colors,
                cx,
            ))
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn conflict_caret_blinks_and_stops_on_blur_and_folding_is_hover_only(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let working = concat!(
        "fn demo() {\n",
        "    let a = 1;\n",
        "    let b = 2;\n",
        "    let c = 3;\n",
        "}\n",
        "<<<<<<< HEAD\n",
        "let ours = 1;\n",
        "=======\n",
        "let theirs = 2;\n",
        ">>>>>>> feat\n",
    );

    let (view, cx) = cx.add_window_view(|window, cx| {
        let model = ThreeWayConflictModel::parse(working, None);
        let result_editor = cx.new(|cx| gpui_kit::component::input::EditorState::new(window, cx));
        let search_input = cx.new(|cx| gpui_kit::component::input::InputState::new(window, cx));
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        InteractiveHost {
            model,
            result_editor,
            current_scroll: ConflictPaneScroll::new(),
            incoming_scroll: ConflictPaneScroll::new(),
            focus_handle,
            cursor: Some((ConflictSide::Current, 1)),
            show_search_overlay: false,
            search_input,
        }
    });
    draw(cx);
    cx.update(|window, cx| {
        window.activate_window();
        let fh = view.read(cx).focus_handle.clone();
        fh.focus(window, cx);
    });
    draw(cx);
    let caret = view.read_with(cx, |v, _| Rc::clone(&v.current_scroll.caret));
    assert!(
        caret.borrow().visible(),
        "focused conflict pane shows caret"
    );
    assert!(
        caret.borrow().is_task_running(),
        "focused conflict caret must schedule blink task"
    );
    assert!(cx.debug_bounds("conflict-text-caret").is_some());

    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(550));
    draw(cx);
    assert!(
        !caret.borrow().visible(),
        "caret must blink off after interval"
    );

    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(550));
    draw(cx);
    assert!(caret.borrow().visible(), "caret must blink back on");

    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    assert!(
        !caret.borrow().is_task_running(),
        "blur must stop blink timer"
    );
    assert!(cx.debug_bounds("conflict-text-caret").is_none());

    // Folding chevrons appear only on gutter hover (or when folded).
    assert!(cx.debug_bounds("conflict-fold-toggle").is_none());
    assert!(cx.debug_bounds("conflict-fold-placeholder").is_none());
    let current_pane = cx.debug_bounds("conflict-pane-current").unwrap();
    cx.simulate_mouse_move(
        point(
            current_pane.left() + px(24.0),
            current_pane.top() + px(48.0),
        ),
        None,
        Modifiers::default(),
    );
    draw(cx);
    assert!(cx.debug_bounds("conflict-fold-toggle").is_some());
    cx.simulate_mouse_move(
        point(
            current_pane.left() + px(220.0),
            current_pane.top() + px(48.0),
        ),
        None,
        Modifiers::default(),
    );
    draw(cx);
    assert!(cx.debug_bounds("conflict-fold-toggle").is_none());

    // When folded, both the expand chevron and ··· placeholder stay visible.
    view.update(cx, |v, cx| {
        v.current_scroll
            .folded_lines
            .borrow_mut()
            .insert((ConflictSide::Current, 1));
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("conflict-fold-toggle").is_some());
    assert!(cx.debug_bounds("conflict-fold-placeholder").is_some());
    view.update(cx, |v, cx| {
        v.current_scroll
            .folded_lines
            .borrow_mut()
            .remove(&(ConflictSide::Current, 1));
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("conflict-fold-toggle").is_none());
    assert!(cx.debug_bounds("conflict-fold-placeholder").is_none());

    // Floating search overlay preserves result pane height.
    let result_h_before = cx.debug_bounds("conflict-pane-result").unwrap().size.height;
    view.update(cx, |v, cx| {
        v.show_search_overlay = true;
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("conflict-result-search-bar").is_some());
    let result_h_after = cx.debug_bounds("conflict-pane-result").unwrap().size.height;
    assert_eq!(result_h_before, result_h_after);
}

#[gpui_kit::test]
fn conflict_horizontal_swipe_without_horizontal_overflow_does_not_scroll_vertically(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut working = String::new();
    for i in 1..=80 {
        working.push_str(&format!("let a{i} = {i};\n"));
    }
    working.push_str("<<<<<<< HEAD\nlet x = 1;\n=======\nlet x = 2;\n>>>>>>> feat\n");

    let (view, cx) = cx.add_window_view(|window, cx| {
        let model = ThreeWayConflictModel::parse(&working, None);
        let result_editor = cx.new(|cx| gpui_kit::component::input::EditorState::new(window, cx));
        let search_input = cx.new(|cx| gpui_kit::component::input::InputState::new(window, cx));
        InteractiveHost {
            model,
            result_editor,
            current_scroll: ConflictPaneScroll::new(),
            incoming_scroll: ConflictPaneScroll::new(),
            focus_handle: cx.focus_handle(),
            cursor: None,
            show_search_overlay: false,
            search_input,
        }
    });
    for _ in 0..3 {
        draw(cx);
    }

    let pane = cx.debug_bounds("conflict-pane-current").unwrap();
    let before_y = view.read_with(cx, |v, _| {
        v.current_scroll.vertical.0.borrow().base_handle.offset().y
    });
    for (phase, dx, dy) in [
        (TouchPhase::Started, px(-24.0), px(-4.0)),
        (TouchPhase::Moved, px(-30.0), px(-5.0)),
        (TouchPhase::Ended, px(0.0), px(0.0)),
    ] {
        cx.simulate_event(ScrollEvent {
            position: point(pane.left() + px(120.0), pane.top() + px(100.0)),
            delta: ScrollDelta::Pixels(point(dx, dy)),
            touch_phase: phase,
            ..Default::default()
        });
        draw(cx);
    }
    let after_y = view.read_with(cx, |v, _| {
        v.current_scroll.vertical.0.borrow().base_handle.offset().y
    });
    assert_eq!(
        before_y, after_y,
        "horizontal swipe without horizontal overflow must not scroll conflict pane vertically"
    );
}

#[gpui_kit::test]
fn conflict_pane_supports_drag_selection_copy_select_all_and_escape(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let working = "fn alpha() {}\n<<<<<<< HEAD\nlet x = 1;\n=======\nlet x = 2;\n>>>>>>> feat\nfn omega() {}\n";
    let (view, cx) = cx.add_window_view(|window, cx| {
        let model = ThreeWayConflictModel::parse(working, None);
        let result_editor = cx.new(|cx| gpui_kit::component::input::EditorState::new(window, cx));
        let search_input = cx.new(|cx| gpui_kit::component::input::InputState::new(window, cx));
        InteractiveHost {
            model,
            result_editor,
            current_scroll: ConflictPaneScroll::new(),
            incoming_scroll: ConflictPaneScroll::new(),
            focus_handle: cx.focus_handle(),
            cursor: Some((ConflictSide::Current, 1)),
            show_search_overlay: false,
            search_input,
        }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Drag across CommonLine (row 0) and HunkLine (row 2) on Current pane.
    let r0 = cx.update(|window, _| window.find(("conflict-pane-current", 0usize)).bounds());
    let r2 = cx.update(|window, _| window.find(("conflict-pane-current", 2usize)).bounds());
    let start_pt = point(r0.left() + px(64.0), r0.center().y);
    let end_pt = point(r2.left() + px(220.0), r2.center().y);
    cx.simulate_mouse_down(start_pt, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end_pt, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end_pt, MouseButton::Left, Modifiers::default());
    draw(cx);

    let selected = view.read_with(cx, |v, _| v.current_scroll.selected_text());
    assert!(
        selected.contains("alpha") && selected.contains("let x = 1;"),
        "expected drag selection across common and hunk lines, got: {selected:?}"
    );

    // Cmd/Ctrl+C copies the selected text to the clipboard.
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-c");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-c");
    draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|i| i.text()),
        Some(selected)
    );

    // Escape clears selection.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(view.read_with(cx, |v, _| v.current_scroll.selected_text().is_empty()));

    // Cmd/Ctrl+A selects all code lines in the active Current pane.
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a");
    draw(cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.current_scroll.selected_text()),
        "fn alpha() {}\nlet x = 1;\nfn omega() {}"
    );
}
