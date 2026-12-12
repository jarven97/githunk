use chrono::Local;
use githunk_pet::{
    PetAccessory, PetActivityScope, PetActivitySummary, PetGitEvent, PetHabitatMode, PetLabels,
    PetSpecies, PetWanderZone, compute_pet_growth,
};

use super::*;

impl GitHunk {
    pub(crate) fn pet_labels() -> PetLabels {
        PetLabels {
            species_cat: t!("pet.species.cat").to_string().into(),
            species_dog: t!("pet.species.dog").to_string().into(),
            species_fox: t!("pet.species.fox").to_string().into(),
            species_shiba: t!("pet.species.shiba").to_string().into(),
            species_dino: t!("pet.species.dino").to_string().into(),
            species_none: t!("pet.species.none").to_string().into(),
            stage_baby: t!("pet.stage.baby").to_string().into(),
            stage_junior: t!("pet.stage.junior").to_string().into(),
            stage_adult: t!("pet.stage.adult").to_string().into(),
            stage_legend: t!("pet.stage.legend").to_string().into(),
            mood_on_fire: t!("pet.mood.on_fire").to_string().into(),
            mood_chill: t!("pet.mood.chill").to_string().into(),
            mood_sleepy: t!("pet.mood.sleepy").to_string().into(),
            mood_hibernate: t!("pet.mood.hibernate").to_string().into(),
            accessory_none: t!("pet.accessory.none").to_string().into(),
            accessory_coffee_cup: t!("pet.accessory.coffee_cup").to_string().into(),
            accessory_star_hat: t!("pet.accessory.star_hat").to_string().into(),
            accessory_scarf: t!("pet.accessory.scarf").to_string().into(),
            accessory_cape: t!("pet.accessory.cape").to_string().into(),
            accessory_goggles: t!("pet.accessory.goggles").to_string().into(),
            accessory_halo: t!("pet.accessory.halo").to_string().into(),
            accessory_crown: t!("pet.accessory.crown").to_string().into(),
            action_undock: t!("pet.action.undock").to_string().into(),
            action_dock: t!("pet.action.dock").to_string().into(),
            action_toggle_wander: t!("pet.action.toggle_wander").to_string().into(),
            action_open_card: t!("pet.action.open_card").to_string().into(),
            action_open_settings: t!("pet.action.open_settings").to_string().into(),
            action_hide: t!("pet.action.hide").to_string().into(),
            dock_hint: t!("pet.dock_hint").to_string().into(),
            click_to_pet_hint: t!("pet.click_to_pet_hint").to_string().into(),
            busy_fallback_tooltip: t!("pet.busy_fallback_tooltip").to_string().into(),
            streak_label: t!("pet.streak_label").to_string().into(),
            today_commits_label: t!("pet.today_commits_label").to_string().into(),
            xp_to_next_label: t!("pet.xp_to_next_label").to_string().into(),
            max_stage_label: t!("pet.max_stage_label").to_string().into(),
            petted_today_template: t!("pet.today_commits_label").to_string().into(),
            petted_idle_message: t!("pet.petted_idle").to_string().into(),
            weather_auto: t!("pet.weather.auto").to_string().into(),
            weather_sunny: t!("pet.weather.sunny").to_string().into(),
            weather_rainy: t!("pet.weather.rainy").to_string().into(),
            weather_thunder: t!("pet.weather.thunder").to_string().into(),
            weather_snowy: t!("pet.weather.snowy").to_string().into(),
            scene_beach: t!("pet.scene.beach").to_string().into(),
            scene_night_sleep: t!("pet.scene.night_sleep").to_string().into(),
            scene_mischief: t!("pet.scene.mischief").to_string().into(),
            scene_stroll: t!("pet.scene.stroll").to_string().into(),
            action_throw_toy: t!("pet.action.throw_toy").to_string().into(),
            menu_scenes: t!("pet.menu.scenes").to_string().into(),
            menu_weather: t!("pet.menu.weather").to_string().into(),
            weather_short_auto: t!("pet.weather_short.auto").to_string().into(),
            weather_short_sunny: t!("pet.weather_short.sunny").to_string().into(),
            weather_short_rainy: t!("pet.weather_short.rainy").to_string().into(),
            weather_short_thunder: t!("pet.weather_short.thunder").to_string().into(),
            weather_short_snowy: t!("pet.weather_short.snowy").to_string().into(),
            scene_short_beach: t!("pet.scene_short.beach").to_string().into(),
            scene_short_night_sleep: t!("pet.scene_short.night_sleep").to_string().into(),
            scene_short_mischief: t!("pet.scene_short.mischief").to_string().into(),
            rub_purr_message: t!("pet.rub_purr").to_string().into(),
            combo_delight_message: t!("pet.combo_delight").to_string().into(),
            toy_play_message: t!("pet.toy_play").to_string().into(),
            stumble_default_message: t!("pet.stumble_default").to_string().into(),
            event_commit: t!("pet.event.commit").to_string().into(),
            event_push: t!("pet.event.push").to_string().into(),
            event_pull: t!("pet.event.pull").to_string().into(),
            event_merge: t!("pet.event.merge").to_string().into(),
            event_branch_switch: t!("pet.event.branch_switch").to_string().into(),
            event_conflict: t!("pet.event.conflict").to_string().into(),
            event_level_up: t!("pet.event.level_up").to_string().into(),
            event_unlock: t!("pet.event.unlock").to_string().into(),
            preview_idle: t!("pet.preview.idle").to_string().into(),
            preview_busy: t!("pet.preview.busy").to_string().into(),
            preview_celebrate: t!("pet.preview.celebrate").to_string().into(),
            preview_sleep: t!("pet.preview.sleep").to_string().into(),
            preview_rain: t!("pet.preview.rain").to_string().into(),
            preview_hint: t!("pet.preview.hint").to_string().into(),
        }
    }

    pub(crate) fn pet_interaction_labels() -> githunk_pet::PetInteractionLabels {
        githunk_pet::PetInteractionLabels {
            action_feed_treat: t!("pet.action.feed_treat").to_string().into(),
            action_do_trick: t!("pet.action.do_trick").to_string().into(),
            action_chase_cursor: t!("pet.action.chase_cursor").to_string().into(),
            feed_cat: t!("pet.feed.cat").to_string().into(),
            feed_dog: t!("pet.feed.dog").to_string().into(),
            feed_fox: t!("pet.feed.fox").to_string().into(),
            feed_shiba: t!("pet.feed.shiba").to_string().into(),
            feed_dino: t!("pet.feed.dino").to_string().into(),
            feed_full: t!("pet.feed.full").to_string().into(),
            trick_cat: t!("pet.trick.cat").to_string().into(),
            trick_dog: t!("pet.trick.dog").to_string().into(),
            trick_fox: t!("pet.trick.fox").to_string().into(),
            trick_shiba: t!("pet.trick.shiba").to_string().into(),
            trick_dino: t!("pet.trick.dino").to_string().into(),
            belly_tickle: t!("pet.touch.belly_tickle").to_string().into(),
            tail_poke: t!("pet.touch.tail_poke").to_string().into(),
            chase_start: t!("pet.chase.start").to_string().into(),
            chase_stop: t!("pet.chase.stop").to_string().into(),
            event_stash: t!("pet.event.stash").to_string().into(),
            event_tag: t!("pet.event.tag").to_string().into(),
        }
    }

    pub(crate) fn sync_pet_controller_settings(&self, cx: &mut Context<Self>) {
        let next = self.settings_form.settings.pet.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.sync_settings(next, cx);
        });
    }

    pub(crate) fn recompute_pet_growth(&mut self, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let prev_stage = self.pet_growth.stage;
        let prev_total_commits = self.pet_growth.total_commits;
        let snapshot = compute_pet_growth(
            &self.pet_activity_summary,
            &self.settings_form.settings.pet,
            today,
        );
        let unlocked_new = self.settings_form.settings.pet.merge_unlocks(&snapshot);
        let leveled_up = prev_total_commits > 0 && snapshot.stage > prev_stage;
        self.pet_growth = snapshot.clone();
        if unlocked_new {
            self.save_settings();
            self.sync_pet_controller_settings(cx);
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_growth(snapshot, cx);
            if leveled_up || (prev_total_commits > 0 && unlocked_new) {
                ctrl.trigger_git_event(PetGitEvent::LevelUpOrUnlock, cx);
            }
        });
    }

    pub(crate) fn update_pet_activity_summary(
        &mut self,
        summary: PetActivitySummary,
        cx: &mut Context<Self>,
    ) {
        if self.pet_activity_summary == summary {
            return;
        }
        self.pet_activity_summary = summary;
        self.recompute_pet_growth(cx);
    }

    pub(crate) fn sync_pet_runtime(&mut self, window: &Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        let (is_busy, busy_label) = self
            .active_tab()
            .map(|tab| {
                let repo = tab.read(cx);
                let busy = repo.shows_titlebar_progress();
                let label = if busy {
                    repo.busy
                        .clone()
                        .or_else(|| Some(t!("common.loading").to_string()))
                } else {
                    None
                };
                (busy, label)
            })
            .unwrap_or_else(|| {
                let open_busy = self.tab_state.open_busy.clone();
                (open_busy.is_some(), open_busy)
            });

        let modal_open = self.command_palette_open
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some();

        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.sync_window_and_busy(win_size, rem_scale, is_busy, busy_label, modal_open, cx);
        });
    }

    pub(crate) fn pet_git_event(&mut self, event: PetGitEvent, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_git_event(event, cx);
        });
    }

    pub(crate) fn handle_pet_window_mouse_move(
        &mut self,
        position: gpui_kit::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let should_track = {
            let ctrl = self.pet_controller.read(cx);
            ctrl.runtime.is_pointer_tracking()
                || (ctrl.settings.species.is_visible()
                    && ctrl.settings.habitat == PetHabitatMode::FreeRoam)
        };
        if !should_track {
            return;
        }
        let cursor = (f32::from(position.x), f32::from(position.y));
        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_move(cursor, win_size, cx);
        });
    }

    pub(crate) fn handle_pet_window_mouse_up(
        &mut self,
        position: gpui_kit::Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.pet_controller.read(cx).runtime.is_pointer_tracking() {
            return;
        }
        let cursor = (f32::from(position.x), f32::from(position.y));
        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_up(cursor, win_size, cx);
        });
    }

    pub(crate) fn set_pet_habitat(&mut self, habitat: PetHabitatMode, cx: &mut Context<Self>) {
        self.settings_form.settings.pet.habitat = habitat;
        self.save_settings();
        self.sync_pet_controller_settings(cx);
        cx.notify();
    }

    pub(crate) fn set_pet_species(&mut self, species: PetSpecies, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.species != species {
            self.settings_form.settings.pet.species = species;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_nickname(&mut self, nickname: String, cx: &mut Context<Self>) {
        let sanitized = settings::PetSettings::sanitized_nickname(&nickname);
        if self.settings_form.settings.pet.nickname != sanitized {
            self.settings_form.settings.pet.nickname = sanitized;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_accessory(
        &mut self,
        accessory: Option<PetAccessory>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pet.accessory != accessory {
            self.settings_form.settings.pet.accessory = accessory;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_allow_wander(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.allow_wander != allow {
            self.settings_form.settings.pet.allow_wander = allow;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_wander_zone(&mut self, zone: PetWanderZone, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.wander_zone != zone {
            self.settings_form.settings.pet.wander_zone = zone;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_activity_scope(
        &mut self,
        scope: PetActivityScope,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pet.activity_scope != scope {
            self.settings_form.settings.pet.activity_scope = scope;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_weekend_freeze(&mut self, freeze: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.weekend_streak_freeze != freeze {
            self.settings_form.settings.pet.weekend_streak_freeze = freeze;
            self.recompute_pet_growth(cx);
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }
}
