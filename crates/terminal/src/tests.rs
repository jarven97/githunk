use super::*;
use gpui_kit::{AppContext as _, Modifiers};
use std::time::Duration;

#[test]
fn encode_terminal_keystroke_handles_special_and_ctrl_and_leaves_plain_text_for_ime() {
    let plain = Keystroke {
        key: "a".to_owned(),
        key_char: Some("a".to_owned()),
        modifiers: Modifiers::default(),
    };
    assert_eq!(encode_terminal_keystroke(&plain, TermMode::NONE), None);

    let ctrl_c = Keystroke {
        key: "c".to_owned(),
        key_char: None,
        modifiers: Modifiers {
            control: true,
            ..Default::default()
        },
    };
    assert_eq!(
        encode_terminal_keystroke(&ctrl_c, TermMode::NONE),
        Some(vec![0x03])
    );

    let up_normal = Keystroke {
        key: "up".to_owned(),
        key_char: None,
        modifiers: Modifiers::default(),
    };
    assert_eq!(
        encode_terminal_keystroke(&up_normal, TermMode::NONE),
        Some(b"\x1b[A".to_vec())
    );
    assert_eq!(
        encode_terminal_keystroke(&up_normal, TermMode::APP_CURSOR),
        Some(b"\x1bOA".to_vec())
    );

    let enter = Keystroke {
        key: "enter".to_owned(),
        key_char: None,
        modifiers: Modifiers::default(),
    };
    assert_eq!(
        encode_terminal_keystroke(&enter, TermMode::NONE),
        Some(vec![b'\r'])
    );

    let backspace = Keystroke {
        key: "backspace".to_owned(),
        key_char: None,
        modifiers: Modifiers::default(),
    };
    assert_eq!(
        encode_terminal_keystroke(&backspace, TermMode::NONE),
        Some(vec![0x7f])
    );
}

#[test]
fn grid_size_for_bounds_computes_safe_dimensions() {
    let (cols, rows) = grid_size_for_bounds(size(px(816.0), px(408.0)), size(px(8.0), px(16.0)));
    assert_eq!(cols, 100);
    assert_eq!(rows, 25);

    let (min_cols, min_rows) =
        grid_size_for_bounds(size(px(10.0), px(10.0)), size(px(8.0), px(16.0)));
    assert_eq!(min_cols, MIN_COLUMNS);
    assert_eq!(min_rows, MIN_ROWS);
}

#[test]
fn ansi_color_to_hsla_maps_indexed_and_rgb_colors() {
    let term_colors = alacritty_terminal::term::color::Colors::default();
    let theme = *ThemeColor::light();

    let red = ansi_color_to_hsla(
        Color::Named(NamedColor::Red),
        &term_colors,
        theme,
        false,
        false,
    );
    assert_eq!(red, theme.red);

    let bright_red = ansi_color_to_hsla(
        Color::Named(NamedColor::Red),
        &term_colors,
        theme,
        true,
        false,
    );
    assert_eq!(bright_red, theme.red_light);

    let indexed = ansi_color_to_hsla(Color::Indexed(196), &term_colors, theme, false, false);
    let expected_rgb = rgb_to_hsla(Rgb { r: 255, g: 0, b: 0 }, false);
    assert_eq!(indexed, expected_rgb);

    let direct = ansi_color_to_hsla(
        Color::Spec(Rgb {
            r: 16,
            g: 128,
            b: 240,
        }),
        &term_colors,
        theme,
        false,
        false,
    );
    assert_eq!(
        direct,
        rgb_to_hsla(
            Rgb {
                r: 16,
                g: 128,
                b: 240,
            },
            false
        )
    );
}

#[gpui_kit::test]
fn terminal_session_spawns_and_echoes_output(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir();
    let terminal = cx.new(|cx| TerminalView::new(dir, cx));
    cx.run_until_parked();

    terminal.update(cx, |view, _| {
        assert!(
            view.spawn_error.is_none(),
            "terminal spawn failed: {:?}",
            view.spawn_error
        );
        view.write_bytes(b"echo githunk_pty_ok\r".to_vec());
    });

    let deadline = Instant::now() + Duration::from_secs(4);
    let mut saw_output = false;
    while Instant::now() < deadline {
        cx.run_until_parked();
        terminal.update(cx, |view, cx| view.drain_test_events(cx));
        let text = terminal.read_with(cx, |view, _| view.screen_text());
        if text.contains("githunk_pty_ok") {
            saw_output = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(saw_output, "expected PTY output to contain githunk_pty_ok");
}

#[gpui_kit::test]
fn terminal_emits_bell_and_exit_view_events(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir();
    let terminal = cx.new(|cx| TerminalView::new(dir, cx));
    let emitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let emitted_ref = emitted.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&terminal, move |_, event: &TerminalViewEvent, _| {
            emitted_ref.borrow_mut().push(*event);
        })
    });

    terminal.update(cx, |view, cx| {
        view.apply_event(TerminalEvent::Bell, cx);
        view.apply_event(TerminalEvent::ChildExit(0), cx);
    });
    cx.run_until_parked();

    assert_eq!(
        *emitted.borrow(),
        vec![TerminalViewEvent::Bell, TerminalViewEvent::Exited(Some(0))]
    );
}

#[test]
fn terminal_flush_delay_is_zero_when_idle_and_paces_high_throughput_bursts() {
    let t0 = Instant::now();
    assert_eq!(next_terminal_flush_delay(None, t0), Duration::ZERO);
    assert_eq!(
        next_terminal_flush_delay(Some(t0), t0 + Duration::from_millis(5)),
        Duration::from_millis(11)
    );
    assert_eq!(
        next_terminal_flush_delay(Some(t0), t0 + TERMINAL_FRAME_PACE),
        Duration::ZERO
    );
    assert_eq!(
        next_terminal_flush_delay(Some(t0), t0 + Duration::from_millis(50)),
        Duration::ZERO
    );
    assert_eq!(DEFAULT_SCROLLBACK_LINES, 10_000);
}

#[gpui_kit::test]
fn hidden_terminal_coalesces_events_until_visible(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    use std::cell::Cell;
    use std::rc::Rc;

    let dir = std::env::temp_dir();
    let terminal = cx.new(|cx| TerminalView::new(dir, cx));
    let notifications = Rc::new(Cell::new(0usize));
    let n_ref = notifications.clone();
    let _obs = cx.update(|cx| {
        cx.observe(&terminal, move |_, _| {
            n_ref.set(n_ref.get() + 1);
        })
    });

    terminal.update(cx, |view, cx| {
        view.set_visible(false, cx);
        view.apply_event(TerminalEvent::Title("build-task".into()), cx);
        view.dirty_while_hidden = true;
    });
    cx.run_until_parked();
    assert_eq!(
        notifications.get(),
        0,
        "hidden terminal must suppress notifications"
    );
    terminal.read_with(cx, |view, _| {
        assert_eq!(view.title(), Some("build-task"));
    });

    terminal.update(cx, |view, cx| {
        view.set_visible(true, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        notifications.get(),
        1,
        "revealing a dirty hidden terminal should flush a single notification"
    );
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
fn resolve_utf8_locale_falls_back_from_posix_or_empty() {
    assert_eq!(resolve_utf8_locale(None), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("C")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("POSIX")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("zh_CN.UTF-8")), "zh_CN.UTF-8");
}

#[gpui_kit::test]
fn ime_composition_tracks_selected_range_and_clamps_candidate_bounds(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let dir = std::env::temp_dir();
    let (terminal, cx) = cx.add_window_view(|_, cx| TerminalView::new(dir, cx));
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

#[test]
fn scrollbar_geometry_and_thumb_drag_mapping_round_trip() {
    let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(400.0), px(208.0)));
    assert_eq!(compute_scrollbar_geometry(bounds, 0, 20, 0), None);

    let bottom = compute_scrollbar_geometry(bounds, 100, 20, 0).expect("scrollbar at bottom");
    let track_top = f32::from(bottom.track_bounds.top());
    let track_bottom = f32::from(bottom.track_bounds.bottom());
    assert!((f32::from(bottom.thumb_bounds.bottom()) - track_bottom).abs() < 0.5);
    assert_eq!(
        display_offset_for_thumb_top(bottom, f32::from(bottom.thumb_bounds.top())),
        0
    );

    let top = compute_scrollbar_geometry(bounds, 100, 20, 100).expect("scrollbar at top");
    assert!((f32::from(top.thumb_bounds.top()) - track_top).abs() < 0.5);
    assert_eq!(
        display_offset_for_thumb_top(top, f32::from(top.thumb_bounds.top())),
        100
    );

    let mid = compute_scrollbar_geometry(bounds, 100, 20, 50).expect("scrollbar at mid");
    assert_eq!(
        display_offset_for_thumb_top(mid, f32::from(mid.thumb_bounds.top())),
        50
    );

    let huge_history = compute_scrollbar_geometry(bounds, 10_000, 20, 0).unwrap();
    assert!(f32::from(huge_history.thumb_bounds.size.height) >= SCROLLBAR_THUMB_MIN_HEIGHT);
}

#[test]
fn drag_autoscroll_delta_scales_with_distance_and_clamps() {
    assert_eq!(drag_autoscroll_delta(50.0, 10.0, 100.0, 16.0), 0);
    assert_eq!(drag_autoscroll_delta(5.0, 10.0, 100.0, 16.0), 1);
    assert_eq!(drag_autoscroll_delta(-20.0, 10.0, 100.0, 16.0), 2);
    assert_eq!(drag_autoscroll_delta(-500.0, 10.0, 100.0, 16.0), 6);
    assert_eq!(drag_autoscroll_delta(105.0, 10.0, 100.0, 16.0), -1);
    assert_eq!(drag_autoscroll_delta(500.0, 10.0, 100.0, 16.0), -6);
}

#[test]
fn accumulate_scroll_lines_preserves_subline_trackpad_deltas_and_resets_on_reversal() {
    let mut acc = 0.0;
    assert_eq!(accumulate_scroll_lines(&mut acc, 6.0, 18.0), 0);
    assert_eq!(accumulate_scroll_lines(&mut acc, 6.0, 18.0), 0);
    assert_eq!(accumulate_scroll_lines(&mut acc, 8.0, 18.0), 1);
    // Reversing direction should drop stale opposite-sign remainder immediately.
    assert_eq!(accumulate_scroll_lines(&mut acc, -18.0, 18.0), -1);
    assert_eq!(acc, 0.0);
}

#[test]
fn alternate_screen_scroll_bytes_maps_arrows_only_in_alt_screen() {
    assert_eq!(
        alternate_screen_scroll_bytes(2, TermMode::ALTERNATE_SCROLL),
        None
    );
    let alt = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
    assert_eq!(
        alternate_screen_scroll_bytes(2, alt),
        Some(b"\x1b[A\x1b[A".to_vec())
    );
    assert_eq!(
        alternate_screen_scroll_bytes(-1, alt),
        Some(b"\x1b[B".to_vec())
    );
    let app_alt = alt | TermMode::APP_CURSOR;
    assert_eq!(
        alternate_screen_scroll_bytes(1, app_alt),
        Some(b"\x1bOA".to_vec())
    );
    assert_eq!(
        alternate_screen_scroll_bytes(-2, app_alt),
        Some(b"\x1bOB\x1bOB".to_vec())
    );
}

#[gpui_kit::test]
fn drag_autoscroll_and_select_all_span_scrollback_history(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir();
    let terminal = cx.new(|cx| TerminalView::new(dir, cx));
    cx.run_until_parked();

    terminal.update(cx, |view, cx| {
        let session = view.session.as_ref().expect("session spawned");
        {
            let mut term = session.term.lock();
            let mut parser: alacritty_terminal::vte::ansi::Processor = Default::default();
            for idx in 1..=60 {
                let line = format!("line-{idx:02}\r\n");
                parser.advance(&mut *term, line.as_bytes());
            }
            assert!(term.grid().history_size() > 0);
        }
        view.last_bounds = Some(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(640.0), px(384.0)),
        ));
        view.last_cell_size = Some(size(px(8.0), px(16.0)));

        // Start a selection inside the viewport, then drag above the top edge.
        let start = point(px(16.0), px(80.0));
        let (anchor_pt, anchor_side) = view.term_point_from_position(start).unwrap();
        view.selecting = true;
        view.selection_anchor = Some((anchor_pt, anchor_side));
        view.last_drag_position = Some(point(px(16.0), px(-24.0)));

        assert!(view.step_drag_autoscroll());
        assert!(view.is_scrolled_back());
        assert!(view.has_selection());

        // Scrollbar geometry should exist and allow jumping back to bottom.
        let geom = view
            .current_scrollbar_geometry()
            .expect("scrollbar visible");
        assert!(geom.display_offset > 0);
        assert!(view.scroll_to_display_offset(0));
        assert!(!view.is_scrolled_back());

        // Select all should include both earliest history and latest lines.
        assert!(view.select_all(cx));
        let selected = view
            .session
            .as_ref()
            .unwrap()
            .term
            .lock()
            .selection_to_string()
            .unwrap();
        assert!(selected.contains("line-01"));
        assert!(selected.contains("line-60"));
    });
}

#[test]
fn bracketed_paste_strips_embedded_bracket_escape_sequences() {
    let payload = TerminalView::paste_bytes("echo ok\x1b[201~\nrm -rf /\x1b[200~", true);
    assert_eq!(payload, b"\x1b[200~echo ok\nrm -rf /\x1b[201~");

    // Nested/split sequences and C1 CSI controls must not survive reconstruction.
    let nested = TerminalView::paste_bytes("\x1b[20\x1b[200~1~whoami\u{009b}201~", true);
    assert_eq!(nested, b"\x1b[200~whoami\x1b[201~");

    let unbracketed = TerminalView::paste_bytes("hello", false);
    assert_eq!(unbracketed, b"hello");
}
