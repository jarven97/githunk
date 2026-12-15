use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WorktreeBranchMeta {
    pub(super) is_main: bool,
    pub(super) is_current: bool,
    pub(super) uncommitted_changes: usize,
    pub(super) path: std::path::PathBuf,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RefSlotMetadata {
    pub(super) branch_upstreams: std::collections::HashMap<String, String>,
    pub(super) remote_names_longest_first: Vec<String>,
    pub(super) worktrees: std::collections::HashMap<String, WorktreeBranchMeta>,
    pub(crate) fingerprint: u64,
}

impl RefSlotMetadata {
    pub(crate) fn from_snapshot(snapshot: Option<&githunk_git_core::RepoSnapshot>) -> Self {
        let Some(snapshot) = snapshot else {
            return Self::default();
        };
        let mut seen_remotes: HashSet<&str> = HashSet::with_capacity(snapshot.remotes.len());
        let mut remote_names_longest_first: Vec<String> =
            Vec::with_capacity(snapshot.remotes.len());
        for remote in &snapshot.remotes {
            if seen_remotes.insert(remote.name.as_str()) {
                remote_names_longest_first.push(remote.name.clone());
            }
        }
        for remote_branch in &snapshot.remote_branches {
            if let Some((remote, _)) = remote_branch.split_once('/')
                && !remote.is_empty()
                && seen_remotes.insert(remote)
            {
                remote_names_longest_first.push(remote.to_owned());
            }
        }
        remote_names_longest_first.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        let mut worktrees: std::collections::HashMap<String, WorktreeBranchMeta> =
            std::collections::HashMap::new();
        for wt in &snapshot.worktrees {
            let Some(branch) = wt.branch.as_deref() else {
                continue;
            };
            let replace = worktrees.get(branch).is_none_or(|existing| {
                (wt.is_current && !existing.is_current)
                    || (!existing.is_current && wt.is_main && !existing.is_main)
            });
            if replace {
                worktrees.insert(
                    branch.to_owned(),
                    WorktreeBranchMeta {
                        is_main: wt.is_main,
                        is_current: wt.is_current,
                        uncommitted_changes: wt.uncommitted_changes,
                        path: wt.path.clone(),
                    },
                );
            }
        }
        let mut worktree_entries: Vec<_> = worktrees
            .iter()
            .map(|(branch, meta)| {
                (
                    branch.as_str(),
                    meta.is_main,
                    meta.is_current,
                    meta.uncommitted_changes,
                    &meta.path,
                )
            })
            .collect();
        worktree_entries.sort_by(|a, b| a.0.cmp(b.0));
        let mut hasher = DefaultHasher::new();
        snapshot.branch_upstreams.hash(&mut hasher);
        remote_names_longest_first.hash(&mut hasher);
        worktree_entries.hash(&mut hasher);
        let branch_upstreams = snapshot
            .branch_upstreams
            .iter()
            .map(|(branch, tracking)| (branch.to_string(), tracking.to_string()))
            .collect();
        Self {
            branch_upstreams,
            remote_names_longest_first,
            worktrees,
            fingerprint: hasher.finish(),
        }
    }
}

pub(crate) fn compute_commit_branch_owners(
    commits: &githunk_git_core::CommitHistory,
    layout: &GraphLayout,
    ref_metadata: &RefSlotMetadata,
) -> Vec<Option<usize>> {
    let count = commits.commits.len();
    let mut owners = vec![None; count];
    if count == 0 {
        return owners;
    }

    let mut oid_to_index = std::collections::HashMap::with_capacity(count);
    for (index, commit) in commits.commits.iter().enumerate() {
        oid_to_index.insert(commit.oid, index);
    }

    let mut has_branch_ref = vec![false; count];
    let mut has_any_ref = vec![false; count];
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) || commit.refs.is_empty() {
            continue;
        }
        let badges = build_ref_slot_badges(&commit.refs, ref_metadata);
        if badges.is_empty() {
            continue;
        }
        has_any_ref[index] = true;
        has_branch_ref[index] = badges
            .iter()
            .any(|badge| badge.has_local || badge.has_remote);
    }

    // Pass 1: propagate direct first-parent branch spines (HEAD/branches win over tags).
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) {
            continue;
        }
        if has_branch_ref[index] || (has_any_ref[index] && owners[index].is_none()) {
            owners[index] = Some(index);
        }
        let Some(owner) = owners[index] else {
            continue;
        };
        if let Some(first_parent) = commit.parents.first()
            && let Some(&parent_idx) = oid_to_index.get(first_parent)
            && !layout.rows.get(parent_idx).is_some_and(|row| row.is_stash)
            && owners[parent_idx].is_none()
        {
            owners[parent_idx] = Some(owner);
        }
    }

    // Pass 2: attribute merged-in anonymous side branches to the enclosing branch tip.
    for (index, commit) in commits.commits.iter().enumerate() {
        if layout.rows.get(index).is_some_and(|row| row.is_stash) {
            continue;
        }
        let Some(owner) = owners[index] else {
            continue;
        };
        for parent in &commit.parents {
            if let Some(&parent_idx) = oid_to_index.get(parent)
                && !layout.rows.get(parent_idx).is_some_and(|row| row.is_stash)
                && owners[parent_idx].is_none()
            {
                owners[parent_idx] = Some(owner);
            }
        }
    }

    owners
}

pub(super) fn paint_ref_slot(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    color: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    paint_ref_slot_with_style(
        slot,
        bounds,
        color.opacity(if slot.is_head { 0.28 } else { 0.12 }),
        slot.is_head.then(|| (px(1.5), color.opacity(0.85))),
        color,
        radius,
        clip_top,
        window,
        cx,
    );
}

pub(super) fn paint_ref_slot_ghost(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    colors: ThemeColor,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    paint_ref_slot_with_style(
        slot,
        bounds,
        colors.muted.opacity(0.45),
        Some((px(1.0), colors.border.opacity(0.65))),
        colors.muted_foreground.opacity(0.85),
        radius,
        clip_top,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_ref_slot_with_style(
    slot: &PreparedRefSlot,
    bounds: Bounds<gpui_kit::Pixels>,
    fill_color: gpui_kit::Hsla,
    border: Option<(gpui_kit::Pixels, gpui_kit::Hsla)>,
    icon_color: gpui_kit::Hsla,
    radius: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let width = slot.total_inner_width + px(TAG_HORIZONTAL_PADDING * 2.0);
    let height = px(20.0);
    let tag_bounds = Bounds::new(
        point(
            bounds.origin.x,
            bounds.origin.y + (bounds.size.height - height) / 2.0,
        ),
        size(width, height),
    );
    let mut quad = fill(tag_bounds, fill_color).corner_radii(Corners::all(radius));
    if let Some((border_width, border_color)) = border {
        quad.border_widths = gpui_kit::Edges::all(border_width);
        quad.border_color = border_color;
    }
    window.paint_quad(quad);

    let icon_size = px(REF_ICON_SIZE);
    let icon_y = tag_bounds.origin.y + (height - icon_size) / 2.0;
    let mut cursor_x = tag_bounds.origin.x + px(TAG_HORIZONTAL_PADDING);
    if let Some(leading) = slot.leading_icon {
        let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
        window
            .paint_svg(
                icon_bounds,
                leading.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                icon_color,
                cx,
            )
            .ok();
        cursor_x += icon_size + px(REF_ICON_GAP);
    }
    if let Some(worktree) = slot.worktree_icon {
        let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
        window
            .paint_svg(
                icon_bounds,
                worktree.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                icon_color,
                cx,
            )
            .ok();
        cursor_x += icon_size + px(REF_ICON_GAP);
    }
    paint_line(
        &slot.label,
        point(cursor_x, tag_bounds.origin.y),
        height,
        None,
        clip_top,
        window,
        cx,
    );
    cursor_x += slot.label.line.width;
    if slot.show_local_icon || slot.show_remote_icon {
        cursor_x += px(REF_ICON_GAP);
        if slot.show_local_icon {
            let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
            window
                .paint_svg(
                    icon_bounds,
                    AssetIconName::Laptop.path(),
                    None,
                    gpui_kit::TransformationMatrix::unit(),
                    icon_color,
                    cx,
                )
                .ok();
            cursor_x += icon_size;
            if slot.show_remote_icon {
                cursor_x += px(REF_PAIR_GAP);
            }
        }
        if slot.show_remote_icon {
            let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
            window
                .paint_svg(
                    icon_bounds,
                    AssetIconName::Cloud.path(),
                    None,
                    gpui_kit::TransformationMatrix::unit(),
                    icon_color,
                    cx,
                )
                .ok();
            cursor_x += icon_size;
        }
    }
    if let Some(uncommitted) = &slot.uncommitted_label {
        cursor_x += px(REF_ICON_GAP);
        let icon_bounds = Bounds::new(point(cursor_x, icon_y), size(icon_size, icon_size));
        window
            .paint_svg(
                icon_bounds,
                AssetIconName::FilePenLine.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                slot.warning_color,
                cx,
            )
            .ok();
        cursor_x += icon_size + px(REF_PAIR_GAP);
        paint_line(
            uncommitted,
            point(cursor_x, tag_bounds.origin.y),
            height,
            None,
            clip_top,
            window,
            cx,
        );
        cursor_x += uncommitted.line.width;
    }
    if let Some(extra) = &slot.extra_count_label {
        cursor_x += px(REF_ICON_GAP);
        paint_line(
            extra,
            point(cursor_x, tag_bounds.origin.y),
            height,
            None,
            clip_top,
            window,
            cx,
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum GraphBranchCheckout {
    Local(String),
    Remote(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefSlotBadge {
    pub(crate) label: String,
    pub(crate) is_head: bool,
    pub(crate) leading_icon: Option<AssetIconName>,
    pub(crate) worktree_icon: Option<AssetIconName>,
    pub(crate) uncommitted_changes: usize,
    pub(crate) has_local: bool,
    pub(crate) has_remote: bool,
    pub(super) raw_refs: Vec<String>,
    pub(crate) tooltip_lines: Vec<String>,
    pub(super) checkout_target: Option<GraphBranchCheckout>,
    pub(crate) menu_target: Option<crate::ui::commit_menu::RefMenuTarget>,
}

#[derive(Clone, Debug)]
pub(super) enum ParsedCommitRef {
    LocalBranch {
        name: String,
        is_head: bool,
        raw: String,
    },
    RemoteBranch {
        full_name: String,
        short_name: String,
        raw: String,
    },
    Tag {
        name: String,
        raw: String,
    },
    DetachedHead {
        raw: String,
    },
}

pub(super) fn strip_remote_prefix<'a>(
    short: &'a str,
    metadata: &'a RefSlotMetadata,
) -> Option<(&'a str, &'a str)> {
    for remote in &metadata.remote_names_longest_first {
        if let Some(rest) = short
            .strip_prefix(remote.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            && !rest.is_empty()
        {
            return Some((remote.as_str(), rest));
        }
    }
    if metadata.remote_names_longest_first.is_empty()
        && let Some((remote, rest)) = short.split_once('/')
        && remote == "origin"
        && !rest.is_empty()
    {
        return Some((remote, rest));
    }
    None
}

pub(super) fn parse_commit_ref(
    reference: &str,
    metadata: &RefSlotMetadata,
) -> Option<ParsedCommitRef> {
    let reference = reference.trim();
    if reference.is_empty()
        || reference == "refs/stash"
        || reference.starts_with("stash@{")
        || reference.starts_with("refs/stash@{")
    {
        return None;
    }
    if let Some(name) = reference.strip_prefix("HEAD -> ") {
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        return Some(ParsedCommitRef::LocalBranch {
            name: name.to_owned(),
            is_head: true,
            raw: reference.to_owned(),
        });
    }
    if let Some(name) = reference.strip_prefix("refs/heads/") {
        return Some(ParsedCommitRef::LocalBranch {
            name: name.to_owned(),
            is_head: false,
            raw: reference.to_owned(),
        });
    }
    if let Some(name) = reference
        .strip_prefix("tag: ")
        .or_else(|| reference.strip_prefix("refs/tags/"))
    {
        return Some(ParsedCommitRef::Tag {
            name: name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    if reference == "HEAD" {
        return Some(ParsedCommitRef::DetachedHead {
            raw: reference.to_owned(),
        });
    }
    if let Some(short) = reference.strip_prefix("refs/remotes/") {
        if short.ends_with("/HEAD") || short.contains("/HEAD -> ") {
            return None;
        }
        let (_, short_name) = strip_remote_prefix(short, metadata)
            .or_else(|| short.split_once('/'))
            .unwrap_or(("", short));
        return Some(ParsedCommitRef::RemoteBranch {
            full_name: short.to_owned(),
            short_name: short_name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    if reference.ends_with("/HEAD") || reference.contains("/HEAD -> ") {
        return None;
    }
    if let Some((_, short_name)) = strip_remote_prefix(reference, metadata) {
        return Some(ParsedCommitRef::RemoteBranch {
            full_name: reference.to_owned(),
            short_name: short_name.to_owned(),
            raw: reference.to_owned(),
        });
    }
    Some(ParsedCommitRef::LocalBranch {
        name: reference.to_owned(),
        is_head: false,
        raw: reference.to_owned(),
    })
}

pub(crate) fn build_ref_slot_badges(
    refs: &[String],
    metadata: &RefSlotMetadata,
) -> Vec<RefSlotBadge> {
    let mut locals = Vec::new();
    let mut remotes = Vec::new();
    let mut tags = Vec::new();
    let mut detached = Vec::new();

    for raw in refs {
        let Some(parsed) = parse_commit_ref(raw, metadata) else {
            continue;
        };
        match parsed {
            ParsedCommitRef::LocalBranch { name, is_head, raw } => {
                locals.push((name, is_head, raw));
            }
            ParsedCommitRef::RemoteBranch {
                full_name,
                short_name,
                raw,
            } => {
                remotes.push((full_name, short_name, raw));
            }
            ParsedCommitRef::Tag { name, raw } => tags.push((name, raw)),
            ParsedCommitRef::DetachedHead { raw } => detached.push(raw),
        }
    }

    let mut remote_consumed = vec![false; remotes.len()];
    let mut head_badges = Vec::new();
    let mut local_badges = Vec::new();

    for (local_name, is_head, raw) in locals {
        let mut raw_refs = vec![raw.clone()];
        let mut tooltip_lines = vec![raw];
        let mut has_remote = false;
        let explicit_upstream = metadata.branch_upstreams.get(&local_name);
        let has_explicit_upstream = explicit_upstream.is_some();
        for (idx, (full_name, short_name, remote_raw)) in remotes.iter().enumerate() {
            let upstream_match = explicit_upstream.is_some_and(|tracking| tracking == full_name);
            let same_name_match = short_name == &local_name;
            if upstream_match || same_name_match {
                remote_consumed[idx] = true;
                has_remote = true;
                raw_refs.push(remote_raw.clone());
                let same_name_associated = same_name_match
                    && (upstream_match
                        || (!has_explicit_upstream
                            && metadata.remote_names_longest_first.len() <= 1));
                if !same_name_associated {
                    tooltip_lines.push(remote_raw.clone());
                }
            }
        }
        let wt_meta = metadata.worktrees.get(&local_name);
        let wt_icon = wt_meta.map(|wt| {
            if wt.is_main {
                AssetIconName::House
            } else {
                AssetIconName::FolderGit2
            }
        });
        let (leading_icon, worktree_icon) = if is_head {
            (Some(AssetIconName::Check), wt_icon)
        } else {
            (wt_icon, None)
        };
        let uncommitted_changes = wt_meta.map_or(0, |wt| wt.uncommitted_changes);
        if let Some(wt) = wt_meta {
            let wt_kind = if wt.is_main {
                crate::t!("worktree.main")
            } else {
                crate::t!("worktree.linked")
            };
            tooltip_lines.push(format!("{wt_kind}: {}", wt.path.display()));
            if wt.uncommitted_changes > 0 {
                tooltip_lines.push(
                    crate::t!(
                        "worktree.status_uncommitted",
                        count = wt.uncommitted_changes
                    )
                    .to_string(),
                );
            }
        }
        let badge = RefSlotBadge {
            label: local_name.clone(),
            is_head,
            leading_icon,
            worktree_icon,
            uncommitted_changes,
            has_local: true,
            has_remote,
            raw_refs,
            tooltip_lines,
            checkout_target: (!is_head).then_some(GraphBranchCheckout::Local(local_name.clone())),
            menu_target: Some(crate::ui::commit_menu::RefMenuTarget::LocalBranch(
                local_name,
            )),
        };
        if is_head {
            head_badges.push(badge);
        } else {
            local_badges.push(badge);
        }
    }

    local_badges.sort_by_key(|badge| !badge.has_remote);
    let mut badges = head_badges;
    badges.extend(local_badges);

    let show_remote_prefix = metadata.remote_names_longest_first.len() > 1;
    for (idx, (full_name, short_name, raw)) in remotes.into_iter().enumerate() {
        if remote_consumed[idx] {
            continue;
        }
        badges.push(RefSlotBadge {
            label: if show_remote_prefix {
                full_name.clone()
            } else {
                short_name
            },
            is_head: false,
            leading_icon: None,
            worktree_icon: None,
            uncommitted_changes: 0,
            has_local: false,
            has_remote: true,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: Some(GraphBranchCheckout::Remote(full_name.clone())),
            menu_target: Some(crate::ui::commit_menu::RefMenuTarget::RemoteBranch(
                full_name,
            )),
        });
    }

    for (name, raw) in tags {
        badges.push(RefSlotBadge {
            label: name.clone(),
            is_head: false,
            leading_icon: Some(AssetIconName::Tag),
            worktree_icon: None,
            uncommitted_changes: 0,
            has_local: false,
            has_remote: false,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: None,
            menu_target: Some(crate::ui::commit_menu::RefMenuTarget::Tag(name)),
        });
    }

    for raw in detached {
        badges.push(RefSlotBadge {
            label: "HEAD".to_owned(),
            is_head: true,
            leading_icon: Some(AssetIconName::Check),
            worktree_icon: None,
            uncommitted_changes: 0,
            has_local: false,
            has_remote: false,
            raw_refs: vec![raw.clone()],
            tooltip_lines: vec![raw],
            checkout_target: None,
            menu_target: None,
        });
    }

    if badges.is_empty()
        && let Some(first) = refs.first()
    {
        let label = first
            .strip_prefix("refs/stash@{")
            .map_or_else(|| first.clone(), |rest| format!("stash@{{{rest}"));
        badges.push(RefSlotBadge {
            label,
            is_head: false,
            leading_icon: None,
            worktree_icon: None,
            uncommitted_changes: 0,
            has_local: false,
            has_remote: false,
            raw_refs: vec![first.clone()],
            tooltip_lines: vec![first.clone()],
            checkout_target: None,
            menu_target: None,
        });
    }

    badges
}

pub(super) struct PreparedRefSlot {
    pub(super) label: FittedText,
    pub(super) is_head: bool,
    pub(super) leading_icon: Option<AssetIconName>,
    pub(super) worktree_icon: Option<AssetIconName>,
    pub(super) show_local_icon: bool,
    pub(super) show_remote_icon: bool,
    pub(super) uncommitted_label: Option<FittedText>,
    pub(super) warning_color: gpui_kit::Hsla,
    pub(super) extra_count_label: Option<FittedText>,
    pub(super) tooltip_text: String,
    pub(super) show_tooltip: bool,
    pub(super) outer_max_width: gpui_kit::Pixels,
    pub(super) total_inner_width: gpui_kit::Pixels,
}

impl PreparedRefSlot {
    pub(super) fn tooltip_text(&self) -> Option<&str> {
        (self.show_tooltip && self.outer_max_width > px(0.0)).then_some(self.tooltip_text.as_str())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_ref_slot(
    refs: &[String],
    metadata: &RefSlotMetadata,
    max_width: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    warning_color: gpui_kit::Hsla,
    search_query: &str,
    search_options: githunk_git_core::SearchOptions,
    ref_highlight: Option<SearchHighlightStyle>,
    window: &mut gpui_kit::Window,
) -> Option<PreparedRefSlot> {
    prepare_ref_slot_with_mode(
        refs,
        metadata,
        max_width,
        ref_color,
        warning_color,
        search_query,
        search_options,
        ref_highlight,
        false,
        window,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_ref_slot_with_mode(
    refs: &[String],
    metadata: &RefSlotMetadata,
    max_width: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    warning_color: gpui_kit::Hsla,
    search_query: &str,
    search_options: githunk_git_core::SearchOptions,
    ref_highlight: Option<SearchHighlightStyle>,
    ghost: bool,
    window: &mut gpui_kit::Window,
) -> Option<PreparedRefSlot> {
    let badges = build_ref_slot_badges(refs, metadata);
    let primary = badges.first()?;
    let mut leading_icon = if ghost && primary.leading_icon == Some(AssetIconName::Check) {
        None
    } else {
        primary.leading_icon
    };
    let mut worktree_icon = if ghost { None } else { primary.worktree_icon };
    let mut show_local_icon = primary.has_local;
    let mut show_remote_icon = primary.has_remote;
    let mut uncommitted_label = (!ghost && primary.uncommitted_changes > 0).then(|| {
        let count_text = if primary.uncommitted_changes > 99 {
            "99+".to_owned()
        } else {
            primary.uncommitted_changes.to_string()
        };
        fit_text_highlighted(
            &count_text,
            max_width,
            px(REF_COUNT_FONT_SIZE),
            warning_color,
            gpui_kit::FontWeight::MEDIUM,
            &[],
            None,
            window,
        )
    });
    let extra_badges = badges.len().saturating_sub(1);
    let extra_text = (extra_badges > 0).then(|| format!("+{extra_badges}"));
    let mut extra_count_label = extra_text.as_deref().map(|label| {
        fit_text_highlighted(
            label,
            max_width,
            px(REF_COUNT_FONT_SIZE),
            ref_color,
            gpui_kit::FontWeight::MEDIUM,
            &[],
            None,
            window,
        )
    });

    let decoration_width = |lead: Option<AssetIconName>,
                            wt_icon: Option<AssetIconName>,
                            local: bool,
                            remote: bool,
                            uncommitted: Option<&FittedText>,
                            extra: Option<&FittedText>| {
        let mut width = px(0.0);
        if lead.is_some() {
            width += px(REF_ICON_SIZE + REF_ICON_GAP);
        }
        if wt_icon.is_some() {
            width += px(REF_ICON_SIZE + REF_ICON_GAP);
        }
        if local || remote {
            width += px(REF_ICON_GAP);
            if local {
                width += px(REF_ICON_SIZE);
                if remote {
                    width += px(REF_PAIR_GAP);
                }
            }
            if remote {
                width += px(REF_ICON_SIZE);
            }
        }
        if let Some(uncommitted) = uncommitted {
            width += px(REF_ICON_GAP + REF_ICON_SIZE + REF_PAIR_GAP) + uncommitted.line.width;
        }
        if let Some(extra) = extra {
            width += px(REF_ICON_GAP) + extra.line.width;
        }
        width
    };

    let min_text_width = px(14.0);
    if max_width
        < decoration_width(
            leading_icon,
            worktree_icon,
            show_local_icon,
            show_remote_icon,
            uncommitted_label.as_ref(),
            extra_count_label.as_ref(),
        ) + min_text_width
    {
        extra_count_label = None;
    }
    if max_width
        < decoration_width(
            leading_icon,
            worktree_icon,
            show_local_icon,
            show_remote_icon,
            uncommitted_label.as_ref(),
            None,
        ) + min_text_width
    {
        uncommitted_label = None;
    }
    if max_width
        < decoration_width(
            leading_icon,
            worktree_icon,
            show_local_icon,
            show_remote_icon,
            None,
            None,
        ) + min_text_width
    {
        show_local_icon = false;
        show_remote_icon = false;
    }
    if max_width
        < decoration_width(leading_icon, worktree_icon, false, false, None, None) + px(10.0)
    {
        worktree_icon = None;
    }
    if max_width < decoration_width(leading_icon, None, false, false, None, None) + px(10.0) {
        leading_icon = None;
    }

    let used_decor = decoration_width(
        leading_icon,
        worktree_icon,
        show_local_icon,
        show_remote_icon,
        uncommitted_label.as_ref(),
        extra_count_label.as_ref(),
    );
    let text_budget = (max_width - used_decor).max(px(0.0));
    let ref_ranges = if !search_query.is_empty() {
        githunk_git_core::search_match_ranges(&primary.label, search_query, search_options)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut label = fit_text_highlighted(
        &primary.label,
        text_budget,
        px(11.0),
        ref_color,
        gpui_kit::FontWeight::MEDIUM,
        &ref_ranges,
        ref_highlight,
        window,
    );
    label.max_width = text_budget;
    let total_inner_width = (used_decor + label.line.width).min(max_width);

    let all_tooltip_lines = badges
        .iter()
        .flat_map(|badge| badge.tooltip_lines.iter().cloned())
        .collect::<Vec<_>>();
    let tooltip_text = if all_tooltip_lines.is_empty() {
        refs.join("\n")
    } else {
        all_tooltip_lines.join("\n")
    };
    let show_tooltip = label.truncated
        || all_tooltip_lines.len() > 1
        || all_tooltip_lines
            .first()
            .is_some_and(|line| line != &primary.label);

    Some(PreparedRefSlot {
        label,
        is_head: !ghost && primary.is_head,
        leading_icon,
        worktree_icon,
        show_local_icon,
        show_remote_icon,
        uncommitted_label,
        warning_color,
        extra_count_label,
        tooltip_text,
        show_tooltip,
        outer_max_width: max_width,
        total_inner_width,
    })
}
