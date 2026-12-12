use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate, Weekday};

use crate::model::{
    PetAccessory, PetAchievement, PetActivityDay, PetActivitySummary, PetGrowthSnapshot, PetMood,
    PetSettings, PetSpecies, PetStage,
};

const DAILY_COMMIT_XP: u64 = 10;
const DAILY_COMMIT_XP_CAP: u64 = 100;
const ACTIVE_DAY_BONUS_XP: u64 = 15;
const MAX_STREAK_BONUS_DAYS: u32 = 10;
const STREAK_BONUS_PCT_PER_DAY: u64 = 5;

fn is_weekend(date: NaiveDate) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Pure function computing XP, level, stage, mood, streaks, and unlocked rewards
/// from aggregated user activity and persisted pet settings.
pub fn compute_pet_growth(
    summary: &PetActivitySummary,
    settings: &PetSettings,
    today: NaiveDate,
) -> PetGrowthSnapshot {
    let mut day_map: BTreeMap<NaiveDate, PetActivityDay> = BTreeMap::new();
    for &day in &summary.days {
        if day.date > today {
            continue;
        }
        day_map
            .entry(day.date)
            .and_modify(|existing| {
                existing.commits = existing.commits.saturating_add(day.commits);
                existing.insertions = existing.insertions.saturating_add(day.insertions);
                existing.deletions = existing.deletions.saturating_add(day.deletions);
            })
            .or_insert(day);
    }

    let mut total_xp: u64 = 0;
    let mut total_commits: u64 = 0;
    let mut longest_streak: u32 = 0;
    let mut running_streak: u32 = 0;
    let mut code_cleaner_unlocked = false;

    if let Some((&first_date, _)) = day_map.iter().next() {
        let mut cursor = first_date;
        while cursor <= today {
            if let Some(day) = day_map.get(&cursor)
                && day.commits > 0
            {
                total_commits = total_commits.saturating_add(u64::from(day.commits));
                running_streak = running_streak.saturating_add(1);
                longest_streak = longest_streak.max(running_streak);

                let commit_xp = (u64::from(day.commits) * DAILY_COMMIT_XP).min(DAILY_COMMIT_XP_CAP);
                let base_xp = commit_xp + ACTIVE_DAY_BONUS_XP;
                let multiplier_pct = 100
                    + u64::from(running_streak.min(MAX_STREAK_BONUS_DAYS))
                        * STREAK_BONUS_PCT_PER_DAY;
                total_xp = total_xp.saturating_add((base_xp * multiplier_pct) / 100);

                if day.deletions > day.insertions && day.deletions >= 200 {
                    code_cleaner_unlocked = true;
                }
            } else if !(settings.weekend_streak_freeze && is_weekend(cursor)) {
                running_streak = 0;
            }
            cursor += Duration::days(1);
        }
    }

    let today_commits = day_map.get(&today).map_or(0, |d| d.commits);

    // Current streak: count backwards from today (or from the last active day if
    // today hasn't had a commit yet and only frozen weekend days sit in between,
    // or if yesterday was active).
    let current_streak = compute_current_streak(&day_map, today, settings.weekend_streak_freeze);
    longest_streak = longest_streak.max(current_streak);

    let inactive_workdays =
        count_inactive_workdays_since_last_commit(&day_map, today, settings.weekend_streak_freeze);

    let mood = if today_commits > 0 || current_streak >= 3 {
        PetMood::OnFire
    } else if inactive_workdays < 3 {
        PetMood::Chill
    } else if inactive_workdays <= 7 {
        PetMood::Sleepy
    } else {
        PetMood::Hibernate
    };

    let stage = PetStage::from_xp(total_xp);
    let level = stage.level();
    let stage_xp = total_xp.saturating_sub(stage.xp_floor());
    let next_stage_xp = stage.next_stage_xp();

    let mut unlocked_achievements = Vec::new();
    let mut unlocked_accessories = settings.unlocked_accessories.clone();
    let mut unlocked_species = settings.unlocked_species.clone();

    let mut push_acc = |acc: PetAccessory| {
        if !unlocked_accessories.contains(&acc) {
            unlocked_accessories.push(acc);
        }
    };
    let mut push_species = |sp: PetSpecies| {
        if !sp.is_default_unlocked() && !unlocked_species.contains(&sp) {
            unlocked_species.push(sp);
        }
    };

    if total_commits >= 1 {
        unlocked_achievements.push(PetAchievement::FirstCommit);
    }
    if summary.early_bird_commits >= 10 {
        unlocked_achievements.push(PetAchievement::EarlyBird);
        push_acc(PetAccessory::CoffeeCup);
    }
    if summary.night_owl_commits >= 10 {
        unlocked_achievements.push(PetAchievement::NightOwl);
        push_acc(PetAccessory::StarHat);
    }
    if longest_streak >= 7 {
        unlocked_achievements.push(PetAchievement::Streak7);
        push_acc(PetAccessory::Scarf);
    }
    if longest_streak >= 30 {
        unlocked_achievements.push(PetAchievement::Streak30);
        push_acc(PetAccessory::Cape);
        push_species(PetSpecies::Fox);
    }
    if summary.max_weekly_repos >= 3 {
        unlocked_achievements.push(PetAchievement::MultiRepo);
        push_acc(PetAccessory::Goggles);
        push_species(PetSpecies::Dino);
    }
    if code_cleaner_unlocked {
        unlocked_achievements.push(PetAchievement::CodeCleaner);
        push_acc(PetAccessory::Halo);
    }
    if stage == PetStage::Legend {
        unlocked_achievements.push(PetAchievement::LegendRank);
        push_acc(PetAccessory::Crown);
        push_species(PetSpecies::Shiba);
    }

    PetGrowthSnapshot {
        total_xp,
        level,
        stage,
        stage_xp,
        next_stage_xp,
        mood,
        current_streak,
        longest_streak,
        today_commits,
        total_commits,
        unlocked_achievements,
        unlocked_accessories,
        unlocked_species,
    }
}

fn compute_current_streak(
    day_map: &BTreeMap<NaiveDate, PetActivityDay>,
    today: NaiveDate,
    weekend_freeze: bool,
) -> u32 {
    if day_map.is_empty() {
        return 0;
    }
    let Some((&first_date, _)) = day_map.iter().next() else {
        return 0;
    };

    // If today has no commits yet, allow the streak ending on the most recent
    // non-frozen day (yesterday, or Friday if today is Sat/Sun/Mon with freeze)
    // to remain alive during the current day.
    let mut cursor = today;
    let has_today = day_map.get(&today).is_some_and(|d| d.commits > 0);
    if !has_today {
        cursor -= Duration::days(1);
        while cursor >= first_date
            && weekend_freeze
            && is_weekend(cursor)
            && !day_map.get(&cursor).is_some_and(|d| d.commits > 0)
        {
            cursor -= Duration::days(1);
        }
    }

    let mut streak = 0u32;
    while cursor >= first_date {
        if day_map.get(&cursor).is_some_and(|d| d.commits > 0) {
            streak = streak.saturating_add(1);
        } else if !(weekend_freeze && is_weekend(cursor)) {
            break;
        }
        cursor -= Duration::days(1);
    }
    streak
}

fn count_inactive_workdays_since_last_commit(
    day_map: &BTreeMap<NaiveDate, PetActivityDay>,
    today: NaiveDate,
    weekend_freeze: bool,
) -> u32 {
    let last_active = day_map
        .iter()
        .rev()
        .find(|(_, d)| d.commits > 0)
        .map(|(&date, _)| date);
    let Some(last_active) = last_active else {
        // New user with no history yet: stay Chill rather than immediately sleeping.
        return 0;
    };
    if last_active >= today {
        return 0;
    }
    let mut missed = 0u32;
    let mut cursor = last_active + Duration::days(1);
    while cursor <= today {
        if !(weekend_freeze && is_weekend(cursor)) {
            missed = missed.saturating_add(1);
        }
        cursor += Duration::days(1);
    }
    missed
}
