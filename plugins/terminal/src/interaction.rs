use gpui_kit::{
    Context, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, Window, px,
};

use crate::backend::{
    TerminalMouseButton, TerminalMouseEventKind, TerminalScrollCommand, TerminalSelectionMode,
};
use crate::links::{
    TerminalLinkMatch, TerminalLinkTarget, detect_link_at, is_link_activation_modifier,
};
use crate::{
    DRAG_AUTOSCROLL_INTERVAL, SendShiftTab, SendTab, TERMINAL_PADDING_X, TERMINAL_PADDING_Y,
    TerminalView, accumulate_scroll_lines, compute_scrollbar_geometry,
    display_offset_for_thumb_top, drag_autoscroll_delta, ScrollbarGeometry,
};

impl TerminalView {
    pub(crate) fn scroll_to_bottom(&mut self) {
        self.backend.scroll(TerminalScrollCommand::Bottom);
    }

    pub(crate) fn viewport_cell_from_position(
        &self,
        position: Point<Pixels>,
    ) -> Option<(usize, usize, bool)> {
        let bounds = self.last_bounds?;
        let cell_size = self.last_cell_size?;
        let cols = self.backend.screen_cols();
        let rows = self.backend.screen_lines();
        if cols == 0 || rows == 0 {
            return None;
        }
        let cell_w = f32::from(cell_size.width).max(1.0);
        let cell_h = f32::from(cell_size.height).max(1.0);
        let rel_x =
            (f32::from(position.x) - f32::from(bounds.left()) - TERMINAL_PADDING_X).max(0.0);
        let rel_y = (f32::from(position.y) - f32::from(bounds.top()) - TERMINAL_PADDING_Y).max(0.0);
        let col = (rel_x / cell_w).floor().clamp(0.0, (cols - 1) as f32) as usize;
        let line = (rel_y / cell_h).floor().clamp(0.0, (rows - 1) as f32) as usize;
        let right_half = rel_x - col as f32 * cell_w >= cell_w * 0.5;
        Some((line, col, right_half))
    }

    pub(crate) fn link_at_cell(&self, row: usize, col: usize) -> Option<TerminalLinkMatch> {
        if let Some(uri) = self.backend.hyperlink_at(row, col) {
            return Some(TerminalLinkMatch {
                row,
                start_col: col,
                end_col: col,
                target: TerminalLinkTarget::Url(uri),
            });
        }
        let line_text = self.backend.viewport_line_text(row)?;
        detect_link_at(&line_text, row, col, self.backend.working_dir())
    }

    fn activate_link(&self, link: TerminalLinkMatch, cx: &mut Context<Self>) {
        match link.target {
            TerminalLinkTarget::Url(url) => {
                cx.open_url(&url);
            }
            TerminalLinkTarget::FilePath { path, line, col } => {
                if let Some(opener) = &self.link_opener {
                    opener(
                        TerminalLinkTarget::FilePath { path, line, col },
                        self.backend.working_dir(),
                        cx,
                    );
                }
            }
        }
    }

    fn current_scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        let bounds = self.last_bounds?;
        compute_scrollbar_geometry(
            bounds,
            self.backend.history_size(),
            self.backend.screen_lines(),
            self.backend.display_offset(),
        )
    }

    fn scroll_to_display_offset(&mut self, target_offset: usize) -> bool {
        self.backend
            .scroll(TerminalScrollCommand::Offset(target_offset))
    }

    fn update_selection_at(&mut self, position: Point<Pixels>) -> bool {
        let Some((row, col, right_half)) = self.viewport_cell_from_position(position) else {
            return false;
        };
        self.backend.update_selection(row, col, right_half)
    }

    fn drag_autoscroll_delta_for(&self, position: Point<Pixels>) -> i32 {
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        let cell_h = self
            .last_cell_size
            .map(|c| f32::from(c.height).max(1.0))
            .unwrap_or(18.0);
        let top = f32::from(bounds.top()) + TERMINAL_PADDING_Y;
        let bottom = f32::from(bounds.bottom()) - TERMINAL_PADDING_Y;
        drag_autoscroll_delta(f32::from(position.y), top, bottom, cell_h)
    }

    fn step_drag_autoscroll(&mut self) -> bool {
        if !self.selecting {
            return false;
        }
        let Some(position) = self.last_drag_position else {
            return false;
        };
        let delta = self.drag_autoscroll_delta_for(position);
        if delta == 0 {
            return false;
        }
        let scrolled = self.backend.scroll(TerminalScrollCommand::Delta(delta));
        let updated = self.update_selection_at(position);
        scrolled || updated
    }

    fn ensure_drag_autoscroll_task(&mut self, cx: &mut Context<Self>) {
        if self.drag_scroll_task.is_some() {
            return;
        }
        self.drag_scroll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(DRAG_AUTOSCROLL_INTERVAL)
                    .await;
                let keep_going = this
                    .update(cx, |view, cx| {
                        if !view.selecting {
                            view.drag_scroll_task = None;
                            return false;
                        }
                        let active = view
                            .last_drag_position
                            .is_some_and(|pos| view.drag_autoscroll_delta_for(pos) != 0);
                        if !active {
                            view.drag_scroll_task = None;
                            return false;
                        }
                        if view.step_drag_autoscroll() {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub(crate) fn stop_selection_drag(&mut self) {
        self.selecting = false;
        self.last_drag_position = None;
        self.drag_scroll_task = None;
    }

    fn forward_tab_action(&mut self, shift: bool, cx: &mut Context<Self>) {
        if self.marked_text.is_some() {
            return;
        }
        let keystroke = Keystroke {
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            key: "tab".to_owned(),
            key_char: None,
        };
        if self.backend.handle_key_down(&keystroke, cx) {
            cx.notify();
        }
    }

    pub(crate) fn on_action_send_tab(
        &mut self,
        _: &SendTab,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forward_tab_action(false, cx);
    }

    pub(crate) fn on_action_send_shift_tab(
        &mut self,
        _: &SendShiftTab,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.forward_tab_action(true, cx);
    }

    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) {
            return;
        }
        if self.marked_text.is_some() {
            cx.stop_propagation();
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();

        let is_copy = (modifiers.platform && !modifiers.control && !modifiers.alt && key == "c")
            || (modifiers.control
                && modifiers.shift
                && !modifiers.alt
                && !modifiers.platform
                && key == "c");
        if is_copy && self.copy_selection(cx) {
            cx.stop_propagation();
            return;
        }

        let is_paste = (modifiers.platform && !modifiers.control && !modifiers.alt && key == "v")
            || (modifiers.control
                && modifiers.shift
                && !modifiers.alt
                && !modifiers.platform
                && key == "v");
        if is_paste {
            self.paste_clipboard_with_confirm(window, cx);
            cx.stop_propagation();
            return;
        }

        let cfg = self.current_settings();
        let zoom_mod = (modifiers.platform && !modifiers.control && !modifiers.alt)
            || (modifiers.control && modifiers.shift && !modifiers.alt && !modifiers.platform);
        if zoom_mod {
            match key {
                "=" | "+" => {
                    self.adjust_font_size(1.0, cx);
                    cx.stop_propagation();
                    return;
                }
                "-" => {
                    self.adjust_font_size(-1.0, cx);
                    cx.stop_propagation();
                    return;
                }
                "0" => {
                    self.reset_font_size(cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }

        if !cfg.passthrough_app_shortcuts {
            let is_select_all = (modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.shift
                && key == "a")
                || (modifiers.control
                    && modifiers.shift
                    && !modifiers.alt
                    && !modifiers.platform
                    && key == "a");
            if is_select_all && self.select_all(cx) {
                cx.stop_propagation();
                return;
            }

            let is_find = (modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.shift
                && key == "f")
                || (modifiers.control
                    && modifiers.shift
                    && !modifiers.alt
                    && !modifiers.platform
                    && key == "f");
            if is_find {
                self.open_search(window, cx);
                cx.stop_propagation();
                return;
            }

            if modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.shift
                && key == "k"
            {
                self.clear(cx);
                cx.stop_propagation();
                return;
            }

            let is_prompt_nav_mod = (modifiers.platform
                && !modifiers.control
                && !modifiers.alt
                && !modifiers.shift)
                || (modifiers.control
                    && modifiers.shift
                    && !modifiers.alt
                    && !modifiers.platform);
            if is_prompt_nav_mod && matches!(key, "up" | "down") {
                let delta = if key == "up" { -1 } else { 1 };
                if self.backend.jump_to_prompt(delta) {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
            }
        }

        if key == "escape" && self.search.is_open() {
            self.close_search(window, cx);
            cx.stop_propagation();
            return;
        }

        if self.backend.is_exited()
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && matches!(key, "enter" | "return")
        {
            self.restart(cx);
            cx.stop_propagation();
            return;
        }

        if self.backend.handle_key_down(&event.keystroke, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        if let Some(geom) = self.current_scrollbar_geometry()
            && geom.track_bounds.contains(&event.position)
        {
            if geom.thumb_bounds.contains(&event.position) {
                let grab_offset = f32::from(event.position.y) - f32::from(geom.thumb_bounds.top());
                self.scrollbar_drag = Some(grab_offset);
            } else {
                let half_thumb = f32::from(geom.thumb_bounds.size.height) * 0.5;
                let thumb_top = f32::from(event.position.y) - half_thumb;
                let target = display_offset_for_thumb_top(geom, thumb_top);
                self.scroll_to_display_offset(target);
                self.scrollbar_drag = Some(half_thumb);
            }
            self.stop_selection_drag();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let Some((row, col, right_half)) = self.viewport_cell_from_position(event.position) else {
            return;
        };
        if event.button == MouseButton::Left
            && is_link_activation_modifier(event.modifiers)
            && let Some(link) = self.link_at_cell(row, col)
        {
            self.activate_link(link, cx);
            cx.stop_propagation();
            return;
        }
        if !event.modifiers.shift && self.backend.mouse_reporting_active() {
            let button = match event.button {
                MouseButton::Left => Some(TerminalMouseButton::Left),
                MouseButton::Middle => Some(TerminalMouseButton::Middle),
                MouseButton::Right => Some(TerminalMouseButton::Right),
                _ => None,
            };
            if self.backend.handle_mouse_event(
                TerminalMouseEventKind::Press,
                button,
                row,
                col,
                event.modifiers,
            ) {
                cx.stop_propagation();
                return;
            }
        }
        let mode = match event.click_count {
            2 => TerminalSelectionMode::Word,
            3 => TerminalSelectionMode::Line,
            _ if event.modifiers.alt => TerminalSelectionMode::Block,
            _ => TerminalSelectionMode::Simple,
        };
        self.backend.start_selection(row, col, right_half, mode);
        self.selecting = true;
        self.last_drag_position = Some(event.position);
        self.drag_scroll_task = None;
        cx.notify();
    }

    pub(crate) fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(grab_offset) = self.scrollbar_drag {
            if event.pressed_button != Some(MouseButton::Left) {
                self.scrollbar_drag = None;
                cx.notify();
                return;
            }
            if let Some(geom) = self.current_scrollbar_geometry() {
                let thumb_top = f32::from(event.position.y) - grab_offset;
                let target = display_offset_for_thumb_top(geom, thumb_top);
                if self.scroll_to_display_offset(target) {
                    cx.notify();
                }
            }
            return;
        }

        let hovered = self
            .current_scrollbar_geometry()
            .is_some_and(|geom| geom.track_bounds.contains(&event.position));
        if hovered != self.scrollbar_hovered {
            self.scrollbar_hovered = hovered;
            cx.notify();
        }

        let next_link = if !self.selecting && is_link_activation_modifier(event.modifiers) {
            self.viewport_cell_from_position(event.position)
                .and_then(|(row, col, _)| self.link_at_cell(row, col))
        } else {
            None
        };
        if next_link != self.hovered_link {
            self.hovered_link = next_link;
            cx.notify();
        }

        if !self.selecting && !event.modifiers.shift && self.backend.mouse_reporting_active() {
            if let Some((row, col, _)) = self.viewport_cell_from_position(event.position) {
                let button = match event.pressed_button {
                    Some(MouseButton::Left) => Some(TerminalMouseButton::Left),
                    Some(MouseButton::Middle) => Some(TerminalMouseButton::Middle),
                    Some(MouseButton::Right) => Some(TerminalMouseButton::Right),
                    _ => None,
                };
                if self.backend.handle_mouse_event(
                    TerminalMouseEventKind::Move,
                    button,
                    row,
                    col,
                    event.modifiers,
                ) {
                    return;
                }
            }
        }

        if !self.selecting {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.stop_selection_drag();
            cx.notify();
            return;
        }
        self.last_drag_position = Some(event.position);
        let delta = self.drag_autoscroll_delta_for(event.position);
        if delta != 0 {
            self.step_drag_autoscroll();
            self.ensure_drag_autoscroll_task(cx);
            cx.notify();
        } else {
            self.drag_scroll_task = None;
            if self.update_selection_at(event.position) {
                cx.notify();
            }
        }
    }

    pub(crate) fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting
            && self.scrollbar_drag.is_none()
            && !event.modifiers.shift
            && self.backend.mouse_reporting_active()
            && let Some((row, col, _)) = self.viewport_cell_from_position(event.position)
        {
            let button = match event.button {
                MouseButton::Left => Some(TerminalMouseButton::Left),
                MouseButton::Middle => Some(TerminalMouseButton::Middle),
                MouseButton::Right => Some(TerminalMouseButton::Right),
                _ => None,
            };
            if self.backend.handle_mouse_event(
                TerminalMouseEventKind::Release,
                button,
                row,
                col,
                event.modifiers,
            ) {
                cx.stop_propagation();
                return;
            }
        }
        let was_selecting = self.selecting;
        let changed = was_selecting || self.scrollbar_drag.is_some();
        self.scrollbar_drag = None;
        self.stop_selection_drag();
        if was_selecting && self.current_settings().copy_on_select && self.has_selection() {
            self.copy_selection(cx);
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line_height = self
            .last_cell_size
            .map(|cell| f32::from(cell.height).max(1.0))
            .unwrap_or(18.0);
        let delta_y = f32::from(event.delta.pixel_delta(px(line_height)).y);
        let lines = accumulate_scroll_lines(&mut self.scroll_accumulator, delta_y, line_height);
        if lines == 0 {
            return;
        }
        if !event.modifiers.shift
            && self.backend.mouse_reporting_active()
            && let Some((row, col, _)) = self.viewport_cell_from_position(event.position)
        {
            let button = if lines > 0 {
                TerminalMouseButton::WheelUp
            } else {
                TerminalMouseButton::WheelDown
            };
            let steps = lines.unsigned_abs().min(8);
            let mut handled = false;
            for _ in 0..steps {
                handled |= self.backend.handle_mouse_event(
                    TerminalMouseEventKind::Press,
                    Some(button),
                    row,
                    col,
                    event.modifiers,
                );
            }
            if handled {
                cx.stop_propagation();
                return;
            }
        }
        if self.backend.handle_scroll_wheel(lines) {
            cx.stop_propagation();
            cx.notify();
        }
    }
}
