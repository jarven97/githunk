use githunk_git_core::RepoContextExt;
use std::collections::HashSet;
use std::path::PathBuf;

use githunk_git_core::{
    CommitInfo, CompactSubject, CompactTimestamp, GitCli, RepoContext, load_history,
    load_history_page,
};
use githunk_review_model::{GraphRow, layout_graph};

fn main() {
    let path = PathBuf::from(std::env::args().nth(1).expect("repository path"));
    let mode = std::env::args().nth(2).unwrap_or_else(|| "layout".into());
    let limit = std::env::args()
        .nth(3)
        .and_then(|arg| arg.parse::<usize>().ok());
    let cli = GitCli::default();
    let context = RepoContext::open(&path).unwrap();
    let history = match limit {
        Some(limit) => load_history_page(&context, &cli, limit).unwrap(),
        None => load_history(&context, &cli).unwrap(),
    };

    println!(
        "commits: {} (truncated={})",
        history.commits.len(),
        history.truncated
    );
    println!("size_of CommitInfo: {}", std::mem::size_of::<CommitInfo>());
    println!(
        "size_of CompactSubject: {}",
        std::mem::size_of::<CompactSubject>()
    );
    println!("size_of GraphRow: {}", std::mem::size_of::<GraphRow>());
    let struct_bytes = history.commits.len() * std::mem::size_of::<CommitInfo>();
    let mut seen_arenas: HashSet<*const String> = HashSet::new();
    let mut subject_arena_bytes = 0usize;
    let heap_bytes: usize = history
        .commits
        .iter()
        .map(|commit| {
            let arena_ptr = commit.subject.arena_ptr();
            if seen_arenas.insert(arena_ptr) {
                subject_arena_bytes += commit.subject.arena_capacity();
            }
            let timestamp_heap = match &commit.authored_at {
                CompactTimestamp::Inline { .. } => 0,
                CompactTimestamp::Heap(value) => value.len(),
            };
            let body_heap = if commit.body.is_empty() {
                0
            } else {
                24 + commit.body.len()
            };
            let refs_heap = if commit.refs.is_empty() {
                0
            } else {
                24 + commit.refs.iter().map(|r| r.len() + 24).sum::<usize>()
            };
            timestamp_heap + body_heap + refs_heap
        })
        .sum();
    let oid_index_bytes = history.commits.len() * std::mem::size_of::<u32>();
    println!(
        "commit vec: {:.1} MiB, subject arenas: {} ({:.2} MiB), other variable heap approx: {:.1} MiB, oid_index: {:.2} MiB",
        struct_bytes as f64 / (1024.0 * 1024.0),
        seen_arenas.len(),
        subject_arena_bytes as f64 / (1024.0 * 1024.0),
        heap_bytes as f64 / (1024.0 * 1024.0),
        oid_index_bytes as f64 / (1024.0 * 1024.0),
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
