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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetRepoAlertState {
    #[default]
    Normal,
    Conflict,
    Rebasing,
    Bisecting,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PetWorkspaceContext {
    pub repo_name: String,
    pub alert_state: PetRepoAlertState,
    pub conflict_count: usize,
    pub dirty_count: usize,
    pub review_viewed: u32,
    pub review_total: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PetReviewVerdict {
    Approved,
    ChangesRequested,
    Commented,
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
    Glasses,
    Bowtie,
    HardHat,
}

impl PetAccessory {
    pub const ALL: [PetAccessory; 10] = [
        PetAccessory::CoffeeCup,
        PetAccessory::StarHat,
        PetAccessory::Scarf,
        PetAccessory::Cape,
        PetAccessory::Goggles,
        PetAccessory::Halo,
        PetAccessory::Crown,
        PetAccessory::Glasses,
        PetAccessory::Bowtie,
        PetAccessory::HardHat,
    ];

    /// Picks a random outfit (`Some(accessory)` or `None`) distinct from `current`.
    pub fn random_other(current: Option<PetAccessory>, seed: u64) -> Option<PetAccessory> {
        let mut candidates: [Option<PetAccessory>; 11] = [
            None,
            Some(PetAccessory::CoffeeCup),
            Some(PetAccessory::StarHat),
            Some(PetAccessory::Scarf),
            Some(PetAccessory::Cape),
            Some(PetAccessory::Goggles),
            Some(PetAccessory::Halo),
            Some(PetAccessory::Crown),
            Some(PetAccessory::Glasses),
            Some(PetAccessory::Bowtie),
            Some(PetAccessory::HardHat),
        ];
        let mut len = 0usize;
        for item in candidates {
            if item != current {
                candidates[len] = item;
                len += 1;
            }
        }
        candidates[(seed as usize) % len]
    }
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
    FocusCompanion,
    BondSynced,
    ConflictSolver,
    ReviewMentor,
}

impl PetAchievement {
    pub const ALL: [PetAchievement; 12] = [
        PetAchievement::FirstCommit,
        PetAchievement::EarlyBird,
        PetAchievement::NightOwl,
        PetAchievement::Streak7,
        PetAchievement::Streak30,
        PetAchievement::MultiRepo,
        PetAchievement::CodeCleaner,
        PetAchievement::LegendRank,
        PetAchievement::FocusCompanion,
        PetAchievement::BondSynced,
        PetAchievement::ConflictSolver,
        PetAchievement::ReviewMentor,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PetAchievementProgress {
    pub achievement: PetAchievement,
    pub unlocked: bool,
    pub current: u32,
    pub target: u32,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PetBondTier {
    #[default]
    Acquaintance,
    Familiar,
    Synced,
    Soulmate,
}

impl PetBondTier {
    pub const FAMILIAR_POINTS: u64 = 100;
    pub const SYNCED_POINTS: u64 = 350;
    pub const SOULMATE_POINTS: u64 = 900;

    pub fn from_points(points: u64) -> Self {
        if points >= Self::SOULMATE_POINTS {
            Self::Soulmate
        } else if points >= Self::SYNCED_POINTS {
            Self::Synced
        } else if points >= Self::FAMILIAR_POINTS {
            Self::Familiar
        } else {
            Self::Acquaintance
        }
    }

    pub fn points_floor(self) -> u64 {
        match self {
            Self::Acquaintance => 0,
            Self::Familiar => Self::FAMILIAR_POINTS,
            Self::Synced => Self::SYNCED_POINTS,
            Self::Soulmate => Self::SOULMATE_POINTS,
        }
    }

    pub fn next_tier_points(self) -> Option<u64> {
        match self {
            Self::Acquaintance => Some(Self::FAMILIAR_POINTS),
            Self::Familiar => Some(Self::SYNCED_POINTS),
            Self::Synced => Some(Self::SOULMATE_POINTS),
            Self::Soulmate => None,
        }
    }

    pub fn progress_ratio(self, total_points: u64) -> f32 {
        let Some(next) = self.next_tier_points() else {
            return 1.0;
        };
        let floor = self.points_floor();
        let span = next.saturating_sub(floor).max(1);
        let gained = total_points.saturating_sub(floor).min(span);
        gained as f32 / span as f32
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PetBondState {
    #[serde(default)]
    pub total_points: u64,
    #[serde(default)]
    pub today_date: String,
    #[serde(default)]
    pub today_points: u16,
    #[serde(default)]
    pub focus_sessions_completed: u32,
    #[serde(default)]
    pub conflicts_resolved: u32,
    #[serde(default)]
    pub reviews_completed: u32,
}

impl PetBondState {
    pub const DAILY_BOND_CAP: u16 = 120;

    pub fn tier(&self) -> PetBondTier {
        PetBondTier::from_points(self.total_points)
    }

    /// Adds bond points capped at [`Self::DAILY_BOND_CAP`] per calendar day.
    /// Returns `(points_added, tier_upgraded)`.
    pub fn add_points(&mut self, points: u16, today_str: &str) -> (u16, bool) {
        if self.today_date != today_str {
            self.today_date.clear();
            self.today_date.push_str(today_str);
            self.today_points = 0;
        }
        let remaining = Self::DAILY_BOND_CAP.saturating_sub(self.today_points);
        let added = points.min(remaining);
        if added == 0 {
            return (0, false);
        }
        let prev_tier = self.tier();
        self.today_points = self.today_points.saturating_add(added);
        self.total_points = self.total_points.saturating_add(u64::from(added));
        (added, self.tier() > prev_tier)
    }

    pub fn record_focus_completed(&mut self) {
        self.focus_sessions_completed = self.focus_sessions_completed.saturating_add(1);
    }

    pub fn record_conflict_resolved(&mut self) {
        self.conflicts_resolved = self.conflicts_resolved.saturating_add(1);
    }

    pub fn record_review_completed(&mut self) {
        self.reviews_completed = self.reviews_completed.saturating_add(1);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PetDailyJournal {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub commits: u32,
    #[serde(default)]
    pub files_reviewed: u32,
    #[serde(default)]
    pub focus_minutes: u32,
    #[serde(default)]
    pub interactions: u32,
}

impl PetDailyJournal {
    pub fn ensure_date(&mut self, today_str: &str) {
        if self.date != today_str {
            self.date.clear();
            self.date.push_str(today_str);
            self.commits = 0;
            self.files_reviewed = 0;
            self.focus_minutes = 0;
            self.interactions = 0;
        }
    }

    pub fn record_commit(&mut self, today_str: &str) {
        self.ensure_date(today_str);
        self.commits = self.commits.saturating_add(1);
    }

    pub fn record_file_reviewed(&mut self, today_str: &str) {
        self.ensure_date(today_str);
        self.files_reviewed = self.files_reviewed.saturating_add(1);
    }

    pub fn record_focus_minutes(&mut self, minutes: u32, today_str: &str) {
        self.ensure_date(today_str);
        self.focus_minutes = self.focus_minutes.saturating_add(minutes);
    }

    pub fn record_interaction(&mut self, today_str: &str) {
        self.ensure_date(today_str);
        self.interactions = self.interactions.saturating_add(1);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PetFocusStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Completed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PetFocusState {
    pub status: PetFocusStatus,
    pub total_secs: u32,
    pub remaining_secs: f32,
}

impl PetFocusState {
    pub fn start(&mut self, minutes: u32) {
        let secs = minutes.clamp(1, 180) * 60;
        self.status = PetFocusStatus::Running;
        self.total_secs = secs;
        self.remaining_secs = secs as f32;
    }

    pub fn pause(&mut self) {
        if self.status == PetFocusStatus::Running {
            self.status = PetFocusStatus::Paused;
        }
    }

    pub fn resume(&mut self) {
        if self.status == PetFocusStatus::Paused && self.remaining_secs > 0.0 {
            self.status = PetFocusStatus::Running;
        }
    }

    pub fn stop(&mut self) {
        self.status = PetFocusStatus::Idle;
        self.total_secs = 0;
        self.remaining_secs = 0.0;
    }

    /// Advances focus countdown by `dt_secs`. Returns `true` on the tick that finishes.
    pub fn tick(&mut self, dt_secs: f32) -> bool {
        if self.status != PetFocusStatus::Running {
            return false;
        }
        self.remaining_secs = (self.remaining_secs - dt_secs.max(0.0)).max(0.0);
        if self.remaining_secs <= 0.0 {
            self.status = PetFocusStatus::Completed;
            true
        } else {
            false
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            PetFocusStatus::Running | PetFocusStatus::Paused
        )
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.total_secs == 0 {
            return 0.0;
        }
        let total = self.total_secs as f32;
        ((total - self.remaining_secs) / total).clamp(0.0, 1.0)
    }

    pub fn formatted_remaining(&self) -> String {
        let secs = self.remaining_secs.ceil().max(0.0) as u32;
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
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

/// Seven time-of-day windows driving the pet's daily routine and contextual copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetDaypart {
    EarlyMorning,
    #[default]
    MorningWork,
    MiddayBreak,
    AfternoonTea,
    EveningWindDown,
    NightCompanion,
    LateNight,
}

/// Time-of-day routine activities (including the weekend easter egg) that the pet
/// performs automatically or when manually previewed from the context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetRoutineActivity {
    MorningStretch,
    MorningCoffee,
    FocusedPatrol,
    LunchSnack,
    MiddayNap,
    AfternoonTea,
    SunsetStroll,
    NightLamp,
    LateNightDoze,
    WeekendLounge,
}

impl PetRoutineActivity {
    pub const ALL: [PetRoutineActivity; 10] = [
        PetRoutineActivity::MorningStretch,
        PetRoutineActivity::MorningCoffee,
        PetRoutineActivity::FocusedPatrol,
        PetRoutineActivity::LunchSnack,
        PetRoutineActivity::MiddayNap,
        PetRoutineActivity::AfternoonTea,
        PetRoutineActivity::SunsetStroll,
        PetRoutineActivity::NightLamp,
        PetRoutineActivity::LateNightDoze,
        PetRoutineActivity::WeekendLounge,
    ];

    pub fn preview_duration(self) -> std::time::Duration {
        match self {
            Self::MorningStretch => std::time::Duration::from_secs(16),
            Self::MorningCoffee | Self::AfternoonTea => std::time::Duration::from_secs(18),
            Self::FocusedPatrol | Self::SunsetStroll => std::time::Duration::from_secs(18),
            Self::LunchSnack => std::time::Duration::from_secs(16),
            Self::MiddayNap | Self::LateNightDoze => std::time::Duration::from_secs(20),
            Self::NightLamp | Self::WeekendLounge => std::time::Duration::from_secs(20),
        }
    }

    pub fn is_weekend_easter_egg(self) -> bool {
        matches!(self, Self::WeekendLounge)
    }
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
    ConflictResolved,
    RebaseSuccess,
    OperationAborted,
    CherryPickSuccess,
    RevertSuccess,
    BisectMarked,
    BisectFound,
    StashPopped,
    WorktreeSwitched,
    SubmoduleEntered,
    HardResetCompleted,
    RepoOpened,
    ReviewAllViewed,
    ReviewSubmitted(PetReviewVerdict),
    TerminalCommandFinished,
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
    #[serde(default)]
    pub quiet_mode: bool,
    #[serde(default = "default_true")]
    pub typing_accompaniment: bool,
    #[serde(default = "default_true")]
    pub workspace_awareness: bool,
    #[serde(default = "default_true")]
    pub daily_routine_enabled: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    #[serde(default)]
    pub bond: PetBondState,
    #[serde(default)]
    pub journal: PetDailyJournal,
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
            quiet_mode: false,
            typing_accompaniment: true,
            workspace_awareness: true,
            daily_routine_enabled: true,
            reduced_motion: false,
            bond: PetBondState::default(),
            journal: PetDailyJournal::default(),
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
        let fallback = default_roam_pos();
        let sanitize_coord = |v: f32, default: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                default
            }
        };
        self.roam_pos = (
            sanitize_coord(self.roam_pos.0, fallback.0),
            sanitize_coord(self.roam_pos.1, fallback.1),
        );
        self.bond.today_points = self.bond.today_points.min(PetBondState::DAILY_BOND_CAP);
        if self.bond.total_points < u64::from(self.bond.today_points) {
            self.bond.total_points = u64::from(self.bond.today_points);
        }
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
