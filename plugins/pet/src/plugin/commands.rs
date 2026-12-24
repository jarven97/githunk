use std::cell::RefCell;
use std::rc::Rc;

use githunk_plugin_api::{
    CommandMarker, CommandProvider, CommandSpec, LocalizedText, PluginContext, PluginReadContext,
};
use gpui_kit::assets::IconName;
use gpui_kit::{App, Entity, Window};

use super::{
    MountedPetState, PetDoTrickCommand, PetFeedTreatCommand, PetOpenCardCommand,
    PetPerimeterLapCommand, PetPlugin, PetRandomOutfitCommand, PetThrowToyCommand,
    PetToggleCursorChaseCommand, PetToggleFocus25Command, PetToggleHabitatCommand,
    PetToggleQuietCommand, PetToggleVisibleCommand, PetWakeCommand, load_pet_settings,
    request_pet_activity_summary, save_pet_settings,
};
use crate::{PetController, PetHabitatMode, PetSpecies};

pub(super) struct PetStaticCommandProvider;

impl CommandProvider for PetStaticCommandProvider {
    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let settings = load_pet_settings(&ctx.settings);
        if settings.species.is_visible() {
            return vec![
                CommandSpec::for_marker::<PetToggleVisibleCommand>(
                    crate::tr("pet.card.title").to_string(),
                    LocalizedText::bilingual("Hide desktop pet", "隐藏桌面宠物")
                        .resolve(&crate::locale()),
                    IconName::EyeOff,
                )
                .with_keywords(vec![
                    "pet".into(),
                    "hide".into(),
                    "toggle".into(),
                    "cat".into(),
                    "宠物".into(),
                    "隐藏".into(),
                    "桌面宠物".into(),
                ]),
            ];
        }
        vec![
            CommandSpec::for_marker::<PetWakeCommand>(
                crate::tr("pet.card.title").to_string(),
                LocalizedText::bilingual("Wake up desktop pet", "唤出桌面宠物")
                    .resolve(&crate::locale()),
                IconName::Sparkles,
            )
            .with_keywords(vec![
                "pet".into(),
                "wake".into(),
                "show".into(),
                "cat".into(),
                "宠物".into(),
                "桌面宠物".into(),
                "唤出".into(),
            ]),
        ]
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            PetWakeCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                next.species = PetSpecies::Cat;
                save_pet_settings(&ctx.settings, &next);
                ctx.nav.persist_plugin_settings(cx);
                ctx.nav.set_plugin_enabled(PetPlugin::ID, true, cx);
                request_pet_activity_summary(&ctx.services, next.activity_scope, cx);
                true
            }
            PetToggleVisibleCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                let was_none = !next.species.is_visible();
                next.species = if was_none {
                    PetSpecies::Cat
                } else {
                    PetSpecies::None
                };
                save_pet_settings(&ctx.settings, &next);
                ctx.nav.persist_plugin_settings(cx);
                ctx.nav.set_plugin_enabled(PetPlugin::ID, was_none, cx);
                if was_none {
                    request_pet_activity_summary(&ctx.services, next.activity_scope, cx);
                }
                true
            }
            _ => false,
        }
    }
}

pub(super) struct PetActiveCommandProvider {
    pub(super) controller: Entity<PetController>,
    pub(super) mounted: Rc<RefCell<Option<MountedPetState>>>,
}

impl CommandProvider for PetActiveCommandProvider {
    fn commands(&self, ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        build_active_pet_commands(ctx)
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        match command_id {
            PetFeedTreatCommand::ID => {
                self.controller.update(cx, |ctrl, cx| ctrl.feed_treat(cx));
                true
            }
            PetDoTrickCommand::ID => {
                self.controller.update(cx, |ctrl, cx| ctrl.do_trick(cx));
                true
            }
            PetRandomOutfitCommand::ID => {
                self.controller
                    .update(cx, |ctrl, cx| ctrl.randomize_outfit(cx));
                true
            }
            PetPerimeterLapCommand::ID => {
                self.controller
                    .update(cx, |ctrl, cx| ctrl.trigger_perimeter_lap(cx));
                true
            }
            PetThrowToyCommand::ID => {
                self.controller.update(cx, |ctrl, cx| ctrl.throw_toy(cx));
                true
            }
            PetToggleCursorChaseCommand::ID => {
                self.controller
                    .update(cx, |ctrl, cx| ctrl.toggle_cursor_chase(cx));
                true
            }
            PetToggleHabitatCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                next.habitat = match next.habitat {
                    PetHabitatMode::Docked => PetHabitatMode::FreeRoam,
                    PetHabitatMode::FreeRoam => PetHabitatMode::Docked,
                };
                save_pet_settings(&ctx.settings, &next);
                if let Some(m) = self.mounted.borrow_mut().as_mut() {
                    m.settings = next.clone();
                }
                self.controller
                    .update(cx, |ctrl, cx| ctrl.sync_settings(next, cx));
                ctx.nav.persist_plugin_settings(cx);
                true
            }
            PetToggleQuietCommand::ID => {
                let mut next = load_pet_settings(&ctx.settings);
                next.quiet_mode = !next.quiet_mode;
                save_pet_settings(&ctx.settings, &next);
                if let Some(m) = self.mounted.borrow_mut().as_mut() {
                    m.settings = next.clone();
                }
                self.controller
                    .update(cx, |ctrl, cx| ctrl.sync_settings(next, cx));
                ctx.nav.persist_plugin_settings(cx);
                true
            }
            PetToggleFocus25Command::ID => {
                self.controller.update(cx, |ctrl, cx| {
                    if ctrl.runtime.focus.is_active() {
                        ctrl.stop_focus_session(cx);
                    } else {
                        ctrl.start_focus_session(25, cx);
                    }
                });
                true
            }
            PetOpenCardCommand::ID => {
                ctx.nav.execute_command("activity.open", cx);
                true
            }
            _ => false,
        }
    }
}

fn build_active_pet_commands(ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
    let settings = load_pet_settings(&ctx.settings);
    if !settings.species.is_visible() {
        return Vec::new();
    }
    let category = crate::tr("pet.card.title").to_string();
    let toggle_habitat_label = match settings.habitat {
        PetHabitatMode::FreeRoam => crate::tr("pet.action.dock").to_string(),
        PetHabitatMode::Docked => crate::tr("pet.action.undock").to_string(),
    };
    vec![
        CommandSpec::for_marker::<PetFeedTreatCommand>(
            category.clone(),
            crate::tr("pet.action.feed_treat").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "feed".into(),
            "treat".into(),
            "snack".into(),
            "宠物".into(),
            "喂食".into(),
            "零食".into(),
        ]),
        CommandSpec::for_marker::<PetDoTrickCommand>(
            category.clone(),
            crate::tr("pet.action.do_trick").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "trick".into(),
            "play".into(),
            "宠物".into(),
            "才艺".into(),
            "表演".into(),
        ]),
        CommandSpec::for_marker::<PetRandomOutfitCommand>(
            category.clone(),
            crate::tr("pet.action.random_outfit").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "outfit".into(),
            "accessory".into(),
            "dress".into(),
            "random".into(),
            "宠物".into(),
            "换装".into(),
            "装扮".into(),
        ]),
        CommandSpec::for_marker::<PetPerimeterLapCommand>(
            category.clone(),
            crate::tr("pet.action.perimeter_lap").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "lap".into(),
            "run".into(),
            "zoomies".into(),
            "宠物".into(),
            "跑一圈".into(),
        ]),
        CommandSpec::for_marker::<PetThrowToyCommand>(
            category.clone(),
            crate::tr("pet.action.throw_toy").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "toy".into(),
            "throw".into(),
            "ball".into(),
            "宠物".into(),
            "玩具".into(),
            "丢球".into(),
        ]),
        CommandSpec::for_marker::<PetToggleCursorChaseCommand>(
            category.clone(),
            crate::tr("pet.action.chase_cursor").to_string(),
            IconName::Eye,
        )
        .with_keywords(vec![
            "pet".into(),
            "cursor".into(),
            "chase".into(),
            "mouse".into(),
            "宠物".into(),
            "追鼠标".into(),
        ]),
        CommandSpec::for_marker::<PetToggleHabitatCommand>(
            category.clone(),
            toggle_habitat_label,
            IconName::House,
        )
        .with_keywords(vec![
            "pet".into(),
            "dock".into(),
            "roam".into(),
            "float".into(),
            "宠物".into(),
            "漫游".into(),
            "状态栏".into(),
        ]),
        CommandSpec::for_marker::<PetToggleQuietCommand>(
            category.clone(),
            crate::tr("pet.action.quiet_mode").to_string(),
            IconName::BellOff,
        )
        .with_keywords(vec![
            "pet".into(),
            "quiet".into(),
            "mute".into(),
            "宠物".into(),
            "安静模式".into(),
            "静音".into(),
        ]),
        CommandSpec::for_marker::<PetToggleFocus25Command>(
            category.clone(),
            LocalizedText::bilingual("Toggle 25-min focus timer", "开启/停止 25 分钟专注计时")
                .resolve(&crate::locale()),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "focus".into(),
            "pomodoro".into(),
            "timer".into(),
            "宠物".into(),
            "专注".into(),
            "番茄钟".into(),
        ]),
        CommandSpec::for_marker::<PetOpenCardCommand>(
            category,
            crate::tr("pet.action.open_card").to_string(),
            IconName::Activity,
        )
        .with_keywords(vec![
            "pet".into(),
            "card".into(),
            "growth".into(),
            "atlas".into(),
            "宠物".into(),
            "成长".into(),
            "图鉴".into(),
        ]),
    ]
}
