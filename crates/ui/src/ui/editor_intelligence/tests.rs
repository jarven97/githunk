use super::*;

#[test]
fn detects_git_conflict_markers_with_appropriate_severity() {
    let content = "let a = 1;\n<<<<<<< HEAD\nlet x = 2;\n=======\nlet x = 3;\n>>>>>>> feature\n";
    let conflict_diags = analyze_editor_diagnostics(content, "rust", true);
    let conflict_errors: Vec<_> = conflict_diags
        .iter()
        .filter(|d| d.source.as_deref() == Some("git-conflict"))
        .collect();
    assert_eq!(conflict_errors.len(), 3);
    assert!(
        conflict_errors
            .iter()
            .all(|d| d.severity == DiagnosticSeverity::Error)
    );
    assert_eq!(conflict_errors[0].range.start.line, 1);
    assert_eq!(conflict_errors[1].range.start.line, 3);
    assert_eq!(conflict_errors[2].range.start.line, 5);

    let preview_diags = analyze_editor_diagnostics(content, "rust", false);
    assert!(
        preview_diags
            .iter()
            .filter(|d| d.source.as_deref() == Some("git-conflict"))
            .all(|d| d.severity == DiagnosticSeverity::Warning)
    );
}

#[test]
fn detects_json_syntax_errors_with_line_and_column() {
    let broken = "{\n  \"name\": \"githunk\",\n  \"count\": [1, 2, ]\n}\n";
    let diags = analyze_editor_diagnostics(broken, "json", false);
    assert!(diags.iter().any(|d| {
        d.source.as_deref() == Some("json")
            && d.severity == DiagnosticSeverity::Error
            && d.range.start.line == 2
    }));

    let valid = "{\n  \"name\": \"githunk\",\n  \"count\": [1, 2]\n}\n";
    let ok_diags = analyze_editor_diagnostics(valid, "json", false);
    assert!(ok_diags.is_empty());
}

#[test]
fn detects_unbalanced_brackets_while_ignoring_strings_comments_and_rust_lifetimes() {
    let valid_rust = r#"
// Unmatched ( in comment should be ignored
/* Also ignored: [ { */
fn parse<'a>(input: &'a str) -> Option<char> {
    let s = "string with unmatched ({[";
    let ch = '(';
    if !s.is_empty() { Some(ch) } else { None }
}
"#;
    let ok_diags = analyze_editor_diagnostics(valid_rust, "rust", false);
    assert!(ok_diags.is_empty(), "unexpected diagnostics: {ok_diags:?}");

    let broken_rust = "fn main() {\n    let x = vec![1, 2;\n}\n";
    let diags = analyze_editor_diagnostics(broken_rust, "rust", false);
    assert!(
        diags
            .iter()
            .any(|d| d.source.as_deref() == Some("syntax")
                && d.severity == DiagnosticSeverity::Error),
        "expected syntax diagnostic, got: {diags:?}"
    );
}

#[test]
fn detects_todo_and_fixme_annotations() {
    let code = "// TODO: optimize hot loop\n// FIXME: handle empty repo\nlet todo_var = 1;\n";
    let diags = analyze_editor_diagnostics(code, "rust", false);
    assert_eq!(diags.len(), 2);
    assert_eq!(diags[0].severity, DiagnosticSeverity::Info);
    assert_eq!(diags[0].range.start.line, 0);
    assert_eq!(diags[1].severity, DiagnosticSeverity::Warning);
    assert_eq!(diags[1].range.start.line, 1);
}

#[test]
fn completions_combine_language_keywords_and_document_symbols() {
    let code =
        "fn compute_total(value: usize) -> usize {\n    let computed_sum = value;\n    comp\n}\n";
    let offset = code.find("comp\n").unwrap() + 4;
    let items = compute_completions(
        code,
        offset,
        "rust",
        CompletionTriggerKind::TRIGGER_CHARACTER,
    );
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert!(labels.contains(&"compute_total"));
    assert!(labels.contains(&"computed_sum"));
    assert!(!labels.contains(&"comp"));

    // Manual Ctrl+Space on empty prefix returns language keywords.
    let empty_items = compute_completions(
        "fn main() {\n    \n}",
        16,
        "rust",
        CompletionTriggerKind::INVOKED,
    );
    assert!(empty_items.iter().any(|i| i.label == "match"));
    assert!(empty_items.iter().any(|i| i.label == "Result"));
}

#[test]
fn hover_provides_keyword_symbol_and_conflict_hints() {
    let code = "fn alpha() {\n    let beta = 1;\n    let gamma = beta + 2;\n}\n";
    let fn_offset = 1;
    let fn_hover = compute_hover(code, fn_offset, "rust").expect("keyword hover");
    let HoverContents::Markup(fn_md) = fn_hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(fn_md.value.contains("Rust keyword"));

    let beta_offset = code.find("beta + 2").unwrap();
    let sym_hover = compute_hover(code, beta_offset, "rust").expect("symbol hover");
    let HoverContents::Markup(sym_md) = sym_hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(sym_md.value.contains("2 occurrences"));
    assert!(sym_md.value.contains("line 2"));

    let conflict = "<<<<<<< HEAD\nfoo\n=======\nbar\n>>>>>>> topic\n";
    let conflict_hover = compute_hover(conflict, 3, "rust").expect("conflict hover");
    let HoverContents::Markup(conflict_md) = conflict_hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(conflict_md.value.contains("Git Conflict Marker"));
}

#[test]
fn diff_line_hover_returns_keyword_symbol_and_conflict_markdown() {
    let lines = vec![
        (1, "fn compute() {"),
        (2, "    let total_val = 1;"),
        (3, "    let next = total_val + 2;"),
        (4, "<<<<<<< HEAD"),
    ];
    let kw = compute_diff_line_hover(&lines, 1, 1, "rust").expect("keyword hover");
    assert!(kw.contains("Rust keyword"));

    let sym = compute_diff_line_hover(&lines, 3, 16, "rust").expect("symbol hover");
    assert!(sym.contains("2 occurrences"));
    assert!(sym.contains("line 2"));

    let conflict = compute_diff_line_hover(&lines, 4, 2, "rust").expect("conflict hover");
    assert!(conflict.contains("Git Conflict Marker"));

    assert!(compute_diff_line_hover(&lines, 99, 0, "rust").is_none());
}

#[test]
fn large_files_skip_full_syntax_scan_while_keeping_conflict_checks_bounded() {
    assert!(CONFLICT_DIAGNOSTICS_DEBOUNCE >= std::time::Duration::from_millis(50));
    assert!(CONFLICT_DIAGNOSTICS_DEBOUNCE <= std::time::Duration::from_millis(500));
    let mut huge = String::with_capacity(MAX_DIAGNOSTIC_BYTES + 128);
    huge.push_str("<<<<<<< HEAD\n");
    huge.push_str(&"a".repeat(MAX_DIAGNOSTIC_BYTES + 64));
    huge.push_str("\n{");
    let diags = analyze_editor_diagnostics(&huge, "rust", true);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].source.as_deref(), Some("git-conflict"));
}
