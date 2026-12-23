use std::time::Duration;

use gpui_kit::base::input::CursorBlink;
use gpui_kit::{App, Context, Task, Window};
use web_time::Instant;

use crate::document::DiffSelection;
use crate::state::NativeDiffState;

const BLINK_INTERVAL: Duration = Duration::from_millis(500);
const BLINK_PAUSE_DELAY: Duration = Duration::from_millis(300);

fn cursor_blink_policy(cx: &App) -> CursorBlink {
    cx.try_global::<gpui_kit::base::Theme>()
        .map(|theme| theme.cursor_blink)
        .unwrap_or_else(|| CursorBlink::blinking(BLINK_INTERVAL))
}

/// Manages caret blink timing for [`NativeDiffState`], matching `gpui-base`'s
/// `BlinkCursor` policy while keeping zero background timers when blurred,
/// window-inactive, steady, or displaying a non-empty selection.
pub(crate) struct DiffCaretBlink {
    visible: bool,
    active: bool,
    paused: bool,
    epoch: usize,
    last_activity: Option<Instant>,
    policy: CursorBlink,
    task: Task<()>,
}

impl DiffCaretBlink {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            visible: false,
            active: false,
            paused: false,
            epoch: 0,
            last_activity: None,
            policy: cursor_blink_policy(cx),
            task: Task::ready(()),
        }
    }

    pub(crate) fn visible(&self) -> bool {
        self.visible
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn is_task_running(&self) -> bool {
        !self.task.is_ready()
    }

    pub(crate) fn start(&mut self, cx: &mut Context<NativeDiffState>) {
        self.policy = cursor_blink_policy(cx);
        self.epoch = self.epoch.wrapping_add(1);
        self.active = true;
        self.paused = false;
        self.last_activity = Some(cx.background_executor().now());
        self.set_visible(true, cx);
        self.schedule(cx);
    }

    pub(crate) fn touch_or_pause(&mut self, cx: &mut Context<NativeDiffState>) {
        if !self.active {
            self.start(cx);
            return;
        }
        self.policy = cursor_blink_policy(cx);
        self.epoch = self.epoch.wrapping_add(1);
        self.paused = true;
        self.last_activity = Some(cx.background_executor().now());
        self.set_visible(true, cx);
        self.schedule(cx);
    }

    pub(crate) fn stop_silent(&mut self) -> bool {
        let was_visible = self.visible;
        self.epoch = self.epoch.wrapping_add(1);
        self.active = false;
        self.paused = false;
        self.last_activity = None;
        self.task = Task::ready(());
        self.visible = false;
        was_visible
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<NativeDiffState>) {
        if self.stop_silent() {
            cx.notify();
        }
    }

    pub(crate) fn on_policy_changed(&mut self, cx: &mut Context<NativeDiffState>) {
        let next = cursor_blink_policy(cx);
        if next == self.policy {
            return;
        }
        self.policy = next;
        if self.active && self.last_activity.is_some() {
            self.epoch = self.epoch.wrapping_add(1);
            self.set_visible(true, cx);
            self.schedule(cx);
        }
    }

    fn set_visible(&mut self, visible: bool, cx: &mut Context<NativeDiffState>) {
        if self.visible != visible {
            self.visible = visible;
            cx.notify();
        }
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

    fn schedule(&mut self, cx: &mut Context<NativeDiffState>) {
        self.task = Task::ready(());
        if !self.active {
            return;
        }
        let Some(delay) = self.blink_delay(cx) else {
            self.paused = false;
            self.set_visible(true, cx);
            return;
        };
        let epoch = self.epoch;
        let timer = cx.background_executor().timer(delay);
        self.task = cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |state, cx| {
                if epoch != state.caret_blink.epoch || !state.caret_blink.active {
                    return;
                }
                if state.caret_blink.blink_delay(cx).is_some() {
                    state.caret_blink.paused = false;
                    let next_visible = !state.caret_blink.visible;
                    state.caret_blink.set_visible(next_visible, cx);
                }
                state.caret_blink.schedule(cx);
            });
        });
    }
}

impl NativeDiffState {
    pub(crate) fn has_non_empty_selection(&self) -> bool {
        match self.selection() {
            None => false,
            Some(DiffSelection::Lines(_)) => true,
            Some(DiffSelection::Text { anchor, focus }) => anchor != focus,
        }
    }

    pub(crate) fn can_show_caret(&self) -> bool {
        self.text_caret().is_some() && !self.has_non_empty_selection()
    }

    pub fn is_caret_visible(&self) -> bool {
        self.can_show_caret() && self.caret_blink.visible()
    }

    #[cfg(test)]
    pub(crate) fn is_caret_blink_task_running(&self) -> bool {
        self.caret_blink.is_task_running()
    }

    pub(crate) fn on_blink_policy_changed(&mut self, cx: &mut Context<Self>) {
        self.caret_blink.on_policy_changed(cx);
    }

    pub(crate) fn sync_caret_focus(&mut self, is_focused: bool) {
        if !is_focused && (self.caret_blink.is_active() || self.caret_blink.is_task_running()) {
            self.caret_blink.stop_silent();
        }
    }

    pub(crate) fn ensure_focus_subscriptions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_id = window.window_handle().window_id();
        if self.focus_sub_window == Some(window_id) {
            return;
        }
        self.focus_sub_window = Some(window_id);
        let fh = self.focus_handle().clone();
        let focus_in = cx.on_focus_in(&fh, window, |this, _, cx| {
            if this.window_active_override && this.can_show_caret() {
                this.caret_blink.start(cx);
            }
        });
        let focus_out = cx.on_focus_out(&fh, window, |this, _, _, cx| {
            this.caret_blink.stop(cx);
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            this.window_active_override = active;
            if active && this.focus_handle().is_focused(window) && this.can_show_caret() {
                this.caret_blink.start(cx);
            } else if !active {
                this.caret_blink.stop(cx);
            }
        });
        self.focus_subscriptions = vec![focus_in, focus_out, activation];
    }
}
