mod element;
mod keymap;
mod session;

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event as AlacEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State as EventLoopState};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point as TermPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode, viewport_to_point};
use alacritty_terminal::tty::{self, Options as PtyOptions, Shell};
use alacritty_terminal::vte::ansi::{ClearMode, Color, CursorShape, Handler as _, NamedColor, Rgb};
#[cfg(not(any(test, feature = "test-support")))]
use futures::StreamExt as _;
#[cfg(not(any(test, feature = "test-support")))]
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
#[cfg(not(any(test, feature = "test-support")))]
use gpui_kit::Task;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, Corners, Edges, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    GlobalElementId, Hsla, InspectorElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    Keystroke, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, Rgba, ScrollEvent, SharedString, Size,
    StrikethroughStyle, Style, Styled as _, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, div, fill, point, px, quad, size,
};

const DEFAULT_COLUMNS: usize = 80;
const DEFAULT_ROWS: usize = 24;
const DEFAULT_SCROLLBACK_LINES: usize = 3_000;
const TERMINAL_FRAME_PACE: Duration = Duration::from_millis(16);
const MIN_COLUMNS: u16 = 20;
const MIN_ROWS: u16 = 2;
const TERMINAL_PADDING_X: f32 = 8.0;
const TERMINAL_PADDING_Y: f32 = 4.0;
const LINE_HEIGHT_RATIO: f32 = 1.35;

/// Computes how long the PTY event loop should wait before flushing the next
/// batch of terminal events to GPUI. Interactive typing after idle flushes
/// immediately (`0ms`), while continuous high-throughput output is paced to
/// ~60fps (`16ms`) so GPUI is not flooded with per-chunk redraw notifications.
#[cfg_attr(any(test, feature = "test-support"), allow(dead_code))]
fn next_terminal_flush_delay(last_flush: Option<Instant>, now: Instant) -> Duration {
    let Some(last_flush) = last_flush else {
        return Duration::ZERO;
    };
    TERMINAL_FRAME_PACE.saturating_sub(now.saturating_duration_since(last_flush))
}

use element::*;
use keymap::*;
use session::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    Bell,
    Exited(Option<i32>),
}

impl gpui_kit::EventEmitter<TerminalViewEvent> for TerminalView {}

pub struct TerminalView {
    working_dir: PathBuf,
    shell_name: String,
    session: Option<TerminalSession>,
    spawn_error: Option<String>,
    exited: Option<Option<i32>>,
    title: Option<String>,
    focus_handle: FocusHandle,
    marked_text: Option<String>,
    marked_selected_range: Option<std::ops::Range<usize>>,
    last_cell_size: Option<Size<Pixels>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_grid_size: (u16, u16),
    selecting: bool,
    visible: bool,
    dirty_while_hidden: bool,
    #[cfg(not(any(test, feature = "test-support")))]
    _event_task: Option<Task<()>>,
    #[cfg(any(test, feature = "test-support"))]
    test_event_rx: Option<EventReceiver>,
    #[cfg(any(test, feature = "test-support"))]
    test_running_commands: Option<Vec<String>>,
}

impl TerminalView {
    pub fn new(working_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            working_dir,
            shell_name: default_shell_name(),
            session: None,
            spawn_error: None,
            exited: None,
            title: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            marked_text: None,
            marked_selected_range: None,
            last_cell_size: None,
            last_bounds: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            selecting: false,
            visible: true,
            dirty_while_hidden: false,
            #[cfg(not(any(test, feature = "test-support")))]
            _event_task: None,
            #[cfg(any(test, feature = "test-support"))]
            test_event_rx: None,
            #[cfg(any(test, feature = "test-support"))]
            test_running_commands: None,
        };
        view.start_session(cx);
        view
    }

    pub fn working_dir(&self) -> &Path {
        &self.working_dir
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
        &self.shell_name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn display_title(&self) -> &str {
        self.title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(&self.shell_name)
    }

    /// Returns the shell process ID if the session is active.
    pub fn shell_pid(&self) -> Option<u32> {
        if self.exited.is_some() {
            return None;
        }
        self.session.as_ref().and_then(|s| s.shell_pid)
    }

    /// Returns command names of active child processes currently running inside
    /// this terminal's shell, or empty if the shell is idle or has exited.
    pub fn running_child_commands(&self) -> Vec<String> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(commands) = &self.test_running_commands {
            return commands.clone();
        }
        if self.exited.is_some() {
            return Vec::new();
        }
        self.session
            .as_ref()
            .map(TerminalSession::running_child_commands)
            .unwrap_or_default()
    }

    pub fn has_running_tasks(&self) -> bool {
        !self.running_child_commands().is_empty()
    }

    /// Queries child process names across multiple shell PIDs using a single `ps` pass.
    pub fn running_child_commands_for_pids(parent_pids: &[u32]) -> Vec<String> {
        session::running_child_commands_for_pids(parent_pids)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_running_commands(&mut self, commands: Option<Vec<String>>) {
        self.test_running_commands = commands;
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.session = None;
        self.spawn_error = None;
        self.exited = None;
        self.marked_text = None;
        self.marked_selected_range = None;
        self.selecting = false;
        githunk_logger::app_log::info(
            "terminal",
            "restart",
            self.working_dir.display().to_string(),
        );
        self.start_session(cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.clear_screen(ClearMode::All);
            term.clear_screen(ClearMode::Saved);
            term.grid_mut().clear_history();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        githunk_logger::app_log::info("terminal", "clear", self.working_dir.display().to_string());
        cx.notify();
    }

    pub fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write_bytes(bytes);
        }
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(selected) = self
            .session
            .as_ref()
            .and_then(|session| session.term.lock().selection_to_string())
            .filter(|text| !text.is_empty())
        else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(selected));
        true
    }

    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        self.paste_text(&text, cx);
    }

    #[cfg(test)]
    pub(crate) fn screen_text(&self) -> String {
        let Some(session) = &self.session else {
            return String::new();
        };
        let term = session.term.lock();
        let content = term.renderable_content();
        let mut lines = vec![Vec::<char>::new(); term.screen_lines()];
        for indexed in content.display_iter {
            let row = (indexed.point.line.0 + content.display_offset as i32) as usize;
            if row >= lines.len() || indexed.cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            lines[row].push(indexed.cell.c);
        }
        lines
            .into_iter()
            .map(|row| row.into_iter().collect::<String>().trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() {
            return;
        }
        let bracketed = self.session.as_ref().is_some_and(|session| {
            session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE)
        });
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed {
            bytes.extend_from_slice(b"\x1b[200~");
        }
        bytes.extend_from_slice(text.as_bytes());
        if bracketed {
            bytes.extend_from_slice(b"\x1b[201~");
        }
        self.write_bytes(bytes);
        self.scroll_to_bottom();
        cx.notify();
    }

    fn scroll_to_bottom(&self) {
        if let Some(session) = &self.session {
            session.term.lock().scroll_display(Scroll::Bottom);
        }
    }

    fn apply_event(&mut self, event: TerminalEvent, cx: &mut Context<Self>) {
        match event {
            TerminalEvent::Wakeup => {}
            TerminalEvent::Title(title) => {
                let trimmed = title.trim();
                self.title = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            }
            TerminalEvent::ResetTitle => {
                self.title = None;
            }
            TerminalEvent::PtyWrite(text) => {
                self.write_bytes(text.into_bytes());
            }
            TerminalEvent::ClipboardStore(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            TerminalEvent::Bell => {
                cx.emit(TerminalViewEvent::Bell);
            }
            TerminalEvent::Exit => {
                self.exited.get_or_insert(None);
                githunk_logger::app_log::info(
                    "terminal",
                    "exit",
                    self.working_dir.display().to_string(),
                );
                cx.emit(TerminalViewEvent::Exited(None));
            }
            TerminalEvent::ChildExit(code) => {
                self.exited = Some(Some(code));
                githunk_logger::app_log::info(
                    "terminal",
                    "child-exit",
                    format!("code={code} {}", self.working_dir.display()),
                );
                cx.emit(TerminalViewEvent::Exited(Some(code)));
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drain_test_events(&mut self, cx: &mut Context<Self>) {
        let mut events = Vec::new();
        if let Some(rx) = &self.test_event_rx {
            while let Ok(event) = rx.try_recv() {
                events.push(event);
            }
        }
        let had_events = !events.is_empty();
        for event in events {
            self.apply_event(event, cx);
        }
        if had_events {
            if self.visible {
                cx.notify();
            } else {
                self.dirty_while_hidden = true;
            }
        }
    }

    #[cfg_attr(any(test, feature = "test-support"), allow(unused_variables))]
    fn start_session(&mut self, cx: &mut Context<Self>) {
        match TerminalSession::spawn(&self.working_dir) {
            Ok((session, rx)) => {
                if let (Some(cell_size), (cols, rows)) = (self.last_cell_size, self.last_grid_size)
                    && cols >= MIN_COLUMNS
                    && rows >= MIN_ROWS
                {
                    session.resize(cols, rows, cell_size);
                }
                self.session = Some(session);
                self.spawn_error = None;
                self.exited = None;
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.test_event_rx = Some(rx);
                }
                #[cfg(not(any(test, feature = "test-support")))]
                {
                    let mut rx = rx;
                    self._event_task = Some(cx.spawn(async move |this, cx| {
                        let mut last_flush: Option<Instant> = None;
                        while let Some(first) = rx.next().await {
                            let delay = next_terminal_flush_delay(last_flush, Instant::now());
                            if !delay.is_zero() {
                                cx.background_executor().timer(delay).await;
                            }
                            let mut batch = vec![first];
                            while let Ok(next) = rx.try_recv() {
                                batch.push(next);
                            }
                            let updated = this
                                .update(cx, |view, cx| {
                                    for event in batch {
                                        view.apply_event(event, cx);
                                    }
                                    if view.visible {
                                        cx.notify();
                                    } else {
                                        view.dirty_while_hidden = true;
                                    }
                                })
                                .is_ok();
                            if !updated {
                                break;
                            }
                            last_flush = Some(Instant::now());
                        }
                    }));
                }
            }
            Err(error) => {
                self.session = None;
                self.spawn_error = Some(error.to_string());
                githunk_logger::app_log::error(
                    "terminal",
                    "spawn-failed",
                    format!("{}: {error}", self.working_dir.display()),
                );
            }
        }
    }

    fn term_point_from_position(&self, position: Point<Pixels>) -> Option<(TermPoint, Side)> {
        let bounds = self.last_bounds?;
        let cell_size = self.last_cell_size?;
        let session = self.session.as_ref()?;
        let cell_w = f32::from(cell_size.width).max(1.0);
        let cell_h = f32::from(cell_size.height).max(1.0);
        let rel_x =
            (f32::from(position.x) - f32::from(bounds.left()) - TERMINAL_PADDING_X).max(0.0);
        let rel_y = (f32::from(position.y) - f32::from(bounds.top()) - TERMINAL_PADDING_Y).max(0.0);
        let term = session.term.lock();
        let cols = term.columns().max(1);
        let rows = term.screen_lines().max(1);
        let col = (rel_x / cell_w).floor().clamp(0.0, (cols - 1) as f32) as usize;
        let line = (rel_y / cell_h).floor().clamp(0.0, (rows - 1) as f32) as usize;
        let side = if rel_x - col as f32 * cell_w < cell_w * 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        let point = viewport_to_point(
            term.grid().display_offset(),
            TermPoint::new(line, Column(col)),
        );
        Some((point, side))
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

        let is_copy = (cfg!(target_os = "macos")
            && modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && key == "c")
            || (!cfg!(target_os = "macos")
                && modifiers.control
                && modifiers.shift
                && !modifiers.alt
                && !modifiers.platform
                && key == "c");
        if is_copy && self.copy_selection(cx) {
            cx.stop_propagation();
            return;
        }

        let is_paste = (cfg!(target_os = "macos")
            && modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && key == "v")
            || (!cfg!(target_os = "macos")
                && modifiers.control
                && modifiers.shift
                && !modifiers.alt
                && !modifiers.platform
                && key == "v");
        if is_paste {
            self.paste_clipboard(cx);
            cx.stop_propagation();
            return;
        }

        if cfg!(target_os = "macos")
            && modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && key == "k"
        {
            self.clear(cx);
            cx.stop_propagation();
            return;
        }

        let Some(mode) = self
            .session
            .as_ref()
            .map(|session| *session.term.lock().mode())
        else {
            return;
        };
        if let Some(bytes) = encode_terminal_keystroke(&event.keystroke, mode) {
            self.write_bytes(bytes);
            self.scroll_to_bottom();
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
        let Some((point, side)) = self.term_point_from_position(event.position) else {
            return;
        };
        let ty = match event.click_count {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.selection = Some(Selection::new(ty, point, side));
        }
        self.selecting = true;
        cx.notify();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selecting || event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some((point, side)) = self.term_point_from_position(event.position) else {
            return;
        };
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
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
        if self.selecting {
            self.selecting = false;
            cx.notify();
        }
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let line_height = self
            .last_cell_size
            .map(|cell| f32::from(cell.height).max(1.0))
            .unwrap_or(18.0);
        let delta_y = f32::from(event.delta.pixel_delta(px(line_height)).y);
        let lines = (delta_y / line_height).round() as i32;
        if lines == 0 {
            return;
        }
        session.term.lock().scroll_display(Scroll::Delta(lines));
        cx.stop_propagation();
        cx.notify();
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
/// When `range` is `None`, replaces the entire buffer (standard IME full-buffer update).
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
            self.write_bytes(committed.into_bytes());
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
        let (col, row) = self
            .session
            .as_ref()
            .map(|session| {
                let term = session.term.lock();
                let content = term.renderable_content();
                let max_row = term.screen_lines().saturating_sub(1);
                let row = ((content.cursor.point.line.0 + content.display_offset as i32).max(0)
                    as usize)
                    .min(max_row);
                (content.cursor.point.column.0, row)
            })
            .unwrap_or((0, 0));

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
        let banner = if let Some(error) = &self.spawn_error {
            Some(rust_i18n::t!("terminal.spawn_failed", error = error).to_string())
        } else {
            self.exited.map(|code| match code {
                Some(code) => rust_i18n::t!("terminal.exited", code = code).to_string(),
                None => rust_i18n::t!("terminal.exited_unknown").to_string(),
            })
        };
        let restart_label = rust_i18n::t!("terminal.restart").to_string();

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
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .child(TerminalElement {
                view: cx.entity(),
                focus_handle,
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
mod tests;

#[cfg(test)]
mod i18n_tests {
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
}
