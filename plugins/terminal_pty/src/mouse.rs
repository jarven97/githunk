use alacritty_terminal::term::TermMode;

use crate::PtyModifiers;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyMouseEventKind {
    Press,
    Release,
    Move,
}

/// Encodes a mouse event into SGR 1006 or legacy X10 escape bytes according to
/// the active terminal `TermMode`. Returns `None` if mouse reporting is off or
/// the event kind is not requested by the current mode.
pub fn encode_mouse_report(
    mode: TermMode,
    kind: PtyMouseEventKind,
    button: Option<PtyMouseButton>,
    col: usize,
    row: usize,
    modifiers: PtyModifiers,
) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }

    match kind {
        PtyMouseEventKind::Move => {
            if button.is_none() && !mode.contains(TermMode::MOUSE_MOTION) {
                return None;
            }
            if button.is_some()
                && !mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION)
            {
                return None;
            }
        }
        PtyMouseEventKind::Press | PtyMouseEventKind::Release => {}
    }

    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let mut cb: u8 = match (kind, button) {
        (PtyMouseEventKind::Release, _) if !sgr => 3,
        (_, Some(PtyMouseButton::Left)) => 0,
        (_, Some(PtyMouseButton::Middle)) => 1,
        (_, Some(PtyMouseButton::Right)) => 2,
        (_, Some(PtyMouseButton::WheelUp)) => 64,
        (_, Some(PtyMouseButton::WheelDown)) => 65,
        (PtyMouseEventKind::Move, None) => 3,
        (_, None) => return None,
    };

    if matches!(kind, PtyMouseEventKind::Move) {
        cb |= 32;
    }
    if modifiers.shift {
        cb |= 4;
    }
    if modifiers.alt {
        cb |= 8;
    }
    if modifiers.control {
        cb |= 16;
    }

    let cx = col.saturating_add(1);
    let cy = row.saturating_add(1);

    if sgr {
        let suffix = match kind {
            PtyMouseEventKind::Release => 'm',
            PtyMouseEventKind::Press | PtyMouseEventKind::Move => 'M',
        };
        Some(format!("\x1b[<{cb};{cx};{cy}{suffix}").into_bytes())
    } else {
        if cx > 223 || cy > 223 {
            return None;
        }
        Some(vec![
            0x1b,
            b'[',
            b'M',
            32u8.saturating_add(cb),
            32u8.saturating_add(cx as u8),
            32u8.saturating_add(cy as u8),
        ])
    }
}
