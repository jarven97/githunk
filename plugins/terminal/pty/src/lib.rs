//! Native OS PTY terminal backend plugin (`githunk-plugin-terminal-pty`).
//!
//! Wraps `alacritty_terminal` to back `githunk-terminal`'s shared GPUI
//! `TerminalView` / `TerminalElement` UI on Desktop targets and self-registers
//! [`TerminalBackendKey`] during `on_mount`.

mod keymap;
mod session;

use std::borrow::Cow;
#[cfg(not(any(test, feature = "test-support")))]
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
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
use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::{
    ActivationPolicy, PluginError, PluginManifest, PluginRegistrar, WorkbenchPlugin,
};
use githunk_terminal::{
    DEFAULT_COLUMNS, DEFAULT_ROWS, MIN_COLUMNS, MIN_ROWS, RenderedCell, RenderedCursor,
    TerminalBackend, TerminalBackendFactory, TerminalBackendKey, TerminalCursorShape,
    TerminalPidInspector, TerminalRenderSnapshot, TerminalScrollCommand, TerminalSelectionMode,
    TerminalView, TerminalViewEvent, encode_paste_bytes, format_exited_banner,
    format_spawn_failed_banner,
};
use gpui_kit::component::ThemeColor;
#[cfg(not(any(test, feature = "test-support")))]
use gpui_kit::Task;
use gpui_kit::{App, ClipboardItem, Context, Hsla, Keystroke, Pixels, Rgba, Size};

use keymap::*;
use session::*;

const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
const TERMINAL_FRAME_PACE: Duration = Duration::from_millis(16);

#[cfg_attr(any(test, feature = "test-support"), allow(dead_code))]
fn next_terminal_flush_delay(last_flush: Option<Instant>, now: Instant) -> Duration {
    let Some(last_flush) = last_flush else {
        return Duration::ZERO;
    };
    TERMINAL_FRAME_PACE.saturating_sub(now.saturating_duration_since(last_flush))
}

/// Native OS PTY [`TerminalBackend`] powered by `alacritty_terminal`.
pub struct PtyTerminalBackend {
    working_dir: PathBuf,
    shell_name: String,
    session: Option<TerminalSession>,
    spawn_error: Option<String>,
    exited: Option<Option<i32>>,
    title: Option<String>,
    last_cell_size: Option<Size<Pixels>>,
    last_grid_size: (u16, u16),
    selection_anchor: Option<(TermPoint, Side)>,
    #[cfg(not(any(test, feature = "test-support")))]
    pending_events: Rc<RefCell<Vec<TerminalEvent>>>,
    #[cfg(not(any(test, feature = "test-support")))]
    _event_task: Option<Task<()>>,
    #[cfg(any(test, feature = "test-support"))]
    test_event_rx: Option<EventReceiver>,
}

impl PtyTerminalBackend {
    pub fn new(working_dir: PathBuf, cx: &mut Context<TerminalView>) -> Self {
        let mut backend = Self {
            working_dir,
            shell_name: default_shell_name(),
            session: None,
            spawn_error: None,
            exited: None,
            title: None,
            last_cell_size: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            selection_anchor: None,
            #[cfg(not(any(test, feature = "test-support")))]
            pending_events: Rc::new(RefCell::new(Vec::new())),
            #[cfg(not(any(test, feature = "test-support")))]
            _event_task: None,
            #[cfg(any(test, feature = "test-support"))]
            test_event_rx: None,
        };
        backend.start_session(cx);
        backend
    }

    #[cfg_attr(any(test, feature = "test-support"), allow(unused_variables))]
    fn start_session(&mut self, cx: &mut Context<TerminalView>) {
        self.session = None;
        #[cfg(not(any(test, feature = "test-support")))]
        {
            self._event_task = None;
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.test_event_rx = None;
        }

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
                    let pending = Rc::clone(&self.pending_events);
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
                            pending.borrow_mut().extend(batch);
                            let updated = this
                                .update(cx, |view, cx| {
                                    view.backend_mut().drain_events(cx);
                                    view.notify_backend_dirty(cx);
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

    fn apply_event(&mut self, event: TerminalEvent, cx: &mut Context<TerminalView>) -> Option<TerminalViewEvent> {
        match event {
            TerminalEvent::Wakeup => None,
            TerminalEvent::Title(title) => {
                let trimmed = title.trim();
                self.title = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                None
            }
            TerminalEvent::ResetTitle => {
                self.title = None;
                None
            }
            TerminalEvent::PtyWrite(text) => {
                self.write_bytes(text.into_bytes());
                None
            }
            TerminalEvent::ClipboardStore(text) => {
                const MAX_OSC52_CLIPBOARD_BYTES: usize = 1_048_576;
                if text.len() <= MAX_OSC52_CLIPBOARD_BYTES {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                None
            }
            TerminalEvent::Bell => Some(TerminalViewEvent::Bell),
            TerminalEvent::Exit => {
                self.exited.get_or_insert(None);
                githunk_logger::app_log::info(
                    "terminal",
                    "exit",
                    self.working_dir.display().to_string(),
                );
                Some(TerminalViewEvent::Exited(None))
            }
            TerminalEvent::ChildExit(code) => {
                self.exited = Some(Some(code));
                githunk_logger::app_log::info(
                    "terminal",
                    "child-exit",
                    format!("code={code} {}", self.working_dir.display()),
                );
                Some(TerminalViewEvent::Exited(Some(code)))
            }
        }
    }

    fn term_point_from_viewport(
        &self,
        viewport_row: usize,
        col: usize,
        right_half: bool,
    ) -> Option<(TermPoint, Side)> {
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        let cols = term.columns().max(1);
        let rows = term.screen_lines().max(1);
        let col = col.min(cols - 1);
        let line = viewport_row.min(rows - 1);
        let side = if right_half { Side::Right } else { Side::Left };
        let point = viewport_to_point(
            term.grid().display_offset(),
            TermPoint::new(line, Column(col)),
        );
        Some((point, side))
    }
}

impl TerminalBackend for PtyTerminalBackend {
    fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    fn shell_name(&self) -> &str {
        &self.shell_name
    }

    fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn status_banner(&self) -> Option<String> {
        if let Some(error) = &self.spawn_error {
            Some(format_spawn_failed_banner(error))
        } else {
            self.exited.map(format_exited_banner)
        }
    }

    fn shell_pid(&self) -> Option<u32> {
        self.session.as_ref().and_then(|session| session.shell_pid)
    }

    fn running_child_commands(&self) -> Vec<String> {
        self.session
            .as_ref()
            .map_or_else(Vec::new, TerminalSession::running_child_commands)
    }

    fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        self.last_cell_size = Some(cell_size);
        if self.last_grid_size != (cols, rows) {
            self.last_grid_size = (cols, rows);
            if let Some(session) = &self.session {
                session.resize(cols, rows, cell_size);
            }
        }
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        let content = term.renderable_content();
        let screen_lines = term.screen_lines();
        let screen_cols = term.columns();
        let history_size = term.grid().history_size();
        let default_cell = RenderedCell {
            c: ' ',
            fg: colors.foreground,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
            strikeout: false,
            wide: false,
            spacer: false,
        };
        let mut grid_rows = vec![vec![default_cell; screen_cols]; screen_lines];

        for indexed in content.display_iter {
            let row = indexed.point.line.0 + content.display_offset as i32;
            let col = indexed.point.column.0;
            if row < 0 || row as usize >= screen_lines || col >= screen_cols {
                continue;
            }
            let flags = indexed.cell.flags;
            let selected = content.selection.is_some_and(|selection| {
                selection.contains_cell(&indexed, content.cursor.point, content.cursor.shape)
            });
            let mut fg = ansi_color_to_hsla(
                indexed.cell.fg,
                content.colors,
                colors,
                flags.contains(Flags::BOLD),
                flags.contains(Flags::DIM),
            );
            let mut bg = match indexed.cell.bg {
                Color::Named(NamedColor::Background) => None,
                other => Some(ansi_color_to_hsla(
                    other,
                    content.colors,
                    colors,
                    false,
                    false,
                )),
            };
            if flags.contains(Flags::INVERSE) {
                let prev_fg = fg;
                fg = bg.unwrap_or(colors.background);
                bg = Some(prev_fg);
            }
            if selected {
                bg = Some(colors.primary.opacity(0.28));
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg.unwrap_or(colors.background);
            }
            grid_rows[row as usize][col] = RenderedCell {
                c: indexed.cell.c,
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikeout: flags.contains(Flags::STRIKEOUT),
                wide: flags.contains(Flags::WIDE_CHAR),
                spacer: flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
            };
        }

        let cursor_shape = match content.cursor.shape {
            CursorShape::Block => TerminalCursorShape::Block,
            CursorShape::Underline => TerminalCursorShape::Underline,
            CursorShape::Beam => TerminalCursorShape::Beam,
            CursorShape::HollowBlock => TerminalCursorShape::HollowBlock,
            CursorShape::Hidden => TerminalCursorShape::Hidden,
        };
        let cursor = Some(RenderedCursor {
            row: content.cursor.point.line.0 + content.display_offset as i32,
            col: content.cursor.point.column.0,
            shape: cursor_shape,
        });

        Some(TerminalRenderSnapshot {
            screen_lines,
            screen_cols,
            history_size,
            grid_rows,
            cursor,
            display_offset: content.display_offset,
        })
    }

    fn cursor_viewport_position(&self) -> (usize, usize) {
        self.session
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
            .unwrap_or((0, 0))
    }

    fn history_size(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().history_size())
    }

    fn screen_lines(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().screen_lines())
    }

    fn screen_cols(&self) -> usize {
        self.session.as_ref().map_or(0, |s| s.term.lock().columns())
    }

    fn display_offset(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().display_offset())
    }

    fn scroll(&mut self, cmd: TerminalScrollCommand) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        let before = term.grid().display_offset();
        match cmd {
            TerminalScrollCommand::Delta(delta) => term.scroll_display(Scroll::Delta(delta)),
            TerminalScrollCommand::PageUp => term.scroll_display(Scroll::PageUp),
            TerminalScrollCommand::PageDown => term.scroll_display(Scroll::PageDown),
            TerminalScrollCommand::Top => term.scroll_display(Scroll::Top),
            TerminalScrollCommand::Bottom => term.scroll_display(Scroll::Bottom),
            TerminalScrollCommand::Offset(target) => {
                let history_size = term.grid().history_size();
                let clamped = target.min(history_size);
                if clamped != before {
                    let delta = clamped as i32 - before as i32;
                    term.scroll_display(Scroll::Delta(delta));
                }
            }
        }
        term.grid().display_offset() != before
    }

    fn handle_scroll_wheel(&mut self, lines: i32) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mode = *session.term.lock().mode();
        if let Some(bytes) = alternate_screen_scroll_bytes(lines, mode) {
            self.write_bytes(bytes);
            true
        } else {
            session.term.lock().scroll_display(Scroll::Delta(lines));
            true
        }
    }

    fn has_selection(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.term.lock().selection.is_some())
    }

    fn clear_selection(&mut self) {
        self.selection_anchor = None;
        if let Some(session) = &self.session {
            session.term.lock().selection = None;
        }
    }

    fn start_selection(
        &mut self,
        viewport_row: usize,
        col: usize,
        right_half: bool,
        mode: TerminalSelectionMode,
    ) {
        let Some((point, side)) = self.term_point_from_viewport(viewport_row, col, right_half)
        else {
            return;
        };
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            match mode {
                TerminalSelectionMode::Word => {
                    term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
                    self.selection_anchor = None;
                }
                TerminalSelectionMode::Line => {
                    term.selection = Some(Selection::new(SelectionType::Lines, point, side));
                    self.selection_anchor = None;
                }
                TerminalSelectionMode::Simple => {
                    term.selection = None;
                    self.selection_anchor = Some((point, side));
                }
            }
        }
    }

    fn update_selection(&mut self, viewport_row: usize, col: usize, right_half: bool) -> bool {
        let Some((point, side)) = self.term_point_from_viewport(viewport_row, col, right_half)
        else {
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

    fn select_all(&mut self) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        let top_line = -(term.grid().history_size() as i32);
        let bottom_line = term.screen_lines().saturating_sub(1) as i32;
        let last_col = term.columns().saturating_sub(1);
        let mut selection = Selection::new(
            SelectionType::Simple,
            TermPoint::new(Line(top_line), Column(0)),
            Side::Left,
        );
        selection.update(
            TermPoint::new(Line(bottom_line), Column(last_col)),
            Side::Right,
        );
        term.selection = Some(selection);
        true
    }

    fn selected_text(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        session.term.lock().selection_to_string()
    }

    fn handle_key_down(&mut self, keystroke: &Keystroke, _cx: &mut Context<TerminalView>) -> bool {
        let Some(mode) = self
            .session
            .as_ref()
            .map(|session| *session.term.lock().mode())
        else {
            return false;
        };
        let modifiers = keystroke.modifiers;
        let key = keystroke.key.as_str();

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
                return true;
            }
        }

        if let Some(bytes) = encode_terminal_keystroke(keystroke, mode) {
            self.write_bytes(bytes);
            if let Some(session) = &self.session {
                session.term.lock().scroll_display(Scroll::Bottom);
            }
            return true;
        }
        false
    }

    fn commit_text(&mut self, text: &str, _cx: &mut Context<TerminalView>) {
        self.write_bytes(text.as_bytes().to_vec());
    }

    fn paste_text(&mut self, text: &str, _cx: &mut Context<TerminalView>) {
        let bracketed = self.session.as_ref().is_some_and(|session| {
            session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE)
        });
        let bytes = encode_paste_bytes(text, bracketed);
        self.write_bytes(bytes);
    }

    fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write_bytes(bytes);
        }
    }

    fn clear(&mut self, _cx: &mut Context<TerminalView>) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.clear_screen(ClearMode::Saved);
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write_bytes(vec![0x0C]);
    }

    fn restart(&mut self, cx: &mut Context<TerminalView>) {
        self.title = None;
        self.exited = None;
        self.spawn_error = None;
        self.selection_anchor = None;
        self.start_session(cx);
    }

    fn drain_events(&mut self, cx: &mut Context<TerminalView>) {
        #[cfg(any(test, feature = "test-support"))]
        let events: Vec<TerminalEvent> = {
            let mut events = Vec::new();
            if let Some(rx) = &self.test_event_rx {
                while let Ok(event) = rx.try_recv() {
                    events.push(event);
                }
            }
            events
        };
        #[cfg(not(any(test, feature = "test-support")))]
        let events: Vec<TerminalEvent> = self.pending_events.borrow_mut().drain(..).collect();

        for event in events {
            if let Some(view_event) = self.apply_event(event, cx) {
                cx.emit(view_event);
            }
        }
    }

    fn screen_text(&self) -> String {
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
}

/// [`TerminalBackendFactory`] producing [`PtyTerminalBackend`] instances.
#[derive(Default)]
pub struct PtyTerminalFactory;

impl TerminalBackendFactory for PtyTerminalFactory {
    fn create(
        &self,
        working_dir: PathBuf,
        _executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<TerminalView>,
    ) -> Box<dyn TerminalBackend> {
        Box::new(PtyTerminalBackend::new(working_dir, cx))
    }

    fn pid_inspector(&self) -> TerminalPidInspector {
        Arc::new(running_child_commands_for_pids)
    }
}

/// Built-in Desktop [`WorkbenchPlugin`] that self-registers [`PtyTerminalFactory`]
/// under [`TerminalBackendKey`] in `ServiceRegistry`.
#[derive(Default)]
pub struct PtyTerminalPlugin;

impl PtyTerminalPlugin {
    pub const ID: &'static str = "githunk.terminal.pty";

    pub fn new() -> Self {
        Self
    }
}

impl WorkbenchPlugin for PtyTerminalPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Native PTY Terminal Backend".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Native PTY Terminal Backend",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.provide_service::<TerminalBackendKey>(Rc::new(PtyTerminalFactory));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
