use super::*;

#[test]
fn pet_plugin_exposes_manifest_and_settings_roundtrip() {
    let plugin = PetPlugin::new();
    assert_eq!(plugin.id(), PetPlugin::ID);
    assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);

    let store = Rc::new(githunk_plugin_api::PluginSettingsStore::default()).scoped(PetPlugin::ID);
    let settings = PetSettings {
        species: PetSpecies::Fox,
        nickname: "Mochi".to_owned(),
        habitat: PetHabitatMode::FreeRoam,
        quiet_mode: true,
        ..Default::default()
    };
    save_pet_settings(&store, &settings);

    let loaded = load_pet_settings(&store);
    assert_eq!(loaded.species, PetSpecies::Fox);
    assert_eq!(loaded.nickname, "Mochi");
    assert_eq!(loaded.habitat, PetHabitatMode::FreeRoam);
    assert!(loaded.quiet_mode);
}

#[gpui_kit::test]
fn pet_plugin_skips_activation_when_species_none_and_cleans_up_on_deactivate(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut host = githunk_plugin_api::PluginHost::new();
    let store = host.settings_store().scoped(PetPlugin::ID);
    let initial = PetSettings {
        species: PetSpecies::None,
        ..Default::default()
    };
    save_pet_settings(&store, &initial);

    host.register(Rc::new(PetPlugin::new()));
    cx.update(|cx| {
        host.mount_all(cx).unwrap();
    });
    assert_eq!(
        host.status(PetPlugin::ID),
        Some(&githunk_plugin_api::PluginStatus::Disabled)
    );
    assert!(!host.services().has::<PetRuntimeServiceKey>());
    assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
    assert_eq!(host.settings_page_header_views().len(), 1);

    // Activating while species is still None is rejected by should_activate.
    cx.update(|cx| {
        assert!(!host.activate_plugin(PetPlugin::ID, cx).unwrap());
    });
    assert_eq!(
        host.status(PetPlugin::ID),
        Some(&githunk_plugin_api::PluginStatus::Disabled)
    );

    // Selecting a visible species allows explicit activation.
    save_pet_settings(
        &store,
        &PetSettings {
            species: PetSpecies::Fox,
            ..Default::default()
        },
    );
    cx.update(|cx| {
        assert!(host.activate_plugin(PetPlugin::ID, cx).unwrap());
    });
    assert_eq!(
        host.status(PetPlugin::ID),
        Some(&githunk_plugin_api::PluginStatus::Active)
    );
    assert!(host.services().has::<PetRuntimeServiceKey>());
    assert_eq!(host.views_for_slot(ViewSlot::StatusBarWidget).len(), 1);
    assert_eq!(host.views_for_slot(ViewSlot::ActivityExtraCard).len(), 1);

    cx.update(|cx| {
        assert!(host.deactivate_plugin(PetPlugin::ID, cx));
    });
    assert_eq!(
        host.status(PetPlugin::ID),
        Some(&githunk_plugin_api::PluginStatus::Disabled)
    );
    assert!(!host.services().has::<PetRuntimeServiceKey>());
    assert!(host.views_for_slot(ViewSlot::StatusBarWidget).is_empty());
    assert!(host.views_for_slot(ViewSlot::ActivityExtraCard).is_empty());
    assert_eq!(host.settings_page_header_views().len(), 1);
}

#[gpui_kit::test]
fn pet_plugin_attaches_and_detaches_overlay_on_host_toggle(cx: &mut gpui_kit::TestAppContext) {
    use std::cell::RefCell;

    use githunk_plugin_api::{WindowOverlay, WindowOverlayHost, WindowOverlayHostKey};
    use gpui_kit::{App, EntityId, WindowHandle};

    struct MockOverlayHost {
        attached: RefCell<Option<EntityId>>,
    }

    impl WindowOverlayHost for MockOverlayHost {
        fn main_window(&self) -> Option<WindowHandle<gpui_kit::base::Root>> {
            None
        }

        fn overlay_id(&self, _cx: &App) -> Option<EntityId> {
            *self.attached.borrow()
        }

        fn attach_overlay(&self, overlay: Rc<dyn WindowOverlay>, _cx: &mut App) {
            *self.attached.borrow_mut() = Some(overlay.overlay_id());
        }

        fn detach_overlay(&self, _cx: &mut App) {
            *self.attached.borrow_mut() = None;
        }
    }

    let mut host = githunk_plugin_api::PluginHost::new();
    let overlay_host = Rc::new(MockOverlayHost {
        attached: RefCell::new(None),
    });
    host.services()
        .provide_protected::<WindowOverlayHostKey>(overlay_host.clone());
    host.register(Rc::new(PetPlugin::new()));

    cx.update(|cx| {
        host.mount_all(cx).unwrap();
        let pet = host
            .services()
            .get::<PetRuntimeServiceKey>()
            .expect("PetPlugin must publish PetRuntimeService when active");
        assert_eq!(
            overlay_host.overlay_id(cx),
            Some(pet.controller.entity_id())
        );

        assert!(host.deactivate_plugin(PetPlugin::ID, cx));
        assert_eq!(overlay_host.overlay_id(cx), None);
        assert!(host.services().get::<PetRuntimeServiceKey>().is_none());

        assert!(host.activate_plugin(PetPlugin::ID, cx).unwrap());
        let pet = host
            .services()
            .get::<PetRuntimeServiceKey>()
            .expect("re-activated PetPlugin must re-publish PetRuntimeService");
        assert_eq!(
            overlay_host.overlay_id(cx),
            Some(pet.controller.entity_id())
        );
    });
}
