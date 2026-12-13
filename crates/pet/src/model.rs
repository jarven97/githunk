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
    pub accessory_glasses: SharedString,
    pub accessory_bowtie: SharedString,
    pub accessory_hard_hat: SharedString,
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
            accessory_glasses: "Round Glasses".into(),
            accessory_bowtie: "Bowtie".into(),
            accessory_hard_hat: "Hard Hat".into(),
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
            PetAccessory::Glasses => self.accessory_glasses.clone(),
            PetAccessory::Bowtie => self.accessory_bowtie.clone(),
            PetAccessory::HardHat => self.accessory_hard_hat.clone(),
        }
    }
}

/// Companion v3.0 labels (workflow awareness, focus timer, bond tiers, atlas, and greetings)
/// kept separate from [`PetLabels`] so existing callers remain non-breaking.
#[derive(Clone, Debug)]
pub struct PetCompanionLabels {
    pub event_conflict_resolved: SharedString,
    pub event_rebase_success: SharedString,
    pub event_operation_aborted: SharedString,
    pub event_cherry_pick: SharedString,
    pub event_revert: SharedString,
    pub event_bisect_marked: SharedString,
    pub event_bisect_found: SharedString,
    pub event_stash_popped: SharedString,
    pub event_worktree_switched: SharedString,
    pub event_submodule_entered: SharedString,
    pub event_hard_reset: SharedString,
    pub event_repo_opened: SharedString,
    pub event_review_all_viewed: SharedString,
    pub event_review_approved: SharedString,
    pub event_review_changes_requested: SharedString,
    pub event_review_commented: SharedString,
    pub event_terminal_done: SharedString,
    pub commit_feat: SharedString,
    pub commit_fix: SharedString,
    pub commit_refactor: SharedString,
    pub commit_docs: SharedString,
    pub commit_chore: SharedString,
    pub dirty_backlog_reminder: SharedString,
    pub workspace_clean: SharedString,
    pub alert_conflict_prefix: SharedString,
    pub alert_rebasing: SharedString,
    pub alert_bisecting: SharedString,
    pub menu_focus: SharedString,
    pub action_focus_25: SharedString,
    pub action_focus_50: SharedString,
    pub action_focus_pause: SharedString,
    pub action_focus_resume: SharedString,
    pub action_focus_stop: SharedString,
    pub action_quiet_mode: SharedString,
    pub action_open_atlas: SharedString,
    pub focus_running_prefix: SharedString,
    pub focus_paused_prefix: SharedString,
    pub focus_done_bubble: SharedString,
    pub focus_break_btn: SharedString,
    pub bond_acquaintance: SharedString,
    pub bond_familiar: SharedString,
    pub bond_synced: SharedString,
    pub bond_soulmate: SharedString,
    pub journal_commits: SharedString,
    pub journal_reviewed: SharedString,
    pub journal_focus_mins: SharedString,
    pub atlas_title: SharedString,
    pub atlas_unlocked: SharedString,
    pub atlas_locked: SharedString,
    pub achievement_first_commit: SharedString,
    pub achievement_early_bird: SharedString,
    pub achievement_night_owl: SharedString,
    pub achievement_streak_7: SharedString,
    pub achievement_streak_30: SharedString,
    pub achievement_multi_repo: SharedString,
    pub achievement_code_cleaner: SharedString,
    pub achievement_legend_rank: SharedString,
    pub achievement_focus_companion: SharedString,
    pub achievement_bond_synced: SharedString,
    pub achievement_conflict_solver: SharedString,
    pub achievement_review_mentor: SharedString,
    pub greeting_morning: SharedString,
    pub greeting_afternoon: SharedString,
    pub greeting_late_night: SharedString,
    pub toy_rally_message: SharedString,
}

impl Default for PetCompanionLabels {
    fn default() -> Self {
        Self {
            event_conflict_resolved: "All conflicts resolved!".into(),
            event_rebase_success: "Clean rebase!".into(),
            event_operation_aborted: "Whew, safely aborted!".into(),
            event_cherry_pick: "Picked that commit cleanly!".into(),
            event_revert: "Cleanly reverted!".into(),
            event_bisect_marked: "Noted in bisect log~".into(),
            event_bisect_found: "Found the culprit commit!".into(),
            event_stash_popped: "Unpacked from stash!".into(),
            event_worktree_switched: "New worktree, ready!".into(),
            event_submodule_entered: "Exploring submodule~".into(),
            event_hard_reset: "Whoa! Clean slate reset!".into(),
            event_repo_opened: "Welcome back to the repo!".into(),
            event_review_all_viewed: "All files reviewed!".into(),
            event_review_approved: "LGTM! Approved!".into(),
            event_review_changes_requested: "Review notes saved!".into(),
            event_review_commented: "Left review feedback!".into(),
            event_terminal_done: "Terminal command finished".into(),
            commit_feat: "Shiny new feature!".into(),
            commit_fix: "Squashed another bug!".into(),
            commit_refactor: "Cleaner code feels great!".into(),
            commit_docs: "Docs matter too!".into(),
            commit_chore: "Tidy repo, happy pet!".into(),
            dirty_backlog_reminder: "Lots of changes queued — ready to commit?".into(),
            workspace_clean: "Squeaky clean working tree!".into(),
            alert_conflict_prefix: "Conflicts".into(),
            alert_rebasing: "Rebasing".into(),
            alert_bisecting: "Bisecting".into(),
            menu_focus: "Focus session".into(),
            action_focus_25: "Start focus (25m)".into(),
            action_focus_50: "Start focus (50m)".into(),
            action_focus_pause: "Pause focus".into(),
            action_focus_resume: "Resume focus".into(),
            action_focus_stop: "End focus".into(),
            action_quiet_mode: "Quiet mode".into(),
            action_open_atlas: "Achievement atlas".into(),
            focus_running_prefix: "Focusing".into(),
            focus_paused_prefix: "Focus paused".into(),
            focus_done_bubble: "Focus complete — take a short break!".into(),
            focus_break_btn: "5m rest".into(),
            bond_acquaintance: "Acquaintance".into(),
            bond_familiar: "Familiar".into(),
            bond_synced: "Synced".into(),
            bond_soulmate: "Soulmate".into(),
            journal_commits: "commits".into(),
            journal_reviewed: "reviewed".into(),
            journal_focus_mins: "focus".into(),
            atlas_title: "Achievements & Rewards".into(),
            atlas_unlocked: "Unlocked".into(),
            atlas_locked: "In progress".into(),
            achievement_first_commit: "First Commit".into(),
            achievement_early_bird: "Early Bird".into(),
            achievement_night_owl: "Night Owl".into(),
            achievement_streak_7: "7-Day Streak".into(),
            achievement_streak_30: "30-Day Streak".into(),
            achievement_multi_repo: "Multi-Repo Explorer".into(),
            achievement_code_cleaner: "Code Cleaner".into(),
            achievement_legend_rank: "Legend Partner".into(),
            achievement_focus_companion: "Focus Companion".into(),
            achievement_bond_synced: "Synced Bond".into(),
            achievement_conflict_solver: "Conflict Solver".into(),
            achievement_review_mentor: "Review Mentor".into(),
            greeting_morning: "Good morning! Ready to ship?".into(),
            greeting_afternoon: "Afternoon check-in — stretch a little!".into(),
            greeting_late_night: "Late night coding — rest your eyes soon!".into(),
            toy_rally_message: "Nice volley!".into(),
        }
    }
}

impl PetCompanionLabels {
    pub fn bond_tier_name(&self, tier: PetBondTier) -> SharedString {
        match tier {
            PetBondTier::Acquaintance => self.bond_acquaintance.clone(),
            PetBondTier::Familiar => self.bond_familiar.clone(),
            PetBondTier::Synced => self.bond_synced.clone(),
            PetBondTier::Soulmate => self.bond_soulmate.clone(),
        }
    }

    pub fn achievement_name(&self, achievement: PetAchievement) -> SharedString {
        match achievement {
            PetAchievement::FirstCommit => self.achievement_first_commit.clone(),
            PetAchievement::EarlyBird => self.achievement_early_bird.clone(),
            PetAchievement::NightOwl => self.achievement_night_owl.clone(),
            PetAchievement::Streak7 => self.achievement_streak_7.clone(),
            PetAchievement::Streak30 => self.achievement_streak_30.clone(),
            PetAchievement::MultiRepo => self.achievement_multi_repo.clone(),
            PetAchievement::CodeCleaner => self.achievement_code_cleaner.clone(),
            PetAchievement::LegendRank => self.achievement_legend_rank.clone(),
            PetAchievement::FocusCompanion => self.achievement_focus_companion.clone(),
            PetAchievement::BondSynced => self.achievement_bond_synced.clone(),
            PetAchievement::ConflictSolver => self.achievement_conflict_solver.clone(),
            PetAchievement::ReviewMentor => self.achievement_review_mentor.clone(),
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
    pub click_quips: Vec<SharedString>,
    pub click_celebrate: SharedString,
    pub click_rainbow: SharedString,
    pub click_mischief: SharedString,
    pub click_stroll: SharedString,
    pub click_micro_stretch: SharedString,
    pub click_micro_yawn: SharedString,
    pub click_micro_look: SharedString,
    pub click_micro_paw: SharedString,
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
            chase_start: "Ooh, chase the cursor!".into(),
            chase_stop: "Phew, taking a breather~".into(),
            event_stash: "Tucked away safely in stash!".into(),
            event_tag: "Shiny new tag stamped!".into(),
            click_quips: vec![
                "Remember to sip some water~".into(),
                "Zero-bug luck charm activated!".into(),
                "Your code is looking super clean today~".into(),
                "Time to relax your shoulders for 5 seconds!".into(),
                "May all your tests pass on the first run!".into(),
                "Boop! Right here cheering you on~".into(),
            ],
            click_celebrate: "Yay! High five!".into(),
            click_rainbow: "Lucky rainbow! First-try green build incoming~".into(),
            click_mischief: "Hehe, caught me scheming~".into(),
            click_stroll: "Let's patrol around the window!".into(),
            click_micro_stretch: "Biiig stretch~ loosen up those shoulders!".into(),
            click_micro_yawn: "*Yawn*... still cheering you on!".into(),
            click_micro_look: "Scanning the repo for sneaky bugs~".into(),
            click_micro_paw: "Grooming paws~ staying sharp!".into(),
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
