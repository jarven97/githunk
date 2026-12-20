use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub enum DiffRow {
    FileHeader {
        path: PathBuf,
        added: u32,
        removed: u32,
        is_viewed: bool,
    },
    HunkHeader {
        hunk_idx: usize,
        header_text: String,
        can_stage: bool,
    },
    CodeLine {
        old_line: Option<u32>,
        new_line: Option<u32>,
        kind: LineKind,
        content: Arc<str>,
        word_highlights: SmallVec<[Range<usize>; 4]>,
    },
    CollapsedContext {
        hidden_lines: u32,
        expand_range: Range<usize>,
    },
    SubmoduleSummary {
        path: PathBuf,
        old_oid: [u8; 20],
        new_oid: [u8; 20],
        commits: Vec<String>,
    },
    LargeFileNotice {
        size_bytes: u64,
        is_binary: bool,
    },
}
