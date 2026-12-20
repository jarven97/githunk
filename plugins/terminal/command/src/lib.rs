//! Cross-platform command-executor terminal backend plugin (`githunk-plugin-terminal-command`).
//!
//! Backs `githunk-terminal`'s shared GPUI `TerminalView` / `TerminalElement` UI
//! with any [`AsyncTerminalExecutor`] (e.g. `githunk-server` RPC or the Demo
//! shell executor) and self-registers [`TerminalBackendKey`] during `on_mount`.

mod grid;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_backend::AsyncTerminalExecutor;
use githunk_plugin_api::{
    ActivationPolicy, PluginError, PluginManifest, PluginRegistrar, WorkbenchPlugin,
};
use githunk_terminal::{
    DEFAULT_COLUMNS, DEFAULT_ROWS, TerminalBackend, TerminalBackendFactory, TerminalBackendKey,
    TerminalRenderSnapshot, TerminalScrollCommand, TerminalSelectionMode, TerminalView,
    TerminalViewEvent,
};
use gpui_kit::component::ThemeColor;
use gpui_kit::{App, Context, Keystroke, Pixels, Size};

use grid::{CommandTerminalGrid, OutputTone, PromptRenderState, VisualPoint};

const MAX_HISTORY_ENTRIES: usize = 200;

struct CommandState {
    initial_dir: PathBuf,
    cwd: PathBuf,
    title: String,
    executor: Option<Rc<dyn AsyncTerminalExecutor>>,
    grid: CommandTerminalGrid,
    input: String,
    cursor: usize,
    history: Vec<String>,
    history_index: Option<usize>,
    history_draft: String,
    running_command: Option<String>,
    command_generation: u64,
    last_exit_code: Option<i32>,
    selection_anchor: Option<VisualPoint>,
}

impl CommandState {
    fn prompt_prefix(&self) -> String {
        let short_dir = dir_display_name(&self.cwd);
        format!("{short_dir} $")
    }

    fn prompt_state<'a>(&'a self, prompt: &'a str) -> PromptRenderState<'a> {
        PromptRenderState {
            prompt,
            prompt_error: matches!(self.last_exit_code, Some(code) if code != 0),
            input: &self.input,
            cursor_chars: self.cursor,
            running_command: self.running_command.as_deref(),
        }
    }

    fn push_banner(&mut self) {
        let mode = if self.executor.is_some() {
            "Terminal"
        } else {
            "Terminal (not connected)"
        };
        self.grid.push_plain_line(
            OutputTone::System,
            &format!(
                "{mode} — cwd: {}  (Enter: run, Up/Down: history, Ctrl+L: clear)",
                self.cwd.display()
            ),
        );
    }

    fn insert_text(&mut self, text: &str) {
        let clean = text.replace('\r', "");
        if clean.is_empty() {
            return;
        }
        self.history_index = None;
        let byte_idx = char_to_byte_idx(&self.input, self.cursor);
        self.input.insert_str(byte_idx, &clean);
        self.cursor += clean.chars().count();
        self.grid.clear_selection();
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.history_index = None;
        let end = char_to_byte_idx(&self.input, self.cursor);
        let start = char_to_byte_idx(&self.input, self.cursor - 1);
        self.input.replace_range(start..end, "");
        self.cursor -= 1;
    }

    fn delete_forward(&mut self) {
        let char_len = self.input.chars().count();
        if self.cursor >= char_len {
            return;
        }
        self.history_index = None;
        let start = char_to_byte_idx(&self.input, self.cursor);
        let end = char_to_byte_idx(&self.input, self.cursor + 1);
        self.input.replace_range(start..end, "");
    }

    fn navigate_history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_index {
            None => {
                self.history_draft = self.input.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(idx) => idx - 1,
        };
        self.history_index = Some(next_idx);
        self.input = self.history[next_idx].clone();
        self.cursor = self.input.chars().count();
    }

    fn navigate_history_down(&mut self) {
        let Some(idx) = self.history_index else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_index = None;
            self.input = std::mem::take(&mut self.history_draft);
        } else {
            let next_idx = idx + 1;
            self.history_index = Some(next_idx);
            self.input = self.history[next_idx].clone();
        }
        self.cursor = self.input.chars().count();
    }

    fn clear(&mut self) {
        self.grid.clear();
        self.selection_anchor = None;
    }

    fn restart(&mut self) {
        self.cwd = self.initial_dir.clone();
        self.command_generation = self.command_generation.wrapping_add(1);
        self.running_command = None;
        self.last_exit_code = None;
        self.input.clear();
        self.cursor = 0;
        self.history_index = None;
        self.history_draft.clear();
        self.grid.clear();
        self.title = dir_display_name(&self.cwd);
        self.push_banner();
        self.grid.scroll_to_bottom();
        self.selection_anchor = None;
    }
}

/// [`TerminalBackend`] backed by [`AsyncTerminalExecutor`] + [`CommandTerminalGrid`].
pub struct CommandTerminalBackend {
    state: Rc<RefCell<CommandState>>,
    cached_cwd: PathBuf,
    cached_title: String,
}

impl CommandTerminalBackend {
    pub fn new(working_dir: PathBuf, executor: Option<Rc<dyn AsyncTerminalExecutor>>) -> Self {
        let title = dir_display_name(&working_dir);
        let mut state = CommandState {
            initial_dir: working_dir.clone(),
            cwd: working_dir.clone(),
            title: title.clone(),
            executor,
            grid: CommandTerminalGrid::new(DEFAULT_COLUMNS, DEFAULT_ROWS),
            input: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_index: None,
            history_draft: String::new(),
            running_command: None,
            command_generation: 0,
            last_exit_code: None,
            selection_anchor: None,
        };
        state.push_banner();
        Self {
            state: Rc::new(RefCell::new(state)),
            cached_cwd: working_dir,
            cached_title: title,
        }
    }

    fn sync_cached_metadata(&mut self) {
        let state = self.state.borrow();
        if self.cached_cwd != state.cwd {
            self.cached_cwd = state.cwd.clone();
        }
        if self.cached_title != state.title {
            self.cached_title = state.title.clone();
        }
    }

    fn submit_command(&mut self, cx: &mut Context<TerminalView>) {
        let spawn_args = {
            let mut state = self.state.borrow_mut();
            if state.running_command.is_some() {
                return;
            }
            let command = state.input.trim().to_owned();
            let prompt = state.prompt_prefix();
            let prompt_error = matches!(state.last_exit_code, Some(code) if code != 0);
            state
                .grid
                .push_prompt_command_line(&prompt, prompt_error, &command);
            state.input.clear();
            state.cursor = 0;
            state.history_index = None;
            state.history_draft.clear();
            state.grid.clear_selection();

            if command.is_empty() {
                state.grid.scroll_to_bottom();
                return;
            }

            if state.history.last().is_none_or(|prev| prev != &command) {
                state.history.push(command.clone());
                if state.history.len() > MAX_HISTORY_ENTRIES {
                    let excess = state.history.len() - MAX_HISTORY_ENTRIES;
                    state.history.drain(0..excess);
                }
            }

            match command.as_str() {
                "clear" | "cls" => {
                    state.clear();
                    return;
                }
                "reset" => {
                    state.restart();
                    return;
                }
                _ => {}
            }

            let Some(executor) = state.executor.clone() else {
                state.grid.push_plain_line(
                    OutputTone::Stderr,
                    "No active terminal backend. Connect to a githunk-server or open Demo mode.",
                );
                state.last_exit_code = Some(1);
                state.grid.scroll_to_bottom();
                return;
            };

            let cwd = state.cwd.clone();
            let short_cmd = command.split_whitespace().next().unwrap_or("sh").to_owned();
            state.command_generation = state.command_generation.wrapping_add(1);
            let generation = state.command_generation;
            state.running_command = Some(command.clone());
            state.title = format!("{short_cmd} — {}", dir_display_name(&state.cwd));
            state.grid.scroll_to_bottom();
            Some((executor, cwd, command, generation))
        };
        self.sync_cached_metadata();

        let Some((executor, cwd, command, generation)) = spawn_args else {
            return;
        };
        let state_rc = Rc::clone(&self.state);
        cx.spawn(async move |this, cx| {
            let result = executor.run_command(cwd, command).await;
            let _ = this.update(cx, |view, cx| {
                let mut state = state_rc.borrow_mut();
                if state.command_generation != generation {
                    return;
                }
                state.running_command = None;
                match result {
                    Ok(out) => {
                        if !out.cwd.is_empty() {
                            state.cwd = PathBuf::from(&out.cwd);
                        }
                        state.last_exit_code = Some(out.exit_code);
                        if !out.stdout.is_empty() {
                            state.grid.push_ansi_block(
                                OutputTone::Stdout,
                                out.stdout.trim_end_matches('\n'),
                            );
                        }
                        if !out.stderr.is_empty() {
                            state.grid.push_ansi_block(
                                OutputTone::Stderr,
                                out.stderr.trim_end_matches('\n'),
                            );
                        }
                        if out.truncated {
                            state.grid.push_plain_line(
                                OutputTone::System,
                                "[output truncated at 256 KiB]",
                            );
                        }
                        if out.exit_code != 0 {
                            state.grid.push_plain_line(
                                OutputTone::System,
                                &format!("[exited with code {}]", out.exit_code),
                            );
                        }
                    }
                    Err(err) => {
                        state.last_exit_code = Some(1);
                        state
                            .grid
                            .push_plain_line(OutputTone::Stderr, &err.to_string());
                    }
                }
                state.title = dir_display_name(&state.cwd);
                state.grid.scroll_to_bottom();
                drop(state);
                view.emit_view_event(TerminalViewEvent::CommandFinished, cx);
                view.notify_backend_dirty(cx);
            });
        })
        .detach();
    }
}

impl TerminalBackend for CommandTerminalBackend {
    fn working_dir(&self) -> &Path {
        &self.cached_cwd
    }

    fn shell_name(&self) -> &str {
        "sh"
    }

    fn title(&self) -> Option<&str> {
        Some(&self.cached_title)
    }

    fn running_child_commands(&self) -> Vec<String> {
        self.state
            .borrow()
            .running_command
            .iter()
            .cloned()
            .collect()
    }

    fn set_executor(&mut self, executor: Option<Rc<dyn AsyncTerminalExecutor>>) {
        self.state.borrow_mut().executor = executor;
    }

    fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        _cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        self.sync_cached_metadata();
        let mut state = self.state.borrow_mut();
        state.grid.resize(cols as usize, rows as usize);
        let prompt = state.prompt_prefix();
        let prompt_error = matches!(state.last_exit_code, Some(code) if code != 0);
        let input = state.input.clone();
        let cursor_chars = state.cursor;
        let running = state.running_command.clone();
        let prompt_state = PromptRenderState {
            prompt: &prompt,
            prompt_error,
            input: &input,
            cursor_chars,
            running_command: running.as_deref(),
        };
        Some(
            state
                .grid
                .render_snapshot(cols as usize, rows as usize, colors, &prompt_state),
        )
    }

    fn cursor_viewport_position(&self) -> (usize, usize) {
        self.state.borrow().grid.cursor_viewport_position()
    }

    fn history_size(&self) -> usize {
        self.state.borrow().grid.history_size()
    }

    fn screen_lines(&self) -> usize {
        self.state.borrow().grid.rows()
    }

    fn screen_cols(&self) -> usize {
        self.state.borrow().grid.cols()
    }

    fn display_offset(&self) -> usize {
        self.state.borrow().grid.display_offset()
    }

    fn scroll(&mut self, cmd: TerminalScrollCommand) -> bool {
        let mut state = self.state.borrow_mut();
        match cmd {
            TerminalScrollCommand::Delta(lines) => state.grid.scroll_display_delta(lines),
            TerminalScrollCommand::PageUp => {
                let page = state.grid.rows().max(1) as i32;
                state.grid.scroll_display_delta(page)
            }
            TerminalScrollCommand::PageDown => {
                let page = state.grid.rows().max(1) as i32;
                state.grid.scroll_display_delta(-page)
            }
            TerminalScrollCommand::Top => {
                let top = state.grid.history_size();
                state.grid.scroll_to_display_offset(top)
            }
            TerminalScrollCommand::Bottom => state.grid.scroll_to_bottom(),
            TerminalScrollCommand::Offset(offset) => state.grid.scroll_to_display_offset(offset),
        }
    }

    fn has_selection(&self) -> bool {
        self.state.borrow().grid.has_selection()
    }

    fn clear_selection(&mut self) {
        let mut state = self.state.borrow_mut();
        state.grid.clear_selection();
        state.selection_anchor = None;
    }

    fn start_selection(
        &mut self,
        viewport_row: usize,
        col: usize,
        _right_half: bool,
        mode: TerminalSelectionMode,
    ) {
        let mut state = self.state.borrow_mut();
        let point = state.grid.viewport_to_visual_point(viewport_row, col);
        match mode {
            TerminalSelectionMode::Word => {
                let prompt = state.prompt_prefix();
                let prompt_error = matches!(state.last_exit_code, Some(code) if code != 0);
                let input = state.input.clone();
                let cursor_chars = state.cursor;
                let running = state.running_command.clone();
                let prompt_state = PromptRenderState {
                    prompt: &prompt,
                    prompt_error,
                    input: &input,
                    cursor_chars,
                    running_command: running.as_deref(),
                };
                state.grid.select_word_at(point, &prompt_state);
                state.selection_anchor = None;
            }
            TerminalSelectionMode::Line => {
                state.grid.select_line_at(point);
                state.selection_anchor = None;
            }
            TerminalSelectionMode::Simple => {
                state.grid.clear_selection();
                state.selection_anchor = Some(point);
            }
        }
    }

    fn update_selection(&mut self, viewport_row: usize, col: usize, _right_half: bool) -> bool {
        let mut state = self.state.borrow_mut();
        let Some(anchor) = state.selection_anchor else {
            return false;
        };
        let point = state.grid.viewport_to_visual_point(viewport_row, col);
        state.grid.update_selection(anchor, point)
    }

    fn select_all(&mut self) -> bool {
        let mut state = self.state.borrow_mut();
        let prompt = state.prompt_prefix();
        let prompt_error = matches!(state.last_exit_code, Some(code) if code != 0);
        let input = state.input.clone();
        let cursor_chars = state.cursor;
        let running = state.running_command.clone();
        let prompt_state = PromptRenderState {
            prompt: &prompt,
            prompt_error,
            input: &input,
            cursor_chars,
            running_command: running.as_deref(),
        };
        state.grid.select_all(&prompt_state)
    }

    fn selected_text(&self) -> Option<String> {
        let state = self.state.borrow();
        let prompt = state.prompt_prefix();
        let prompt_state = state.prompt_state(&prompt);
        state.grid.selected_text(&prompt_state)
    }

    fn handle_key_down(&mut self, ks: &Keystroke, cx: &mut Context<TerminalView>) -> bool {
        let ctrl = ks.modifiers.control;
        let cmd = ks.modifiers.platform;
        let alt = ks.modifiers.alt;
        let shift = ks.modifiers.shift;
        let key = ks.key.as_str();

        if ctrl && !cmd && !alt && !shift && key == "l" {
            self.clear(cx);
            return true;
        }

        if ctrl && !cmd && !alt && !shift && key == "c" {
            {
                let mut state = self.state.borrow_mut();
                if let Some(running) = state.running_command.take() {
                    state.command_generation = state.command_generation.wrapping_add(1);
                    state.grid.push_plain_line(
                        OutputTone::System,
                        &format!("^C (detached from '{running}')"),
                    );
                    state.title = dir_display_name(&state.cwd);
                } else {
                    let prompt = state.prompt_prefix();
                    let prompt_error = matches!(state.last_exit_code, Some(code) if code != 0);
                    let line = format!("{}^C", state.input);
                    state
                        .grid
                        .push_prompt_command_line(&prompt, prompt_error, &line);
                    state.input.clear();
                    state.cursor = 0;
                    state.history_index = None;
                }
                state.grid.scroll_to_bottom();
            }
            self.sync_cached_metadata();
            return true;
        }

        if shift && !ctrl && !alt && !cmd {
            let cmd = match key {
                "pageup" => Some(TerminalScrollCommand::PageUp),
                "pagedown" => Some(TerminalScrollCommand::PageDown),
                "home" => Some(TerminalScrollCommand::Top),
                "end" => Some(TerminalScrollCommand::Bottom),
                _ => None,
            };
            if let Some(scroll_cmd) = cmd {
                self.scroll(scroll_cmd);
                return true;
            }
        }

        match key {
            "enter" => {
                self.submit_command(cx);
                true
            }
            "backspace" => {
                let mut state = self.state.borrow_mut();
                state.backspace();
                state.grid.scroll_to_bottom();
                true
            }
            "delete" => {
                let mut state = self.state.borrow_mut();
                state.delete_forward();
                state.grid.scroll_to_bottom();
                true
            }
            "left" => {
                let mut state = self.state.borrow_mut();
                if state.cursor > 0 {
                    state.cursor -= 1;
                }
                true
            }
            "right" => {
                let mut state = self.state.borrow_mut();
                let len = state.input.chars().count();
                if state.cursor < len {
                    state.cursor += 1;
                }
                true
            }
            "home" => {
                self.state.borrow_mut().cursor = 0;
                true
            }
            "end" => {
                let mut state = self.state.borrow_mut();
                state.cursor = state.input.chars().count();
                true
            }
            "up" => {
                let mut state = self.state.borrow_mut();
                state.navigate_history_up();
                state.grid.scroll_to_bottom();
                true
            }
            "down" => {
                let mut state = self.state.borrow_mut();
                state.navigate_history_down();
                state.grid.scroll_to_bottom();
                true
            }
            _ => {
                if !ctrl
                    && !cmd
                    && !alt
                    && let Some(ch) = ks.key_char.as_deref()
                    && !ch.is_empty()
                    && !ch.chars().all(char::is_control)
                {
                    let mut state = self.state.borrow_mut();
                    state.insert_text(ch);
                    state.grid.scroll_to_bottom();
                    return true;
                }
                false
            }
        }
    }

    fn commit_text(&mut self, text: &str, _cx: &mut Context<TerminalView>) {
        self.state.borrow_mut().insert_text(text);
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<TerminalView>) {
        let sanitized = text.replace('\r', "");
        if sanitized.contains('\n') {
            for (idx, part) in sanitized.split('\n').enumerate() {
                if idx > 0 {
                    self.submit_command(cx);
                }
                self.state.borrow_mut().insert_text(part);
            }
        } else {
            self.state.borrow_mut().insert_text(&sanitized);
        }
    }

    fn write_bytes(&mut self, bytes: Vec<u8>) {
        if let Ok(text) = String::from_utf8(bytes) {
            self.state.borrow_mut().insert_text(&text);
        }
    }

    fn clear(&mut self, _cx: &mut Context<TerminalView>) {
        self.state.borrow_mut().clear();
    }

    fn restart(&mut self, _cx: &mut Context<TerminalView>) {
        self.state.borrow_mut().restart();
        self.sync_cached_metadata();
    }

    fn screen_text(&self) -> String {
        let state = self.state.borrow();
        let prompt = state.prompt_prefix();
        let prompt_state = state.prompt_state(&prompt);
        state.grid.screen_text(&prompt_state)
    }
}

/// [`TerminalBackendFactory`] producing [`CommandTerminalBackend`] instances.
#[derive(Default)]
pub struct CommandTerminalFactory;

impl TerminalBackendFactory for CommandTerminalFactory {
    fn create(
        &self,
        working_dir: PathBuf,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        _cx: &mut Context<TerminalView>,
    ) -> Box<dyn TerminalBackend> {
        Box::new(CommandTerminalBackend::new(working_dir, executor))
    }
}

/// Built-in [`WorkbenchPlugin`] that self-registers [`CommandTerminalFactory`]
/// under [`TerminalBackendKey`] in `ServiceRegistry`.
#[derive(Default)]
pub struct CommandTerminalPlugin;

impl CommandTerminalPlugin {
    pub const ID: &'static str = "githunk.terminal.command";

    pub fn new() -> Self {
        Self
    }
}

impl WorkbenchPlugin for CommandTerminalPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Command Terminal Backend".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Command Terminal Backend",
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
        registrar.provide_service::<TerminalBackendKey>(Rc::new(CommandTerminalFactory));
        Ok(())
    }
}

fn dir_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(byte_idx, _)| byte_idx)
        .unwrap_or(s.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::PluginHost;

    #[gpui_kit::test]
    fn command_terminal_plugin_self_registers_backend_service(cx: &mut gpui_kit::TestAppContext) {
        let mut host = PluginHost::new();
        host.register(Rc::new(CommandTerminalPlugin::new()));
        cx.update(|cx| {
            host.mount_all(cx).expect("mount command terminal plugin");
        });
        assert!(host.services().get::<TerminalBackendKey>().is_some());
    }
}
