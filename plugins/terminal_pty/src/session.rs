use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct GridDimensions {
    pub(super) columns: usize,
    pub(super) screen_lines: usize,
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

pub(super) type EventSender = futures::channel::mpsc::UnboundedSender<PtyEvent>;
pub type PtyEventReceiver = futures::channel::mpsc::UnboundedReceiver<PtyEvent>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PtyThemeColors {
    pub(super) fg: PtyRgb,
    pub(super) bg: PtyRgb,
    pub(super) cursor: PtyRgb,
}

impl Default for PtyThemeColors {
    fn default() -> Self {
        Self {
            fg: PtyRgb {
                r: 0xd4,
                g: 0xd4,
                b: 0xd4,
            },
            bg: PtyRgb {
                r: 0x1e,
                g: 0x1e,
                b: 0x1e,
            },
            cursor: PtyRgb {
                r: 0x56,
                g: 0x9c,
                b: 0xd6,
            },
        }
    }
}

#[derive(Clone)]
pub(super) struct TerminalEventProxy {
    pub(super) tx: EventSender,
    pub(super) wakeup_pending: Arc<std::sync::atomic::AtomicBool>,
    pub(super) theme_colors: Arc<std::sync::Mutex<PtyThemeColors>>,
}

impl TerminalEventProxy {
    pub(super) fn resolve_color_request(&self, index: usize) -> alacritty_terminal::vte::ansi::Rgb {
        let colors = self
            .theme_colors
            .lock()
            .map(|guard| *guard)
            .unwrap_or_default();
        let rgb = if index == NamedColor::Foreground as usize {
            colors.fg
        } else if index == NamedColor::Background as usize {
            colors.bg
        } else if index == NamedColor::Cursor as usize {
            colors.cursor
        } else if let Ok(idx) = u8::try_from(index)
            && let Some(indexed) = indexed_ansi_rgb(idx)
        {
            indexed
        } else {
            colors.fg
        };
        alacritty_terminal::vte::ansi::Rgb {
            r: rgb.r,
            g: rgb.g,
            b: rgb.b,
        }
    }
}

impl EventListener for TerminalEventProxy {
    fn send_event(&self, event: AlacEvent) {
        let mapped = match event {
            AlacEvent::Wakeup => {
                if self
                    .wakeup_pending
                    .swap(true, std::sync::atomic::Ordering::AcqRel)
                {
                    return;
                }
                PtyEvent::Wakeup
            }
            AlacEvent::Title(title) => PtyEvent::Title(title),
            AlacEvent::ResetTitle => PtyEvent::ResetTitle,
            AlacEvent::PtyWrite(text) => PtyEvent::PtyWrite(text),
            AlacEvent::ClipboardStore(_, text) => PtyEvent::ClipboardStore(text),
            AlacEvent::ColorRequest(index, formatter) => {
                let rgb = self.resolve_color_request(index);
                PtyEvent::PtyWrite(formatter(rgb))
            }
            AlacEvent::Exit => PtyEvent::Exit,
            AlacEvent::ChildExit(status) => match status.code() {
                Some(code) => PtyEvent::ChildExit(code),
                None => PtyEvent::Exit,
            },
            AlacEvent::Bell => PtyEvent::Bell,
            AlacEvent::MouseCursorDirty
            | AlacEvent::ClipboardLoad(_, _)
            | AlacEvent::TextAreaSizeRequest(_)
            | AlacEvent::CursorBlinkingChange => return,
        };
        let _ = self.tx.unbounded_send(mapped);
    }
}

pub(super) struct TerminalSession {
    pub(super) term: Arc<FairMutex<Term<TerminalEventProxy>>>,
    pub(super) tx: EventLoopSender,
    pub(super) shell_pid: Option<u32>,
    pub(super) wakeup_pending: Arc<std::sync::atomic::AtomicBool>,
    pub(super) io_thread:
        Option<JoinHandle<(EventLoop<tty::Pty, TerminalEventProxy>, EventLoopState)>>,
}

impl TerminalSession {
    pub(super) fn spawn(
        working_dir: &Path,
        theme_colors: Arc<std::sync::Mutex<PtyThemeColors>>,
    ) -> std::io::Result<(Self, PtyEventReceiver)> {
        let started = Instant::now();
        let (event_tx, event_rx) = futures::channel::mpsc::unbounded();
        let wakeup_pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let proxy = TerminalEventProxy {
            tx: event_tx,
            wakeup_pending: Arc::clone(&wakeup_pending),
            theme_colors: Arc::clone(&theme_colors),
        };
        let dimensions = GridDimensions {
            columns: DEFAULT_COLUMNS,
            screen_lines: DEFAULT_ROWS,
        };
        let term_config = Config {
            scrolling_history: DEFAULT_SCROLLBACK_LINES,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(
            term_config,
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
        #[cfg(unix)]
        let shell_pid = Some(pty.child().id());
        #[cfg(not(unix))]
        let shell_pid = None;
        let event_loop = EventLoop::new(term.clone(), proxy, pty, false, false)?;
        let tx = event_loop.channel();
        let io_thread = Some(event_loop.spawn());

        githunk_logger::app_log::timed(
            "terminal",
            "spawn",
            working_dir.display().to_string(),
            started,
        );
        Ok((
            Self {
                term,
                tx,
                shell_pid,
                wakeup_pending,
                io_thread,
            },
            event_rx,
        ))
    }

    pub(super) fn clear_wakeup_pending(&self) {
        self.wakeup_pending
            .store(false, std::sync::atomic::Ordering::Release);
    }

    /// Returns command names of active child processes spawned by this shell.
    pub(super) fn running_child_commands(&self) -> Vec<String> {
        let Some(shell_pid) = self.shell_pid else {
            return Vec::new();
        };
        running_child_commands_for_pids(&[shell_pid])
    }

    pub(super) fn write_bytes(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16, cell_width_px: f32, cell_height_px: f32) {
        let window_size = WindowSize {
            num_lines: rows,
            num_cols: cols,
            cell_width: cell_width_px.round().max(1.0) as u16,
            cell_height: cell_height_px.round().max(1.0) as u16,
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

#[cfg(not(target_os = "windows"))]
fn default_shell_program() -> Option<String> {
    #[cfg(any(test, feature = "test-support"))]
    {
        Some("/bin/sh".to_owned())
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.trim().is_empty())
            .or_else(|| {
                if Path::new("/bin/zsh").exists() {
                    Some("/bin/zsh".to_owned())
                } else {
                    Some("/bin/sh".to_owned())
                }
            })
    }
}

pub(super) fn default_shell_name() -> String {
    #[cfg(target_os = "windows")]
    {
        std::env::var("COMSPEC")
            .ok()
            .and_then(|path| {
                Path::new(&path)
                    .file_stem()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "powershell".to_owned())
    }
    #[cfg(not(target_os = "windows"))]
    {
        default_shell_program()
            .and_then(|program| {
                Path::new(&program)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "sh".to_owned())
    }
}

pub(super) fn default_shell() -> Option<Shell> {
    #[cfg(target_os = "windows")]
    {
        None
    }
    #[cfg(all(any(test, feature = "test-support"), not(target_os = "windows")))]
    {
        default_shell_program().map(|program| Shell::new(program, Vec::new()))
    }
    #[cfg(all(not(any(test, feature = "test-support")), not(target_os = "windows")))]
    {
        default_shell_program().map(|program| Shell::new(program, vec!["-l".to_owned()]))
    }
}

pub(super) fn resolve_utf8_locale(value: Option<&str>) -> String {
    match value.map(str::trim) {
        Some(v)
            if !v.is_empty()
                && !v.eq_ignore_ascii_case("C")
                && !v.eq_ignore_ascii_case("POSIX") =>
        {
            v.to_owned()
        }
        _ => "en_US.UTF-8".to_owned(),
    }
}

pub(super) fn pty_options(working_dir: &Path) -> PtyOptions {
    let mut env = HashMap::new();
    env.insert("TERM".to_owned(), "xterm-256color".to_owned());
    env.insert("COLORTERM".to_owned(), "truecolor".to_owned());
    let lang = resolve_utf8_locale(std::env::var("LANG").ok().as_deref());
    let lc_ctype = resolve_utf8_locale(std::env::var("LC_CTYPE").ok().as_deref());
    env.insert("LANG".to_owned(), lang);
    env.insert("LC_CTYPE".to_owned(), lc_ctype);
    let clean_dir = githunk_util::path::windows_shell_path(working_dir);
    let working_directory = clean_dir.is_dir().then(|| clean_dir.clone()).or_else(|| {
        clean_dir
            .parent()
            .filter(|parent| parent.is_dir())
            .map(githunk_util::path::windows_shell_path)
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

pub fn running_child_commands_for_pids(parent_pids: &[u32]) -> Vec<String> {
    #[cfg(unix)]
    {
        child_commands_for_ppids(parent_pids)
    }
    #[cfg(target_os = "windows")]
    {
        windows_child_commands_for_ppids(parent_pids)
    }
    #[cfg(not(any(unix, target_os = "windows")))]
    {
        let _ = parent_pids;
        Vec::new()
    }
}

#[cfg(target_os = "windows")]
fn windows_child_commands_for_ppids(parent_pids: &[u32]) -> Vec<String> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if parent_pids.is_empty() {
        return Vec::new();
    }
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process | Select-Object ParentProcessId,Name | ConvertTo-Csv -NoTypeInformation",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    crate::profiles::parse_windows_cim_process_csv(&stdout, parent_pids)
}

#[cfg(unix)]
fn child_commands_for_ppids(parent_pids: &[u32]) -> Vec<String> {
    if parent_pids.is_empty() {
        return Vec::new();
    }
    let mut cmd = std::process::Command::new("ps");
    cmd.args(["-axo", "ppid=,stat=,comm="]);
    #[cfg(target_os = "macos")]
    for name in [
        "MallocStackLogging",
        "MallocStackLoggingNoCompact",
        "MallocStackLoggingLite",
        "MallocStackLoggingDirectory",
    ] {
        cmd.env_remove(name);
    }
    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut commands = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        let Some(ppid_str) = parts.next() else {
            continue;
        };
        let Ok(ppid) = ppid_str.parse::<u32>() else {
            continue;
        };
        if !parent_pids.contains(&ppid) {
            continue;
        }
        let Some(stat) = parts.next() else {
            continue;
        };
        if stat.starts_with('Z') {
            continue;
        }
        let rest: Vec<&str> = parts.collect();
        if rest.is_empty() {
            continue;
        }
        let comm = rest.join(" ");
        let name = Path::new(comm.trim())
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| comm.trim().to_owned());
        if !name.is_empty() && !commands.contains(&name) {
            commands.push(name);
        }
    }
    commands
}
