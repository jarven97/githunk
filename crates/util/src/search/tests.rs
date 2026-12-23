use super::*;

#[test]
fn fuzzy_matches_enforces_vscode_word_boundaries() {
    assert!(!fuzzy_matches("main", ""));
    assert!(!fuzzy_matches("main", "   "));
    assert!(fuzzy_matches(
        "sprint1-dev-featWorkspaceSettings",
        "featsettings"
    ));
    assert!(fuzzy_matches(
        "sprint1-dev-featWorkspaceSettings",
        "dev ws settings"
    ));
    assert!(fuzzy_matches("v1.0.0", "v100"));
    assert!(fuzzy_matches("tab_bar_cache", "tbc"));
    assert!(fuzzy_matches("tab_bar_cache", "bar"));
    assert!(fuzzy_matches("for-feat-edit", "featedit"));
    assert!(fuzzy_matches("HTTPServer", "hs"));
    assert!(!fuzzy_matches("feature/login", "z"));
    assert!(!fuzzy_matches("Fix graph", "graph fix z"));

    // Scattered mid-word hex strings must never trigger false-positive matches.
    assert!(!fuzzy_matches("update head before render", "deadbee"));
    assert!(!fuzzy_matches(
        "Merge branch 'release-v1-preview'",
        "a3f9b2c"
    ));
    assert!(!fuzzy_matches(
        "Merge branch 'release-v2-fix-graph-cache-dev'",
        "a1b2c3d"
    ));
    assert!(!fuzzy_matches("tab_bar_cache", "abc"));

    for (text, query) in [
        ("tab_bar_cache", "tbc"),
        ("tab_bar_cache", "abc"),
        ("for-feat-edit", "featedit"),
        ("update head before render", "deadbee"),
        ("Merge branch 'release-v1-preview'", "a3f9b2c"),
        ("v1.0.0", "v100"),
        ("HTTPServer", "hs"),
    ] {
        let parsed = ParsedFuzzyQuery::new(query).unwrap();
        let direct = fuzzy_matches(text, query);
        assert_eq!(parsed.matches(text), direct);
        assert_eq!(fuzzy_match_ranges(text, query).is_some(), direct);
    }
}

#[test]
fn substring_query_and_ranges_match_contiguously_only() {
    let fgs = ParsedSubstringQuery::new("fgs").unwrap();
    assert!(!fgs.matches("Fix graph scrolling"));
    assert!(substring_match_ranges("Fix graph scrolling", "fgs").is_none());

    let multi = ParsedSubstringQuery::new("fix scroll").unwrap();
    assert!(multi.matches("Fix graph scrolling"));
    assert!(!multi.matches("Fix graph"));

    let cjk = ParsedSubstringQuery::new("图谱 滚动").unwrap();
    assert!(cjk.matches("feat: 修复图谱滚动条"));
    assert!(!cjk.matches("feat: 修复滚动条"));
    let expected = 12..24;
    assert_eq!(
        substring_match_ranges("feat: 修复图谱滚动条", "图谱 滚动"),
        Some(vec![expected])
    );
}

#[test]
fn fuzzy_match_ranges_prefers_contiguous_and_word_boundaries() {
    assert_eq!(
        fuzzy_match_ranges("fix: hotfix", "fix"),
        Some(vec![0..3, 8..11])
    );

    let text = "sprint1-dev-featWorkspaceSettings";
    let ranges = fuzzy_match_ranges(text, "featsettings").expect("matches featsettings");
    let matched: String = ranges.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(matched, "featSettings");
    assert!(ranges.iter().all(|r| {
        text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start < r.end
    }));

    let spaced = fuzzy_match_ranges(text, "dev settings").expect("matches space-separated tokens");
    let slices: Vec<&str> = spaced.iter().map(|r| &text[r.clone()]).collect();
    assert_eq!(slices, vec!["dev", "Settings"]);
}

#[test]
fn fuzzy_match_ranges_respects_cjk_utf8_boundaries() {
    let text = "feat: 修复图谱滚动条";
    assert!(fuzzy_matches(text, "修滚"));
    let ranges = fuzzy_match_ranges(text, "修滚").expect("matches CJK subsequence");
    assert_eq!(
        ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
        vec!["修", "滚"]
    );
    assert!(ranges.iter().all(|r| {
        text.is_char_boundary(r.start) && text.is_char_boundary(r.end) && r.start < r.end
    }));
}

#[test]
fn compiled_search_query_supports_case_and_whole_word() {
    let cs = CompiledSearchQuery::compile(
        "Fix",
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            regex: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(cs.matches("Fix bug"));
    assert!(!cs.matches("fix bug"));
    assert_eq!(cs.find_ranges("Fix and fix and Fix"), vec![0..3, 16..19]);

    let ww = CompiledSearchQuery::compile(
        "fix",
        SearchOptions {
            case_sensitive: false,
            whole_word: true,
            regex: false,
        },
    )
    .unwrap()
    .unwrap();
    assert!(ww.matches("Fix: hotfix"));
    assert!(!ww.matches("prefix suffix"));
    assert_eq!(ww.find_ranges("Fix: hotfix"), vec![0..3]);

    let expected_range = 0..3;
    assert_eq!(
        search_match_ranges(
            "Fix hotfix",
            "fix",
            SearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        ),
        Some(vec![expected_range])
    );
}

#[test]
fn compiled_search_query_supports_regex_and_errors() {
    let re = CompiledSearchQuery::compile(
        r"feat|fix",
        SearchOptions {
            case_sensitive: true,
            whole_word: false,
            regex: true,
        },
    )
    .unwrap()
    .unwrap();
    assert!(re.matches("feat: new"));
    assert!(!re.matches("FEAT: new"));
    assert_eq!(re.find_ranges("feat and fix"), vec![0..4, 9..12]);

    let re_ww = CompiledSearchQuery::compile(
        r"v\d+",
        SearchOptions {
            case_sensitive: false,
            whole_word: true,
            regex: true,
        },
    )
    .unwrap()
    .unwrap();
    assert!(re_ww.matches("release v2 ready"));
    assert!(!re_ww.matches("release dev2 ready"));

    let invalid = CompiledSearchQuery::compile(
        "[unclosed",
        SearchOptions {
            case_sensitive: false,
            whole_word: false,
            regex: true,
        },
    );
    assert!(invalid.is_err());
    assert_eq!(
        search_match_ranges(
            "Fix hotfix",
            "[bad",
            SearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        ),
        None
    );
}

#[test]
fn compiled_line_query_handles_case_word_unicode_and_whitespace() {
    assert!(
        CompiledLineQuery::compile("", SearchOptions::default())
            .unwrap()
            .is_none()
    );

    let ws = CompiledLineQuery::compile("  foo bar", SearchOptions::default())
        .unwrap()
        .unwrap();
    assert!(ws.matches("let x =   foo bar;"));
    assert!(!ws.matches("let x = foo bar;"));

    let ww_ascii = CompiledLineQuery::compile(
        "foo",
        SearchOptions {
            case_sensitive: false,
            whole_word: true,
            regex: false,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(ww_ascii.find_spans("foo_bar FOO foo"), vec![8..11, 12..15]);

    // Overlapping whole-word check when first match fails boundary test.
    let ww_overlap = CompiledLineQuery::compile(
        "aa",
        SearchOptions {
            case_sensitive: true,
            whole_word: true,
            regex: false,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(ww_overlap.find_spans("aaa aa"), vec![4..6]);

    // Mixed ASCII query against Unicode haystack.
    let mixed = CompiledLineQuery::compile("foo", SearchOptions::default())
        .unwrap()
        .unwrap();
    assert!(mixed.matches("// 中文测试 FOO"));
    assert_eq!(mixed.find_spans("// 中文测试 foo 与 FOO").len(), 2);

    // Unicode query against Unicode haystack.
    let uni = CompiledLineQuery::compile("é", SearchOptions::default())
        .unwrap()
        .unwrap();
    assert!(uni.matches("CAFÉ"));
    assert_eq!(uni.find_spans("CAFÉ"), vec![3..5]);

    assert_eq!(
        find_case_insensitive_substring("Hello 中文 FOO", "foo"),
        Some(13..16)
    );
    assert_eq!(find_case_insensitive_substring("CAFÉ", "é"), Some(3..5));
    assert_eq!(
        merge_ranges(vec![4..6, 0..0, 1..4, 8..10]),
        vec![1..6, 8..10]
    );
    assert!(is_word_char('_'));
    assert!(!is_word_char('-'));
    assert!(has_word_boundaries("a foo b", 2, 5));
    assert!(!has_word_boundaries("a_foo b", 2, 5));
}

#[test]
fn compiled_line_query_supports_regex_and_errors() {
    let re = CompiledLineQuery::compile(
        r"new_\w+",
        SearchOptions {
            case_sensitive: false,
            whole_word: false,
            regex: true,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(re.find_spans("let x = new_value;"), vec![8..17]);
    assert!(
        CompiledLineQuery::compile(
            "[bad",
            SearchOptions {
                case_sensitive: false,
                whole_word: false,
                regex: true,
            },
        )
        .is_err()
    );
}
