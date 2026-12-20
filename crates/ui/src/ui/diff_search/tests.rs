use super::*;

const SAMPLE_PATCH: &str = concat!(
    "diff --git a/src/lib.rs b/src/lib.rs\n",
    "--- a/src/lib.rs\n",
    "+++ b/src/lib.rs\n",
    "@@ -1,4 +1,4 @@\n",
    " fn foo() { let foo_bar = 1; }\n",
    "-let Foo = old_value;\n",
    "+let Foo = new_value;\n",
    " // 中文测试 foo 与 FOO\n",
    " return foo;\n",
);

const ADDED_FILE_PATCH: &str = concat!(
    "diff --git a/src/new.rs b/src/new.rs\n",
    "new file mode 100644\n",
    "--- /dev/null\n",
    "+++ b/src/new.rs\n",
    "@@ -0,0 +1,2 @@\n",
    "+fn created() {}\n",
    "+fn helper() {}\n",
);

const DELETED_FILE_PATCH: &str = concat!(
    "diff --git a/src/old.rs b/src/old.rs\n",
    "deleted file mode 100644\n",
    "--- a/src/old.rs\n",
    "+++ /dev/null\n",
    "@@ -1,2 +0,0 @@\n",
    "-fn removed() {}\n",
    "-fn legacy() {}\n",
);

fn sample_files() -> (Vec<DiffFile>, SideLinesCache) {
    let files = DiffFile::parse(SAMPLE_PATCH).expect("valid patch");
    let cache = SideLinesCache::from_patch(SAMPLE_PATCH, &files);
    (files, cache)
}

#[test]
fn search_supports_case_whole_word_regex_and_split_side_isolation() {
    let (files, cache) = sample_files();

    let (all_ci, err) = find_matches(&files, &cache, "foo", DiffSearchOptions::default(), None);
    assert!(err.is_none());
    assert_eq!(all_ci.len(), 7);

    let (left_only, _) = find_matches(
        &files,
        &cache,
        "foo",
        DiffSearchOptions::default(),
        Some(DiffSide::Original),
    );
    assert_eq!(left_only.len(), 6);
    assert!(
        left_only
            .iter()
            .all(|m| m.position.side() == DiffSide::Original)
    );

    let (left_old, _) = find_matches(
        &files,
        &cache,
        "old_value",
        DiffSearchOptions::default(),
        Some(DiffSide::Original),
    );
    let (right_old, _) = find_matches(
        &files,
        &cache,
        "old_value",
        DiffSearchOptions::default(),
        Some(DiffSide::Modified),
    );
    assert_eq!(left_old.len(), 1);
    assert!(right_old.is_empty());

    let (all_cs, _) = find_matches(
        &files,
        &cache,
        "foo",
        DiffSearchOptions {
            case_sensitive: true,
            whole_word: false,
            regex: false,
        },
        None,
    );
    assert_eq!(all_cs.len(), 4);

    let (whole, _) = find_matches(
        &files,
        &cache,
        "foo",
        DiffSearchOptions {
            case_sensitive: false,
            whole_word: true,
            regex: false,
        },
        None,
    );
    assert_eq!(whole.len(), 6);

    let (re_matches, err) = find_matches(
        &files,
        &cache,
        "(old|new)_value",
        DiffSearchOptions {
            case_sensitive: false,
            whole_word: false,
            regex: true,
        },
        None,
    );
    assert!(err.is_none());
    assert_eq!(re_matches.len(), 2);

    let (bad, err) = find_matches(
        &files,
        &cache,
        "[unclosed",
        DiffSearchOptions {
            case_sensitive: false,
            whole_word: false,
            regex: true,
        },
        None,
    );
    assert!(bad.is_empty());
    assert!(err.is_some());
}

#[test]
fn split_mode_supports_simultaneous_left_and_right_searches() {
    let (files, _) = sample_files();
    let mut state = DiffSearchState::default();
    let fp = files_fingerprint(&files);
    state.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

    state.left.open = true;
    state.left.query = "old_value".to_owned();
    state.recompute_search_side(DiffSide::Original, DiffMode::Split, &files);

    state.right.open = true;
    state.right.query = "new_value".to_owned();
    state.recompute_search_side(DiffSide::Modified, DiffMode::Split, &files);

    assert!(state.left.open && state.right.open);
    assert_eq!(state.left.matches.len(), 1);
    assert_eq!(state.left.matches[0].position.side(), DiffSide::Original);
    assert_eq!(state.right.matches.len(), 1);
    assert_eq!(state.right.matches[0].position.side(), DiffSide::Modified);

    let (spans, _) = state.build_highlights(ThemeColor::default());
    assert_eq!(spans.len(), 2);
    assert!(
        spans
            .iter()
            .any(|s| s.position().side() == DiffSide::Original)
    );
    assert!(
        spans
            .iter()
            .any(|s| s.position().side() == DiffSide::Modified)
    );
}

#[test]
fn added_and_deleted_files_only_allow_non_empty_side_search() {
    let added_files = DiffFile::parse(ADDED_FILE_PATCH).expect("valid added patch");
    let mut state = DiffSearchState::default();
    state.left.open = true;
    state.sync_for_files(
        files_fingerprint(&added_files),
        DiffMode::Split,
        Some(ADDED_FILE_PATCH),
        &added_files,
    );
    assert_eq!(state.available_sides(), (false, true));
    assert!(
        !state.left.open,
        "empty left side should auto-close on added file"
    );
    assert_eq!(
        state.resolve_target_side(DiffSide::Original, DiffMode::Split),
        DiffSide::Modified
    );

    let deleted_files = DiffFile::parse(DELETED_FILE_PATCH).expect("valid deleted patch");
    state.right.open = true;
    state.sync_for_files(
        files_fingerprint(&deleted_files),
        DiffMode::Split,
        Some(DELETED_FILE_PATCH),
        &deleted_files,
    );
    assert_eq!(state.available_sides(), (true, false));
    assert!(
        !state.right.open,
        "empty right side should auto-close on deleted file"
    );
    assert_eq!(
        state.resolve_target_side(DiffSide::Modified, DiffMode::Split),
        DiffSide::Original
    );
}

#[test]
fn cmd_d_starts_from_selected_occurrence_stays_on_same_side_and_avoids_unnecessary_scroll() {
    let (files, _) = sample_files();
    let mut state = DiffSearchState::default();
    let fp = files_fingerprint(&files);
    state.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

    let pos_line3 = DiffLinePosition::new("src/lib.rs", DiffSide::Original, 3);
    state.record_pointer_position(pos_line3, 14);
    assert!(state.sync_selection_text("foo", Some(DiffSide::Original), DiffMode::Split, &files));
    assert_eq!(state.selection_side, Some(DiffSide::Original));
    assert_eq!(state.selection_matches.len(), 4);
    assert!(
        state
            .selection_matches
            .iter()
            .all(|m| m.position.side() == DiffSide::Original)
    );

    let (changed, scroll_pos) =
        state.select_next_occurrence("foo", Some(DiffSide::Original), DiffMode::Split, &files);
    assert!(changed);
    assert!(
        scroll_pos.is_none(),
        "nearby occurrence should not force scroll to top"
    );
    assert_eq!(state.multi_selected, vec![2, 3]);

    let (changed, scroll_pos) =
        state.select_next_occurrence("foo", Some(DiffSide::Original), DiffMode::Split, &files);
    assert!(changed);
    assert!(scroll_pos.is_none());
    assert_eq!(state.multi_selected, vec![2, 3, 0]);

    assert!(state.clear_multi_selection());
    assert!(state.multi_selected.is_empty());
}

#[test]
fn unicode_case_insensitive_search_preserves_valid_byte_ranges() {
    let (files, cache) = sample_files();
    let (matches, err) = find_matches(
        &files,
        &cache,
        "中文测试",
        DiffSearchOptions::default(),
        None,
    );
    assert!(err.is_none());
    assert_eq!(matches.len(), 1);
    let line = files[0]
        .source_lines()
        .find(|(pos, _)| *pos == matches[0].position)
        .map(|(_, text)| text.as_str())
        .unwrap();
    assert_eq!(&line[matches[0].span.clone()], "中文测试");
}

#[test]
fn cmd_d_survives_render_sync_with_consistent_fast_fingerprint() {
    let (files, _) = sample_files();
    let fp = files_fingerprint_fast(&files, Some(SAMPLE_PATCH));
    let mut search = DiffSearchState::default();
    search.sync_for_files(fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);

    let (changed, _) =
        search.select_next_occurrence("foo", Some(DiffSide::Modified), DiffMode::Split, &files);
    assert!(changed);
    assert!(!search.multi_selected.is_empty());

    // Subsequent render frame using the exact same `files_fingerprint_fast` must not
    // treat the diff as changed or clear Cmd/Ctrl+D multi-selection state.
    let render_fp = files_fingerprint_fast(&files, Some(SAMPLE_PATCH));
    assert_eq!(fp, render_fp);
    assert!(!search.needs_sync(render_fp, DiffMode::Split, "foo", Some(DiffSide::Modified)));
    search.sync_for_files(render_fp, DiffMode::Split, Some(SAMPLE_PATCH), &files);
    assert_eq!(search.selection_term, "foo");
    assert!(!search.multi_selected.is_empty());
}
