use std::collections::HashMap;

use gpui_kit::SharedString;
use gpui_kit::component::highlighter::{HighlightThemeStyle, SyntaxColors, ThemeStyle};
use gpui_kit::component::{ThemeConfig, ThemeConfigColors, ThemeMode, ThemeSet};
use serde_json::{Map, Value};

/// Strips `//` line comments, `/* ... */` block comments, and trailing commas
/// from JSONC documents (common in VS Code color theme files) while preserving
/// string literals verbatim.
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;

    while i < bytes.len() {
        let ch = bytes[i];
        if in_string {
            out.push(ch as char);
            if ch == b'\\' && i + 1 < bytes.len() {
                i += 1;
                out.push(bytes[i] as char);
            } else if ch == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if ch == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        out.push(ch as char);
        i += 1;
    }

    // Remove trailing commas before `}` or `]`.
    let cleaned = out.as_bytes();
    let mut final_out = String::with_capacity(out.len());
    let mut j = 0;
    in_string = false;
    while j < cleaned.len() {
        let ch = cleaned[j];
        if in_string {
            final_out.push(ch as char);
            if ch == b'\\' && j + 1 < cleaned.len() {
                j += 1;
                final_out.push(cleaned[j] as char);
            } else if ch == b'"' {
                in_string = false;
            }
            j += 1;
            continue;
        }
        if ch == b'"' {
            in_string = true;
            final_out.push('"');
            j += 1;
            continue;
        }
        if ch == b',' {
            let mut k = j + 1;
            while k < cleaned.len() && matches!(cleaned[k], b' ' | b'\t' | b'\r' | b'\n') {
                k += 1;
            }
            if k < cleaned.len() && matches!(cleaned[k], b'}' | b']') {
                j += 1;
                continue;
            }
        }
        final_out.push(ch as char);
        j += 1;
    }
    final_out
}

fn str_val(map: &Map<String, Value>, key: &str) -> Option<SharedString> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with('#'))
        .map(|s| SharedString::from(s.to_owned()))
}

fn first_str(map: &Map<String, Value>, keys: &[&str]) -> Option<SharedString> {
    keys.iter().find_map(|key| str_val(map, key))
}

fn theme_style_from_hex(hex: &str) -> Option<ThemeStyle> {
    serde_json::from_value(serde_json::json!({ "color": hex })).ok()
}

fn parse_zed_theme_entry(entry: &Map<String, Value>, fallback_name: &str) -> Option<ThemeConfig> {
    let style_val = entry.get("style")?.as_object()?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_name);
    let mode = match entry
        .get("appearance")
        .and_then(Value::as_str)
        .unwrap_or("dark")
        .to_ascii_lowercase()
        .as_str()
    {
        "light" => ThemeMode::Light,
        _ => ThemeMode::Dark,
    };

    let bg = first_str(
        style_val,
        &["background", "editor.background", "surface.background"],
    );
    let fg = first_str(style_val, &["text", "editor.foreground"]);
    let muted_fg = first_str(style_val, &["text.muted", "text.placeholder"]);
    let border = first_str(
        style_val,
        &["border", "border.variant", "pane.focused_border"],
    );
    let primary = first_str(
        style_val,
        &["text.accent", "border.focused", "element.selected"],
    );
    let secondary = first_str(style_val, &["element.background", "surface.background"]);
    let accent = first_str(
        style_val,
        &["element.hover", "ghost_element.hover", "element.active"],
    );
    let sidebar = first_str(
        style_val,
        &["panel.background", "surface.background", "background"],
    );
    let title_bar = first_str(
        style_val,
        &["title_bar.background", "toolbar.background", "background"],
    );
    let tab_bar = first_str(
        style_val,
        &["tab_bar.background", "surface.background", "background"],
    );
    let tab_active = first_str(
        style_val,
        &["tab.active_background", "editor.background", "background"],
    );
    let popover = first_str(
        style_val,
        &[
            "elevated_surface.background",
            "surface.background",
            "background",
        ],
    );
    let list_hover = first_str(style_val, &["ghost_element.hover", "element.hover"]);
    let list_active = first_str(style_val, &["ghost_element.selected", "element.selected"]);
    let danger = first_str(style_val, &["error", "deleted"]);
    let warning = first_str(style_val, &["warning", "modified"]);
    let success = first_str(style_val, &["created", "success"]);
    let info = first_str(style_val, &["info", "text.accent"]);

    let mut colors = ThemeConfigColors::default();
    colors.background = bg.clone();
    colors.foreground = fg.clone();
    colors.muted_foreground = muted_fg;
    colors.border = border;
    colors.primary = primary;
    colors.secondary = secondary.clone();
    colors.muted = secondary;
    colors.accent = accent;
    colors.accent_foreground = fg.clone();
    colors.sidebar = sidebar;
    colors.sidebar_foreground = fg.clone();
    colors.title_bar = title_bar;
    colors.tab_bar = tab_bar;
    colors.tab_active = tab_active;
    colors.tab_active_foreground = fg.clone();
    colors.popover = popover;
    colors.popover_foreground = fg;
    colors.list_hover = list_hover;
    colors.list_active = list_active;
    colors.danger = danger;
    colors.warning = warning;
    colors.success = success;
    colors.info = info;

    let mut highlight: HighlightThemeStyle =
        serde_json::from_value(Value::Object(style_val.clone())).unwrap_or_default();
    if highlight.syntax.preproc.is_none() {
        highlight.syntax.preproc = highlight.syntax.keyword;
    }
    highlight.editor_active_line = None;

    let mut cfg = ThemeConfig::default();
    cfg.is_default = false;
    cfg.name = SharedString::from(name.to_owned());
    cfg.mode = mode;
    cfg.colors = colors;
    cfg.highlight = Some(highlight);
    Some(cfg)
}

/// Parses a Zed color theme JSON file (`themes/*.json`) into one or more `ThemeConfig`s.
pub fn parse_zed_color_theme_json(
    json_str: &str,
    fallback_name: &str,
) -> Result<Vec<ThemeConfig>, String> {
    let cleaned = strip_jsonc(json_str);
    let root: Value = serde_json::from_str(&cleaned)
        .map_err(|err| format!("Invalid Zed color theme JSON: {err}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "Zed color theme JSON root must be an object".to_owned())?;

    if let Some(themes) = obj.get("themes").and_then(Value::as_array) {
        let mut out = Vec::new();
        for entry in themes {
            if let Some(map) = entry.as_object()
                && let Some(cfg) = parse_zed_theme_entry(map, fallback_name)
            {
                out.push(cfg);
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }

    if let Some(cfg) = parse_zed_theme_entry(obj, fallback_name) {
        return Ok(vec![cfg]);
    }

    Err("No valid Zed color theme entries found (missing `style` object)".to_owned())
}

fn vscode_scope_list(scope_val: &Value) -> Vec<String> {
    match scope_val {
        Value::String(s) => s
            .split(',')
            .map(|part| part.trim().to_ascii_lowercase())
            .filter(|part| !part.is_empty())
            .collect(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .flat_map(|s| s.split(','))
            .map(|part| part.trim().to_ascii_lowercase())
            .filter(|part| !part.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn map_vscode_token_colors(token_colors: &[Value]) -> SyntaxColors {
    let mut resolved: HashMap<&'static str, ThemeStyle> = HashMap::new();
    for rule in token_colors {
        let Some(obj) = rule.as_object() else {
            continue;
        };
        let Some(settings) = obj.get("settings").and_then(Value::as_object) else {
            continue;
        };
        let Some(fg) = settings
            .get("foreground")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with('#'))
        else {
            continue;
        };
        let Some(style) = theme_style_from_hex(fg) else {
            continue;
        };
        let Some(scope_val) = obj.get("scope") else {
            continue;
        };
        for scope in vscode_scope_list(scope_val) {
            let slot: Option<&'static str> = if scope.starts_with("comment") {
                Some("comment")
            } else if scope.starts_with("string.regexp") {
                Some("string.regex")
            } else if scope.starts_with("string") {
                Some("string")
            } else if scope.starts_with("constant.numeric") {
                Some("number")
            } else if scope.starts_with("constant.language.boolean") {
                Some("boolean")
            } else if scope.starts_with("constant") || scope.starts_with("support.constant") {
                Some("constant")
            } else if scope.starts_with("keyword.operator") {
                Some("operator")
            } else if scope.starts_with("keyword") || scope.starts_with("storage") {
                Some("keyword")
            } else if scope.starts_with("entity.name.function")
                || scope.starts_with("support.function")
            {
                Some("function")
            } else if scope.starts_with("entity.name.type")
                || scope.starts_with("entity.name.class")
                || scope.starts_with("support.type")
                || scope.starts_with("support.class")
            {
                Some("type")
            } else if scope.starts_with("entity.name.tag") {
                Some("tag")
            } else if scope.starts_with("entity.other.attribute-name") {
                Some("attribute")
            } else if scope.starts_with("variable.other.property")
                || scope.starts_with("variable.other.member")
            {
                Some("property")
            } else if scope.starts_with("variable.language") {
                Some("variable.special")
            } else if scope.starts_with("variable") {
                Some("variable")
            } else if scope.starts_with("punctuation") {
                Some("punctuation")
            } else {
                None
            };
            if let Some(slot) = slot {
                resolved.entry(slot).or_insert(style);
            }
        }
    }

    let mut syntax = SyntaxColors::default();
    syntax.comment = resolved.get("comment").copied();
    syntax.comment_doc = syntax.comment;
    syntax.string = resolved.get("string").copied();
    syntax.string_regex = resolved.get("string.regex").copied().or(syntax.string);
    syntax.number = resolved.get("number").copied();
    syntax.boolean = resolved.get("boolean").copied().or(syntax.number);
    syntax.constant = resolved.get("constant").copied().or(syntax.number);
    syntax.operator = resolved.get("operator").copied();
    syntax.keyword = resolved.get("keyword").copied();
    syntax.preproc = syntax.keyword;
    syntax.function = resolved.get("function").copied();
    syntax.type_ = resolved.get("type").copied();
    syntax.tag = resolved.get("tag").copied().or(syntax.keyword);
    syntax.attribute = resolved.get("attribute").copied().or(syntax.property);
    syntax.property = resolved.get("property").copied();
    syntax.variable = resolved.get("variable").copied();
    syntax.variable_special = resolved
        .get("variable.special")
        .copied()
        .or(syntax.variable);
    syntax.punctuation = resolved.get("punctuation").copied();
    syntax
}

/// Parses a VS Code color theme JSON/JSONC file (`*color-theme.json`) into a `ThemeConfig`.
pub fn parse_vscode_color_theme_json(
    json_str: &str,
    fallback_name: &str,
) -> Result<ThemeConfig, String> {
    let cleaned = strip_jsonc(json_str);
    let root: Value = serde_json::from_str(&cleaned)
        .map_err(|err| format!("Invalid VS Code color theme JSON: {err}"))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "VS Code color theme JSON root must be an object".to_owned())?;

    let vsc_colors = obj
        .get("colors")
        .and_then(Value::as_object)
        .ok_or_else(|| "VS Code color theme JSON missing `colors` object".to_owned())?;

    let name = obj
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback_name);

    let mode = match obj
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("dark")
        .to_ascii_lowercase()
        .as_str()
    {
        "light" | "hc-light" => ThemeMode::Light,
        _ => ThemeMode::Dark,
    };

    let bg = first_str(vsc_colors, &["editor.background", "sideBar.background"]);
    let fg = first_str(vsc_colors, &["editor.foreground", "foreground"]);
    let muted_fg = first_str(
        vsc_colors,
        &[
            "descriptionForeground",
            "editorLineNumber.foreground",
            "sideBarSectionHeader.foreground",
        ],
    );
    let border = first_str(
        vsc_colors,
        &[
            "panel.border",
            "sideBar.border",
            "editorGroup.border",
            "input.border",
        ],
    );
    let primary = first_str(
        vsc_colors,
        &["button.background", "focusBorder", "textLink.foreground"],
    );
    let primary_fg = first_str(vsc_colors, &["button.foreground"]);
    let secondary = first_str(
        vsc_colors,
        &[
            "sideBar.background",
            "input.background",
            "dropdown.background",
        ],
    );
    let sidebar = first_str(vsc_colors, &["sideBar.background", "editor.background"]);
    let title_bar = first_str(
        vsc_colors,
        &["titleBar.activeBackground", "sideBar.background"],
    );
    let tab_bar = first_str(
        vsc_colors,
        &["editorGroupHeader.tabsBackground", "sideBar.background"],
    );
    let tab_active = first_str(vsc_colors, &["tab.activeBackground", "editor.background"]);
    let popover = first_str(
        vsc_colors,
        &[
            "editorWidget.background",
            "menu.background",
            "sideBar.background",
        ],
    );
    let list_hover = first_str(vsc_colors, &["list.hoverBackground"]);
    let list_active = first_str(
        vsc_colors,
        &[
            "list.activeSelectionBackground",
            "list.inactiveSelectionBackground",
        ],
    );
    let selection = first_str(vsc_colors, &["editor.selectionBackground"]);
    let danger = first_str(
        vsc_colors,
        &[
            "errorForeground",
            "editorError.foreground",
            "gitDecoration.deletedResourceForeground",
        ],
    );
    let warning = first_str(
        vsc_colors,
        &[
            "editorWarning.foreground",
            "gitDecoration.modifiedResourceForeground",
        ],
    );
    let success = first_str(
        vsc_colors,
        &[
            "gitDecoration.addedResourceForeground",
            "gitDecoration.untrackedResourceForeground",
        ],
    );
    let info = first_str(
        vsc_colors,
        &["editorInfo.foreground", "textLink.foreground"],
    );

    let mut colors = ThemeConfigColors::default();
    colors.background = bg.clone();
    colors.foreground = fg.clone();
    colors.muted_foreground = muted_fg;
    colors.border = border;
    colors.primary = primary;
    colors.primary_foreground = primary_fg;
    colors.secondary = secondary.clone();
    colors.muted = secondary;
    colors.sidebar = sidebar;
    colors.sidebar_foreground = fg.clone();
    colors.title_bar = title_bar;
    colors.tab_bar = tab_bar;
    colors.tab_active = tab_active;
    colors.tab_active_foreground = fg.clone();
    colors.popover = popover;
    colors.popover_foreground = fg.clone();
    colors.list_hover = list_hover;
    colors.list_active = list_active;
    colors.selection = selection;
    colors.danger = danger;
    colors.warning = warning;
    colors.success = success;
    colors.info = info;

    let mut highlight = HighlightThemeStyle::default();
    if let Some(bg_hex) = bg.as_deref()
        && let Ok(parsed) = gpui_kit::component::Colorize::parse_hex(bg_hex)
    {
        highlight.editor_background = Some(parsed);
    }
    if let Some(fg_hex) = fg.as_deref()
        && let Ok(parsed) = gpui_kit::component::Colorize::parse_hex(fg_hex)
    {
        highlight.editor_foreground = Some(parsed);
    }
    if let Some(tokens) = obj.get("tokenColors").and_then(Value::as_array) {
        highlight.syntax = map_vscode_token_colors(tokens);
    }
    highlight.editor_active_line = None;

    let mut cfg = ThemeConfig::default();
    cfg.is_default = false;
    cfg.name = SharedString::from(name.to_owned());
    cfg.mode = mode;
    cfg.colors = colors;
    cfg.highlight = Some(highlight);
    Ok(cfg)
}

const MAX_VSCODE_INCLUDE_DEPTH: usize = 8;

fn merge_vscode_parent_into_child(
    parent: &Map<String, Value>,
    child: &Map<String, Value>,
) -> Map<String, Value> {
    let mut merged = parent.clone();
    for (k, v) in child {
        match k.as_str() {
            "include" => {}
            "colors" => {
                let mut colors = merged
                    .get("colors")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                if let Some(child_colors) = v.as_object() {
                    for (ck, cv) in child_colors {
                        colors.insert(ck.clone(), cv.clone());
                    }
                }
                merged.insert("colors".to_owned(), Value::Object(colors));
            }
            "tokenColors" => {
                // Put child rules before parent rules so `map_vscode_token_colors`'s
                // first-match-wins resolution prioritizes child overrides.
                let mut tokens = v.as_array().cloned().unwrap_or_default();
                if let Some(parent_tokens) = merged.get("tokenColors").and_then(Value::as_array) {
                    tokens.extend(parent_tokens.iter().cloned());
                }
                merged.insert("tokenColors".to_owned(), Value::Array(tokens));
            }
            _ => {
                merged.insert(k.clone(), v.clone());
            }
        }
    }
    merged.remove("include");
    merged
}

fn resolve_vscode_include_chain<F>(
    obj: &Map<String, Value>,
    depth: usize,
    resolve_include: &mut F,
) -> Map<String, Value>
where
    F: FnMut(&str) -> Option<String>,
{
    if depth >= MAX_VSCODE_INCLUDE_DEPTH {
        return obj.clone();
    }
    let Some(include_rel) = obj
        .get("include")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return obj.clone();
    };
    let Some(parent_raw) = resolve_include(include_rel) else {
        return obj.clone();
    };
    let parent_cleaned = strip_jsonc(&parent_raw);
    let Ok(Value::Object(parent_obj)) = serde_json::from_str::<Value>(&parent_cleaned) else {
        return obj.clone();
    };
    let resolved_parent = resolve_vscode_include_chain(&parent_obj, depth + 1, resolve_include);
    merge_vscode_parent_into_child(&resolved_parent, obj)
}

/// Auto-detects and parses a `gpui-kit` ThemeSet/ThemeConfig, Zed color theme,
/// or VS Code color theme JSON/JSONC payload, resolving VS Code `"include"`
/// parent theme chains via `resolve_include`.
pub fn parse_any_color_theme_json_with_resolver<F>(
    json_str: &str,
    fallback_name: &str,
    resolve_include: &mut F,
) -> Result<Vec<ThemeConfig>, String>
where
    F: FnMut(&str) -> Option<String>,
{
    let cleaned = strip_jsonc(json_str);
    let root: Value =
        serde_json::from_str(&cleaned).map_err(|err| format!("Invalid theme JSON: {err}"))?;
    let Some(obj) = root.as_object() else {
        return Err("Theme JSON root must be an object".to_owned());
    };

    // 1. Zed theme family (`themes[].style`) or single Zed theme (`style`).
    let looks_like_zed = obj.get("style").is_some_and(Value::is_object)
        || obj
            .get("themes")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.iter().any(|item| item.get("style").is_some()));
    if looks_like_zed {
        return parse_zed_color_theme_json(&cleaned, fallback_name);
    }

    // 2. VS Code color theme (`include`, `tokenColors`, or VS Code dotted color keys).
    let looks_like_vscode = obj.get("include").is_some()
        || obj.get("tokenColors").is_some()
        || obj
            .get("colors")
            .and_then(Value::as_object)
            .is_some_and(|c| {
                c.contains_key("editor.background") || c.contains_key("sideBar.background")
            });
    if looks_like_vscode {
        let merged = resolve_vscode_include_chain(obj, 0, resolve_include);
        let merged_json = serde_json::to_string(&Value::Object(merged))
            .map_err(|err| format!("Failed to serialize merged VS Code theme: {err}"))?;
        return Ok(vec![parse_vscode_color_theme_json(
            &merged_json,
            fallback_name,
        )?]);
    }

    // 3. Native gpui-kit ThemeSet (`themes[]`).
    if obj.get("themes").is_some()
        && let Ok(set) = serde_json::from_str::<ThemeSet>(&cleaned)
        && !set.themes.is_empty()
    {
        return Ok(set.themes);
    }

    // 4. Native gpui-kit single ThemeConfig.
    if let Ok(mut cfg) = serde_json::from_str::<ThemeConfig>(&cleaned) {
        if cfg.name.trim().is_empty() {
            cfg.name = SharedString::from(fallback_name.to_owned());
        }
        return Ok(vec![cfg]);
    }

    Err(
        "Unrecognized color theme JSON format (expected gpui-kit, Zed, or VS Code theme)"
            .to_owned(),
    )
}

/// Auto-detects and parses a `gpui-kit` ThemeSet/ThemeConfig, Zed color theme,
/// or VS Code color theme JSON/JSONC payload.
pub fn parse_any_color_theme_json(
    json_str: &str,
    fallback_name: &str,
) -> Result<Vec<ThemeConfig>, String> {
    parse_any_color_theme_json_with_resolver(json_str, fallback_name, &mut |_| None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_zed_color_theme_with_syntax_and_ui_colors() {
        let zed_json = r##"{
            "name": "Sample Zed Family",
            "themes": [
                {
                    "name": "Zed One Dark",
                    "appearance": "dark",
                    "style": {
                        "background": "#282c34",
                        "text": "#abb2bf",
                        "text.muted": "#5c6370",
                        "border": "#3e4451",
                        "text.accent": "#61afef",
                        "editor.background": "#282c34",
                        "syntax": {
                            "keyword": { "color": "#c678dd" },
                            "string": { "color": "#98c379" },
                            "function": { "color": "#61afef" }
                        }
                    }
                }
            ]
        }"##;

        let themes = parse_any_color_theme_json(zed_json, "Fallback").expect("parse Zed theme");
        assert_eq!(themes.len(), 1);
        let t = &themes[0];
        assert_eq!(t.name.as_ref(), "Zed One Dark");
        assert_eq!(t.mode, ThemeMode::Dark);
        assert_eq!(t.colors.background.as_deref(), Some("#282c34"));
        assert_eq!(t.colors.primary.as_deref(), Some("#61afef"));
        let hl = t.highlight.as_ref().expect("highlight");
        assert!(hl.syntax.keyword.is_some());
        assert_eq!(hl.syntax.preproc, hl.syntax.keyword);
        assert!(hl.editor_active_line.is_none());
    }

    #[test]
    fn parses_vscode_jsonc_color_theme_with_comments_and_trailing_commas() {
        let vsc_jsonc = r##"{
            // VS Code theme comment
            "name": "VS Code Night Owl",
            "type": "dark",
            "colors": {
                "editor.background": "#011627",
                "editor.foreground": "#d6deeb",
                "sideBar.background": "#01111d",
                "button.background": "#7e57c2",
                "panel.border": "#1d3b53",
            },
            "tokenColors": [
                {
                    "scope": ["keyword", "storage.type"],
                    "settings": { "foreground": "#c792ea" }
                },
                {
                    "scope": "string",
                    "settings": { "foreground": "#ecc48d" }
                },
            ],
        }"##;

        let themes =
            parse_any_color_theme_json(vsc_jsonc, "Fallback").expect("parse VS Code theme");
        assert_eq!(themes.len(), 1);
        let t = &themes[0];
        assert_eq!(t.name.as_ref(), "VS Code Night Owl");
        assert_eq!(t.mode, ThemeMode::Dark);
        assert_eq!(t.colors.background.as_deref(), Some("#011627"));
        assert_eq!(t.colors.sidebar.as_deref(), Some("#01111d"));
        assert_eq!(t.colors.primary.as_deref(), Some("#7e57c2"));
        let hl = t.highlight.as_ref().expect("highlight");
        assert!(hl.syntax.keyword.is_some());
        assert!(hl.syntax.string.is_some());
        assert_eq!(hl.syntax.preproc, hl.syntax.keyword);
    }

    #[test]
    fn merges_vscode_include_inheritance_chain() {
        let base_vs = r##"{
            "type": "dark",
            "colors": {
                "editor.background": "#1e1e1e",
                "editor.foreground": "#d4d4d4",
                "sideBar.background": "#252526"
            },
            "tokenColors": [
                { "scope": "comment", "settings": { "foreground": "#6a9955" } },
                { "scope": "keyword", "settings": { "foreground": "#569cd6" } }
            ]
        }"##;
        let dark_plus = r##"{
            "include": "./dark_vs.json",
            "tokenColors": [
                { "scope": "keyword", "settings": { "foreground": "#c586c0" } },
                { "scope": "string", "settings": { "foreground": "#ce9178" } }
            ]
        }"##;
        let dark_modern = r##"{
            "name": "Dark Modern",
            "include": "./dark_plus.json",
            "colors": {
                "editor.background": "#1f1f1f"
            }
        }"##;

        let themes = parse_any_color_theme_json_with_resolver(
            dark_modern,
            "Fallback",
            &mut |rel| match rel {
                "./dark_plus.json" => Some(dark_plus.to_owned()),
                "./dark_vs.json" => Some(base_vs.to_owned()),
                _ => None,
            },
        )
        .expect("parse chained VS Code theme");

        assert_eq!(themes.len(), 1);
        let t = &themes[0];
        assert_eq!(t.name.as_ref(), "Dark Modern");
        assert_eq!(t.colors.background.as_deref(), Some("#1f1f1f"));
        assert_eq!(t.colors.foreground.as_deref(), Some("#d4d4d4"));
        assert_eq!(t.colors.sidebar.as_deref(), Some("#252526"));
        let hl = t.highlight.as_ref().expect("highlight");
        assert!(hl.syntax.comment.is_some());
        assert!(hl.syntax.string.is_some());
        assert_eq!(
            hl.syntax.keyword,
            theme_style_from_hex("#c586c0"),
            "child tokenColors should override parent"
        );
    }
}
