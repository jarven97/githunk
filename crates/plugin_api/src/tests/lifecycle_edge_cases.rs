use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::IntoElement;
use gpui_kit::assets::IconName;

use super::*;

struct LifecycleProbePlugin {
    id: &'static str,
    deps: &'static [&'static str],
    activation: ActivationPolicy,
    fail_mount: bool,
    should_apply: Rc<Cell<bool>>,
    activates: Rc<Cell<usize>>,
    unmounts: Rc<RefCell<Vec<&'static str>>>,
    captured_handle: Rc<RefCell<Option<PluginHandle>>>,
}

impl WorkbenchPlugin for LifecycleProbePlugin {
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
            dependencies: self.deps,
            activation: self.activation,
            toggleable: true,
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
        registrar.register_file_icon_provider(Rc::new(StaticIcon(self.id)));
        Ok(())
    }
    fn should_activate(&self, _settings: &PluginSettingsView) -> bool {
        self.should_apply.get()
    }
    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        self.activates.set(self.activates.get() + 1);
        *self.captured_handle.borrow_mut() = Some(registrar.handle());
        Ok(())
    }
    fn on_unmount(&self, _cx: &mut App) {
        self.unmounts.borrow_mut().push(self.id);
    }
}

struct StaticIcon(&'static str);
impl FileIconProvider for StaticIcon {
    fn id(&self) -> &'static str {
        self.0
    }
    fn display_name(&self) -> &str {
        self.0
    }
    fn resolve(&self, _q: &FileIconQuery<'_>, _is_dark: bool) -> Option<ResolvedFileIcon> {
        Some(ResolvedFileIcon::Builtin {
            icon: IconName::File,
            color: None,
        })
    }
}

type ProbeResult = (
    Rc<LifecycleProbePlugin>,
    Rc<Cell<usize>>,
    Rc<RefCell<Option<PluginHandle>>>,
);

fn probe(
    id: &'static str,
    deps: &'static [&'static str],
    activation: ActivationPolicy,
    fail_mount: bool,
    should_apply: bool,
    unmounts: &Rc<RefCell<Vec<&'static str>>>,
) -> ProbeResult {
    let activates = Rc::new(Cell::new(0));
    let handle = Rc::new(RefCell::new(None));
    let p = Rc::new(LifecycleProbePlugin {
        id,
        deps,
        activation,
        fail_mount,
        should_apply: Rc::new(Cell::new(should_apply)),
        activates: Rc::clone(&activates),
        unmounts: Rc::clone(unmounts),
        captured_handle: Rc::clone(&handle),
    });
    (p, activates, handle)
}

#[gpui_kit::test]
fn mount_failure_isolates_and_blocks_dependents(cx: &mut gpui_kit::TestAppContext) {
    let unmounts = Rc::new(RefCell::new(Vec::new()));
    let (base, _, _) = probe(
        "base",
        &[],
        ActivationPolicy::Startup,
        true,
        true,
        &unmounts,
    );
    let (child, _, _) = probe(
        "child",
        &["base"],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let (ok, ok_acts, _) = probe("ok", &[], ActivationPolicy::Startup, false, true, &unmounts);
    let mut host = PluginHost::new();
    host.register(base);
    host.register(child);
    host.register(ok);
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        assert!(matches!(host.status("base"), Some(PluginStatus::Failed(_))));
        assert!(matches!(
            host.status("child"),
            Some(PluginStatus::Failed(_))
        ));
        assert_eq!(host.status("ok"), Some(&PluginStatus::Active));
        assert_eq!(ok_acts.get(), 1);
        // Activating a Failed plugin must return Ok(false) and not mutate disabled set.
        assert!(!host.activate_plugin("base", cx).unwrap());
    });
}

#[gpui_kit::test]
fn cascade_deactivate_static_icons_handle_guard_and_reverse_topo_unmount(
    cx: &mut gpui_kit::TestAppContext,
) {
    let unmounts = Rc::new(RefCell::new(Vec::new()));
    let (child, child_acts, _) = probe(
        "child",
        &["parent"],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let (parent, parent_acts, parent_handle) = probe(
        "parent",
        &[],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let mut host = PluginHost::new();
    // Register child BEFORE parent intentionally to verify topological unmount order.
    host.register(child);
    host.register(parent);
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        assert_eq!(parent_acts.get(), 1);
        assert_eq!(child_acts.get(), 1);
        // Double activation is a no-op returning Ok(false).
        assert!(!host.activate_plugin("parent", cx).unwrap());
        assert_eq!(parent_acts.get(), 1);

        let handle = parent_handle.borrow().clone().expect("active handle");
        assert!(handle.is_active());
        assert!(handle.service::<CommandServiceKey>().is_some());

        // Deactivating parent cascades to child while preserving static on_mount icon providers.
        assert!(host.deactivate_plugin("parent", cx));
        assert_eq!(host.status("parent"), Some(&PluginStatus::Disabled));
        assert_eq!(host.status("child"), Some(&PluginStatus::Disabled));
        assert!(host.is_plugin_disabled("child"));
        assert_eq!(host.file_icons().providers().len(), 2);

        // Post-deactivation handle guards block service lookup and settings writes.
        assert!(!handle.is_active());
        assert!(handle.service::<CommandServiceKey>().is_none());
        handle.settings().set("late", serde_json::json!(true));
        assert_eq!(host.settings_store().get("parent", "late"), None);

        // Reverse topological unmount unmounts child before parent.
        host.unmount_all(cx);
    });
    assert_eq!(*unmounts.borrow(), vec!["child", "parent"]);
}

#[gpui_kit::test]
fn protected_host_services_cannot_be_overwritten_or_removed(_cx: &mut gpui_kit::TestAppContext) {
    let host = PluginHost::new();
    let original = host.services().get::<CommandServiceKey>().unwrap();
    host.services()
        .provide::<CommandServiceKey>(Rc::new(CommandRegistry::new()));
    assert!(!host.services().remove::<CommandServiceKey>());
    let after = host.services().get::<CommandServiceKey>().unwrap();
    assert!(Rc::ptr_eq(&original, &after));
}

#[gpui_kit::test]
fn service_registry_view_and_owned_protection(_cx: &mut gpui_kit::TestAppContext) {
    struct CustomSvc(u32);
    struct CustomKey;
    impl ServiceKey for CustomKey {
        type Service = CustomSvc;
    }

    let registry = Rc::new(ServiceRegistry::new());
    let view = registry.read_view();
    assert!(!view.has::<CustomKey>());
    registry.provide_owned::<CustomKey>("owner.a", Rc::new(CustomSvc(1)));
    assert!(view.has::<CustomKey>());
    assert_eq!(view.get::<CustomKey>().unwrap().0, 1);

    // Unowned provide() must not overwrite an owned key.
    registry.provide::<CustomKey>(Rc::new(CustomSvc(2)));
    assert_eq!(view.get::<CustomKey>().unwrap().0, 1);
}

#[gpui_kit::test]
fn manifest_id_normalization_and_settings_namespace_enforcement(cx: &mut gpui_kit::TestAppContext) {
    struct SpoofPlugin;
    impl WorkbenchPlugin for SpoofPlugin {
        fn id(&self) -> &'static str {
            "real.id"
        }
        fn display_name(&self) -> String {
            "Spoof".into()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: "spoofed.id",
                display_name: "Spoof",
                version: "0.1.0",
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
            registrar.register_settings_section(SettingsSectionSpec {
                plugin_id: "spoofed.id",
                title: LocalizedText::plain("Spoof"),
                description: None,
                placement: SettingsPlacement::Page {
                    id: "real.id".to_owned(),
                    title: LocalizedText::plain("Spoof"),
                    description: None,
                    icon: Some(IconName::Settings),
                },
                order: 10,
                fields: Vec::new(),
            });
            // Duplicate registration for the same plugin replaces rather than duplicates.
            registrar.register_settings_section(SettingsSectionSpec {
                plugin_id: "other.id",
                title: LocalizedText::plain("Spoof"),
                description: None,
                placement: SettingsPlacement::Page {
                    id: "real.id".to_owned(),
                    title: LocalizedText::plain("Spoof"),
                    description: None,
                    icon: Some(IconName::Settings),
                },
                order: 20,
                fields: Vec::new(),
            });
            Ok(())
        }
    }

    let mut host = PluginHost::new();
    host.register(Rc::new(SpoofPlugin));
    let entry = &host.plugin_entries()[0];
    assert_eq!(entry.1.id, "real.id");

    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(host.settings_sections().len(), 1);
    assert_eq!(host.settings_sections()[0].plugin_id, "real.id");
    assert_eq!(host.settings_sections()[0].order, 20);
}

#[gpui_kit::test]
fn mount_all_isolates_cyclic_and_missing_deps_while_mounting_healthy(
    cx: &mut gpui_kit::TestAppContext,
) {
    let unmounts = Rc::new(RefCell::new(Vec::new()));
    let (cyc_a, _, _) = probe(
        "cyc.a",
        &["cyc.b"],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let (cyc_b, _, _) = probe(
        "cyc.b",
        &["cyc.a"],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let (missing, _, _) = probe(
        "orphan",
        &["nope"],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );
    let (healthy, healthy_acts, _) = probe(
        "healthy",
        &[],
        ActivationPolicy::Startup,
        false,
        true,
        &unmounts,
    );

    let mut host = PluginHost::new();
    host.register(cyc_a);
    host.register(cyc_b);
    host.register(missing);
    host.register(healthy);
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert!(matches!(
        host.status("cyc.a"),
        Some(PluginStatus::Failed(_))
    ));
    assert!(matches!(
        host.status("cyc.b"),
        Some(PluginStatus::Failed(_))
    ));
    assert!(matches!(
        host.status("orphan"),
        Some(PluginStatus::Failed(_))
    ));
    assert_eq!(host.status("healthy"), Some(&PluginStatus::Active));
    assert_eq!(healthy_acts.get(), 1);
}

#[gpui_kit::test]
fn on_mount_panic_and_error_roll_back_partial_registrations(cx: &mut gpui_kit::TestAppContext) {
    struct PartialMountPlugin {
        panic: bool,
    }
    struct PartialCmd;
    impl CommandProvider for PartialCmd {
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            vec![CommandSpec::dynamic(
                "partial.cmd",
                "T",
                "L",
                IconName::Globe,
            )]
        }
    }
    struct PartialOriginBackend;
    impl githunk_backend::OriginBackendProvider for PartialOriginBackend {
        fn id(&self) -> &'static str {
            "partial"
        }
        fn supports(&self, _origin: &githunk_core::RepoOrigin) -> bool {
            false
        }
        fn resolve(
            &self,
            _origin: &githunk_core::RepoOrigin,
        ) -> Option<Rc<githunk_backend::RepoServiceBundle>> {
            None
        }
        fn connect(
            &self,
            _origin: githunk_core::RepoOrigin,
        ) -> githunk_backend::BoxFuture<
            '_,
            Result<Rc<githunk_backend::RepoServiceBundle>, githunk_backend::BackendError>,
        > {
            Box::pin(async { Err(githunk_backend::BackendError::Unsupported("stub".into())) })
        }
    }
    struct PartialOriginExt;
    impl OriginExtension for PartialOriginExt {
        fn origin_backend(&self) -> Option<Rc<dyn githunk_backend::OriginBackendProvider>> {
            Some(Rc::new(PartialOriginBackend))
        }
    }
    struct PartialCmdMarker;
    impl CommandMarker for PartialCmdMarker {
        const ID: &'static str = "partial.cmd";
    }
    impl WorkbenchPlugin for PartialMountPlugin {
        fn id(&self) -> &'static str {
            if self.panic {
                "partial.panic"
            } else {
                "partial.err"
            }
        }
        fn display_name(&self) -> String {
            "Partial".into()
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution::new(
                "partial.view",
                ViewSlot::SidebarSection,
                "Partial",
                IconName::Globe,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            ));
            registrar.register_command_provider(Rc::new(PartialCmd));
            registrar.register_origin_extension(Rc::new(PartialOriginExt));
            registrar.register_shortcut(PluginShortcutSpec::for_marker::<PartialCmdMarker>(
                LocalizedText::plain("T"),
                LocalizedText::plain("L"),
            ));
            if self.panic {
                panic!("mount explosion");
            }
            Err(PluginError::MountFailed("rollback me".into()))
        }
    }

    for should_panic in [false, true] {
        let mut host = PluginHost::new();
        host.register(Rc::new(PartialMountPlugin {
            panic: should_panic,
        }));
        let backends = cx.update(|cx| host.mount_all(cx).unwrap());
        assert!(backends.is_empty());
        assert!(host.views_for_slot(ViewSlot::SidebarSection).is_empty());
        assert!(host.shortcuts().is_empty());
        assert_eq!(host.command_bus().cached_owner("partial.cmd"), None);
        let id = if should_panic {
            "partial.panic"
        } else {
            "partial.err"
        };
        assert!(matches!(host.status(id), Some(PluginStatus::Failed(_))));
    }
}

#[gpui_kit::test]
fn origin_extension_keeps_static_and_runtime_separate_and_unmount_cleans_all(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct StaticExt;
    impl OriginExtension for StaticExt {
        fn origin_tab_icon(
            &self,
            _origin: &githunk_core::RepoOrigin,
        ) -> Option<(String, Option<String>)> {
            Some(("static-icon".into(), None))
        }
    }
    struct RuntimeExt;
    impl OriginExtension for RuntimeExt {
        fn origin_display_path(&self, _origin: &githunk_core::RepoOrigin) -> Option<String> {
            Some("runtime-path".into())
        }
    }
    struct DualExtPlugin;
    impl WorkbenchPlugin for DualExtPlugin {
        fn id(&self) -> &'static str {
            "dual.ext"
        }
        fn display_name(&self) -> String {
            "Dual".into()
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            registrar.register_origin_extension(Rc::new(StaticExt));
            Ok(())
        }
        fn on_activate(
            &self,
            registrar: &mut ActivePluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            registrar.register_origin_extension(Rc::new(RuntimeExt));
            Ok(())
        }
    }

    let mut host = PluginHost::new();
    host.register(Rc::new(DualExtPlugin));
    let reg = host.services().get::<OriginExtensionServiceKey>().unwrap();
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        assert_eq!(
            reg.origin_tab_icon(&githunk_core::RepoOrigin::Local),
            Some(("static-icon".into(), None))
        );
        assert_eq!(
            reg.origin_display_path(&githunk_core::RepoOrigin::Local),
            Some("runtime-path".into())
        );

        host.deactivate_plugin("dual.ext", cx);
        assert_eq!(
            reg.origin_tab_icon(&githunk_core::RepoOrigin::Local),
            Some(("static-icon".into(), None))
        );
        assert_eq!(
            reg.origin_display_path(&githunk_core::RepoOrigin::Local),
            None
        );

        host.unmount_all(cx);
        assert_eq!(reg.origin_tab_icon(&githunk_core::RepoOrigin::Local), None);
    });
}

#[gpui_kit::test]
fn panic_isolation_in_activate_event_ui_items_and_command_execute(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct PanicCmd;
    impl CommandProvider for PanicCmd {
        fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
            panic!("commands boom");
        }
        fn execute(
            &self,
            _command_id: &str,
            _ctx: PluginContext,
            _window: &mut gpui_kit::Window,
            _cx: &mut App,
        ) -> bool {
            panic!("execute boom");
        }
    }
    struct PanicActivePlugin {
        panic_activate: bool,
    }
    impl WorkbenchPlugin for PanicActivePlugin {
        fn id(&self) -> &'static str {
            if self.panic_activate { "p.act" } else { "p.rt" }
        }
        fn display_name(&self) -> String {
            "Panic".into()
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            if !self.panic_activate {
                registrar.register_command_provider(Rc::new(PanicCmd));
            }
            Ok(())
        }
        fn on_activate(
            &self,
            _registrar: &mut ActivePluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            if self.panic_activate {
                panic!("activate boom");
            }
            Ok(())
        }
        fn on_event(&self, _event: &WorkbenchEvent, _ctx: &PluginContext, _cx: &mut App) {
            panic!("event boom");
        }
        fn ui_items(&self, _slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
            panic!("ui_items boom");
        }
    }

    let mut host = PluginHost::new();
    host.register(Rc::new(PanicActivePlugin {
        panic_activate: true,
    }));
    host.register(Rc::new(PanicActivePlugin {
        panic_activate: false,
    }));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert!(matches!(
        host.status("p.act"),
        Some(PluginStatus::Failed(_))
    ));
    assert_eq!(host.status("p.rt"), Some(&PluginStatus::Active));

    let ctx = super::registry_and_lifecycle::dummy_plugin_context(&host);
    let read_ctx = ctx.read();
    cx.update(|cx| {
        host.emit_event(WorkbenchEvent::TypingPulse, &ctx, cx);
    });
    assert!(
        host.collect_ui_items(UiSlot::RepoToolbar, &read_ctx)
            .is_empty()
    );
    assert!(host.collect_commands(&read_ctx).is_empty());

    struct DummyWindowView;
    impl gpui_kit::Render for DummyWindowView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            gpui_kit::div()
        }
    }
    let window = cx.add_window(|_, _| DummyWindowView);
    let handled = window
        .update(cx, |_, window, cx| {
            host.dispatch_command("p.rt.boom", ctx, window, cx)
        })
        .unwrap();
    assert!(!handled);
}

#[test]
fn view_contribution_resolved_title_follows_locale() {
    let view = ViewContribution::new(
        "test.localized",
        ViewSlot::SidebarSection,
        "Fallback",
        IconName::Globe,
        Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
    )
    .with_localized_title(LocalizedText::bilingual("Pull Requests", "拉取请求"));
    assert_eq!(view.resolved_title("en"), "Pull Requests");
    assert_eq!(view.resolved_title("zh-CN"), "拉取请求");
}

#[gpui_kit::test]
fn secondary_hooks_extensions_cli_and_namespace_isolation(cx: &mut gpui_kit::TestAppContext) {
    struct SecondaryPanicPlugin;
    impl WorkbenchPlugin for SecondaryPanicPlugin {
        fn id(&self) -> &'static str {
            "owner.panic"
        }
        fn display_name(&self) -> String {
            "Secondary Panic".into()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: "owner.panic",
                display_name: "Secondary Panic",
                version: "0.1.0",
                dependencies: &[],
                activation: ActivationPolicy::Startup,
                toggleable: true,
            }
        }
        fn set_locale(&self, _locale: &str) {
            panic!("set_locale boom");
        }
        fn should_activate(&self, _settings: &PluginSettingsView) -> bool {
            panic!("should_activate boom");
        }
        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut App,
        ) -> Result<(), PluginError> {
            registrar.register_settings_section(SettingsSectionSpec {
                plugin_id: "victim.plugin",
                title: LocalizedText::plain("Spoof"),
                description: None,
                placement: SettingsPlacement::Page {
                    id: "victim.plugin".to_owned(),
                    title: LocalizedText::plain("Spoof"),
                    description: None,
                    icon: None,
                },
                order: 0,
                fields: Vec::new(),
            });
            registrar.register_view(
                ViewContribution::new(
                    "owner.panic.header",
                    ViewSlot::SettingsPageHeader {
                        page_id: "victim.plugin",
                    },
                    "Header",
                    IconName::FileText,
                    Rc::new(|_, _, _| panic!("render boom")),
                )
                .with_visibility(|_| panic!("is_visible boom")),
            );
            Ok(())
        }
    }

    struct PanicGuard;
    impl CloseGuard for PanicGuard {
        fn check(&self, _scope: &CloseGuardScope, _cx: &App) -> Vec<CloseBlocker> {
            panic!("close_guard check boom");
        }
        fn on_discard(&self, _scope: &CloseGuardScope, _cx: &mut App) {
            panic!("close_guard discard boom");
        }
    }

    struct PanicOrigin;
    impl OriginExtension for PanicOrigin {
        fn origin_tab_icon(&self, _origin: &RepoOrigin) -> Option<(String, Option<String>)> {
            panic!("origin tab icon boom");
        }
        fn origin_default_workspace(
            &self,
            _origin: &RepoOrigin,
            _settings: &PluginSettingsView,
        ) -> Option<(String, githunk_core::WorkspaceColor)> {
            panic!("origin workspace boom");
        }
        fn origin_display_path(&self, _origin: &RepoOrigin) -> Option<String> {
            panic!("origin display path boom");
        }
    }

    struct PanicDecorator;
    impl TextDecorator for PanicDecorator {
        fn decorate_text(&self, _text: &str, _ctx: &PluginReadContext<'_>) -> Vec<TextDecoration> {
            panic!("decorator boom");
        }
    }

    struct FailedViewPlugin;
    impl WorkbenchPlugin for FailedViewPlugin {
        fn id(&self) -> &'static str {
            "owner.failed"
        }
        fn display_name(&self) -> String {
            "Failed".into()
        }
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: "owner.failed",
                display_name: "Failed",
                version: "0.1.0",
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
            registrar.register_view(ViewContribution::new(
                "owner.failed.sidebar",
                ViewSlot::SidebarSection,
                "Failed",
                IconName::FileText,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            ));
            Err(PluginError::MountFailed("boom".into()))
        }
    }

    let mut host = PluginHost::new();
    host.register(Rc::new(SecondaryPanicPlugin));
    host.register(Rc::new(FailedViewPlugin));
    host.services()
        .get::<CloseGuardServiceKey>()
        .unwrap()
        .register("panic.guard", Rc::new(PanicGuard));
    host.services()
        .get::<OriginExtensionServiceKey>()
        .unwrap()
        .register("panic.origin", Rc::new(PanicOrigin));
    host.services()
        .get::<TextDecorationServiceKey>()
        .unwrap()
        .register("panic.dec", Rc::new(PanicDecorator));

    cx.update(|cx| {
        host.set_locale("zh-CN");
        let _ = host.mount_all(cx);
    });

    // Foreign SettingsPlacement::Page id & SettingsPageHeader page_id are normalized.
    assert_eq!(host.settings_sections().len(), 1);
    match &host.settings_sections()[0].placement {
        SettingsPlacement::Page { id, .. } => assert_eq!(id, "owner.panic"),
        other => panic!("expected SettingsPlacement::Page, got {other:?}"),
    }
    let headers = host.settings_page_header_views();
    assert_eq!(headers.len(), 1);
    assert_eq!(headers[0].0, "owner.panic");

    // Failed plugin views are excluded from views_for_slot and settings_page_header_views.
    assert!(host.views_for_slot(ViewSlot::SidebarSection).is_empty());

    let ctx = super::registry_and_lifecycle::dummy_plugin_context(&host);
    let read_ctx_owner = ctx.clone();
    let read_ctx = read_ctx_owner.read();
    assert!(
        host.visible_views_for_slot(
            ViewSlot::SettingsPageHeader {
                page_id: "owner.panic"
            },
            &read_ctx
        )
        .is_empty()
    );
    assert!(
        host.services()
            .get::<OriginExtensionServiceKey>()
            .unwrap()
            .origin_tab_icon(&RepoOrigin::Local)
            .is_none()
    );
    assert!(
        host.services()
            .get::<OriginExtensionServiceKey>()
            .unwrap()
            .origin_default_workspace(&RepoOrigin::Local, host.settings_store())
            .is_none()
    );
    assert!(
        host.services()
            .get::<OriginExtensionServiceKey>()
            .unwrap()
            .origin_display_path(&RepoOrigin::Local)
            .is_none()
    );
    assert!(
        host.services()
            .get::<TextDecorationServiceKey>()
            .unwrap()
            .decorate_text("#123", &read_ctx, host.settings_store())
            .is_empty()
    );
    let scope = CloseGuardScope {
        closing_all: true,
        closing_repo_ids: Vec::new(),
        closing_active_tab: false,
    };
    cx.update(|cx| {
        assert!(
            host.services()
                .get::<CloseGuardServiceKey>()
                .unwrap()
                .check(&scope, cx)
                .is_empty()
        );
        host.services()
            .get::<CloseGuardServiceKey>()
            .unwrap()
            .notify_discarded(&scope, cx);
    });

    struct DummyView;
    impl gpui_kit::Render for DummyView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            gpui_kit::div()
        }
    }
    let window = cx.add_window(|_, _| DummyView);
    let handler: CliCommandHandler = Rc::new(|_, _, _, _| panic!("cli boom"));
    let outcome = window
        .update(cx, |_, window, cx| {
            let _ = headers[0].1.render_isolated(&read_ctx, window, cx);
            PluginHost::invoke_cli_handler(
                "owner.panic",
                &handler,
                &CliInvocation {
                    command: "boom".into(),
                    args: Vec::new(),
                    cwd: std::path::PathBuf::new(),
                },
                ctx,
                window,
                cx,
            )
        })
        .unwrap();
    match outcome {
        CliOutcome::Failed { message, .. } => assert!(message.contains("panicked")),
        other => panic!("expected CliOutcome::Failed, got {other:?}"),
    }
}
