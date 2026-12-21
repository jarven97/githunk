use super::{BoundedSidebarCache, SidebarListCacheEntry};
use githunk_plugin_forge_api::ForgeStateFilter;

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
