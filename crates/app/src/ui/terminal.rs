use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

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
#[cfg(not(test))]
use futures::StreamExt as _;
#[cfg(not(test))]
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
#[cfg(not(test))]
use gpui_kit::Task;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, ThemeColor};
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
const MIN_COLUMNS: u16 = 20;
const MIN_ROWS: u16 = 2;
const TERMINAL_PADDING_X: f32 = 8.0;
const TERMINAL_PADDING_Y: f32 = 4.0;
const LINE_HEIGHT_RATIO: f32 = 1.35;

#[derive(Clone, Copy, Debug)]
struct GridDimensions {
    columns: usize,
    screen_lines: usize,
}

impl Dimensions for GridDimensions {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

#[derive(Clone, Debug)]
enum TerminalEvent {
    Wakeup,
    Title(String),
    ResetTitle,
    PtyWrite(String),
    ClipboardStore(String),
    Exit,
    ChildExit(i32),
}

#[cfg(not(test))]
type EventSender = UnboundedSender<TerminalEvent>;
#[cfg(not(test))]
type EventReceiver = UnboundedReceiver<TerminalEvent>;

#[cfg(test)]
type EventSender = std::sync::mpsc::Sender<TerminalEvent>;
#[cfg(test)]
type EventReceiver = std::sync::mpsc::Receiver<TerminalEvent>;

#[derive(Clone)]
struct TerminalEventProxy {
    tx: EventSender,
}

impl EventListener for TerminalEventProxy {
    fn send_event(&self, event: AlacEvent) {
        let mapped = match event {
            AlacEvent::Wakeup => TerminalEvent::Wakeup,
            AlacEvent::Title(title) => TerminalEvent::Title(title),
            AlacEvent::ResetTitle => TerminalEvent::ResetTitle,
            AlacEvent::PtyWrite(text) => TerminalEvent::PtyWrite(text),
            AlacEvent::ClipboardStore(_, text) => TerminalEvent::ClipboardStore(text),
            AlacEvent::Exit => TerminalEvent::Exit,
            AlacEvent::ChildExit(code) => TerminalEvent::ChildExit(code),
            AlacEvent::Bell
            | AlacEvent::MouseCursorDirty
            | AlacEvent::ClipboardLoad(_, _)
            | AlacEvent::ColorRequest(_, _)
            | AlacEvent::TextAreaSizeRequest(_)
            | AlacEvent::CursorBlinkingChange => return,
        };
        #[cfg(not(test))]
        let _ = self.tx.unbounded_send(mapped);
        #[cfg(test)]
        let _ = self.tx.send(mapped);
    }
}

struct TerminalSession {
    term: Arc<FairMutex<Term<TerminalEventProxy>>>,
    tx: EventLoopSender,
    io_thread: Option<JoinHandle<(EventLoop<tty::Pty, TerminalEventProxy>, EventLoopState)>>,
}

impl TerminalSession {
    fn spawn(working_dir: &Path) -> std::io::Result<(Self, EventReceiver)> {
        let started = Instant::now();
        #[cfg(not(test))]
        let (event_tx, event_rx) = unbounded();
        #[cfg(test)]
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let proxy = TerminalEventProxy { tx: event_tx };
        let dimensions = GridDimensions {
            columns: DEFAULT_COLUMNS,
            screen_lines: DEFAULT_ROWS,
        };
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &dimensions,
            proxy.clone(),
        )));

        let options = pty_options(working_dir);
        let window_size = WindowSize {
            num_lines: DEFAULT_ROWS as u16,
            num_cols: DEFAULT_COLUMNS as u16,
            cell_width: 8,
            cell_height: 16,
        };
        let pty = tty::new(&options, window_size, 0)?;
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let tx = event_loop.channel();
        let io_thread = Some(event_loop.spawn());

        crate::app_log::timed(
            "terminal",
            "spawn",
            working_dir.display().to_string(),
            started,
        );
        Ok((
            Self {
                term,
                tx,
                io_thread,
            },
            event_rx,
        ))
    }

    fn write_bytes(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    fn resize(&self, cols: u16, rows: u16, cell_size: Size<Pixels>) {
        let window_size = WindowSize {
            num_lines: rows,
            num_cols: cols,
            cell_width: (f32::from(cell_size.width).round().max(1.0)) as u16,
            cell_height: (f32::from(cell_size.height).round().max(1.0)) as u16,
        };
        let _ = self.tx.send(Msg::Resize(window_size));
        self.term.lock().resize(GridDimensions {
            columns: usize::from(cols),
            screen_lines: usize::from(rows),
        });
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(handle) = self.io_thread.take() {
            drop(handle);
        }
    }
}

fn default_shell() -> Option<Shell> {
    #[cfg(target_os = "windows")]
    {
        None
    }
    #[cfg(all(test, not(target_os = "windows")))]
    {
        Some(Shell::new("/bin/sh".to_owned(), Vec::new()))
    }
    #[cfg(all(not(test), not(target_os = "windows")))]
    {
        let program = std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.trim().is_empty())
            .or_else(|| {
                if Path::new("/bin/zsh").exists() {
                    Some("/bin/zsh".to_owned())
                } else {
                    Some("/bin/sh".to_owned())
                }
            })?;
        Some(Shell::new(program, vec!["-l".to_owned()]))
    }
}

fn pty_options(working_dir: &Path) -> PtyOptions {
    let mut env = HashMap::new();
    env.insert("TERM".to_owned(), "xterm-256color".to_owned());
    env.insert("COLORTERM".to_owned(), "truecolor".to_owned());
    env.insert(
        "LANG".to_owned(),
        std::env::var("LANG")
            .ok()
            .filter(|lang| !lang.trim().is_empty())
            .unwrap_or_else(|| "en_US.UTF-8".to_owned()),
    );
    let working_directory = working_dir
        .is_dir()
        .then(|| working_dir.to_path_buf())
        .or_else(|| {
            working_dir
                .parent()
                .filter(|parent| parent.is_dir())
                .map(Path::to_path_buf)
        });
    #[allow(clippy::needless_update)]
    PtyOptions {
        shell: default_shell(),
        working_directory,
        drain_on_exit: true,
        env,
        ..Default::default()
    }
}

pub(crate) struct TerminalView {
    working_dir: PathBuf,
    session: Option<TerminalSession>,
    spawn_error: Option<String>,
    exited: Option<Option<i32>>,
    title: Option<String>,
    focus_handle: FocusHandle,
    marked_text: Option<String>,
    last_cell_size: Option<Size<Pixels>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_grid_size: (u16, u16),
    selecting: bool,
    #[cfg(not(test))]
    _event_task: Option<Task<()>>,
    #[cfg(test)]
    test_event_rx: Option<EventReceiver>,
}

impl TerminalView {
    pub(crate) fn new(working_dir: PathBuf, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            working_dir,
            session: None,
            spawn_error: None,
            exited: None,
            title: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            marked_text: None,
            last_cell_size: None,
            last_bounds: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            selecting: false,
            #[cfg(not(test))]
            _event_task: None,
            #[cfg(test)]
            test_event_rx: None,
        };
        view.start_session(cx);
        view
    }

    pub(crate) fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
        self.session = None;
        self.spawn_error = None;
        self.exited = None;
        self.marked_text = None;
        self.selecting = false;
        crate::app_log::info(
            "terminal",
            "restart",
            self.working_dir.display().to_string(),
        );
        self.start_session(cx);
        cx.notify();
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.clear_screen(ClearMode::All);
            term.clear_screen(ClearMode::Saved);
            term.grid_mut().clear_history();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        crate::app_log::info("terminal", "clear", self.working_dir.display().to_string());
        cx.notify();
    }

    pub(crate) fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write_bytes(bytes);
        }
    }

    pub(crate) fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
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

    pub(crate) fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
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
                self.title = Some(title);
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
            TerminalEvent::Exit => {
                self.exited.get_or_insert(None);
                crate::app_log::info("terminal", "exit", self.working_dir.display().to_string());
            }
            TerminalEvent::ChildExit(code) => {
                self.exited = Some(Some(code));
                crate::app_log::info(
                    "terminal",
                    "child-exit",
                    format!("code={code} {}", self.working_dir.display()),
                );
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn drain_test_events(&mut self, cx: &mut Context<Self>) {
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
            cx.notify();
        }
    }

    #[cfg_attr(test, allow(unused_variables))]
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
                #[cfg(test)]
                {
                    self.test_event_rx = Some(rx);
                }
                #[cfg(not(test))]
                {
                    let mut rx = rx;
                    self._event_task = Some(cx.spawn(async move |this, cx| {
                        while let Some(first) = rx.next().await {
                            let mut batch = vec![first];
                            while let Ok(next) = rx.try_recv() {
                                batch.push(next);
                            }
                            let updated = this
                                .update(cx, |view, cx| {
                                    for event in batch {
                                        view.apply_event(event, cx);
                                    }
                                    cx.notify();
                                })
                                .is_ok();
                            if !updated {
                                break;
                            }
                        }
                    }));
                }
            }
            Err(error) => {
                self.session = None;
                self.spawn_error = Some(error.to_string());
                crate::app_log::error(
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
        let slice_utf16: Vec<u16> = text.encode_utf16().skip(start).take(end - start).collect();
        Some(String::from_utf16_lossy(&slice_utf16))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self
            .marked_text
            .as_deref()
            .map_or(0, |text| text.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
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
        if self.marked_text.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<std::ops::Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        if !text.is_empty() {
            self.write_bytes(text.as_bytes().to_vec());
            self.scroll_to_bottom();
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<std::ops::Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<std::ops::Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = if new_text.is_empty() {
            None
        } else {
            Some(new_text.to_owned())
        };
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let cell_size = self.last_cell_size?;
        let (col, row) = self
            .session
            .as_ref()
            .map(|session| {
                let term = session.term.lock();
                let content = term.renderable_content();
                let row =
                    (content.cursor.point.line.0 + content.display_offset as i32).max(0) as usize;
                (content.cursor.point.column.0, row)
            })
            .unwrap_or((0, 0));
        let origin = point(
            element_bounds.left() + px(TERMINAL_PADDING_X) + cell_size.width * col as f32,
            element_bounds.top() + px(TERMINAL_PADDING_Y) + cell_size.height * row as f32,
        );
        Some(Bounds::new(origin, cell_size))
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
            Some(crate::t!("terminal.spawn_failed", error = error).to_string())
        } else {
            self.exited.map(|code| match code {
                Some(code) => crate::t!("terminal.exited", code = code).to_string(),
                None => crate::t!("terminal.exited_unknown").to_string(),
            })
        };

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
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(div().min_w_0().truncate().child(message))
                        .child(
                            div()
                                .debug_selector(|| "terminal-restart-inline".into())
                                .child(
                                    Button::new("terminal-restart-inline")
                                        .icon(Icon::new(AssetIconName::RefreshCw).size_3())
                                        .label(crate::t!("terminal.restart").to_string())
                                        .xsmall()
                                        .secondary()
                                        .on_click(cx.listener(|view, _, _, cx| view.restart(cx))),
                                ),
                        ),
                )
            })
    }
}

struct TerminalElement {
    view: Entity<TerminalView>,
    focus_handle: FocusHandle,
}

struct BgQuad {
    bounds: Bounds<Pixels>,
    color: Hsla,
}

struct CursorPaint {
    bounds: Bounds<Pixels>,
    color: Hsla,
    shape: CursorShape,
    focused: bool,
}

struct TextChunkPaint {
    origin: Point<Pixels>,
    shaped: gpui_kit::ShapedLine,
}

struct MarkedTextPaint {
    origin: Point<Pixels>,
    shaped: gpui_kit::ShapedLine,
    bg_bounds: Bounds<Pixels>,
    bg_color: Hsla,
}

struct TerminalPrepaint {
    bg_color: Hsla,
    bg_quads: Vec<BgQuad>,
    text_chunks: Vec<TextChunkPaint>,
    cursor: Option<CursorPaint>,
    marked: Option<MarkedTextPaint>,
    line_height: Pixels,
}

#[derive(Clone, Copy)]
struct RenderedCell {
    c: char,
    fg: Hsla,
    bg: Option<Hsla>,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    wide: bool,
    spacer: bool,
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TerminalPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = gpui_kit::relative(1.0).into();
        style.size.height = gpui_kit::relative(1.0).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let theme = cx.theme().clone();
        let colors = theme.colors;
        let font_family = theme.mono_font_family.clone();
        let font_size = theme.mono_font_size;
        let cell_size = measure_cell_size(&font_family, font_size, window);
        let line_height = cell_size.height;

        let (cols, rows) = grid_size_for_bounds(bounds.size, cell_size);
        let (session_term, marked_text, focused) = self.view.update(cx, |view, _| {
            view.last_bounds = Some(bounds);
            view.last_cell_size = Some(cell_size);
            if view.last_grid_size != (cols, rows) {
                view.last_grid_size = (cols, rows);
                if let Some(session) = &view.session {
                    session.resize(cols, rows, cell_size);
                }
            }
            (
                view.session.as_ref().map(|session| session.term.clone()),
                view.marked_text.clone(),
                view.focus_handle.is_focused(window),
            )
        });

        let Some(term_arc) = session_term else {
            return TerminalPrepaint {
                bg_color: colors.background,
                bg_quads: Vec::new(),
                text_chunks: Vec::new(),
                cursor: None,
                marked: None,
                line_height,
            };
        };

        let (screen_lines, screen_cols, grid_rows, cursor_info, display_offset) = {
            let term = term_arc.lock();
            let content = term.renderable_content();
            let screen_lines = term.screen_lines();
            let screen_cols = term.columns();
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

            (
                screen_lines,
                screen_cols,
                grid_rows,
                content.cursor,
                content.display_offset,
            )
        };

        let origin_x = bounds.left() + px(TERMINAL_PADDING_X);
        let origin_y = bounds.top() + px(TERMINAL_PADDING_Y);
        let mut bg_quads = Vec::new();
        let mut text_chunks = Vec::new();

        for (row_idx, row) in grid_rows.iter().enumerate() {
            let y = origin_y + cell_size.height * row_idx as f32;

            let mut col = 0;
            while col < screen_cols {
                if let Some(bg) = row[col].bg {
                    let start = col;
                    while col < screen_cols && row[col].bg == Some(bg) {
                        col += 1;
                    }
                    bg_quads.push(BgQuad {
                        bounds: Bounds::new(
                            point(origin_x + cell_size.width * start as f32, y),
                            size(cell_size.width * (col - start) as f32, cell_size.height),
                        ),
                        color: bg,
                    });
                } else {
                    col += 1;
                }
            }

            let mut col = 0;
            while col < screen_cols {
                let cell = row[col];
                if cell.spacer {
                    col += 1;
                    continue;
                }
                let is_blank_space =
                    (cell.c == ' ' || cell.c == '\0') && !cell.underline && !cell.strikeout;
                if is_blank_space {
                    col += 1;
                    continue;
                }

                let start_col = col;
                let mut text = String::new();
                let mut runs = Vec::<TextRun>::new();

                if cell.wide {
                    let ch = if cell.c == '\0' { ' ' } else { cell.c };
                    let mut buf = [0u8; 4];
                    let s = ch.encode_utf8(&mut buf);
                    text.push_str(s);
                    runs.push(text_run_for_cell(&font_family, s.len(), cell));
                    col += 1;
                } else {
                    while col < screen_cols {
                        let next = row[col];
                        let next_blank =
                            (next.c == ' ' || next.c == '\0') && !next.underline && !next.strikeout;
                        if next.spacer || next.wide || next_blank {
                            break;
                        }
                        let ch = next.c;
                        let mut buf = [0u8; 4];
                        let s = ch.encode_utf8(&mut buf);
                        text.push_str(s);
                        let run = text_run_for_cell(&font_family, s.len(), next);
                        if let Some(last) = runs.last_mut()
                            && last.font == run.font
                            && last.color == run.color
                            && last.underline == run.underline
                            && last.strikethrough == run.strikethrough
                        {
                            last.len += run.len;
                        } else {
                            runs.push(run);
                        }
                        col += 1;
                    }
                }

                if !text.is_empty() {
                    let shaped =
                        window
                            .text_system()
                            .shape_line(text.into(), font_size, &runs, None);
                    text_chunks.push(TextChunkPaint {
                        origin: point(origin_x + cell_size.width * start_col as f32, y),
                        shaped,
                    });
                }
            }
        }

        let cursor_row = cursor_info.point.line.0 + display_offset as i32;
        let cursor = if cursor_info.shape != CursorShape::Hidden
            && cursor_row >= 0
            && (cursor_row as usize) < screen_lines
        {
            let cursor_x = origin_x + cell_size.width * cursor_info.point.column.0 as f32;
            let cursor_y = origin_y + cell_size.height * cursor_row as f32;
            let cursor_bounds = match cursor_info.shape {
                CursorShape::Underline => Bounds::new(
                    point(cursor_x, cursor_y + cell_size.height - px(2.0)),
                    size(cell_size.width, px(2.0)),
                ),
                CursorShape::Beam => {
                    Bounds::new(point(cursor_x, cursor_y), size(px(2.0), cell_size.height))
                }
                CursorShape::Block | CursorShape::HollowBlock | CursorShape::Hidden => {
                    Bounds::new(point(cursor_x, cursor_y), cell_size)
                }
            };
            Some(CursorPaint {
                bounds: cursor_bounds,
                color: colors.primary,
                shape: cursor_info.shape,
                focused,
            })
        } else {
            None
        };

        let marked = marked_text
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(|text| {
                let row = cursor_row.max(0) as usize;
                let col = cursor_info.point.column.0;
                let origin = point(
                    origin_x + cell_size.width * col as f32,
                    origin_y + cell_size.height * row as f32,
                );
                let run = TextRun {
                    len: text.len(),
                    font: mono_font(&font_family, false, false),
                    color: colors.foreground,
                    underline: Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(colors.primary),
                        wavy: false,
                    }),
                    ..Default::default()
                };
                let shaped = window.text_system().shape_line(
                    text.to_owned().into(),
                    font_size,
                    std::slice::from_ref(&run),
                    None,
                );
                let bg_bounds = Bounds::new(
                    origin,
                    size(shaped.width.max(cell_size.width), cell_size.height),
                );
                MarkedTextPaint {
                    origin,
                    shaped,
                    bg_bounds,
                    bg_color: colors.muted,
                }
            });

        TerminalPrepaint {
            bg_color: colors.background,
            bg_quads,
            text_chunks,
            cursor,
            marked,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        window.paint_quad(fill(bounds, prepaint.bg_color));
        for quad_item in &prepaint.bg_quads {
            window.paint_quad(fill(quad_item.bounds, quad_item.color));
        }

        if let Some(cursor) = &prepaint.cursor
            && cursor.focused
            && matches!(cursor.shape, CursorShape::Block)
        {
            window.paint_quad(fill(cursor.bounds, cursor.color.opacity(0.45)));
        }

        for chunk in &prepaint.text_chunks {
            let _ = chunk.shaped.paint(
                chunk.origin,
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if let Some(cursor) = &prepaint.cursor
            && (!cursor.focused || !matches!(cursor.shape, CursorShape::Block))
        {
            match cursor.shape {
                CursorShape::HollowBlock | CursorShape::Block => {
                    window.paint_quad(quad(
                        cursor.bounds,
                        Corners::default(),
                        prepaint.bg_color.opacity(0.0),
                        Edges::all(px(1.0)),
                        cursor.color,
                        gpui_kit::BorderStyle::default(),
                    ));
                }
                CursorShape::Underline | CursorShape::Beam => {
                    window.paint_quad(fill(cursor.bounds, cursor.color));
                }
                CursorShape::Hidden => {}
            }
        }

        if let Some(marked) = &prepaint.marked {
            window.paint_quad(fill(marked.bg_bounds, marked.bg_color));
            let _ = marked.shaped.paint(
                marked.origin,
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }
}

fn mono_font(family: &SharedString, bold: bool, italic: bool) -> Font {
    Font {
        family: family.clone(),
        weight: if bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..Default::default()
    }
}

fn text_run_for_cell(family: &SharedString, len: usize, cell: RenderedCell) -> TextRun {
    TextRun {
        len,
        font: mono_font(family, cell.bold, cell.italic),
        color: cell.fg,
        background_color: None,
        underline: cell.underline.then_some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(cell.fg),
            wavy: false,
        }),
        strikethrough: cell.strikeout.then_some(StrikethroughStyle {
            thickness: px(1.0),
            color: Some(cell.fg),
        }),
    }
}

fn measure_cell_size(family: &SharedString, font_size: Pixels, window: &Window) -> Size<Pixels> {
    let run = TextRun {
        len: 1,
        font: mono_font(family, false, false),
        ..Default::default()
    };
    let shaped =
        window
            .text_system()
            .shape_line("M".into(), font_size, std::slice::from_ref(&run), None);
    let width = shaped.width.max(px(6.0));
    let height = (font_size * LINE_HEIGHT_RATIO).ceil().max(px(12.0));
    size(width, height)
}

fn grid_size_for_bounds(bounds_size: Size<Pixels>, cell_size: Size<Pixels>) -> (u16, u16) {
    let usable_w = (f32::from(bounds_size.width) - TERMINAL_PADDING_X * 2.0).max(0.0);
    let usable_h = (f32::from(bounds_size.height) - TERMINAL_PADDING_Y * 2.0).max(0.0);
    let cell_w = f32::from(cell_size.width).max(1.0);
    let cell_h = f32::from(cell_size.height).max(1.0);
    let cols = ((usable_w / cell_w).floor() as u16).max(MIN_COLUMNS);
    let rows = ((usable_h / cell_h).floor() as u16).max(MIN_ROWS);
    (cols, rows)
}

fn rgb_to_hsla(rgb: Rgb, dim: bool) -> Hsla {
    let scale = if dim { 0.65 } else { 1.0 };
    Hsla::from(Rgba {
        r: (f32::from(rgb.r) / 255.0) * scale,
        g: (f32::from(rgb.g) / 255.0) * scale,
        b: (f32::from(rgb.b) / 255.0) * scale,
        a: 1.0,
    })
}

fn indexed_ansi_rgb(index: u8) -> Option<Rgb> {
    match index {
        16..=231 => {
            let value = index - 16;
            let r = value / 36;
            let g = (value % 36) / 6;
            let b = value % 6;
            let scale = |component: u8| {
                if component == 0 {
                    0
                } else {
                    55 + component * 40
                }
            };
            Some(Rgb {
                r: scale(r),
                g: scale(g),
                b: scale(b),
            })
        }
        232..=255 => {
            let level = 8 + (index - 232) * 10;
            Some(Rgb {
                r: level,
                g: level,
                b: level,
            })
        }
        _ => None,
    }
}

fn named_ansi_color(name: NamedColor, colors: ThemeColor, dim: bool) -> Hsla {
    let base = match name {
        NamedColor::Black => colors.background,
        NamedColor::Red | NamedColor::DimRed => colors.red,
        NamedColor::Green | NamedColor::DimGreen => colors.green,
        NamedColor::Yellow | NamedColor::DimYellow => colors.yellow,
        NamedColor::Blue | NamedColor::DimBlue => colors.blue,
        NamedColor::Magenta | NamedColor::DimMagenta => colors.magenta,
        NamedColor::Cyan | NamedColor::DimCyan => colors.cyan,
        NamedColor::White | NamedColor::DimWhite => colors.foreground,
        NamedColor::BrightBlack | NamedColor::DimBlack => colors.muted_foreground,
        NamedColor::BrightRed => colors.red_light,
        NamedColor::BrightGreen => colors.green_light,
        NamedColor::BrightYellow => colors.yellow_light,
        NamedColor::BrightBlue => colors.blue_light,
        NamedColor::BrightMagenta => colors.magenta_light,
        NamedColor::BrightCyan => colors.cyan_light,
        NamedColor::BrightWhite | NamedColor::BrightForeground => colors.foreground,
        NamedColor::Foreground | NamedColor::DimForeground => colors.foreground,
        NamedColor::Background => colors.background,
        NamedColor::Cursor => colors.primary,
    };
    if dim { base.opacity(0.68) } else { base }
}

fn ansi_color_to_hsla(
    color: Color,
    term_colors: &alacritty_terminal::term::color::Colors,
    theme_colors: ThemeColor,
    bold: bool,
    dim: bool,
) -> Hsla {
    match color {
        Color::Spec(rgb) => rgb_to_hsla(rgb, dim),
        Color::Named(name) => {
            let resolved_name = if bold {
                match name {
                    NamedColor::Black => NamedColor::BrightBlack,
                    NamedColor::Red => NamedColor::BrightRed,
                    NamedColor::Green => NamedColor::BrightGreen,
                    NamedColor::Yellow => NamedColor::BrightYellow,
                    NamedColor::Blue => NamedColor::BrightBlue,
                    NamedColor::Magenta => NamedColor::BrightMagenta,
                    NamedColor::Cyan => NamedColor::BrightCyan,
                    NamedColor::White => NamedColor::BrightWhite,
                    other => other,
                }
            } else {
                name
            };
            if let Some(rgb) = term_colors[resolved_name] {
                rgb_to_hsla(rgb, dim)
            } else {
                named_ansi_color(resolved_name, theme_colors, dim)
            }
        }
        Color::Indexed(index) => {
            if let Some(rgb) = term_colors[usize::from(index)] {
                return rgb_to_hsla(rgb, dim);
            }
            if let Some(rgb) = indexed_ansi_rgb(index) {
                return rgb_to_hsla(rgb, dim);
            }
            let named = match index {
                0 => NamedColor::Black,
                1 => NamedColor::Red,
                2 => NamedColor::Green,
                3 => NamedColor::Yellow,
                4 => NamedColor::Blue,
                5 => NamedColor::Magenta,
                6 => NamedColor::Cyan,
                7 => NamedColor::White,
                8 => NamedColor::BrightBlack,
                9 => NamedColor::BrightRed,
                10 => NamedColor::BrightGreen,
                11 => NamedColor::BrightYellow,
                12 => NamedColor::BrightBlue,
                13 => NamedColor::BrightMagenta,
                14 => NamedColor::BrightCyan,
                15 => NamedColor::BrightWhite,
                _ => NamedColor::Foreground,
            };
            named_ansi_color(named, theme_colors, dim)
        }
    }
}

fn csi_modifier_code(modifiers: gpui_kit::Modifiers) -> u8 {
    1 + u8::from(modifiers.shift)
        + if modifiers.alt { 2 } else { 0 }
        + if modifiers.control { 4 } else { 0 }
}

fn csi_cursor_or_tilde(final_byte: u8, mode: TermMode, modifiers: gpui_kit::Modifiers) -> Vec<u8> {
    let mod_code = csi_modifier_code(modifiers);
    if mod_code > 1 {
        format!("\x1b[1;{mod_code}{}", final_byte as char).into_bytes()
    } else if mode.contains(TermMode::APP_CURSOR) {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

fn csi_tilde(code: u8, modifiers: gpui_kit::Modifiers) -> Vec<u8> {
    let mod_code = csi_modifier_code(modifiers);
    if mod_code > 1 {
        format!("\x1b[{code};{mod_code}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

fn encode_terminal_keystroke(keystroke: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let modifiers = keystroke.modifiers;
    let key = keystroke.key.as_str();

    if modifiers.platform {
        return None;
    }

    match key {
        "enter" | "return" => {
            if mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                return Some(b"\r\n".to_vec());
            }
            return Some(vec![b'\r']);
        }
        "backspace" => {
            if modifiers.alt {
                return Some(vec![0x1b, 0x7f]);
            }
            return Some(vec![0x7f]);
        }
        "tab" => {
            if modifiers.shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(vec![b'\t']);
        }
        "escape" => return Some(vec![0x1b]),
        "up" => return Some(csi_cursor_or_tilde(b'A', mode, modifiers)),
        "down" => return Some(csi_cursor_or_tilde(b'B', mode, modifiers)),
        "right" => return Some(csi_cursor_or_tilde(b'C', mode, modifiers)),
        "left" => return Some(csi_cursor_or_tilde(b'D', mode, modifiers)),
        "home" => return Some(csi_cursor_or_tilde(b'H', mode, modifiers)),
        "end" => return Some(csi_cursor_or_tilde(b'F', mode, modifiers)),
        "insert" => return Some(csi_tilde(2, modifiers)),
        "delete" => return Some(csi_tilde(3, modifiers)),
        "pageup" => return Some(csi_tilde(5, modifiers)),
        "pagedown" => return Some(csi_tilde(6, modifiers)),
        "f1" => return Some(csi_cursor_or_tilde(b'P', mode, modifiers)),
        "f2" => return Some(csi_cursor_or_tilde(b'Q', mode, modifiers)),
        "f3" => return Some(csi_cursor_or_tilde(b'R', mode, modifiers)),
        "f4" => return Some(csi_cursor_or_tilde(b'S', mode, modifiers)),
        "f5" => return Some(csi_tilde(15, modifiers)),
        "f6" => return Some(csi_tilde(17, modifiers)),
        "f7" => return Some(csi_tilde(18, modifiers)),
        "f8" => return Some(csi_tilde(19, modifiers)),
        "f9" => return Some(csi_tilde(20, modifiers)),
        "f10" => return Some(csi_tilde(21, modifiers)),
        "f11" => return Some(csi_tilde(23, modifiers)),
        "f12" => return Some(csi_tilde(24, modifiers)),
        "space" if modifiers.control => {
            return Some(if modifiers.alt {
                vec![0x1b, 0x00]
            } else {
                vec![0x00]
            });
        }
        "space" if modifiers.alt => return Some(vec![0x1b, b' ']),
        _ => {}
    }

    if modifiers.control {
        let mut bytes = key.as_bytes();
        if bytes.len() == 1 {
            let b = bytes[0];
            let ctrl_byte = match b {
                b'a'..=b'z' => Some(b - b'a' + 1),
                b'@' => Some(0x00),
                b'[' => Some(0x1b),
                b'\\' => Some(0x1c),
                b']' => Some(0x1d),
                b'^' | b'6' => Some(0x1e),
                b'_' | b'-' | b'/' => Some(0x1f),
                b'2' => Some(0x00),
                b'3' => Some(0x1b),
                b'4' => Some(0x1c),
                b'5' => Some(0x1d),
                b'7' => Some(0x1f),
                b'8' => Some(0x7f),
                _ => None,
            };
            if let Some(byte) = ctrl_byte {
                return Some(if modifiers.alt {
                    vec![0x1b, byte]
                } else {
                    vec![byte]
                });
            }
        }
        bytes = keystroke
            .key_char
            .as_deref()
            .map(str::as_bytes)
            .unwrap_or(&[]);
        if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
            let lower = bytes[0].to_ascii_lowercase();
            let byte = lower - b'a' + 1;
            return Some(if modifiers.alt {
                vec![0x1b, byte]
            } else {
                vec![byte]
            });
        }
        return None;
    }

    if modifiers.alt {
        if let Some(text) = keystroke.key_char.as_deref()
            && !text.is_empty()
        {
            let mut out = vec![0x1b];
            out.extend_from_slice(text.as_bytes());
            return Some(out);
        }
        if key.len() == 1 && key.is_ascii() {
            return Some(vec![0x1b, key.as_bytes()[0]]);
        }
    }

    // Plain printable keys are intentionally left to EntityInputHandler::replace_text_in_range
    // so IME composition works and ASCII keystrokes are never injected twice.
    None
}

#[cfg(test)]
mod tests {
    use super::*;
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

        let enter = Keystroke {
            key: "enter".to_owned(),
            key_char: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(
            encode_terminal_keystroke(&enter, TermMode::NONE),
            Some(vec![b'\r'])
        );

        let backspace = Keystroke {
            key: "backspace".to_owned(),
            key_char: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(
            encode_terminal_keystroke(&backspace, TermMode::NONE),
            Some(vec![0x7f])
        );
    }

    #[test]
    fn grid_size_for_bounds_computes_safe_dimensions() {
        let (cols, rows) =
            grid_size_for_bounds(size(px(816.0), px(408.0)), size(px(8.0), px(16.0)));
        assert_eq!(cols, 100);
        assert_eq!(rows, 25);

        let (min_cols, min_rows) =
            grid_size_for_bounds(size(px(10.0), px(10.0)), size(px(8.0), px(16.0)));
        assert_eq!(min_cols, MIN_COLUMNS);
        assert_eq!(min_rows, MIN_ROWS);
    }

    #[test]
    fn ansi_color_to_hsla_maps_indexed_and_rgb_colors() {
        let term_colors = alacritty_terminal::term::color::Colors::default();
        let theme = *ThemeColor::light();

        let red = ansi_color_to_hsla(
            Color::Named(NamedColor::Red),
            &term_colors,
            theme,
            false,
            false,
        );
        assert_eq!(red, theme.red);

        let bright_red = ansi_color_to_hsla(
            Color::Named(NamedColor::Red),
            &term_colors,
            theme,
            true,
            false,
        );
        assert_eq!(bright_red, theme.red_light);

        let indexed = ansi_color_to_hsla(Color::Indexed(196), &term_colors, theme, false, false);
        let expected_rgb = rgb_to_hsla(Rgb { r: 255, g: 0, b: 0 }, false);
        assert_eq!(indexed, expected_rgb);

        let direct = ansi_color_to_hsla(
            Color::Spec(Rgb {
                r: 16,
                g: 128,
                b: 240,
            }),
            &term_colors,
            theme,
            false,
            false,
        );
        assert_eq!(
            direct,
            rgb_to_hsla(
                Rgb {
                    r: 16,
                    g: 128,
                    b: 240,
                },
                false
            )
        );
    }

    #[gpui_kit::test]
    fn terminal_session_spawns_and_echoes_output(cx: &mut gpui_kit::TestAppContext) {
        let dir = std::env::temp_dir();
        let terminal = cx.new(|cx| TerminalView::new(dir, cx));
        cx.run_until_parked();

        terminal.update(cx, |view, _| {
            assert!(
                view.spawn_error.is_none(),
                "terminal spawn failed: {:?}",
                view.spawn_error
            );
            view.write_bytes(b"echo githunk_pty_ok\r".to_vec());
        });

        let deadline = Instant::now() + Duration::from_secs(4);
        let mut saw_output = false;
        while Instant::now() < deadline {
            cx.run_until_parked();
            terminal.update(cx, |view, cx| view.drain_test_events(cx));
            let text = terminal.read_with(cx, |view, _| view.screen_text());
            if text.contains("githunk_pty_ok") {
                saw_output = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(saw_output, "expected PTY output to contain githunk_pty_ok");
    }
}
