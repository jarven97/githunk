//! GPUI adapter bridging the headless `githunk-plugin-terminal-pty` engine
//! to `githunk-plugin-terminal`'s shared `TerminalBackend` / `TerminalBackendFactory`.

#[cfg(not(test))]
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
#[cfg(not(test))]
use std::time::Instant;

#[cfg(not(test))]
use futures::StreamExt as _;
use githunk_backend::AsyncTerminalExecutor;
#[cfg(not(test))]
use githunk_plugin_terminal_pty::next_terminal_flush_delay;
use githunk_plugin_terminal_pty::{
    PtyColor, PtyCursorShape, PtyEngine, PtyEvent, PtyEventReceiver, PtyHostAction, PtyKeystroke,
    PtyModifiers, PtyMouseButton, PtyMouseEventKind, PtyNamedColor, PtyRgb, PtyScrollCommand,
    PtySelectionMode, PtyUnderlineStyle, running_child_commands_for_pids,
};
#[cfg(not(test))]
use gpui_kit::Task;
use gpui_kit::component::ThemeColor;
use gpui_kit::{ClipboardItem, Context, Hsla, Keystroke, Modifiers, Pixels, Rgba, Size};

use crate::glyph_draw::enforce_min_contrast;
use crate::{
    RenderedCell, RenderedCursor, TerminalBackend, TerminalBackendFactory, TerminalCursorShape,
    TerminalMouseButton, TerminalMouseEventKind, TerminalPidInspector, TerminalRenderSnapshot,
    TerminalScrollCommand, TerminalSelectionMode, TerminalUnderlineStyle, TerminalView,
    TerminalViewEvent, encode_paste_bytes, format_exited_banner, format_spawn_failed_banner,
};

fn hsla_to_pty_rgb(color: Hsla) -> PtyRgb {
    let rgba = color.to_rgb();
    PtyRgb {
        r: (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        g: (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        b: (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    }
}

fn rgb_to_hsla(rgb: PtyRgb, dim: bool) -> Hsla {
    let scale = if dim { 0.65 } else { 1.0 };
    Hsla::from(Rgba {
        r: (f32::from(rgb.r) / 255.0) * scale,
        g: (f32::from(rgb.g) / 255.0) * scale,
        b: (f32::from(rgb.b) / 255.0) * scale,
        a: 1.0,
    })
}

fn named_ansi_color(name: PtyNamedColor, colors: ThemeColor, dim: bool) -> Hsla {
    let base = match name {
        PtyNamedColor::Black => colors.background,
        PtyNamedColor::Red | PtyNamedColor::DimRed => colors.red,
        PtyNamedColor::Green | PtyNamedColor::DimGreen => colors.green,
        PtyNamedColor::Yellow | PtyNamedColor::DimYellow => colors.yellow,
        PtyNamedColor::Blue | PtyNamedColor::DimBlue => colors.blue,
        PtyNamedColor::Magenta | PtyNamedColor::DimMagenta => colors.magenta,
        PtyNamedColor::Cyan | PtyNamedColor::DimCyan => colors.cyan,
        PtyNamedColor::White | PtyNamedColor::DimWhite => colors.foreground,
        PtyNamedColor::BrightBlack | PtyNamedColor::DimBlack => colors.muted_foreground,
        PtyNamedColor::BrightRed => colors.red_light,
        PtyNamedColor::BrightGreen => colors.green_light,
        PtyNamedColor::BrightYellow => colors.yellow_light,
        PtyNamedColor::BrightBlue => colors.blue_light,
        PtyNamedColor::BrightMagenta => colors.magenta_light,
        PtyNamedColor::BrightCyan => colors.cyan_light,
        PtyNamedColor::BrightWhite | PtyNamedColor::BrightForeground => colors.foreground,
        PtyNamedColor::Foreground | PtyNamedColor::DimForeground => colors.foreground,
        PtyNamedColor::Background => colors.background,
        PtyNamedColor::Cursor => colors.primary,
    };
    if dim { base.opacity(0.68) } else { base }
}

fn pty_color_to_hsla(color: PtyColor, colors: ThemeColor, dim: bool) -> Hsla {
    match color {
        PtyColor::Rgb(rgb) => rgb_to_hsla(rgb, dim),
        PtyColor::Named(name) => named_ansi_color(name, colors, dim),
    }
}

/// GPUI [`TerminalBackend`] backed by the headless [`PtyEngine`].
pub struct PtyTerminalBackend {
    engine: PtyEngine,
    cached_grid_rows: Vec<Vec<RenderedCell>>,
    #[cfg(not(test))]
    pending_events: Rc<RefCell<Vec<PtyEvent>>>,
    #[cfg(not(test))]
    _event_task: Option<Task<()>>,
    #[cfg(test)]
    test_event_rx: Option<PtyEventReceiver>,
}

impl PtyTerminalBackend {
    pub fn new(working_dir: PathBuf, cx: &mut Context<TerminalView>) -> Self {
        let (engine, rx) = PtyEngine::spawn(working_dir);
        let mut backend = Self {
            engine,
            cached_grid_rows: Vec::new(),
            #[cfg(not(test))]
            pending_events: Rc::new(RefCell::new(Vec::new())),
            #[cfg(not(test))]
            _event_task: None,
            #[cfg(test)]
            test_event_rx: None,
        };
        backend.attach_receiver(rx, cx);
        backend
    }

    #[cfg_attr(test, allow(unused_variables))]
    fn attach_receiver(&mut self, rx: Option<PtyEventReceiver>, cx: &mut Context<TerminalView>) {
        #[cfg(not(test))]
        {
            self._event_task = None;
            if let Some(mut rx) = rx {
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
        #[cfg(test)]
        {
            self.test_event_rx = rx;
        }
    }

    fn handle_event(&mut self, event: PtyEvent, cx: &mut Context<TerminalView>) {
        let Some(action) = self.engine.apply_event(event) else {
            return;
        };
        match action {
            PtyHostAction::ClipboardStore(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            PtyHostAction::Bell => cx.emit(TerminalViewEvent::Bell),
            PtyHostAction::Exited(code) => cx.emit(TerminalViewEvent::Exited(code)),
        }
    }
}

impl TerminalBackend for PtyTerminalBackend {
    fn working_dir(&self) -> &Path {
        self.engine.working_dir()
    }

    fn shell_name(&self) -> &str {
        self.engine.shell_name()
    }

    fn title(&self) -> Option<&str> {
        self.engine.title()
    }

    fn status_banner(&self) -> Option<String> {
        if let Some(error) = self.engine.spawn_error() {
            Some(format_spawn_failed_banner(error))
        } else {
            self.engine.exited().map(format_exited_banner)
        }
    }

    fn is_exited(&self) -> bool {
        self.engine.exited().is_some()
    }

    fn shell_pid(&self) -> Option<u32> {
        self.engine.shell_pid()
    }

    fn running_child_commands(&self) -> Vec<String> {
        self.engine.running_child_commands()
    }

    fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        self.engine.set_theme_colors(
            hsla_to_pty_rgb(colors.foreground),
            hsla_to_pty_rgb(colors.background),
            hsla_to_pty_rgb(colors.primary),
        );
        let raw = self.engine.render_snapshot(
            cols,
            rows,
            f32::from(cell_size.width),
            f32::from(cell_size.height),
        )?;
        let default_cell = RenderedCell {
            c: ' ',
            zerowidth: None,
            fg: colors.foreground,
            bg: None,
            bold: false,
            italic: false,
            underline_style: TerminalUnderlineStyle::None,
            underline_color: None,
            strikeout: false,
            wide: false,
            spacer: false,
        };
        let mut grid_rows = std::mem::take(&mut self.cached_grid_rows);
        grid_rows.truncate(raw.screen_lines);
        for row in &mut grid_rows {
            row.clear();
            row.resize(raw.screen_cols, default_cell.clone());
        }
        while grid_rows.len() < raw.screen_lines {
            grid_rows.push(vec![default_cell.clone(); raw.screen_cols]);
        }
        for (row_idx, raw_row) in raw.grid_rows.iter().enumerate() {
            for (col_idx, cell) in raw_row.iter().enumerate() {
                let mut fg = pty_color_to_hsla(cell.fg, colors, cell.dim);
                let mut bg = cell.bg.map(|c| pty_color_to_hsla(c, colors, false));
                if cell.inverse {
                    let prev_fg = fg;
                    fg = bg.unwrap_or(colors.background);
                    bg = Some(prev_fg);
                }
                if cell.selected {
                    bg = Some(colors.primary.opacity(0.28));
                }
                if cell.hidden {
                    fg = bg.unwrap_or(colors.background);
                } else if !cell.selected {
                    fg = enforce_min_contrast(fg, bg.unwrap_or(colors.background), 3.0);
                }
                let underline_style = match cell.underline_style {
                    PtyUnderlineStyle::None => TerminalUnderlineStyle::None,
                    PtyUnderlineStyle::Single => TerminalUnderlineStyle::Single,
                    PtyUnderlineStyle::Double => TerminalUnderlineStyle::Double,
                    PtyUnderlineStyle::Curly => TerminalUnderlineStyle::Curly,
                    PtyUnderlineStyle::Dotted => TerminalUnderlineStyle::Dotted,
                    PtyUnderlineStyle::Dashed => TerminalUnderlineStyle::Dashed,
                };
                let underline_color = cell
                    .underline_color
                    .map(|c| pty_color_to_hsla(c, colors, false));
                grid_rows[row_idx][col_idx] = RenderedCell {
                    c: cell.c,
                    zerowidth: cell.zerowidth.clone(),
                    fg,
                    bg,
                    bold: cell.bold,
                    italic: cell.italic,
                    underline_style,
                    underline_color,
                    strikeout: cell.strikeout,
                    wide: cell.wide,
                    spacer: cell.spacer,
                };
            }
        }
        let cursor = raw.cursor.map(|cursor| RenderedCursor {
            row: cursor.row,
            col: cursor.col,
            shape: match cursor.shape {
                PtyCursorShape::Block => TerminalCursorShape::Block,
                PtyCursorShape::Underline => TerminalCursorShape::Underline,
                PtyCursorShape::Beam => TerminalCursorShape::Beam,
                PtyCursorShape::HollowBlock => TerminalCursorShape::HollowBlock,
                PtyCursorShape::Hidden => TerminalCursorShape::Hidden,
            },
        });
        Some(TerminalRenderSnapshot {
            screen_lines: raw.screen_lines,
            screen_cols: raw.screen_cols,
            history_size: raw.history_size,
            grid_rows,
            cursor,
            display_offset: raw.display_offset,
        })
    }

    fn recycle_grid_rows(&mut self, rows: Vec<Vec<RenderedCell>>) {
        self.cached_grid_rows = rows;
    }

    fn cursor_viewport_position(&self) -> (usize, usize) {
        self.engine.cursor_viewport_position()
    }

    fn history_size(&self) -> usize {
        self.engine.history_size()
    }

    fn screen_lines(&self) -> usize {
        self.engine.screen_lines()
    }

    fn screen_cols(&self) -> usize {
        self.engine.screen_cols()
    }

    fn display_offset(&self) -> usize {
        self.engine.display_offset()
    }

    fn scroll(&mut self, cmd: TerminalScrollCommand) -> bool {
        let mapped = match cmd {
            TerminalScrollCommand::Delta(delta) => PtyScrollCommand::Delta(delta),
            TerminalScrollCommand::PageUp => PtyScrollCommand::PageUp,
            TerminalScrollCommand::PageDown => PtyScrollCommand::PageDown,
            TerminalScrollCommand::Top => PtyScrollCommand::Top,
            TerminalScrollCommand::Bottom => PtyScrollCommand::Bottom,
            TerminalScrollCommand::Offset(offset) => PtyScrollCommand::Offset(offset),
        };
        self.engine.scroll(mapped)
    }

    fn handle_scroll_wheel(&mut self, lines: i32) -> bool {
        self.engine.handle_scroll_wheel(lines)
    }

    fn mouse_reporting_active(&self) -> bool {
        self.engine.mouse_reporting_active()
    }

    fn handle_mouse_event(
        &mut self,
        kind: TerminalMouseEventKind,
        button: Option<TerminalMouseButton>,
        row: usize,
        col: usize,
        modifiers: Modifiers,
    ) -> bool {
        let pty_kind = match kind {
            TerminalMouseEventKind::Press => PtyMouseEventKind::Press,
            TerminalMouseEventKind::Release => PtyMouseEventKind::Release,
            TerminalMouseEventKind::Move => PtyMouseEventKind::Move,
        };
        let pty_button = button.map(|b| match b {
            TerminalMouseButton::Left => PtyMouseButton::Left,
            TerminalMouseButton::Middle => PtyMouseButton::Middle,
            TerminalMouseButton::Right => PtyMouseButton::Right,
            TerminalMouseButton::WheelUp => PtyMouseButton::WheelUp,
            TerminalMouseButton::WheelDown => PtyMouseButton::WheelDown,
        });
        self.engine.handle_mouse_event(
            pty_kind,
            pty_button,
            row,
            col,
            PtyModifiers {
                shift: modifiers.shift,
                alt: modifiers.alt,
                control: modifiers.control,
                platform: modifiers.platform,
            },
        )
    }

    fn has_selection(&self) -> bool {
        self.engine.has_selection()
    }

    fn clear_selection(&mut self) {
        self.engine.clear_selection();
    }

    fn start_selection(
        &mut self,
        viewport_row: usize,
        col: usize,
        right_half: bool,
        mode: TerminalSelectionMode,
    ) {
        let mapped = match mode {
            TerminalSelectionMode::Simple => PtySelectionMode::Simple,
            TerminalSelectionMode::Word => PtySelectionMode::Word,
            TerminalSelectionMode::Line => PtySelectionMode::Line,
            TerminalSelectionMode::Block => PtySelectionMode::Block,
        };
        self.engine
            .start_selection(viewport_row, col, right_half, mapped);
    }

    fn update_selection(&mut self, viewport_row: usize, col: usize, right_half: bool) -> bool {
        self.engine.update_selection(viewport_row, col, right_half)
    }

    fn select_all(&mut self) -> bool {
        self.engine.select_all()
    }

    fn selected_text(&self) -> Option<String> {
        self.engine.selected_text()
    }

    fn handle_key_down(&mut self, keystroke: &Keystroke, _cx: &mut Context<TerminalView>) -> bool {
        let pty_key = PtyKeystroke {
            key: keystroke.key.as_str(),
            key_char: keystroke.key_char.as_deref(),
            modifiers: PtyModifiers {
                shift: keystroke.modifiers.shift,
                alt: keystroke.modifiers.alt,
                control: keystroke.modifiers.control,
                platform: keystroke.modifiers.platform,
            },
        };
        self.engine.handle_key_down(&pty_key)
    }

    fn commit_text(&mut self, text: &str, _cx: &mut Context<TerminalView>) {
        self.engine.write_bytes(text.as_bytes().to_vec());
    }

    fn paste_text(&mut self, text: &str, _cx: &mut Context<TerminalView>) {
        let bytes = encode_paste_bytes(text, self.engine.is_bracketed_paste());
        self.engine.write_bytes(bytes);
    }

    fn write_bytes(&mut self, bytes: Vec<u8>) {
        self.engine.write_bytes(bytes);
    }

    fn clear(&mut self, _cx: &mut Context<TerminalView>) {
        self.engine.clear();
    }

    fn restart(&mut self, cx: &mut Context<TerminalView>) {
        let rx = self.engine.restart();
        self.attach_receiver(rx, cx);
    }

    fn drain_events(&mut self, cx: &mut Context<TerminalView>) {
        #[cfg(test)]
        let events: Vec<PtyEvent> = {
            let mut events = Vec::new();
            if let Some(rx) = &mut self.test_event_rx {
                while let Ok(event) = rx.try_recv() {
                    events.push(event);
                }
            }
            events
        };
        #[cfg(not(test))]
        let events: Vec<PtyEvent> = self.pending_events.borrow_mut().drain(..).collect();

        for event in events {
            self.handle_event(event, cx);
        }
    }

    fn searchable_lines(&self) -> Vec<(i32, String)> {
        self.engine.searchable_lines()
    }

    fn scroll_to_line(&mut self, grid_line: i32) -> bool {
        self.engine.scroll_to_line(grid_line)
    }

    fn hyperlink_at(&self, viewport_row: usize, col: usize) -> Option<String> {
        self.engine.hyperlink_at(viewport_row, col)
    }

    fn viewport_line_text(&self, viewport_row: usize) -> Option<String> {
        self.engine.viewport_line_text(viewport_row)
    }

    fn command_marks(&self) -> Vec<crate::backend::TerminalCommandMark> {
        self.engine
            .command_marks()
            .iter()
            .map(|m| crate::backend::TerminalCommandMark {
                line: m.line,
                exit_code: m.exit_code,
                duration_ms: m.duration_ms,
            })
            .collect()
    }

    fn jump_to_prompt(&mut self, delta: i32) -> bool {
        self.engine.jump_to_adjacent_prompt(delta)
    }

    fn screen_text(&self) -> String {
        self.engine.screen_text()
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

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::PluginHost;

    #[gpui_kit::test]
    fn terminal_plugin_with_pty_factory_registers_backend_service(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut host = PluginHost::new();
        host.register(Rc::new(
            crate::TerminalPlugin::new().with_backend_factory(Rc::new(PtyTerminalFactory)),
        ));
        cx.update(|cx| {
            host.mount_all(cx)
                .expect("mount terminal plugin with pty backend");
        });
        assert!(host.services().get::<crate::TerminalBackendKey>().is_some());
    }
}
