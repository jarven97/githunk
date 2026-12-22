mod highlight;
mod line_render;
mod state;
mod view;

#[cfg(test)]
mod tests;

pub use highlight::clear_native_diff_highlight_cache;
pub use line_render::{
    ExpandContextCallback, FileViewedCallback, GutterAddCommentCallback, HunkActionRenderFn,
    LineClickCallback, LineHoverCallback, SplitRatioChangeCallback, TextHoverCallback,
};
pub use state::{CustomSyntaxHighlighterFn, NativeDiffEvent, NativeDiffState};
pub use view::NativeDiff;
