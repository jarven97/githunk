//! Pluggable terminal backend contract (`TerminalBackend` / `TerminalBackendFactory` /
//! `TerminalBackendKey`).
//!
//! `githunk-plugin-terminal` owns the cross-platform GPUI terminal UI (`TerminalView` +
//! `TerminalElement`). Concrete execution backends live in independent plugins
//! (`plugins/terminal/pty` for native OS PTY via `alacritty_terminal`, and
//! `plugins/terminal/command` for cross-platform `AsyncTerminalExecutor` sessions)
//! and self-register into `ServiceRegistry` under [`TerminalBackendKey`].

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::ServiceKey;
use gpui_kit::component::ThemeColor;
use gpui_kit::{Context, Hsla, Keystroke, Modifiers, Pixels, Size};

use crate::TerminalView;

/// Cursor style rendered by `TerminalElement`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalCursorShape {
    Block,
    Underline,
    Beam,
    HollowBlock,
    Hidden,
}

/// Cursor coordinates in viewport space (`row` may be negative or `>= screen_lines`
/// when scrolled back in history).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderedCursor {
    pub row: i32,
    pub col: usize,
    pub shape: TerminalCursorShape,
}

/// Underline style rendered by `TerminalElement`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalUnderlineStyle {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// Single styled monospace cell emitted by a [`TerminalBackend`] for `TerminalElement`.
#[derive(Clone, PartialEq)]
pub struct RenderedCell {
    pub c: char,
    pub zerowidth: Option<Box<[char]>>,
    pub fg: Hsla,
    pub bg: Option<Hsla>,
    pub bold: bool,
    pub italic: bool,
    pub underline_style: TerminalUnderlineStyle,
    pub underline_color: Option<Hsla>,
    pub strikeout: bool,
    pub wide: bool,
    pub spacer: bool,
}

impl RenderedCell {
    pub fn has_underline(&self) -> bool {
        self.underline_style != TerminalUnderlineStyle::None
    }
}

/// Complete viewport frame produced by a [`TerminalBackend`] during `TerminalElement::prepaint`.
pub struct TerminalRenderSnapshot {
    pub screen_lines: usize,
    pub screen_cols: usize,
    pub history_size: usize,
    pub grid_rows: Vec<Vec<RenderedCell>>,
    pub cursor: Option<RenderedCursor>,
    pub display_offset: usize,
}

/// Selection granularity initiated by mouse click count (single / double / triple click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalSelectionMode {
    Simple,
    Word,
    Line,
    Block,
}

/// Recorded shell command boundary (OSC 133 or command-host prompt).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalCommandMark {
    pub line: i32,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
}

/// Mouse button reported to terminal applications when mouse tracking is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// Mouse event phase reported to terminal applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMouseEventKind {
    Press,
    Release,
    Move,
}

/// Scrollbar / keyboard scrollback operations forwarded to a [`TerminalBackend`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalScrollCommand {
    Delta(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
    Offset(usize),
}

/// Thread-safe inspector that maps shell PIDs to running child command names
/// (used on desktop before closing the terminal panel).
pub type TerminalPidInspector = Arc<dyn Fn(&[u32]) -> Vec<String> + Send + Sync>;

/// Concrete terminal session backend owned by [`TerminalView`].
pub trait TerminalBackend: 'static {
    fn working_dir(&self) -> &Path;
    fn shell_name(&self) -> &str;
    fn title(&self) -> Option<&str>;
    fn status_banner(&self) -> Option<String> {
        None
    }
    fn is_exited(&self) -> bool {
        false
    }
    fn shell_pid(&self) -> Option<u32> {
        None
    }
    fn running_child_commands(&self) -> Vec<String> {
        Vec::new()
    }
    fn set_executor(&mut self, _executor: Option<Rc<dyn AsyncTerminalExecutor>>) {}

    fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot>;

    /// Optionally returns a previously produced snapshot grid buffer so
    /// backends can reuse allocations across frames.
    fn recycle_grid_rows(&mut self, _rows: Vec<Vec<RenderedCell>>) {}

    fn cursor_viewport_position(&self) -> (usize, usize) {
        (0, 0)
    }

    fn history_size(&self) -> usize;
    fn screen_lines(&self) -> usize;
    fn screen_cols(&self) -> usize;
    fn display_offset(&self) -> usize;

    fn scroll(&mut self, cmd: TerminalScrollCommand) -> bool;
    fn handle_scroll_wheel(&mut self, lines: i32) -> bool {
        self.scroll(TerminalScrollCommand::Delta(lines))
    }
    fn mouse_reporting_active(&self) -> bool {
        false
    }
    fn handle_mouse_event(
        &mut self,
        _kind: TerminalMouseEventKind,
        _button: Option<TerminalMouseButton>,
        _row: usize,
        _col: usize,
        _modifiers: Modifiers,
    ) -> bool {
        false
    }

    fn has_selection(&self) -> bool;
    fn clear_selection(&mut self);
    fn start_selection(
        &mut self,
        viewport_row: usize,
        col: usize,
        right_half: bool,
        mode: TerminalSelectionMode,
    );
    fn update_selection(&mut self, viewport_row: usize, col: usize, right_half: bool) -> bool;
    fn select_all(&mut self) -> bool;
    fn selected_text(&self) -> Option<String>;

    /// Handles a keystroke not already consumed by global copy/paste/select-all/clear shortcuts.
    /// Returns `true` if the keystroke was handled and should stop propagation.
    fn handle_key_down(&mut self, keystroke: &Keystroke, cx: &mut Context<TerminalView>) -> bool;
    fn commit_text(&mut self, text: &str, cx: &mut Context<TerminalView>);
    fn paste_text(&mut self, text: &str, cx: &mut Context<TerminalView>);
    fn write_bytes(&mut self, bytes: Vec<u8>);
    fn clear(&mut self, cx: &mut Context<TerminalView>);
    fn restart(&mut self, cx: &mut Context<TerminalView>);

    fn drain_events(&mut self, _cx: &mut Context<TerminalView>) {}
    fn searchable_lines(&self) -> Vec<(i32, String)> {
        self.screen_text()
            .lines()
            .enumerate()
            .map(|(idx, line)| (idx as i32, line.to_owned()))
            .collect()
    }
    fn scroll_to_line(&mut self, _grid_line: i32) -> bool {
        false
    }
    fn hyperlink_at(&self, _viewport_row: usize, _col: usize) -> Option<String> {
        None
    }
    fn viewport_line_text(&self, viewport_row: usize) -> Option<String> {
        self.screen_text()
            .lines()
            .nth(viewport_row)
            .map(ToOwned::to_owned)
    }
    fn command_marks(&self) -> Vec<TerminalCommandMark> {
        Vec::new()
    }
    fn jump_to_prompt(&mut self, _delta: i32) -> bool {
        false
    }
    fn screen_text(&self) -> String {
        String::new()
    }
}

/// Factory provided by the host application (`apps/desktop` native PTY or
/// `apps/web` command backend) and registered via `ServiceRegistry`.
pub trait TerminalBackendFactory: 'static {
    fn create(
        &self,
        working_dir: PathBuf,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<TerminalView>,
    ) -> Box<dyn TerminalBackend>;

    fn pid_inspector(&self) -> TerminalPidInspector {
        Arc::new(|_| Vec::new())
    }
}

/// Strongly-typed [`ServiceKey`] for discovering the active [`TerminalBackendFactory`].
pub struct TerminalBackendKey;

impl ServiceKey for TerminalBackendKey {
    type Service = dyn TerminalBackendFactory;
}

/// Graceful fallback backend used when no terminal backend plugin is registered.
pub(crate) struct UnavailableTerminalBackend {
    working_dir: PathBuf,
}

impl UnavailableTerminalBackend {
    pub(crate) fn new(working_dir: PathBuf) -> Self {
        Self { working_dir }
    }
}

impl TerminalBackend for UnavailableTerminalBackend {
    fn working_dir(&self) -> &Path {
        &self.working_dir
    }

    fn shell_name(&self) -> &str {
        "sh"
    }

    fn title(&self) -> Option<&str> {
        None
    }

    fn render_snapshot(
        &mut self,
        _cols: u16,
        _rows: u16,
        _cell_size: Size<Pixels>,
        _colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        None
    }

    fn history_size(&self) -> usize {
        0
    }

    fn screen_lines(&self) -> usize {
        0
    }

    fn screen_cols(&self) -> usize {
        0
    }

    fn display_offset(&self) -> usize {
        0
    }

    fn scroll(&mut self, _cmd: TerminalScrollCommand) -> bool {
        false
    }

    fn has_selection(&self) -> bool {
        false
    }

    fn clear_selection(&mut self) {}

    fn start_selection(
        &mut self,
        _viewport_row: usize,
        _col: usize,
        _right_half: bool,
        _mode: TerminalSelectionMode,
    ) {
    }

    fn update_selection(&mut self, _viewport_row: usize, _col: usize, _right_half: bool) -> bool {
        false
    }

    fn select_all(&mut self) -> bool {
        false
    }

    fn selected_text(&self) -> Option<String> {
        None
    }

    fn handle_key_down(&mut self, _keystroke: &Keystroke, _cx: &mut Context<TerminalView>) -> bool {
        false
    }

    fn commit_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
    fn paste_text(&mut self, _text: &str, _cx: &mut Context<TerminalView>) {}
    fn write_bytes(&mut self, _bytes: Vec<u8>) {}
    fn clear(&mut self, _cx: &mut Context<TerminalView>) {}
    fn restart(&mut self, _cx: &mut Context<TerminalView>) {}
}
