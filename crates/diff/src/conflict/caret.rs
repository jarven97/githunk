use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui_kit::base::input::CursorBlink;
use gpui_kit::{AnyWindowHandle, App, FocusHandle, Task, Window};
use web_time::Instant;

use super::ConflictSide;

const BLINK_INTERVAL: Duration = Duration::from_millis(500);
const BLINK_PAUSE_DELAY: Duration = Duration::from_millis(300);

fn cursor_blink_policy(cx: &App) -> CursorBlink {
    cx.try_global::<gpui_kit::base::Theme>()
        .map(|theme| theme.cursor_blink)
        .unwrap_or_else(|| CursorBlink::blinking(BLINK_INTERVAL))
}

/// Shared blinking text caret state for Conflict read panes (Current, Incoming,
/// and Inline). Mirrors `DiffCaretBlink` and `gpui-base`'s `CursorBlink` policy
/// while ensuring zero idle timers when blurred or window-inactive.
pub(crate) struct ConflictCaretState {
    side: Option<ConflictSide>,
    line: Option<usize>,
    byte_offset: usize,
    visible: bool,
    active: bool,
    paused: bool,
    epoch: usize,
    last_activity: Option<Instant>,
    policy: CursorBlink,
    window_handle: Option<AnyWindowHandle>,
    focus_handle: Option<FocusHandle>,
    on_redraw: Option<crate::RedrawCallback>,
    task: Task<()>,
}

impl Default for ConflictCaretState {
    fn default() -> Self {
        Self {
            side: None,
            line: None,
            byte_offset: 0,
            visible: false,
            active: false,
            paused: false,
            epoch: 0,
            last_activity: None,
            policy: CursorBlink::blinking(BLINK_INTERVAL),
            window_handle: None,
            focus_handle: None,
            on_redraw: None,
            task: Task::ready(()),
        }
    }
}

impl ConflictCaretState {
    pub(crate) fn position(&self) -> Option<(ConflictSide, usize, usize)> {
        Some((self.side?, self.line?, self.byte_offset))
    }

    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    #[cfg(test)]
    pub(crate) fn is_task_running(&self) -> bool {
        !self.task.is_ready()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn place(
        state: &Rc<RefCell<Self>>,
        side: ConflictSide,
        line: usize,
        byte_offset: usize,
        focused: bool,
        focus_handle: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut App,
        on_redraw: Option<&crate::RedrawCallback>,
    ) {
        let weak = Rc::downgrade(state);
        {
            let mut st = state.borrow_mut();
            st.side = Some(side);
            st.line = Some(line);
            st.byte_offset = byte_offset;
            st.window_handle = Some(window.window_handle());
            st.focus_handle = focus_handle.cloned();
            st.on_redraw = on_redraw.cloned();
            if focused && window.is_window_active() {
                st.policy = cursor_blink_policy(cx);
                st.epoch = st.epoch.wrapping_add(1);
                st.active = true;
                st.paused = true;
                st.visible = true;
                st.last_activity = Some(cx.background_executor().now());
                st.schedule(&weak, cx);
            } else {
                st.stop_silent();
            }
        }
        if let Some(cb) = on_redraw {
            cb(cx);
        } else {
            window.refresh();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_focus_and_cursor(
        state: &Rc<RefCell<Self>>,
        focused: bool,
        focus_handle: Option<&FocusHandle>,
        window: &Window,
        cursor: Option<(ConflictSide, usize)>,
        on_redraw: Option<&crate::RedrawCallback>,
        cx: &mut App,
    ) {
        let weak = Rc::downgrade(state);
        let mut st = state.borrow_mut();
        st.window_handle = Some(window.window_handle());
        st.focus_handle = focus_handle.cloned();
        if on_redraw.is_some() {
            st.on_redraw = on_redraw.cloned();
        }
        let mut cursor_moved = false;
        if let Some((cursor_side, cursor_line)) = cursor {
            cursor_moved = st.side != Some(cursor_side) || st.line != Some(cursor_line);
            if cursor_moved {
                st.side = Some(cursor_side);
                st.line = Some(cursor_line);
                st.byte_offset = 0;
            }
        } else if st.side.is_none() {
            st.stop_silent();
            return;
        }
        if !focused || !window.is_window_active() {
            st.stop_silent();
            return;
        }
        let next_policy = cursor_blink_policy(cx);
        let policy_changed = next_policy != st.policy;
        st.policy = next_policy;
        if !st.active || cursor_moved || policy_changed {
            st.epoch = st.epoch.wrapping_add(1);
            st.active = true;
            st.paused = cursor_moved;
            st.visible = true;
            st.last_activity = Some(cx.background_executor().now());
            st.schedule(&weak, cx);
        }
    }

    pub(crate) fn stop_silent(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.active = false;
        self.paused = false;
        self.last_activity = None;
        self.visible = false;
        self.task = Task::ready(());
    }

    fn blink_delay(&self, cx: &App) -> Option<Duration> {
        let last_activity = self.last_activity?;
        let interval = self.policy.interval()?;
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(last_activity);
        let delay = if self.paused && elapsed < BLINK_PAUSE_DELAY {
            BLINK_PAUSE_DELAY - elapsed
        } else {
            interval
        };
        match self.policy.idle_timeout() {
            Some(timeout) if elapsed >= timeout => None,
            Some(timeout) => Some(delay.min(timeout - elapsed)),
            None => Some(delay),
        }
    }

    fn schedule(&mut self, weak: &Weak<RefCell<Self>>, cx: &mut App) {
        self.task = Task::ready(());
        if !self.active {
            return;
        }
        let Some(delay) = self.blink_delay(cx) else {
            self.paused = false;
            self.visible = true;
            return;
        };
        let epoch = self.epoch;
        let weak_cb = weak.clone();
        let timer = cx.background_executor().timer(delay);
        self.task = cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                let Some(rc) = weak_cb.upgrade() else {
                    return;
                };
                let (wh, fh) = {
                    let st = rc.borrow();
                    if st.epoch != epoch || !st.active {
                        return;
                    }
                    (st.window_handle, st.focus_handle.clone())
                };
                let still_focused = wh
                    .and_then(|handle| {
                        handle
                            .update(cx, |_, window, _| {
                                window.is_window_active()
                                    && fh.as_ref().is_none_or(|h| h.is_focused(window))
                            })
                            .ok()
                    })
                    .unwrap_or(false);
                let (redraw_cb, window_handle, should_redraw) = {
                    let mut st = rc.borrow_mut();
                    if st.epoch != epoch || !st.active {
                        return;
                    }
                    if !still_focused {
                        let was_visible = st.visible;
                        st.stop_silent();
                        (st.on_redraw.clone(), st.window_handle, was_visible)
                    } else {
                        let changed = if st.blink_delay(cx).is_some() {
                            st.paused = false;
                            st.visible = !st.visible;
                            st.schedule(&weak_cb, cx);
                            true
                        } else {
                            st.paused = false;
                            let was_hidden = !st.visible;
                            st.visible = true;
                            was_hidden
                        };
                        (st.on_redraw.clone(), st.window_handle, changed)
                    }
                };
                if should_redraw {
                    if let Some(cb) = redraw_cb.as_ref() {
                        cb(cx);
                    } else if let Some(wh) = window_handle {
                        let _ = wh.update(cx, |_, window, _| window.refresh());
                    }
                }
            });
        });
    }
}
