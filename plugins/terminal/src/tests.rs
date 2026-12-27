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
