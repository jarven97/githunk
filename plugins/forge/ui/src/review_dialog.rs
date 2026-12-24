use githunk_plugin_forge_api::ReviewDecision;
use rust_i18n::t;

pub(crate) fn decision_label(decision: ReviewDecision) -> String {
    match decision {
        ReviewDecision::Comment => t!("forge.review.decision.comment").to_string(),
        ReviewDecision::Approve => t!("forge.review.decision.approve").to_string(),
        ReviewDecision::RequestChanges => t!("forge.review.decision.request_changes").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_label_follows_locale() {
        let _guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        assert_eq!(decision_label(ReviewDecision::Comment), "Comment");
        assert_eq!(decision_label(ReviewDecision::Approve), "Approve");
        assert_eq!(
            decision_label(ReviewDecision::RequestChanges),
            "Request Changes"
        );

        rust_i18n::set_locale("zh-CN");
        assert_eq!(decision_label(ReviewDecision::Comment), "评论");
        assert_eq!(decision_label(ReviewDecision::Approve), "批准");
        assert_eq!(decision_label(ReviewDecision::RequestChanges), "请求修改");
    }
}
