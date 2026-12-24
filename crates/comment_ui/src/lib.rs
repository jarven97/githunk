rust_i18n::i18n!("locales", fallback = "en");
pub(crate) use rust_i18n::t;

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub mod autocomplete;
pub mod composer;
#[cfg(all(test, not(target_family = "wasm")))]
mod composer_tests;
pub mod markdown;
pub mod review_panel;

pub use autocomplete::{
    ActiveComposerTrigger, AutocompleteCandidate, CommentComposerAutocomplete, ComposerMentionItem,
    ComposerReferenceItem, ComposerTriggerKind, apply_composer_completion,
    apply_composer_completion_text, detect_active_trigger, filter_autocomplete_candidates,
    insert_trigger_char,
};
pub use composer::{
    CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps, ComposerActionCallback,
    ComposerPreviewTransform, DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS,
    MAX_MANUAL_COMPOSER_ROWS, MarkdownFormatAction, apply_markdown_format, render_comment_composer,
};
pub use markdown::{
    CommentAlertKind, CommentBlock, CommentMarkdownCallbacks, CommentMarkdownLabels,
    CommentMarkdownProps, SuggestionActionCallback, format_suggestion_fence,
    parse_comment_markdown, render_comment_markdown,
};
pub use review_panel::{
    ReviewFinishBodyProps, ReviewPanelHeaderProps, ReviewPanelStatChip, ReviewPanelTabCallback,
    ReviewPanelTabsProps, ReviewPanelToggleCallback, ReviewVerdictOption,
    render_review_finish_body, render_review_panel_body, render_review_panel_header,
};

#[cfg(test)]
mod i18n_tests {
    use super::*;

    #[test]
    fn set_locale_switches_comment_ui_labels() {
        set_locale("zh-CN");
        assert_eq!(CommentComposerLabels::default().write.as_ref(), "撰写");
        assert_eq!(
            CommentMarkdownLabels::default().suggested_change.as_ref(),
            "建议修改"
        );

        set_locale("en");
        assert_eq!(CommentComposerLabels::default().write.as_ref(), "Write");
        assert_eq!(
            CommentMarkdownLabels::default().suggested_change.as_ref(),
            "Suggested change"
        );
    }
}
