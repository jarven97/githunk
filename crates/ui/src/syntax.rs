//! Syntax highlighting helpers delegating to `githunk-diff`'s unified
//! `syntect` + `two-face` backend (identical on Desktop and WASM).

pub use githunk_diff::{SyntaxHighlighter, highlight_source};
