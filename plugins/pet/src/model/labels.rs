use gpui_kit::SharedString;

use super::*;

impl PetSpecies {
    pub fn label(self) -> SharedString {
        match self {
            PetSpecies::Cat => rust_i18n::t!("pet.species.cat").to_string().into(),
            PetSpecies::Dog => rust_i18n::t!("pet.species.dog").to_string().into(),
            PetSpecies::Fox => rust_i18n::t!("pet.species.fox").to_string().into(),
            PetSpecies::Shiba => rust_i18n::t!("pet.species.shiba").to_string().into(),
            PetSpecies::Dino => rust_i18n::t!("pet.species.dino").to_string().into(),
            PetSpecies::None => rust_i18n::t!("pet.species.none").to_string().into(),
        }
    }

    pub fn feed_message(self) -> String {
        match self {
            PetSpecies::Cat | PetSpecies::None => rust_i18n::t!("pet.feed.cat").to_string(),
            PetSpecies::Dog => rust_i18n::t!("pet.feed.dog").to_string(),
            PetSpecies::Fox => rust_i18n::t!("pet.feed.fox").to_string(),
            PetSpecies::Shiba => rust_i18n::t!("pet.feed.shiba").to_string(),
            PetSpecies::Dino => rust_i18n::t!("pet.feed.dino").to_string(),
        }
    }

    pub fn trick_message(self) -> String {
        match self {
            PetSpecies::Cat | PetSpecies::None => rust_i18n::t!("pet.trick.cat").to_string(),
            PetSpecies::Dog => rust_i18n::t!("pet.trick.dog").to_string(),
            PetSpecies::Fox => rust_i18n::t!("pet.trick.fox").to_string(),
            PetSpecies::Shiba => rust_i18n::t!("pet.trick.shiba").to_string(),
            PetSpecies::Dino => rust_i18n::t!("pet.trick.dino").to_string(),
        }
    }
}

impl PetMood {
    pub fn label(self) -> SharedString {
        match self {
            PetMood::OnFire => rust_i18n::t!("pet.mood.on_fire").to_string().into(),
            PetMood::Chill => rust_i18n::t!("pet.mood.chill").to_string().into(),
            PetMood::Sleepy => rust_i18n::t!("pet.mood.sleepy").to_string().into(),
            PetMood::Hibernate => rust_i18n::t!("pet.mood.hibernate").to_string().into(),
        }
    }
}

impl PetAccessory {
    pub fn label(self) -> SharedString {
        match self {
            PetAccessory::CoffeeCup => rust_i18n::t!("pet.accessory.coffee_cup").to_string().into(),
            PetAccessory::StarHat => rust_i18n::t!("pet.accessory.star_hat").to_string().into(),
            PetAccessory::Scarf => rust_i18n::t!("pet.accessory.scarf").to_string().into(),
            PetAccessory::Cape => rust_i18n::t!("pet.accessory.cape").to_string().into(),
            PetAccessory::Goggles => rust_i18n::t!("pet.accessory.goggles").to_string().into(),
            PetAccessory::Halo => rust_i18n::t!("pet.accessory.halo").to_string().into(),
            PetAccessory::Crown => rust_i18n::t!("pet.accessory.crown").to_string().into(),
            PetAccessory::Glasses => rust_i18n::t!("pet.accessory.glasses").to_string().into(),
            PetAccessory::Bowtie => rust_i18n::t!("pet.accessory.bowtie").to_string().into(),
            PetAccessory::HardHat => rust_i18n::t!("pet.accessory.hard_hat").to_string().into(),
        }
    }
}

impl PetBondTier {
    pub fn label(self) -> SharedString {
        match self {
            PetBondTier::Acquaintance => rust_i18n::t!("pet.bond.acquaintance").to_string().into(),
            PetBondTier::Familiar => rust_i18n::t!("pet.bond.familiar").to_string().into(),
            PetBondTier::Synced => rust_i18n::t!("pet.bond.synced").to_string().into(),
            PetBondTier::Soulmate => rust_i18n::t!("pet.bond.soulmate").to_string().into(),
        }
    }
}

impl PetAchievement {
    pub fn label(self) -> SharedString {
        match self {
            PetAchievement::FirstCommit => rust_i18n::t!("pet.achievement.first_commit")
                .to_string()
                .into(),
            PetAchievement::EarlyBird => rust_i18n::t!("pet.achievement.early_bird")
                .to_string()
                .into(),
            PetAchievement::NightOwl => rust_i18n::t!("pet.achievement.night_owl")
                .to_string()
                .into(),
            PetAchievement::Streak7 => rust_i18n::t!("pet.achievement.streak_7").to_string().into(),
            PetAchievement::Streak30 => rust_i18n::t!("pet.achievement.streak_30")
                .to_string()
                .into(),
            PetAchievement::MultiRepo => rust_i18n::t!("pet.achievement.multi_repo")
                .to_string()
                .into(),
            PetAchievement::CodeCleaner => rust_i18n::t!("pet.achievement.code_cleaner")
                .to_string()
                .into(),
            PetAchievement::LegendRank => rust_i18n::t!("pet.achievement.legend_rank")
                .to_string()
                .into(),
            PetAchievement::FocusCompanion => rust_i18n::t!("pet.achievement.focus_companion")
                .to_string()
                .into(),
            PetAchievement::BondSynced => rust_i18n::t!("pet.achievement.bond_synced")
                .to_string()
                .into(),
            PetAchievement::ConflictSolver => rust_i18n::t!("pet.achievement.conflict_solver")
                .to_string()
                .into(),
            PetAchievement::ReviewMentor => rust_i18n::t!("pet.achievement.review_mentor")
                .to_string()
                .into(),
        }
    }
}

impl PetDaypart {
    pub fn label(self) -> SharedString {
        match self {
            PetDaypart::EarlyMorning => rust_i18n::t!("pet.daypart.early_morning")
                .to_string()
                .into(),
            PetDaypart::MorningWork => rust_i18n::t!("pet.daypart.morning_work").to_string().into(),
            PetDaypart::MiddayBreak => rust_i18n::t!("pet.daypart.midday_break").to_string().into(),
            PetDaypart::AfternoonTea => rust_i18n::t!("pet.daypart.afternoon_tea")
                .to_string()
                .into(),
            PetDaypart::EveningWindDown => rust_i18n::t!("pet.daypart.evening_wind_down")
                .to_string()
                .into(),
            PetDaypart::NightCompanion => rust_i18n::t!("pet.daypart.night_companion")
                .to_string()
                .into(),
            PetDaypart::LateNight => rust_i18n::t!("pet.daypart.late_night").to_string().into(),
        }
    }
}

impl PetRoutineActivity {
    pub fn label(self) -> SharedString {
        match self {
            Self::MorningStretch => rust_i18n::t!("pet.routine.morning_stretch")
                .to_string()
                .into(),
            Self::MorningCoffee => rust_i18n::t!("pet.routine.morning_coffee")
                .to_string()
                .into(),
            Self::FocusedPatrol => rust_i18n::t!("pet.routine.focused_patrol")
                .to_string()
                .into(),
            Self::LunchSnack => rust_i18n::t!("pet.routine.lunch_snack").to_string().into(),
            Self::MiddayNap => rust_i18n::t!("pet.routine.midday_nap").to_string().into(),
            Self::AfternoonTea => rust_i18n::t!("pet.routine.afternoon_tea")
                .to_string()
                .into(),
            Self::SunsetStroll => rust_i18n::t!("pet.routine.sunset_stroll")
                .to_string()
                .into(),
            Self::NightLamp => rust_i18n::t!("pet.routine.night_lamp").to_string().into(),
            Self::LateNightDoze => rust_i18n::t!("pet.routine.late_night_doze")
                .to_string()
                .into(),
            Self::WeekendLounge => rust_i18n::t!("pet.routine.weekend_lounge")
                .to_string()
                .into(),
        }
    }

    pub fn status_label(self) -> SharedString {
        match self {
            Self::MorningStretch => rust_i18n::t!("pet.routine.status.morning_stretch")
                .to_string()
                .into(),
            Self::MorningCoffee => rust_i18n::t!("pet.routine.status.morning_coffee")
                .to_string()
                .into(),
            Self::FocusedPatrol => rust_i18n::t!("pet.routine.status.focused_patrol")
                .to_string()
                .into(),
            Self::LunchSnack => rust_i18n::t!("pet.routine.status.lunch_snack")
                .to_string()
                .into(),
            Self::MiddayNap => rust_i18n::t!("pet.routine.status.midday_nap")
                .to_string()
                .into(),
            Self::AfternoonTea => rust_i18n::t!("pet.routine.status.afternoon_tea")
                .to_string()
                .into(),
            Self::SunsetStroll => rust_i18n::t!("pet.routine.status.sunset_stroll")
                .to_string()
                .into(),
            Self::NightLamp => rust_i18n::t!("pet.routine.status.night_lamp")
                .to_string()
                .into(),
            Self::LateNightDoze => rust_i18n::t!("pet.routine.status.late_night_doze")
                .to_string()
                .into(),
            Self::WeekendLounge => rust_i18n::t!("pet.routine.status.weekend_lounge")
                .to_string()
                .into(),
        }
    }

    pub fn bubble_message(self) -> String {
        match self {
            Self::MorningStretch => rust_i18n::t!("pet.routine.bubble.morning_stretch").to_string(),
            Self::MorningCoffee => rust_i18n::t!("pet.routine.bubble.morning_coffee").to_string(),
            Self::FocusedPatrol => rust_i18n::t!("pet.routine.bubble.focused_patrol").to_string(),
            Self::LunchSnack => rust_i18n::t!("pet.routine.bubble.lunch_snack").to_string(),
            Self::MiddayNap => rust_i18n::t!("pet.routine.bubble.midday_nap").to_string(),
            Self::AfternoonTea => rust_i18n::t!("pet.routine.bubble.afternoon_tea").to_string(),
            Self::SunsetStroll => rust_i18n::t!("pet.routine.bubble.sunset_stroll").to_string(),
            Self::NightLamp => rust_i18n::t!("pet.routine.bubble.night_lamp").to_string(),
            Self::LateNightDoze => rust_i18n::t!("pet.routine.bubble.late_night_doze").to_string(),
            Self::WeekendLounge => rust_i18n::t!("pet.routine.bubble.weekend_lounge").to_string(),
        }
    }
}
