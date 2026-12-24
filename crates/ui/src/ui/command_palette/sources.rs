use super::*;

const BRANCH_STATIC_KEYWORDS: &[&str] = &["branch", "checkout", "switch", "open", "分支", "切换"];
const SOLO_BRANCH_INTENT_KEYWORDS: &[&str] =
    &["solo", "filter", "isolate", "only", "聚焦", "仅显示"];
const SOLO_BRANCH_STATIC_KEYWORDS: &[&str] = &[
    "solo",
    "filter",
    "isolate",
    "only",
    "branch",
    "聚焦",
    "仅显示",
    "分支",
];
const FILE_STATIC_KEYWORDS: &[&str] = &["file", "open", "workspace", "文件", "打开"];

pub(super) struct LazyBranchCatalog {
    pub(super) group_label: SharedString,
    pub(super) category: SharedString,
    pub(super) category_lower: String,
    pub(super) current_branch: String,
    pub(super) repo_busy: bool,
    pub(super) branches: Vec<String>,
}

impl LazyBranchCatalog {
    fn make_entry(&self, branch: &str) -> PaletteEntry<CommandPaletteAction> {
        let is_current = branch == self.current_branch;
        let action = CommandPaletteAction::SwitchBranch(branch.to_owned());
        PaletteEntry::new(
            action.mru_key(),
            PaletteEntryScope::Command,
            self.category.clone(),
            crate::t!("command_palette.action.switch_branch", branch = branch).to_string(),
            AssetIconName::GitBranch,
            action,
        )
        .checked(is_current)
        .disabled(self.repo_busy || is_current)
    }

    fn make_solo_entry(&self, branch: &str) -> PaletteEntry<CommandPaletteAction> {
        let action = CommandPaletteAction::SoloBranch(branch.to_owned());
        PaletteEntry::new(
            action.mru_key(),
            PaletteEntryScope::Command,
            self.category.clone(),
            crate::t!("command_palette.action.solo_branch", branch = branch).to_string(),
            AssetIconName::Eye,
            action,
        )
        .disabled(self.repo_busy)
    }

    fn has_solo_intent(tokens: &[String]) -> bool {
        tokens.iter().any(|token| {
            SOLO_BRANCH_INTENT_KEYWORDS
                .iter()
                .any(|kw| *kw == token || kw.starts_with(token.as_str()))
        })
    }

    fn score_with_keywords(&self, branch: &str, tokens: &[String], kws: &[&str]) -> Option<i32> {
        let mut total_score = 0i32;
        for token in tokens {
            let mut best = 0i32;
            if branch.eq_ignore_ascii_case(token) {
                best = 220;
            } else if let Some(range) = find_case_insensitive_substring(branch, token) {
                let is_prefix = range.start == 0;
                let is_word_boundary = is_prefix
                    || branch[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_separator);
                best = if is_prefix {
                    160
                } else if is_word_boundary {
                    125
                } else {
                    95
                };
            } else if let Some(fuzzy_score) = fuzzy_match_score(branch, token) {
                best = fuzzy_score;
            }

            if self.category_lower == *token {
                best = best.max(92);
            } else if self.category_lower.starts_with(token.as_str()) {
                best = best.max(78);
            }

            for &kw in kws {
                let kw_score = if kw == token {
                    85
                } else if kw.starts_with(token.as_str()) {
                    70
                } else if kw.contains(token.as_str()) {
                    55
                } else {
                    0
                };
                best = best.max(kw_score);
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }
        Some(total_score)
    }
}

pub(super) struct LazyBranchSource {
    pub(super) catalog: LazyBranchCatalog,
    pub(super) branch_mru_ranks: HashMap<String, usize>,
}

impl PaletteLazySource<CommandPaletteAction> for LazyBranchSource {
    fn group_id(&self) -> SharedString {
        "branches".into()
    }

    fn scope(&self) -> PaletteEntryScope {
        PaletteEntryScope::Command
    }

    fn match_query(
        &self,
        tokens: &[String],
        _mru_ranks: &HashMap<String, usize>,
    ) -> Vec<(i32, PaletteEntry<CommandPaletteAction>, Vec<Range<usize>>)> {
        let mut out = Vec::new();
        for branch in &self.catalog.branches {
            if let Some(mut score) =
                self.catalog
                    .score_with_keywords(branch, tokens, BRANCH_STATIC_KEYWORDS)
            {
                if let Some(&rank) = self.branch_mru_ranks.get(branch.as_str()) {
                    score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                }
                let entry = self.catalog.make_entry(branch);
                let highlights = highlights_for_label(entry.label().as_ref(), tokens);
                out.push((score, entry, highlights));
            }
        }
        if LazyBranchCatalog::has_solo_intent(tokens) {
            for branch in &self.catalog.branches {
                if let Some(score) =
                    self.catalog
                        .score_with_keywords(branch, tokens, SOLO_BRANCH_STATIC_KEYWORDS)
                {
                    let entry = self.catalog.make_solo_entry(branch);
                    let highlights = highlights_for_label(entry.label().as_ref(), tokens);
                    out.push((score, entry, highlights));
                }
            }
        }
        out
    }

    fn mru_entries(
        &self,
        mru_ranks: &HashMap<String, usize>,
    ) -> Vec<(usize, PaletteEntry<CommandPaletteAction>)> {
        if self.catalog.repo_busy {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (key, &rank) in mru_ranks {
            if let Some(branch_name) = key.strip_prefix("branch:")
                && branch_name != self.catalog.current_branch
                && self.catalog.branches.iter().any(|b| b == branch_name)
            {
                out.push((rank, self.catalog.make_entry(branch_name)));
            }
        }
        out
    }

    fn unfiltered_group(
        &self,
        recent_keys_used: &HashSet<String>,
    ) -> Option<githunk_command_palette::PaletteUnfilteredGroup<CommandPaletteAction>> {
        let mut enabled = Vec::new();
        let mut disabled = Vec::new();
        for branch in &self.catalog.branches {
            let is_current = branch == &self.catalog.current_branch;
            if self.catalog.repo_busy || is_current {
                disabled.push(self.catalog.make_entry(branch));
            } else if !recent_keys_used.contains(&format!("branch:{branch}")) {
                enabled.push(self.catalog.make_entry(branch));
            }
        }
        Some((self.catalog.group_label.clone(), enabled, disabled))
    }
}

pub(super) struct IndexedWorkspaceFile {
    path: PathBuf,
    rel: String,
    file_name_start: usize,
    is_ascii: bool,
}

impl IndexedWorkspaceFile {
    fn from_path(path: PathBuf) -> Self {
        let raw = path.to_string_lossy();
        let rel = if raw.contains('\\') {
            raw.replace('\\', "/")
        } else {
            raw.into_owned()
        };
        let file_name_start = rel.rfind('/').map_or(0, |pos| pos + 1);
        let is_ascii = rel.is_ascii();
        Self {
            path,
            rel,
            file_name_start,
            is_ascii,
        }
    }

    #[inline]
    fn file_name(&self) -> &str {
        &self.rel[self.file_name_start..]
    }
}

pub(super) struct LazyFileCatalog {
    pub(super) group_label: SharedString,
    pub(super) category: SharedString,
    pub(super) category_lower: String,
    pub(super) files: Arc<[PathBuf]>,
    pub(super) indexed: Vec<IndexedWorkspaceFile>,
}

impl LazyFileCatalog {
    pub(super) fn index_files(files: &Arc<[PathBuf]>) -> Vec<IndexedWorkspaceFile> {
        files
            .iter()
            .map(|p| IndexedWorkspaceFile::from_path(p.clone()))
            .collect()
    }

    fn make_entry(&self, file: &IndexedWorkspaceFile) -> PaletteEntry<CommandPaletteAction> {
        let file_name = file.file_name().to_owned();
        let parent =
            (file.file_name_start > 1).then(|| file.rel[..file.file_name_start - 1].to_owned());
        let action = CommandPaletteAction::OpenWorkspaceFile(file.path.clone());
        PaletteEntry::new(
            action.mru_key(),
            PaletteEntryScope::File,
            self.category.clone(),
            file_name,
            AssetIconName::FileCode,
            action,
        )
        .with_optional_detail(parent.map(Into::into))
    }

    fn score_file(&self, file: &IndexedWorkspaceFile, tokens: &[String]) -> Option<i32> {
        let rel = file.rel.as_str();
        let file_name = file.file_name();
        let mut total_score = 0i32;
        for token in tokens {
            let mut best = 0i32;
            if file.is_ascii && !token.is_ascii() {
                if self.category_lower == *token {
                    best = 70;
                } else if FILE_STATIC_KEYWORDS.iter().any(|kw| *kw == token) {
                    best = 60;
                }
                if best == 0 {
                    return None;
                }
                total_score += best;
                continue;
            }
            if file_name.eq_ignore_ascii_case(token) {
                best = 240;
            } else if let Some(range) = find_case_insensitive_substring(file_name, token) {
                let is_prefix = range.start == 0;
                let is_word_boundary = is_prefix
                    || file_name[..range.start]
                        .chars()
                        .next_back()
                        .is_some_and(is_word_separator);
                best = if is_prefix {
                    185
                } else if is_word_boundary {
                    150
                } else {
                    120
                };
            } else if let Some(fuzzy_score) = fuzzy_match_score(file_name, token) {
                best = fuzzy_score + 20;
            }

            if best < 120 {
                if rel.len() == token.len() && rel.eq_ignore_ascii_case(token) {
                    best = best.max(220);
                } else if let Some(range) = find_case_insensitive_substring(rel, token) {
                    let is_boundary = range.start == 0
                        || rel[..range.start]
                            .chars()
                            .next_back()
                            .is_some_and(is_word_separator);
                    best = best.max(if is_boundary { 115 } else { 95 });
                } else if let Some(fuzzy_score) = fuzzy_match_score(rel, token) {
                    best = best.max(fuzzy_score);
                }
            }

            if best == 0 {
                if self.category_lower == *token {
                    best = 70;
                } else if FILE_STATIC_KEYWORDS.iter().any(|kw| *kw == token) {
                    best = 60;
                }
            }

            if best == 0 {
                return None;
            }
            total_score += best;
        }
        Some(total_score)
    }
}

pub(super) struct LazyFileSource {
    pub(super) slot: Rc<RefCell<Option<LazyFileCatalog>>>,
    pub(super) file_mru_ranks: HashMap<String, usize>,
}

impl PaletteLazySource<CommandPaletteAction> for LazyFileSource {
    fn group_id(&self) -> SharedString {
        "files".into()
    }

    fn scope(&self) -> PaletteEntryScope {
        PaletteEntryScope::File
    }

    fn match_query(
        &self,
        tokens: &[String],
        _mru_ranks: &HashMap<String, usize>,
    ) -> Vec<(i32, PaletteEntry<CommandPaletteAction>, Vec<Range<usize>>)> {
        let guard = self.slot.borrow();
        let Some(catalog) = guard.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for file in &catalog.indexed {
            if let Some(mut score) = catalog.score_file(file, tokens) {
                if !self.file_mru_ranks.is_empty()
                    && let Some(&rank) = self.file_mru_ranks.get(file.rel.as_str())
                {
                    score += (COMMAND_PALETTE_MRU_LIMIT.saturating_sub(rank) as i32) * 3;
                }
                let entry = catalog.make_entry(file);
                let highlights = highlights_for_label(entry.label().as_ref(), tokens);
                out.push((score, entry, highlights));
            }
        }
        out
    }

    fn mru_entries(
        &self,
        _mru_ranks: &HashMap<String, usize>,
    ) -> Vec<(usize, PaletteEntry<CommandPaletteAction>)> {
        let guard = self.slot.borrow();
        let Some(catalog) = guard.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (rel_path, &rank) in &self.file_mru_ranks {
            if let Some(file) = catalog.indexed.iter().find(|f| f.rel == *rel_path) {
                out.push((rank, catalog.make_entry(file)));
            }
        }
        out
    }

    fn unfiltered_group(
        &self,
        recent_keys_used: &HashSet<String>,
    ) -> Option<githunk_command_palette::PaletteUnfilteredGroup<CommandPaletteAction>> {
        let guard = self.slot.borrow();
        let catalog = guard.as_ref()?;
        let mut enabled = Vec::new();
        for file in &catalog.indexed {
            if !self.file_mru_ranks.contains_key(file.rel.as_str())
                || !recent_keys_used.contains(&format!("file:{}", file.rel))
            {
                enabled.push(catalog.make_entry(file));
            }
        }
        Some((catalog.group_label.clone(), enabled, Vec::new()))
    }
}
