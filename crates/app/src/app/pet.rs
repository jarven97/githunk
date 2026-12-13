use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_pet::{
    PetAccessory, PetActivityDay, PetActivityScope, PetActivitySummary, PetCompanionLabels,
    PetGitEvent, PetHabitatMode, PetLabels, PetRepoAlertState, PetSpecies, PetWanderZone,
    PetWorkspaceContext, compute_pet_growth,
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PetRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    is_busy: bool,
    modal_open: bool,
    review_viewed: u32,
    review_total: u32,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PetRuntimeSyncKey {
    fast: PetRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: PetWorkspaceContext,
}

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
            accessory_glasses: t!("pet.accessory.glasses").to_string().into(),
            accessory_bowtie: t!("pet.accessory.bowtie").to_string().into(),
            accessory_hard_hat: t!("pet.accessory.hard_hat").to_string().into(),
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
            click_quips: vec![
                t!("pet.click.quip_1").to_string().into(),
                t!("pet.click.quip_2").to_string().into(),
                t!("pet.click.quip_3").to_string().into(),
                t!("pet.click.quip_4").to_string().into(),
                t!("pet.click.quip_5").to_string().into(),
                t!("pet.click.quip_6").to_string().into(),
            ],
            click_celebrate: t!("pet.click.celebrate").to_string().into(),
            click_rainbow: t!("pet.click.rainbow").to_string().into(),
            click_mischief: t!("pet.click.mischief").to_string().into(),
            click_stroll: t!("pet.click.stroll").to_string().into(),
            click_micro_stretch: t!("pet.click.micro_stretch").to_string().into(),
            click_micro_yawn: t!("pet.click.micro_yawn").to_string().into(),
            click_micro_look: t!("pet.click.micro_look").to_string().into(),
            click_micro_paw: t!("pet.click.micro_paw").to_string().into(),
        }
    }

    pub(crate) fn pet_companion_labels() -> PetCompanionLabels {
        PetCompanionLabels {
            event_conflict_resolved: t!("pet.event.conflict_resolved").to_string().into(),
            event_rebase_success: t!("pet.event.rebase_success").to_string().into(),
            event_operation_aborted: t!("pet.event.operation_aborted").to_string().into(),
            event_cherry_pick: t!("pet.event.cherry_pick").to_string().into(),
            event_revert: t!("pet.event.revert").to_string().into(),
            event_bisect_marked: t!("pet.event.bisect_marked").to_string().into(),
            event_bisect_found: t!("pet.event.bisect_found").to_string().into(),
            event_stash_popped: t!("pet.event.stash_popped").to_string().into(),
            event_worktree_switched: t!("pet.event.worktree_switched").to_string().into(),
            event_submodule_entered: t!("pet.event.submodule_entered").to_string().into(),
            event_hard_reset: t!("pet.event.hard_reset").to_string().into(),
            event_repo_opened: t!("pet.event.repo_opened").to_string().into(),
            event_review_all_viewed: t!("pet.event.review_all_viewed").to_string().into(),
            event_review_approved: t!("pet.event.review_approved").to_string().into(),
            event_review_changes_requested: t!("pet.event.review_changes_requested")
                .to_string()
                .into(),
            event_review_commented: t!("pet.event.review_commented").to_string().into(),
            event_terminal_done: t!("pet.event.terminal_done").to_string().into(),
            commit_feat: t!("pet.commit.feat").to_string().into(),
            commit_fix: t!("pet.commit.fix").to_string().into(),
            commit_refactor: t!("pet.commit.refactor").to_string().into(),
            commit_docs: t!("pet.commit.docs").to_string().into(),
            commit_chore: t!("pet.commit.chore").to_string().into(),
            dirty_backlog_reminder: t!("pet.dirty_backlog_reminder").to_string().into(),
            workspace_clean: t!("pet.workspace_clean").to_string().into(),
            alert_conflict_prefix: t!("pet.alert.conflict_prefix").to_string().into(),
            alert_rebasing: t!("pet.alert.rebasing").to_string().into(),
            alert_bisecting: t!("pet.alert.bisecting").to_string().into(),
            menu_focus: t!("pet.menu.focus").to_string().into(),
            action_focus_25: t!("pet.action.focus_25").to_string().into(),
            action_focus_50: t!("pet.action.focus_50").to_string().into(),
            action_focus_pause: t!("pet.action.focus_pause").to_string().into(),
            action_focus_resume: t!("pet.action.focus_resume").to_string().into(),
            action_focus_stop: t!("pet.action.focus_stop").to_string().into(),
            action_quiet_mode: t!("pet.action.quiet_mode").to_string().into(),
            action_open_atlas: t!("pet.action.open_atlas").to_string().into(),
            focus_running_prefix: t!("pet.focus.running_prefix").to_string().into(),
            focus_paused_prefix: t!("pet.focus.paused_prefix").to_string().into(),
            focus_done_bubble: t!("pet.focus.done_bubble").to_string().into(),
            focus_break_btn: t!("pet.focus.break_btn").to_string().into(),
            bond_acquaintance: t!("pet.bond.acquaintance").to_string().into(),
            bond_familiar: t!("pet.bond.familiar").to_string().into(),
            bond_synced: t!("pet.bond.synced").to_string().into(),
            bond_soulmate: t!("pet.bond.soulmate").to_string().into(),
            journal_commits: t!("pet.journal.commits").to_string().into(),
            journal_reviewed: t!("pet.journal.reviewed").to_string().into(),
            journal_focus_mins: t!("pet.journal.focus_mins").to_string().into(),
            atlas_title: t!("pet.atlas.title").to_string().into(),
            atlas_unlocked: t!("pet.atlas.unlocked").to_string().into(),
            atlas_locked: t!("pet.atlas.locked").to_string().into(),
            achievement_first_commit: t!("pet.achievement.first_commit").to_string().into(),
            achievement_early_bird: t!("pet.achievement.early_bird").to_string().into(),
            achievement_night_owl: t!("pet.achievement.night_owl").to_string().into(),
            achievement_streak_7: t!("pet.achievement.streak_7").to_string().into(),
            achievement_streak_30: t!("pet.achievement.streak_30").to_string().into(),
            achievement_multi_repo: t!("pet.achievement.multi_repo").to_string().into(),
            achievement_code_cleaner: t!("pet.achievement.code_cleaner").to_string().into(),
            achievement_legend_rank: t!("pet.achievement.legend_rank").to_string().into(),
            achievement_focus_companion: t!("pet.achievement.focus_companion").to_string().into(),
            achievement_bond_synced: t!("pet.achievement.bond_synced").to_string().into(),
            achievement_conflict_solver: t!("pet.achievement.conflict_solver").to_string().into(),
            achievement_review_mentor: t!("pet.achievement.review_mentor").to_string().into(),
            greeting_morning: t!("pet.greeting.morning").to_string().into(),
            greeting_afternoon: t!("pet.greeting.afternoon").to_string().into(),
            greeting_late_night: t!("pet.greeting.late_night").to_string().into(),
            toy_rally_message: t!("pet.toy_rally").to_string().into(),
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
        let prev_total_commits = self.pet_growth.total_commits;
        let snapshot = compute_pet_growth(
            &self.pet_activity_summary,
            &self.settings_form.settings.pet,
            today,
        );
        let unlocked_new = self.settings_form.settings.pet.merge_unlocks(&snapshot);
        self.pet_growth = snapshot.clone();
        if unlocked_new {
            self.save_settings();
            self.sync_pet_controller_settings(cx);
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_growth(snapshot, cx);
            if prev_total_commits > 0 && unlocked_new {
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
        self.pet_activity_summary = summary.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_activity_summary(summary, cx);
        });
        self.recompute_pet_growth(cx);
    }
}

/// Compact per-repository activity digest retained in memory for the desktop pet.
///
/// Storing pre-aggregated daily commit counts, early-bird/night-owl totals, and
/// active ISO weeks avoids keeping full `RepoActivityHeaderScan` commit arrays
/// for every open and recent repository in RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PetRepoActivityDigest {
    pub(crate) refs_fingerprint: u64,
    pub(crate) days: Vec<(NaiveDate, u32)>,
    pub(crate) early_bird_commits: u32,
    pub(crate) night_owl_commits: u32,
    pub(crate) active_weeks: Vec<(i32, u32)>,
}

/// In-memory per-repository activity digest cache keyed by `common_dir` and
/// `refs_fingerprint` so unchanged repositories skip loading disk caches or
/// spawning `git log`, without retaining raw commit arrays in memory.
#[derive(Clone, Default)]
pub(crate) struct PetActivityHeaderCache {
    pub(crate) branch_scope: Option<githunk_git_core::ActivityBranchScope>,
    pub(crate) use_mailmap: bool,
    pub(crate) date_basis: githunk_activity::ActivityDateBasis,
    pub(crate) author_alias_groups: Vec<githunk_activity::AuthorAliasGroupConfig>,
    pub(crate) self_emails: Vec<String>,
    pub(crate) local_offset_secs: i64,
    pub(crate) repos: HashMap<PathBuf, PetRepoActivityDigest>,
}

const PET_ACTIVITY_REFRESH_DEBOUNCE: Duration = Duration::from_millis(300);

pub(crate) fn digest_repo_activity_scan(
    scan: &githunk_git_core::RepoActivityHeaderScan,
    resolver: &githunk_activity::AuthorIdentityResolver,
    date_basis: githunk_activity::ActivityDateBasis,
    local_offset_secs: i64,
) -> PetRepoActivityDigest {
    let author_is_me: Vec<bool> = scan
        .authors
        .iter()
        .map(|raw| resolver.resolve(&raw.name, &raw.email).is_me)
        .collect();
    let any_me = author_is_me.iter().any(|&v| v);

    let mut day_counts: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    let mut active_weeks: HashSet<(i32, u32)> = HashSet::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for commit in &scan.commits {
        if commit.is_merge {
            continue;
        }
        if any_me
            && !author_is_me
                .get(commit.author_ix as usize)
                .copied()
                .unwrap_or(false)
        {
            continue;
        }
        let ts = match date_basis {
            githunk_activity::ActivityDateBasis::AuthorDate => commit.authored_ts,
            githunk_activity::ActivityDateBasis::CommitterDate => commit.committed_ts,
        };
        let Some(dt) = DateTime::from_timestamp(ts.saturating_add(local_offset_secs), 0) else {
            continue;
        };
        let date = dt.date_naive();
        let hour = dt.hour();
        let minute = dt.minute();

        day_counts
            .entry(date)
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(1);

        if (hour == 6) || (hour == 7) || (hour == 8 && minute <= 30) {
            early_bird_commits = early_bird_commits.saturating_add(1);
        }
        if !(3..23).contains(&hour) {
            night_owl_commits = night_owl_commits.saturating_add(1);
        }

        let iso = date.iso_week();
        active_weeks.insert((iso.year(), iso.week()));
    }

    let mut active_weeks: Vec<(i32, u32)> = active_weeks.into_iter().collect();
    active_weeks.sort_unstable();

    PetRepoActivityDigest {
        refs_fingerprint: scan.refs_fingerprint,
        days: day_counts.into_iter().collect(),
        early_bird_commits,
        night_owl_commits,
        active_weeks,
    }
}

pub(crate) fn merge_pet_activity_digests(
    digests: &[&PetRepoActivityDigest],
) -> githunk_pet::PetActivitySummary {
    let mut day_map: BTreeMap<NaiveDate, PetActivityDay> = BTreeMap::new();
    let mut weekly_repo_counts: HashMap<(i32, u32), usize> = HashMap::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for digest in digests {
        for &(date, commits) in &digest.days {
            day_map
                .entry(date)
                .and_modify(|day| day.commits = day.commits.saturating_add(commits))
                .or_insert(PetActivityDay {
                    date,
                    commits,
                    insertions: 0,
                    deletions: 0,
                });
        }
        early_bird_commits = early_bird_commits.saturating_add(digest.early_bird_commits);
        night_owl_commits = night_owl_commits.saturating_add(digest.night_owl_commits);
        for &week in &digest.active_weeks {
            *weekly_repo_counts.entry(week).or_insert(0) += 1;
        }
    }

    let max_weekly_repos = weekly_repo_counts.values().copied().max().unwrap_or(0);

    PetActivitySummary {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}

pub(crate) fn scan_pet_activity_with_cache(
    cli: &GitCli,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &PetActivityHeaderCache,
) -> (
    githunk_pet::PetActivitySummary,
    PetActivityHeaderCache,
    usize,
) {
    let batch =
        githunk_activity::scanner::resolve_repos_and_self_emails(cli, open_paths, recent_paths);
    let mut sorted_self_emails: Vec<String> = batch.self_emails.iter().cloned().collect();
    sorted_self_emails.sort_unstable();
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());

    let reusable_repos = if cache.branch_scope.as_ref() == Some(&prefs.branch_scope)
        && cache.use_mailmap == prefs.use_mailmap
        && cache.date_basis == prefs.date_basis
        && cache.author_alias_groups == prefs.author_alias_groups
        && cache.self_emails == sorted_self_emails
        && cache.local_offset_secs == local_offset_secs
    {
        Some(&cache.repos)
    } else {
        None
    };

    let resolver = githunk_activity::AuthorIdentityResolver::new(
        &prefs.author_alias_groups,
        &batch.self_emails,
    );

    let mut next_repos: HashMap<PathBuf, PetRepoActivityDigest> = HashMap::new();
    let mut active_common_dirs: Vec<PathBuf> = Vec::new();
    let mut rescanned_count = 0usize;

    for entry in batch.entries {
        let githunk_git_core::ActivityRepoStatus::Ready { context, .. } = entry.status else {
            continue;
        };
        let cached_digest = reusable_repos.and_then(|map| map.get(&context.common_dir));
        if let Some(target) = scope_repo
            && &context.common_dir != target
        {
            if let Some(digest) = cached_digest {
                next_repos.insert(context.common_dir.clone(), digest.clone());
            }
            continue;
        }

        let fingerprint_matches = cached_digest.is_some_and(|digest| {
            githunk_git_core::compute_activity_refs_fingerprint(&context, &prefs.branch_scope)
                .is_ok_and(|fp| fp == digest.refs_fingerprint)
        });
        if fingerprint_matches {
            if let Some(digest) = cached_digest {
                next_repos.insert(context.common_dir.clone(), digest.clone());
                active_common_dirs.push(context.common_dir);
            }
            continue;
        }

        let outcome = githunk_activity::scanner::scan_repo_headers_or_cached(
            cli,
            cache_dir,
            &context,
            &prefs.branch_scope,
            prefs.use_mailmap,
            None,
        );
        match outcome.result {
            Ok(Some(fresh_scan)) => {
                let digest = digest_repo_activity_scan(
                    &fresh_scan,
                    &resolver,
                    prefs.date_basis,
                    local_offset_secs,
                );
                next_repos.insert(context.common_dir.clone(), digest);
                active_common_dirs.push(context.common_dir);
                rescanned_count += 1;
            }
            Ok(None) | Err(_) => {
                if let Some(digest) = cached_digest {
                    next_repos.insert(context.common_dir.clone(), digest.clone());
                    active_common_dirs.push(context.common_dir);
                }
            }
        }
    }

    let selected_digests: Vec<&PetRepoActivityDigest> = active_common_dirs
        .iter()
        .filter_map(|dir| next_repos.get(dir))
        .collect();
    let summary = merge_pet_activity_digests(&selected_digests);
    let next_cache = PetActivityHeaderCache {
        branch_scope: Some(prefs.branch_scope.clone()),
        use_mailmap: prefs.use_mailmap,
        date_basis: prefs.date_basis,
        author_alias_groups: prefs.author_alias_groups.clone(),
        self_emails: sorted_self_emails,
        local_offset_secs,
        repos: next_repos,
    };
    (summary, next_cache, rescanned_count)
}

impl GitHunk {
    /// Refreshes the pet's commit activity summary immediately in the background
    /// without requiring the user to open the lazy `ActivityView` first.
    pub(crate) fn refresh_pet_activity_summary(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(None, cx);
    }

    /// Coalesces rapid repository invalidations (stage/commit/push/snapshot bursts)
    /// before checking `refs_fingerprint` and rescanning only changed repositories.
    pub(crate) fn schedule_pet_activity_summary_refresh(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(Some(PET_ACTIVITY_REFRESH_DEBOUNCE), cx);
    }

    fn spawn_pet_activity_summary_refresh(
        &mut self,
        debounce: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pet.species == PetSpecies::None {
            self.pet_activity_scan_task = None;
            return;
        }
        let mut open_paths: Vec<PathBuf> = Vec::new();
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            open_paths.push(Self::persisted_tab_path(tab_ref));
            if !tab_ref.parent_stack.is_empty() {
                open_paths.push(tab_ref.active_worktree.clone());
            }
        }
        let recent_paths = self.tab_state.workspaces.repository_paths();
        if open_paths.is_empty() && recent_paths.is_empty() {
            self.pet_activity_scan_task = None;
            return;
        }
        let scope_repo = match self.settings_form.settings.pet.activity_scope {
            PetActivityScope::AllRepositories => None,
            PetActivityScope::CurrentRepository => self.active_tab().and_then(|tab| {
                let tab_ref = tab.read(cx);
                tab_ref.common_dir.clone().or_else(|| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.common_dir.clone())
                })
            }),
        };
        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cli = self.cli.clone();
        let cache_dir = self.activity_cache_dir.clone();
        let cache = self.pet_activity_cache.clone();
        self.pet_activity_scan_gen = self.pet_activity_scan_gen.wrapping_add(1);
        let scan_gen = self.pet_activity_scan_gen;
        let app_weak = cx.weak_entity();
        self.pet_activity_scan_task = Some(cx.spawn(async move |_, cx| {
            if let Some(delay) = debounce {
                cx.background_executor().timer(delay).await;
            }
            // Run on GPUI's background executor rather than `DiffAndMetadata` so
            // multi-repo activity scans never queue behind or starve foreground
            // diff and snapshot loads.
            let (summary, next_cache, _rescanned) = cx
                .background_executor()
                .spawn(async move {
                    scan_pet_activity_with_cache(
                        &cli,
                        Some(cache_dir.as_path()),
                        &open_paths,
                        &recent_paths,
                        scope_repo.as_ref(),
                        &prefs,
                        &cache,
                    )
                })
                .await;
            app_weak
                .update(cx, |app, cx| {
                    app.pet_activity_cache = next_cache;
                    if app.pet_activity_scan_gen == scan_gen {
                        app.update_pet_activity_summary(summary, cx);
                    }
                })
                .ok();
        }));
    }

    pub(crate) fn sync_pet_runtime(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (term_scope, _) = self.active_terminal_scope(cx);
        let active_term_view = match term_scope {
            Some(ref key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .and_then(TerminalSessionGroup::active_view),
            None => self.bottom_panel.fallback_terminal_sessions.active_view(),
        };
        self.bottom_panel.terminal_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && active_term_view.is_some_and(|view| {
                use gpui_kit::Focusable;
                view.read(cx).focus_handle(cx).is_focused(window)
            });

        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        let modal_open = self.command_palette_open
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some();

        let (review_viewed, review_total) = self
            .review_context(cx)
            .map(|ctx| self.review_progress(&ctx, cx))
            .unwrap_or((0, 0));

        let win_w_bits = win_size.0.to_bits();
        let win_h_bits = win_size.1.to_bits();
        let rem_scale_bits = rem_scale.to_bits();
        let active_tab = self.active_tab();

        // Zero-allocation fast path: avoid cloning `repo_name`/`busy_label` or
        // scanning `changes` for conflicts on every render frame when nothing
        // feeding the pet runtime has changed.
        let (fast, raw_busy_matches) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let is_busy = repo.shows_titlebar_progress();
            let raw_busy_ref = if is_busy { repo.busy.as_deref() } else { None };
            let changes = repo.changes();
            let snap = repo.snapshot.as_ref();
            let fast = PetRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy,
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: Some(repo.id),
                active_tab_generation: repo.generation,
                changes_ptr: changes.as_ptr() as usize,
                changes_len: changes.len(),
                merge_head_present: snap.is_some_and(|s| s.merge_head.is_some()),
                rebase_in_progress: snap.is_some_and(|s| s.rebase_in_progress),
                bisect_in_progress: snap.is_some_and(|s| s.bisect_in_progress),
            };
            let matches = self
                .last_pet_runtime_sync
                .as_ref()
                .is_some_and(|prev| prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref);
            (fast, matches)
        } else {
            let raw_busy_ref = self.tab_state.open_busy.as_deref();
            let fast = PetRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy: raw_busy_ref.is_some(),
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: None,
                active_tab_generation: 0,
                changes_ptr: 0,
                changes_len: 0,
                merge_head_present: false,
                rebase_in_progress: false,
                bisect_in_progress: false,
            };
            let matches = self
                .last_pet_runtime_sync
                .as_ref()
                .is_some_and(|prev| prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref);
            (fast, matches)
        };

        if raw_busy_matches {
            return;
        }

        let is_busy = fast.is_busy;
        let (raw_busy_label, busy_label, workspace) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let raw_busy = if is_busy { repo.busy.clone() } else { None };
            let label = if is_busy {
                raw_busy
                    .clone()
                    .or_else(|| Some(t!("common.loading").to_string()))
            } else {
                None
            };
            let repo_name = repo.repo_name();
            let changes = repo.changes();
            let dirty_count = changes.len();
            let conflict_count = changes.iter().filter(|c| c.is_conflict()).count();
            let alert_state = if let Some(snap) = repo.snapshot.as_ref() {
                if conflict_count > 0 || snap.merge_head.is_some() {
                    PetRepoAlertState::Conflict
                } else if snap.rebase_in_progress {
                    PetRepoAlertState::Rebasing
                } else if snap.bisect_in_progress {
                    PetRepoAlertState::Bisecting
                } else {
                    PetRepoAlertState::Normal
                }
            } else {
                PetRepoAlertState::Normal
            };
            (
                raw_busy,
                label,
                PetWorkspaceContext {
                    repo_name,
                    alert_state,
                    conflict_count,
                    dirty_count,
                    review_viewed,
                    review_total,
                },
            )
        } else {
            let open_busy = self.tab_state.open_busy.clone();
            (open_busy.clone(), open_busy, PetWorkspaceContext::default())
        };

        if let Some(prev) = self.last_pet_runtime_sync.as_ref()
            && prev.fast.win_w_bits == win_w_bits
            && prev.fast.win_h_bits == win_h_bits
            && prev.fast.rem_scale_bits == rem_scale_bits
            && prev.fast.is_busy == is_busy
            && prev.fast.modal_open == modal_open
            && prev.busy_label == busy_label
            && prev.workspace == workspace
        {
            self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
                fast,
                raw_busy_label,
                busy_label,
                workspace,
            });
            return;
        }
        self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
            fast,
            raw_busy_label,
            busy_label: busy_label.clone(),
            workspace: workspace.clone(),
        });

        // Deferred so the cached main view never records the controller as accessed;
        // otherwise every pet tick would redraw the main window.
        let controller = self.pet_controller.clone();
        cx.defer(move |cx| {
            controller.update(cx, |ctrl, cx| {
                ctrl.sync_window_and_busy(win_size, rem_scale, is_busy, busy_label, modal_open, cx);
                ctrl.sync_workspace_context(workspace, cx);
            });
        });
    }

    pub(crate) fn pet_git_event(&mut self, event: PetGitEvent, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_git_event(event, cx);
        });
    }

    pub(crate) fn notify_terminal_pet_alert(
        &mut self,
        _view: &Entity<ui::TerminalView>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_terminal_pet_alert(cx);
    }

    pub(crate) fn trigger_terminal_pet_alert(&mut self, cx: &mut Context<Self>) {
        if !self.settings_form.settings.pet.species.is_visible()
            || self.settings_form.settings.pet.quiet_mode
        {
            return;
        }
        let terminal_visible_and_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && self.bottom_panel.terminal_focused;
        if terminal_visible_and_focused {
            return;
        }
        let now = std::time::Instant::now();
        if self
            .bottom_panel
            .last_terminal_pet_alert
            .is_some_and(|prev| {
                now.saturating_duration_since(prev) < std::time::Duration::from_secs(15)
            })
        {
            return;
        }
        self.bottom_panel.last_terminal_pet_alert = Some(now);
        self.pet_git_event(PetGitEvent::TerminalCommandFinished, cx);
    }

    pub(crate) fn notify_pet_typing_pulse(&mut self, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.notify_typing_pulse(cx);
        });
    }

    pub(crate) fn pet_commit_success(&mut self, summary: &str, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_commit(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
        let first_line = summary.lines().next().unwrap_or("").to_owned();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_commit_with_summary(&first_line, cx);
        });
    }

    pub(crate) fn pet_file_reviewed(&mut self, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_file_reviewed(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
    }

    pub(crate) fn set_pet_habitat(&mut self, habitat: PetHabitatMode, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.habitat != habitat {
            self.settings_form.settings.pet.habitat = habitat;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_species(&mut self, species: PetSpecies, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.species != species {
            let was_none = self.settings_form.settings.pet.species == PetSpecies::None;
            self.settings_form.settings.pet.species = species;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            if was_none && species != PetSpecies::None {
                self.refresh_pet_activity_summary(cx);
            }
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
            self.refresh_pet_activity_summary(cx);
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

    pub(crate) fn set_pet_typing_accompaniment(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.typing_accompaniment != enabled {
            self.settings_form.settings.pet.typing_accompaniment = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_workspace_awareness(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.workspace_awareness != enabled {
            self.settings_form.settings.pet.workspace_awareness = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_reduced_motion(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.reduced_motion != enabled {
            self.settings_form.settings.pet.reduced_motion = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_pet_quiet_mode(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.quiet_mode != quiet {
            self.settings_form.settings.pet.quiet_mode = quiet;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    use chrono::{Local, NaiveDate};

    use super::{digest_repo_activity_scan, merge_pet_activity_digests};

    fn make_commit(
        oid_byte: u8,
        author_ix: u32,
        ts: i64,
        is_merge: bool,
    ) -> githunk_git_core::ActivityCommitRecord {
        let mut oid = [0u8; 20];
        oid[0] = oid_byte;
        githunk_git_core::ActivityCommitRecord {
            oid,
            author_ix,
            authored_ts: ts,
            committed_ts: ts,
            is_merge,
        }
    }

    #[test]
    fn pet_activity_digest_matches_build_pet_activity_summary() {
        let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
        let ts_for = |date: NaiveDate, h: u32, m: u32| -> i64 {
            date.and_hms_opt(h, m, 0)
                .unwrap()
                .and_utc()
                .timestamp()
                .saturating_sub(local_offset_secs)
        };

        let day_a = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let day_b = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let day_c = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();

        let scan_a = githunk_git_core::RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-a/.git"),
            refs_fingerprint: 111,
            tip_oids: Vec::new(),
            authors: vec![
                githunk_git_core::RawActivityAuthor {
                    name: "Me".into(),
                    email: "me@example.com".into(),
                },
                githunk_git_core::RawActivityAuthor {
                    name: "Other".into(),
                    email: "other@example.com".into(),
                },
            ],
            commits: vec![
                make_commit(1, 0, ts_for(day_a, 7, 15), false),
                make_commit(2, 0, ts_for(day_a, 23, 30), false),
                make_commit(3, 0, ts_for(day_a, 12, 0), true),
                make_commit(4, 1, ts_for(day_b, 10, 0), false),
                make_commit(5, 0, ts_for(day_c, 14, 0), false),
            ],
        };

        let scan_b = githunk_git_core::RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-b/.git"),
            refs_fingerprint: 222,
            tip_oids: Vec::new(),
            authors: vec![githunk_git_core::RawActivityAuthor {
                name: "Me".into(),
                email: "me@example.com".into(),
            }],
            commits: vec![
                make_commit(6, 0, ts_for(day_b, 8, 30), false),
                make_commit(7, 0, ts_for(day_b, 2, 59), false),
            ],
        };

        let self_emails = HashSet::from(["me@example.com".to_string()]);
        let resolver = githunk_activity::AuthorIdentityResolver::new(&[], &self_emails);
        let empty_stats = HashMap::new();
        let inputs = vec![
            githunk_activity::model::RepoActivityInput {
                common_dir: scan_a.common_dir.as_path(),
                work_dir: Path::new("/tmp/repo-a"),
                display_name: "repo-a",
                scan: &scan_a,
                line_stats: &empty_stats,
            },
            githunk_activity::model::RepoActivityInput {
                common_dir: scan_b.common_dir.as_path(),
                work_dir: Path::new("/tmp/repo-b"),
                display_name: "repo-b",
                scan: &scan_b,
                line_stats: &empty_stats,
            },
        ];

        let expected = githunk_activity::build_pet_activity_summary(
            &inputs,
            &resolver,
            githunk_activity::ActivityDateBasis::AuthorDate,
            None,
        );

        let digest_a = digest_repo_activity_scan(
            &scan_a,
            &resolver,
            githunk_activity::ActivityDateBasis::AuthorDate,
            local_offset_secs,
        );
        let digest_b = digest_repo_activity_scan(
            &scan_b,
            &resolver,
            githunk_activity::ActivityDateBasis::AuthorDate,
            local_offset_secs,
        );
        let actual = merge_pet_activity_digests(&[&digest_a, &digest_b]);

        assert_eq!(actual, expected);
        assert_eq!(actual.early_bird_commits, 2);
        assert_eq!(actual.night_owl_commits, 2);
        assert_eq!(actual.max_weekly_repos, 2);
    }

    #[test]
    fn pet_runtime_fast_key_detects_state_changes() {
        use super::PetRuntimeFastKey;
        let base = PetRuntimeFastKey {
            win_w_bits: 1200.0_f32.to_bits(),
            win_h_bits: 800.0_f32.to_bits(),
            rem_scale_bits: 1.0_f32.to_bits(),
            is_busy: false,
            modal_open: false,
            review_viewed: 0,
            review_total: 3,
            active_tab_id: Some(1),
            active_tab_generation: 4,
            changes_ptr: 0x1000,
            changes_len: 2,
            merge_head_present: false,
            rebase_in_progress: false,
            bisect_in_progress: false,
        };
        assert_eq!(base, base);
        let mut changed = base;
        changed.changes_len = 3;
        assert_ne!(base, changed);
        let mut busy = base;
        busy.is_busy = true;
        assert_ne!(base, busy);
    }
}
