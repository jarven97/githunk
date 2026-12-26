use super::*;

/// In-memory terminal command executor for Demo mode so the Web terminal
/// responds interactively to common Git and shell commands without a server.
#[derive(Clone)]
pub struct DemoTerminalExecutor {
    backend: Arc<DemoRepoBackend>,
}

impl DemoTerminalExecutor {
    pub fn new(backend: Arc<DemoRepoBackend>) -> Self {
        Self { backend }
    }
}

impl githunk_backend::AsyncTerminalExecutor for DemoTerminalExecutor {
    fn run_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> BoxFuture<'_, Result<githunk_backend::TerminalCommandOutput, BackendError>> {
        let backend = Arc::clone(&self.backend);
        Box::pin(async move {
            let trimmed = command.trim();
            let cwd_str = cwd.to_string_lossy().into_owned();
            let (stdout, stderr, exit_code) = match trimmed {
                "help" => (
                    "Demo terminal commands:\n  git status\n  git log\n  git branch\n  git tag\n  git stash list\n  pwd\n  ls\n  whoami\n  echo <text>\n  clear / reset\n".to_owned(),
                    String::new(),
                    0,
                ),
                "pwd" => (format!("{cwd_str}\n"), String::new(), 0),
                "whoami" => ("demo\n".to_owned(), String::new(), 0),
                "ls" | "ls -la" | "ls -l" => {
                    let changes = backend.list_changes().unwrap_or_default();
                    let mut names: Vec<String> = changes
                        .into_iter()
                        .map(|c| c.path.to_string_lossy().into_owned())
                        .collect();
                    if names.is_empty() {
                        names.push("README.md".to_owned());
                    }
                    names.sort();
                    names.dedup();
                    (format!("{}\n", names.join("\n")), String::new(), 0)
                }
                "git status" | "git status -s" => {
                    let changes = backend.list_changes().unwrap_or_default();
                    if changes.is_empty() {
                        ("On branch main\nnothing to commit, working tree clean\n".to_owned(), String::new(), 0)
                    } else {
                        let mut out = String::from("On branch main\n");
                        for c in changes {
                            let s = c.staged.map_or(' ', |_| 'M');
                            let u = c.unstaged.map_or(' ', |_| 'M');
                            out.push_str(&format!("{s}{u} {}\n", c.path.display()));
                        }
                        (out, String::new(), 0)
                    }
                }
                "git log" | "git log --oneline" => {
                    let commits = backend.list_commits(15).unwrap_or_default();
                    let out = commits
                        .into_iter()
                        .map(|c| {
                            let short: String = c.oid.chars().take(7).collect();
                            format!("{short} {}", c.subject)
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    (format!("{out}\n"), String::new(), 0)
                }
                "git branch" | "git branch -a" => {
                    let refs = backend.list_refs().unwrap_or_default();
                    let out = refs
                        .into_iter()
                        .filter(|r| {
                            matches!(
                                r.kind,
                                githunk_core::RefKind::LocalBranch
                                    | githunk_core::RefKind::RemoteBranch
                            )
                        })
                        .map(|r| {
                            if r.is_head {
                                format!("* {}", r.name)
                            } else {
                                format!("  {}", r.name)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    (format!("{out}\n"), String::new(), 0)
                }
                "git tag" => {
                    let refs = backend.list_refs().unwrap_or_default();
                    let out = refs
                        .into_iter()
                        .filter(|r| matches!(r.kind, githunk_core::RefKind::Tag))
                        .map(|r| r.name)
                        .collect::<Vec<_>>()
                        .join("\n");
                    (if out.is_empty() { out } else { format!("{out}\n") }, String::new(), 0)
                }
                "git stash list" => {
                    let stashes = backend.list_stashes().unwrap_or_default();
                    let out = stashes
                        .into_iter()
                        .map(|s| format!("stash@{{{}}}: {}", s.index, s.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    (if out.is_empty() { out } else { format!("{out}\n") }, String::new(), 0)
                }
                other if other.starts_with("echo ") => {
                    (format!("{}\n", &other[5..]), String::new(), 0)
                }
                other => (
                    String::new(),
                    format!("demo-sh: command not available in browser demo: {other}\nType `help` for supported demo commands.\n"),
                    127,
                ),
            };
            Ok(githunk_backend::TerminalCommandOutput {
                stdout,
                stderr,
                exit_code,
                cwd: cwd_str,
                truncated: false,
            })
        })
    }
}

/// Builds the in-memory Demo [`AppServices`] bundle used by `launch_demo_workbench`.
pub fn build_demo_services() -> (AppServices, PathBuf) {
    let demo_backend = Arc::new(DemoRepoBackend::new());
    let demo_path = demo_backend.context().work_dir.clone();
    let bundle =
        Rc::new(DemoAsyncGitService::from_backend(Arc::clone(&demo_backend))).into_bundle();
    let router = Rc::new(StaticBackendRouter::new(
        bundle,
        OriginConnectionState::Connected {
            server_version: "demo".to_owned(),
            read_only: false,
        },
    ));
    let services = AppServices {
        router,
        persistence: Rc::new(MemoryAsyncPersistenceStore::default()),
        activity: None,
        terminal: Some(Rc::new(DemoTerminalExecutor::new(demo_backend))),
    };
    (services, demo_path)
}
