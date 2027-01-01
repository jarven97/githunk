use super::*;
use alacritty_terminal::vte::ansi::Rgb;
use std::time::Duration;

#[test]
fn encode_terminal_keystroke_handles_special_and_ctrl_and_leaves_plain_text_for_ime() {
    let plain = PtyKeystroke {
        key: "a",
        key_char: Some("a"),
        modifiers: PtyModifiers::default(),
    };
    assert_eq!(encode_terminal_keystroke(&plain, TermMode::NONE), None);

    let ctrl_c = PtyKeystroke {
        key: "c",
        key_char: None,
        modifiers: PtyModifiers {
            control: true,
            ..Default::default()
        },
    };
    assert_eq!(
        encode_terminal_keystroke(&ctrl_c, TermMode::NONE),
        Some(vec![0x03])
    );

    let up_normal = PtyKeystroke {
        key: "up",
        key_char: None,
        modifiers: PtyModifiers::default(),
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
fn encode_terminal_keystroke_handles_shift_enter_and_macos_editing_keys() {
    let shift_enter = PtyKeystroke {
        key: "enter",
        key_char: None,
        modifiers: PtyModifiers {
            shift: true,
            ..Default::default()
        },
    };
    assert_eq!(
        encode_terminal_keystroke(&shift_enter, TermMode::NONE),
        Some(b"\x1b[13;2u".to_vec())
    );

    let ctrl_enter = PtyKeystroke {
        key: "return",
        key_char: None,
        modifiers: PtyModifiers {
            control: true,
            ..Default::default()
        },
    };
    assert_eq!(
        encode_terminal_keystroke(&ctrl_enter, TermMode::NONE),
        Some(b"\x1b[13;5u".to_vec())
    );

    let alt_enter = PtyKeystroke {
        key: "enter",
        key_char: None,
        modifiers: PtyModifiers {
            alt: true,
            ..Default::default()
        },
    };
    assert_eq!(
        encode_terminal_keystroke(&alt_enter, TermMode::NONE),
        Some(vec![0x1b, b'\r'])
    );

    let cmd = PtyModifiers {
        platform: true,
        ..Default::default()
    };
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "left",
                key_char: None,
                modifiers: cmd
            },
            TermMode::NONE
        ),
        Some(vec![0x01])
    );
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "right",
                key_char: None,
                modifiers: cmd
            },
            TermMode::NONE
        ),
        Some(vec![0x05])
    );
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "backspace",
                key_char: None,
                modifiers: cmd
            },
            TermMode::NONE
        ),
        Some(vec![0x15])
    );
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "delete",
                key_char: None,
                modifiers: cmd
            },
            TermMode::NONE
        ),
        Some(vec![0x0b])
    );
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "c",
                key_char: Some("c"),
                modifiers: cmd
            },
            TermMode::NONE
        ),
        None
    );

    let alt = PtyModifiers {
        alt: true,
        ..Default::default()
    };
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "left",
                key_char: None,
                modifiers: alt
            },
            TermMode::NONE
        ),
        Some(b"\x1bb".to_vec())
    );
    assert_eq!(
        encode_terminal_keystroke(
            &PtyKeystroke {
                key: "right",
                key_char: None,
                modifiers: alt
            },
            TermMode::NONE
        ),
        Some(b"\x1bf".to_vec())
    );
}

#[test]
fn resolve_pty_color_maps_indexed_and_rgb_colors() {
    let palette = alacritty_terminal::term::color::Colors::default();
    let rgb = resolve_pty_color(
        Color::Spec(Rgb {
            r: 0x10,
            g: 0x20,
            b: 0x30,
        }),
        &palette,
        false,
    );
    assert_eq!(
        rgb,
        PtyColor::Rgb(PtyRgb {
            r: 0x10,
            g: 0x20,
            b: 0x30
        })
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

#[test]
fn pty_engine_spawns_and_echoes_output() {
    let (mut engine, rx) = PtyEngine::spawn(std::env::temp_dir());
    let mut rx = rx.expect("pty event receiver");
    #[cfg(windows)]
    engine.write_bytes(b"echo GITHUNK_PTY_OK\r\n".to_vec());
    #[cfg(not(windows))]
    engine.write_bytes(b"echo GITHUNK_PTY_OK\n".to_vec());

    let mut matched = false;
    for _ in 0..200 {
        std::thread::sleep(Duration::from_millis(25));
        while let Ok(event) = rx.try_recv() {
            let _ = engine.apply_event(event);
        }
        if engine.screen_text().contains("GITHUNK_PTY_OK") {
            matched = true;
            break;
        }
    }
    assert!(matched, "expected PTY shell to echo GITHUNK_PTY_OK");
}

#[cfg(unix)]
#[test]
fn pty_engine_emits_bell_and_exit_host_actions() {
    let (mut engine, rx) = PtyEngine::spawn(std::env::temp_dir());
    let mut rx = rx.expect("pty event receiver");
    engine.write_bytes(b"printf '\\a'; exit 0\n".to_vec());

    let mut actions = Vec::new();
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(25));
        while let Ok(event) = rx.try_recv() {
            if let Some(action) = engine.apply_event(event) {
                actions.push(action);
            }
        }
        if actions.len() >= 2 {
            break;
        }
    }

    assert!(
        actions.contains(&PtyHostAction::Bell),
        "expected Bell action, got {actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, PtyHostAction::Exited(_))),
        "expected Exited action, got {actions:?}"
    );
}

#[test]
fn encode_mouse_report_supports_sgr_x10_motion_gating_and_modifiers() {
    let sgr_report = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
    assert_eq!(
        encode_mouse_report(
            sgr_report,
            PtyMouseEventKind::Press,
            Some(PtyMouseButton::Left),
            4,
            2,
            PtyModifiers::default(),
        ),
        Some(b"\x1b[<0;5;3M".to_vec())
    );
    assert_eq!(
        encode_mouse_report(
            sgr_report,
            PtyMouseEventKind::Release,
            Some(PtyMouseButton::Left),
            4,
            2,
            PtyModifiers::default(),
        ),
        Some(b"\x1b[<0;5;3m".to_vec())
    );
    assert_eq!(
        encode_mouse_report(
            sgr_report,
            PtyMouseEventKind::Move,
            Some(PtyMouseButton::Left),
            4,
            2,
            PtyModifiers::default(),
        ),
        None
    );
    let sgr_drag = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
    assert_eq!(
        encode_mouse_report(
            sgr_drag,
            PtyMouseEventKind::Move,
            Some(PtyMouseButton::Left),
            4,
            2,
            PtyModifiers {
                control: true,
                ..Default::default()
            },
        ),
        Some(b"\x1b[<48;5;3M".to_vec())
    );
    assert_eq!(
        encode_mouse_report(
            sgr_report,
            PtyMouseEventKind::Press,
            Some(PtyMouseButton::WheelUp),
            0,
            0,
            PtyModifiers::default(),
        ),
        Some(b"\x1b[<64;1;1M".to_vec())
    );
    assert_eq!(
        encode_mouse_report(
            TermMode::MOUSE_REPORT_CLICK,
            PtyMouseEventKind::Press,
            Some(PtyMouseButton::Right),
            0,
            0,
            PtyModifiers::default(),
        ),
        Some(vec![0x1b, b'[', b'M', 34, 33, 33])
    );
}

#[test]
fn wakeup_events_coalesce_and_color_request_replies_with_theme_rgb() {
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    let wakeup_pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let theme_colors = Arc::new(std::sync::Mutex::new(PtyThemeColors {
        fg: PtyRgb {
            r: 0xaa,
            g: 0xbb,
            b: 0xcc,
        },
        bg: PtyRgb {
            r: 0x11,
            g: 0x22,
            b: 0x33,
        },
        cursor: PtyRgb {
            r: 0xff,
            g: 0x00,
            b: 0x88,
        },
    }));
    let proxy = TerminalEventProxy {
        tx,
        wakeup_pending: Arc::clone(&wakeup_pending),
        theme_colors,
    };

    proxy.send_event(AlacEvent::Wakeup);
    proxy.send_event(AlacEvent::Wakeup);
    proxy.send_event(AlacEvent::Wakeup);
    assert_eq!(rx.try_recv().ok(), Some(PtyEvent::Wakeup));
    assert!(rx.try_recv().is_err());

    wakeup_pending.store(false, std::sync::atomic::Ordering::Release);
    proxy.send_event(AlacEvent::Wakeup);
    assert_eq!(rx.try_recv().ok(), Some(PtyEvent::Wakeup));

    proxy.send_event(AlacEvent::ColorRequest(
        NamedColor::Background as usize,
        Arc::new(|rgb| {
            format!(
                "\x1b]11;rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}\x1b\\",
                rgb.r, rgb.r, rgb.g, rgb.g, rgb.b, rgb.b
            )
        }),
    ));
    assert_eq!(
        rx.try_recv().ok(),
        Some(PtyEvent::PtyWrite(
            "\x1b]11;rgb:1111/2222/3333\x1b\\".to_owned()
        ))
    );
}
