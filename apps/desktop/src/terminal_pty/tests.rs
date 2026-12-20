use super::*;
use githunk_plugin_api::PluginHost;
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
}

#[test]
fn ansi_color_to_hsla_maps_indexed_and_rgb_colors() {
    let theme = *ThemeColor::dark();
    let palette = alacritty_terminal::term::color::Colors::default();
    let rgb = ansi_color_to_hsla(
        Color::Spec(Rgb {
            r: 0x10,
            g: 0x20,
            b: 0x30,
        }),
        &palette,
        theme,
        false,
        false,
    );
    assert_eq!(
        rgb,
        rgb_to_hsla(
            Rgb {
                r: 0x10,
                g: 0x20,
                b: 0x30
            },
            false
        )
    );
    assert!(indexed_ansi_rgb(196).is_some());
    assert!(indexed_ansi_rgb(240).is_some());
}

#[test]
fn terminal_flush_delay_is_zero_when_idle_and_paces_high_throughput_bursts() {
    let now = Instant::now();
    assert_eq!(next_terminal_flush_delay(None, now), Duration::ZERO);
    assert_eq!(
        next_terminal_flush_delay(Some(now - Duration::from_millis(50)), now),
        Duration::ZERO
    );
    let burst = next_terminal_flush_delay(Some(now - Duration::from_millis(4)), now);
    assert!(burst > Duration::ZERO && burst <= TERMINAL_FRAME_PACE);
    assert_eq!(DEFAULT_SCROLLBACK_LINES, 10_000);
}

#[test]
fn resolve_utf8_locale_falls_back_from_posix_or_empty() {
    assert_eq!(resolve_utf8_locale(None), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("C")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("POSIX")), "en_US.UTF-8");
    assert_eq!(resolve_utf8_locale(Some("zh_CN.UTF-8")), "zh_CN.UTF-8");
}

#[test]
fn alternate_screen_scroll_bytes_maps_arrows_only_in_alt_screen() {
    assert_eq!(alternate_screen_scroll_bytes(2, TermMode::NONE), None);
    let alt_scroll = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
    assert_eq!(
        alternate_screen_scroll_bytes(2, alt_scroll),
        Some(b"\x1b[A\x1b[A".to_vec())
    );
    let app_alt = alt_scroll | TermMode::APP_CURSOR;
    assert_eq!(
        alternate_screen_scroll_bytes(-2, app_alt),
        Some(b"\x1bOB\x1bOB".to_vec())
    );
}

#[gpui_kit::test]
fn terminal_plugin_with_pty_factory_registers_backend_service(cx: &mut gpui_kit::TestAppContext) {
    let mut host = PluginHost::new();
    host.register(Rc::new(
        githunk_terminal::TerminalPlugin::new().with_backend_factory(Rc::new(PtyTerminalFactory)),
    ));
    cx.update(|cx| {
        host.mount_all(cx)
            .expect("mount terminal plugin with pty backend");
    });
    assert!(
        host.services()
            .get::<githunk_terminal::TerminalBackendKey>()
            .is_some()
    );
}

#[gpui_kit::test]
fn terminal_session_spawns_and_echoes_output(cx: &mut gpui_kit::TestAppContext) {
    let dir = std::env::temp_dir();
    let terminal =
        cx.new(|cx| TerminalView::new_with_factory(Some(&PtyTerminalFactory), dir, None, cx));
    terminal.update(cx, |view, _| {
        view.write_bytes(b"echo GITHUNK_PTY_OK\n".to_vec());
    });

    let mut matched = false;
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(25));
        terminal.update(cx, |view, cx| {
            view.drain_test_events(cx);
            if view.screen_text().contains("GITHUNK_PTY_OK") {
                matched = true;
            }
        });
        if matched {
            break;
        }
    }
    assert!(matched, "expected PTY shell to echo GITHUNK_PTY_OK");
}

#[gpui_kit::test]
fn terminal_emits_bell_and_exit_view_events(cx: &mut gpui_kit::TestAppContext) {
    use std::cell::RefCell;

    let dir = std::env::temp_dir();
    let terminal =
        cx.new(|cx| TerminalView::new_with_factory(Some(&PtyTerminalFactory), dir, None, cx));
    let events = Rc::new(RefCell::new(Vec::<TerminalViewEvent>::new()));
    let events_ref = events.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&terminal, move |_, event: &TerminalViewEvent, _| {
            events_ref.borrow_mut().push(*event);
        })
    });

    terminal.update(cx, |view, _| {
        view.write_bytes(b"printf '\\a'; exit 0\n".to_vec());
    });

    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(25));
        terminal.update(cx, |view, cx| {
            view.drain_test_events(cx);
        });
        cx.run_until_parked();
        if events.borrow().len() >= 2 {
            break;
        }
    }

    let recorded = events.borrow().clone();
    assert!(
        recorded.contains(&TerminalViewEvent::Bell),
        "expected Bell event, got {recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|e| matches!(e, TerminalViewEvent::Exited(_))),
        "expected Exited event, got {recorded:?}"
    );
}
