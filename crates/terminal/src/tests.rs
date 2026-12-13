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
    assert_eq!(DEFAULT_SCROLLBACK_LINES, 3_000);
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
