use super::command::{DiskCommandEntry, format_command_disk_line};
use super::disk::format_captured_output;
use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "githunk-oplog-{label}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn writes_untruncated_output_and_streams_back_from_disk() {
    let root = temp_dir("stream");
    let repo_dir = temp_dir("stream-repo");
    let long_err = "e".repeat(5000);
    let log_file = root.join(format!("githunk-{}.log", today()));
    let sample = format!(
        "2026-12-12 10:00:00.000 +0800 [app][INFO][repo] open-repo (12ms) {repo}\n\
         2026-12-12 10:00:01.000 +0800 [action] dir={repo} git-op refresh-fetch-all\n\
         2026-12-12 10:00:02.000 +0800 [git] exit 1 350ms dir={repo} git fetch --all --prune stdout=42B stderr={long_err}\n",
        repo = repo_dir.display()
    );
    std::fs::write(&log_file, sample).unwrap();

    let targets = normalized_targets(std::slice::from_ref(&repo_dir));
    let repo_entries = stream_entries_from_disk(&root, &targets);
    assert_eq!(repo_entries.len(), 2);
    assert!(matches!(
        &repo_entries[1].kind,
        OpLogKind::Command { stderr, .. } if stderr.len() == 5000
    ));

    let summary = storage_summary_in(&root);
    assert_eq!(summary.files, 1);
    assert!(summary.total_bytes > 5000);

    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(repo_dir).unwrap();
}

#[test]
fn escapes_newlines_without_truncating_long_lines() {
    let long = "x".repeat(4000);
    let escaped = escape_single_line(&long);
    assert_eq!(escaped.len(), 4000);
    assert_eq!(escape_single_line("a\nb\r\nc"), "a\\nb\\nc");
}

#[test]
fn prunes_only_files_older_than_configured_retention_days() {
    let root = temp_dir("retention");
    let today_date = chrono::Local::now().date_naive();
    let old_date = today_date - chrono::Duration::days(15);
    let recent_date = today_date - chrono::Duration::days(2);
    let old_file = root.join(format!("githunk-{}.log", old_date.format("%Y-%m-%d")));
    let recent_file = root.join(format!("githunk-{}.log", recent_date.format("%Y-%m-%d")));
    std::fs::write(&old_file, "old\n").unwrap();
    std::fs::write(&recent_file, "recent\n").unwrap();

    // None keeps all files indefinitely.
    assert!(!prune_directory(&root, None));
    assert!(old_file.exists());
    assert!(recent_file.exists());

    // 7-day retention removes the 15-day-old file and preserves the 2-day-old file.
    assert!(prune_directory(&root, Some(7)));
    assert!(!old_file.exists());
    assert!(recent_file.exists());

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn formats_machine_delimited_git_output_readably_and_summarizes_binary() {
    let log_out = b"abc123\x1fparent1\x1fJarven\x1fjarven@example.com\x1ffeat: test\x1e";
    assert_eq!(
        format_captured_output(log_out),
        "abc123 | parent1 | Jarven | jarven@example.com | feat: test"
    );

    let nul_out = b"src/main.rs\0src/lib.rs\0";
    assert_eq!(format_captured_output(nul_out), "src/main.rs\nsrc/lib.rs");

    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
    assert_eq!(format_captured_output(png), "<binary output: 16 bytes>");
}

#[test]
fn disk_cache_caps_entries_and_releases_memory() {
    let root = temp_dir("cap");
    let repo_dir = temp_dir("cap-repo");
    let log_file = root.join(format!("githunk-{}.log", today()));
    let total = DISK_CACHE_MAX_ENTRIES + 50;
    let mut content = String::new();
    for i in 0..total {
        let sec = (i / 1000) % 60;
        let ms = i % 1000;
        content.push_str(&format!(
            "2026-12-12 09:00:{sec:02}.{ms:03} +0800 [action] dir={} step {i}\n",
            repo_dir.display()
        ));
    }
    std::fs::write(&log_file, content).unwrap();

    let targets = normalized_targets(std::slice::from_ref(&repo_dir));
    let entries = stream_entries_from_disk(&root, &targets);
    assert_eq!(entries.len(), DISK_CACHE_MAX_ENTRIES);

    release_disk_cache();
    assert!(
        lock(disk_cache())
            .as_ref()
            .is_none_or(|cache| cache.directory != root)
    );

    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(repo_dir).unwrap();
}

#[test]
fn multiline_arguments_escape_on_disk_and_preserve_stdout_stderr() {
    let root = temp_dir("multiline-args");
    let repo_dir = temp_dir("multiline-args-repo");
    let log_file = root.join(format!("githunk-{}.log", today()));
    let args = "commit -m Merge branch 'feat' into main\n\nConflicts:\nsrc/app.vue";
    let out = "[main 09b3eaeb12] Merge branch 'feat' into main";
    let err = "14:09:34.472 read-cache.c:2363 performance: 0.003s: read cache\n14:09:45.130 trace.c:416 performance: 10.663s: git command";
    let disk_stdout = escape_single_line(out);
    let disk_stderr = escape_single_line(err);
    let disk_line = format_command_disk_line(DiskCommandEntry {
        directory: &repo_dir,
        program: "git",
        arguments: args,
        elapsed: 10_714,
        status: None,
        stdout_len: out.len(),
        disk_stdout: &disk_stdout,
        disk_stderr: &disk_stderr,
    });
    assert!(
        !disk_line.contains('\n'),
        "disk record must stay single-line"
    );
    let record = format!("2026-12-12 14:09:45.153 +0800 {disk_line}\n");
    std::fs::write(&log_file, record).unwrap();

    let targets = normalized_targets(std::slice::from_ref(&repo_dir));
    let entries = stream_entries_from_disk(&root, &targets);
    assert_eq!(entries.len(), 1);
    match &entries[0].kind {
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            stdout_len,
            stdout,
            stderr,
            ..
        } => {
            assert_eq!(program, "git");
            assert_eq!(arguments, args);
            assert_eq!(*duration_ms, 10_714);
            assert_eq!(*stdout_len, out.len());
            assert_eq!(stdout, out);
            assert_eq!(stderr, err);
        }
        other => panic!("expected Command, got {other:?}"),
    }

    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(repo_dir).unwrap();
}

#[test]
fn disk_records_round_trip_repository_paths_with_spaces() {
    let root = temp_dir("space-path-root");
    let repo_dir = root.join("my repo with spaces");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let log_file = root.join(format!("githunk-{}.log", today()));

    let action_line = format!(
        "2026-12-12 14:09:45.153 +0800 [action] {} stage-file src/main.rs\n",
        display(&repo_dir)
    );
    let git_line = format!(
        "2026-12-12 14:09:46.000 +0800 [git] ok 12ms {} git status\n",
        display(&repo_dir)
    );
    std::fs::write(&log_file, format!("{action_line}{git_line}")).unwrap();

    let targets = normalized_targets(std::slice::from_ref(&repo_dir));
    let entries = stream_entries_from_disk(&root, &targets);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].directory.as_deref(), Some(repo_dir.as_path()));
    assert_eq!(entries[1].directory.as_deref(), Some(repo_dir.as_path()));
    assert!(matches!(
        &entries[0].kind,
        OpLogKind::Action { name, detail } if name == "stage-file" && detail == "src/main.rs"
    ));
    assert!(matches!(
        &entries[1].kind,
        OpLogKind::Command { program, arguments, .. } if program == "git" && arguments == "status"
    ));

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn redacts_url_credentials_and_survives_invalid_utf8_log_lines() {
    assert_eq!(
        redact_url_credentials("fetch https://user:s3cr3t@github.com/org/repo.git"),
        "fetch https://***@github.com/org/repo.git"
    );
    assert_eq!(
        redact_url_credentials("clone ssh://token@example.com/a/b"),
        "clone ssh://***@example.com/a/b"
    );

    let root = temp_dir("non-utf8-oplog");
    let repo_dir = root.join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let log_file = root.join(format!("githunk-{}.log", today()));
    let mut raw = Vec::new();
    raw.extend_from_slice(
        format!(
            "2026-12-12 14:09:45.153 +0800 [git] ok 1ms {} git log ",
            display(&repo_dir)
        )
        .as_bytes(),
    );
    raw.extend_from_slice(b"\xff\xfe\n");
    raw.extend_from_slice(
        format!(
            "2026-12-12 14:09:46.000 +0800 [git] ok 2ms {} git status\n",
            display(&repo_dir)
        )
        .as_bytes(),
    );
    std::fs::write(&log_file, raw).unwrap();

    let targets = normalized_targets(std::slice::from_ref(&repo_dir));
    let entries = stream_entries_from_disk(&root, &targets);
    assert_eq!(entries.len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}
