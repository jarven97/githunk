//! Microkernel [`WorkbenchPlugin`] implementation for the standalone Desktop
//! Pet plugin.

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{Local, NaiveDate};
use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, ActivitySummaryScope, ActivitySummaryServiceKey,
    ActivitySummarySnapshot, CommandMarker, GitOperationKind, LocalizedText, PluginContext,
    PluginError, PluginManifest, PluginRegistrar, PluginSettingsRead, PluginSettingsScope,
    PluginSettingsView, ServiceKey, ServiceRegistryView, SettingFieldKind, SettingFieldSpec,
    SettingKey, SettingOption, SettingsPlacement, SettingsSectionSpec, ShellNavigatorKey,
    ViewContribution, ViewSlot, WindowOverlay, WindowOverlayHostKey, WorkbenchEvent,
    WorkbenchPlugin, WorkspaceAlertState,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Selectable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Entity, Subscription, WindowId, div, px};

use crate::{
    PetActivityDay, PetActivityScope, PetActivitySummary, PetContextMenuHost, PetController,
    PetControllerEvent, PetFacing, PetFloatingWindowManager, PetGitEvent, PetGrowthCardView,
    PetGrowthSnapshot, PetHabitatMode, PetMotion, PetPreviewStageView, PetRepoAlertState,
    PetRoamOverlayView, PetSettings, PetSpecies, PetSpriteParams, PetStatusBarView, PetWanderZone,
    PetWindowOverlay, PetWorkspaceContext, compute_pet_growth, render_pet_canvas,
};

pub struct PetToggleVisibleCommand;
impl CommandMarker for PetToggleVisibleCommand {
    const ID: &'static str = "pet.toggle_visible";
}

pub struct PetToggleQuietCommand;
impl CommandMarker for PetToggleQuietCommand {
    const ID: &'static str = "pet.toggle_quiet";
}

pub struct PetToggleHabitatCommand;
impl CommandMarker for PetToggleHabitatCommand {
    const ID: &'static str = "pet.toggle_habitat";
}

pub struct PetWakeCommand;
impl CommandMarker for PetWakeCommand {
    const ID: &'static str = "pet.wake";
}

pub struct PetFeedTreatCommand;
impl CommandMarker for PetFeedTreatCommand {
    const ID: &'static str = "pet.feed_treat";
}

pub struct PetDoTrickCommand;
impl CommandMarker for PetDoTrickCommand {
    const ID: &'static str = "pet.do_trick";
}

pub struct PetRandomOutfitCommand;
impl CommandMarker for PetRandomOutfitCommand {
    const ID: &'static str = "pet.random_outfit";
}

pub struct PetPerimeterLapCommand;
impl CommandMarker for PetPerimeterLapCommand {
    const ID: &'static str = "pet.perimeter_lap";
}

pub struct PetThrowToyCommand;
impl CommandMarker for PetThrowToyCommand {
    const ID: &'static str = "pet.throw_toy";
}

pub struct PetToggleCursorChaseCommand;
impl CommandMarker for PetToggleCursorChaseCommand {
    const ID: &'static str = "pet.toggle_cursor_chase";
}

pub struct PetToggleFocus25Command;
impl CommandMarker for PetToggleFocus25Command {
    const ID: &'static str = "pet.toggle_focus_25";
}

pub struct PetOpenCardCommand;
impl CommandMarker for PetOpenCardCommand {
    const ID: &'static str = "pet.open_card";
}

pub struct PetQuietModeSetting;
impl SettingKey for PetQuietModeSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "quiet_mode";
    type Value = bool;
}

pub struct PetHabitatSetting;
impl SettingKey for PetHabitatSetting {
    const PLUGIN_ID: &'static str = PetPlugin::ID;
    const KEY: &'static str = "habitat";
    type Value = String;
}

/// Runtime GPUI entities owned by [`PetPlugin`] and exposed through
/// [`githunk_plugin_api::ServiceRegistry`] so platform shells (Desktop floating
/// window and Web DOM canvas host) can attach to the pet without coupling
/// `githunk-workbench` to `githunk-plugin-pet`.
pub struct PetRuntimeService {
    pub controller: Entity<PetController>,
    pub roam_overlay: Entity<PetRoamOverlayView>,
    pub status_bar: Entity<PetStatusBarView>,
    pub growth_card: Entity<PetGrowthCardView>,
    pub preview_stage: Entity<PetPreviewStageView>,
}

/// [`ServiceKey`] for retrieving [`PetRuntimeService`].
pub struct PetRuntimeServiceKey;
impl ServiceKey for PetRuntimeServiceKey {
    type Service = PetRuntimeService;
}

struct MountedPetState {
    runtime: Rc<PetRuntimeService>,
    services: ServiceRegistryView,
    context_menu_host: Entity<PetContextMenuHost>,
    floating_manager: Option<(WindowId, Entity<PetFloatingWindowManager>)>,
    #[cfg(target_family = "wasm")]
    web_canvas_host: Option<(WindowId, crate::web_canvas::WebPetCanvasRuntime)>,
    settings: PetSettings,
    growth: PetGrowthSnapshot,
    activity_summary: PetActivitySummary,
    _controller_subscription: Subscription,
}

impl MountedPetState {
    fn attach_to_host_window(&mut self, cx: &mut App) {
        let Some(overlay_host) = self.services.get::<WindowOverlayHostKey>() else {
            return;
        };
        let controller_id = self.runtime.controller.entity_id();
        if overlay_host.overlay_id(cx) != Some(controller_id) {
            let overlay: Rc<dyn WindowOverlay> = Rc::new(PetWindowOverlay::new(
                self.runtime.controller.clone(),
                self.runtime.roam_overlay.clone(),
                Some(self.context_menu_host.clone()),
            ));
            overlay_host.attach_overlay(overlay, cx);
        }
        #[cfg(target_family = "wasm")]
        if !overlay_host.is_embedded()
            && let Some(window_handle) = overlay_host.window_handle()
        {
            let win_id = window_handle.window_id();
            if !self
                .web_canvas_host
                .as_ref()
                .is_some_and(|(id, _)| *id == win_id)
            {
                self.web_canvas_host = crate::web_canvas::WebPetCanvasRuntime::mount(
                    window_handle,
                    self.runtime.controller.clone(),
                    self.runtime.roam_overlay.clone(),
                    self.context_menu_host.clone(),
                    cx,
                )
                .map(|runtime| (win_id, runtime));
            }
        }
        let Some(main_window) = overlay_host.main_window() else {
            return;
        };
        let main_window_id = main_window.window_id();
        if self
            .floating_manager
            .as_ref()
            .is_some_and(|(id, _)| *id == main_window_id)
        {
            return;
        }
        if let Some((_, old_manager)) = self.floating_manager.take() {
            old_manager.update(cx, |mgr, cx| mgr.close_and_detach(cx));
        }
        let manager = PetFloatingWindowManager::install(
            main_window,
            self.runtime.controller.clone(),
            self.runtime.roam_overlay.clone(),
            self.context_menu_host.clone(),
            cx,
        );
        self.floating_manager = Some((main_window_id, manager));
    }

    fn detach_from_host_window(&mut self, cx: &mut App) {
        #[cfg(target_family = "wasm")]
        {
            self.web_canvas_host = None;
        }
        if let Some((_, manager)) = self.floating_manager.take() {
            manager.update(cx, |mgr, cx| mgr.close_and_detach(cx));
        }
        if let Some(overlay_host) = self.services.get::<WindowOverlayHostKey>()
            && overlay_host.overlay_id(cx) == Some(self.runtime.controller.entity_id())
        {
            overlay_host.detach_overlay(cx);
        }
    }
}

/// Standalone [`WorkbenchPlugin`] owning Desktop Pet's controller, views,
/// settings page, commands, and Git/workbench event reactions.
#[derive(Default)]
pub struct PetPlugin {
    #[cfg(test)]
    observed_events: RefCell<Vec<String>>,
    mounted: Rc<RefCell<Option<MountedPetState>>>,
}

impl PetPlugin {
    pub const ID: &'static str = "pet";

    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the list of Git/workbench event names observed via `EventBus`.
    #[cfg(test)]
    pub fn observed_events(&self) -> Vec<String> {
        self.observed_events.borrow().clone()
    }
}

mod commands;
use commands::{PetActiveCommandProvider, PetStaticCommandProvider};

fn request_pet_activity_summary(
    services: &ServiceRegistryView,
    scope: PetActivityScope,
    cx: &mut App,
) {
    if let Some(svc) = services.get::<ActivitySummaryServiceKey>() {
        let api_scope = match scope {
            PetActivityScope::CurrentRepository => ActivitySummaryScope::CurrentRepository,
            PetActivityScope::AllRepositories => ActivitySummaryScope::AllRepositories,
        };
        svc.request_summary(api_scope, cx);
    }
}

mod settings;
use settings::*;
pub use settings::{load_pet_settings, save_pet_settings};

impl WorkbenchPlugin for PetPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Desktop Pet".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Desktop Pet",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn should_activate(&self, settings: &PluginSettingsView) -> bool {
        load_pet_settings(settings).species.is_visible()
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        let store_for_header = registrar.settings();
        let services_for_header = registrar.services();
        registrar.register_view(ViewContribution {
            id: "pet.settings_header",
            plugin_id: Self::ID,
            slot: ViewSlot::SettingsPageHeader {
                page_id: PetPlugin::ID,
            },
            title: "Pet Preview".to_owned(),
            localized_title: Some(LocalizedText::bilingual("Pet Preview", "桌宠预览")),
            icon: IconName::House,
            order: 0,
            is_visible: None,
            debug_selector: None,
            pane_render: None,
            header_render: None,
            on_activate: None,
            render: Rc::new(move |ctx, _, cx| {
                let runtime = ctx.service::<PetRuntimeServiceKey>();
                let (current_species, stage, mood, preview_stage) = if let Some(rt) = runtime {
                    let c = rt.controller.read(cx);
                    (
                        c.settings.species,
                        c.growth.stage,
                        c.growth.mood,
                        Some(rt.preview_stage.clone()),
                    )
                } else {
                    let saved = load_pet_settings(&store_for_header);
                    let growth = compute_pet_growth(
                        &PetActivitySummary::default(),
                        &saved,
                        Local::now().date_naive(),
                    );
                    (saved.species, growth.stage, growth.mood, None)
                };
                let species_button = |species: PetSpecies| {
                    let selected = current_species == species;
                    let id = format!("settings-pet-species-{species:?}").to_lowercase();
                    let label = species.label().to_string();
                    let store = store_for_header.clone();
                    let services = services_for_header.clone();
                    Button::new(id)
                        .when(selected, |b| b.secondary())
                        .when(!selected, |b| b.ghost())
                        .selected(selected)
                        .toggled(selected)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .when(species != PetSpecies::None, |row| {
                                    row.child(div().w(px(20.0)).h(px(20.0)).flex_shrink_0().child(
                                        render_pet_canvas(PetSpriteParams {
                                            species,
                                            stage,
                                            mood,
                                            motion: PetMotion::Idle,
                                            facing: PetFacing::Right,
                                            accessory: None,
                                            frame_tick: 0,
                                            opacity: 1.0,
                                            ..PetSpriteParams::default()
                                        }),
                                    ))
                                })
                                .child(label),
                        )
                        .on_click(move |_, _, cx| {
                            let mut next = load_pet_settings(&store);
                            let was_none = next.species == PetSpecies::None;
                            if next.species == species {
                                return;
                            }
                            next.species = species;
                            save_pet_settings(&store, &next);
                            let nav = services.get::<ShellNavigatorKey>();
                            if species == PetSpecies::None {
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                    nav.0.set_plugin_enabled(PetPlugin::ID, false, cx);
                                }
                            } else if was_none {
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                    nav.0.set_plugin_enabled(PetPlugin::ID, true, cx);
                                }
                                request_pet_activity_summary(&services, next.activity_scope, cx);
                            } else {
                                if let Some(rt) = services.get::<PetRuntimeServiceKey>() {
                                    rt.controller.update(cx, |c, cx| c.sync_settings(next, cx));
                                }
                                if let Some(nav) = nav.as_ref() {
                                    nav.0.persist_plugin_settings(cx);
                                }
                            }
                        })
                };
                v_flex()
                    .id("settings-desktop-pet")
                    .w_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .id("settings-pet-species-options")
                            .flex_wrap()
                            .gap_2()
                            .children([
                                species_button(PetSpecies::Cat),
                                species_button(PetSpecies::Dog),
                                species_button(PetSpecies::Fox),
                                species_button(PetSpecies::Shiba),
                                species_button(PetSpecies::Dino),
                                species_button(PetSpecies::None),
                            ]),
                    )
                    .when_some(preview_stage, |col, stage_view| col.child(stage_view))
                    .into_any_element()
            }),
        });

        register_pet_settings_sections(registrar);

        registrar.register_command_provider(Rc::new(PetStaticCommandProvider));

        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        cx: &mut App,
    ) -> Result<(), PluginError> {
        let settings_store = registrar.settings();
        let services = registrar.services();
        let mut initial_settings = load_pet_settings(&settings_store);
        if !initial_settings.species.is_visible() {
            // Re-enabled via the Plugins manager switch -> wake default species.
            initial_settings.species = PetSpecies::Cat;
        }
        save_pet_settings(&settings_store, &initial_settings);
        let initial_growth = compute_pet_growth(
            &PetActivitySummary::default(),
            &initial_settings,
            Local::now().date_naive(),
        );
        let controller =
            cx.new(|_| PetController::new(initial_settings.clone(), initial_growth.clone()));
        let status_bar = cx.new(|cx| PetStatusBarView::new(controller.clone(), cx));
        let roam_overlay = cx.new(|cx| PetRoamOverlayView::new(controller.clone(), cx));
        let growth_card = cx.new(|cx| PetGrowthCardView::new(controller.clone(), cx));
        let preview_stage = cx.new(|cx| PetPreviewStageView::new(controller.clone(), cx));

        let runtime = Rc::new(PetRuntimeService {
            controller: controller.clone(),
            roam_overlay,
            status_bar: status_bar.clone(),
            growth_card: growth_card.clone(),
            preview_stage,
        });
        registrar.provide_service::<PetRuntimeServiceKey>(Rc::clone(&runtime));

        let store_for_sub = settings_store.clone();
        let services_for_sub = services.clone();
        let controller_sub =
            cx.subscribe(&controller, move |ctrl, event: &PetControllerEvent, cx| {
                let nav = services_for_sub.get::<ShellNavigatorKey>();
                match event {
                    PetControllerEvent::SettingsChanged(next) => {
                        save_pet_settings(&store_for_sub, next);
                        let growth = compute_pet_growth(
                            &ctrl.read(cx).activity_summary,
                            next,
                            Local::now().date_naive(),
                        );
                        ctrl.update(cx, |c, cx| c.set_growth(growth, cx));
                        if let Some(nav) = nav.as_ref() {
                            nav.0.persist_plugin_settings(cx);
                        }
                    }
                    PetControllerEvent::OpenGrowthCard => {
                        if let Some(nav) = nav.as_ref() {
                            nav.0.execute_command("activity.open", cx);
                        }
                    }
                    PetControllerEvent::OpenSettings => {
                        if let Some(nav) = nav.as_ref() {
                            nav.0.open_settings_page(PetPlugin::ID, cx);
                        }
                    }
                    PetControllerEvent::OpenTerminal => {
                        if let Some(nav) = nav.as_ref() {
                            nav.0.execute_command("terminal.open", cx);
                        }
                    }
                    PetControllerEvent::FloatingPointerOverChanged(_) => {}
                }
            });

        let context_menu_host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
        let mut mounted = MountedPetState {
            runtime: Rc::clone(&runtime),
            services: services.clone(),
            context_menu_host,
            floating_manager: None,
            #[cfg(target_family = "wasm")]
            web_canvas_host: None,
            settings: initial_settings,
            growth: initial_growth,
            activity_summary: PetActivitySummary::default(),
            _controller_subscription: controller_sub,
        };
        mounted.attach_to_host_window(cx);
        *self.mounted.borrow_mut() = Some(mounted);

        // 1. Status bar widget
        let sb = status_bar.clone();
        registrar.register_view(ViewContribution {
            id: "pet.status_bar",
            plugin_id: Self::ID,
            slot: ViewSlot::StatusBarWidget,
            title: "Desktop Pet".to_owned(),
            localized_title: Some(LocalizedText::bilingual("Desktop Pet", "桌面宠物")),
            icon: IconName::House,
            order: 0,
            is_visible: None,
            debug_selector: None,
            pane_render: None,
            header_render: None,
            on_activate: None,
            render: Rc::new(move |_, _, _| sb.clone().into_any_element()),
        });

        // 2. Activity growth card
        let gc = growth_card.clone();
        registrar.register_view(ViewContribution {
            id: "pet.growth_card",
            plugin_id: Self::ID,
            slot: ViewSlot::ActivityExtraCard,
            title: "Pet Growth Card".to_owned(),
            localized_title: Some(LocalizedText::bilingual("Pet Growth Card", "宠物成长卡")),
            icon: IconName::Sparkles,
            order: 0,
            is_visible: None,
            debug_selector: None,
            pane_render: None,
            header_render: None,
            on_activate: None,
            render: Rc::new(move |_, _, _| gc.clone().into_any_element()),
        });

        // 3. Runtime command provider
        registrar.register_command_provider(Rc::new(PetActiveCommandProvider {
            controller: controller.clone(),
            mounted: Rc::clone(&self.mounted),
        }));

        let initial_scope = self
            .mounted
            .borrow()
            .as_ref()
            .map(|m| m.settings.activity_scope)
            .unwrap_or_default();
        request_pet_activity_summary(&services, initial_scope, cx);

        Ok(())
    }

    fn on_deactivate(&self, cx: &mut App) {
        if let Some(mut mounted) = self.mounted.borrow_mut().take() {
            mounted.detach_from_host_window(cx);
        }
        #[cfg(test)]
        self.observed_events.borrow_mut().clear();
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_event(&self, event: &WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        #[cfg(test)]
        {
            let tag = match event {
                WorkbenchEvent::Committed { .. } => Some("committed"),
                WorkbenchEvent::Pushed { .. } => Some("pushed"),
                WorkbenchEvent::Pulled { .. } => Some("pulled"),
                WorkbenchEvent::ConflictStateChanged { has_conflicts, .. } => {
                    Some(if *has_conflicts {
                        "conflict"
                    } else {
                        "conflict_resolved"
                    })
                }
                _ => None,
            };
            if let Some(name) = tag {
                self.observed_events.borrow_mut().push(name.to_owned());
            }
        }

        let mut mounted_guard = self.mounted.borrow_mut();
        let Some(mounted) = mounted_guard.as_mut() else {
            return;
        };
        let controller = mounted.runtime.controller.clone();
        match event {
            WorkbenchEvent::RepoOpened { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::RepoOpened, cx);
                });
                request_pet_activity_summary(&ctx.services, mounted.settings.activity_scope, cx);
            }
            WorkbenchEvent::TabActivated { .. } => {
                if mounted.settings.activity_scope == PetActivityScope::CurrentRepository {
                    request_pet_activity_summary(
                        &ctx.services,
                        mounted.settings.activity_scope,
                        cx,
                    );
                }
            }
            WorkbenchEvent::Committed { summary, .. } => {
                let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
                let mut next = load_pet_settings(&ctx.settings);
                next.journal.record_commit(&today_str);
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                let first_line = summary.lines().next().unwrap_or("").to_owned();
                controller.update(cx, |ctrl, cx| {
                    ctrl.sync_settings(next, cx);
                    ctrl.trigger_commit_with_summary(&first_line, cx);
                });
                ctx.nav.persist_plugin_settings(cx);
                request_pet_activity_summary(&ctx.services, mounted.settings.activity_scope, cx);
            }
            WorkbenchEvent::Pushed { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::PushSuccess, cx);
                });
            }
            WorkbenchEvent::Pulled { .. } => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(PetGitEvent::PullUpdated, cx);
                });
                request_pet_activity_summary(&ctx.services, mounted.settings.activity_scope, cx);
            }
            WorkbenchEvent::ConflictStateChanged { has_conflicts, .. } => {
                let ev = if *has_conflicts {
                    PetGitEvent::MergeConflict
                } else {
                    PetGitEvent::ConflictResolved
                };
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(ev, cx);
                });
            }
            WorkbenchEvent::ActionNotified { notification } => {
                if notification.category.as_deref() == Some("review") {
                    let pet_verdict = match notification.level {
                        githunk_plugin_api::NotificationLevel::Success => {
                            crate::PetReviewVerdict::Approved
                        }
                        githunk_plugin_api::NotificationLevel::Warning
                        | githunk_plugin_api::NotificationLevel::Error => {
                            crate::PetReviewVerdict::ChangesRequested
                        }
                        githunk_plugin_api::NotificationLevel::Info => {
                            crate::PetReviewVerdict::Commented
                        }
                    };
                    controller.update(cx, |ctrl, cx| {
                        ctrl.trigger_git_event(PetGitEvent::ReviewSubmitted(pet_verdict), cx);
                    });
                }
            }
            WorkbenchEvent::ProgressUpdated { progress } => {
                let completed = progress.completed;
                let total = progress.total;
                cx.defer(move |cx| {
                    controller.update(cx, |ctrl, cx| {
                        let mut workspace = ctrl.runtime.workspace.clone();
                        workspace.review_viewed = completed;
                        workspace.review_total = total;
                        ctrl.sync_workspace_context(workspace, cx);
                    });
                });
            }
            WorkbenchEvent::GitOperationCompleted { kind } => {
                let git_ev = match kind {
                    GitOperationKind::RepoOpened => PetGitEvent::RepoOpened,
                    GitOperationKind::PushSuccess => PetGitEvent::PushSuccess,
                    GitOperationKind::PullUpdated => PetGitEvent::PullUpdated,
                    GitOperationKind::BranchSwitched => PetGitEvent::BranchSwitched,
                    GitOperationKind::WorktreeSwitched => PetGitEvent::WorktreeSwitched,
                    GitOperationKind::SubmoduleEntered => PetGitEvent::SubmoduleEntered,
                    GitOperationKind::StashSaved => PetGitEvent::StashSaved,
                    GitOperationKind::StashPopped => PetGitEvent::StashPopped,
                    GitOperationKind::TagCreated => PetGitEvent::TagCreated,
                    GitOperationKind::HardResetCompleted => PetGitEvent::HardResetCompleted,
                    GitOperationKind::MergeSuccess => PetGitEvent::MergeSuccess,
                    GitOperationKind::MergeConflict => PetGitEvent::MergeConflict,
                    GitOperationKind::ConflictResolved => PetGitEvent::ConflictResolved,
                    GitOperationKind::RebaseSuccess => PetGitEvent::RebaseSuccess,
                    GitOperationKind::CherryPickSuccess => PetGitEvent::CherryPickSuccess,
                    GitOperationKind::RevertSuccess => PetGitEvent::RevertSuccess,
                    GitOperationKind::BisectMarked => PetGitEvent::BisectMarked,
                    GitOperationKind::BisectFound => PetGitEvent::BisectFound,
                    GitOperationKind::OperationAborted => PetGitEvent::OperationAborted,
                    GitOperationKind::OperationFailed => PetGitEvent::OperationFailed,
                    GitOperationKind::TerminalCommandFinished => {
                        PetGitEvent::TerminalCommandFinished
                    }
                };
                controller.update(cx, |ctrl, cx| {
                    ctrl.trigger_git_event(git_ev, cx);
                });
                if matches!(
                    kind,
                    GitOperationKind::PullUpdated
                        | GitOperationKind::MergeSuccess
                        | GitOperationKind::RebaseSuccess
                        | GitOperationKind::CherryPickSuccess
                        | GitOperationKind::RevertSuccess
                        | GitOperationKind::HardResetCompleted
                ) {
                    request_pet_activity_summary(
                        &ctx.services,
                        mounted.settings.activity_scope,
                        cx,
                    );
                }
            }
            WorkbenchEvent::TypingPulse => {
                controller.update(cx, |ctrl, cx| {
                    ctrl.notify_typing_pulse(cx);
                });
            }
            WorkbenchEvent::ActivitySummaryUpdated { summary } => {
                let pet_summary = convert_activity_summary(summary);
                if mounted.activity_summary == pet_summary {
                    return;
                }
                mounted.activity_summary = pet_summary.clone();
                let prev_total = mounted.growth.total_commits;
                let mut settings = load_pet_settings(&ctx.settings);
                let snapshot =
                    compute_pet_growth(&pet_summary, &settings, Local::now().date_naive());
                let unlocked_new = settings.merge_unlocks(&snapshot);
                mounted.growth = snapshot.clone();
                if unlocked_new {
                    save_pet_settings(&ctx.settings, &settings);
                    mounted.settings = settings.clone();
                    ctx.nav.persist_plugin_settings(cx);
                }
                controller.update(cx, |ctrl, cx| {
                    ctrl.set_activity_summary(pet_summary, cx);
                    if unlocked_new {
                        ctrl.sync_settings(settings, cx);
                    }
                    ctrl.set_growth(snapshot, cx);
                    if prev_total > 0 && unlocked_new {
                        ctrl.trigger_git_event(PetGitEvent::LevelUpOrUnlock, cx);
                    }
                });
            }
            WorkbenchEvent::WorkspaceRuntimeSync {
                window_width_bits,
                window_height_bits,
                rem_scale_bits,
                is_busy,
                busy_label,
                modal_open,
                repo_name,
                alert_state,
                conflict_count,
                dirty_count,
            } => {
                let win_size = (
                    f32::from_bits(*window_width_bits),
                    f32::from_bits(*window_height_bits),
                );
                let rem_scale = f32::from_bits(*rem_scale_bits);
                let pet_alert = match alert_state {
                    WorkspaceAlertState::Normal => PetRepoAlertState::Normal,
                    WorkspaceAlertState::Conflict => PetRepoAlertState::Conflict,
                    WorkspaceAlertState::Rebasing => PetRepoAlertState::Rebasing,
                    WorkspaceAlertState::Bisecting => PetRepoAlertState::Bisecting,
                };
                let workspace = PetWorkspaceContext {
                    repo_name: repo_name.clone().unwrap_or_default(),
                    alert_state: pet_alert,
                    conflict_count: *conflict_count,
                    dirty_count: *dirty_count,
                    review_viewed: controller.read(cx).runtime.workspace.review_viewed,
                    review_total: controller.read(cx).runtime.workspace.review_total,
                };
                let label = busy_label.clone();
                let is_busy = *is_busy;
                let modal_open = *modal_open;
                cx.defer(move |cx| {
                    controller.update(cx, |ctrl, cx| {
                        ctrl.sync_window_and_busy(
                            win_size, rem_scale, is_busy, label, modal_open, cx,
                        );
                        ctrl.sync_workspace_context(workspace, cx);
                    });
                });
            }
            WorkbenchEvent::PluginSettingChanged { plugin_id, .. }
                if plugin_id == PetPlugin::ID =>
            {
                let next = load_pet_settings(&ctx.settings);
                let was_none = mounted.settings.species == PetSpecies::None;
                let scope_changed = mounted.settings.activity_scope != next.activity_scope;
                let freeze_changed =
                    mounted.settings.weekend_streak_freeze != next.weekend_streak_freeze;
                save_pet_settings(&ctx.settings, &next);
                mounted.settings = next.clone();
                controller.update(cx, |ctrl, cx| {
                    ctrl.sync_settings(next.clone(), cx);
                });
                if freeze_changed {
                    let snapshot = compute_pet_growth(
                        &mounted.activity_summary,
                        &next,
                        Local::now().date_naive(),
                    );
                    mounted.growth = snapshot.clone();
                    controller.update(cx, |ctrl, cx| ctrl.set_growth(snapshot, cx));
                }
                if (was_none && next.species != PetSpecies::None) || scope_changed {
                    request_pet_activity_summary(&ctx.services, next.activity_scope, cx);
                }
            }
            WorkbenchEvent::HostWindowReady => {
                mounted.attach_to_host_window(cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
