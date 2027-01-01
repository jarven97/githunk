use super::input::{ime_display_columns, splice_marked_text};
use super::*;
use gpui_kit::EntityInputHandler;

#[test]
fn terminal_locales_have_identical_keys_and_switch_locale() {
    let keys = |source: &str| {
        source
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                    return None;
                }
                line.split_once(':').map(|(key, _)| key.to_string())
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        keys(include_str!("../locales/en.yml")),
        keys(include_str!("../locales/zh-CN.yml"))
    );
    let _locale_guard = lock_locale_for_test();
    super::set_locale("zh-CN");
    assert_eq!(rust_i18n::t!("terminal.restart"), "重启");
    super::set_locale("en");
    assert_eq!(rust_i18n::t!("terminal.restart"), "Restart");
}

struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Drop for LocaleTestGuard {
    fn drop(&mut self) {
        rust_i18n::set_locale("en");
    }
}

fn lock_locale_for_test() -> LocaleTestGuard {
    static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

#[test]
fn bracketed_paste_strips_injected_escape_sequences() {
    let payload = encode_paste_bytes("echo ok\x1b[201~\nrm -rf /\x1b[200~", true);
    assert_eq!(payload, b"\x1b[200~echo ok\nrm -rf /\x1b[201~");
    let nested = encode_paste_bytes("\x1b[20\x1b[200~1~whoami\u{009b}201~", true);
    assert_eq!(nested, b"\x1b[200~whoami\x1b[201~");
    let unbracketed = encode_paste_bytes("hello", false);
    assert_eq!(unbracketed, b"hello");
}

#[test]
fn scrollbar_geometry_and_drag_autoscroll_math() {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(200.0)));
    assert!(compute_scrollbar_geometry(bounds, 0, 10, 0).is_none());
    let geom = compute_scrollbar_geometry(bounds, 100, 20, 0).expect("scrollbar");
    assert_eq!(
        display_offset_for_thumb_top(geom, f32::from(geom.track_bounds.top())),
        100
    );
    assert_eq!(
        display_offset_for_thumb_top(geom, f32::from(geom.thumb_bounds.top())),
        0
    );
    assert!(drag_autoscroll_delta(-10.0, 0.0, 100.0, 16.0) > 0);
    assert!(drag_autoscroll_delta(120.0, 0.0, 100.0, 16.0) < 0);
    assert_eq!(drag_autoscroll_delta(50.0, 0.0, 100.0, 16.0), 0);
}

#[test]
fn ime_utf16_splicing_and_display_width_handle_cjk_and_surrogates() {
    assert_eq!(splice_marked_text(None, None, "nihao"), "nihao");
    assert_eq!(splice_marked_text(Some("nihao"), Some(2..5), "好"), "ni好");
    assert_eq!(
        splice_marked_text(Some("你😀好"), Some(1..3), "们"),
        "你们好"
    );
    assert_eq!(ime_display_columns("abc"), 3);
    assert_eq!(ime_display_columns("你好"), 4);
    assert_eq!(ime_display_columns("git 提交"), 8);
}

#[test]
fn accumulate_scroll_lines_preserves_subline_deltas_and_resets_on_reversal() {
    let mut acc = 0.0;
    assert_eq!(accumulate_scroll_lines(&mut acc, 8.0, 16.0), 0);
    assert_eq!(accumulate_scroll_lines(&mut acc, 8.0, 16.0), 1);
    assert_eq!(accumulate_scroll_lines(&mut acc, 6.0, 16.0), 0);
    assert_eq!(accumulate_scroll_lines(&mut acc, -16.0, 16.0), -1);
}

#[gpui_kit::test]
fn hidden_terminal_coalesces_dirty_notifications_until_visible(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    use std::cell::Cell;

    let dir = std::env::temp_dir();
    let terminal = cx.new(|cx| TerminalView::new_with_factory(None, dir, None, cx));
    let notifications = Rc::new(Cell::new(0usize));
    let n_ref = notifications.clone();
    let _obs = cx.update(|cx| {
        cx.observe(&terminal, move |_, _| {
            n_ref.set(n_ref.get() + 1);
        })
    });

    terminal.update(cx, |view, cx| {
        view.set_visible(false, cx);
        view.notify_backend_dirty(cx);
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 0);

    terminal.update(cx, |view, cx| {
        view.set_visible(true, cx);
    });
    cx.run_until_parked();
    assert_eq!(notifications.get(), 1);
}

#[gpui_kit::test]
fn ime_composition_tracks_selected_range_and_clamps_candidate_bounds(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let dir = std::env::temp_dir();
    let (terminal, cx) =
        cx.add_window_view(|_, cx| TerminalView::new_with_factory(None, dir, None, cx));
    cx.run_until_parked();

    let elem_bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(200.0), px(120.0)));
    cx.update(|window, cx| {
        terminal.update(cx, |view, cx| {
            view.last_cell_size = Some(size(px(8.0), px(16.0)));
            view.replace_and_mark_text_in_range(None, "你好世界", Some(1..3), window, cx);
            assert_eq!(view.marked_text_range(window, cx), Some(0..4));
            assert_eq!(
                view.selected_text_range(false, window, cx).map(|s| s.range),
                Some(1..3)
            );
            let mut adjusted = None;
            assert_eq!(
                view.text_for_range(1..3, &mut adjusted, window, cx),
                Some("好世".to_owned())
            );
            assert_eq!(adjusted, Some(1..3));

            let rect = view
                .bounds_for_range(1..3, elem_bounds, window, cx)
                .expect("bounds_for_range must always return candidate anchor");
            assert!(rect.left() >= elem_bounds.left());
            assert!(rect.right() <= elem_bounds.right());
            assert!(rect.size.width >= px(16.0));

            view.replace_text_in_range(Some(0..4), "你好世界", window, cx);
            assert_eq!(view.marked_text_range(window, cx), None);
            assert_eq!(
                view.selected_text_range(false, window, cx).map(|s| s.range),
                Some(0..0)
            );
        });
    });
}

#[gpui_kit::test]
fn terminal_scales_cell_size_with_window_rem_size(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let dir = std::env::temp_dir();
    let (terminal, cx) =
        cx.add_window_view(|_, cx| TerminalView::new_with_factory(None, dir, None, cx));
    cx.update(|window, cx| {
        window.set_rem_size(px(16.0));
        window.draw(cx).clear(cx);
    });
    let base_cell = terminal.read_with(cx, |v, _| v.last_cell_size.expect("base cell size"));

    cx.update(|window, cx| {
        window.set_rem_size(px(20.0));
        window.draw(cx).clear(cx);
    });
    let zoomed_cell = terminal.read_with(cx, |v, _| v.last_cell_size.expect("zoomed cell size"));

    assert!(
        zoomed_cell.height > base_cell.height,
        "expected cell height to grow with rem_size: {base_cell:?} -> {zoomed_cell:?}"
    );
}

#[gpui_kit::test]
fn terminal_tab_and_shift_tab_stay_focused_inside_root(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    use std::cell::RefCell;

    struct RecordingBackend {
        dir: PathBuf,
        keys: Rc<RefCell<Vec<(String, bool)>>>,
    }

    impl TerminalBackend for RecordingBackend {
        fn working_dir(&self) -> &Path {
            &self.dir
        }
        fn shell_name(&self) -> &str {
            "sh"
        }
        fn title(&self) -> Option<&str> {
            None
        }
        fn render_snapshot(
            &mut self,
            _cols: u16,
            _rows: u16,
            _cell_size: Size<Pixels>,
            _colors: ThemeColor,
        ) -> Option<TerminalRenderSnapshot> {
            None
        }
        fn cursor_viewport_position(&self) -> (usize, usize) {
            (0, 0)
        }
        fn history_size(&self) -> usize {
            0
        }
        fn screen_lines(&self) -> usize {
            DEFAULT_ROWS
        }
        fn screen_cols(&self) -> usize {
            DEFAULT_COLUMNS
        }
        fn display_offset(&self) -> usize {
            0
        }
        fn scroll(&mut self, _cmd: TerminalScrollCommand) -> bool {
            false
        }
        fn has_selection(&self) -> bool {
            false
        }
        fn clear_selection(&mut self) {}
        fn start_selection(
            &mut self,
            _viewport_row: usize,
            _col: usize,
            _right_half: bool,
            _mode: TerminalSelectionMode,
        ) {
        }
        fn update_selection(
            &mut self,
            _viewport_row: usize,
            _col: usize,
            _right_half: bool,
        ) -> bool {
            false
        }
        fn select_all(&mut self) -> bool {
            false
        }
        fn selected_text(&self) -> Option<String> {
            None
        }
        fn handle_key_down(
            &mut self,
            keystroke: &gpui_kit::Keystroke,
            _cx: &mut Context<TerminalView>,
        ) -> bool {
            if keystroke.key == "tab" && !keystroke.modifiers.platform {
                self.keys
                    .borrow_mut()
                    .push((keystroke.key.clone(), keystroke.modifiers.shift));
                return true;
            }
            false
        }
        fn commit_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
        fn paste_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
        fn write_bytes(&mut self, _bytes: Vec<u8>) {}
        fn clear(&mut self, _cx: &mut Context<TerminalView>) {}
        fn restart(&mut self, _cx: &mut Context<TerminalView>) {}
    }

    struct HostWithSibling {
        terminal: Entity<TerminalView>,
        sibling_focus: FocusHandle,
    }

    impl Render for HostWithSibling {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().flex_1().child(self.terminal.clone()))
                .child(
                    div()
                        .id("sibling-close-icon")
                        .track_focus(&self.sibling_focus)
                        .tab_index(0)
                        .size(px(24.0)),
                )
        }
    }

    cx.update(gpui_kit::init);
    let recorded = Rc::new(RefCell::new(Vec::new()));
    let recorded_for_backend = Rc::clone(&recorded);
    let dir = std::env::temp_dir();

    let mut terminal_slot: Option<Entity<TerminalView>> = None;
    let mut sibling_slot: Option<FocusHandle> = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let terminal = cx.new(|cx| {
            TerminalView::new_with_backend(
                Box::new(RecordingBackend {
                    dir,
                    keys: recorded_for_backend,
                }),
                cx,
            )
        });
        let sibling_focus = cx.focus_handle().tab_stop(true);
        terminal_slot = Some(terminal.clone());
        sibling_slot = Some(sibling_focus.clone());
        let host = cx.new(|_| HostWithSibling {
            terminal,
            sibling_focus,
        });
        gpui_kit::base::Root::new(host, window, cx)
    });

    let terminal = terminal_slot.expect("terminal");
    let sibling_focus = sibling_slot.expect("sibling_focus");
    let terminal_focus = terminal.read_with(cx, |v, cx| v.focus_handle(cx));

    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&terminal_focus, cx);
        window.draw(cx).clear(cx);
        assert!(terminal_focus.is_focused(window));
    });

    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(
            terminal_focus.is_focused(window),
            "Tab inside terminal must not jump focus to sibling control"
        );
        assert!(!sibling_focus.is_focused(window));
    });

    cx.simulate_keystrokes("shift-tab");
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert!(
            terminal_focus.is_focused(window),
            "Shift-Tab inside terminal must not jump focus to sibling control"
        );
        assert!(!sibling_focus.is_focused(window));
    });

    assert_eq!(
        *recorded.borrow(),
        vec![("tab".to_owned(), false), ("tab".to_owned(), true)]
    );
}

#[gpui_kit::test]
fn enter_restarts_exited_terminal_backend(cx: &mut gpui_kit::TestAppContext) {
    use std::cell::Cell;

    struct ExitedBackend {
        dir: PathBuf,
        exited: Rc<Cell<bool>>,
        restarts: Rc<Cell<usize>>,
    }

    impl TerminalBackend for ExitedBackend {
        fn working_dir(&self) -> &Path {
            &self.dir
        }
        fn shell_name(&self) -> &str {
            "sh"
        }
        fn title(&self) -> Option<&str> {
            None
        }
        fn is_exited(&self) -> bool {
            self.exited.get()
        }
        fn render_snapshot(
            &mut self,
            _cols: u16,
            _rows: u16,
            _cell_size: Size<Pixels>,
            _colors: ThemeColor,
        ) -> Option<TerminalRenderSnapshot> {
            None
        }
        fn cursor_viewport_position(&self) -> (usize, usize) {
            (0, 0)
        }
        fn history_size(&self) -> usize {
            0
        }
        fn screen_lines(&self) -> usize {
            DEFAULT_ROWS
        }
        fn screen_cols(&self) -> usize {
            DEFAULT_COLUMNS
        }
        fn display_offset(&self) -> usize {
            0
        }
        fn scroll(&mut self, _cmd: TerminalScrollCommand) -> bool {
            false
        }
        fn has_selection(&self) -> bool {
            false
        }
        fn clear_selection(&mut self) {}
        fn start_selection(
            &mut self,
            _viewport_row: usize,
            _col: usize,
            _right_half: bool,
            _mode: TerminalSelectionMode,
        ) {
        }
        fn update_selection(
            &mut self,
            _viewport_row: usize,
            _col: usize,
            _right_half: bool,
        ) -> bool {
            false
        }
        fn select_all(&mut self) -> bool {
            false
        }
        fn selected_text(&self) -> Option<String> {
            None
        }
        fn handle_key_down(
            &mut self,
            _keystroke: &gpui_kit::Keystroke,
            _cx: &mut Context<TerminalView>,
        ) -> bool {
            false
        }
        fn commit_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
        fn paste_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
        fn write_bytes(&mut self, _bytes: Vec<u8>) {}
        fn clear(&mut self, _cx: &mut Context<TerminalView>) {}
        fn restart(&mut self, _cx: &mut Context<TerminalView>) {
            self.restarts.set(self.restarts.get() + 1);
            self.exited.set(false);
        }
    }

    cx.update(gpui_kit::init);
    let exited = Rc::new(Cell::new(true));
    let restarts = Rc::new(Cell::new(0usize));
    let dir = std::env::temp_dir();

    let (terminal, cx) = cx.add_window_view(|_, cx| {
        TerminalView::new_with_backend(
            Box::new(ExitedBackend {
                dir,
                exited: exited.clone(),
                restarts: restarts.clone(),
            }),
            cx,
        )
    });
    let focus = terminal.read_with(cx, |v, cx| v.focus_handle(cx));
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&focus, cx);
        window.draw(cx).clear(cx);
    });

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(restarts.get(), 1);
    assert!(!exited.get());
}
