use chrono::NaiveDate;
use gpui_kit::SharedString;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetSpecies {
    #[default]
    Cat,
    Dog,
    Fox,
    Shiba,
    Dino,
    None,
}

impl PetSpecies {
    pub const ALL_ANIMALS: [PetSpecies; 5] = [
        PetSpecies::Cat,
        PetSpecies::Dog,
        PetSpecies::Fox,
        PetSpecies::Shiba,
        PetSpecies::Dino,
    ];

    pub fn is_default_unlocked(self) -> bool {
        matches!(self, Self::Cat | Self::Dog | Self::None)
    }

    pub fn is_unlocked(self, unlocked: &[PetSpecies]) -> bool {
        self.is_default_unlocked() || unlocked.contains(&self)
    }

    pub fn is_visible(self) -> bool {
        self != Self::None
    }

    pub fn default_nickname(self) -> &'static str {
        match self {
            Self::Cat => "Momo",
            Self::Dog => "Biscuit",
            Self::Fox => "Kitsune",
            Self::Shiba => "Mochi",
            Self::Dino => "Rex",
            Self::None => "",
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PetStage {
    #[default]
    Baby,
    Junior,
    Adult,
    Legend,
}

impl PetStage {
    pub const JUNIOR_XP: u64 = 150;
    pub const ADULT_XP: u64 = 600;
    pub const LEGEND_XP: u64 = 2_000;

    pub fn from_xp(total_xp: u64) -> Self {
        if total_xp >= Self::LEGEND_XP {
            Self::Legend
        } else if total_xp >= Self::ADULT_XP {
            Self::Adult
        } else if total_xp >= Self::JUNIOR_XP {
            Self::Junior
        } else {
            Self::Baby
        }
    }

    pub fn level(self) -> u8 {
        match self {
            Self::Baby => 1,
            Self::Junior => 2,
            Self::Adult => 3,
            Self::Legend => 4,
        }
    }

    pub fn xp_floor(self) -> u64 {
        match self {
            Self::Baby => 0,
            Self::Junior => Self::JUNIOR_XP,
            Self::Adult => Self::ADULT_XP,
            Self::Legend => Self::LEGEND_XP,
        }
    }

    pub fn next_stage_xp(self) -> Option<u64> {
        match self {
            Self::Baby => Some(Self::JUNIOR_XP),
            Self::Junior => Some(Self::ADULT_XP),
            Self::Adult => Some(Self::LEGEND_XP),
            Self::Legend => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetMood {
    OnFire,
    #[default]
    Chill,
    Sleepy,
    Hibernate,
}

impl PetMood {
    pub fn is_sleep_state(self) -> bool {
        matches!(self, Self::Sleepy | Self::Hibernate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetAccessory {
    CoffeeCup,
    StarHat,
    Scarf,
    Cape,
    Goggles,
    Halo,
    Crown,
}

impl PetAccessory {
    pub const ALL: [PetAccessory; 7] = [
        PetAccessory::CoffeeCup,
        PetAccessory::StarHat,
        PetAccessory::Scarf,
        PetAccessory::Cape,
        PetAccessory::Goggles,
        PetAccessory::Halo,
        PetAccessory::Crown,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetAchievement {
    FirstCommit,
    EarlyBird,
    NightOwl,
    Streak7,
    Streak30,
    MultiRepo,
    CodeCleaner,
    LegendRank,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetHabitatMode {
    #[default]
    Docked,
    FreeRoam,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetWanderZone {
    #[default]
    EdgesPreferred,
    FullWindow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetActivityScope {
    #[default]
    AllRepositories,
    CurrentRepository,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetWeather {
    #[default]
    Sunny,
    Rainy,
    Thunder,
    Snowy,
}

impl PetWeather {
    pub const ALL: [PetWeather; 4] = [
        PetWeather::Sunny,
        PetWeather::Rainy,
        PetWeather::Thunder,
        PetWeather::Snowy,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetWeatherMode {
    #[default]
    Auto,
    Sunny,
    Rainy,
    Thunder,
    Snowy,
}

impl PetWeatherMode {
    pub fn fixed_weather(self) -> Option<PetWeather> {
        match self {
            Self::Auto => None,
            Self::Sunny => Some(PetWeather::Sunny),
            Self::Rainy => Some(PetWeather::Rainy),
            Self::Thunder => Some(PetWeather::Thunder),
            Self::Snowy => Some(PetWeather::Snowy),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetScene {
    #[default]
    None,
    BeachSunbathe,
    NightSleep,
    Mischief,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetGitEvent {
    CommitSuccess,
    PushSuccess,
    PullUpdated,
    MergeSuccess,
    BranchSwitched,
    StashSaved,
    TagCreated,
    MergeConflict,
    OperationFailed,
    LevelUpOrUnlock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetTouchZone {
    Head,
    Belly,
    Tail,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PetPreviewPose {
    #[default]
    Idle,
    Busy,
    Celebrate,
    Sleep,
    Rainy,
}

pub fn default_roam_pos() -> (f32, f32) {
    (0.84, 0.96)
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PetSettings {
    #[serde(default)]
    pub species: PetSpecies,
    #[serde(default)]
    pub nickname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessory: Option<PetAccessory>,
    #[serde(default)]
    pub habitat: PetHabitatMode,
    #[serde(default = "default_roam_pos")]
    pub roam_pos: (f32, f32),
    #[serde(default = "default_true")]
    pub allow_wander: bool,
    #[serde(default)]
    pub wander_zone: PetWanderZone,
    #[serde(default)]
    pub activity_scope: PetActivityScope,
    #[serde(default = "default_true")]
    pub weekend_streak_freeze: bool,
    #[serde(default)]
    pub weather_mode: PetWeatherMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlocked_accessories: Vec<PetAccessory>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlocked_species: Vec<PetSpecies>,
}

impl Default for PetSettings {
    fn default() -> Self {
        Self {
            species: PetSpecies::Cat,
            nickname: String::new(),
            accessory: None,
            habitat: PetHabitatMode::Docked,
            roam_pos: default_roam_pos(),
            allow_wander: true,
            wander_zone: PetWanderZone::EdgesPreferred,
            activity_scope: PetActivityScope::AllRepositories,
            weekend_streak_freeze: true,
            weather_mode: PetWeatherMode::Auto,
            unlocked_accessories: Vec::new(),
            unlocked_species: Vec::new(),
        }
    }
}

impl PetSettings {
    pub const MAX_NICKNAME_CHARS: usize = 16;

    pub fn display_nickname<'a>(&'a self, species_fallback: &'a str) -> &'a str {
        let trimmed = self.nickname.trim();
        if trimmed.is_empty() {
            species_fallback
        } else {
            trimmed
        }
    }

    pub fn sanitized_nickname(raw: &str) -> String {
        raw.trim().chars().take(Self::MAX_NICKNAME_CHARS).collect()
    }

    pub fn sanitize(&mut self) {
        self.nickname = Self::sanitized_nickname(&self.nickname);
        self.roam_pos = (
            self.roam_pos.0.clamp(0.0, 1.0),
            self.roam_pos.1.clamp(0.0, 1.0),
        );
    }

    /// Merges newly unlocked accessories & species monotonically into persisted settings.
    /// Returns `true` if any new reward was added.
    pub fn merge_unlocks(&mut self, snapshot: &PetGrowthSnapshot) -> bool {
        let mut changed = false;
        for &acc in &snapshot.unlocked_accessories {
            if !self.unlocked_accessories.contains(&acc) {
                self.unlocked_accessories.push(acc);
                changed = true;
            }
        }
        for &sp in &snapshot.unlocked_species {
            if !sp.is_default_unlocked() && !self.unlocked_species.contains(&sp) {
                self.unlocked_species.push(sp);
                changed = true;
            }
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PetActivityDay {
    pub date: NaiveDate,
    pub commits: u32,
    pub insertions: u64,
    pub deletions: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PetActivitySummary {
    pub days: Vec<PetActivityDay>,
    /// Commits authored between 06:00 and 08:30 local time.
    pub early_bird_commits: u32,
    /// Commits authored between 23:00 and 03:00 local time.
    pub night_owl_commits: u32,
    /// Maximum number of distinct repositories with commits in any single ISO week.
    pub max_weekly_repos: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetGrowthSnapshot {
    pub total_xp: u64,
    pub level: u8,
    pub stage: PetStage,
    pub stage_xp: u64,
    pub next_stage_xp: Option<u64>,
    pub mood: PetMood,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub today_commits: u32,
    pub total_commits: u64,
    pub unlocked_achievements: Vec<PetAchievement>,
    pub unlocked_accessories: Vec<PetAccessory>,
    pub unlocked_species: Vec<PetSpecies>,
}

impl Default for PetGrowthSnapshot {
    fn default() -> Self {
        Self {
            total_xp: 0,
            level: 1,
            stage: PetStage::Baby,
            stage_xp: 0,
            next_stage_xp: Some(PetStage::JUNIOR_XP),
            mood: PetMood::Chill,
            current_streak: 0,
            longest_streak: 0,
            today_commits: 0,
            total_commits: 0,
            unlocked_achievements: Vec::new(),
            unlocked_accessories: Vec::new(),
            unlocked_species: Vec::new(),
        }
    }
}

impl PetGrowthSnapshot {
    pub fn stage_progress_ratio(&self) -> f32 {
        let Some(next_xp) = self.next_stage_xp else {
            return 1.0;
        };
        let floor = self.stage.xp_floor();
        let span = next_xp.saturating_sub(floor).max(1);
        let gained = self.total_xp.saturating_sub(floor).min(span);
        gained as f32 / span as f32
    }

    pub fn xp_to_next_stage(&self) -> Option<u64> {
        self.next_stage_xp
            .map(|next| next.saturating_sub(self.total_xp))
    }
}

#[derive(Clone)]
pub struct PetLabels {
    pub species_cat: SharedString,
    pub species_dog: SharedString,
    pub species_fox: SharedString,
    pub species_shiba: SharedString,
    pub species_dino: SharedString,
    pub species_none: SharedString,
    pub stage_baby: SharedString,
    pub stage_junior: SharedString,
    pub stage_adult: SharedString,
    pub stage_legend: SharedString,
    pub mood_on_fire: SharedString,
    pub mood_chill: SharedString,
    pub mood_sleepy: SharedString,
    pub mood_hibernate: SharedString,
    pub accessory_none: SharedString,
    pub accessory_coffee_cup: SharedString,
    pub accessory_star_hat: SharedString,
    pub accessory_scarf: SharedString,
    pub accessory_cape: SharedString,
    pub accessory_goggles: SharedString,
    pub accessory_halo: SharedString,
    pub accessory_crown: SharedString,
    pub action_undock: SharedString,
    pub action_dock: SharedString,
    pub action_toggle_wander: SharedString,
    pub action_open_card: SharedString,
    pub action_open_settings: SharedString,
    pub action_hide: SharedString,
    pub dock_hint: SharedString,
    pub click_to_pet_hint: SharedString,
    pub busy_fallback_tooltip: SharedString,
    pub streak_label: SharedString,
    pub today_commits_label: SharedString,
    pub xp_to_next_label: SharedString,
    pub max_stage_label: SharedString,
    pub petted_today_template: SharedString,
    pub petted_idle_message: SharedString,
    pub weather_auto: SharedString,
    pub weather_sunny: SharedString,
    pub weather_rainy: SharedString,
    pub weather_thunder: SharedString,
    pub weather_snowy: SharedString,
    pub scene_beach: SharedString,
    pub scene_night_sleep: SharedString,
    pub scene_mischief: SharedString,
    pub scene_stroll: SharedString,
    pub action_throw_toy: SharedString,
    pub menu_scenes: SharedString,
    pub menu_weather: SharedString,
    pub weather_short_auto: SharedString,
    pub weather_short_sunny: SharedString,
    pub weather_short_rainy: SharedString,
    pub weather_short_thunder: SharedString,
    pub weather_short_snowy: SharedString,
    pub scene_short_beach: SharedString,
    pub scene_short_night_sleep: SharedString,
    pub scene_short_mischief: SharedString,
    pub rub_purr_message: SharedString,
    pub combo_delight_message: SharedString,
    pub toy_play_message: SharedString,
    pub stumble_default_message: SharedString,
    pub event_commit: SharedString,
    pub event_push: SharedString,
    pub event_pull: SharedString,
    pub event_merge: SharedString,
    pub event_branch_switch: SharedString,
    pub event_conflict: SharedString,
    pub event_level_up: SharedString,
    pub event_unlock: SharedString,
    pub preview_idle: SharedString,
    pub preview_busy: SharedString,
    pub preview_celebrate: SharedString,
    pub preview_sleep: SharedString,
    pub preview_rain: SharedString,
    pub preview_hint: SharedString,
}

impl PetLabels {
    pub fn english_defaults() -> Self {
        Self {
            species_cat: "Cat".into(),
            species_dog: "Dog".into(),
            species_fox: "Fox".into(),
            species_shiba: "Shiba".into(),
            species_dino: "Dino".into(),
            species_none: "Off".into(),
            stage_baby: "Baby".into(),
            stage_junior: "Junior".into(),
            stage_adult: "Adult".into(),
            stage_legend: "Legend".into(),
            mood_on_fire: "On fire".into(),
            mood_chill: "Chill".into(),
            mood_sleepy: "Sleepy".into(),
            mood_hibernate: "Hibernating".into(),
            accessory_none: "None".into(),
            accessory_coffee_cup: "Coffee Cup".into(),
            accessory_star_hat: "Star Hat".into(),
            accessory_scarf: "Red Scarf".into(),
            accessory_cape: "Mini Cape".into(),
            accessory_goggles: "Goggles".into(),
            accessory_halo: "Halo".into(),
            accessory_crown: "Crown".into(),
            action_undock: "Let out to roam".into(),
            action_dock: "Return to status bar".into(),
            action_toggle_wander: "Allow autonomous wandering".into(),
            action_open_card: "View growth card".into(),
            action_open_settings: "Pet settings…".into(),
            action_hide: "Hide pet".into(),
            dock_hint: "Drop to dock in status bar".into(),
            click_to_pet_hint: "Click to pet".into(),
            busy_fallback_tooltip: "Working…".into(),
            streak_label: "Streak".into(),
            today_commits_label: "Today".into(),
            xp_to_next_label: "XP to next stage".into(),
            max_stage_label: "Max stage reached".into(),
            petted_today_template: "commits today".into(),
            petted_idle_message: "Ready to code!".into(),
            weather_auto: "Weather: Auto".into(),
            weather_sunny: "Weather: Sunny".into(),
            weather_rainy: "Weather: Rainy".into(),
            weather_thunder: "Weather: Thunder".into(),
            weather_snowy: "Weather: Snowy".into(),
            scene_beach: "Scene: Beach sunbathe".into(),
            scene_night_sleep: "Scene: Lights-off nap".into(),
            scene_mischief: "Scene: Be mischievous".into(),
            scene_stroll: "Go for a stroll".into(),
            action_throw_toy: "Toss a toy".into(),
            menu_scenes: "Scenes".into(),
            menu_weather: "Weather".into(),
            weather_short_auto: "Auto".into(),
            weather_short_sunny: "Sunny".into(),
            weather_short_rainy: "Rainy".into(),
            weather_short_thunder: "Thunder".into(),
            weather_short_snowy: "Snowy".into(),
            scene_short_beach: "Beach sunbathe".into(),
            scene_short_night_sleep: "Lights-off nap".into(),
            scene_short_mischief: "Be mischievous".into(),
            rub_purr_message: "Purring happily~".into(),
            combo_delight_message: "Best friends forever!".into(),
            toy_play_message: "Caught it!".into(),
            stumble_default_message: "Oops, check the error!".into(),
            event_commit: "Fresh commit!".into(),
            event_push: "Shipped it!".into(),
            event_pull: "All caught up!".into(),
            event_merge: "Clean merge!".into(),
            event_branch_switch: "New branch, new vibes!".into(),
            event_conflict: "Whoa, merge conflict!".into(),
            event_level_up: "Leveled up!".into(),
            event_unlock: "New reward unlocked!".into(),
            preview_idle: "Idle".into(),
            preview_busy: "Busy".into(),
            preview_celebrate: "Celebrate".into(),
            preview_sleep: "Sleep".into(),
            preview_rain: "Rainy".into(),
            preview_hint: "Hover, rub head, or click to pet".into(),
        }
    }

    pub fn species_name(&self, species: PetSpecies) -> SharedString {
        match species {
            PetSpecies::Cat => self.species_cat.clone(),
            PetSpecies::Dog => self.species_dog.clone(),
            PetSpecies::Fox => self.species_fox.clone(),
            PetSpecies::Shiba => self.species_shiba.clone(),
            PetSpecies::Dino => self.species_dino.clone(),
            PetSpecies::None => self.species_none.clone(),
        }
    }

    pub fn stage_name(&self, stage: PetStage) -> SharedString {
        match stage {
            PetStage::Baby => self.stage_baby.clone(),
            PetStage::Junior => self.stage_junior.clone(),
            PetStage::Adult => self.stage_adult.clone(),
            PetStage::Legend => self.stage_legend.clone(),
        }
    }

    pub fn mood_name(&self, mood: PetMood) -> SharedString {
        match mood {
            PetMood::OnFire => self.mood_on_fire.clone(),
            PetMood::Chill => self.mood_chill.clone(),
            PetMood::Sleepy => self.mood_sleepy.clone(),
            PetMood::Hibernate => self.mood_hibernate.clone(),
        }
    }

    pub fn accessory_name(&self, accessory: PetAccessory) -> SharedString {
        match accessory {
            PetAccessory::CoffeeCup => self.accessory_coffee_cup.clone(),
            PetAccessory::StarHat => self.accessory_star_hat.clone(),
            PetAccessory::Scarf => self.accessory_scarf.clone(),
            PetAccessory::Cape => self.accessory_cape.clone(),
            PetAccessory::Goggles => self.accessory_goggles.clone(),
            PetAccessory::Halo => self.accessory_halo.clone(),
            PetAccessory::Crown => self.accessory_crown.clone(),
        }
    }
}

/// Interaction & snack labels stored separately from [`PetLabels`] so callers can
/// adopt localized v2.0 interaction strings incrementally.
#[derive(Clone, Debug)]
pub struct PetInteractionLabels {
    pub action_feed_treat: SharedString,
    pub action_do_trick: SharedString,
    pub action_chase_cursor: SharedString,
    pub feed_cat: SharedString,
    pub feed_dog: SharedString,
    pub feed_fox: SharedString,
    pub feed_shiba: SharedString,
    pub feed_dino: SharedString,
    pub feed_full: SharedString,
    pub trick_cat: SharedString,
    pub trick_dog: SharedString,
    pub trick_fox: SharedString,
    pub trick_shiba: SharedString,
    pub trick_dino: SharedString,
    pub belly_tickle: SharedString,
    pub tail_poke: SharedString,
    pub chase_start: SharedString,
    pub chase_stop: SharedString,
    pub event_stash: SharedString,
    pub event_tag: SharedString,
}

impl Default for PetInteractionLabels {
    fn default() -> Self {
        Self {
            action_feed_treat: "Feed a treat".into(),
            action_do_trick: "Do a trick".into(),
            action_chase_cursor: "Chase cursor".into(),
            feed_cat: "Nom nom~ dried fish!".into(),
            feed_dog: "Crunch crunch~ bone treat!".into(),
            feed_fox: "Sweet forest berry~".into(),
            feed_shiba: "Yum! Happy shiba crunch~".into(),
            feed_dino: "Chomp! Crunchy leaf snack~".into(),
            feed_full: "So full~ happy tummy!".into(),
            trick_cat: "Ta-da! 360° backflip!".into(),
            trick_dog: "Reporting for duty! Woof!".into(),
            trick_fox: "Tail whirl! Whoosh~".into(),
            trick_shiba: "Confused shiba head tilt~".into(),
            trick_dino: "Mini flame roar! Rawr~".into(),
            belly_tickle: "Hehe, that tickles!".into(),
            tail_poke: "Hey! Watch the tail!".into(),
            chase_start: "Ooh, laser dot! Chase!".into(),
            chase_stop: "Phew, taking a breather~".into(),
            event_stash: "Tucked away safely in stash!".into(),
            event_tag: "Shiny new tag stamped!".into(),
        }
    }
}

impl PetInteractionLabels {
    pub fn feed_message(&self, species: PetSpecies) -> SharedString {
        match species {
            PetSpecies::Cat => self.feed_cat.clone(),
            PetSpecies::Dog => self.feed_dog.clone(),
            PetSpecies::Fox => self.feed_fox.clone(),
            PetSpecies::Shiba => self.feed_shiba.clone(),
            PetSpecies::Dino => self.feed_dino.clone(),
            PetSpecies::None => self.feed_cat.clone(),
        }
    }

    pub fn trick_message(&self, species: PetSpecies) -> SharedString {
        match species {
            PetSpecies::Cat => self.trick_cat.clone(),
            PetSpecies::Dog => self.trick_dog.clone(),
            PetSpecies::Fox => self.trick_fox.clone(),
            PetSpecies::Shiba => self.trick_shiba.clone(),
            PetSpecies::Dino => self.trick_dino.clone(),
            PetSpecies::None => self.trick_cat.clone(),
        }
    }
}
