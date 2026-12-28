//! Extra Tree-sitter language registrations (SCSS, Vue SFC) and injection-aware
//! syntax highlighting for the Diff and file preview viewers.

#[cfg(not(target_family = "wasm"))]
const VUE_INJECTIONS_QUERY: &str = r#"
; Default CSS in <style> tags
((style_element
  (raw_text) @injection.content)
 (#set! injection.language "css"))

; Default JavaScript in <script> tags
((script_element
  (raw_text) @injection.content)
 (#set! injection.language "javascript"))

; <style lang="scss"> or <style lang="sass">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "scss" "sass")
 (#set! injection.language "scss"))

; <style lang="css"> or <style lang="postcss">
((style_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "css" "postcss")
 (#set! injection.language "css"))

; <script lang="ts"> or <script lang="typescript">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#any-of? @_lang "ts" "typescript")
 (#set! injection.language "typescript"))

; <script lang="tsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#eq? @_lang "tsx")
 (#set! injection.language "tsx"))

; <script lang="js">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#eq? @_lang "js")
 (#set! injection.language "javascript"))

; <script lang="jsx">
((script_element
  (start_tag
    (attribute
      (attribute_name) @_attr
      (quoted_attribute_value
        (attribute_value) @_lang)))
  (raw_text) @injection.content)
 (#eq? @_attr "lang")
 (#eq? @_lang "jsx")
 (#set! injection.language "tsx"))

; Template interpolations {{ expr }}
((interpolation
  (raw_text) @injection.content)
 (#set! injection.language "typescript"))

; Directive expressions (v-if="...", :prop="...", @click="...")
((directive_attribute
  (quoted_attribute_value
    (attribute_value) @injection.content))
 (#set! injection.language "typescript"))
"#;

/// Registers native Tree-sitter SCSS (`.scss`/`.sass`) and Vue SFC (`.vue`)
/// grammars in `LanguageRegistry`, with full `<script lang>` (`ts`/`tsx`/`js`/`jsx`),
/// `<style lang>` (`scss`/`sass`/`css`/`postcss`), and `<template>` interpolation
/// & directive expression injections.
#[cfg(not(target_family = "wasm"))]
pub fn register_extra_languages() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let registry = gpui_kit::component::highlighter::LanguageRegistry::singleton();

        if registry.language("scss").is_none() {
            let scss_lang = tree_sitter::Language::new(arborium_scss::language());
            let scss_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "scss",
                scss_lang,
                Vec::new(),
                arborium_scss::HIGHLIGHTS_QUERY.as_str(),
                arborium_scss::INJECTIONS_QUERY,
                arborium_scss::LOCALS_QUERY,
            );
            registry.register("scss", &scss_config);
        }

        if registry.language("vue").is_none() {
            let vue_lang = tree_sitter::Language::new(arborium_vue::language());
            let vue_config = gpui_kit::component::highlighter::LanguageConfig::new(
                "vue",
                vue_lang,
                vec![
                    "typescript".into(),
                    "tsx".into(),
                    "javascript".into(),
                    "scss".into(),
                    "css".into(),
                ],
                arborium_vue::HIGHLIGHTS_QUERY.as_str(),
                VUE_INJECTIONS_QUERY,
                arborium_vue::LOCALS_QUERY,
            );
            registry.register("vue", &vue_config);
        }
    });
}

#[cfg(target_family = "wasm")]
pub fn register_extra_languages() {}

/// Highlights `text` with full Tree-sitter language injections enabled.
///
/// `gpui-component`'s default Diff highlighter calls `SyntaxHighlighter::capture_names`,
/// which intentionally disables `injections_query` before parsing, leaving Vue SFC
/// `<script lang="ts">` and `<style lang="scss">` blocks unhighlighted. Calling
/// `SyntaxHighlighter::styles` keeps injections active so embedded TypeScript,
/// JavaScript, SCSS, and CSS blocks receive full syntax highlighting.
pub fn highlight_source_with_injections(
    language: &str,
    text: &str,
    theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(std::ops::Range<usize>, gpui_kit::HighlightStyle)> {
    if text.is_empty() || githunk_diff::exceeds_syntax_highlight_limits(text) {
        return Vec::new();
    }
    if language == "vue" || language == "scss" {
        register_extra_languages();
    }
    let mut hl = gpui_kit::component::highlighter::SyntaxHighlighter::new(language);
    let rope = gpui_kit::component::Rope::from_str(text);
    hl.update(None, &rope, None);
    hl.styles(&(0..text.len()), theme)
        .into_iter()
        .filter(|(range, style)| {
            range.start < range.end
                && range.end <= text.len()
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end)
                && (style.color.is_some()
                    || style.font_weight.is_some()
                    || style.font_style.is_some()
                    || style.background_color.is_some())
        })
        .collect()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::register_extra_languages;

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
}
