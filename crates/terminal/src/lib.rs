pub mod backend;
mod element;
pub mod plugin;

pub use backend::{
    RenderedCell, RenderedCursor, TerminalBackend, TerminalBackendFactory, TerminalBackendKey,
    TerminalCursorShape, TerminalPidInspector, TerminalRenderSnapshot, TerminalScrollCommand,
    TerminalSelectionMode,
};
pub use plugin::{
    TerminalFontSizeSetting, TerminalNewSessionCommand, TerminalPlugin, TerminalToggleCommand,
};

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub fn format_spawn_failed_banner(error: &str) -> String {
    rust_i18n::t!("terminal.spawn_failed", error = error).to_string()
}

pub fn format_exited_banner(code: Option<i32>) -> String {
    match code {
        Some(code) => rust_i18n::t!("terminal.exited", code = code).to_string(),
        None => rust_i18n::t!("terminal.exited_unknown").to_string(),
    }
}

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use githunk_backend::AsyncTerminalExecutor;
use gpui_kit::Task;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, Corners, Edges, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, Render, ScrollEvent, SharedString, Size, StrikethroughStyle, Style, Styled as _,
    TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill, point, px, quad, size,
};

use backend::UnavailableTerminalBackend;
use element::TerminalElement;

pub const DEFAULT_COLUMNS: usize = 80;
pub const DEFAULT_ROWS: usize = 24;
pub const MIN_COLUMNS: u16 = 20;
pub const MIN_ROWS: u16 = 2;

const DRAG_AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(40);
const TERMINAL_PADDING_X: f32 = 8.0;
const TERMINAL_PADDING_Y: f32 = 4.0;
const SCROLLBAR_TRACK_WIDTH: f32 = 12.0;
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const SCROLLBAR_THUMB_MIN_HEIGHT: f32 = 24.0;
const SCROLLBAR_MARGIN_RIGHT: f32 = 2.0;
const LINE_HEIGHT_RATIO: f32 = 1.35;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollbarGeometry {
    track_bounds: Bounds<Pixels>,
    thumb_bounds: Bounds<Pixels>,
    history_size: usize,
    screen_lines: usize,
    display_offset: usize,
}

fn compute_scrollbar_geometry(
    bounds: Bounds<Pixels>,
    history_size: usize,
    screen_lines: usize,
    display_offset: usize,
) -> Option<ScrollbarGeometry> {
    if history_size == 0 || screen_lines == 0 {
        return None;
    }
    let track_top = f32::from(bounds.top()) + TERMINAL_PADDING_Y;
    let track_height = (f32::from(bounds.size.height) - TERMINAL_PADDING_Y * 2.0).max(0.0);
    if track_height < 12.0 {
        return None;
    }
    let total_lines = (history_size + screen_lines) as f32;
    let thumb_height = (track_height * (screen_lines as f32 / total_lines))
        .clamp(SCROLLBAR_THUMB_MIN_HEIGHT.min(track_height), track_height);
    let clamped_offset = display_offset.min(history_size);
    let scroll_ratio = 1.0 - (clamped_offset as f32 / history_size as f32);
    let travel = (track_height - thumb_height).max(0.0);
    let thumb_top = track_top + scroll_ratio * travel;
    let track_left =
        (f32::from(bounds.right()) - SCROLLBAR_TRACK_WIDTH).max(f32::from(bounds.left()));
    let thumb_left = (f32::from(bounds.right()) - SCROLLBAR_MARGIN_RIGHT - SCROLLBAR_THUMB_WIDTH)
        .max(track_left);
    Some(ScrollbarGeometry {
        track_bounds: Bounds::new(
            point(px(track_left), px(track_top)),
            size(px(SCROLLBAR_TRACK_WIDTH), px(track_height)),
        ),
        thumb_bounds: Bounds::new(
            point(px(thumb_left), px(thumb_top)),
            size(px(SCROLLBAR_THUMB_WIDTH), px(thumb_height)),
        ),
        history_size,
        screen_lines,
        display_offset: clamped_offset,
    })
}

fn display_offset_for_thumb_top(geom: ScrollbarGeometry, thumb_top: f32) -> usize {
    let track_top = f32::from(geom.track_bounds.top());
    let travel = (f32::from(geom.track_bounds.size.height)
        - f32::from(geom.thumb_bounds.size.height))
    .max(0.0);
    if travel <= f32::EPSILON {
        return 0;
    }
    let ratio = ((thumb_top - track_top) / travel).clamp(0.0, 1.0);
    ((1.0 - ratio) * geom.history_size as f32).round() as usize
}

fn drag_autoscroll_delta(mouse_y: f32, top: f32, bottom: f32, cell_height: f32) -> i32 {
    let cell_h = cell_height.max(1.0);
    if mouse_y < top {
        let overflow = top - mouse_y;
        ((overflow / cell_h).ceil() as i32).clamp(1, 6)
    } else if mouse_y > bottom {
        let overflow = mouse_y - bottom;
        -(((overflow / cell_h).ceil() as i32).clamp(1, 6))
    } else {
        0
    }
}

fn accumulate_scroll_lines(accumulator: &mut f32, delta_y: f32, line_height: f32) -> i32 {
    if delta_y == 0.0 {
        return 0;
    }
    let step = delta_y / line_height.max(1.0);
    if *accumulator != 0.0 && accumulator.signum() != step.signum() {
        *accumulator = 0.0;
    }
    *accumulator += step;
    let lines = accumulator.trunc() as i32;
    *accumulator -= lines as f32;
    lines
}

/// Sanitizes clipboard text for terminal paste (wrapping in bracketed-paste escapes when enabled).
pub fn encode_paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 12);
    if bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
        let mut sanitized = text.to_owned();
        loop {
            let next = sanitized
                .replace("\x1b[201~", "")
                .replace("\x1b[200~", "")
                .replace("\u{009b}201~", "")
                .replace("\u{009b}200~", "");
            if next.len() == sanitized.len() {
                sanitized = next;
                break;
            }
            sanitized = next;
        }
        sanitized.retain(|ch| ch != '\x1b' && ch != '\u{009b}');
        bytes.extend_from_slice(sanitized.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    Bell,
    Exited(Option<i32>),
    CommandFinished,
}

impl gpui_kit::EventEmitter<TerminalViewEvent> for TerminalView {}

/// Cross-platform GPUI integrated terminal view shared by Desktop and Web.
///
/// Rendering, mouse selection, scrollbar dragging, IME composition, and context
/// menus are implemented once here; the underlying execution engine is supplied
/// by a host-provided [`TerminalBackend`] (e.g. native PTY in `apps/desktop` or
/// command executor in `apps/web`).
pub struct TerminalView {
    backend: Box<dyn TerminalBackend>,
    focus_handle: FocusHandle,
    marked_text: Option<String>,
    marked_selected_range: Option<std::ops::Range<usize>>,
    last_cell_size: Option<Size<Pixels>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_grid_size: (u16, u16),
    selecting: bool,
    last_drag_position: Option<Point<Pixels>>,
    drag_scroll_task: Option<Task<()>>,
    scrollbar_drag: Option<f32>,
    scrollbar_hovered: bool,
    scroll_accumulator: f32,
    visible: bool,
    dirty_while_hidden: bool,
    #[cfg(any(test, feature = "test-support"))]
    test_running_commands: Option<Vec<String>>,
}

impl TerminalView {
    pub fn new_with_backend(backend: Box<dyn TerminalBackend>, cx: &mut Context<Self>) -> Self {
        Self {
            backend,
            focus_handle: cx.focus_handle().tab_stop(true),
            marked_text: None,
            marked_selected_range: None,
            last_cell_size: None,
            last_bounds: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            selecting: false,
            last_drag_position: None,
            drag_scroll_task: None,
            scrollbar_drag: None,
            scrollbar_hovered: false,
            scroll_accumulator: 0.0,
            visible: true,
            dirty_while_hidden: false,
            #[cfg(any(test, feature = "test-support"))]
            test_running_commands: None,
        }
    }

    pub fn new_with_factory(
        factory: Option<&dyn TerminalBackendFactory>,
        working_dir: PathBuf,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = match factory {
            Some(factory) => factory.create(working_dir, executor, cx),
            None => Box::new(UnavailableTerminalBackend::new(working_dir)),
        };
        Self::new_with_backend(backend, cx)
    }

    pub fn set_executor(
        &mut self,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.backend.set_executor(executor);
        cx.notify();
    }

    pub fn backend(&self) -> &dyn TerminalBackend {
        self.backend.as_ref()
    }

    pub fn backend_mut(&mut self) -> &mut dyn TerminalBackend {
        self.backend.as_mut()
    }

    /// Called by backend async tasks when terminal state changed.
    pub fn notify_backend_dirty(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            cx.notify();
        } else {
            self.dirty_while_hidden = true;
        }
    }

    /// Called by backend async tasks to emit a [`TerminalViewEvent`].
    pub fn emit_view_event(&mut self, event: TerminalViewEvent, cx: &mut Context<Self>) {
        cx.emit(event);
    }

    pub fn working_dir(&self) -> &Path {
        self.backend.working_dir()
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible && self.dirty_while_hidden {
            self.dirty_while_hidden = false;
            cx.notify();
        }
    }

    pub fn shell_name(&self) -> &str {
        self.backend.shell_name()
    }

    pub fn title(&self) -> Option<&str> {
        self.backend.title()
    }

    pub fn display_title(&self) -> &str {
        self.backend
            .title()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| self.backend.shell_name())
    }

    pub fn shell_pid(&self) -> Option<u32> {
        #[cfg(any(test, feature = "test-support"))]
        if self.test_running_commands.is_some() {
            return None;
        }
        self.backend.shell_pid()
    }

    pub fn running_child_commands(&self) -> Vec<String> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(commands) = &self.test_running_commands {
            return commands.clone();
        }
        self.backend.running_child_commands()
    }

    pub fn has_running_tasks(&self) -> bool {
        !self.running_child_commands().is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_running_commands(&mut self, commands: Option<Vec<String>>) {
        self.test_running_commands = commands;
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.stop_selection_drag();
        self.marked_text = None;
        self.marked_selected_range = None;
        self.backend.restart(cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.stop_selection_drag();
        self.backend.clear(cx);
        cx.notify();
    }

    pub fn write_bytes(&mut self, bytes: Vec<u8>) {
        self.backend.write_bytes(bytes);
    }

    pub fn has_selection(&self) -> bool {
        self.backend.has_selection()
    }

    pub fn is_scrolled_back(&self) -> bool {
        self.backend.display_offset() > 0
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) -> bool {
        let selected = self.backend.select_all();
        if selected {
            cx.notify();
        }
        selected
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(selected) = self.backend.selected_text() else {
            return false;
        };
        if selected.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selected));
        true
    }

    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.backend.paste_text(&text, cx);
        self.backend.scroll(TerminalScrollCommand::Bottom);
        cx.notify();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drain_test_events(&mut self, cx: &mut Context<Self>) {
        self.backend.drain_events(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn screen_text(&self) -> String {
        self.backend.screen_text()
    }

    pub(crate) fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        self.last_grid_size = (cols, rows);
        self.backend.render_snapshot(cols, rows, cell_size, colors)
    }

    fn scroll_to_bottom(&mut self) {
        self.backend.scroll(TerminalScrollCommand::Bottom);
    }

    fn viewport_cell_from_position(&self, position: Point<Pixels>) -> Option<(usize, usize, bool)> {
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
        let rel_y =
            (f32::from(position.y) - f32::from(bounds.top()) - TERMINAL_PADDING_Y).max(0.0);
        let col = (rel_x / cell_w).floor().clamp(0.0, (cols - 1) as f32) as usize;
        let line = (rel_y / cell_h).floor().clamp(0.0, (rows - 1) as f32) as usize;
        let right_half = rel_x - col as f32 * cell_w >= cell_w * 0.5;
        Some((line, col, right_half))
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

    fn stop_selection_drag(&mut self) {
        self.selecting = false;
        self.last_drag_position = None;
        self.drag_scroll_task = None;
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            self.paste_clipboard(cx);
            cx.stop_propagation();
            return;
        }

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

        if self.backend.handle_key_down(&event.keystroke, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn handle_mouse_down(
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
        let mode = match event.click_count {
            2 => TerminalSelectionMode::Word,
            3 => TerminalSelectionMode::Line,
            _ => TerminalSelectionMode::Simple,
        };
        self.backend.start_selection(row, col, right_half, mode);
        self.selecting = true;
        self.last_drag_position = Some(event.position);
        self.drag_scroll_task = None;
        cx.notify();
    }

    fn handle_mouse_move(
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

    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.selecting || self.scrollbar_drag.is_some();
        self.scrollbar_drag = None;
        self.stop_selection_drag();
        if changed {
            cx.notify();
        }
    }

    fn handle_scroll_wheel(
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
        if self.backend.handle_scroll_wheel(lines) {
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Converts a UTF-16 code unit offset in `text` to a valid UTF-8 byte index.
fn utf16_offset_to_byte_index(text: &str, utf16_offset: usize) -> usize {
    let mut utf16_count = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if utf16_count >= utf16_offset {
            return byte_idx;
        }
        utf16_count += ch.len_utf16();
    }
    text.len()
}

/// Replaces an optional UTF-16 subrange within `existing` with `replacement`.
fn splice_marked_text(
    existing: Option<&str>,
    range_utf16: Option<std::ops::Range<usize>>,
    replacement: &str,
) -> String {
    let Some(existing) = existing else {
        return replacement.to_owned();
    };
    let Some(range) = range_utf16 else {
        return replacement.to_owned();
    };
    let start = utf16_offset_to_byte_index(existing, range.start);
    let end = utf16_offset_to_byte_index(existing, range.end.max(range.start));
    let mut out = String::with_capacity(existing.len() - (end - start) + replacement.len());
    out.push_str(&existing[..start]);
    out.push_str(replacement);
    out.push_str(&existing[end..]);
    out
}

/// Estimates monospace terminal cell width for IME candidate positioning (2 cells for CJK/fullwidth).
fn ime_display_columns(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            let cp = ch as u32;
            let is_wide = matches!(
                cp,
                0x1100..=0x115F
                    | 0x2E80..=0xA4CF
                    | 0xAC00..=0xD7A3
                    | 0xF900..=0xFAFF
                    | 0xFE10..=0xFE19
                    | 0xFE30..=0xFE6F
                    | 0xFF00..=0xFF60
                    | 0xFFE0..=0xFFE6
                    | 0x20000..=0x3FFFD
            );
            if is_wide { 2 } else { 1 }
        })
        .sum()
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        adjusted_range: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.marked_text.as_deref()?;
        let utf16_len = text.encode_utf16().count();
        let start = range_utf16.start.min(utf16_len);
        let end = range_utf16.end.min(utf16_len).max(start);
        *adjusted_range = Some(start..end);
        let start_byte = utf16_offset_to_byte_index(text, start);
        let end_byte = utf16_offset_to_byte_index(text, end);
        Some(text[start_byte..end_byte].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let utf16_len = self
            .marked_text
            .as_deref()
            .map_or(0, |text| text.encode_utf16().count());
        let range = self
            .marked_selected_range
            .clone()
            .map(|r| {
                let start = r.start.min(utf16_len);
                let end = r.end.min(utf16_len).max(start);
                start..end
            })
            .unwrap_or(utf16_len..utf16_len);
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked_text
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_selected_range = None;
        if self.marked_text.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let committed = splice_marked_text(self.marked_text.as_deref(), range, text);
        self.marked_text = None;
        self.marked_selected_range = None;
        if !committed.is_empty() {
            self.backend.commit_text(&committed, cx);
            self.scroll_to_bottom();
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        new_selected_range: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let updated = splice_marked_text(self.marked_text.as_deref(), range, new_text);
        if updated.is_empty() {
            self.marked_text = None;
            self.marked_selected_range = None;
        } else {
            let utf16_len = updated.encode_utf16().count();
            self.marked_selected_range = Some(
                new_selected_range
                    .map(|r| {
                        let start = r.start.min(utf16_len);
                        let end = r.end.min(utf16_len).max(start);
                        start..end
                    })
                    .unwrap_or(utf16_len..utf16_len),
            );
            self.marked_text = Some(updated);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cell_size = self.last_cell_size.unwrap_or(size(px(8.0), px(18.0)));
        let (col, row) = self.backend.cursor_viewport_position();

        let (prefix_cols, span_cols) = if let Some(marked) = self.marked_text.as_deref() {
            let start_byte = utf16_offset_to_byte_index(marked, range_utf16.start);
            let end_byte =
                utf16_offset_to_byte_index(marked, range_utf16.end.max(range_utf16.start));
            let prefix = ime_display_columns(&marked[..start_byte]);
            let span = ime_display_columns(&marked[start_byte..end_byte]).max(1);
            (prefix, span)
        } else {
            (0, 1)
        };

        let min_x = element_bounds.left() + px(TERMINAL_PADDING_X);
        let max_x = (element_bounds.right() - px(TERMINAL_PADDING_X) - cell_size.width).max(min_x);
        let raw_x = min_x + cell_size.width * (col + prefix_cols) as f32;
        let x = raw_x.clamp(min_x, max_x);
        let y = element_bounds.top() + px(TERMINAL_PADDING_Y) + cell_size.height * row as f32;
        let width = (cell_size.width * span_cols as f32)
            .min((element_bounds.right() - x).max(cell_size.width));
        Some(Bounds::new(point(x, y), size(width, cell_size.height)))
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let focus_handle = self.focus_handle.clone();
        let banner = self.backend.status_banner();
        let restart_label = rust_i18n::t!("terminal.restart").to_string();
        let scroll_to_bottom_label = rust_i18n::t!("terminal.scroll_to_bottom").to_string();
        let scrolled_back = self.is_scrolled_back();
        let has_banner = banner.is_some();
        let view_entity = cx.entity();
        let menu_view = view_entity.clone();
        let scroll_bottom_view = view_entity.clone();

        div()
            .id(("terminal-view", cx.entity_id().as_u64()))
            .debug_selector(|| "terminal-view".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(colors.background)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .context_menu(move |menu, _window, cx| {
                let has_selection = menu_view.read(cx).has_selection();
                let copy_view = menu_view.clone();
                let paste_view = menu_view.clone();
                let select_all_view = menu_view.clone();
                let clear_view = menu_view.clone();
                let restart_view = menu_view.clone();
                menu.item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.copy").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(!has_selection)
                        .on_click(move |_, _, cx| {
                            copy_view.update(cx, |view, cx| {
                                view.copy_selection(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.paste").to_string())
                        .icon(Icon::new(AssetIconName::ClipboardPaste))
                        .on_click(move |_, _, cx| {
                            paste_view.update(cx, |view, cx| {
                                view.paste_clipboard(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.select_all").to_string())
                        .icon(Icon::new(AssetIconName::Check))
                        .on_click(move |_, _, cx| {
                            select_all_view.update(cx, |view, cx| {
                                view.select_all(cx);
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.clear").to_string())
                        .icon(Icon::new(AssetIconName::Trash))
                        .on_click(move |_, _, cx| {
                            clear_view.update(cx, |view, cx| {
                                view.clear(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.restart").to_string())
                        .icon(Icon::new(AssetIconName::RefreshCw))
                        .on_click(move |_, _, cx| {
                            restart_view.update(cx, |view, cx| {
                                view.restart(cx);
                            });
                        }),
                )
            })
            .child(TerminalElement {
                view: view_entity,
                focus_handle,
            })
            .when(scrolled_back, |this| {
                let bottom_offset = if has_banner { px(42.0) } else { px(10.0) };
                this.child(
                    div()
                        .debug_selector(|| "terminal-scroll-to-bottom".into())
                        .absolute()
                        .right(px(SCROLLBAR_TRACK_WIDTH + 6.0))
                        .bottom(bottom_offset)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            Button::new(("terminal-scroll-to-bottom", cx.entity_id().as_u64()))
                                .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                                .secondary()
                                .small()
                                .tooltip(scroll_to_bottom_label.clone())
                                .accessibility_label(scroll_to_bottom_label)
                                .on_click(move |_, _, cx| {
                                    scroll_bottom_view.update(cx, |view, cx| {
                                        view.scroll_to_bottom();
                                        cx.notify();
                                    });
                                }),
                        ),
                )
            })
            .when_some(banner, |this, message| {
                this.child(
                    div()
                        .debug_selector(|| "terminal-status-banner".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .px_3()
                        .py_1()
                        .bg(colors.muted)
                        .border_t_1()
                        .border_color(colors.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_color(colors.muted_foreground)
                        .child(div().min_w_0().truncate().child(message))
                        .child(
                            div()
                                .debug_selector(|| "terminal-restart-inline".into())
                                .child(
                                    Button::new("terminal-restart-inline")
                                        .icon(Icon::new(AssetIconName::RefreshCw).size_3())
                                        .label(restart_label)
                                        .secondary()
                                        .on_click(cx.listener(|view, _, _, cx| view.restart(cx))),
                                ),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        super::set_locale("zh-CN");
        assert_eq!(rust_i18n::t!("terminal.restart"), "重启");
        super::set_locale("en");
        assert_eq!(rust_i18n::t!("terminal.restart"), "Restart");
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
    fn hidden_terminal_coalesces_dirty_notifications_until_visible(
        cx: &mut gpui_kit::TestAppContext,
    ) {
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
}
