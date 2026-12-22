use super::actions::state_badge_colors;
use super::avatar::{AvatarCache, AvatarEntry, detect_image_format, forge_user_profile_url};
use super::{BoundedSidebarCache, SidebarListCacheEntry};
use githunk_plugin_forge_api::{ForgeItemState, ForgeRepoRef, ForgeStateFilter};
use gpui_kit::{Image, ImageFormat};
use std::sync::Arc;

fn entry(items: Vec<u32>) -> SidebarListCacheEntry<u32> {
    SidebarListCacheEntry {
        items,
        page: 1,
        has_more: false,
    }
}

#[test]
fn lru_evicts_oldest_and_promotes_on_get() {
    let mut cache = BoundedSidebarCache::new(2);
    let k1 = ("repo-a".to_owned(), None, ForgeStateFilter::Open);
    let k2 = ("repo-b".to_owned(), None, ForgeStateFilter::Open);
    let k3 = ("repo-c".to_owned(), None, ForgeStateFilter::Open);
    cache.insert(k1.clone(), entry(vec![1]));
    cache.insert(k2.clone(), entry(vec![2]));
    assert_eq!(cache.get(&k1).map(|e| e.items), Some(vec![1]));
    cache.insert(k3.clone(), entry(vec![3]));
    assert!(cache.get(&k2).is_none());
    assert_eq!(cache.get(&k1).map(|e| e.items), Some(vec![1]));
    assert_eq!(cache.get(&k3).map(|e| e.items), Some(vec![3]));
    cache.clear();
    assert!(cache.get(&k1).is_none());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn loads_pr_template_from_worktree_when_present() {
    let dir = std::env::temp_dir().join(format!("githunk-pr-tpl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let github_dir = dir.join(".github");
    std::fs::create_dir_all(&github_dir).expect("create .github");
    assert!(super::load_pr_template_from_worktree(&dir).is_none());

    std::fs::write(
        github_dir.join("pull_request_template.md"),
        "## Summary\n- [ ] Tested\n",
    )
    .expect("write template");
    assert_eq!(
        super::load_pr_template_from_worktree(&dir).as_deref(),
        Some("## Summary\n- [ ] Tested\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn matches_pr_search_filters_by_number_title_author_branches_and_labels() {
    use githunk_plugin_forge_api::{
        CiState, ForgeItemState, ForgeLabel, ForgeUser, PullRequestSummary,
    };

    let pr = PullRequestSummary {
        number: 142,
        title: "Add Forge Sidebar Search".to_owned(),
        state: ForgeItemState::Open,
        is_draft: false,
        author: ForgeUser {
            login: "jarven97".to_owned(),
            display_name: None,
            avatar_url: None,
        },
        source_branch: "feat/forge-search".to_owned(),
        target_branch: "main".to_owned(),
        url: String::new(),
        labels: vec![ForgeLabel {
            name: "enhancement".to_owned(),
            color: None,
        }],
        ci_state: CiState::Success,
        comments_count: 2,
        created_at: String::new(),
        updated_at: String::new(),
    };

    assert!(super::matches_pr_search(&pr, ""));
    assert!(super::matches_pr_search(&pr, "   "));
    assert!(super::matches_pr_search(&pr, "#142"));
    assert!(super::matches_pr_search(&pr, "142"));
    assert!(super::matches_pr_search(&pr, "sidebar search"));
    assert!(super::matches_pr_search(&pr, "@jarven97 feat/forge"));
    assert!(super::matches_pr_search(&pr, "MAIN enhancement"));
    assert!(!super::matches_pr_search(&pr, "#143"));
    assert!(!super::matches_pr_search(&pr, "sidebar missing-token"));
}

#[test]
fn matches_issue_search_filters_by_number_title_author_labels_and_assignees() {
    use githunk_plugin_forge_api::{ForgeItemState, ForgeLabel, ForgeUser, IssueSummary};

    let issue = IssueSummary {
        number: 88,
        title: "Ctrl+Shift+F selection race".to_owned(),
        state: ForgeItemState::Open,
        author: ForgeUser {
            login: "alice".to_owned(),
            display_name: None,
            avatar_url: None,
        },
        labels: vec![ForgeLabel {
            name: "bug".to_owned(),
            color: None,
        }],
        assignees: vec![ForgeUser {
            login: "bob".to_owned(),
            display_name: None,
            avatar_url: None,
        }],
        url: String::new(),
        comments_count: 1,
        created_at: String::new(),
        updated_at: String::new(),
    };

    assert!(super::matches_issue_search(&issue, ""));
    assert!(super::matches_issue_search(&issue, "#88"));
    assert!(super::matches_issue_search(&issue, "ctrl+shift+f BUG"));
    assert!(super::matches_issue_search(&issue, "@alice bob"));
    assert!(!super::matches_issue_search(&issue, "bug @charlie"));
}

#[test]
fn forge_user_profile_url_builds_and_sanitizes_host_and_login() {
    let github = ForgeRepoRef {
        provider_id: "github".to_owned(),
        host: "github.com".to_owned(),
        namespace: "jarven97".to_owned(),
        name: "githunk".to_owned(),
    };
    let expected = |host: &str, path: &str| format!("https://{host}/{path}");
    assert_eq!(
        forge_user_profile_url(&github, "jarven97"),
        Some(expected("github.com", "jarven97"))
    );
    assert_eq!(
        forge_user_profile_url(&github, " @octo-cat "),
        Some(expected("github.com", "octo-cat"))
    );
    assert_eq!(
        forge_user_profile_url(&github, "dependabot[bot]"),
        Some(expected("github.com", "dependabot%5Bbot%5D"))
    );
    assert!(forge_user_profile_url(&github, "   ").is_none());
    assert!(forge_user_profile_url(&github, "@@@").is_none());

    let self_hosted = ForgeRepoRef {
        provider_id: "gitlab".to_owned(),
        host: format!("{}/", expected("git.local", ""))
            .trim_end_matches('/')
            .to_owned(),
        namespace: "team".to_owned(),
        name: "app".to_owned(),
    };
    assert_eq!(
        forge_user_profile_url(&self_hosted, "alice.smith"),
        Some(expected("git.local", "alice.smith"))
    );
}

#[test]
fn detect_image_format_recognizes_common_avatar_formats() {
    assert_eq!(
        detect_image_format(b"\x89PNG\r\n\x1a\nrest"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        detect_image_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(detect_image_format(b"GIF89a..."), Some(ImageFormat::Gif));
    assert_eq!(
        detect_image_format(b"RIFF\x24\x00\x00\x00WEBPextra"),
        Some(ImageFormat::Webp)
    );
    assert_eq!(detect_image_format(b"<html>not an image</html>"), None);
    assert_eq!(detect_image_format(b""), None);
}

#[test]
fn avatar_cache_deduplicates_in_flight_evicts_lru_and_caches_failures() {
    let mut cache = AvatarCache::new(2);
    let url_a = "avatar-key-a";
    let url_b = "avatar-key-b";
    let url_c = "avatar-key-c";

    assert!(cache.start_fetch(url_a));
    assert!(
        !cache.start_fetch(url_a),
        "in-flight URL should deduplicate"
    );

    let img_a = Arc::new(Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]));
    cache.finish_fetch(url_a.to_owned(), AvatarEntry::Loaded(img_a));
    assert!(matches!(cache.get(url_a), Some(AvatarEntry::Loaded(_))));
    assert!(
        !cache.start_fetch(url_a),
        "cached URL should not trigger a second fetch"
    );

    assert!(cache.start_fetch(url_b));
    cache.finish_fetch(url_b.to_owned(), AvatarEntry::Failed);
    assert!(matches!(cache.get(url_b), Some(AvatarEntry::Failed)));
    assert!(
        !cache.start_fetch(url_b),
        "failed URL should be negatively cached"
    );

    // Promote url_a so url_b is evicted when url_c is inserted.
    assert!(cache.get(url_a).is_some());
    assert!(cache.start_fetch(url_c));
    cache.finish_fetch(url_c.to_owned(), AvatarEntry::Failed);
    assert!(cache.get(url_b).is_none());
    assert!(cache.get(url_a).is_some());
    assert!(cache.get(url_c).is_some());
}

#[test]
fn merged_state_badge_uses_distinct_magenta_color_instead_of_accent() {
    let colors = gpui_kit::component::ThemeColor::dark();
    let (_bg, fg, _border) = state_badge_colors(ForgeItemState::Merged, false, &colors);
    assert_eq!(fg, colors.magenta);
    assert_ne!(fg, colors.accent);

    let (_open_bg, open_fg, _) = state_badge_colors(ForgeItemState::Open, false, &colors);
    assert_eq!(open_fg, colors.success);

    let (_closed_bg, closed_fg, _) = state_badge_colors(ForgeItemState::Closed, false, &colors);
    assert_eq!(closed_fg, colors.danger);

    let (_draft_bg, draft_fg, _) = state_badge_colors(ForgeItemState::Open, true, &colors);
    assert_eq!(draft_fg, colors.muted_foreground);
}

#[test]
fn parse_forge_query_extracts_state_draft_author_label_branch_and_free_tokens() {
    use super::ForgeSidebarMode;
    use super::search_query::{ForgeStateQualifier, parse_forge_query};

    let pr_q = parse_forge_query(
        ForgeSidebarMode::PullRequests,
        "state:merged is:draft author:@Jarven97 label:bug branch:main #42 fix",
    );
    assert_eq!(pr_q.remote_filter, ForgeStateFilter::Closed);
    assert_eq!(pr_q.state_exact, Some(ForgeStateQualifier::Merged));
    assert!(pr_q.draft_only);
    assert_eq!(pr_q.authors, vec!["jarven97"]);
    assert_eq!(pr_q.labels, vec!["bug"]);
    assert_eq!(pr_q.branches, vec!["main"]);
    assert_eq!(pr_q.free_tokens, vec!["#42", "fix"]);
    assert!(pr_q.has_local_filters());

    let open_only = parse_forge_query(ForgeSidebarMode::PullRequests, "state:open ");
    assert_eq!(open_only.remote_filter, ForgeStateFilter::Open);
    assert_eq!(open_only.state_exact, Some(ForgeStateQualifier::Open));
    assert!(!open_only.has_local_filters());

    let empty = parse_forge_query(ForgeSidebarMode::Issues, "   ");
    assert_eq!(empty.remote_filter, ForgeStateFilter::All);
    assert_eq!(empty.state_exact, None);
    assert!(!empty.has_local_filters());

    // Issues mode treats PR-only qualifiers as plain free text.
    let issue_q = parse_forge_query(
        ForgeSidebarMode::Issues,
        "is:closed state:merged is:draft branch:main author:@alice",
    );
    assert_eq!(issue_q.remote_filter, ForgeStateFilter::Closed);
    assert_eq!(issue_q.state_exact, Some(ForgeStateQualifier::Closed));
    assert!(!issue_q.draft_only);
    assert_eq!(issue_q.authors, vec!["alice"]);
    assert!(issue_q.branches.is_empty());
    assert_eq!(
        issue_q.free_tokens,
        vec!["state:merged", "is:draft", "branch:main"]
    );
}

#[test]
fn build_search_input_content_respects_cursor_and_cycles_tokens_by_mode() {
    use super::ForgeSidebarMode;
    use super::search_query::{build_search_input_content, next_cycled_token};

    let text = "state:open author:@alice";
    // Cursor inside `author:@alice` keeps only `state:open` tokenized.
    let editing = build_search_input_content(ForgeSidebarMode::PullRequests, text, Some(20));
    assert_eq!(editing.tokens().len(), 1);
    assert_eq!(editing.tokens()[0].token().id().as_ref(), "state:open");

    // Committing (cursor = None) tokenizes both qualifiers.
    let committed = build_search_input_content(ForgeSidebarMode::PullRequests, text, None);
    assert_eq!(committed.tokens().len(), 2);
    assert_eq!(committed.tokens()[1].token().id().as_ref(), "author:alice");

    // PR cycles open -> closed -> merged -> None (All).
    assert_eq!(
        next_cycled_token(ForgeSidebarMode::PullRequests, "state:open"),
        Some("state:closed")
    );
    assert_eq!(
        next_cycled_token(ForgeSidebarMode::PullRequests, "state:closed"),
        Some("state:merged")
    );
    assert_eq!(
        next_cycled_token(ForgeSidebarMode::PullRequests, "state:merged"),
        None
    );

    // Issues cycles open -> closed -> None (All).
    assert_eq!(
        next_cycled_token(ForgeSidebarMode::Issues, "state:open"),
        Some("state:closed")
    );
    assert_eq!(
        next_cycled_token(ForgeSidebarMode::Issues, "state:closed"),
        None
    );
}

#[test]
fn matches_pr_query_filters_merged_draft_and_structured_qualifiers() {
    use super::ForgeSidebarMode;
    use super::search_query::{matches_pr_query, parse_forge_query};
    use githunk_plugin_forge_api::{CiState, ForgeLabel, ForgeUser, PullRequestSummary};

    let merged_pr = PullRequestSummary {
        number: 10,
        title: "Implement token search".to_owned(),
        state: ForgeItemState::Merged,
        is_draft: false,
        author: ForgeUser {
            login: "jarven97".to_owned(),
            display_name: None,
            avatar_url: None,
        },
        source_branch: "feat/tokens".to_owned(),
        target_branch: "main".to_owned(),
        url: String::new(),
        labels: vec![ForgeLabel {
            name: "ui".to_owned(),
            color: None,
        }],
        ci_state: CiState::Success,
        comments_count: 0,
        created_at: String::new(),
        updated_at: String::new(),
    };
    let draft_pr = PullRequestSummary {
        number: 11,
        state: ForgeItemState::Open,
        is_draft: true,
        ..merged_pr.clone()
    };

    let q_merged = parse_forge_query(
        ForgeSidebarMode::PullRequests,
        "state:merged author:@jarven97 branch:feat/tokens label:ui",
    );
    assert!(matches_pr_query(&merged_pr, &q_merged));
    assert!(!matches_pr_query(&draft_pr, &q_merged));

    let q_draft = parse_forge_query(ForgeSidebarMode::PullRequests, "state:open is:draft");
    assert!(matches_pr_query(&draft_pr, &q_draft));
    assert!(!matches_pr_query(&merged_pr, &q_draft));
}

#[test]
fn fixed_qualifiers_tokenize_immediately_and_suggestions_match_live_catalog() {
    use super::ForgeSidebarMode;
    use super::search_query::{
        SearchSuggestionCatalog, apply_search_suggestion, build_search_input_content,
        suggest_forge_tokens,
    };

    // Typing `state:closed` without a trailing space tokenizes immediately.
    let typed = build_search_input_content(
        ForgeSidebarMode::PullRequests,
        "state:closed",
        Some("state:closed".len()),
    );
    assert_eq!(typed.tokens().len(), 1);
    assert_eq!(typed.tokens()[0].token().id().as_ref(), "state:closed");

    // Open-ended `author:ja` waits while cursor is still inside the word.
    let typing_author = build_search_input_content(
        ForgeSidebarMode::PullRequests,
        "state:open author:ja",
        Some("state:open author:ja".len()),
    );
    assert_eq!(typing_author.tokens().len(), 1);

    let catalog = SearchSuggestionCatalog {
        authors: vec!["alice".to_owned(), "jarven97".to_owned()],
        labels: vec!["bug".to_owned(), "ui".to_owned()],
        branches: vec!["feat/tokens".to_owned(), "main".to_owned()],
    };

    let state_sugs = suggest_forge_tokens(ForgeSidebarMode::PullRequests, "st", &catalog);
    let state_texts: Vec<&str> = state_sugs.iter().map(|s| s.insert_text.as_str()).collect();
    assert!(state_texts.contains(&"state:open"));
    assert!(state_texts.contains(&"state:closed"));
    assert!(state_texts.contains(&"state:merged"));

    let author_sugs = suggest_forge_tokens(ForgeSidebarMode::PullRequests, "author:ja", &catalog);
    assert_eq!(author_sugs.len(), 1);
    assert_eq!(author_sugs[0].insert_text, "author:@jarven97");

    let at_sugs = suggest_forge_tokens(ForgeSidebarMode::Issues, "@al", &catalog);
    assert_eq!(at_sugs.len(), 1);
    assert_eq!(at_sugs[0].insert_text, "author:@alice");

    let branch_sugs = suggest_forge_tokens(ForgeSidebarMode::PullRequests, "branch:fe", &catalog);
    assert_eq!(branch_sugs.len(), 1);
    assert_eq!(branch_sugs[0].insert_text, "branch:feat/tokens");

    // Picking `state:closed` replaces an earlier `state:open` without duplicating.
    let closed_sug = state_sugs
        .iter()
        .find(|s| s.insert_text == "state:closed")
        .expect("state:closed suggestion");
    let (content, cursor) = apply_search_suggestion(
        ForgeSidebarMode::PullRequests,
        "state:open st",
        "state:open st".len(),
        closed_sug,
    );
    assert_eq!(content.text(), "state:closed ");
    assert_eq!(cursor, "state:closed ".len());
    assert_eq!(content.tokens().len(), 1);
    assert_eq!(content.tokens()[0].token().id().as_ref(), "state:closed");
}
