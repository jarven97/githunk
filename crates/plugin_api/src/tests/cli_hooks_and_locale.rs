use std::cell::Cell;

use gpui_kit::assets::IconName;

use super::registry_and_lifecycle::dummy_plugin_context;
use super::*;

#[test]
fn cli_command_registry_deduplicates_and_resolves_aliases() {
    let reg = CliCommandRegistry::new();
    let noop: CliCommandHandler = Rc::new(|_, _, _, _| CliOutcome::ok());
    assert!(reg.is_empty());
    reg.register(
        "test",
        CliCommandSpec {
            name: "ws",
            aliases: &["workspace"],
            summary: "Old summary",
            usage: "githunk ws [name]",
            examples: &[],
        },
        Rc::clone(&noop),
    );
    reg.register(
        "test",
        CliCommandSpec {
            name: "ws",
            aliases: &["workspace"],
            summary: "Updated summary",
            usage: "githunk ws [name]",
            examples: &["githunk ws work"],
        },
        noop,
    );
    assert_eq!(reg.len(), 1);
    assert_eq!(reg.resolve("ws").unwrap().summary, "Updated summary");
    assert_eq!(reg.resolve("workspace").unwrap().name, "ws");
    assert_eq!(reg.canonical_name("workspace"), Some("ws"));
    assert!(reg.resolve("unknown").is_none());
}

struct EchoCliPlugin;

const ECHO_SPEC: CliCommandSpec = CliCommandSpec {
    name: "echo",
    aliases: &["ec"],
    summary: "Echo arguments",
    usage: "githunk echo <args...>",
    examples: &["githunk echo hello"],
};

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
    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_cli_command(
            ECHO_SPEC,
            Rc::new(|invocation, _ctx, _window, _cx| {
                if invocation.args.is_empty() {
                    return CliOutcome::error("missing argument");
                }
                CliOutcome::ok_with_stdout(invocation.args.join(" "))
            }),
        );
        Ok(())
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

struct DiffHookExtension {
    actions_seen: Rc<std::cell::RefCell<Vec<RecordedDiffAction>>>,
}

impl CodeViewExtension for DiffHookExtension {
    fn diff_overlay(&self, _window: &mut Window, _cx: &mut App) -> Option<DiffOverlayLayer> {
        let pos = gpui_kit::component::diff::DiffLinePosition::new(
            "src/lib.rs",
            gpui_kit::component::diff::DiffSide::Modified,
            10,
        );
        let expected = pos.clone();
        Some(DiffOverlayLayer {
            marker_positions: vec![pos],
            decorations: Vec::new(),
            render_gutter_marker: Rc::new(move |query, _, _| {
                (query == &expected).then(|| gpui_kit::div().into_any_element())
            }),
        })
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
    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_code_view_extension(Rc::new(DiffHookExtension {
            actions_seen: Rc::clone(&self.actions_seen),
        }));
        Ok(())
    }
}

#[gpui_kit::test]
fn plugin_host_forwards_diff_overlay_and_selection_action_hooks(cx: &mut gpui_kit::TestAppContext) {
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = PluginHost::new();
    host.register(Rc::new(DiffHookPlugin {
        actions_seen: Rc::clone(&seen),
    }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });

    let ctx = dummy_plugin_context(&host);
    let window = cx.add_empty_window();
    let overlay = window
        .update(|window, cx| host.collect_diff_overlay(window, cx))
        .expect("plugin diff overlay");
    assert_eq!(overlay.marker_positions.len(), 1);
    assert_eq!(overlay.marker_positions[0].path().as_str(), "src/lib.rs");
    assert_eq!(overlay.marker_positions[0].line(), 10);

    let rendered = window.update(|_, cx| {
        let hit =
            (overlay.render_gutter_marker)(&overlay.marker_positions[0], gpui_kit::px(20.0), cx)
                .is_some();
        let miss = (overlay.render_gutter_marker)(
            &gpui_kit::component::diff::DiffLinePosition::new(
                "other.rs",
                gpui_kit::component::diff::DiffSide::Modified,
                1,
            ),
            gpui_kit::px(20.0),
            cx,
        )
        .is_none();
        (hit, miss)
    });
    assert_eq!(rendered, (true, true));

    let anchor = DiffAnchor {
        file_path: "src/lib.rs".to_owned(),
        side: DiffSide::Modified,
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
        struct ToggleStaticProvider;
        impl CommandProvider for ToggleStaticProvider {
            fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
                vec![CommandSpec::for_marker::<ToggleTestStaticCommand>(
                    "Toggle",
                    "Static Wake",
                    IconName::Sparkles,
                )]
            }
        }
        self.log.borrow_mut().push("mount");
        registrar.register_command_provider(Rc::new(ToggleStaticProvider));
        registrar.register_view(ViewContribution::new(
            "toggle.settings_header",
            ViewSlot::SettingsPageHeader { page_id: self.id },
            "Toggle Header",
            IconName::Activity,
            Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        ));
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        struct ToggleRuntimeProvider;
        impl CommandProvider for ToggleRuntimeProvider {
            fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
                vec![CommandSpec::for_marker::<ToggleTestCommand>(
                    "Toggle",
                    "Runtime Cmd",
                    IconName::Activity,
                )]
            }
        }
        self.log.borrow_mut().push("activate");
        registrar.provide_service::<ToggleServiceKey>(Rc::new(ToggleService));
        registrar.register_command_provider(Rc::new(ToggleRuntimeProvider));
        registrar.register_file_icon_provider(Rc::new(ToggleTestIconProvider));
        registrar.register_view(ViewContribution::new(
            "toggle.status_bar",
            ViewSlot::StatusBarWidget,
            "Toggle",
            IconName::Activity,
            Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        ));
        registrar.register_view(ViewContribution::new(
            "toggle.runtime_settings_header",
            ViewSlot::SettingsPageHeader { page_id: self.id },
            "Toggle Runtime Header",
            IconName::Activity,
            Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        ));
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

    let dummy_host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
    let router: Rc<dyn BackendRouter> = Rc::new(githunk_backend::CompositeBackendRouter::new(
        RepoOrigin::Local,
    ));
    let ctx = PluginContext {
        active_repo: None,
        host: dummy_host,
        router,
        services: host.services().read_view(),
        settings: host.settings_store().scoped("p.toggle"),
        open_repository: Rc::new(|_, _, _| {}),
        refresh_active_tab: Rc::new(|_| {}),
        notify: Rc::new(|_| {}),
        open_sidebar_view: Rc::new(|_, _, _| {}),
        open_clone_dialog: Rc::new(|_, _, _| {}),
        nav: Rc::new(NoopShellNavigator),
        menu_context: PluginMenuContext::default(),
        finish_command_palette: None,
    };
    let read_ctx = ctx.read();
    let has_cmd = |host: &PluginHost, id: &str| {
        host.collect_commands(&read_ctx)
            .iter()
            .any(|spec| spec.id == id)
    };

    assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Active));
    assert_eq!(*log.borrow(), vec!["mount", "activate"]);
    assert!(host.services().has::<ToggleServiceKey>());
    assert!(has_cmd(&host, ToggleTestCommand::ID));
    assert!(has_cmd(&host, ToggleTestStaticCommand::ID));
    assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
    assert_eq!(host.settings_page_header_views().len(), 2);
    assert_eq!(host.file_icons().providers().len(), 1);

    cx.update(|cx| {
        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
        assert_eq!(*events_seen.borrow(), 1);

        assert!(host.deactivate_plugin("p.toggle", cx));
        assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Disabled));
        assert!(!host.services().has::<ToggleServiceKey>());
        assert!(!has_cmd(&host, ToggleTestCommand::ID));
        assert!(has_cmd(&host, ToggleTestStaticCommand::ID));
        assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
        assert_eq!(host.settings_page_header_views().len(), 1);
        assert!(host.file_icons().providers().is_empty());

        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
        assert_eq!(*events_seen.borrow(), 1);

        assert!(host.activate_plugin("p.toggle", cx).unwrap());
        assert_eq!(host.status("p.toggle"), Some(&PluginStatus::Active));
        assert!(host.services().has::<ToggleServiceKey>());
        assert!(has_cmd(&host, ToggleTestCommand::ID));
        assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
        assert_eq!(host.settings_page_header_views().len(), 2);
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
fn failed_on_activate_rolls_back_partial_runtime_resources(cx: &mut gpui_kit::TestAppContext) {
    struct FailingActivatePlugin;

    impl WorkbenchPlugin for FailingActivatePlugin {
        fn id(&self) -> &'static str {
            "p.fail_activate"
        }

        fn display_name(&self) -> String {
            "Failing Activate".to_owned()
        }

        fn on_activate(
            &self,
            registrar: &mut ActivePluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            struct PartialProvider;
            impl CommandProvider for PartialProvider {
                fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
                    vec![CommandSpec::for_marker::<ToggleTestCommand>(
                        "Fail",
                        "Partial Cmd",
                        IconName::Activity,
                    )]
                }
            }
            registrar.provide_service::<ToggleServiceKey>(Rc::new(ToggleService));
            registrar.register_command_provider(Rc::new(PartialProvider));
            registrar.register_view(ViewContribution::new(
                "fail.status_bar",
                ViewSlot::StatusBarWidget,
                "Fail",
                IconName::Activity,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            ));
            registrar.register_view(ViewContribution::new(
                "fail.settings_header",
                ViewSlot::SettingsPageHeader { page_id: self.id() },
                "Fail Header",
                IconName::Activity,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            ));
            Err(PluginError::ActivateFailed("boom".to_owned()))
        }
    }

    let mut host = PluginHost::new();
    host.register(Rc::new(FailingActivatePlugin));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });

    let ctx = dummy_plugin_context(&host);
    let read_ctx = ctx.read();
    assert!(matches!(
        host.status("p.fail_activate"),
        Some(PluginStatus::Failed(_))
    ));
    assert!(!host.services().has::<ToggleServiceKey>());
    assert!(
        !host
            .collect_commands(&read_ctx)
            .iter()
            .any(|spec| spec.id == ToggleTestCommand::ID)
    );
    assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
    assert!(host.settings_page_header_views().is_empty());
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
        cli: Option<CliCommandSpec>,
        hits: Rc<Cell<usize>>,
    }
    impl WorkbenchPlugin for LazySpy {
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
            _: &mut App,
        ) -> Result<(), PluginError> {
            if let Some(spec) = self.cli {
                registrar.register_cli_command(spec, Rc::new(|_, _, _, _| CliOutcome::ok()));
            }
            Ok(())
        }
        fn on_activate(
            &self,
            _: &mut ActivePluginRegistrar<'_>,
            _: &mut App,
        ) -> Result<(), PluginError> {
            self.hits.set(self.hits.get() + 1);
            Ok(())
        }
    }
    let (v_hits, c_hits) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut host = PluginHost::new();
    host.register(Rc::new(LazySpy {
        id: "p.lv",
        activation: ActivationPolicy::OnViewOpen("lazy.panel"),
        cli: None,
        hits: Rc::clone(&v_hits),
    }));
    host.register(Rc::new(LazySpy {
        id: "p.lc",
        activation: ActivationPolicy::OnCliCommand("echo"),
        cli: Some(ECHO_SPEC),
        hits: Rc::clone(&c_hits),
    }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        assert_eq!((v_hits.get(), c_hits.get()), (0, 0));
        host.notify_view_opened_with_cx("lazy.panel", cx);
        assert_eq!(
            (host.status("p.lv"), v_hits.get()),
            (Some(&PluginStatus::Active), 1)
        );
        let inv = CliInvocation {
            command: "ec".into(),
            args: vec!["hi".into()],
            cwd: PathBuf::from("/tmp"),
        };
        let (canonical, handler) = host.prepare_cli_dispatch(&inv, cx);
        assert_eq!(canonical.command, "echo");
        assert_eq!(handler.as_ref().map(|(owner, _)| *owner), Some("p.lc"));
        assert_eq!(
            (host.status("p.lc"), c_hits.get()),
            (Some(&PluginStatus::Active), 1)
        );
    });
}

#[gpui_kit::test]
fn plugin_handle_uses_weak_services_without_reference_cycles(cx: &mut gpui_kit::TestAppContext) {
    struct HandleHoldingProvider {
        handle: PluginHandle,
    }
    impl CommandProvider for HandleHoldingProvider {
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            vec![CommandSpec::dynamic(
                format!("{}.ping", self.handle.plugin_id()),
                "Test",
                "Ping",
                IconName::Globe,
            )]
        }
    }

    struct CycleCheckPlugin {
        weak_runtime_provider: RefCell<Option<std::rc::Weak<HandleHoldingProvider>>>,
        weak_static_provider: RefCell<Option<std::rc::Weak<HandleHoldingProvider>>>,
    }
    impl WorkbenchPlugin for CycleCheckPlugin {
        fn id(&self) -> &'static str {
            "p.cycle"
        }
        fn display_name(&self) -> String {
            "Cycle Check".to_owned()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: self.id(),
                display_name: "Cycle Check",
                version: "1.0.0",
                dependencies: &[],
                activation: ActivationPolicy::Startup,
                toggleable: true,
            }
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            let provider = Rc::new(HandleHoldingProvider {
                handle: registrar.handle(),
            });
            *self.weak_static_provider.borrow_mut() = Some(Rc::downgrade(&provider));
            registrar.register_command_provider(provider);
            Ok(())
        }
        fn on_activate(
            &self,
            registrar: &mut ActivePluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            let provider = Rc::new(HandleHoldingProvider {
                handle: registrar.handle(),
            });
            *self.weak_runtime_provider.borrow_mut() = Some(Rc::downgrade(&provider));
            registrar.register_command_provider(provider);
            Ok(())
        }
    }

    let plugin = Rc::new(CycleCheckPlugin {
        weak_runtime_provider: RefCell::new(None),
        weak_static_provider: RefCell::new(None),
    });
    let weak_plugin = Rc::downgrade(&plugin);
    let mut host = PluginHost::new();
    host.register(plugin);
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });

    let weak_runtime = weak_plugin
        .upgrade()
        .unwrap()
        .weak_runtime_provider
        .borrow()
        .clone()
        .unwrap();
    let weak_static = weak_plugin
        .upgrade()
        .unwrap()
        .weak_static_provider
        .borrow()
        .clone()
        .unwrap();
    assert_eq!(weak_runtime.strong_count(), 1);
    assert_eq!(weak_static.strong_count(), 1);

    // Deactivating immediately drops the runtime provider even though it holds PluginHandle.
    cx.update(|cx| {
        assert!(host.deactivate_plugin("p.cycle", cx));
    });
    assert_eq!(weak_runtime.strong_count(), 0);
    assert_eq!(weak_static.strong_count(), 1);

    // Dropping the host breaks all remaining references cleanly with zero leaks.
    drop(host);
    assert_eq!(weak_plugin.strong_count(), 0);
    assert_eq!(weak_static.strong_count(), 0);
}

#[gpui_kit::test]
fn plugin_handle_active_token_invalidates_on_deactivate_and_failed_activate(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct SpyNavigator {
        executed: Rc<RefCell<Vec<String>>>,
    }
    impl ShellNavigator for SpyNavigator {
        fn open_repositories(&self, _paths: Vec<PathBuf>, _cx: &mut App) {}
        fn open_and_reveal_commit(
            &self,
            _repo_path: PathBuf,
            _rev: String,
            _cx: &mut App,
        ) -> Result<(), String> {
            Ok(())
        }
        fn open_file_blame(
            &self,
            _repo_path: PathBuf,
            _rel_path: String,
            _line: Option<usize>,
            _cx: &mut App,
        ) -> Result<(), String> {
            Ok(())
        }
        fn open_file_history(
            &self,
            _repo_path: PathBuf,
            _rel_path: String,
            _cx: &mut App,
        ) -> Result<(), String> {
            Ok(())
        }
        fn open_workspace(&self, _id_or_name: &str, _cx: &mut App) -> Result<(), String> {
            Ok(())
        }
        fn list_workspaces(&self, _cx: &App) -> Vec<WorkspaceSummary> {
            Vec::new()
        }
        fn execute_command(&self, command_id: &str, _cx: &mut App) {
            self.executed.borrow_mut().push(command_id.to_owned());
        }
    }

    struct TokenSpyPlugin {
        id: &'static str,
        fail_activate: bool,
        captured_handle: Rc<RefCell<Option<PluginHandle>>>,
    }
    impl WorkbenchPlugin for TokenSpyPlugin {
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
                dependencies: &[],
                activation: ActivationPolicy::Startup,
                toggleable: true,
            }
        }
        fn on_activate(
            &self,
            registrar: &mut ActivePluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            *self.captured_handle.borrow_mut() = Some(registrar.handle());
            if self.fail_activate {
                return Err(PluginError::ActivateFailed("fail".to_owned()));
            }
            Ok(())
        }
    }

    let executed = Rc::new(RefCell::new(Vec::new()));
    let ok_handle_slot = Rc::new(RefCell::new(None));
    let fail_handle_slot = Rc::new(RefCell::new(None));
    let mut host = PluginHost::new();
    host.services()
        .provide::<ShellNavigatorKey>(Rc::new(SharedShellNavigator(Rc::new(SpyNavigator {
            executed: Rc::clone(&executed),
        }))));
    host.register(Rc::new(TokenSpyPlugin {
        id: "p.token_ok",
        fail_activate: false,
        captured_handle: Rc::clone(&ok_handle_slot),
    }));
    host.register(Rc::new(TokenSpyPlugin {
        id: "p.token_fail",
        fail_activate: true,
        captured_handle: Rc::clone(&fail_handle_slot),
    }));

    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        let ok_handle = ok_handle_slot.borrow().clone().unwrap();
        let fail_handle = fail_handle_slot.borrow().clone().unwrap();

        assert!(ok_handle.is_active());
        assert!(!fail_handle.is_active());

        ok_handle.execute_command("p.token_ok.run", cx);
        fail_handle.execute_command("p.token_fail.run", cx);
        assert_eq!(*executed.borrow(), vec!["p.token_ok.run"]);

        assert!(host.deactivate_plugin("p.token_ok", cx));
        assert!(!ok_handle.is_active());
        ok_handle.execute_command("p.token_ok.stale", cx);
        assert_eq!(*executed.borrow(), vec!["p.token_ok.run"]);
    });
}
