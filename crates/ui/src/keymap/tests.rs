use super::*;

#[test]
fn keymap_store_round_trips_override_and_unbound() {
    let dir = std::env::temp_dir().join(format!("githunk-keymap-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("keymap.json");

    let mut store = KeymapStore::default();
    assert!(store.set_keystroke("git.refresh", "Shift-Cmd-R"));
    assert!(store.unbind("view.file_palette"));
    assert!(store.is_customized("git.refresh"));
    assert!(store.is_unbound("view.file_palette"));
    assert_eq!(
        store.effective_keystrokes("git.refresh"),
        vec!["shift-cmd-r"]
    );
    assert!(store.effective_keystrokes("view.file_palette").is_empty());

    store.save(&path).expect("save keymap.json");
    let loaded = KeymapStore::load(&path);
    assert_eq!(loaded, store);
    assert_eq!(loaded.version, KEYMAP_SCHEMA_VERSION);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conflict_detection_flags_overlapping_contexts_and_ignores_disjoint_contexts() {
    let mut store = KeymapStore::default();
    // Bind git.refresh to the same keystroke as repo.open (both in "GitHunk" context).
    let open_key = store.primary_keystroke("repo.open").unwrap();
    assert!(store.set_keystroke("git.refresh", &open_key));
    let conflicts = store.detect_conflicts();
    assert!(
        conflicts
            .get("git.refresh")
            .is_some_and(|list| list.contains(&"repo.open".to_owned()))
    );
    assert!(
        conflicts
            .get("repo.open")
            .is_some_and(|list| list.contains(&"git.refresh".to_owned()))
    );

    // Resetting resolves the conflict.
    assert!(store.reset_action("git.refresh"));
    let after = store.detect_conflicts();
    assert!(!after.contains_key("git.refresh"));
}

#[test]
fn normalize_and_format_handles_dash_and_modifiers() {
    assert_eq!(normalize_binding_string("Cmd--").as_deref(), Some("cmd--"));
    assert_eq!(
        normalize_binding_string("Shift-Ctrl-P").as_deref(),
        Some("ctrl-shift-p")
    );
    assert_eq!(normalize_binding_string("shift"), None);
    #[cfg(target_os = "macos")]
    {
        assert_eq!(format_keystroke_for_display("cmd-shift-a"), "⇧⌘A");
        assert_eq!(format_keystroke_for_display("cmd-enter"), "⌘↵");
        assert_eq!(format_keystroke_for_display("cmd--"), "⌘-");
    }
}

#[test]
fn diff_hunk_actions_are_registered_in_code_cursor_context_without_conflicts() {
    let store = KeymapStore::default();
    for id in ["diff.next_hunk", "diff.prev_hunk"] {
        let spec = action_spec(id).expect("diff hunk action spec must exist");
        assert_eq!(spec.category, ActionCategory::Diff);
        assert_eq!(spec.context, Some("CodeCursorView"));
        assert!(!store.effective_keystrokes(id).is_empty());
    }
    for removed_id in ["diff.stage_hunk", "diff.unstage_hunk", "diff.discard_hunk"] {
        assert!(
            action_spec(removed_id).is_none(),
            "single-key hunk shortcut {removed_id} must not be registered"
        );
    }
    assert!(store.detect_conflicts().is_empty());
}

#[test]
fn macos_shifted_punctuation_translates_for_gpui_and_recorder() {
    assert_eq!(
        gpui_binding_string_for_platform("cmd-shift-[", true),
        "cmd-{"
    );
    assert_eq!(
        gpui_binding_string_for_platform("cmd-shift-]", true),
        "cmd-}"
    );
    assert_eq!(
        gpui_binding_string_for_platform("shift-cmd-[", true),
        "cmd-{"
    );
    assert_eq!(
        gpui_binding_string_for_platform("cmd-shift-p", true),
        "cmd-shift-p"
    );
    assert_eq!(
        gpui_binding_string_for_platform("cmd-shift-[", false),
        "cmd-shift-["
    );
    assert_eq!(
        keycap_tokens_for_binding_on("ctrl-pageup", false),
        vec!["Ctrl", "PgUp"]
    );
    assert_eq!(
        keycap_tokens_for_binding_on("ctrl-pagedown", false),
        vec!["Ctrl", "PgDn"]
    );
}

#[test]
fn every_action_has_a_single_default_shortcut_per_platform() {
    let store = KeymapStore::default();
    for spec in ACTION_REGISTRY {
        assert_eq!(
            spec.default_macos.len(),
            1,
            "action {} must have exactly one default macOS shortcut",
            spec.id
        );
        assert_eq!(
            spec.default_other.len(),
            1,
            "action {} must have exactly one default non-macOS shortcut",
            spec.id
        );
        assert_eq!(
            store.effective_keystrokes(spec.id).len(),
            1,
            "action {} must resolve to a single default keystroke",
            spec.id
        );
    }
}

#[test]
fn parse_keystroke_handles_modifiers_dash_and_single_keys() {
    let cmd_shift_p = parse_keystroke("cmd-shift-p").expect("parse cmd-shift-p");
    assert!(cmd_shift_p.modifiers.platform && cmd_shift_p.modifiers.shift);
    assert_eq!(cmd_shift_p.key, "p");

    let cmd_minus = parse_keystroke("cmd--").expect("parse cmd--");
    assert!(cmd_minus.modifiers.platform);
    assert_eq!(cmd_minus.key, "-");

    let bracket = parse_keystroke("]").expect("parse ]");
    assert!(!bracket.modifiers.modified());
    assert_eq!(bracket.key, "]");

    assert!(parse_keystroke("shift").is_none());
    assert!(parse_keystroke("").is_none());
}

#[test]
fn keycap_tokens_enforce_canonical_modifier_order_per_platform() {
    assert_eq!(
        keycap_tokens_for_binding_on("cmd-shift-alt-ctrl-a", true),
        vec!["⌃", "⌥", "⇧", "⌘", "A"]
    );
    assert_eq!(
        keycap_tokens_for_binding_on("cmd-alt-a", true),
        vec!["⌥", "⌘", "A"]
    );
    assert_eq!(
        keycap_tokens_for_binding_on("shift-alt-o", true),
        vec!["⌥", "⇧", "O"]
    );
    assert_eq!(
        keycap_tokens_for_binding_on("cmd-shift-alt-ctrl-a", false),
        vec!["Ctrl", "Alt", "Shift", "Meta", "A"]
    );
    assert_eq!(keycap_tokens_for_binding_on("cmd--", true), vec!["⌘", "-"]);
    assert_eq!(
        keycap_tokens_for_binding_on("ctrl-enter", false),
        vec!["Ctrl", "Enter"]
    );
}

#[test]
fn plugin_shortcuts_round_trip_override_unbind_and_detect_conflicts() {
    use githunk_plugin_api::{
        KeybindingContext, KeybindingSpec, LocalizedText, PluginShortcutSpec,
    };

    let terminal_spec = PluginShortcutSpec {
        plugin_id: "terminal",
        command_id: "terminal.toggle".to_owned(),
        category: LocalizedText::bilingual("Terminal", "终端"),
        label: LocalizedText::bilingual("Toggle Terminal", "切换终端"),
        default_keybinding: Some(KeybindingSpec::new("ctrl-`", KeybindingContext::Global)),
        context: KeybindingContext::Global,
    };
    let review_spec = PluginShortcutSpec {
        plugin_id: "review",
        command_id: "review.toggle_annotations".to_owned(),
        category: LocalizedText::bilingual("Review", "代码审查"),
        label: LocalizedText::bilingual("Toggle Annotations", "切换批注"),
        default_keybinding: None,
        context: KeybindingContext::ActiveRepo,
    };
    let plugins = vec![terminal_spec.clone(), review_spec.clone()];

    let mut store = KeymapStore::default();
    assert_eq!(
        store
            .primary_plugin_shortcut_keystroke(&terminal_spec)
            .as_deref(),
        Some("ctrl-`")
    );
    assert_eq!(store.primary_plugin_shortcut_keystroke(&review_spec), None);

    let open_key = store.primary_keystroke("repo.open").unwrap();
    assert!(store.set_plugin_keystroke(&terminal_spec, &open_key));
    assert!(store.set_plugin_keystroke(&review_spec, "Shift-Alt-R"));
    assert_eq!(
        store
            .primary_plugin_shortcut_keystroke(&review_spec)
            .as_deref(),
        Some("alt-shift-r")
    );

    let conflicts = store.detect_conflicts_with_plugins(&plugins);
    assert!(
        conflicts
            .get("terminal.toggle")
            .is_some_and(|list| list.contains(&"repo.open".to_owned()))
    );
    assert!(
        conflicts
            .get("repo.open")
            .is_some_and(|list| list.contains(&"terminal.toggle".to_owned()))
    );

    let dir =
        std::env::temp_dir().join(format!("githunk-plugin-keymap-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("keymap.json");
    store.save(&path).expect("save keymap");
    let loaded = KeymapStore::load(&path);
    assert_eq!(loaded, store);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(store.unbind_plugin(&terminal_spec));
    assert!(
        store
            .effective_plugin_shortcut_keystrokes(&terminal_spec)
            .is_empty()
    );
    assert!(store.is_customized("terminal.toggle"));
    assert!(store.unbind_plugin(&review_spec));
    assert!(!store.is_customized("review.toggle_annotations"));
}

#[test]
fn plugin_keybinding_context_matches_mounted_gpui_contexts() {
    use githunk_plugin_api::KeybindingContext;
    assert_eq!(
        plugin_keybinding_context_str(KeybindingContext::Global),
        None
    );
    assert_eq!(
        plugin_keybinding_context_str(KeybindingContext::ActiveRepo),
        Some("Workspace")
    );
    assert_eq!(
        plugin_keybinding_context_str(KeybindingContext::DiffFocus),
        Some("Diff")
    );
    assert_eq!(
        plugin_keybinding_context_str(KeybindingContext::BottomPanelOpen),
        Some("BottomPanel")
    );
    assert_eq!(
        plugin_keybinding_context_str(KeybindingContext::SidebarFocus),
        Some("Sidebar")
    );
}

#[gpui_kit::test]
fn apply_plugin_keybindings_clears_previous_entries_when_empty(cx: &mut gpui_kit::TestAppContext) {
    use githunk_plugin_api::{KeybindingContext, KeybindingSpec};
    cx.update(|cx| {
        let store = KeymapStore::default();
        let command_specs = vec![(
            "test.cmd".to_owned(),
            KeybindingSpec::new("cmd-shift-y", KeybindingContext::ActiveRepo),
        )];
        apply_plugin_keybindings(&command_specs, &[], &store, cx);
        let applied_before = cx
            .try_global::<ActivePluginKeymapGlobal>()
            .map(|g| g.applied.clone())
            .unwrap_or_default();
        assert_eq!(applied_before.len(), 1);
        assert_eq!(
            applied_before[0],
            ("cmd-shift-y".to_owned(), Some("Workspace"))
        );

        apply_plugin_keybindings(&[], &[], &store, cx);
        let applied_after = cx
            .try_global::<ActivePluginKeymapGlobal>()
            .map(|g| g.applied.clone())
            .unwrap_or_default();
        assert!(applied_after.is_empty());
    });
}

#[test]
fn default_keystrokes_are_normalized_and_rerecording_default_clears_override() {
    let mut store = KeymapStore::default();
    let expected = if is_macos_platform() {
        "shift-cmd-p"
    } else {
        "ctrl-shift-p"
    };
    assert_eq!(
        store.primary_keystroke("view.command_palette").as_deref(),
        Some(expected)
    );

    // Binding another action to the non-canonical spelling ("cmd-shift-p" / "shift-ctrl-p")
    // must detect a conflict against view.command_palette's normalized default.
    let non_canonical = if is_macos_platform() {
        "cmd-shift-p"
    } else {
        "shift-ctrl-p"
    };
    assert!(store.set_keystroke("git.refresh", non_canonical));
    let conflicts = store.detect_conflicts();
    assert!(
        conflicts
            .get("git.refresh")
            .is_some_and(|list| list.contains(&"view.command_palette".to_owned())),
        "expected conflict with view.command_palette, got {conflicts:?}"
    );
    assert!(store.reset_action("git.refresh"));

    // Customizing view.command_palette and then re-recording its default clears the override.
    assert!(store.set_keystroke("view.command_palette", "alt-k"));
    assert!(store.is_customized("view.command_palette"));
    assert!(store.set_keystroke("view.command_palette", non_canonical));
    assert!(
        !store.is_customized("view.command_palette"),
        "re-recording the default keystroke should clear the override"
    );
}

#[gpui_kit::test]
fn display_plugin_shortcut_respects_defaults_overrides_and_unbinds(
    cx: &mut gpui_kit::TestAppContext,
) {
    use githunk_plugin_api::{
        KeybindingContext, KeybindingSpec, LocalizedText, PluginShortcutSpec,
    };

    let log_spec = PluginShortcutSpec {
        plugin_id: "log_panel",
        command_id: "log_panel.toggle".to_owned(),
        category: LocalizedText::bilingual("Console", "控制台"),
        label: LocalizedText::bilingual("Toggle Console", "切换控制台"),
        default_keybinding: Some(
            KeybindingSpec::new("cmd-j", KeybindingContext::Global).with_non_macos("ctrl-j"),
        ),
        context: KeybindingContext::Global,
    };
    let specs = vec![log_spec.clone()];

    cx.update(|cx| {
        let mut store = KeymapStore::default();
        apply_keybindings(&store, cx);
        let default_display = display_plugin_shortcut(
            "log_panel.toggle",
            log_spec.default_keybinding.as_ref(),
            &specs,
            cx,
        );
        assert_eq!(
            default_display.as_deref(),
            Some(if is_macos_platform() {
                "⌘J"
            } else {
                "Ctrl+J"
            })
        );

        assert!(store.set_plugin_keystroke(&log_spec, "alt-l"));
        apply_keybindings(&store, cx);
        let custom_display = display_plugin_shortcut(
            "log_panel.toggle",
            log_spec.default_keybinding.as_ref(),
            &specs,
            cx,
        );
        assert_eq!(
            custom_display.as_deref(),
            Some(if is_macos_platform() { "⌥L" } else { "Alt+L" })
        );

        assert!(store.unbind_plugin(&log_spec));
        apply_keybindings(&store, cx);
        assert_eq!(
            display_plugin_shortcut(
                "log_panel.toggle",
                log_spec.default_keybinding.as_ref(),
                &specs,
                cx,
            ),
            None
        );

        // Fallback to command default_keybinding when not listed in plugin_shortcuts.
        let fallback_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        assert_eq!(
            display_plugin_shortcut("terminal.toggle", Some(&fallback_kb), &[], cx).as_deref(),
            Some(if is_macos_platform() {
                "⌃`"
            } else {
                "Ctrl+`"
            })
        );
    });
}

#[test]
fn tooltip_helpers_append_shortcuts_when_present() {
    assert_eq!(
        append_shortcut_to_tooltip("Save changes", Some("⌘S")),
        "Save changes (⌘S)"
    );
    assert_eq!(
        append_shortcut_to_tooltip("Save changes", None),
        "Save changes"
    );
    assert_eq!(
        append_shortcut_to_tooltip("Save changes", Some("")),
        "Save changes"
    );
}
