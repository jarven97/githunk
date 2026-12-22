use super::*;

#[cfg(all(test, not(target_family = "wasm")))]
mod extra_language_tests {
    use super::{
        extra_language_for_path, highlight_source_with_injections, register_extra_languages,
    };

    #[test]
    fn vue_diff_highlighter_highlights_script_ts_and_style_scss_injections() {
        let sfc = concat!(
            "<template>\n",
            "  <div v-if=\"ok\">{{ count }}</div>\n",
            "</template>\n",
            "<script setup lang=\"ts\">\n",
            "interface Item { id: string }\n",
            "const count: number = 42;\n",
            "</script>\n",
            "<style scoped lang=\"scss\">\n",
            "$primary: #ff6600;\n",
            ".box { color: $primary; }\n",
            "</style>\n",
        );
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        let spans = highlight_source_with_injections("vue", sfc, &theme);

        let script_start = sfc.find("interface Item").expect("script content");
        let script_end = sfc.find("</script>").expect("script close");
        let style_start = sfc.find("$primary:").expect("style content");
        let style_end = sfc.find("</style>").expect("style close");

        let script_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= script_start && r.end <= script_end && s.color.is_some())
            .count();
        let style_colored = spans
            .iter()
            .filter(|(r, s)| r.start >= style_start && r.end <= style_end && s.color.is_some())
            .count();

        assert!(
            script_colored >= 3,
            "expected TypeScript highlights inside <script setup lang=\"ts\">, got {script_colored}"
        );
        assert!(
            style_colored >= 2,
            "expected SCSS highlights inside <style scoped lang=\"scss\">, got {style_colored}"
        );
    }

    #[test]
    fn registers_vue_and_scss_grammars_with_valid_queries() {
        register_extra_languages();
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        let scss = registry.language("scss").expect("scss registered");
        let scss_lang = scss.language.expect("scss grammar");
        tree_sitter::Query::new(&scss_lang, scss.highlights.as_ref())
            .expect("scss highlights query compiles");

        let vue = registry.language("vue").expect("vue registered");
        let vue_lang = vue.language.expect("vue grammar");
        tree_sitter::Query::new(&vue_lang, vue.highlights.as_ref())
            .expect("vue highlights query compiles");
        tree_sitter::Query::new(&vue_lang, vue.injections.as_ref())
            .expect("vue injections query compiles");

        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&vue_lang).expect("set vue language");
        let sfc = "<template><div v-if=\"ok\">{{ count }}</div></template>\n<script lang=\"ts\">const count: number = 1;</script>\n<style lang=\"scss\">$primary: #fff; .box { color: $primary; }</style>";
        let tree = parser.parse(sfc, None).expect("parse vue sfc");
        assert!(!tree.root_node().has_error());
    }

    #[test]
    fn maps_vue_and_scss_paths_while_leaving_less_unchanged() {
        assert_eq!(extra_language_for_path("src/App.vue"), Some("vue"));
        assert_eq!(extra_language_for_path("src/theme.scss"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.sass"), Some("scss"));
        assert_eq!(extra_language_for_path("src/theme.less"), None);
    }

    #[test]
    fn display_helpers_suppress_no_newline_marker_without_altering_line_counts() {
        use super::{ensure_display_trailing_newline, strip_no_newline_markers_for_display};
        use githunk_core::DiffDocumentFile as DiffFile;

        assert_eq!(ensure_display_trailing_newline("").as_ref(), "");
        assert_eq!(ensure_display_trailing_newline("a\n").as_ref(), "a\n");
        let normalized = ensure_display_trailing_newline("line1\nline2");
        assert_eq!(normalized.as_ref(), "line1\nline2\n");
        let preview = DiffFile::unchanged("Jenkinsfile", normalized.as_ref());
        assert_eq!(preview.path(), "Jenkinsfile");
        assert!(!preview.has_changes());

        let patch = concat!(
            "diff --git a/Jenkinsfile b/Jenkinsfile\n",
            "--- a/Jenkinsfile\n",
            "+++ b/Jenkinsfile\n",
            "@@ -1,2 +1,2 @@\n",
            " line1\n",
            "-old\n",
            "\\ No newline at end of file\n",
            "+new\n",
            "\\ No newline at end of file\n",
        );
        let display_patch = strip_no_newline_markers_for_display(patch);
        assert!(!display_patch.contains("\\ No newline at end of file"));
        assert_eq!(display_patch.lines().count(), 7);
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse stripped patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
    }

    #[test]
    fn prepare_display_patch_truncates_minified_lines_and_trips_syntax_circuit_breaker() {
        use super::{
            MAX_SYNTAX_HIGHLIGHT_LINE_BYTES, exceeds_syntax_highlight_limits,
            prepare_display_patch, should_bypass_syntax_highlighting,
        };
        use githunk_core::DiffDocumentFile as DiffFile;

        let mut minified = "a".repeat(githunk_core::MAX_DISPLAY_LINE_BYTES - 1);
        minified.push('中');
        minified.push_str(&"b".repeat(2048));
        let patch = format!(
            "diff --git a/dist/app.min.js b/dist/app.min.js\n--- a/dist/app.min.js\n+++ b/dist/app.min.js\n@@ -1,1 +1,1 @@\n-old\n+{minified}\n"
        );

        let prepared = prepare_display_patch(&patch);
        assert!(prepared.contains("… [truncated "));
        assert!(prepared.len() < patch.len());

        let files = DiffFile::parse(prepared.as_ref()).expect("parse truncated patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].additions(), 1);
        assert_eq!(files[0].deletions(), 1);
        assert!(should_bypass_syntax_highlighting(&files));

        let normal_patch = concat!(
            "diff --git a/src/lib.rs b/src/lib.rs\n",
            "--- a/src/lib.rs\n",
            "+++ b/src/lib.rs\n",
            "@@ -1,1 +1,1 @@\n",
            "-let a = 1;\n",
            "+let a = 2;\n",
        );
        let normal_files = DiffFile::parse(normal_patch).expect("parse normal patch");
        assert!(!should_bypass_syntax_highlighting(&normal_files));

        let long_line = "x".repeat(MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1);
        assert!(exceeds_syntax_highlight_limits(&long_line));
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_light();
        assert!(highlight_source_with_injections("vue", &long_line, &theme).is_empty());
    }

    #[test]
    fn crlf_display_patch_and_selection_normalize_line_endings_without_offset_drift() {
        use super::{
            collect_side_lines_for_path, prepare_display_patch, resolve_code_selection_range,
        };
        use githunk_core::{DiffDocumentFile as DiffFile, DiffSide};

        let crlf_patch = concat!(
            "diff --git a/win.txt b/win.txt\n",
            "--- a/win.txt\n",
            "+++ b/win.txt\n",
            "@@ -1,3 +1,4 @@\n",
            " alpha\r\n",
            "-beta\r\n",
            "+beta_new\r\n",
            "+gamma_new\r\n",
            " delta\r\n",
        );
        let display_patch = prepare_display_patch(crlf_patch);
        assert!(!display_patch.contains('\r'));
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse normalized CRLF patch");
        for (_, text) in files[0].source_lines() {
            assert!(!text.contains('\r'));
        }
        let side_lines = collect_side_lines_for_path("win.txt", Some(crlf_patch), &files);
        let resolved = resolve_code_selection_range(
            "win.txt",
            None,
            "beta_new\r\ngamma_new\r\n",
            None,
            &side_lines.original,
            &side_lines.modified,
            DiffSide::Modified,
            None,
            &files,
        )
        .expect("resolve CRLF multiline selection");
        assert_eq!(resolved.side(), DiffSide::Modified);
        assert_eq!(resolved.start(), 2);
        assert_eq!(resolved.end(), 3);
    }

    #[test]
    fn pure_rename_identical_blobs_parse_as_two_sided_unchanged_diff() {
        use super::{is_unchanged_two_sided_diff, prepare_display_patch};
        use githunk_core::{DiffDocumentFile as DiffFile, DiffFileStatus};

        let content = b"fn main() {\n    println!(\"hi\");\n}\n";
        let blob = githunk_core::diff_blobs(std::path::Path::new("new_name.rs"), content, content)
            .expect("diff identical blobs");
        let display_patch = prepare_display_patch(&blob.full_patch);
        let files = DiffFile::parse(display_patch.as_ref()).expect("parse pure rename patch");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].status(), DiffFileStatus::Modified);
        assert_eq!(files[0].additions(), 0);
        assert_eq!(files[0].deletions(), 0);
        assert!(is_unchanged_two_sided_diff(&files));
        assert_eq!(files[0].source_lines().len(), 3);
    }
}
