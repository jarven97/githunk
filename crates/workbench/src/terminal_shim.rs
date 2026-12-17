#[cfg(not(target_family = "wasm"))]
pub use githunk_terminal::{TerminalView, TerminalViewEvent};

#[cfg(target_family = "wasm")]
mod wasm_terminal {
    use std::path::PathBuf;
    use std::rc::Rc;

    use githunk_backend::AsyncTerminalExecutor;
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        ClipboardItem, Context, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent,
        MouseButton, MouseDownEvent, Render, ScrollHandle, Window, div, px,
    };

    const MAX_SCROLLBACK_LINES: usize = 2000;
    const MAX_HISTORY_ENTRIES: usize = 200;

    #[derive(Clone, Debug)]
    pub enum TerminalViewEvent {
        CommandFinished,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum OutputTone {
        Prompt,
        Stdout,
        Stderr,
        System,
    }

    #[derive(Clone, Debug)]
    struct TerminalLine {
        tone: OutputTone,
        text: String,
    }

    /// Interactive GPUI terminal view for `wasm32-unknown-unknown` that mirrors
    /// Desktop's multi-tab integrated terminal UX (direct typing, Enter execution,
    /// Up/Down history, Ctrl+C/Ctrl+L, copy/paste, scrollback, clear, restart)
    /// backed by either `githunk-server`'s sandboxed `RunTerminalCommand` RPC or
    /// the in-memory Demo shell executor.
    pub struct TerminalView {
        focus_handle: FocusHandle,
        scroll_handle: ScrollHandle,
        visible: bool,
        initial_dir: PathBuf,
        cwd: PathBuf,
        title: String,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        lines: Vec<TerminalLine>,
        input: String,
        cursor: usize,
        history: Vec<String>,
        history_index: Option<usize>,
        history_draft: String,
        running_command: Option<String>,
        command_generation: u64,
        last_exit_code: Option<i32>,
    }

    impl TerminalView {
        pub fn new(working_dir: PathBuf, cx: &mut Context<Self>) -> Self {
            Self::new_with_executor(working_dir, None, cx)
        }

        pub fn new_with_executor(
            working_dir: PathBuf,
            executor: Option<Rc<dyn AsyncTerminalExecutor>>,
            cx: &mut Context<Self>,
        ) -> Self {
            let title = dir_display_name(&working_dir);
            let mut view = Self {
                focus_handle: cx.focus_handle(),
                scroll_handle: ScrollHandle::new(),
                visible: false,
                initial_dir: working_dir.clone(),
                cwd: working_dir,
                title,
                executor,
                lines: Vec::new(),
                input: String::new(),
                cursor: 0,
                history: Vec::new(),
                history_index: None,
                history_draft: String::new(),
                running_command: None,
                command_generation: 0,
                last_exit_code: None,
            };
            view.push_banner();
            view
        }

        pub fn set_executor(
            &mut self,
            executor: Option<Rc<dyn AsyncTerminalExecutor>>,
            cx: &mut Context<Self>,
        ) {
            self.executor = executor;
            cx.notify();
        }

        pub fn is_visible(&self) -> bool {
            self.visible
        }

        pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
            if self.visible != visible {
                self.visible = visible;
                cx.notify();
            }
        }

        pub fn display_title(&self) -> &str {
            &self.title
        }

        pub fn shell_pid(&self) -> Option<u32> {
            None
        }

        pub fn running_child_commands(&self) -> Vec<String> {
            self.running_command.iter().cloned().collect()
        }

        pub fn running_child_commands_for_pids(_parent_pids: &[u32]) -> Vec<String> {
            Vec::new()
        }

        pub fn restart(&mut self, cx: &mut Context<Self>) {
            self.cwd = self.initial_dir.clone();
            self.command_generation = self.command_generation.wrapping_add(1);
            self.running_command = None;
            self.last_exit_code = None;
            self.input.clear();
            self.cursor = 0;
            self.history_index = None;
            self.history_draft.clear();
            self.lines.clear();
            self.title = dir_display_name(&self.cwd);
            self.push_banner();
            self.scroll_to_bottom();
            cx.notify();
        }

        pub fn clear(&mut self, cx: &mut Context<Self>) {
            self.lines.clear();
            cx.notify();
        }

        fn push_banner(&mut self) {
            let mode = if self.executor.is_some() {
                "Web Terminal"
            } else {
                "Web Terminal (not connected)"
            };
            self.push_line(
                OutputTone::System,
                format!(
                    "{mode} — cwd: {}  (Enter: run, Up/Down: history, Ctrl+L: clear)",
                    self.cwd.display()
                ),
            );
        }

        fn push_line(&mut self, tone: OutputTone, text: String) {
            self.lines.push(TerminalLine { tone, text });
            if self.lines.len() > MAX_SCROLLBACK_LINES {
                let excess = self.lines.len() - MAX_SCROLLBACK_LINES;
                self.lines.drain(0..excess);
            }
        }

        fn push_block(&mut self, tone: OutputTone, text: &str) {
            for line in text.split('\n') {
                let cleaned = super::strip_ansi_escapes(line.trim_end_matches('\r'));
                self.push_line(tone, cleaned);
            }
        }

        fn scroll_to_bottom(&self) {
            self.scroll_handle.scroll_to_bottom();
        }

        fn prompt_prefix(&self) -> String {
            let short_dir = dir_display_name(&self.cwd);
            format!("{short_dir} $")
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

        fn submit_command(&mut self, cx: &mut Context<Self>) {
            if self.running_command.is_some() {
                return;
            }
            let command = self.input.trim().to_owned();
            let prompt = self.prompt_prefix();
            self.push_line(OutputTone::Prompt, format!("{prompt} {command}"));
            self.input.clear();
            self.cursor = 0;
            self.history_index = None;
            self.history_draft.clear();

            if command.is_empty() {
                self.scroll_to_bottom();
                cx.notify();
                return;
            }

            if self.history.last().is_none_or(|prev| prev != &command) {
                self.history.push(command.clone());
                if self.history.len() > MAX_HISTORY_ENTRIES {
                    let excess = self.history.len() - MAX_HISTORY_ENTRIES;
                    self.history.drain(0..excess);
                }
            }

            match command.as_str() {
                "clear" | "cls" => {
                    self.clear(cx);
                    return;
                }
                "reset" => {
                    self.restart(cx);
                    return;
                }
                _ => {}
            }

            let Some(executor) = self.executor.clone() else {
                self.push_line(
                    OutputTone::Stderr,
                    "No active terminal backend. Connect to a githunk-server or open Demo mode."
                        .to_owned(),
                );
                self.last_exit_code = Some(1);
                self.scroll_to_bottom();
                cx.notify();
                return;
            };

            let cwd = self.cwd.clone();
            let short_cmd = command.split_whitespace().next().unwrap_or("sh").to_owned();
            self.command_generation = self.command_generation.wrapping_add(1);
            let generation = self.command_generation;
            self.running_command = Some(command.clone());
            self.title = format!("{short_cmd} — {}", dir_display_name(&self.cwd));
            self.scroll_to_bottom();
            cx.notify();

            cx.spawn(async move |this, cx| {
                let result = executor.run_command(cwd, command).await;
                let _ = this.update(cx, |view, cx| {
                    if view.command_generation != generation {
                        return;
                    }
                    view.running_command = None;
                    match result {
                        Ok(out) => {
                            if !out.cwd.is_empty() {
                                view.cwd = PathBuf::from(&out.cwd);
                            }
                            view.last_exit_code = Some(out.exit_code);
                            if !out.stdout.is_empty() {
                                view.push_block(
                                    OutputTone::Stdout,
                                    out.stdout.trim_end_matches('\n'),
                                );
                            }
                            if !out.stderr.is_empty() {
                                view.push_block(
                                    OutputTone::Stderr,
                                    out.stderr.trim_end_matches('\n'),
                                );
                            }
                            if out.truncated {
                                view.push_line(
                                    OutputTone::System,
                                    "[output truncated at 256 KiB]".to_owned(),
                                );
                            }
                            if out.exit_code != 0 {
                                view.push_line(
                                    OutputTone::System,
                                    format!("[exited with code {}]", out.exit_code),
                                );
                            }
                        }
                        Err(err) => {
                            view.last_exit_code = Some(1);
                            view.push_line(OutputTone::Stderr, err.to_string());
                        }
                    }
                    view.title = dir_display_name(&view.cwd);
                    view.scroll_to_bottom();
                    cx.emit(TerminalViewEvent::CommandFinished);
                    cx.notify();
                });
            })
            .detach();
        }

        fn copy_all_output(&self, cx: &mut Context<Self>) {
            let text: String = self
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }

        fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
            if let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                let first_line = text.lines().next().unwrap_or_default();
                self.insert_text(first_line);
                cx.notify();
            }
        }

        fn handle_key_down(
            &mut self,
            event: &KeyDownEvent,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let ks = &event.keystroke;
            let key = ks.key.as_str();
            let ctrl = ks.modifiers.control;
            let cmd = ks.modifiers.platform;
            let alt = ks.modifiers.alt;

            if ctrl && !cmd && !alt {
                match key {
                    "c" => {
                        let prompt = self.prompt_prefix();
                        let line = format!("{prompt} {}^C", self.input);
                        self.push_line(OutputTone::Prompt, line);
                        self.input.clear();
                        self.cursor = 0;
                        self.history_index = None;
                        self.command_generation = self.command_generation.wrapping_add(1);
                        self.running_command = None;
                        self.title = dir_display_name(&self.cwd);
                        self.scroll_to_bottom();
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    "l" => {
                        self.clear(cx);
                        cx.stop_propagation();
                        return;
                    }
                    "a" => {
                        self.cursor = 0;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    "e" => {
                        self.cursor = self.input.chars().count();
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    "u" => {
                        self.input.clear();
                        self.cursor = 0;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    _ => {}
                }
            }

            if (cmd || (ctrl && ks.modifiers.shift)) && key == "v" {
                self.paste_from_clipboard(cx);
                cx.stop_propagation();
                return;
            }
            if (cmd || (ctrl && ks.modifiers.shift)) && key == "c" {
                self.copy_all_output(cx);
                cx.stop_propagation();
                return;
            }

            match key {
                "enter" => {
                    self.submit_command(cx);
                    cx.stop_propagation();
                }
                "backspace" => {
                    self.backspace();
                    cx.notify();
                    cx.stop_propagation();
                }
                "delete" => {
                    self.delete_forward();
                    cx.notify();
                    cx.stop_propagation();
                }
                "left" => {
                    self.cursor = self.cursor.saturating_sub(1);
                    cx.notify();
                    cx.stop_propagation();
                }
                "right" => {
                    let len = self.input.chars().count();
                    if self.cursor < len {
                        self.cursor += 1;
                    }
                    cx.notify();
                    cx.stop_propagation();
                }
                "home" => {
                    self.cursor = 0;
                    cx.notify();
                    cx.stop_propagation();
                }
                "end" => {
                    self.cursor = self.input.chars().count();
                    cx.notify();
                    cx.stop_propagation();
                }
                "up" => {
                    self.navigate_history_up();
                    cx.notify();
                    cx.stop_propagation();
                }
                "down" => {
                    self.navigate_history_down();
                    cx.notify();
                    cx.stop_propagation();
                }
                _ => {
                    if !ctrl && !cmd && !alt {
                        if let Some(ch) = ks.key_char.as_deref()
                            && !ch.is_empty()
                            && !ch.chars().all(char::is_control)
                        {
                            self.insert_text(ch);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                }
            }
        }
    }

    fn dir_display_name(path: &PathBuf) -> String {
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

    impl EventEmitter<TerminalViewEvent> for TerminalView {}

    impl Focusable for TerminalView {
        fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
            self.focus_handle.clone()
        }
    }

    impl Render for TerminalView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.theme();
            let bg = theme.background;
            let fg = theme.foreground;
            let muted = theme.muted_foreground;
            let accent = theme.primary;
            let danger = theme.danger;
            let mono = theme.mono_font_family.clone();
            let focused = self.focus_handle.is_focused(window);
            let prompt = self.prompt_prefix();

            let split_byte = char_to_byte_idx(&self.input, self.cursor);
            let (before_cursor, after_cursor) = self.input.split_at(split_byte);
            let before_str = before_cursor.to_owned();
            let after_str = after_cursor.to_owned();

            let running = self.running_command.clone();
            let status_color = match self.last_exit_code {
                Some(0) | None => accent,
                Some(_) => danger,
            };

            div()
                .id("web-terminal-view")
                .track_focus(&self.focus_handle)
                .key_context("Terminal")
                .size_full()
                .bg(bg)
                .text_color(fg)
                .font_family(mono)
                .text_xs()
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event: &MouseDownEvent, window, cx| {
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(Self::handle_key_down))
                .child(
                    div()
                        .id("web-terminal-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll_handle)
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(self.lines.iter().map(|line| {
                            let color = match line.tone {
                                OutputTone::Prompt => accent,
                                OutputTone::Stdout => fg,
                                OutputTone::Stderr => danger,
                                OutputTone::System => muted,
                            };
                            div()
                                .w_full()
                                .text_color(color)
                                .whitespace_nowrap()
                                .child(line.text.clone())
                        }))
                        .child(if let Some(cmd) = running {
                            div()
                                .w_full()
                                .text_color(muted)
                                .child(format!("Running: {cmd} ..."))
                        } else {
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_color(status_color)
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child(prompt),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .child(before_str)
                                        .child(
                                            div()
                                                .w(px(7.0))
                                                .h(px(14.0))
                                                .when(focused, |el| el.bg(accent))
                                                .when(!focused, |el| {
                                                    el.border_1().border_color(muted)
                                                }),
                                        )
                                        .child(after_str),
                                )
                        }),
                )
        }
    }
}

#[cfg(target_family = "wasm")]
pub use wasm_terminal::{TerminalView, TerminalViewEvent};

/// Strips common ANSI CSI (`\x1b[...`), OSC (`\x1b]...\x07` / `\x1b\\`), and
/// two-byte ESC sequences so colored CLI output renders cleanly in the Web
/// terminal without raw escape garbage.
#[allow(dead_code)]
pub(crate) fn strip_ansi_escapes(input: &str) -> String {
    if !input.as_bytes().contains(&0x1b) {
        return input.to_owned();
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            match bytes[i] {
                b'[' => {
                    i += 1;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                }
                b']' => {
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {
                    i += 1;
                }
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::strip_ansi_escapes;

    #[test]
    fn strip_ansi_escapes_removes_csi_and_osc_sequences() {
        let colored = "\x1b[32mM\x1b[0m src/lib.rs\x1b]0;title\x07";
        assert_eq!(strip_ansi_escapes(colored), "M src/lib.rs");
        assert_eq!(strip_ansi_escapes("plain text"), "plain text");
        let osc_st = "hello \x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\";
        assert_eq!(strip_ansi_escapes(osc_st), "hello link");
    }
}
