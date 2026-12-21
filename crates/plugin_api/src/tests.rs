use super::*;
use gpui_kit::assets::IconName;
use std::cell::Cell;

struct DepPlugin {
    id: &'static str,
    deps: &'static [&'static str],
    fail_mount: bool,
    events_seen: Rc<Cell<usize>>,
}

impl WorkbenchPlugin for DepPlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn display_name(&self) -> String {
        self.id.to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: self.id,
            display_name: self.id,
            version: "1.0.0",
            dependencies: self.deps,
            activation: ActivationPolicy::Startup,
            toggleable: false,
        }
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        if self.fail_mount {
            return Err(PluginError::MountFailed("boom".into()));
        }
        registrar.register_command(CommandSpec {
            id: format!("{}.run", self.id),
            category: "Test".into(),
            label: format!("Run {}", self.id),
            detail: None,
            icon: IconName::Globe,
            icon_path: None,
            keywords: vec![self.id.into()],
            disabled: false,
            default_keybinding: Some(
                KeybindingSpec::new("cmd-shift-k", KeybindingContext::ActiveRepo)
                    .with_non_macos("ctrl-shift-k"),
            ),
        });
        Ok(())
    }

    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        self.events_seen.set(self.events_seen.get() + 1);
    }
}

#[test]
fn plugin_host_topological_sort_detects_cycles_and_missing_deps() {
    let mut host = PluginHost::new();
    host.register(Rc::new(DepPlugin {
        id: "child",
        deps: &["parent"],
        fail_mount: false,
        events_seen: Rc::new(Cell::new(0)),
    }));
    host.register(Rc::new(DepPlugin {
        id: "parent",
        deps: &[],
        fail_mount: false,
        events_seen: Rc::new(Cell::new(0)),
    }));
    let order = host.resolve_load_order().expect("valid DAG");
    assert_eq!(order, vec!["parent", "child"]);

    // Missing dependency
    let mut missing = PluginHost::new();
    missing.register(Rc::new(DepPlugin {
        id: "orphan",
        deps: &["nonexistent"],
        fail_mount: false,
        events_seen: Rc::new(Cell::new(0)),
    }));
    assert!(matches!(
        missing.resolve_load_order(),
        Err(PluginError::MissingDependency("nonexistent"))
    ));

    // Cycle detection
    let mut cyclic = PluginHost::new();
    cyclic.register(Rc::new(DepPlugin {
        id: "a",
        deps: &["b"],
        fail_mount: false,
        events_seen: Rc::new(Cell::new(0)),
    }));
    cyclic.register(Rc::new(DepPlugin {
        id: "b",
        deps: &["a"],
        fail_mount: false,
        events_seen: Rc::new(Cell::new(0)),
    }));
    assert!(matches!(
        cyclic.resolve_load_order(),
        Err(PluginError::CyclicDependency(_))
    ));
}

#[test]
fn service_registry_and_plugin_settings_store_isolate_correctly() {
    #[derive(Debug, PartialEq, Eq)]
    struct SharedForgeContext {
        repo_slug: String,
    }

    struct SharedForgeKey;
    impl ServiceKey for SharedForgeKey {
        type Service = SharedForgeContext;
    }

    let services = ServiceRegistry::new();
    assert!(!services.has::<SharedForgeKey>());
    services.provide::<SharedForgeKey>(Rc::new(SharedForgeContext {
        repo_slug: "jarven97/githunk".into(),
    }));
    assert!(services.has::<SharedForgeKey>());
    assert_eq!(
        services.get::<SharedForgeKey>().unwrap().repo_slug,
        "jarven97/githunk"
    );

    let settings = PluginSettingsStore::default();
    settings.set("pet", "quiet", serde_json::json!(true));
    settings.set("forge", "quiet", serde_json::json!(false));
    assert_eq!(settings.get("pet", "quiet"), Some(serde_json::json!(true)));
    assert_eq!(
        settings.get("forge", "quiet"),
        Some(serde_json::json!(false))
    );
    assert_eq!(
        plugin_secret_key("forge", "github.com"),
        "plugin:forge:github.com"
    );
}

#[test]
fn file_icon_registry_caches_and_resolves_json_theme_priorities() {
    let json = r#"{
        "id": "demo-theme",
        "name": "Demo Theme",
        "iconDefinitions": {
            "_file": { "iconPath": "./icons/file.svg" },
            "_folder": { "iconPath": "./icons/folder.svg" },
            "_folder_open": { "iconPath": "./icons/folder-open.svg" },
            "_rust": { "iconPath": "./icons/rust.svg" },
            "_cargo": { "iconPath": "./icons/cargo.svg" },
            "_ci": { "iconPath": "./icons/ci.svg" },
            "_rust_light": { "iconPath": "./icons/rust-light.svg" }
        },
        "file": "_file",
        "folder": "_folder",
        "folderExpanded": "_folder_open",
        "filePaths": { ".github/workflows/ci.yml": "_ci" },
        "fileNames": { "cargo.toml": "_cargo" },
        "fileExtensions": { "rs": "_rust" },
        "light": {
            "fileExtensions": { "rs": "_rust_light" }
        }
    }"#;

    let provider =
        JsonFileIconThemeProvider::from_json("demo-theme", json, "/themes/demo").expect("json");
    let mut registry = FileIconRegistry::new();
    registry.register(Rc::new(provider));

    // 1. Exact relative path beats everything
    let ci = registry.resolve(&FileIconQuery::for_file(".github/workflows/ci.yml"), true);
    assert_eq!(
        ci,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/ci.svg".into(),
            tint: None,
        })
    );

    // 2. Exact filename beats extension
    let cargo = registry.resolve(&FileIconQuery::for_file("crates/app/Cargo.toml"), true);
    assert_eq!(
        cargo,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/cargo.svg".into(),
            tint: None,
        })
    );

    // 3. Extension dark vs light override
    let rs_dark = registry.resolve(&FileIconQuery::for_file("src/main.rs"), true);
    assert_eq!(
        rs_dark,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/rust.svg".into(),
            tint: None,
        })
    );
    let rs_light = registry.resolve(&FileIconQuery::for_file("src/main.rs"), false);
    assert_eq!(
        rs_light,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/rust-light.svg".into(),
            tint: None,
        })
    );

    // 4. Directory collapsed vs expanded + cache invalidation
    let dir_closed = registry.resolve(&FileIconQuery::for_dir("src", false), true);
    assert_eq!(
        dir_closed,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/folder.svg".into(),
            tint: None,
        })
    );
    let dir_open = registry.resolve(&FileIconQuery::for_dir("src", true), true);
    assert_eq!(
        dir_open,
        Some(ResolvedFileIcon::SvgAsset {
            path: "/themes/demo/icons/folder-open.svg".into(),
            tint: None,
        })
    );
    assert!(registry.cache_len() >= 6);
    registry.invalidate_cache();
    assert_eq!(registry.cache_len(), 0);
}

#[test]
fn keybinding_spec_selects_platform_keystroke() {
    let kb = KeybindingSpec::new("cmd-shift-g", KeybindingContext::ActiveRepo)
        .with_non_macos("ctrl-shift-g");
    assert_eq!(kb.effective_keystroke(true), "cmd-shift-g");
    assert_eq!(kb.effective_keystroke(false), "ctrl-shift-g");
}

#[test]
fn event_bus_records_bounded_history_and_typed_command_markers() {
    struct DemoCmd;
    impl CommandMarker for DemoCmd {
        const ID: &'static str = "demo.action";
    }

    let spec =
        CommandSpec::for_marker::<DemoCmd>("Demo", "Run Demo", gpui_kit::assets::IconName::Globe)
            .with_default_keybinding(KeybindingSpec::new("cmd-k", KeybindingContext::Global));

    let mut bus = CommandBus::new();
    bus.register(spec);
    assert_eq!(bus.get(DemoCmd::ID).unwrap().label, "Run Demo");
    assert_eq!(bus.keybindings().len(), 1);
    assert_eq!(bus.keybindings()[0].0, DemoCmd::ID);

    let mut event_bus = EventBus::new(16);
    event_bus.record(WorkbenchEvent::Committed {
        origin: RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/repo"),
        summary: "feat: microkernel".into(),
    });
    event_bus.record(WorkbenchEvent::Pushed {
        origin: RepoOrigin::Local,
        worktree_path: PathBuf::from("/tmp/repo"),
    });
    assert_eq!(event_bus.recent().len(), 2);
}

struct LifecycleSpyPlugin {
    id: &'static str,
    activation: ActivationPolicy,
    events: Rc<std::cell::RefCell<Vec<&'static str>>>,
    unmounted: Rc<std::cell::RefCell<Vec<&'static str>>>,
    dynamic_label: Option<&'static str>,
}

impl WorkbenchPlugin for LifecycleSpyPlugin {
    fn id(&self) -> &'static str {
        self.id
    }
    fn display_name(&self) -> String {
        self.id.to_owned()
    }
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: self.id,
            display_name: self.id,
            version: "0.1.0",
            dependencies: &[],
            activation: self.activation,
            toggleable: false,
        }
    }
    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        struct SharedCmd;
        impl CommandMarker for SharedCmd {
            const ID: &'static str = "shared.cmd";
        }
        if self.dynamic_label.is_some() {
            registrar.register_command(CommandSpec::for_marker::<SharedCmd>(
                "Test",
                "Static Label",
                gpui_kit::assets::IconName::Globe,
            ));
        }
        Ok(())
    }
    fn on_unmount(&self, _cx: &mut App) {
        self.unmounted.borrow_mut().push(self.id);
    }
    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        self.events.borrow_mut().push(self.id);
    }
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        struct SharedCmd;
        impl CommandMarker for SharedCmd {
            const ID: &'static str = "shared.cmd";
        }
        match self.dynamic_label {
            Some(label) => vec![CommandSpec::for_marker::<SharedCmd>(
                "Test",
                label,
                gpui_kit::assets::IconName::Globe,
            )],
            None => Vec::new(),
        }
    }
}

fn dummy_plugin_context(host: &PluginHost) -> PluginContext {
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    PluginContext {
        active_repo: None,
        host: std::sync::Arc::new(githunk_platform::NoopAppHost),
        router,
        services: Rc::clone(host.services()),
        settings: host.settings_store().scoped("test"),
        reviews_dir: PathBuf::from("/tmp/reviews"),
        open_repository: Rc::new(|_, _, _| {}),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(NoopShellNavigator),
    }
}

#[gpui_kit::test]
fn plugin_lifecycle_enforces_active_events_lazy_activation_and_reverse_unmount(
    cx: &mut gpui_kit::TestAppContext,
) {
    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let unmounted = Rc::new(std::cell::RefCell::new(Vec::new()));

    let mut host = PluginHost::new();
    host.register(Rc::new(LifecycleSpyPlugin {
        id: "p.view",
        activation: ActivationPolicy::OnViewOpen("terminal"),
        events: Rc::clone(&events),
        unmounted: Rc::clone(&unmounted),
        dynamic_label: Some("Dynamic Override"),
    }));
    host.register(Rc::new(LifecycleSpyPlugin {
        id: "p.origin",
        activation: ActivationPolicy::OnOriginKind("remote_web"),
        events: Rc::clone(&events),
        unmounted: Rc::clone(&unmounted),
        dynamic_label: None,
    }));

    // Registered (unmounted) plugins must NOT receive events.
    let ctx = dummy_plugin_context(&host);
    cx.update(|cx| {
        host.emit_event(
            WorkbenchEvent::RepoOpened {
                origin: RepoOrigin::Local,
                worktree_path: PathBuf::from("/tmp/a"),
            },
            &ctx,
            cx,
        );
    });
    assert!(events.borrow().is_empty());

    // Mount puts lazy plugins into Mounted state (still inactive).
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(host.status("p.view"), Some(&PluginStatus::Mounted));
    assert_eq!(host.status("p.origin"), Some(&PluginStatus::Mounted));

    // Opening the "terminal" view activates p.view.
    host.notify_view_opened("terminal");
    assert_eq!(host.status("p.view"), Some(&PluginStatus::Active));
    assert_eq!(host.status("p.origin"), Some(&PluginStatus::Mounted));

    // Opening a RemoteWeb repo activates p.origin via origin.kind_id().
    cx.update(|cx| {
        host.emit_event(
            WorkbenchEvent::RepoOpened {
                origin: RepoOrigin::RemoteWeb {
                    endpoint: "remote-web".into(),
                },
                worktree_path: PathBuf::from("/tmp/b"),
            },
            &ctx,
            cx,
        );
    });
    assert_eq!(host.status("p.origin"), Some(&PluginStatus::Active));
    assert_eq!(*events.borrow(), vec!["p.view", "p.origin"]);

    // collect_commands overrides static command with dynamic command in O(N).
    let read_ctx = ctx.read();
    let cmds = host.collect_commands(&read_ctx);
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].label, "Dynamic Override");

    // unmount_all invokes plugins in reverse order.
    cx.update(|cx| {
        host.unmount_all(cx);
    });
    assert_eq!(*unmounted.borrow(), vec!["p.origin", "p.view"]);
    assert_eq!(host.status("p.view"), Some(&PluginStatus::Unmounted));
    assert_eq!(host.status("p.origin"), Some(&PluginStatus::Unmounted));
}

#[test]
fn cli_command_registry_deduplicates_and_resolves_aliases() {
    let mut reg = CliCommandRegistry::new();
    assert!(reg.is_empty());
    reg.register(CliCommandSpec {
        name: "ws",
        aliases: &["workspace"],
        summary: "Old summary",
        usage: "githunk ws [name]",
        examples: &[],
    });
    reg.register(CliCommandSpec {
        name: "ws",
        aliases: &["workspace"],
        summary: "Updated summary",
        usage: "githunk ws [name]",
        examples: &["githunk ws work"],
    });
    assert_eq!(reg.len(), 1);
    assert_eq!(reg.resolve("ws").unwrap().summary, "Updated summary");
    assert_eq!(reg.resolve("workspace").unwrap().name, "ws");
    assert_eq!(reg.canonical_name("workspace"), Some("ws"));
    assert!(reg.resolve("unknown").is_none());
}

struct EchoCliPlugin;

const ECHO_SPECS: &[CliCommandSpec] = &[CliCommandSpec {
    name: "echo",
    aliases: &["ec"],
    summary: "Echo arguments",
    usage: "githunk echo <args...>",
    examples: &["githunk echo hello"],
}];

impl WorkbenchPlugin for EchoCliPlugin {
    fn id(&self) -> &'static str {
        "test.echo-cli"
    }
    fn display_name(&self) -> String {
        "Echo CLI".into()
    }
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: self.id(),
            display_name: "Echo CLI",
            version: "0.1.0",
            dependencies: &[],
            activation: ActivationPolicy::OnCliCommand("echo"),
            toggleable: false,
        }
    }
    fn cli_commands(&self) -> &'static [CliCommandSpec] {
        ECHO_SPECS
    }
    fn execute_cli_command(
        &self,
        invocation: &CliInvocation,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<CliOutcome> {
        if invocation.command != "echo" {
            return None;
        }
        if invocation.args.is_empty() {
            return Some(CliOutcome::error("missing argument"));
        }
        Some(CliOutcome::ok_with_stdout(invocation.args.join(" ")))
    }
}

#[gpui_kit::test]
fn plugin_host_dispatches_cli_commands_and_lazily_activates_on_alias(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut host = PluginHost::new();
    host.register(Rc::new(EchoCliPlugin));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(host.cli_commands().len(), 1);
    assert_eq!(host.status("test.echo-cli"), Some(&PluginStatus::Mounted));

    let ctx = dummy_plugin_context(&host);
    let window = cx.add_empty_window();
    let handled = window.update(|window, cx| {
        host.dispatch_cli_command(
            &CliInvocation {
                command: "ec".into(),
                args: vec!["hello".into(), "world".into()],
                cwd: PathBuf::from("/tmp"),
            },
            ctx.clone(),
            window,
            cx,
        )
    });
    assert_eq!(handled, Some(CliOutcome::ok_with_stdout("hello world")));
    assert_eq!(host.status("test.echo-cli"), Some(&PluginStatus::Active));

    let failed = window.update(|window, cx| {
        host.dispatch_cli_command(
            &CliInvocation {
                command: "echo".into(),
                args: vec![],
                cwd: PathBuf::from("/tmp"),
            },
            ctx.clone(),
            window,
            cx,
        )
    });
    assert_eq!(failed, Some(CliOutcome::error("missing argument")));

    let unknown = window.update(|window, cx| {
        host.dispatch_cli_command(
            &CliInvocation {
                command: "nonexistent".into(),
                args: vec![],
                cwd: PathBuf::from("/tmp"),
            },
            ctx,
            window,
            cx,
        )
    });
    assert_eq!(unknown, None);
}

type RecordedDiffAction = (String, String, Option<String>);

struct DiffHookPlugin {
    actions_seen: Rc<std::cell::RefCell<Vec<RecordedDiffAction>>>,
}

impl WorkbenchPlugin for DiffHookPlugin {
    fn id(&self) -> &'static str {
        "test.diff-hooks"
    }
    fn display_name(&self) -> String {
        "Diff Hooks".into()
    }
    fn active_diff_popover(
        &self,
        file_path: &str,
        _ctx: &PluginReadContext<'_>,
    ) -> Option<DiffInlinePopoverSpec> {
        (file_path == "src/lib.rs").then(|| DiffInlinePopoverSpec {
            plugin_id: "test.diff-hooks".to_owned(),
            anchor: DiffAnchor {
                file_path: file_path.to_owned(),
                side: DiffLineSide::Modified,
                start_line: 10,
                end_line: 12,
            },
            popover_key: "review.comment.1".to_owned(),
        })
    }
    fn render_diff_popover(
        &self,
        popover_key: &str,
        _ctx: &PluginReadContext<'_>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::IntoElement as _;
        (popover_key == "review.comment.1").then(|| gpui_kit::div().into_any_element())
    }
    fn on_diff_selection_action(
        &self,
        action_id: &str,
        anchor: &DiffAnchor,
        code_excerpt: Option<&str>,
        _ctx: PluginContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> bool {
        if action_id != "test.explain" {
            return false;
        }
        self.actions_seen.borrow_mut().push((
            action_id.to_owned(),
            anchor.file_path.clone(),
            code_excerpt.map(str::to_owned),
        ));
        true
    }
}

#[gpui_kit::test]
fn plugin_host_forwards_diff_popover_and_selection_action_hooks(cx: &mut gpui_kit::TestAppContext) {
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = PluginHost::new();
    host.register(Rc::new(DiffHookPlugin {
        actions_seen: Rc::clone(&seen),
    }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });

    let ctx = dummy_plugin_context(&host);
    let read_ctx = ctx.read();
    let spec = host
        .active_diff_popover("src/lib.rs", &read_ctx)
        .expect("matching popover");
    assert_eq!(spec.popover_key, "review.comment.1");
    assert!(host.active_diff_popover("other.rs", &read_ctx).is_none());

    let window = cx.add_empty_window();
    let rendered = window.update(|window, cx| {
        let some = host
            .render_diff_popover("review.comment.1", &read_ctx, window, cx)
            .is_some();
        let none = host
            .render_diff_popover("unknown", &read_ctx, window, cx)
            .is_none();
        (some, none)
    });
    assert_eq!(rendered, (true, true));

    let anchor = DiffAnchor {
        file_path: "src/lib.rs".to_owned(),
        side: DiffLineSide::Modified,
        start_line: 3,
        end_line: 5,
    };
    let (handled, unhandled) = window.update(|window, cx| {
        let h = host.dispatch_diff_selection_action(
            "test.explain",
            &anchor,
            Some("let x = 1;"),
            ctx.clone(),
            window,
            cx,
        );
        let u = host.dispatch_diff_selection_action("test.other", &anchor, None, ctx, window, cx);
        (h, u)
    });
    assert!(handled);
    assert!(!unhandled);
    assert_eq!(
        *seen.borrow(),
        vec![(
            "test.explain".to_owned(),
            "src/lib.rs".to_owned(),
            Some("let x = 1;".to_owned()),
        )]
    );
}

#[gpui_kit::test]
fn plugin_host_broadcasts_locale_and_syncs_newly_mounted_plugins(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct LocaleSpyPlugin {
        id: &'static str,
        seen: Rc<std::cell::RefCell<Vec<String>>>,
    }
    impl WorkbenchPlugin for LocaleSpyPlugin {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> String {
            self.id.to_owned()
        }
        fn set_locale(&self, locale: &str) {
            self.seen.borrow_mut().push(locale.to_owned());
        }
    }

    let seen_a = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen_b = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = PluginHost::new();
    host.register(Rc::new(LocaleSpyPlugin {
        id: "spy.a",
        seen: Rc::clone(&seen_a),
    }));
    host.set_locale("zh-CN");
    assert_eq!(host.current_locale(), "zh-CN");
    assert_eq!(*seen_a.borrow(), vec!["zh-CN"]);

    // A plugin registered after set_locale receives the active locale on mount.
    host.register(Rc::new(LocaleSpyPlugin {
        id: "spy.b",
        seen: Rc::clone(&seen_b),
    }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(*seen_b.borrow(), vec!["zh-CN"]);

    // Subsequent broadcasts update both plugins.
    host.set_locale("en");
    assert_eq!(seen_a.borrow().last().map(String::as_str), Some("en"));
    assert_eq!(seen_b.borrow().last().map(String::as_str), Some("en"));
}


use gpui_kit::IntoElement as _;
use std::cell::RefCell;

struct ToggleService;
struct ToggleServiceKey;
impl ServiceKey for ToggleServiceKey {
    type Service = ToggleService;
}

struct ToggleTestCommand;
impl CommandMarker for ToggleTestCommand {
    const ID: &'static str = "toggle.runtime_cmd";
}

struct ToggleTestStaticCommand;
impl CommandMarker for ToggleTestStaticCommand {
    const ID: &'static str = "toggle.static_cmd";
}

struct ToggleTestIconProvider;
impl FileIconProvider for ToggleTestIconProvider {
    fn id(&self) -> &'static str {
        "toggle.icons"
    }
    fn display_name(&self) -> &str {
        "Toggle Icons"
    }
    fn resolve(&self, _query: &FileIconQuery<'_>, _is_dark: bool) -> Option<ResolvedFileIcon> {
        Some(ResolvedFileIcon::Builtin {
            icon: IconName::FileCode,
            color: None,
        })
    }
}

struct ToggleablePlugin {
    id: &'static str,
    deps: &'static [&'static str],
    log: Rc<RefCell<Vec<&'static str>>>,
    events_seen: Rc<RefCell<usize>>,
}

impl WorkbenchPlugin for ToggleablePlugin {
    fn id(&self) -> &'static str {
        self.id
    }

    fn display_name(&self) -> String {
        self.id.to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: self.id,
            display_name: self.id,
            version: "1.0.0",
            dependencies: self.deps,
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn should_activate(&self, settings: &PluginSettingsView) -> bool {
        settings
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        self.log.borrow_mut().push("mount");
        registrar.register_command(CommandSpec::for_marker::<ToggleTestStaticCommand>(
            "Toggle",
            "Static Wake",
            IconName::Sparkles,
        ));
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        self.log.borrow_mut().push("activate");
        registrar.provide_service::<ToggleServiceKey>(Rc::new(ToggleService));
        registrar.register_command(CommandSpec::for_marker::<ToggleTestCommand>(
            "Toggle",
            "Runtime Cmd",
            IconName::Activity,
        ));
        registrar.register_file_icon_provider(Rc::new(ToggleTestIconProvider));
        registrar.register_view(ViewContribution {
            id: "toggle.status_bar",
            plugin_id: self.id,
            slot: ViewSlot::StatusBarWidget,
            title: "Toggle".to_owned(),
            icon: IconName::Activity,
            order: 0,
            render: Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        });
        registrar.register_view(ViewContribution {
            id: "toggle.settings_header",
            plugin_id: self.id,
            slot: ViewSlot::SettingsPageHeader { page_id: self.id },
            title: "Toggle Header".to_owned(),
            icon: IconName::Activity,
            order: 0,
            render: Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        });
        Ok(())
    }

    fn on_deactivate(&self, _cx: &mut App) {
        self.log.borrow_mut().push("deactivate");
    }

    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        *self.events_seen.borrow_mut() += 1;
    }
}

#[gpui_kit::test]
fn activate_deactivate_reclaims_runtime_resources_and_short_circuits_events(
    cx: &mut gpui_kit::TestAppContext,
) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let events_seen = Rc::new(RefCell::new(0));
    let mut host = PluginHost::new();
    host.register(Rc::new(ToggleablePlugin {
        id: "p.toggle",
        deps: &[],
        log: Rc::clone(&log),
        events_seen: Rc::clone(&events_seen),
    }));

    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Active));
    assert_eq!(*log.borrow(), vec!["mount", "activate"]);
    assert!(host.services().has::<ToggleServiceKey>());
    assert!(host.command_bus().get(ToggleTestCommand::ID).is_some());
    assert!(host.command_bus().get(ToggleTestStaticCommand::ID).is_some());
    assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
    assert_eq!(host.file_icons().providers().len(), 1);

    let dummy_host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    let ctx = PluginContext {
        active_repo: None,
        host: dummy_host,
        router,
        services: Rc::clone(host.services()),
        settings: host.settings_store().scoped("p.toggle"),
        reviews_dir: std::path::PathBuf::new(),
        open_repository: Rc::new(|_, _, _| {}),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(NoopShellNavigator),
    };

    cx.update(|cx| {
        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
        assert_eq!(*events_seen.borrow(), 1);

        assert!(host.deactivate_plugin("p.toggle", cx));
        assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Disabled));
        assert!(!host.services().has::<ToggleServiceKey>());
        assert!(host.command_bus().get(ToggleTestCommand::ID).is_none());
        assert!(host.command_bus().get(ToggleTestStaticCommand::ID).is_some());
        assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
        assert_eq!(host.settings_page_header_views().len(), 1);
        assert!(host.file_icons().providers().is_empty());

        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
        assert_eq!(*events_seen.borrow(), 1);

        assert!(host.activate_plugin("p.toggle", cx).unwrap());
        assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Active));
        assert!(host.services().has::<ToggleServiceKey>());
        assert!(host.command_bus().get(ToggleTestCommand::ID).is_some());
        assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
        assert_eq!(host.file_icons().providers().len(), 1);

        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
        assert_eq!(*events_seen.borrow(), 2);
    });
    assert_eq!(
        *log.borrow(),
        vec!["mount", "activate", "deactivate", "activate"]
    );
}

#[gpui_kit::test]
fn should_activate_false_skips_activation_on_mount(cx: &mut gpui_kit::TestAppContext) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut host = PluginHost::new();
    host.settings_store()
        .set("p.cond", "enabled", serde_json::Value::Bool(false));
    host.register(Rc::new(ToggleablePlugin {
        id: "p.cond",
        deps: &[],
        log: Rc::clone(&log),
        events_seen: Rc::new(RefCell::new(0)),
    }));

    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(host.status("p.cond"), Some(&PluginStatus::Disabled));
    assert_eq!(*log.borrow(), vec!["mount"]);
    assert!(!host.services().has::<ToggleServiceKey>());
}

#[gpui_kit::test]
fn lazy_view_and_cli_activation_invoke_on_activate(cx: &mut gpui_kit::TestAppContext) {
    struct LazySpy {
        id: &'static str,
        activation: ActivationPolicy,
        cli: &'static [CliCommandSpec],
        hits: Rc<Cell<usize>>,
    }
    impl WorkbenchPlugin for LazySpy {
        fn id(&self) -> &'static str { self.id }
        fn display_name(&self) -> String { self.id.to_owned() }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: self.id, display_name: self.id, version: "0.1.0",
                dependencies: &[], activation: self.activation, toggleable: false,
            }
        }
        fn cli_commands(&self) -> &'static [CliCommandSpec] { self.cli }
        fn on_activate(&self, _: &mut ActivePluginRegistrar<'_>, _: &mut App) -> Result<(), PluginError> {
            self.hits.set(self.hits.get() + 1);
            Ok(())
        }
    }
    let (v_hits, c_hits) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut host = PluginHost::new();
    host.register(Rc::new(LazySpy { id: "p.lv", activation: ActivationPolicy::OnViewOpen("lazy.panel"), cli: &[], hits: Rc::clone(&v_hits) }));
    host.register(Rc::new(LazySpy { id: "p.lc", activation: ActivationPolicy::OnCliCommand("echo"), cli: ECHO_SPECS, hits: Rc::clone(&c_hits) }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        assert_eq!((v_hits.get(), c_hits.get()), (0, 0));
        host.notify_view_opened_with_cx("lazy.panel", cx);
        assert_eq!((host.status("p.lv"), v_hits.get()), (Some(&PluginStatus::Active), 1));
        let inv = CliInvocation { command: "ec".into(), args: vec!["hi".into()], cwd: PathBuf::from("/tmp") };
        let (canonical, plugins) = host.prepare_cli_dispatch(&inv, cx);
        assert_eq!(canonical.command, "echo");
        assert!(plugins.iter().any(|p| p.id() == "p.lc"));
        assert_eq!((host.status("p.lc"), c_hits.get()), (Some(&PluginStatus::Active), 1));
    });
}
