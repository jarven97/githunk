use githunk_git_core::RepoContextExt;
use std::path::PathBuf;
use std::time::Instant;

use githunk_core::{layout_graph, layout_graph_partial};
use githunk_git_core::{
    ChangeKind, FileChange, GitCli, RepoContext, commit_store, load_file_diff, load_history,
    load_history_page, load_snapshot,
};
use githunk_ui::ui::DiffDocumentFile as DiffFile;

fn timed<T>(label: &str, operation: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = operation();
    println!("{label}: {:?}", started.elapsed());
    result
}

fn main() {
    let path = PathBuf::from(std::env::args().nth(1).expect("repository path"));
    let linked = std::env::args().nth(2).map(PathBuf::from);
    let cli = GitCli::default();
    let context = timed("context_open", || RepoContext::open(&path).unwrap());
    let snapshot = timed("snapshot_load", || load_snapshot(&path, &cli).unwrap());
    println!("changes: {}", snapshot.changes.len());
    for _ in 0..3 {
        timed("snapshot_load", || load_snapshot(&path, &cli).unwrap());
    }
    if let Some(linked) = linked.as_ref() {
        for _ in 0..3 {
            timed("linked_snapshot_load", || {
                load_snapshot(linked, &cli).unwrap()
            });
        }
    }
    let first_page = timed("history_page_load", || {
        load_history_page(&context, &cli, commit_store::HISTORY_FIRST_PAGE_SIZE).unwrap()
    });
    for _ in 0..4 {
        let page = timed("history_page_load", || {
            load_history_page(&context, &cli, commit_store::HISTORY_FIRST_PAGE_SIZE).unwrap()
        });
        timed("history_page_layout", || {
            let commits = page.commits.iter().map(|commit| {
                (
                    &commit.oid,
                    commit.parents.as_slice(),
                    commit.refs.as_slice(),
                )
            });
            if page.is_complete() {
                layout_graph(commits)
            } else {
                layout_graph_partial(commits)
            }
        });
    }
    let history = timed("history_load", || load_history(&context, &cli).unwrap());
    println!("commits: {}", history.commits.len());
    let page_oids = first_page
        .commits
        .iter()
        .map(|commit| commit.oid)
        .collect::<Vec<_>>();
    let full_prefix = history
        .commits
        .iter()
        .take(page_oids.len())
        .map(|commit| commit.oid)
        .collect::<Vec<_>>();
    println!("first_page_is_prefix: {}", page_oids == full_prefix);
    for _ in 0..5 {
        timed("graph_layout", || {
            layout_graph(history.commits.iter().map(|commit| {
                (
                    &commit.oid,
                    commit.parents.as_slice(),
                    commit.refs.as_slice(),
                )
            }))
        });
    }
    if linked.is_none() {
        return;
    }
    let change = FileChange {
        path: PathBuf::from("large.txt"),
        old_path: None,
        staged: None,
        unstaged: Some(ChangeKind::Modified),
    };
    for _ in 0..3 {
        let diff = timed("large_file_diff", || {
            load_file_diff(&context, &change).unwrap()
        });
        println!(
            "diff_rows: {}, patch_bytes: {}",
            diff.rows.len(),
            diff.patch.len()
        );
        timed("diff_patch_parse", || DiffFile::parse(&diff.patch).unwrap());
        println!("fingerprint: {}", diff.fingerprint);
    }
    let big_path = path.join("large.txt");
    let metadata = std::fs::metadata(&big_path).unwrap();
    println!("large_file_bytes: {}", metadata.len());
    let oversized_path = path.join("oversized.bin");
    if oversized_path.exists() {
        let change = FileChange {
            path: PathBuf::from("oversized.bin"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Added),
        };
        for _ in 0..3 {
            let diff = timed("oversized_file_diff", || {
                load_file_diff(&context, &change).unwrap()
            });
            println!("oversized_diff_rows: {}", diff.rows.len());
        }
    }
    let oid = commit_store::head_oid(&context, &cli).unwrap().unwrap();
    for _ in 0..3 {
        timed("commit_files_load", || {
            commit_store::load_commit_files(&context, &cli, oid).unwrap()
        });
    }
}
