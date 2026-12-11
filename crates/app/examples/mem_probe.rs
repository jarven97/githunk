use std::path::PathBuf;

use githunk_git_core::{CommitInfo, GitCli, RepoContext, load_history};
use githunk_review_model::{GraphRow, layout_graph};

fn main() {
    let path = PathBuf::from(std::env::args().nth(1).expect("repository path"));
    let mode = std::env::args().nth(2).unwrap_or_else(|| "layout".into());
    let cli = GitCli::default();
    let context = RepoContext::open(&path).unwrap();
    let history = load_history(&context, &cli).unwrap();

    println!("commits: {}", history.commits.len());
    println!("size_of CommitInfo: {}", std::mem::size_of::<CommitInfo>());
    println!("size_of GraphRow: {}", std::mem::size_of::<GraphRow>());
    let strings: usize = history
        .commits
        .iter()
        .map(|commit| {
            commit.subject.len()
                + commit.author_name.len()
                + commit.author_email.len()
                + commit.authored_at.len()
                + commit.refs.iter().map(|r| r.len() + 24).sum::<usize>()
                + 3 * 24
        })
        .sum();
    println!(
        "history heap approx: {:.1} MiB",
        strings as f64 / (1024.0 * 1024.0)
    );

    if mode == "history" {
        std::thread::sleep(std::time::Duration::from_millis(50));
        return;
    }
    let layout = layout_graph(history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let mut vec_bytes = 0usize;
    let mut vec_count = 0usize;
    for row in &layout.rows {
        for lane_vec in [&row.incoming_lanes, &row.outgoing_lanes] {
            if lane_vec.spilled() {
                vec_bytes +=
                    lane_vec.capacity() * std::mem::size_of::<githunk_review_model::LaneIndex>();
                vec_count += 1;
            }
        }
    }
    println!("lanes: {}", layout.lane_count);
    println!(
        "layout lane heap: {:.1} MiB across {vec_count} allocations (checkpoints {:.2} MiB)",
        vec_bytes as f64 / (1024.0 * 1024.0),
        layout.checkpoint_heap_bytes() as f64 / (1024.0 * 1024.0)
    );
    println!(
        "layout rows: {:.1} MiB",
        (layout.rows.len() * std::mem::size_of::<GraphRow>()) as f64 / (1024.0 * 1024.0)
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
}
