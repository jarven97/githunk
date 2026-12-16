//! Reproducible large-repository and multi-workspace stress fixtures and SLO
//! benchmarks (`#[ignore]` so regular `cargo test` remains fast).
//!
//! Run in Release mode:
//!   cargo test --release --locked -p githunk-git-core --test stress_bench -- --ignored --nocapture

use githunk_git_core::RepoContextExt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use githunk_git_core::{
    ChangeKind, CliError, DEFAULT_BACKGROUND_FETCH_TIMEOUT, FileChange, GitCli,
    HISTORY_FIRST_PAGE_SIZE, HistoryVisibility, RepoContext, build_hunk_patch, evict_cached_repo,
    fetch_all_background_with_timeout, load_file_diff, load_history_first_page_fast,
    load_snapshot_fast, load_snapshot_with_parents_with_timings, parse_single_file_patch,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "githunk-stress-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn git {:?}: {e}", args));
    assert!(
        output.status.success(),
        "git {:?} failed in {}: {}",
        args,
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn current_rss_kib() -> Option<u64> {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Builds a realistic mega-repository fixture using `git fast-import`:
/// - 20,000+ commits with periodic multi-branch merges
/// - 3,000+ tracked files in the working tree
/// - 200+ local branches
/// - 5 linked worktrees
/// - 5,000-line modified file in the working tree with scattered multi-line hunks
fn build_mega_repo_fixture(root: &Path) -> (PathBuf, PathBuf) {
    let repo_dir = root.join("mega-repo");
    std::fs::create_dir_all(&repo_dir).expect("mkdir mega-repo");
    run_git(&repo_dir, &["init", "-q", "-b", "main"]);
    run_git(&repo_dir, &["config", "user.name", "Stress Bot"]);
    run_git(&repo_dir, &["config", "user.email", "stress@githunk.local"]);

    let gen_started = Instant::now();
    let mut child = Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(&repo_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn git fast-import");

    {
        let mut stdin = std::io::BufWriter::new(child.stdin.take().expect("stdin"));
        let base_ts: i64 = 1_700_000_000;

        // 1. Seed 5,000-line source file + 3,000 tracked files in commit #1.
        let mut big_content = String::with_capacity(5000 * 48);
        for line in 1..=5000 {
            big_content.push_str(&format!(
                "pub fn stress_line_{line:04}(x: u64) -> u64 {{ x + {line} }}\n"
            ));
        }

        writeln!(stdin, "commit refs/heads/main").unwrap();
        writeln!(stdin, "mark :1").unwrap();
        writeln!(
            stdin,
            "committer Stress Bot <stress@githunk.local> {base_ts} +0000"
        )
        .unwrap();
        let init_msg = "chore: seed 3000+ files and 5000-line file";
        writeln!(stdin, "data {}\n{init_msg}", init_msg.len()).unwrap();

        writeln!(stdin, "M 100644 inline src/big_5000.rs").unwrap();
        writeln!(stdin, "data {}", big_content.len()).unwrap();
        stdin.write_all(big_content.as_bytes()).unwrap();
        writeln!(stdin).unwrap();

        for idx in 0..3000usize {
            let dir_idx = idx / 100;
            let file_body =
                format!("// module {dir_idx} file {idx}\npub const ID_{idx}: usize = {idx};\n");
            writeln!(
                stdin,
                "M 100644 inline packages/mod_{dir_idx:02}/file_{idx:04}.rs"
            )
            .unwrap();
            writeln!(stdin, "data {}", file_body.len()).unwrap();
            stdin.write_all(file_body.as_bytes()).unwrap();
            writeln!(stdin).unwrap();
        }

        // 2. Generate 20,040 commits with multi-branch merges every 50 commits.
        let mut mark: usize = 1;
        let mut main_mark: usize = 1;
        let total_commits: usize = 20_040;
        let mut ts = base_ts + 60;

        let mut i = 1usize;
        while i < total_commits {
            if i.is_multiple_of(50) && i + 2 < total_commits {
                // Create a side branch commit off main_mark, then merge it back into main.
                mark += 1;
                let side_mark = mark;
                let side_body =
                    format!("// side commit {side_mark}\npub const SIDE: usize = {side_mark};\n");
                let side_msg = format!("feat(side): topic change #{side_mark}");
                writeln!(stdin, "commit refs/heads/tmp-merge").unwrap();
                writeln!(stdin, "mark :{side_mark}").unwrap();
                writeln!(
                    stdin,
                    "committer Stress Bot <stress@githunk.local> {ts} +0000"
                )
                .unwrap();
                writeln!(stdin, "data {}\n{side_msg}", side_msg.len()).unwrap();
                writeln!(stdin, "from :{main_mark}").unwrap();
                writeln!(stdin, "M 100644 inline packages/mod_00/side.rs").unwrap();
                writeln!(stdin, "data {}", side_body.len()).unwrap();
                stdin.write_all(side_body.as_bytes()).unwrap();
                writeln!(stdin).unwrap();
                ts += 15;

                mark += 1;
                let merge_mark = mark;
                let merge_msg = format!("Merge branch 'topic-{side_mark}' into main");
                writeln!(stdin, "commit refs/heads/main").unwrap();
                writeln!(stdin, "mark :{merge_mark}").unwrap();
                writeln!(
                    stdin,
                    "committer Stress Bot <stress@githunk.local> {ts} +0000"
                )
                .unwrap();
                writeln!(stdin, "data {}\n{merge_msg}", merge_msg.len()).unwrap();
                writeln!(stdin, "from :{main_mark}").unwrap();
                writeln!(stdin, "merge :{side_mark}").unwrap();
                let merged_body =
                    format!("// merged {merge_mark}\npub const MERGED: usize = {merge_mark};\n");
                writeln!(stdin, "M 100644 inline packages/mod_00/merged.rs").unwrap();
                writeln!(stdin, "data {}", merged_body.len()).unwrap();
                stdin.write_all(merged_body.as_bytes()).unwrap();
                writeln!(stdin).unwrap();

                main_mark = merge_mark;
                ts += 15;
                i += 2;
            } else {
                mark += 1;
                let msg = format!("feat(core): incremental commit #{mark}");
                let body = format!("// rev {mark}\npub const REV: usize = {mark};\n");
                writeln!(stdin, "commit refs/heads/main").unwrap();
                writeln!(stdin, "mark :{mark}").unwrap();
                writeln!(
                    stdin,
                    "committer Stress Bot <stress@githunk.local> {ts} +0000"
                )
                .unwrap();
                writeln!(stdin, "data {}\n{msg}", msg.len()).unwrap();
                writeln!(stdin, "from :{main_mark}").unwrap();
                writeln!(stdin, "M 100644 inline packages/mod_00/rev.rs").unwrap();
                writeln!(stdin, "data {}", body.len()).unwrap();
                stdin.write_all(body.as_bytes()).unwrap();
                writeln!(stdin).unwrap();

                main_mark = mark;
                ts += 15;
                i += 1;
            }
        }

        // 3. Create 205 local branches pointing across recent history.
        for b in 0..205usize {
            let target_mark = main_mark.saturating_sub(b * 3).max(1);
            writeln!(stdin, "reset refs/heads/feature-{b:03}").unwrap();
            writeln!(stdin, "from :{target_mark}").unwrap();
        }
        stdin.flush().unwrap();
    }

    let status = child.wait().expect("wait fast-import");
    assert!(status.success(), "git fast-import failed");
    run_git(&repo_dir, &["branch", "-D", "tmp-merge"]);
    run_git(&repo_dir, &["checkout", "-f", "main"]);

    // 4. Create 5 linked worktrees.
    let wt_root = root.join("worktrees");
    std::fs::create_dir_all(&wt_root).expect("mkdir worktrees");
    for w in 0..5usize {
        let wt_path = wt_root.join(format!("wt-{w}"));
        let branch = format!("feature-{w:03}");
        run_git(
            &repo_dir,
            &["worktree", "add", "-q", wt_path.to_str().unwrap(), &branch],
        );
    }

    // 5. Modify the 5,000-line file with 50 scattered multi-line hunks in the working tree.
    let big_rel = PathBuf::from("src/big_5000.rs");
    let big_abs = repo_dir.join(&big_rel);
    let mut modified = String::with_capacity(5000 * 52);
    for line in 1..=5000 {
        if line % 100 == 10 || line % 100 == 11 {
            modified.push_str(&format!(
                "pub fn stress_line_{line:04}(x: u64) -> u64 {{ x.wrapping_add({line} * 2) }}\n"
            ));
        } else if line % 100 == 50 {
            modified.push_str(&format!(
                "pub fn stress_line_{line:04}(x: u64) -> u64 {{ x + {line} }}\n"
            ));
            modified.push_str(&format!(
                "pub fn stress_extra_{line:04}(x: u64) -> u64 {{ x ^ {line} }}\n"
            ));
        } else {
            modified.push_str(&format!(
                "pub fn stress_line_{line:04}(x: u64) -> u64 {{ x + {line} }}\n"
            ));
        }
    }
    std::fs::write(&big_abs, modified).expect("write modified 5000-line file");

    println!(
        "[fixture] mega-repo built in {:.2}s (20,040+ commits, 3,001+ files, 206 branches, 5 worktrees, 5,000-line modified file)",
        gen_started.elapsed().as_secs_f64()
    );
    (repo_dir, big_rel)
}

#[test]
#[ignore = "Heavy mega-repo stress benchmark; run with `cargo test --release --locked -p githunk-git-core --test stress_bench -- --ignored --nocapture`"]
fn stress_mega_repo_slo_and_memory() {
    let guard = TempDirGuard::new("mega");
    let (repo_dir, big_rel) = build_mega_repo_fixture(guard.path());
    let cli = GitCli::default();

    // Cold interactive open: snapshot_fast + first history page.
    evict_cached_repo(&repo_dir, None);
    let t_fast = Instant::now();
    let fast_snap = load_snapshot_fast(&repo_dir).expect("load_snapshot_fast");
    let fast_ms = t_fast.elapsed().as_secs_f64() * 1000.0;

    let head = fast_snap.head.expect("head oid");
    let t_hist = Instant::now();
    let hist = load_history_first_page_fast(
        &fast_snap.context,
        &cli,
        head,
        HISTORY_FIRST_PAGE_SIZE,
        &HistoryVisibility::default(),
    )
    .expect("load_history_first_page_fast");
    let hist_ms = t_hist.elapsed().as_secs_f64() * 1000.0;
    let interactive_ms = fast_ms + hist_ms;

    // Full snapshot with timings breakdown (identifies top hotspots).
    evict_cached_repo(&repo_dir, None);
    let t_full = Instant::now();
    let (full_snap, timings) = load_snapshot_with_parents_with_timings(&repo_dir, Vec::new(), &cli)
        .expect("load_snapshot_with_parents_with_timings");
    let full_ms = t_full.elapsed().as_secs_f64() * 1000.0;

    assert!(
        full_snap.branches.len() >= 200,
        "expected >= 200 branches, got {}",
        full_snap.branches.len()
    );
    assert!(
        full_snap.worktrees.len() >= 6,
        "expected >= 6 worktrees (main + 5 linked), got {}",
        full_snap.worktrees.len()
    );
    assert!(
        !hist.commits.is_empty(),
        "expected non-empty first history page"
    );

    // 5,000-line Diff + Hunk parse + Patch build SLO (< 150ms).
    let change = FileChange {
        path: big_rel.clone(),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Modified),
    };
    let t_diff = Instant::now();
    let file_diff = load_file_diff(&full_snap.context, &change).expect("load_file_diff");
    let parsed = parse_single_file_patch(&file_diff.patch).expect("parse 5000-line patch");
    let first_hunk_patch = build_hunk_patch(&parsed, 0).expect("build hunk 0 patch");
    let diff_ms = t_diff.elapsed().as_secs_f64() * 1000.0;
    assert!(
        parsed.hunks.len() >= 50,
        "expected >= 50 hunks, got {}",
        parsed.hunks.len()
    );
    assert!(!first_hunk_patch.is_empty());

    // 3-round park/unpark RSS stability check.
    let mut rss_rounds = Vec::with_capacity(3);
    for round in 1..=3 {
        let snap = load_snapshot_fast(&repo_dir).expect("unpark snapshot");
        let page = load_history_first_page_fast(
            &snap.context,
            &cli,
            snap.head.unwrap(),
            HISTORY_FIRST_PAGE_SIZE,
            &HistoryVisibility::default(),
        )
        .expect("unpark history");
        let diff = load_file_diff(&snap.context, &change).expect("unpark diff");
        assert!(!page.commits.is_empty() && !diff.patch.is_empty());
        let common_dir = snap.context.common_dir.clone();
        drop(diff);
        drop(page);
        drop(snap);
        evict_cached_repo(&repo_dir, Some(&common_dir));
        let rss = current_rss_kib().unwrap_or(0);
        rss_rounds.push((round, rss));
    }

    println!("=== Mega-Repo Release SLO Report ===");
    println!(
        "  branches={} worktrees={} first_page_commits={} hunks={}",
        full_snap.branches.len(),
        full_snap.worktrees.len(),
        hist.commits.len(),
        parsed.hunks.len(),
    );
    println!("  load_snapshot_fast:         {fast_ms:.2} ms");
    println!("  load_history_first_page:    {hist_ms:.2} ms");
    println!("  interactive_total:          {interactive_ms:.2} ms (SLO < 800 ms)");
    println!(
        "  full_snapshot_total:        {full_ms:.2} ms (refs={}ms status={}ms stashes={}ms submodules={}ms worktrees={}ms)",
        timings.refs_ms,
        timings.status_ms,
        timings.stashes_ms,
        timings.submodules_ms,
        timings.worktrees_ms,
    );
    println!("  5000-line diff+parse+hunk:  {diff_ms:.2} ms (SLO < 150 ms)");
    for (round, rss_kib) in &rss_rounds {
        println!(
            "  park/unpark round {round} RSS:   {:.2} MiB ({rss_kib} KiB)",
            *rss_kib as f64 / 1024.0
        );
    }

    // Verify SLO bounds in release builds.
    if !cfg!(debug_assertions) {
        assert!(
            interactive_ms < 800.0,
            "mega-repo interactive load exceeded 800ms SLO: {interactive_ms:.2}ms"
        );
        assert!(
            diff_ms < 150.0,
            "5,000-line diff exceeded 150ms SLO: {diff_ms:.2}ms"
        );
        if let (Some(&(_, r1)), Some(&(_, r3))) = (rss_rounds.first(), rss_rounds.last())
            && r1 > 0
        {
            let growth_mib = (r3 as f64 - r1 as f64) / 1024.0;
            println!("  park/unpark RSS delta (R3-R1): {growth_mib:+.2} MiB");
            assert!(
                growth_mib < 64.0,
                "unexpected RSS growth across 3 park/unpark rounds: {growth_mib:.2} MiB"
            );
        }
    }
}

#[test]
#[ignore = "Multi-repo workspace sliding-window & timeout stress benchmark; run with `cargo test --release --locked -p githunk-git-core --test stress_bench -- --ignored --nocapture`"]
fn stress_multi_repo_sliding_window_and_timeout() {
    assert_eq!(DEFAULT_BACKGROUND_FETCH_TIMEOUT, Duration::from_secs(45));

    let guard = TempDirGuard::new("multi-repo");
    let root = guard.path();

    // Create a slow upload-pack wrapper script for repo-00 that sleeps 15 seconds.
    #[cfg(unix)]
    let slow_script = {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join("slow-upload-pack.sh");
        std::fs::write(&path, "#!/bin/sh\nsleep 15\nexec git-upload-pack \"$@\"\n")
            .expect("write slow script");
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).expect("chmod slow script");
        path
    };

    // Build 10 repositories with local bare remotes.
    let mut contexts = Vec::with_capacity(10);
    for idx in 0..10usize {
        let bare = root.join(format!("remote-{idx:02}.git"));
        let work = root.join(format!("repo-{idx:02}"));
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        run_git(&bare, &["init", "--bare", "-q"]);
        run_git(&work, &["init", "-q", "-b", "main"]);
        run_git(&work, &["config", "user.name", "Stress Bot"]);
        run_git(&work, &["config", "user.email", "stress@githunk.local"]);
        std::fs::write(work.join("README.md"), format!("repo {idx}\n")).unwrap();
        run_git(&work, &["add", "README.md"]);
        run_git(&work, &["commit", "-q", "-m", "init"]);
        run_git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run_git(&work, &["push", "-q", "-u", "origin", "main"]);

        #[cfg(unix)]
        if idx == 0 {
            run_git(
                &work,
                &[
                    "config",
                    "remote.origin.uploadpack",
                    slow_script.to_str().unwrap(),
                ],
            );
        }

        contexts.push(RepoContext::open(&work).expect("open repo context"));
    }

    // Run all 10 fetches through a 3-slot sliding-window semaphore (mirroring
    // MAX_CONCURRENT_BG_FETCHES = 3), with repo-00 timing out at 2s.
    let started = Instant::now();
    let max_concurrency = 3usize;
    let active = Arc::new(AtomicUsize::new(0));
    let peak_active = Arc::new(AtomicUsize::new(0));
    let next_idx = Arc::new(AtomicUsize::new(0));
    let ok_count = Arc::new(AtomicUsize::new(0));
    let timeout_count = Arc::new(AtomicUsize::new(0));
    let contexts = Arc::new(contexts);
    let cli = Arc::new(GitCli::default());

    let mut handles = Vec::with_capacity(max_concurrency);
    for _ in 0..max_concurrency {
        let active = Arc::clone(&active);
        let peak_active = Arc::clone(&peak_active);
        let next_idx = Arc::clone(&next_idx);
        let ok_count = Arc::clone(&ok_count);
        let timeout_count = Arc::clone(&timeout_count);
        let contexts = Arc::clone(&contexts);
        let cli = Arc::clone(&cli);
        handles.push(std::thread::spawn(move || {
            loop {
                let idx = next_idx.fetch_add(1, Ordering::SeqCst);
                if idx >= contexts.len() {
                    break;
                }
                let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak_active.fetch_max(current, Ordering::SeqCst);

                let res = fetch_all_background_with_timeout(
                    &cli,
                    &contexts[idx],
                    Duration::from_secs(2),
                    None,
                );
                active.fetch_sub(1, Ordering::SeqCst);

                match res {
                    Ok(()) => {
                        ok_count.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(CliError::TimedOut { .. }) => {
                        assert_eq!(idx, 0, "only slow repo-00 should time out");
                        timeout_count.fetch_add(1, Ordering::SeqCst);
                    }
                    Err(other) => panic!("unexpected fetch error on repo-{idx:02}: {other}"),
                }
            }
        }));
    }
    for h in handles {
        h.join().expect("worker thread join");
    }

    let elapsed = started.elapsed();
    let peak = peak_active.load(Ordering::SeqCst);
    let succeeded = ok_count.load(Ordering::SeqCst);
    let timed_out = timeout_count.load(Ordering::SeqCst);

    println!("=== Multi-Repo 10-Workspace Sliding Window Report ===");
    println!("  repos=10 max_slots=3 peak_concurrency={peak}");
    println!("  fast_succeeded={succeeded} slow_timed_out={timed_out}");
    println!("  total_wall_clock={:.2}s", elapsed.as_secs_f64());

    assert!(
        peak <= max_concurrency,
        "peak concurrency {peak} exceeded {max_concurrency}"
    );
    #[cfg(unix)]
    {
        assert_eq!(succeeded, 9, "all 9 fast repos must succeed");
        assert_eq!(timed_out, 1, "slow repo-00 must fail with TimedOut");
        assert!(
            elapsed < Duration::from_secs(8),
            "sliding window should complete well before slow script's 15s sleep; took {:?}",
            elapsed
        );
    }
}
