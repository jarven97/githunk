use super::*;
use gpui_kit::IntoElement as _;

struct DepPlugin {
    id: &'static str,
    deps: &'static [&'static str],
    activation: ActivationPolicy,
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
            version: "0.0.1",
            dependencies: self.deps,
            activation: self.activation,
            toggleable: true,
        }
    }
}

#[gpui_kit::test]
fn transitive_lazy_dependencies_activate_in_order(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut host = PluginHost::new();
        host.register(Rc::new(DepPlugin {
            id: "dep_c",
            deps: &[],
            activation: ActivationPolicy::OnCommand("dep_c.open"),
        }));
        host.register(Rc::new(DepPlugin {
            id: "dep_b",
            deps: &["dep_c"],
            activation: ActivationPolicy::OnCommand("dep_b.open"),
        }));
        host.register(Rc::new(DepPlugin {
            id: "dep_a",
            deps: &["dep_b"],
            activation: ActivationPolicy::OnCommand("dep_a.open"),
        }));
        host.mount_all(cx).unwrap();
        assert_eq!(host.status("dep_c"), Some(&PluginStatus::Mounted));
        assert_eq!(host.status("dep_b"), Some(&PluginStatus::Mounted));
        assert_eq!(host.status("dep_a"), Some(&PluginStatus::Mounted));

        assert!(host.activate_plugin("dep_a", cx).unwrap());
        assert_eq!(host.status("dep_c"), Some(&PluginStatus::Active));
        assert_eq!(host.status("dep_b"), Some(&PluginStatus::Active));
        assert_eq!(host.status("dep_a"), Some(&PluginStatus::Active));
    });
}

#[gpui_kit::test]
fn self_dependency_and_cyclic_lazy_activation_fail_cleanly(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut host = PluginHost::new();
        host.register(Rc::new(DepPlugin {
            id: "self_dep",
            deps: &["self_dep"],
            activation: ActivationPolicy::OnCommand("self_dep.open"),
        }));
        let _ = host.mount_plugin("self_dep", cx);
        assert!(matches!(
            host.status("self_dep"),
            Some(PluginStatus::Failed(_))
        ));

        let mut cyc = PluginHost::new();
        cyc.register(Rc::new(DepPlugin {
            id: "cyc_a",
            deps: &["cyc_b"],
            activation: ActivationPolicy::OnCommand("cyc_a.open"),
        }));
        cyc.register(Rc::new(DepPlugin {
            id: "cyc_b",
            deps: &["cyc_a"],
            activation: ActivationPolicy::OnCommand("cyc_b.open"),
        }));
        cyc.mount_all(cx).unwrap();
        assert!(matches!(cyc.status("cyc_a"), Some(PluginStatus::Failed(_))));
        assert!(matches!(cyc.status("cyc_b"), Some(PluginStatus::Failed(_))));
    });
}

struct OverwriteStaticPlugin {
    fail_on_activate: bool,
}

impl WorkbenchPlugin for OverwriteStaticPlugin {
    fn id(&self) -> &'static str {
        "overwrite_test"
    }

    fn display_name(&self) -> String {
        "Overwrite Test".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "overwrite_test",
            display_name: "Overwrite Test",
            version: "0.0.1",
            dependencies: &[],
            activation: ActivationPolicy::OnCommand("overwrite.cmd"),
            toggleable: true,
        }
    }

    fn on_mount(&self, reg: &mut PluginRegistrar<'_>, _cx: &mut App) -> Result<(), PluginError> {
        reg.register_shortcut(PluginShortcutSpec {
            plugin_id: "",
            command_id: "overwrite.cmd".to_owned(),
            category: LocalizedText::Plain("Tools".to_owned()),
            label: LocalizedText::Plain("Static".to_owned()),
            default_keybinding: Some(KeybindingSpec::new(
                "ctrl-shift-a",
                KeybindingContext::Global,
            )),
            context: KeybindingContext::Global,
        });
        reg.register_view(ViewContribution::new(
            "overwrite.view",
            ViewSlot::InspectorSection,
            "Static View",
            gpui_kit::assets::IconName::Sparkles,
            Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
        ));
        Ok(())
    }

    fn on_activate(
        &self,
        reg: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        reg.register_shortcut(PluginShortcutSpec {
            plugin_id: "",
            command_id: "overwrite.cmd".to_owned(),
            category: LocalizedText::Plain("Tools".to_owned()),
            label: LocalizedText::Plain("Runtime".to_owned()),
            default_keybinding: Some(KeybindingSpec::new(
                "ctrl-shift-b",
                KeybindingContext::Global,
            )),
            context: KeybindingContext::Global,
        });
        reg.register_view(
            ViewContribution::new(
                "overwrite.view",
                ViewSlot::InspectorSection,
                "Runtime View",
                gpui_kit::assets::IconName::Sparkles,
                Rc::new(|_, _, _| gpui_kit::div().into_any_element()),
            )
            .with_order(2),
        );
        if self.fail_on_activate {
            return Err(PluginError::ActivateFailed("boom".to_owned()));
        }
        Ok(())
    }
}

#[gpui_kit::test]
fn static_overwrite_restores_on_deactivate_and_failed_activate(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let mut host = PluginHost::new();
        host.register(Rc::new(OverwriteStaticPlugin {
            fail_on_activate: false,
        }));
        host.mount_all(cx).unwrap();

        assert!(host.activate_plugin("overwrite_test", cx).unwrap());
        assert_eq!(
            host.shortcuts()[0]
                .default_keybinding
                .as_ref()
                .map(|k| k.keystroke.as_str()),
            Some("ctrl-shift-b")
        );
        assert_eq!(
            host.views_for_slot(ViewSlot::InspectorSection)[0].title,
            "Runtime View"
        );

        assert!(host.deactivate_plugin("overwrite_test", cx));
        assert_eq!(
            host.shortcuts()[0]
                .default_keybinding
                .as_ref()
                .map(|k| k.keystroke.as_str()),
            Some("ctrl-shift-a")
        );
        assert_eq!(
            host.views_for_slot(ViewSlot::InspectorSection)[0].title,
            "Static View"
        );

        let mut fail_host = PluginHost::new();
        fail_host.register(Rc::new(OverwriteStaticPlugin {
            fail_on_activate: true,
        }));
        fail_host.mount_all(cx).unwrap();
        assert!(fail_host.activate_plugin("overwrite_test", cx).is_err());
        assert_eq!(
            fail_host.shortcuts()[0]
                .default_keybinding
                .as_ref()
                .map(|k| k.keystroke.as_str()),
            Some("ctrl-shift-a")
        );
        assert_eq!(
            fail_host
                .views
                .iter()
                .find(|v| v.id == "overwrite.view")
                .map(|v| v.title.as_str()),
            Some("Static View")
        );
        assert!(
            fail_host
                .views_for_slot(ViewSlot::InspectorSection)
                .is_empty(),
            "failed plugin views are hidden by views_for_slot"
        );
    });
}

struct CollisionCmdProvider {
    cmd_id: &'static str,
    title: &'static str,
}

impl CommandProvider for CollisionCmdProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        vec![CommandSpec::dynamic(
            self.cmd_id,
            "Test",
            self.title,
            gpui_kit::assets::IconName::Terminal,
        )]
    }

    fn execute(&self, _id: &str, _ctx: PluginContext, _window: &mut Window, _cx: &mut App) -> bool {
        true
    }
}

#[gpui_kit::test]
fn command_registry_blocks_cross_plugin_id_collision(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|_cx| {
        let host = PluginHost::new();
        let reg = host
            .services()
            .get::<CommandServiceKey>()
            .expect("command registry");
        reg.register_static_provider(
            "owner_a",
            Rc::new(CollisionCmdProvider {
                cmd_id: "shared.id",
                title: "From A",
            }),
        );
        reg.register_static_provider(
            "owner_b",
            Rc::new(CollisionCmdProvider {
                cmd_id: "shared.id",
                title: "From B",
            }),
        );
        let app_host: Arc<dyn githunk_platform::AppHost> = Arc::new(githunk_platform::NoopAppHost);
        let router: Rc<dyn githunk_backend::BackendRouter> = Rc::new(
            githunk_backend::CompositeBackendRouter::new(RepoOrigin::Local),
        );
        let ctx = PluginReadContext {
            active_repo: None,
            host: &app_host,
            router: &router,
            services: host.services().read_view(),
            settings: host.settings_store().read_view("owner_a"),
            menu_context: PluginMenuContext::default(),
        };
        let specs = reg.collect_commands(&ctx, host.settings_store(), |_, _| true);
        let matching: Vec<_> = specs.iter().filter(|s| s.id == "shared.id").collect();
        assert_eq!(matching.len(), 1);
        assert_eq!(matching[0].label, "From A");
    });
}
