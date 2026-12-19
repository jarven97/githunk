use super::*;
use crate::context::RepoContextExt;
use smallvec::SmallVec;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the Unix epoch")
            .as_nanos();
        let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "githunk-history-{label}-{}-{nonce}-{id}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("create test directory");
        Self(path)
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn initialized_repo(label: &str) -> (TempRepo, RepoContext, GitCli) {
    let temp = TempRepo::new(label);
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"])
        .expect("initialize test repository");
    cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
        .expect("configure test user");
    cli.run(
        &temp.0,
        &["config", "user.email", "githunk@example.invalid"],
    )
    .expect("configure test email");
    cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "initial"])
        .expect("create initial commit");
    let context = RepoContext::open(&temp.0).expect("open test repository");
    (temp, context, cli)
}

fn tip(cli: &GitCli, repo: &TempRepo, revision: &str) -> [u8; 20] {
    let output = cli
        .output(&repo.0, &["rev-parse", revision], None)
        .expect("resolve test revision");
    parse_oid(String::from_utf8_lossy(&output.stdout).trim()).expect("parse resolved test revision")
}

#[test]
fn first_page_is_limited_and_parents_follow_children() {
    let (temp, context, cli) = initialized_repo("first-page");
    cli.run(&temp.0, &["checkout", "-qb", "feature"])
        .expect("create feature branch");
    for index in 0..6 {
        cli.run(
            &temp.0,
            &[
                "commit",
                "--allow-empty",
                "-qm",
                &format!("feature {index}"),
            ],
        )
        .expect("create feature commit");
    }
    cli.run(&temp.0, &["checkout", "-q", "main"])
        .expect("return to main");
    cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "main tip"])
        .expect("create main commit");

    let page = load_history_page(&context, &cli, 4).expect("load first page");
    assert_eq!(page.commits.len(), 4);
    assert_eq!(page.head, Some(tip(&cli, &temp, "HEAD")));

    let positions: HashMap<[u8; 20], usize> = page
        .commits
        .iter()
        .enumerate()
        .map(|(index, commit)| (commit.oid, index))
        .collect();
    for (index, commit) in page.commits.iter().enumerate() {
        for parent in &commit.parents {
            if let Some(&parent_index) = positions.get(parent) {
                assert!(
                    parent_index > index,
                    "parent must appear after its child in a first page"
                );
            }
        }
    }

    let full = load_history(&context, &cli).expect("load full history");
    assert_eq!(full.commits.len(), 8);
}

#[test]
fn first_page_is_a_prefix_of_the_full_history() {
    let (temp, context, cli) = initialized_repo("first-page-prefix");
    // Distinct committer dates keep git's date order deterministic; equal
    // timestamps make the first row depend on walk order alone.
    let commit_at = |when: &str, message: &str| {
        cli.run_program(
            &temp.0,
            "env",
            &[
                &format!("GIT_AUTHOR_DATE={when}"),
                &format!("GIT_COMMITTER_DATE={when}"),
                "git",
                "commit",
                "--allow-empty",
                "-qm",
                message,
            ],
        )
        .expect("create dated commit");
    };
    cli.run(&temp.0, &["checkout", "-qb", "feature"])
        .expect("create feature branch");
    for index in 0..5 {
        commit_at(
            &format!("2030-01-01T00:00:0{index}"),
            &format!("feature {index}"),
        );
    }
    cli.run(&temp.0, &["checkout", "-q", "main"])
        .expect("return to main");
    commit_at("2030-01-01T00:00:10", "main tip");
    cli.run_program(
        &temp.0,
        "env",
        &[
            "GIT_AUTHOR_DATE=2030-01-01T00:00:20",
            "GIT_COMMITTER_DATE=2030-01-01T00:00:20",
            "git",
            "merge",
            "--no-ff",
            "-qm",
            "merge feature",
            "feature",
        ],
    )
    .expect("merge feature branch");

    let full = load_history(&context, &cli).expect("load full history");
    for limit in [1, 3, 6] {
        let page = load_history_page(&context, &cli, limit).expect("load first page");
        let page_oids = page
            .commits
            .iter()
            .map(|commit| commit.oid)
            .collect::<Vec<_>>();
        let full_prefix = full
            .commits
            .iter()
            .take(page_oids.len())
            .map(|commit| commit.oid)
            .collect::<Vec<_>>();
        assert_eq!(
            page_oids, full_prefix,
            "a {limit}-commit first page must stay a prefix of the full history"
        );
    }
}

#[test]
fn loads_remote_branch_tips_outside_the_current_head_history() {
    let (temp, context, cli) = initialized_repo("all-refs");
    cli.run(&temp.0, &["checkout", "-qb", "feature/review"])
        .expect("create feature branch");
    cli.run(
        &temp.0,
        &["commit", "--allow-empty", "-qm", "remote-only tip"],
    )
    .expect("create feature-only commit");
    let feature_tip = tip(&cli, &temp, "HEAD");
    cli.run(&temp.0, &["checkout", "-q", "main"])
        .expect("return to main");
    cli.run(&temp.0, &["commit", "--allow-empty", "-qm", "main tip"])
        .expect("advance main");
    let main_tip = tip(&cli, &temp, "HEAD");
    let feature_tip_text = oid_hex(&feature_tip);
    let main_tip_text = oid_hex(&main_tip);
    cli.run(
        &temp.0,
        &[
            "update-ref",
            "refs/remotes/origin/feature/review",
            &feature_tip_text,
        ],
    )
    .expect("create remote-only branch");
    cli.run(
        &temp.0,
        &["update-ref", "refs/remotes/origin/master", &main_tip_text],
    )
    .expect("create remote main branch");

    let history = load_history(&context, &cli).expect("load all-ref history");

    assert_eq!(history.head, Some(main_tip));
    assert_eq!(history.commits.len(), 3);
    let feature = history
        .commits
        .iter()
        .find(|commit| commit.oid == feature_tip)
        .expect("include commit reachable only from a remote branch");
    assert!(feature.refs.iter().any(|value| value == "feature/review"));
    assert!(
        feature
            .refs
            .iter()
            .any(|value| value == "origin/feature/review")
    );
    let main = history
        .commits
        .iter()
        .find(|commit| commit.oid == main_tip)
        .expect("include current head");
    assert!(main.refs.iter().any(|value| value == "origin/master"));
}

#[test]
fn loads_root_commit_files_without_a_parent() {
    let temp = TempRepo::new("root-files");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"])
        .expect("initialize test repository");
    cli.run(&temp.0, &["config", "user.name", "GitHunk Tests"])
        .expect("configure test user");
    cli.run(
        &temp.0,
        &["config", "user.email", "githunk@example.invalid"],
    )
    .expect("configure test email");
    std::fs::write(temp.0.join("root.txt"), "root\n").expect("write root file");
    cli.run(&temp.0, &["add", "root.txt"])
        .expect("stage root file");
    cli.run(&temp.0, &["commit", "-qm", "root file"])
        .expect("create root commit");
    let context = RepoContext::open(&temp.0).expect("open test repository");

    let changes = load_commit_files(&context, &cli, tip(&cli, &temp, "HEAD")).unwrap();

    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, PathBuf::from("root.txt"));
    assert_eq!(changes[0].staged, Some(ChangeKind::Added));
}

#[test]
fn loads_merge_files_against_the_first_parent() {
    let (temp, context, cli) = initialized_repo("merge-files");
    cli.run(&temp.0, &["checkout", "-qb", "side"])
        .expect("create side branch");
    std::fs::write(temp.0.join("side.txt"), "side\n").expect("write side file");
    cli.run(&temp.0, &["add", "side.txt"])
        .expect("stage side file");
    cli.run(&temp.0, &["commit", "-qm", "side"])
        .expect("create side change");
    cli.run(&temp.0, &["checkout", "-q", "main"])
        .expect("return to main");
    cli.run(&temp.0, &["merge", "--no-ff", "-m", "merge", "side"])
        .expect("create merge commit");

    let changes = load_commit_files(&context, &cli, tip(&cli, &temp, "HEAD")).unwrap();

    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, PathBuf::from("side.txt"));
    assert_eq!(changes[0].staged, Some(ChangeKind::Added));
}

#[test]
fn preserves_commit_file_failure_details() {
    let (_temp, context, cli) = initialized_repo("missing-commit-files");
    let oid = [0xaa; 20];
    let error = load_commit_files(&context, &cli, oid).expect_err("missing object must fail");

    match error {
        HistoryError::Cli(CliError::Failed {
            program, stderr, ..
        }) => {
            assert_eq!(
                program,
                format!(
                    "git diff-tree --root --no-commit-id --name-status -r -M -z {}",
                    oid_hex(&oid)
                )
            );
            assert!(!stderr.is_empty());
        }
        other => panic!("expected CliError::Failed, got {other:?}"),
    }
}

#[test]
fn parses_nul_safe_git_log_record() {
    let oid = "a".repeat(40);
    let parent = "b".repeat(40);
    let record = format!(
        "{oid}\x1f{parent}\x1fAda\x1fada@example.com\x1f2026-12-12T10:00:00+08:00\x1fFix graph\x1fBody line 1\nBody line 2\x1fHEAD -> main, origin/main\x1e"
    );
    let commit = parse_commit(&record).unwrap();
    assert_eq!(commit.short_oid(), "aaaaaaa");
    assert_eq!(commit.parents.len(), 1);
    assert_eq!(&*commit.subject, "Fix graph");
    assert_eq!(commit.body, "Body line 1\nBody line 2");
    assert_eq!(commit.refs.as_slice(), ["HEAD -> main", "origin/main"]);
}

#[test]
fn rejects_malformed_oid() {
    assert!(parse_oid("not-a-full-oid").is_none());
    assert!(parse_oid(&"z".repeat(40)).is_none());
}

fn log_record(oid: char, parent: Option<char>, subject: &str, refs: &str) -> String {
    let parents = parent
        .map(|parent| parent.to_string().repeat(40))
        .unwrap_or_default();
    format!(
        "{}\x1f{parents}\x1fAda\x1fada@example.com\x1f2026-12-12T10:00:00+08:00\x1f{subject}\x1f\x1f{refs}\x1e",
        oid.to_string().repeat(40)
    )
}

fn two_record_log() -> Vec<u8> {
    let mut output = log_record('a', Some('c'), "Fix graph", "HEAD -> main");
    output.push_str(&log_record('b', Some('a'), "Add lanes", ""));
    output.into_bytes()
}

fn parse_in_chunks(chunks: &[&[u8]]) -> Result<Vec<CommitInfo>, HistoryError> {
    let mut parser = HistoryParser::default();
    for chunk in chunks {
        parser.push(chunk);
    }
    parser.finish()
}

/// `stream_stdout` hands out whatever the pipe returns, so a record can be
/// split anywhere — including inside an OID or a multi-byte subject.
#[test]
fn streaming_parser_accepts_a_boundary_at_every_offset() {
    let output = two_record_log();
    let whole = parse_in_chunks(&[&output]).expect("parse whole output");
    assert_eq!(whole.len(), 2);
    assert_eq!(&*whole[0].subject, "Fix graph");
    assert_eq!(&*whole[1].subject, "Add lanes");
    assert!(whole[1].refs.is_empty());

    for split in 0..=output.len() {
        let (head, tail) = output.split_at(split);
        let parsed = parse_in_chunks(&[head, tail]).expect("parse split output");
        assert_eq!(
            parsed, whole,
            "a chunk boundary at byte {split} must not change the result"
        );
    }
}

#[test]
fn streaming_parser_handles_byte_at_a_time_chunks() {
    let output = two_record_log();
    let chunks = output.chunks(1).collect::<Vec<_>>();
    let parsed = parse_in_chunks(&chunks).expect("parse byte at a time");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].short_oid(), "aaaaaaa");
}

#[test]
fn streaming_parser_keeps_a_trailing_record_without_its_separator() {
    let output = log_record('a', None, "Only commit", "HEAD -> main");
    let truncated = output.trim_end_matches('\x1e').as_bytes().to_vec();
    let parsed = parse_in_chunks(&[&truncated]).expect("parse trailing record");
    assert_eq!(parsed.len(), 1);
    assert_eq!(&*parsed[0].subject, "Only commit");
}

#[test]
fn streaming_parser_reports_a_malformed_record_after_valid_ones() {
    let mut output = log_record('a', None, "Good", "");
    output.push_str("not-a-record\x1e");
    let error = parse_in_chunks(&[output.as_bytes()]).expect_err("malformed record fails");
    assert!(matches!(error, HistoryError::InvalidRecord));
}

#[test]
fn streaming_parser_ignores_empty_records_between_separators() {
    let mut output = log_record('a', None, "Good", "");
    output.push('\n');
    output.push('\x1e');
    output.push_str(&log_record('b', Some('a'), "Also good", ""));
    let parsed = parse_in_chunks(&[output.as_bytes()]).expect("parse padded output");
    assert_eq!(parsed.len(), 2);
    assert_eq!(&*parsed[1].subject, "Also good");
}

#[test]
fn matches_commit_message_author_and_hash_case_insensitively() {
    let oid = "abcdef0123456789abcdef0123456789abcdef01";
    let history = CommitHistory {
        head: Some(parse_oid(oid).unwrap()),
        commits: vec![
            CommitInfo {
                oid: parse_oid(oid).unwrap(),
                parents: SmallVec::new(),
                author: CompactAuthor::new("Ada Lovelace", "ada@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Fix graph scrolling".into(),
                body: Default::default(),
                refs: vec!["HEAD -> main".into(), "tag: v1.2.0".into()].into(),
            },
            CommitInfo {
                oid: [2; 20],
                parents: SmallVec::new(),
                author: CompactAuthor::new("Grace Hopper", "grace@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Add command palette".into(),
                body: Default::default(),
                refs: vec!["origin/feat/login".into()].into(),
            },
        ],
        truncated: false,
        timings: Default::default(),
    };

    assert_eq!(matching_commit_indexes(&history, "GRAPH"), [0]);
    assert!(matching_commit_indexes(&history, "fgs").is_empty());
    assert_eq!(matching_commit_indexes(&history, "fix scr"), [0]);
    assert_eq!(matching_commit_indexes(&history, "ada scroll"), [0]);
    assert_eq!(matching_commit_indexes(&history, "v1.2"), [0]);
    assert_eq!(matching_commit_indexes(&history, "feat/login"), [1]);
    assert_eq!(matching_commit_indexes(&history, "lovelace"), [0]);
    assert_eq!(matching_commit_indexes(&history, "GRACE@EXAMPLE"), [1]);
    assert_eq!(matching_commit_indexes(&history, "ABCDEF01"), [0]);
    assert_eq!(matching_commit_indexes(&history, &oid.to_uppercase()), [0]);
    assert!(matching_commit_indexes(&history, "not-a-hash").is_empty());
    assert!(matching_commit_indexes(&history, "   ").is_empty());
}

#[test]
fn short_hash_search_does_not_match_scattered_letters_in_subjects_or_refs() {
    let target_oid = parse_oid("deadbee0123456789abcdef0123456789abcdef0").unwrap();
    let history = CommitHistory {
        head: Some(target_oid),
        commits: vec![
            CommitInfo {
                oid: target_oid,
                parents: SmallVec::new(),
                author: CompactAuthor::new("Ada Lovelace", "ada@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "feat: exact target commit".into(),
                body: Default::default(),
                refs: vec!["HEAD -> main".into()].into(),
            },
            CommitInfo {
                oid: [0x11; 20],
                parents: SmallVec::new(),
                author: CompactAuthor::new("Grace Hopper", "grace@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "update head before render".into(),
                body: Default::default(),
                refs: Default::default(),
            },
            CommitInfo {
                oid: [0x22; 20],
                parents: SmallVec::new(),
                author: CompactAuthor::new("Linus Torvalds", "torvalds@example.com"),
                authored_at: "2026-12-12T00:00:00Z".into(),
                subject: "Merge branch 'release-v2-fix-graph-cache-dev'".into(),
                body: Default::default(),
                refs: vec!["release-v2-fix-graph-cache-dev".into()].into(),
            },
        ],
        truncated: false,
        timings: Default::default(),
    };

    assert_eq!(matching_commit_indexes(&history, "deadbee"), [0]);
    assert!(matching_commit_indexes(&history, "a1b2c3d").is_empty());
}

#[test]
fn parses_commit_file_status_records() {
    let output = b"M\0src/a b.rs\0A\0src/new.rs\0R100\0old.rs\0renamed.rs\0";
    let changes = parse_commit_files(output).unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].path, std::path::Path::new("src/a b.rs"));
    assert_eq!(changes[0].staged, Some(ChangeKind::Modified));
    assert_eq!(changes[1].staged, Some(ChangeKind::Added));
    assert_eq!(changes[2].path, std::path::Path::new("renamed.rs"));
    assert_eq!(
        changes[2].old_path,
        Some(std::path::PathBuf::from("old.rs"))
    );
}

#[test]
fn rejects_malformed_commit_records() {
    let oid = "a".repeat(40);
    let valid = format!(
        "{oid}\x1f\x1fAda\x1fada@example.com\x1f2026-12-12T00:00:00Z\x1fSubject\x1fBody\x1f\x1e"
    );
    assert!(parse_commit(&valid).is_ok());
    for record in [
        format!("{oid}\x1f\x1fAda\x1fada@example.com\x1fdate\x1e"),
        format!(
            "{oid}\x1f{}\x1fAda\x1fada@example.com\x1fdate\x1fSubject\x1f\x1f\x1e",
            "z".repeat(40)
        ),
        format!("{oid}\x1f\x1fAda\x1fada@example.com\x1fdate\x1fSubject\x1f\x1f\x1fextra\x1e"),
    ] {
        assert!(parse_commit(&record).is_err(), "accepted {record:?}");
    }
}

#[test]
fn rejects_malformed_commit_file_records() {
    for output in [
        b"X\0file.txt\0".as_slice(),
        b"R100\0old.txt\0".as_slice(),
        b"C100\0old.txt\0".as_slice(),
        b"\xff\0file.txt\0".as_slice(),
        b"M\0".as_slice(),
        b"M\0\0".as_slice(),
        b"R101\0old.txt\0new.txt\0".as_slice(),
        b"R100x\0old.txt\0new.txt\0".as_slice(),
        b"MX\0file.txt\0".as_slice(),
        b"R100\0\0new.txt\0".as_slice(),
    ] {
        assert!(parse_commit_files(output).is_err(), "accepted {output:?}");
    }
}

#[test]
fn parses_root_commits_and_uppercase_oids() {
    let oid = "ABCDEF0123456789ABCDEF0123456789ABCDEF01";
    let record = format!(
        "{oid}\x1f\x1f李雷\x1fli@example.com\x1f2026-12-12T00:00:00+08:00\x1f修复 Graph\x1f\x1f\x1e"
    );
    let commit = parse_commit(&record).unwrap();
    assert!(commit.parents.is_empty());
    assert!(commit.refs.is_empty());
    assert_eq!(commit.author_name(), "李雷");
    assert_eq!(&*commit.subject, "修复 Graph");
    assert_eq!(commit.oid, parse_oid(oid).unwrap());
}

#[test]
fn loads_history_with_multi_target_solo_and_hide() {
    let (temp, context, cli) = initialized_repo("visibility-filters");
    let base_oid = tip(&cli, &temp, "HEAD");

    // Commit on side branch
    cli.run(&temp.0, &["checkout", "-qb", "feature/local"])
        .unwrap();
    std::fs::write(temp.0.join("local.txt"), "local\n").unwrap();
    cli.run(&temp.0, &["add", "local.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "local branch commit"])
        .unwrap();
    let local_oid = tip(&cli, &temp, "HEAD");

    // Return to main and add a commit on main
    cli.run(&temp.0, &["checkout", "-q", "main"]).unwrap();
    std::fs::write(temp.0.join("main.txt"), "main\n").unwrap();
    cli.run(&temp.0, &["add", "main.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "main commit"]).unwrap();
    let main_oid = tip(&cli, &temp, "HEAD");

    // Remote branch commit diverging from base
    cli.run(
        &temp.0,
        &["checkout", "-qb", "tmp-remote", &oid_hex(&base_oid)],
    )
    .unwrap();
    std::fs::write(temp.0.join("remote.txt"), "remote\n").unwrap();
    cli.run(&temp.0, &["add", "remote.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "remote commit"])
        .unwrap();
    let remote_oid = tip(&cli, &temp, "HEAD");
    cli.run(
        &temp.0,
        &[
            "update-ref",
            "refs/remotes/origin/feature/remote",
            &oid_hex(&remote_oid),
        ],
    )
    .unwrap();
    cli.run(&temp.0, &["checkout", "-q", "main"]).unwrap();
    cli.run(&temp.0, &["branch", "-D", "tmp-remote"]).unwrap();

    // 1. Toggling solo on a second branch replaces the active solo target.
    let mut replace_vis = HistoryVisibility::default();
    replace_vis.toggle_solo(VisibilityTarget::LocalBranch("feature/local".into()));
    replace_vis.toggle_solo(VisibilityTarget::RemoteBranch(
        "origin/feature/remote".into(),
    ));
    assert_eq!(
        replace_vis.solo,
        vec![VisibilityTarget::RemoteBranch(
            "origin/feature/remote".into()
        )]
    );

    // 2. Multi-target solo via add_solo_targets: local + remote omits main-only commit.
    let mut vis = HistoryVisibility::default();
    vis.add_solo_targets([
        VisibilityTarget::LocalBranch("feature/local".into()),
        VisibilityTarget::RemoteBranch("origin/feature/remote".into()),
    ]);
    let soloed = load_history_with_visibility(&context, &cli, &vis).unwrap();
    let soloed_oids: Vec<[u8; 20]> = soloed.commits.iter().map(|c| c.oid).collect();
    assert!(soloed_oids.contains(&local_oid));
    assert!(soloed_oids.contains(&remote_oid));
    assert!(soloed_oids.contains(&base_oid));
    assert!(!soloed_oids.contains(&main_oid));

    // 2. Remote-wide solo: origin includes remote_oid and base_oid, excludes main & local.
    let remote_vis = HistoryVisibility::single_solo(VisibilityTarget::Remote("origin".into()));
    let remote_only = load_history_with_visibility(&context, &cli, &remote_vis).unwrap();
    let remote_oids: Vec<[u8; 20]> = remote_only.commits.iter().map(|c| c.oid).collect();
    assert!(remote_oids.contains(&remote_oid));
    assert!(!remote_oids.contains(&main_oid));
    assert!(!remote_oids.contains(&local_oid));

    // 3. Empty remote solo returns 0 commits without failing.
    let empty_vis = HistoryVisibility::single_solo(VisibilityTarget::Remote("upstream".into()));
    let empty_history = load_history_with_visibility(&context, &cli, &empty_vis).unwrap();
    assert!(empty_history.commits.is_empty());

    // 4. Hide currently checked out branch (`main`) and hide entire `origin` remote.
    let mut hide_vis = HistoryVisibility::default();
    hide_vis.toggle_hide(VisibilityTarget::LocalBranch("main".into()));
    hide_vis.toggle_hide(VisibilityTarget::Remote("origin".into()));
    let hidden = load_history_with_visibility(&context, &cli, &hide_vis).unwrap();
    let hidden_oids: Vec<[u8; 20]> = hidden.commits.iter().map(|c| c.oid).collect();
    assert!(hidden_oids.contains(&local_oid));
    assert!(!hidden_oids.contains(&main_oid));
    assert!(!hidden_oids.contains(&remote_oid));
}

#[test]
fn stash_with_untracked_files_hides_internal_index_and_untracked_parents() {
    let (temp, context, cli) = initialized_repo("stash-normalize");
    let base_oid = tip(&cli, &temp, "HEAD");
    std::fs::write(temp.0.join("tracked.txt"), "modified\n").unwrap();
    std::fs::write(temp.0.join("untracked.txt"), "untracked\n").unwrap();
    cli.run(&temp.0, &["stash", "push", "-u", "-qm", "with untracked"])
        .unwrap();
    let stash_oid = tip(&cli, &temp, "refs/stash");

    let history = load_history(&context, &cli).unwrap();
    let stash = history
        .commits
        .iter()
        .find(|commit| commit.oid == stash_oid)
        .expect("stash commit is loaded");
    assert_eq!(stash.parents.as_slice(), &[base_oid]);
    assert!(!history.commits.iter().any(|commit| {
        commit.subject.starts_with("index on ") || commit.subject.starts_with("untracked files on ")
    }));
}

#[test]
fn first_page_stays_marked_truncated_after_stripping_stash_helpers() {
    let (temp, context, cli) = initialized_repo("stash-truncated-page");
    let dated_cli = |when: &str| {
        let env = HashMap::from([
            ("GIT_AUTHOR_DATE".to_string(), when.to_string()),
            ("GIT_COMMITTER_DATE".to_string(), when.to_string()),
        ]);
        GitCli::with_environment(crate::ShellEnvironment(std::sync::Arc::new(env)))
    };
    for i in 0..4 {
        dated_cli(&format!("2030-01-01T00:00:{:02}Z", i + 1))
            .run(
                &temp.0,
                &["commit", "--allow-empty", "-qm", &format!("commit {i}")],
            )
            .unwrap();
    }
    std::fs::write(temp.0.join("tracked.txt"), "modified\n").unwrap();
    std::fs::write(temp.0.join("untracked.txt"), "untracked\n").unwrap();
    dated_cli("2030-01-01T00:00:10Z")
        .run(&temp.0, &["stash", "push", "-u", "-qm", "paged stash"])
        .unwrap();

    let limit = 4;
    let page = load_history_page(&context, &cli, limit).expect("load first page");
    assert!(
        page.commits.len() < limit,
        "stripping stash helpers shrinks visible count below raw limit ({} vs {limit})",
        page.commits.len()
    );
    assert!(
        page.truncated,
        "page hit raw limit so it must remain truncated"
    );
    assert!(!page.is_complete());

    let full = load_history(&context, &cli).expect("load full history");
    assert!(full.is_complete());
    assert!(full.commits.len() > page.commits.len());
}

#[test]
fn loads_all_stashes_beyond_stash_zero_and_normalizes_their_helpers() {
    let (temp, context, cli) = initialized_repo("all-stashes");
    std::fs::write(temp.0.join("tracked.txt"), "base\n").unwrap();
    cli.run(&temp.0, &["add", "tracked.txt"]).unwrap();
    cli.run(&temp.0, &["commit", "-qm", "track base"]).unwrap();

    std::fs::write(temp.0.join("tracked.txt"), "first stash\n").unwrap();
    std::fs::write(temp.0.join("untracked-1.txt"), "u1\n").unwrap();
    cli.run(&temp.0, &["stash", "push", "-u", "-qm", "first stash"])
        .unwrap();

    std::fs::write(temp.0.join("tracked.txt"), "second stash\n").unwrap();
    cli.run(&temp.0, &["stash", "push", "-qm", "second stash"])
        .unwrap();

    std::fs::write(temp.0.join("tracked.txt"), "third stash\n").unwrap();
    cli.run(&temp.0, &["stash", "push", "-qm", "third stash"])
        .unwrap();

    let third_oid = tip(&cli, &temp, "stash@{0}");
    let second_oid = tip(&cli, &temp, "stash@{1}");
    let first_oid = tip(&cli, &temp, "stash@{2}");

    for history in [
        load_history_page(&context, &cli, 30).expect("load paged history"),
        load_history(&context, &cli).expect("load full history"),
    ] {
        for (expected_oid, expected_ref) in [
            (third_oid, "refs/stash"),
            (second_oid, "refs/stash@{1}"),
            (first_oid, "refs/stash@{2}"),
        ] {
            let commit = history
                .commits
                .iter()
                .find(|commit| commit.oid == expected_oid)
                .unwrap_or_else(|| panic!("missing stash {expected_ref}"));
            assert!(
                commit
                    .refs
                    .iter()
                    .any(|reference| reference == expected_ref),
                "expected ref {expected_ref} in {:?}",
                commit.refs
            );
            assert_eq!(
                commit.parents.len(),
                1,
                "stash {expected_ref} helpers should be stripped"
            );
        }
        assert!(!history.commits.iter().any(|commit| {
            commit.subject.starts_with("index on ")
                || commit.subject.starts_with("untracked files on ")
        }));
    }
}

#[test]
fn supports_structured_graph_filters() {
    let history = CommitHistory {
        head: Some([1; 20]),
        commits: vec![
            CommitInfo {
                oid: [1; 20],
                parents: SmallVec::from_slice(&[[2; 20], [3; 20]]),
                author: CompactAuthor::new("Ada Lovelace", "ada@example.com"),
                authored_at: "2026-12-26T10:00:00Z".into(),
                subject: "Merge branch 'feat/auth'".into(),
                body: Default::default(),
                refs: vec!["HEAD -> main".into()].into(),
            },
            CommitInfo {
                oid: [2; 20],
                parents: SmallVec::from_slice(&[[3; 20]]),
                author: CompactAuthor::new("Grace Hopper", "grace@example.com"),
                authored_at: "2026-12-18T08:00:00Z".into(),
                subject: "feat: add OAuth login".into(),
                body: Default::default(),
                refs: vec!["feat/auth".into()].into(),
            },
            CommitInfo {
                oid: [3; 20],
                parents: SmallVec::new(),
                author: CompactAuthor::new("Ada Lovelace", "ada@example.com"),
                authored_at: "2026-12-12T08:00:00Z".into(),
                subject: "chore: initial repo".into(),
                body: Default::default(),
                refs: vec!["tag: v0.1.0".into()].into(),
            },
        ],
        truncated: false,
        timings: Default::default(),
    };

    assert_eq!(matching_commit_indexes(&history, "is:merge"), [0]);
    assert_eq!(matching_commit_indexes(&history, "no-merges"), [1, 2]);
    assert_eq!(matching_commit_indexes(&history, "-merge"), [1, 2]);
    assert_eq!(
        matching_commit_indexes(&history, "since:2026-12-16"),
        [0, 1]
    );
    assert_eq!(
        matching_commit_indexes(&history, "until:2026-12-21"),
        [1, 2]
    );
    assert_eq!(
        matching_commit_indexes(&history, "after:2026-12-14 before:2026-12-24"),
        [1]
    );
    assert_eq!(matching_commit_indexes(&history, "author:grace"), [1]);
    assert_eq!(
        matching_commit_indexes(&history, "author:ada no-merges"),
        [2]
    );
    assert_eq!(matching_commit_indexes(&history, "ref:v0.1"), [2]);
    assert_eq!(matching_commit_indexes(&history, "branch:feat/auth"), [1]);
    assert_eq!(
        matching_commit_indexes(&history, "no-merges since:2026-12-16 oauth"),
        [1]
    );
}

#[test]
fn commit_info_layout_is_compact() {
    assert_eq!(std::mem::size_of::<CompactTimestamp>(), 32);
    assert_eq!(std::mem::size_of::<CompactSubject>(), 16);
    assert_eq!(std::mem::size_of::<CompactBody>(), 8);
    assert_eq!(std::mem::size_of::<CommitRefs>(), 8);
    // 168 bytes under workspace feature unification (`smallvec/union`, parents = 48B),
    // 176 bytes when testing `githunk-git-core` standalone (parents = 56B).
    let max_size = 120 + std::mem::size_of::<SmallVec<[[u8; 20]; 2]>>();
    assert!(
        std::mem::size_of::<CommitInfo>() <= max_size,
        "CommitInfo grew unexpectedly to {} bytes (max {max_size})",
        std::mem::size_of::<CommitInfo>()
    );
}

#[test]
fn history_parser_packs_subjects_into_shared_arena_and_preserves_utf8() {
    let mut output = log_record('a', Some('c'), "修复 graph 中文标题 🚀", "HEAD -> main");
    output.push_str(&log_record('b', Some('a'), "", ""));
    output.push_str(&log_record('c', None, "feat: third commit", ""));
    let parsed = parse_in_chunks(&[output.as_bytes()]).expect("parse subjects");
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].subject, "修复 graph 中文标题 🚀");
    assert_eq!(parsed[1].subject, "");
    assert_eq!(parsed[2].subject, "feat: third commit");
    assert_eq!(parsed[0].subject.arena_ptr(), parsed[2].subject.arena_ptr());
    assert_eq!(
        parsed[1].subject.arena_ptr(),
        CompactSubject::default().arena_ptr()
    );
    assert_eq!(parsed[1].subject.arena_capacity(), 0);
}

#[test]
fn compact_fields_roundtrip_and_free_when_emptied() {
    let inline = CompactTimestamp::from("2026-12-12T10:00:00+08:00");
    assert!(matches!(inline, CompactTimestamp::Inline { .. }));
    assert_eq!(inline.as_str(), "2026-12-12T10:00:00+08:00");
    assert_eq!(inline, "2026-12-12T10:00:00+08:00");

    let long_ts = "2026-12-12T10:00:00.123456789+08:00";
    let heap = CompactTimestamp::from(long_ts);
    assert!(matches!(heap, CompactTimestamp::Heap(_)));
    assert_eq!(heap.as_str(), long_ts);
    assert!(inline < heap);

    let empty_body = CompactBody::from("");
    assert_eq!(empty_body.as_str(), "");
    assert!(empty_body.is_empty());
    let non_empty_body = CompactBody::from("Line 1\nLine 2");
    assert_eq!(non_empty_body.as_str(), "Line 1\nLine 2");
    assert_eq!(non_empty_body, "Line 1\nLine 2");

    let mut refs = CommitRefs::from(Vec::new());
    assert!(refs.is_empty());
    assert!(refs.as_slice().is_empty());
    refs.push("main".to_owned());
    refs.insert(0, "HEAD -> feature".to_owned());
    assert_eq!(refs.as_slice(), ["HEAD -> feature", "main"]);
    refs.retain_mut(|r| {
        if let Some(stripped) = r.strip_prefix("HEAD -> ") {
            *r = stripped.to_owned();
        }
        r != "main"
    });
    assert_eq!(refs.as_slice(), ["feature"]);
    refs.retain(|_| false);
    assert!(refs.is_empty());
    assert!(refs.as_slice().is_empty());
}

#[test]
fn commit_info_stays_compact_with_single_parent_and_thin_author_arc() {
    assert_eq!(
        std::mem::size_of::<CompactAuthor>(),
        std::mem::size_of::<usize>(),
        "CompactAuthor must remain a single thin pointer"
    );
    assert!(
        std::mem::size_of::<CommitInfo>() <= 128,
        "CommitInfo grew beyond 128 bytes: {} bytes",
        std::mem::size_of::<CommitInfo>()
    );
}

#[test]
fn gix_history_decorates_annotated_tags_detached_head_and_iso8601_dates() {
    let (temp, context, cli) = initialized_repo("gix-decorations");
    cli.run_program(
        &temp.0,
        "env",
        &[
            "GIT_AUTHOR_DATE=2026-12-12T10:27:22+08:00",
            "GIT_COMMITTER_DATE=2026-12-12T10:27:22+08:00",
            "git",
            "commit",
            "--allow-empty",
            "-qm",
            "release title\n\nbody line that stays omitted",
        ],
    )
    .expect("create release commit");
    let release_oid = tip(&cli, &temp, "HEAD");
    cli.run(
        &temp.0,
        &["tag", "-a", "v1.0.0", "-m", "annotated release tag"],
    )
    .expect("create annotated tag");
    cli.run(&temp.0, &["tag", "lightweight"])
        .expect("create lightweight tag");

    let attached = load_history(&context, &cli).expect("load attached history");
    let release = attached
        .commits
        .iter()
        .find(|commit| commit.oid == release_oid)
        .expect("find release commit");
    assert_eq!(release.authored_at, "2026-12-12T10:27:22+08:00");
    assert_eq!(&*release.subject, "release title");
    assert!(release.body.is_empty());
    assert!(release.refs.iter().any(|r| r == "HEAD -> main"));
    assert!(!release.refs.iter().any(|r| r == "main"));
    assert!(release.refs.iter().any(|r| r == "tag: v1.0.0"));
    assert!(release.refs.iter().any(|r| r == "tag: lightweight"));

    // Fast first page skips remote-only commits and tags while keeping local HEAD.
    let fast_page = load_history_first_page_fast(
        &context,
        &cli,
        release_oid,
        HISTORY_FIRST_PAGE_SIZE,
        &HistoryVisibility::default(),
    )
    .expect("load fast first page");
    assert_eq!(fast_page.commits[0].oid, release_oid);
    assert!(
        fast_page.commits[0]
            .refs
            .iter()
            .any(|r| r == "HEAD -> main")
    );

    // Detached HEAD shows `HEAD` alongside the branch name.
    cli.run(&temp.0, &["checkout", "-q", "--detach", "HEAD"])
        .expect("detach HEAD");
    let detached = load_history(&context, &cli).expect("load detached history");
    let detached_release = detached
        .commits
        .iter()
        .find(|commit| commit.oid == release_oid)
        .expect("find detached release commit");
    assert!(detached_release.refs.iter().any(|r| r == "HEAD"));
    assert!(detached_release.refs.iter().any(|r| r == "main"));

    // Single-ref loader works on tags as well as branches.
    let tag_history = load_history_for(&context, &cli, Some("v1.0.0")).expect("load tag history");
    assert_eq!(tag_history.commits.len(), 2);
    assert_eq!(tag_history.commits[0].oid, release_oid);
}

#[test]
fn gix_history_handles_unborn_empty_repo() {
    let temp = TempRepo::new("gix-unborn");
    let cli = GitCli::default();
    cli.run(&temp.0, &["init", "-q", "-b", "main"])
        .expect("init empty repo");
    let context = RepoContext::open(&temp.0).expect("open empty repo");

    let history = load_history(&context, &cli).expect("unborn repo should not fail");
    assert!(history.head.is_none());
    assert!(history.commits.is_empty());
    assert!(!history.truncated);
}

#[test]
fn gix_history_skips_non_commit_refs_such_as_tree_and_blob_refs() {
    let (temp, context, cli) = initialized_repo("gix-non-commit-refs");
    let head_oid = tip(&cli, &temp, "HEAD");

    // Empty tree OID (`4b825dc642cb6eb9a060e54bf8d69288fbee4904`) referenced by a custom ref.
    let empty_tree_out = cli
        .output(
            &temp.0,
            &["hash-object", "-t", "tree", "-w", "--stdin"],
            None,
        )
        .expect("write empty tree");
    let empty_tree_hex = String::from_utf8_lossy(&empty_tree_out.stdout)
        .trim()
        .to_owned();
    cli.run(
        &temp.0,
        &["update-ref", "refs/meta/empty-tree", &empty_tree_hex],
    )
    .expect("create tree ref");
    cli.run(
        &temp.0,
        &["update-ref", "refs/tags/tree-tag", &empty_tree_hex],
    )
    .expect("create tree tag");

    // Blob object referenced by a custom ref.
    std::fs::write(temp.0.join("blob.txt"), "hello\n").expect("write blob file");
    let blob_out = cli
        .output(&temp.0, &["hash-object", "-w", "blob.txt"], None)
        .expect("hash blob");
    let blob_hex = String::from_utf8_lossy(&blob_out.stdout).trim().to_owned();
    cli.run(&temp.0, &["update-ref", "refs/meta/blob-ref", &blob_hex])
        .expect("create blob ref");

    let full = load_history(&context, &cli).expect("full history must skip non-commit refs");
    assert_eq!(full.head, Some(head_oid));
    assert_eq!(full.commits.len(), 1);
    assert_eq!(full.commits[0].oid, head_oid);

    let paged =
        load_history_page(&context, &cli, 50).expect("paged history must skip non-commit refs");
    assert_eq!(paged.commits.len(), 1);
    assert_eq!(paged.commits[0].oid, head_oid);
}
