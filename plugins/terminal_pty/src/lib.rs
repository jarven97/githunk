//! Headless native OS PTY terminal engine powered by `alacritty_terminal`.
//!
//! Contains zero UI or GPUI dependencies so it can be shared between the
//! desktop GPUI terminal adapter (`apps/desktop`) and headless hosts such as
//! `apps/server`.

mod keymap;
mod mouse;
mod osc133;
mod profiles;
mod session;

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
use alacritty_terminal::vte::ansi::{ClearMode, Color, CursorShape, Handler as _, NamedColor};

pub use keymap::indexed_ansi_rgb;
pub use mouse::{PtyMouseButton, PtyMouseEventKind, encode_mouse_report};
pub use osc133::{
    CommandMarkTracker, Osc133Event, Osc133Scanner, PtyCommandMark, looks_like_shell_prompt,
};
pub use profiles::{ShellProfile, discover_shell_profiles, parse_windows_cim_process_csv};
pub use session::{PtyEventReceiver, running_child_commands_for_pids};

use keymap::*;
use session::*;

pub const DEFAULT_COLUMNS: usize = 80;
pub const DEFAULT_ROWS: usize = 24;
pub const MIN_COLUMNS: u16 = 20;
pub const MIN_ROWS: u16 = 2;
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
pub const TERMINAL_FRAME_PACE: Duration = Duration::from_millis(16);

pub fn next_terminal_flush_delay(last_flush: Option<Instant>, now: Instant) -> Duration {
    let Some(last_flush) = last_flush else {
        return Duration::ZERO;
    };
    TERMINAL_FRAME_PACE.saturating_sub(now.saturating_duration_since(last_flush))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PtyModifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub platform: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtyKeystroke<'a> {
    pub key: &'a str,
    pub key_char: Option<&'a str>,
    pub modifiers: PtyModifiers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtyRgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyNamedColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
    Foreground,
    Background,
    Cursor,
    DimBlack,
    DimRed,
    DimGreen,
    DimYellow,
    DimBlue,
    DimMagenta,
    DimCyan,
    DimWhite,
    BrightForeground,
    DimForeground,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyColor {
    Rgb(PtyRgb),
    Named(PtyNamedColor),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyCursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtyScrollCommand {
    Delta(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
    Offset(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtySelectionMode {
    Simple,
    Word,
    Line,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyEvent {
    Wakeup,
    Title(String),
    ResetTitle,
    PtyWrite(String),
    ClipboardStore(String),
    Bell,
    Exit,
    ChildExit(i32),
}

/// Host-facing side-effect produced when applying a [`PtyEvent`] to [`PtyEngine`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyHostAction {
    ClipboardStore(String),
    Bell,
    Exited(Option<i32>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PtyUnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtyCell {
    pub c: char,
    pub zerowidth: Option<Box<[char]>>,
    pub fg: PtyColor,
    pub bg: Option<PtyColor>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline_style: PtyUnderlineStyle,
    pub underline_color: Option<PtyColor>,
    pub strikeout: bool,
    pub inverse: bool,
    pub hidden: bool,
    pub selected: bool,
    pub wide: bool,
    pub spacer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtyCursor {
    pub row: i32,
    pub col: usize,
    pub shape: PtyCursorShape,
}

#[derive(Clone, Debug)]
pub struct PtyRenderSnapshot {
    pub screen_lines: usize,
    pub screen_cols: usize,
    pub history_size: usize,
    pub grid_rows: Vec<Vec<PtyCell>>,
    pub cursor: Option<PtyCursor>,
    pub display_offset: usize,
}

/// Headless OS PTY engine powered by `alacritty_terminal`.
pub struct PtyEngine {
    working_dir: PathBuf,
    shell_name: String,
    session: Option<TerminalSession>,
    theme_colors: Arc<std::sync::Mutex<PtyThemeColors>>,
    spawn_error: Option<String>,
    exited: Option<Option<i32>>,
    title: Option<String>,
    last_cell_size: Option<(f32, f32)>,
    last_grid_size: (u16, u16),
    selection_anchor: Option<(TermPoint, Side, bool)>,
    osc133_scanner: Osc133Scanner,
    command_marks: CommandMarkTracker,
    last_prompt_jump_line: Option<i32>,
}

impl PtyEngine {
    pub fn spawn(working_dir: PathBuf) -> (Self, Option<PtyEventReceiver>) {
        let mut engine = Self {
            working_dir,
            shell_name: default_shell_name(),
            session: None,
            theme_colors: Arc::new(std::sync::Mutex::new(PtyThemeColors::default())),
            spawn_error: None,
            exited: None,
            title: None,
            last_cell_size: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            selection_anchor: None,
            osc133_scanner: Osc133Scanner::new(),
            command_marks: CommandMarkTracker::default(),
            last_prompt_jump_line: None,
        };
        let rx = engine.start_session();
        (engine, rx)
    }

    pub fn set_theme_colors(&self, fg: PtyRgb, bg: PtyRgb, cursor: PtyRgb) {
        if let Ok(mut guard) = self.theme_colors.lock() {
            *guard = PtyThemeColors { fg, bg, cursor };
        }
    }

    fn start_session(&mut self) -> Option<PtyEventReceiver> {
        self.session = None;
        match TerminalSession::spawn(&self.working_dir, Arc::clone(&self.theme_colors)) {
            Ok((session, rx)) => {
                if let (Some((cw, ch)), (cols, rows)) = (self.last_cell_size, self.last_grid_size)
                    && cols >= MIN_COLUMNS
                    && rows >= MIN_ROWS
                {
                    session.resize(cols, rows, cw, ch);
                }
                self.session = Some(session);
                self.spawn_error = None;
                self.exited = None;
                Some(rx)
            }
            Err(error) => {
                self.session = None;
                self.spawn_error = Some(error.to_string());
                githunk_logger::app_log::error(
                    "terminal",
                    "spawn-failed",
                    format!("{}: {error}", self.working_dir.display()),
                );
                None
            }
        }
    }

    pub fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    pub fn shell_name(&self) -> &str {
        &self.shell_name
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn spawn_error(&self) -> Option<&str> {
        self.spawn_error.as_deref()
    }

    pub fn exited(&self) -> Option<Option<i32>> {
        self.exited
    }

    pub fn shell_pid(&self) -> Option<u32> {
        self.session.as_ref().and_then(|session| session.shell_pid)
    }

    pub fn running_child_commands(&self) -> Vec<String> {
        self.session
            .as_ref()
            .map_or_else(Vec::new, TerminalSession::running_child_commands)
    }

    pub fn apply_event(&mut self, event: PtyEvent) -> Option<PtyHostAction> {
        match event {
            PtyEvent::Wakeup => {
                if let Some(session) = &self.session {
                    session.clear_wakeup_pending();
                }
                None
            }
            PtyEvent::Title(title) => {
                let trimmed = title.trim();
                self.title = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                None
            }
            PtyEvent::ResetTitle => {
                self.title = None;
                None
            }
            PtyEvent::PtyWrite(text) => {
                self.write_bytes(text.into_bytes());
                None
            }
            PtyEvent::ClipboardStore(text) => {
                const MAX_OSC52_CLIPBOARD_BYTES: usize = 1_048_576;
                if text.len() <= MAX_OSC52_CLIPBOARD_BYTES {
                    Some(PtyHostAction::ClipboardStore(text))
                } else {
                    None
                }
            }
            PtyEvent::Bell => Some(PtyHostAction::Bell),
            PtyEvent::Exit => {
                self.exited.get_or_insert(None);
                githunk_logger::app_log::info(
                    "terminal",
                    "exit",
                    self.working_dir.display().to_string(),
                );
                Some(PtyHostAction::Exited(None))
            }
            PtyEvent::ChildExit(code) => {
                self.exited = Some(Some(code));
                githunk_logger::app_log::info(
                    "terminal",
                    "child-exit",
                    format!("code={code} {}", self.working_dir.display()),
                );
                Some(PtyHostAction::Exited(Some(code)))
            }
        }
    }

    pub fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_width_px: f32,
        cell_height_px: f32,
    ) -> Option<PtyRenderSnapshot> {
        let cols = cols.max(MIN_COLUMNS);
        let rows = rows.max(MIN_ROWS);
        self.last_cell_size = Some((cell_width_px, cell_height_px));
        if self.last_grid_size != (cols, rows) {
            self.last_grid_size = (cols, rows);
            if let Some(session) = &self.session {
                session.resize(cols, rows, cell_width_px, cell_height_px);
            }
        }
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        let content = term.renderable_content();
        let screen_lines = term.screen_lines();
        let screen_cols = term.columns();
        let history_size = term.grid().history_size();
        let default_cell = PtyCell {
            c: ' ',
            zerowidth: None,
            fg: PtyColor::Named(PtyNamedColor::Foreground),
            bg: None,
            bold: false,
            dim: false,
            italic: false,
            underline_style: PtyUnderlineStyle::None,
            underline_color: None,
            strikeout: false,
            inverse: false,
            hidden: false,
            selected: false,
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
            let fg =
                resolve_pty_color(indexed.cell.fg, content.colors, flags.contains(Flags::BOLD));
            let bg = match indexed.cell.bg {
                Color::Named(NamedColor::Background) => None,
                other => Some(resolve_pty_color(other, content.colors, false)),
            };
            let underline_style = if flags.contains(Flags::UNDERCURL) {
                PtyUnderlineStyle::Curly
            } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
                PtyUnderlineStyle::Double
            } else if flags.contains(Flags::DOTTED_UNDERLINE) {
                PtyUnderlineStyle::Dotted
            } else if flags.contains(Flags::DASHED_UNDERLINE) {
                PtyUnderlineStyle::Dashed
            } else if flags.contains(Flags::UNDERLINE) {
                PtyUnderlineStyle::Single
            } else {
                PtyUnderlineStyle::None
            };
            let underline_color = indexed
                .cell
                .underline_color()
                .map(|c| resolve_pty_color(c, content.colors, false));
            let zerowidth = indexed
                .cell
                .zerowidth()
                .filter(|zw| !zw.is_empty())
                .map(|zw| zw.to_vec().into_boxed_slice());
            grid_rows[row as usize][col] = PtyCell {
                c: indexed.cell.c,
                zerowidth,
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                dim: flags.contains(Flags::DIM),
                italic: flags.contains(Flags::ITALIC),
                underline_style,
                underline_color,
                strikeout: flags.contains(Flags::STRIKEOUT),
                inverse: flags.contains(Flags::INVERSE),
                hidden: flags.contains(Flags::HIDDEN),
                selected,
                wide: flags.contains(Flags::WIDE_CHAR),
                spacer: flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER),
            };
        }

        let cursor_shape = match content.cursor.shape {
            CursorShape::Block => PtyCursorShape::Block,
            CursorShape::Underline => PtyCursorShape::Underline,
            CursorShape::Beam => PtyCursorShape::Beam,
            CursorShape::HollowBlock => PtyCursorShape::HollowBlock,
            CursorShape::Hidden => PtyCursorShape::Hidden,
        };
        let cursor = Some(PtyCursor {
            row: content.cursor.point.line.0 + content.display_offset as i32,
            col: content.cursor.point.column.0,
            shape: cursor_shape,
        });

        Some(PtyRenderSnapshot {
            screen_lines,
            screen_cols,
            history_size,
            grid_rows,
            cursor,
            display_offset: content.display_offset,
        })
    }

    pub fn cursor_viewport_position(&self) -> (usize, usize) {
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

    pub fn history_size(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().history_size())
    }

    pub fn screen_lines(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().screen_lines())
    }

    pub fn screen_cols(&self) -> usize {
        self.session.as_ref().map_or(0, |s| s.term.lock().columns())
    }

    pub fn display_offset(&self) -> usize {
        self.session
            .as_ref()
            .map_or(0, |s| s.term.lock().grid().display_offset())
    }

    pub fn scroll(&mut self, cmd: PtyScrollCommand) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let mut term = session.term.lock();
        let before = term.grid().display_offset();
        match cmd {
            PtyScrollCommand::Delta(delta) => term.scroll_display(Scroll::Delta(delta)),
            PtyScrollCommand::PageUp => term.scroll_display(Scroll::PageUp),
            PtyScrollCommand::PageDown => term.scroll_display(Scroll::PageDown),
            PtyScrollCommand::Top => term.scroll_display(Scroll::Top),
            PtyScrollCommand::Bottom => term.scroll_display(Scroll::Bottom),
            PtyScrollCommand::Offset(target) => {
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

    pub fn mouse_reporting_active(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.term.lock().mode().intersects(TermMode::MOUSE_MODE))
    }

    pub fn handle_mouse_event(
        &mut self,
        kind: PtyMouseEventKind,
        button: Option<PtyMouseButton>,
        row: usize,
        col: usize,
        modifiers: PtyModifiers,
    ) -> bool {
        if modifiers.shift {
            return false;
        }
        let Some(session) = &self.session else {
            return false;
        };
        let mode = *session.term.lock().mode();
        if let Some(bytes) = encode_mouse_report(mode, kind, button, col, row, modifiers) {
            self.write_bytes(bytes);
            true
        } else {
            false
        }
    }

    pub fn handle_scroll_wheel(&mut self, lines: i32) -> bool {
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

    pub fn has_selection(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.term.lock().selection.is_some())
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        if let Some(session) = &self.session {
            session.term.lock().selection = None;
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

    pub fn start_selection(
        &mut self,
        viewport_row: usize,
        col: usize,
        right_half: bool,
        mode: PtySelectionMode,
    ) {
        let Some((point, side)) = self.term_point_from_viewport(viewport_row, col, right_half)
        else {
            return;
        };
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            match mode {
                PtySelectionMode::Word => {
                    term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
                    self.selection_anchor = None;
                }
                PtySelectionMode::Line => {
                    term.selection = Some(Selection::new(SelectionType::Lines, point, side));
                    self.selection_anchor = None;
                }
                PtySelectionMode::Simple => {
                    term.selection = None;
                    self.selection_anchor = Some((point, side, false));
                }
                PtySelectionMode::Block => {
                    term.selection = None;
                    self.selection_anchor = Some((point, side, true));
                }
            }
        }
    }

    pub fn update_selection(&mut self, viewport_row: usize, col: usize, right_half: bool) -> bool {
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
        if let Some((anchor_point, anchor_side, is_block)) = self.selection_anchor
            && (anchor_point != point || anchor_side != side)
        {
            let sel_type = if is_block {
                SelectionType::Block
            } else {
                SelectionType::Simple
            };
            let mut selection = Selection::new(sel_type, anchor_point, anchor_side);
            selection.update(point, side);
            term.selection = Some(selection);
            return true;
        }
        false
    }

    pub fn select_all(&mut self) -> bool {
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

    pub fn selected_text(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        session.term.lock().selection_to_string()
    }

    pub fn is_bracketed_paste(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session
                .term
                .lock()
                .mode()
                .contains(TermMode::BRACKETED_PASTE)
        })
    }

    pub fn handle_key_down(&mut self, keystroke: &PtyKeystroke<'_>) -> bool {
        let Some(mode) = self
            .session
            .as_ref()
            .map(|session| *session.term.lock().mode())
        else {
            return false;
        };
        let modifiers = keystroke.modifiers;
        let key = keystroke.key;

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

    pub fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write_bytes(bytes);
        }
    }

    pub fn clear(&mut self) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.clear_screen(ClearMode::Saved);
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.command_marks.clear();
        self.last_prompt_jump_line = None;
        self.write_bytes(vec![0x0C]);
    }

    pub fn restart(&mut self) -> Option<PtyEventReceiver> {
        self.title = None;
        self.exited = None;
        self.spawn_error = None;
        self.selection_anchor = None;
        self.command_marks.clear();
        self.last_prompt_jump_line = None;
        self.start_session()
    }

    pub fn process_osc133_bytes(&mut self, bytes: &[u8]) {
        let mut events = Vec::new();
        self.osc133_scanner.feed(bytes, &mut events);
        if events.is_empty() {
            return;
        }
        let line = self
            .session
            .as_ref()
            .map(|s| s.term.lock().grid().cursor.point.line.0)
            .unwrap_or(0);
        let now = Instant::now();
        for ev in events {
            self.command_marks.record(ev, line, now);
        }
    }

    pub fn command_marks(&self) -> &[PtyCommandMark] {
        self.command_marks.marks()
    }

    pub fn jump_to_adjacent_prompt(&mut self, delta: i32) -> bool {
        if delta == 0 {
            return false;
        }
        let current_line = self
            .last_prompt_jump_line
            .unwrap_or_else(|| -(self.display_offset() as i32));
        let target = if !self.command_marks.marks().is_empty() {
            self.command_marks.adjacent_prompt_line(current_line, delta)
        } else {
            let prompt_lines: Vec<i32> = self
                .searchable_lines()
                .into_iter()
                .filter(|(_, text)| looks_like_shell_prompt(text))
                .map(|(line, _)| line)
                .collect();
            if delta < 0 {
                prompt_lines
                    .into_iter()
                    .rev()
                    .find(|&line| line < current_line)
            } else {
                prompt_lines.into_iter().find(|&line| line > current_line)
            }
        };
        let Some(target_line) = target else {
            return false;
        };
        self.last_prompt_jump_line = Some(target_line);
        self.scroll_to_line(target_line)
    }

    pub fn searchable_lines(&self) -> Vec<(i32, String)> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let term = session.term.lock();
        let grid = term.grid();
        let history_size = grid.history_size() as i32;
        let screen_lines = term.screen_lines() as i32;
        let cols = term.columns();
        let mut out = Vec::with_capacity((history_size + screen_lines).max(0) as usize);
        for line_idx in -history_size..screen_lines {
            let row = &grid[Line(line_idx)];
            let mut text = String::new();
            for col in 0..cols {
                let cell = &row[Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                text.push(ch);
            }
            let trimmed_len = text.trim_end().len();
            text.truncate(trimmed_len);
            if !text.is_empty() {
                out.push((line_idx, text));
            }
        }
        out
    }

    pub fn scroll_to_line(&mut self, grid_line: i32) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let (screen_lines, history_size) = {
            let term = session.term.lock();
            (
                term.screen_lines() as i32,
                term.grid().history_size() as i32,
            )
        };
        let target_offset = ((screen_lines / 2) - grid_line).clamp(0, history_size) as usize;
        self.scroll(PtyScrollCommand::Offset(target_offset))
    }

    pub fn hyperlink_at(&self, viewport_row: usize, col: usize) -> Option<String> {
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        let rows = term.screen_lines();
        let cols = term.columns();
        if viewport_row >= rows || col >= cols {
            return None;
        }
        let line_idx = viewport_row as i32 - term.grid().display_offset() as i32;
        let cell = &term.grid()[Line(line_idx)][Column(col)];
        cell.hyperlink().map(|h| h.uri().to_owned())
    }

    pub fn viewport_line_text(&self, viewport_row: usize) -> Option<String> {
        let session = self.session.as_ref()?;
        let term = session.term.lock();
        let rows = term.screen_lines();
        let cols = term.columns();
        if viewport_row >= rows {
            return None;
        }
        let line_idx = viewport_row as i32 - term.grid().display_offset() as i32;
        let row = &term.grid()[Line(line_idx)];
        let mut text = String::new();
        for col in 0..cols {
            let cell = &row[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            text.push(if cell.c == '\0' { ' ' } else { cell.c });
        }
        let trimmed_len = text.trim_end().len();
        text.truncate(trimmed_len);
        Some(text)
    }

    pub fn screen_text(&self) -> String {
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

#[cfg(test)]
mod tests;
