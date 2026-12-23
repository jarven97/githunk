//! Re-exported pure search helpers from `githunk-util` for file tree filtering.

pub use githunk_util::search::{
    CompiledLineQuery as CompiledFileTreeQuery, SearchOptions as FileTreeSearchOptions,
    contains_ascii_case_insensitive,
};
