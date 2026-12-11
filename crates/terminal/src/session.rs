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

#[derive(Clone, Debug)]
pub(super) enum TerminalEvent {
    Wakeup,
    Title(String),
    ResetTitle,
    PtyWrite(String),
    ClipboardStore(String),
    Exit,
    ChildExit(i32),
}

#[cfg(not(any(test, feature = "test-support")))]
pub(super) type EventSender = UnboundedSender<TerminalEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(super) type EventReceiver = UnboundedReceiver<TerminalEvent>;

#[cfg(any(test, feature = "test-support"))]
pub(super) type EventSender = std::sync::mpsc::Sender<TerminalEvent>;
#[cfg(any(test, feature = "test-support"))]
pub(super) type EventReceiver = std::sync::mpsc::Receiver<TerminalEvent>;

#[derive(Clone)]
pub(super) struct TerminalEventProxy {
    pub(super) tx: EventSender,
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
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = self.tx.unbounded_send(mapped);
        #[cfg(any(test, feature = "test-support"))]
        let _ = self.tx.send(mapped);
    }
}

pub(super) struct TerminalSession {
    pub(super) term: Arc<FairMutex<Term<TerminalEventProxy>>>,
    pub(super) tx: EventLoopSender,
    pub(super) io_thread:
        Option<JoinHandle<(EventLoop<tty::Pty, TerminalEventProxy>, EventLoopState)>>,
}

impl TerminalSession {
    pub(super) fn spawn(working_dir: &Path) -> std::io::Result<(Self, EventReceiver)> {
        let started = Instant::now();
        #[cfg(not(any(test, feature = "test-support")))]
        let (event_tx, event_rx) = unbounded();
        #[cfg(any(test, feature = "test-support"))]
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
                io_thread,
            },
            event_rx,
        ))
    }

    pub(super) fn write_bytes(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16, cell_size: Size<Pixels>) {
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

pub(super) fn pty_options(working_dir: &Path) -> PtyOptions {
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
