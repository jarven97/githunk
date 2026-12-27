use super::*;
use githunk_backend::{ActivityRepoEntry, ActivityRepoStatus};
use githunk_core::RepoContext;

#[test]
fn ascii_and_unicode_case_insensitive_search() {
    assert!(contains_case_insensitive("GitHunk", ""));
    assert!(contains_case_insensitive("GitHunk", "hunk"));
    assert!(contains_case_insensitive("Alice@Example.COM", "example"));
    assert!(!contains_case_insensitive("GitHunk", "snapit"));
    assert!(!contains_case_insensitive("hi", "hello"));
    assert!(contains_case_insensitive("张三-Dev", "张三"));
    assert!(contains_case_insensitive("Über", "über"));
}

#[test]
fn filter_repo_rows_filters_and_preserves_counts_and_selection() {
    let ready_dir = PathBuf::from("/tmp/githunk/.git");
    let missing_dir = PathBuf::from("/tmp/snapit");
    let repos = vec![
        ActivityRepoEntry {
            input_path: PathBuf::from("/tmp/githunk"),
            status: ActivityRepoStatus::Ready {
                context: RepoContext {
                    work_dir: PathBuf::from("/tmp/githunk"),
                    git_dir: ready_dir.clone(),
                    common_dir: ready_dir.clone(),
                    parent_stack: Vec::new(),
                },
                display_name: "GitHunk".to_owned(),
                local_branches: Vec::new(),
            },
        },
        ActivityRepoEntry {
            input_path: missing_dir.clone(),
            status: ActivityRepoStatus::Missing,
        },
        ActivityRepoEntry {
            input_path: PathBuf::from("/tmp/invalid-repo"),
            status: ActivityRepoStatus::Invalid("not a git repo".to_owned()),
        },
    ];
    let mut counts = HashMap::new();
    counts.insert(ready_dir.clone(), 42);
    let selected = Some(HashSet::from([ready_dir.clone()]));

    let all = filter_repo_rows(&repos, &counts, &selected, "", SearchOptions::default());
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "GitHunk");
    assert!(all[0].checked);
    assert_eq!(all[0].commit_count, 42);

    let filtered = filter_repo_rows(&repos, &counts, &selected, "hunk", SearchOptions::default());
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].name, "GitHunk");

    let case_miss = filter_repo_rows(
        &repos,
        &counts,
        &selected,
        "hunk",
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            regex: false,
        },
    );
    assert!(case_miss.is_empty());

    let regex_hit = filter_repo_rows(
        &repos,
        &counts,
        &selected,
        "^Git.*$",
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            regex: true,
        },
    );
    assert_eq!(regex_hit.len(), 1);
    assert_eq!(regex_hit[0].name, "GitHunk");
}

#[test]
fn filter_author_rows_matches_name_and_email_for_virtual_list() {
    let authors = vec![
        CanonicalAuthorInfo {
            canonical_id: "alice".to_owned(),
            display_name: "Alice".to_owned(),
            emails: vec!["alice@example.com".to_owned()],
            is_me: true,
            alias_group_id: None,
            commit_count: 15,
        },
        CanonicalAuthorInfo {
            canonical_id: "bob".to_owned(),
            display_name: "Bob".to_owned(),
            emails: vec!["bob@corp.dev".to_owned()],
            is_me: false,
            alias_group_id: None,
            commit_count: 7,
        },
    ];
    let selected = HashSet::from(["bob".to_owned()]);

    let by_email = filter_author_rows(&authors, &selected, "corp.dev", SearchOptions::default());
    assert_eq!(by_email.len(), 1);
    assert_eq!(by_email[0].canonical_id, "bob");
    assert!(by_email[0].checked);
    assert_eq!(by_email[0].subtitle, "bob@corp.dev");

    let whole_word = filter_author_rows(
        &authors,
        &selected,
        "Ali",
        SearchOptions {
            case_sensitive: false,
            whole_word: true,
            regex: false,
        },
    );
    assert!(whole_word.is_empty());

    let all = filter_author_rows(&authors, &selected, "", SearchOptions::default());
    assert_eq!(all.len(), 2);
    assert!(all[0].is_me);
    assert!(!all[0].checked);
    assert_eq!(all[0].commit_count, 15);
}
