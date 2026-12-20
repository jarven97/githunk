mod element;
mod keymap;
pub mod plugin;
mod session;

pub use plugin::{
    TerminalFontSizeSetting, TerminalNewSessionCommand, TerminalPlugin, TerminalToggleCommand,
};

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
use alacritty_terminal::index::{Column, Line, Point as TermPoint, Side};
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
    Keystroke, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Point, Render, Rgba, ScrollEvent, SharedString, Size,
    StrikethroughStyle, Style, Styled as _, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, div, fill, point, px, quad, size,
};

const DEFAULT_COLUMNS: usize = 80;
const DEFAULT_ROWS: usize = 24;
const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
const TERMINAL_FRAME_PACE: Duration = Duration::from_millis(16);
const DRAG_AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(40);
const MIN_COLUMNS: u16 = 20;
const MIN_ROWS: u16 = 2;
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
    selection_anchor: Option<(TermPoint, Side)>,
    last_drag_position: Option<Point<Pixels>>,
    drag_scroll_task: Option<Task<()>>,
    scrollbar_drag: Option<f32>,
    scrollbar_hovered: bool,
    scroll_accumulator: f32,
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
            selection_anchor: None,
            last_drag_position: None,
            drag_scroll_task: None,
            scrollbar_drag: None,
            scrollbar_hovered: false,
            scroll_accumulator: 0.0,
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
        self.stop_selection_drag();
        self.scrollbar_drag = None;
        self.scroll_accumulator = 0.0;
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
        self.stop_selection_drag();
        self.scrollbar_drag = None;
        self.scroll_accumulator = 0.0;
        githunk_logger::app_log::info("terminal", "clear", self.working_dir.display().to_string());
        cx.notify();
    }

    pub fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write_bytes(bytes);
        }
    }

    pub fn has_selection(&self) -> bool {
        self.session
            .as_ref()
            .and_then(|session| session.term.lock().selection_to_string())
            .is_some_and(|text| !text.is_empty())
    }

    pub fn is_scrolled_back(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.term.lock().grid().display_offset() > 0)
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        let history_size = term.grid().history_size();
        let screen_lines = term.screen_lines();
        let cols = term.columns();
        if screen_lines == 0 || cols == 0 {
            return false;
        }
        let start = TermPoint::new(Line(-(history_size as i32)), Column(0));
        let end = TermPoint::new(Line((screen_lines - 1) as i32), Column(cols - 1));
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
        drop(term);
        cx.notify();
        true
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

    fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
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
        let bytes = Self::paste_bytes(text, bracketed);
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
                const MAX_OSC52_CLIPBOARD_BYTES: usize = 1_048_576;
                if text.len() <= MAX_OSC52_CLIPBOARD_BYTES {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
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

    fn current_scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        let bounds = self.last_bounds?;
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        compute_scrollbar_geometry(
            bounds,
            term.grid().history_size(),
            term.screen_lines(),
            term.grid().display_offset(),
        )
    }

    fn scroll_to_display_offset(&self, target_offset: usize) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        let history_size = term.grid().history_size();
        let clamped = target_offset.min(history_size);
        let current = term.grid().display_offset();
        if clamped == current {
            return false;
        }
        let delta = clamped as i32 - current as i32;
        term.scroll_display(Scroll::Delta(delta));
        true
    }

    fn update_selection_at(&mut self, position: Point<Pixels>) -> bool {
        let Some((point, side)) = self.term_point_from_position(position) else {
            return false;
        };
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        if let Some(selection) = &mut term.selection {
            selection.update(point, side);
            return true;
        }
        if let Some((anchor_point, anchor_side)) = self.selection_anchor
            && (anchor_point != point || anchor_side != side)
        {
            let mut selection = Selection::new(SelectionType::Simple, anchor_point, anchor_side);
            selection.update(point, side);
            term.selection = Some(selection);
            return true;
        }
        false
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
        let scrolled = if let Some(session) = &self.session {
            let mut term = session.term.lock();
            let before = term.grid().display_offset();
            term.scroll_display(Scroll::Delta(delta));
            term.grid().display_offset() != before
        } else {
            false
        };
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
        self.selection_anchor = None;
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

        let is_select_all = (cfg!(target_os = "macos")
            && modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && key == "a")
            || (!cfg!(target_os = "macos")
                && modifiers.control
                && modifiers.shift
                && !modifiers.alt
                && !modifiers.platform
                && key == "a");
        if is_select_all && self.select_all(cx) {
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

        if !mode.contains(TermMode::ALT_SCREEN) {
            let scroll_cmd =
                if modifiers.shift && !modifiers.control && !modifiers.alt && !modifiers.platform {
                    match key {
                        "pageup" => Some(Scroll::PageUp),
                        "pagedown" => Some(Scroll::PageDown),
                        "home" => Some(Scroll::Top),
                        "end" => Some(Scroll::Bottom),
                        _ => None,
                    }
                } else if cfg!(target_os = "macos")
                    && modifiers.platform
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.shift
                {
                    match key {
                        "home" => Some(Scroll::Top),
                        "end" => Some(Scroll::Bottom),
                        _ => None,
                    }
                } else {
                    None
                };
            if let Some(scroll) = scroll_cmd {
                if let Some(session) = &self.session {
                    session.term.lock().scroll_display(scroll);
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }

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
        let Some((point, side)) = self.term_point_from_position(event.position) else {
            return;
        };
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            match event.click_count {
                2 => {
                    term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
                    self.selection_anchor = None;
                }
                3 => {
                    term.selection = Some(Selection::new(SelectionType::Lines, point, side));
                    self.selection_anchor = None;
                }
                _ => {
                    term.selection = None;
                    self.selection_anchor = Some((point, side));
                }
            }
        }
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
        let Some(session) = &self.session else {
            return;
        };
        let line_height = self
            .last_cell_size
            .map(|cell| f32::from(cell.height).max(1.0))
            .unwrap_or(18.0);
        let delta_y = f32::from(event.delta.pixel_delta(px(line_height)).y);
        let lines = accumulate_scroll_lines(&mut self.scroll_accumulator, delta_y, line_height);
        if lines == 0 {
            return;
        }
        let mode = *session.term.lock().mode();
        if let Some(bytes) = alternate_screen_scroll_bytes(lines, mode) {
            self.write_bytes(bytes);
        } else {
            session.term.lock().scroll_display(Scroll::Delta(lines));
        }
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
