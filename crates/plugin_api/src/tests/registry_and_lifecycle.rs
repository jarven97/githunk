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
        _registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        if self.fail_mount {
            return Err(PluginError::MountFailed("boom".into()));
        }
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
fn file_icon_registry_caches_and_falls_back_across_providers() {
    struct PathAwareProvider;
    impl FileIconProvider for PathAwareProvider {
        fn id(&self) -> &'static str {
            "demo.path"
        }
        fn display_name(&self) -> &str {
            "Demo Path"
        }
        fn uses_full_path(&self) -> bool {
            true
        }
        fn resolve(&self, query: &FileIconQuery<'_>, is_dark: bool) -> Option<ResolvedFileIcon> {
            if query.rel_path == ".github/workflows/ci.yml" {
                return Some(ResolvedFileIcon::SvgAsset {
                    path: "icons/ci.svg".into(),
                    tint: None,
                });
            }
            if query.extension == Some("rs") {
                return Some(ResolvedFileIcon::SvgAsset {
                    path: if is_dark {
                        "icons/rust.svg".into()
                    } else {
                        "icons/rust-light.svg".into()
                    },
                    tint: None,
                });
            }
            None
        }
    }

    struct FallbackProvider;
    impl FileIconProvider for FallbackProvider {
        fn id(&self) -> &'static str {
            "demo.fallback"
        }
        fn display_name(&self) -> &str {
            "Demo Fallback"
        }
        fn resolve(&self, query: &FileIconQuery<'_>, _is_dark: bool) -> Option<ResolvedFileIcon> {
            Some(ResolvedFileIcon::Builtin {
                icon: if query.is_dir {
                    if query.is_expanded {
                        IconName::FolderOpen
                    } else {
                        IconName::FolderClosed
                    }
                } else {
                    IconName::File
                },
                color: None,
            })
        }
    }

    let mut registry = FileIconRegistry::new();
    registry.register(Rc::new(PathAwareProvider));
    registry.register(Rc::new(FallbackProvider));

    assert_eq!(
        registry.resolve(&FileIconQuery::for_file(".github/workflows/ci.yml"), true),
        Some(ResolvedFileIcon::SvgAsset {
            path: "icons/ci.svg".into(),
            tint: None,
        })
    );
    assert_eq!(
        registry.resolve(&FileIconQuery::for_file("src/main.rs"), true),
        Some(ResolvedFileIcon::SvgAsset {
            path: "icons/rust.svg".into(),
            tint: None,
        })
    );
    assert_eq!(
        registry.resolve(&FileIconQuery::for_file("src/main.rs"), false),
        Some(ResolvedFileIcon::SvgAsset {
            path: "icons/rust-light.svg".into(),
            tint: None,
        })
    );
    assert_eq!(
        registry.resolve(&FileIconQuery::for_dir("src", false), true),
        Some(ResolvedFileIcon::Builtin {
            icon: IconName::FolderClosed,
            color: None,
        })
    );
    assert_eq!(
        registry.resolve(&FileIconQuery::for_dir("src", true), true),
        Some(ResolvedFileIcon::Builtin {
            icon: IconName::FolderOpen,
            color: None,
        })
    );
    assert_eq!(registry.cache_len(), 5);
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
    struct DemoProvider;
    impl CommandProvider for DemoProvider {
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            vec![
                CommandSpec::for_marker::<DemoCmd>(
                    "Demo",
                    "Run Demo",
                    gpui_kit::assets::IconName::Globe,
                )
                .with_default_keybinding(KeybindingSpec::new("cmd-k", KeybindingContext::Global)),
            ]
        }
    }

    let host = PluginHost::new();
    let bus = CommandRegistry::new();
    bus.register_static_provider("demo", Rc::new(DemoProvider));
    let ctx = dummy_plugin_context(&host);
    let read_ctx = ctx.read();
    let collected = bus.collect_commands(&read_ctx, host.settings_store(), |_, _| true);
    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].id, DemoCmd::ID);
    assert_eq!(collected[0].label, "Run Demo");
    assert_eq!(bus.cached_owner(DemoCmd::ID), Some("demo"));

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
        struct StaticSharedProvider;
        impl CommandProvider for StaticSharedProvider {
            fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
                vec![CommandSpec::dynamic(
                    "shared.cmd",
                    "Test",
                    "Static Label",
                    gpui_kit::assets::IconName::Globe,
                )]
            }
        }
        if self.dynamic_label.is_some() {
            registrar.register_command_provider(Rc::new(StaticSharedProvider));
        }
        Ok(())
    }
    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        struct RuntimeSharedProvider(&'static str);
        impl CommandProvider for RuntimeSharedProvider {
            fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
                vec![CommandSpec::dynamic(
                    "shared.cmd",
                    "Test",
                    self.0,
                    gpui_kit::assets::IconName::Globe,
                )]
            }
        }
        if let Some(label) = self.dynamic_label {
            registrar.register_command_provider(Rc::new(RuntimeSharedProvider(label)));
        }
        Ok(())
    }
    fn on_unmount(&self, _cx: &mut App) {
        self.unmounted.borrow_mut().push(self.id);
    }
    fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
        self.events.borrow_mut().push(self.id);
    }
}

pub(super) fn dummy_plugin_context(host: &PluginHost) -> PluginContext {
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    PluginContext {
        active_repo: None,
        host: std::sync::Arc::new(githunk_platform::NoopAppHost),
        router,
        services: host.services().read_view(),
        settings: host.settings_store().scoped("test"),
        open_repository: Rc::new(|_, _, _| {}),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(NoopShellNavigator),
        menu_context: PluginMenuContext::default(),
        finish_command_palette: None,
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
    cx.update(|cx| {
        host.notify_view_opened_with_cx("terminal", cx);
    });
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
