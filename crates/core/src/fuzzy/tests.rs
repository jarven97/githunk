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
fn oid_prefix_match_range_clamps_to_short_oid_and_validates_hex() {
    let mut oid = [0u8; 20];
    oid[0] = 0xab;
    oid[1] = 0xcd;
    oid[2] = 0xef;
    oid[3] = 0x01;
    oid[4] = 0x23;
    assert_eq!(oid_prefix_match_range(&oid, 7, "ABC"), Some(0..3));
    assert_eq!(oid_prefix_match_range(&oid, 7, "abcdef0123"), Some(0..7));
    assert_eq!(oid_prefix_match_range(&oid, 7, "bcdef"), None);
    assert_eq!(oid_prefix_match_range(&oid, 7, "abg"), None);
}

#[test]
fn compiled_search_query_supports_case_whole_word_regex_and_errors() {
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
