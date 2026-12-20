use super::*;

pub(super) static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

pub(super) struct TestRepo {
    pub(super) path: PathBuf,
    pub(super) snapshot: RepoSnapshot,
    pub(super) history: CommitHistory,
    pub(super) graph: githunk_core::GraphLayout,
    pub(super) commit_files: Vec<FileChange>,
    pub(super) extra_paths: Vec<PathBuf>,
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        for path in &self.extra_paths {
            let _ = fs::remove_dir_all(path);
        }
    }
}

pub(super) fn test_repo() -> TestRepo {
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-ui-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).expect("create test repository");
    let cli = GitCli::default();
    cli.run(&path, &["init", "-b", "main"])
        .expect("initialize test repository");
    cli.run(&path, &["config", "user.name", "GitHunk Tests"])
        .expect("configure test user.name");
    cli.run(&path, &["config", "user.email", "githunk@example.invalid"])
        .expect("configure test user.email");
    cli.run(&path, &["config", "commit.gpgsign", "false"])
        .expect("configure test commit.gpgsign");
    cli.run(&path, &["config", "core.autocrlf", "false"])
        .expect("configure test core.autocrlf");
    fs::write(path.join("notes.txt"), "one\n").expect("write notes");
    fs::write(path.join("README.md"), "readme\n").expect("write readme");
    cli.run(&path, &["add", "."]).expect("stage initial files");
    cli.output(
        &path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Initial commit",
        ],
        None,
    )
    .expect("create initial commit");
    fs::write(path.join("notes.txt"), "one\ntwo\n").expect("modify notes");
    fs::write(path.join("README.md"), "readme\nupdated\n").expect("modify readme");

    let snapshot = load_snapshot(&path, &cli).expect("load test snapshot");
    let context = snapshot.context.clone();
    let history = load_history(&context, &cli).expect("load test history");
    let graph = layout_graph(history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = history.head.expect("test repository has a commit");
    let commit_files = load_commit_files(&context, &cli, oid).expect("load commit files");
    TestRepo {
        path,
        snapshot,
        history,
        graph,
        commit_files,
        extra_paths: Vec::new(),
    }
}

pub(super) fn test_repo_with_parent() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\n")
        .expect("write second commit content");
    cli.run(&repo.path, &["add", "notes.txt"])
        .expect("stage second commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Second commit",
        ],
        None,
    )
    .expect("create second commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload test history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("test repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
    repo
}

/// Third commit on top of [`test_repo_with_parent`], touching a file of its
/// own so dropping or reordering the middle commit applies cleanly.
pub(super) fn test_repo_with_three_commits() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::write(repo.path.join("extra.txt"), "extra\n").expect("write third commit content");
    cli.run(&repo.path, &["add", "extra.txt"])
        .expect("stage third commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Third commit",
        ],
        None,
    )
    .expect("create third commit");
    reload_test_repo(&mut repo);
    repo
}

/// [`test_repo_with_parent`] plus a local bare `origin`, so remote
/// operations run against a real repository without a network.
pub(super) fn test_repo_with_remote() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    let remote = repo.path.with_extension("remote.git");
    let _ = fs::remove_dir_all(&remote);
    cli.run(
        &repo.path,
        &[
            "init",
            "--bare",
            remote.to_str().expect("utf-8 remote path"),
        ],
    )
    .expect("create bare remote");
    cli.run(
        &repo.path,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("utf-8 remote path"),
        ],
    )
    .expect("add the remote");
    cli.run(&repo.path, &["push", "-u", "origin", "main"])
        .expect("publish main");
    repo.extra_paths.push(remote);
    reload_test_repo(&mut repo);
    repo
}

pub(super) fn remote_of(repo: &TestRepo) -> &std::path::Path {
    repo.extra_paths.last().expect("the test repo has a remote")
}

/// Three commits that all edit the same lines, so rewriting the middle one
/// stops on a conflict exactly like a real repository would.
pub(super) fn test_repo_with_conflicting_commits() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\ntwo\nthree\nfour\n")
        .expect("write third commit content");
    cli.run(&repo.path, &["add", "notes.txt"])
        .expect("stage third commit");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Third commit",
        ],
        None,
    )
    .expect("create third commit");
    reload_test_repo(&mut repo);
    repo
}

pub(super) fn reload_test_repo(repo: &mut TestRepo) {
    let cli = GitCli::default();
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload test snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload test history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("test repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload commit files");
}

pub(super) fn test_repo_with_directory_history() -> TestRepo {
    let mut repo = test_repo_with_parent();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src/nested")).expect("create nested source directory");
    fs::write(repo.path.join("src/one.rs"), "one\n").expect("write first source file");
    fs::write(repo.path.join("src/nested/two.rs"), "two\n").expect("write second source file");
    cli.run(&repo.path, &["add", "."])
        .expect("stage source directory");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Add source directory",
        ],
        None,
    )
    .expect("create source directory commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload source snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload source history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("source repository has HEAD");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("reload source files");
    repo
}

pub(super) fn unborn_repo() -> PathBuf {
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-unborn-ui-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&path).expect("create unborn test repository");
    let cli = GitCli::default();
    cli.run(&path, &["init", "-q", "-b", "main"])
        .expect("initialize unborn test repository");
    fs::write(path.join("first.txt"), "first\n").expect("write first file");
    cli.run(&path, &["add", "first.txt"])
        .expect("stage first file");
    path
}

pub(super) fn sidebar_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    cli.run(&repo.path, &["branch", "feature/review"])
        .expect("create sidebar local branch");
    cli.run(&repo.path, &["tag", "v1.0.0"])
        .expect("create sidebar tag");
    cli.run(
        &repo.path,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    )
    .expect("create sidebar remote branch");
    cli.run(
        &repo.path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )
    .expect("create sidebar symbolic remote HEAD");
    cli.run(&repo.path, &["stash", "push", "-m", "WIP sidebar refs"])
        .expect("create sidebar stash");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload sidebar snapshot");
    repo
}

pub(super) fn submodule_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let nonce = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is after the Unix epoch")
        .as_nanos();
    let module = std::env::temp_dir().join(format!(
        "githunk-ui-module-{}-{timestamp}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&module).expect("create module repository");
    cli.run(&module, &["init", "-b", "main"])
        .expect("initialize module repository");
    fs::write(module.join("module.txt"), "module\n").expect("write module file");
    cli.run(&module, &["add", "."]).expect("stage module file");
    cli.output(
        &module,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Module commit",
        ],
        None,
    )
    .expect("create module commit");
    let module_path = module.to_string_lossy().into_owned();
    cli.run(
        &repo.path,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            module_path.as_str(),
            "vendor/lib",
        ],
    )
    .expect("add submodule");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload submodule snapshot");
    repo.extra_paths.push(module);
    repo
}

pub(super) fn search_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let commits = [
        ("notes.txt", "one\ntwo\nthree\n", "Add graph search"),
        (
            "notes.txt",
            "one\ntwo\nthree\nfour\n",
            "Improve graph lanes",
        ),
        ("README.md", "readme\ngraph colors\n", "Review graph colors"),
    ];
    for (path, content, message) in commits {
        fs::write(repo.path.join(path), content).expect("write search fixture");
        cli.run(&repo.path, &["add", "."])
            .expect("stage search fixture");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("create search fixture commit");
    }
    for index in 0..12 {
        fs::write(
            repo.path.join("notes.txt"),
            format!("one\ntwo\nrow-{index}\n"),
        )
        .expect("write search fixture row");
        cli.run(&repo.path, &["add", "."])
            .expect("stage search fixture row");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                &format!("Refine commit row {index}"),
            ],
            None,
        )
        .expect("create search fixture row commit");
    }
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload search snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload search history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("search repository has a commit");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("load search files");
    repo
}

/// A repository with enough history for a sidebar jump to scroll, plus an
/// old branch, an old annotated tag and a stash to jump to.
pub(super) fn sidebar_jump_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    for (key, value) in [
        ("user.name", "GitHunk Tests"),
        ("user.email", "githunk@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        cli.run(&repo.path, &["config", key, value])
            .expect("configure jump fixture");
    }
    // `test_repo` leaves the worktree dirty; stashing it with an older
    // committer date keeps the stash deterministically at the bottom of the graph.
    let stash_status = std::process::Command::new("git")
        .current_dir(&repo.path)
        .env("GIT_AUTHOR_DATE", "2026-12-12T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-12-12T00:00:00Z")
        .args(["stash", "push", "-m", "jump stash"])
        .status()
        .expect("run git stash");
    assert!(stash_status.success(), "stash the dirty fixture");
    for index in 0..30 {
        fs::write(
            repo.path.join("notes.txt"),
            format!("one\ntwo\njump-{index}\n"),
        )
        .expect("write jump fixture row");
        cli.run(&repo.path, &["add", "."])
            .expect("stage jump fixture row");
        cli.output(
            &repo.path,
            &["commit", "-m", &format!("Jump commit {index}")],
            None,
        )
        .expect("create jump fixture commit");
    }
    cli.run(&repo.path, &["branch", "old-line", "HEAD~27"])
        .expect("branch at an old commit");
    cli.run(
        &repo.path,
        &["tag", "-a", "v-early", "-m", "early release", "HEAD~26"],
    )
    .expect("tag an old commit");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload jump snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload jump history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let oid = repo.history.head.expect("jump repository has a commit");
    repo.commit_files = load_commit_files(&context, &cli, oid).expect("load jump files");
    repo
}

pub(super) fn author_filter_repo() -> TestRepo {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::create_dir_all(repo.path.join("src")).expect("create author fixture directory");
    for (name, email, message) in [
        ("Alice", "alice@example.invalid", "Alice review"),
        ("Bob", "bob@example.invalid", "Bob review"),
    ] {
        fs::write(
            repo.path.join("src/lib.rs"),
            format!("pub const AUTHOR: &str = \"{name}\";\n"),
        )
        .expect("write author fixture source");
        fs::write(repo.path.join("notes.txt"), format!("{message}\n"))
            .expect("write author fixture");
        cli.run(&repo.path, &["add", "."])
            .expect("stage author fixture");
        cli.output(
            &repo.path,
            &[
                "-c",
                &format!("user.name={name}"),
                "-c",
                &format!("user.email={email}"),
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("create author fixture commit");
    }
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload author snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload author history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    repo.commit_files.clear();
    repo
}
