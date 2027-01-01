use githunk_diff::{DiffDocumentFile as DiffFile, *};

#[gpui_kit::test]
fn diff_search_input_supports_mouse_selection_after_diff_drag(cx: &mut gpui_kit::TestAppContext) {
    use crate::ui::diff_viewer::{
        CodePointerCallbacks, DiffViewerCallbacks, DiffViewerProps, render_diff,
    };
    use githunk_diff::NativeDiffState as DiffState;
    use gpui_kit::AppContext as _;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::component::input::InputState;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        Context, Entity, Focusable as _, Modifiers, MouseButton, Render, Window, div, point, px,
    };
    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;

    struct Harness {
        diff_state: Entity<DiffState>,
        search_input: Entity<InputState>,
        surface_mouse_downs: Rc<Cell<usize>>,
        code_text_dragging: Rc<Cell<bool>>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let colors = cx.theme().colors;
            let search_overlays = render_diff_search_overlays(
                DiffSearchOverlayProps {
                    split_mode: false,
                    has_left: false,
                    has_right: true,
                    left: DiffSearchPaneProps {
                        open: false,
                        input: self.search_input.clone(),
                        options: DiffSearchOptions::default(),
                        match_count: 0,
                        active_index: None,
                        regex_error: None,
                    },
                    right: DiffSearchPaneProps {
                        open: true,
                        input: self.search_input.clone(),
                        options: DiffSearchOptions::default(),
                        match_count: 1,
                        active_index: Some(0),
                        regex_error: None,
                    },
                },
                DiffSearchBarCallbacks {
                    on_toggle_case_sensitive: Rc::new(|_, _, _| {}),
                    on_toggle_whole_word: Rc::new(|_, _, _| {}),
                    on_toggle_regex: Rc::new(|_, _, _| {}),
                    on_step: Rc::new(|_, _, _, _| {}),
                    on_close: Rc::new(|_, _, _| {}),
                },
                colors,
            );
            let surface_mouse_downs = self.surface_mouse_downs.clone();
            let code_text_dragging_down = self.code_text_dragging.clone();
            let code_text_dragging_up = self.code_text_dragging.clone();
            let diff_state_for_up = self.diff_state.clone();
            div()
                .w(px(800.0))
                .h(px(400.0))
                .flex()
                .child(gpui_kit::base::TextSelectionLayer)
                .child(render_diff(
                    DiffViewerProps {
                        selected_path: Some(std::path::PathBuf::from("a.rs")),
                        old_path: None,
                        has_diff: true,
                        error: None,
                        is_working_tree: false,
                        has_change: false,
                        change_is_staged: false,
                        change_is_conflict: false,
                        added: 1,
                        removed: 1,
                        diff_state: self.diff_state.clone(),
                        busy: false,
                        staging_selected: false,
                        saving_resolved: false,
                        submodule: None,
                        submodule_exists: false,
                        custom_renderer_view: None,
                        custom_renderer_label: None,
                        custom_renderer_supports_source_toggle: false,
                        custom_renderer_active: false,
                        custom_renderer_toolbar_extras: Vec::new(),
                        patch: None,
                        overview_patch: None,
                        active_hunk_index: 0,
                        split_ratio: 0.5,
                        full_context: false,
                        multi_file: false,
                        can_toggle_multi_file: false,
                        multi_file_count: 0,
                        multi_file_loading: None,
                        inline_mode: crate::settings::DiffInlineMode::Words,
                        search_open: true,
                        span_highlights: Vec::new(),
                        decorations: Vec::new(),
                        selected_range: None,
                        search_overlays,
                        encoding: None,
                        can_switch_encoding: false,
                        annotations: None,
                        blame: None,
                        file_history: None,
                        conflict: None,
                    },
                    DiffViewerCallbacks {
                        on_set_mode: Rc::new(|_, _, _, _| {}),
                        on_set_split_ratio: Rc::new(|_, _, _, _| {}),
                        on_toggle_markdown_preview: Rc::new(|_, _, _| {}),
                        on_toggle_full_context: Rc::new(|_, _, _| {}),
                        on_set_encoding: None,
                        on_set_inline_mode: Rc::new(|_, _, _, _| {}),
                        on_toggle_search: Rc::new(|_, _, _| {}),
                        on_toggle_multi_file: Rc::new(|_, _, _| {}),
                        on_text_hover: Rc::new(|_, _, _| {}),
                        on_line_click: Rc::new(|_, _, _| {}),
                        pointer: CodePointerCallbacks {
                            on_line_hover: Rc::new(|_, _, _| {}),
                            on_hover_exit: Rc::new(|_, _| {}),
                            on_mouse_down: Rc::new(move |_, _, _| {
                                surface_mouse_downs.set(surface_mouse_downs.get() + 1);
                                code_text_dragging_down.set(true);
                            }),
                            on_mouse_up: Rc::new(move |_, window, cx| {
                                if code_text_dragging_up.replace(false) {
                                    let handle = diff_state_for_up.read(cx).focus_handle().clone();
                                    handle.focus(window, cx);
                                }
                            }),
                            on_context_menu: None,
                        },
                        on_copy_patch: Rc::new(|_, _, _| {}),
                        on_enter_submodule: Rc::new(|_, _, _| {}),
                        on_resolve_submodule_conflict: Rc::new(|_, _, _, _| {}),
                        on_stage_selected: Rc::new(|_, _, _| {}),
                        on_select_hunk: Rc::new(|_, _, _| {}),
                        on_stage_patch: Rc::new(|_, _, _| {}),
                        on_unstage_patch: Rc::new(|_, _, _| {}),
                        on_discard_patch: Rc::new(|_, _, _| {}),
                        on_save_resolved: Rc::new(|_, _, _, _| {}),
                        on_pop_out: None,
                        on_close: Rc::new(|_, _, _| {}),
                        on_request_redraw: None,
                    },
                    cx,
                ))
        }
    }

    cx.update(gpui_kit::init);
    let diff = githunk_core::diff_contents(
        Path::new("a.rs"),
        b"alpha beta gamma\nsecond line\n",
        b"alpha delta gamma\nsecond line\n",
    )
    .unwrap();
    let files = DiffFile::parse(&diff.patch).unwrap();
    let diff_state = cx.new(|cx| DiffState::new(files, cx));
    let surface_mouse_downs = Rc::new(Cell::new(0));
    let code_text_dragging = Rc::new(Cell::new(false));
    let (view, vcx) = cx.add_window_view({
        let surface_mouse_downs = surface_mouse_downs.clone();
        let code_text_dragging = code_text_dragging.clone();
        move |window, cx| {
            let search_input = cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value("hello world", window, cx);
                state
            });
            Harness {
                diff_state,
                search_input,
                surface_mouse_downs,
                code_text_dragging,
            }
        }
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(
        vcx.debug_bounds("diff-toggle-search").is_none(),
        "diff toolbar should not render a search toggle button"
    );

    // Step 1: Drag inside the diff viewport first.
    let diff_drag_start = point(px(120.0), px(120.0));
    let diff_drag_end = point(px(260.0), px(120.0));
    vcx.simulate_mouse_down(diff_drag_start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(diff_drag_end, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(diff_drag_end, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(surface_mouse_downs.get(), 1);

    // Step 2: Drag inside the diff viewport and release over the Ctrl+F bar.
    // The diff drag must still finish cleanly without leaving code_text_dragging stuck.
    let bar = vcx
        .debug_bounds("diff-search-bar")
        .expect("diff search bar must be visible");
    let input_start = point(bar.left() + px(24.0), bar.center().y);
    let input_end = point(bar.left() + px(140.0), bar.center().y);

    vcx.simulate_mouse_down(diff_drag_start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(input_start, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(input_start, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(surface_mouse_downs.get(), 2);
    assert!(
        !code_text_dragging.get(),
        "releasing a diff drag over the Ctrl+F bar must finish code_text_dragging"
    );

    // Step 3: Drag across the Ctrl+F search input to select text.
    vcx.simulate_mouse_down(input_start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(input_end, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(input_end, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    assert_eq!(
        surface_mouse_downs.get(),
        2,
        "clicking inside the Ctrl+F search bar must not bubble to diff-code-surface"
    );

    let (selected_text, input_focused) = vcx.update(|window, cx| {
        let input = view.read(cx).search_input.clone();
        let selected = input.read(cx).selected_value().to_string();
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        (selected, focused)
    });
    assert!(
        input_focused,
        "Ctrl+F search input must stay focused after mouse drag selection"
    );
    assert!(
        !selected_text.is_empty(),
        "dragging across the Ctrl+F search input must select text, got empty selection"
    );
}
