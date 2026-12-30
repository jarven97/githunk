use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let id = TEST_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "githunk-extapps-{prefix}-{}-{id}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn scans_vscode_family_extension_manifest_with_nls_labels() {
    let root = temp_dir("cursor-exts");
    let ext = root.join("acme.demo-theme-1.0.0");
    std::fs::create_dir_all(ext.join("themes")).unwrap();
    std::fs::create_dir_all(ext.join("icons")).unwrap();
    std::fs::write(ext.join("themes/midnight.json"), "{}").unwrap();
    std::fs::write(ext.join("icons/demo-icons.json"), "{}").unwrap();
    std::fs::write(
        ext.join("package.nls.json"),
        r#"{"theme.label": "Midnight Pro"}"#,
    )
    .unwrap();
    std::fs::write(
        ext.join("package.json"),
        r#"{
            "contributes": {
                "themes": [{"id": "midnight-pro", "label": "%theme.label%", "path": "./themes/midnight.json"}],
                "iconThemes": [{"id": "demo-icons", "label": "Demo Icons", "path": "/icons/demo-icons.json"}]
            }
        }"#,
    )
    .unwrap();

    let source = ExternalThemeSourceDir {
        app_id: "cursor",
        app_label: "Cursor",
        format: ExternalThemeFormat::VsCode,
        dir: root.clone(),
        is_bundled: false,
    };
    let candidates = scan_candidates_in_source(&source);
    assert_eq!(candidates.len(), 2);

    let matched_color =
        find_matching_candidate(&candidates, ExternalThemeKind::ColorTheme, "Midnight Pro")
            .expect("match by NLS label");
    assert_eq!(matched_color.display_name, "Midnight Pro");

    let matched_icon =
        find_matching_candidate(&candidates, ExternalThemeKind::IconTheme, "demo-icons")
            .expect("match by icon theme id");
    assert_eq!(matched_icon.display_name, "Demo Icons");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn parses_vscode_and_zed_jsonc_settings_for_active_themes_only() {
    let vscode_jsonc = r#"{
        // Active theme
        "workbench.colorTheme": "Cursor Dark Midnight",
        "workbench.iconTheme": "material-icon-theme",
    }"#;
    let active_vs = parse_vscode_active_themes_json(vscode_jsonc);
    assert_eq!(active_vs.color_names, vec!["Cursor Dark Midnight"]);
    assert_eq!(active_vs.icon_names, vec!["material-icon-theme"]);

    let zed_jsonc = r#"{
        /* Zed settings */
        "theme": {
            "mode": "dark",
            "dark": "Catppuccin Mocha",
            "light": "Catppuccin Latte",
        },
        "icon_theme": "Catppuccin Icons",
    }"#;
    let active_zed = parse_zed_active_themes_json(zed_jsonc);
    assert_eq!(active_zed.color_names, vec!["Catppuccin Mocha"]);
    assert_eq!(active_zed.icon_names, vec!["Catppuccin Icons"]);
}

#[test]
fn scans_zed_installed_extensions_and_matches_inner_theme_names() {
    let root = temp_dir("zed-exts");
    let ext = root.join("catppuccin");
    std::fs::create_dir_all(ext.join("themes")).unwrap();
    std::fs::create_dir_all(ext.join("icon_themes")).unwrap();
    std::fs::write(
        ext.join("themes/catppuccin.json"),
        r#"{"themes": [{"name": "Catppuccin Mocha"}, {"name": "Catppuccin Latte"}]}"#,
    )
    .unwrap();
    std::fs::write(
        ext.join("icon_themes/catppuccin-icons.json"),
        r#"{"themes": [{"name": "Catppuccin Icons"}]}"#,
    )
    .unwrap();

    let source = ExternalThemeSourceDir {
        app_id: "zed",
        app_label: "Zed",
        format: ExternalThemeFormat::Zed,
        dir: root.clone(),
        is_bundled: false,
    };
    let candidates = scan_candidates_in_source(&source);
    let matched = find_matching_candidate(
        &candidates,
        ExternalThemeKind::ColorTheme,
        "Catppuccin Mocha",
    )
    .expect("match inner Zed theme name");
    assert_eq!(matched.display_name, "Catppuccin Mocha");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn resolves_active_vscode_profile_override_and_inherits_root_icon_theme() {
    let user_dir = temp_dir("vscode-profile");
    std::fs::create_dir_all(user_dir.join("globalStorage")).unwrap();
    std::fs::create_dir_all(user_dir.join("profiles/p1")).unwrap();
    std::fs::write(
        user_dir.join("globalStorage/storage.json"),
        r#"{"windowsState":{"lastActiveWindow":{"profile":"p1"}}}"#,
    )
    .unwrap();
    std::fs::write(
        user_dir.join("profiles/p1/settings.json"),
        r#"{"workbench.colorTheme": "Profile Dark"}"#,
    )
    .unwrap();
    std::fs::write(
        user_dir.join("settings.json"),
        r#"{"workbench.colorTheme": "Root Dark", "workbench.iconTheme": "material-icon-theme"}"#,
    )
    .unwrap();

    let paths = resolve_vscode_profile_settings_paths(&user_dir);
    assert_eq!(paths.len(), 2);
    let active = merge_ordered_active_themes(&paths, ExternalThemeFormat::VsCode);
    assert_eq!(active.color_names, vec!["Profile Dark"]);
    assert_eq!(active.icon_names, vec!["material-icon-theme"]);
    assert!(!active.icon_theme_explicitly_disabled);

    let _ = std::fs::remove_dir_all(&user_dir);
}

#[test]
fn scans_extensions_json_cross_dir_and_handles_default_fallbacks() {
    let ext_root = temp_dir("cursor-ext-root");
    let shared_ext = temp_dir("shared-icon-ext");
    std::fs::create_dir_all(shared_ext.join("icons")).unwrap();
    std::fs::write(shared_ext.join("icons/seti.json"), "{}").unwrap();
    std::fs::write(
        shared_ext.join("package.json"),
        r#"{"contributes":{"iconThemes":[{"id":"vs-seti","label":"Seti","path":"./icons/seti.json"}]}}"#,
    )
    .unwrap();
    std::fs::write(
        ext_root.join("extensions.json"),
        serde_json::json!([{
            "identifier": { "id": "vscode.theme-seti" },
            "location": { "fsPath": shared_ext.to_string_lossy() }
        }])
        .to_string(),
    )
    .unwrap();

    let source = ExternalThemeSourceDir {
        app_id: "cursor",
        app_label: "Cursor",
        format: ExternalThemeFormat::VsCode,
        dir: ext_root.clone(),
        is_bundled: false,
    };
    let candidates = scan_candidates_in_source(&source);
    let fallback_icon = resolve_default_fallback_candidate(
        &candidates,
        ExternalThemeKind::IconTheme,
        &["vs-seti", "vs-minimal"],
        "cursor",
        "Cursor",
    )
    .expect("resolve icon theme via extensions.json fallback");
    assert_eq!(fallback_icon.display_name, "Seti");

    let disabled = parse_vscode_active_themes_json(r#"{"workbench.iconTheme": null}"#);
    assert!(disabled.icon_theme_explicitly_disabled);
    assert!(disabled.icon_names.is_empty());

    let _ = std::fs::remove_dir_all(&ext_root);
    let _ = std::fs::remove_dir_all(&shared_ext);
}
