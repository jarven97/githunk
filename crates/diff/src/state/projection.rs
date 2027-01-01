use super::*;

impl NativeDiffState {
    pub(super) fn projection_options(&self) -> ProjectionOptions {
        ProjectionOptions {
            mode: self.mode,
            show_file_headers: self.show_file_headers,
            hunk_header_mode: self.hunk_header_mode,
            inline_anchors: self.inline_anchors_key.clone(),
            bottom_spacer: self.bottom_spacer,
            context_lines: if self.all_unchanged_expanded {
                None
            } else {
                self.context_lines
            },
            min_collapsed_lines: self.min_collapsed_lines,
        }
    }

    /// Captures the top visible code line (accounting for any sticky multi-file
    /// header covering the top row) and scroll offsets so another `NativeDiffState`
    /// can smoothly restore the exact same viewport position.
    pub fn capture_viewport_anchor(&self) -> DiffViewportAnchor {
        let mut anchor = self.capture_scroll_anchor();
        if self.sticky_file().is_some()
            && !self.projected.rows.is_empty()
            && let Some(top) = Some(self.list_state.logical_scroll_top())
        {
            let next_ix = (top.item_ix + 1).min(self.projected.rows.len().saturating_sub(1));
            if let Some(row) = self.projected.rows.get(next_ix) {
                let file_path = self
                    .files_snapshot
                    .get(row.file_ix)
                    .map(|f| f.path.clone())
                    .or_else(|| {
                        self.document
                            .files()
                            .get(row.file_ix)
                            .map(|f| f.path.clone())
                    });
                for candidate in self.projected.rows.iter().skip(next_ix) {
                    if candidate.file_ix != row.file_ix {
                        break;
                    }
                    if let Some((p, a)) = row_line_anchors(candidate, file_path.as_deref()) {
                        anchor.at_top = false;
                        anchor.primary_line = p;
                        anchor.alt_line = a;
                        anchor.file_path = file_path;
                        anchor.row_key = candidate.key.clone();
                        break;
                    }
                }
            }
        }
        anchor
    }

    /// Restores a previously captured [`DiffViewportAnchor`], compensating for
    /// multi-file sticky headers when switching from single-file to multi-file
    /// view so the anchored code line stays at the same visual position.
    pub fn restore_viewport_anchor(
        &mut self,
        anchor: &DiffViewportAnchor,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.projected.rows.is_empty() {
            return false;
        }
        let target_row = anchor
            .primary_line
            .as_ref()
            .and_then(|p| self.projected.row_for_line(p))
            .or_else(|| {
                anchor
                    .alt_line
                    .as_ref()
                    .and_then(|p| self.projected.row_for_line(p))
            })
            .or_else(|| {
                self.projected
                    .rows
                    .iter()
                    .position(|r| r.key == anchor.row_key)
            });

        let target_offset = if let Some(row_ix) = target_row {
            let has_sticky_overlay =
                self.sticky_header && self.show_file_headers && self.document.files().len() > 1;
            if has_sticky_overlay
                && let Some((hdr_ix, _)) = self.projected.sticky_file_for_row(row_ix)
                && row_ix > hdr_ix
            {
                if anchor.at_top {
                    ListOffset {
                        item_ix: hdr_ix,
                        offset_in_item: px(0.0),
                    }
                } else {
                    ListOffset {
                        item_ix: row_ix.saturating_sub(1).max(hdr_ix),
                        offset_in_item: anchor.offset_in_item,
                    }
                }
            } else {
                ListOffset {
                    item_ix: row_ix,
                    offset_in_item: anchor.offset_in_item,
                }
            }
        } else if let Some(path) = anchor.file_path.as_deref()
            && let Some((hdr_ix, _)) = self
                .projected
                .file_header_rows
                .iter()
                .find(|(_, p)| p == path)
        {
            ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: px(0.0),
            }
        } else if anchor.at_top {
            ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            }
        } else {
            return false;
        };

        self.list_state.scroll_to(target_offset);
        if anchor.horizontal_scroll_x > px(0.0) {
            self.h_scroll
                .set_scroll_x(anchor.horizontal_scroll_x, anchor.horizontal_scroll_x);
        }
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
        cx.emit(NativeDiffEvent::Scrolled);
        cx.notify();
        true
    }

    pub(super) fn capture_scroll_anchor(&self) -> ScrollAnchor {
        let top = self.list_state.logical_scroll_top();
        let horizontal_scroll_x = self.h_scroll.scroll_x();
        if top.item_ix == 0
            && top.offset_in_item <= px(0.5)
            && !self.show_file_headers
            && self.document.files().len() <= 1
        {
            let file_path = self.document.files().first().map(|f| f.path.clone());
            let mut primary_line = None;
            let mut alt_line = None;
            for row in &self.projected.rows {
                if let Some((p, a)) = row_line_anchors(row, file_path.as_deref()) {
                    primary_line = p;
                    alt_line = a;
                    break;
                }
            }
            return ScrollAnchor {
                at_top: true,
                primary_line,
                alt_line,
                file_path,
                row_key: String::new(),
                offset_in_item: px(0.0),
                horizontal_scroll_x,
            };
        }
        let rows = &self.projected.rows;
        let clamped_ix = top.item_ix.min(rows.len().saturating_sub(1));
        let Some(top_row) = rows.get(clamped_ix) else {
            return ScrollAnchor {
                at_top: true,
                primary_line: None,
                alt_line: None,
                file_path: None,
                row_key: String::new(),
                offset_in_item: px(0.0),
                horizontal_scroll_x,
            };
        };
        let file_path = self
            .files_snapshot
            .get(top_row.file_ix)
            .map(|f| f.path.clone())
            .or_else(|| {
                self.document
                    .files()
                    .get(top_row.file_ix)
                    .map(|f| f.path.clone())
            });
        let mut primary_line = None;
        let mut alt_line = None;
        if !matches!(
            top_row.kind,
            crate::document::DisplayRowKind::FileHeader { .. }
        ) {
            for row in rows.iter().skip(clamped_ix) {
                if row.file_ix != top_row.file_ix {
                    break;
                }
                if let Some((p, a)) = row_line_anchors(row, file_path.as_deref()) {
                    primary_line = p;
                    alt_line = a;
                    break;
                }
            }
        }
        ScrollAnchor {
            at_top: false,
            primary_line,
            alt_line,
            file_path,
            row_key: top_row.key.clone(),
            offset_in_item: top.offset_in_item,
            horizontal_scroll_x,
        }
    }

    pub(super) fn sync_files_snapshot(&mut self, dirty_paths: Option<&[&str]>) {
        let Some(dirty_paths) = dirty_paths else {
            self.files_snapshot = self
                .document
                .files()
                .iter()
                .cloned()
                .map(Arc::new)
                .collect();
            return;
        };
        let mut prev_by_path: HashMap<&str, &Arc<DiffDocumentFile>> =
            HashMap::with_capacity(self.files_snapshot.len());
        for arc in self.files_snapshot.iter() {
            prev_by_path.insert(arc.path.as_str(), arc);
        }
        let next: Vec<Arc<DiffDocumentFile>> = self
            .document
            .files()
            .iter()
            .map(|file| {
                let is_dirty = dirty_paths.contains(&file.path.as_str());
                if !is_dirty && let Some(existing) = prev_by_path.get(file.path.as_str()) {
                    Arc::clone(existing)
                } else {
                    Arc::new(file.clone())
                }
            })
            .collect();
        self.files_snapshot = Arc::from(next);
    }

    pub(super) fn reproject_preserving_scroll(&mut self, reset_to_top: bool) {
        self.reproject_with_dirty(reset_to_top, None);
    }

    pub(super) fn reproject_with_dirty(
        &mut self,
        reset_to_top: bool,
        dirty_paths: Option<&[&str]>,
    ) {
        let anchor = (!reset_to_top).then(|| self.capture_scroll_anchor());
        let old_projected = Arc::clone(&self.projected);
        let old_rows = &old_projected.rows;
        self.sync_files_snapshot(dirty_paths);
        let projected = project_document_incremental(
            &self.files_snapshot,
            self.document.files(),
            &self.projection_options(),
            &mut self.projection_cache,
        );
        let old_item_count = self.list_item_count();
        let new_item_count =
            compute_list_item_count(&projected, self.last_list_height, self.estimated_row_height);
        let old_non_spacer = if has_bottom_spacer_row(&old_projected) {
            old_rows.len().saturating_sub(1)
        } else {
            old_rows.len()
        };
        let new_non_spacer = if has_bottom_spacer_row(&projected) {
            projected.rows.len().saturating_sub(1)
        } else {
            projected.rows.len()
        };
        let old_spacer_slots = old_item_count.saturating_sub(old_non_spacer);
        let new_spacer_slots = new_item_count.saturating_sub(new_non_spacer);
        let mut needs_restore = !reset_to_top;
        if reset_to_top || old_non_spacer == 0 {
            self.active_hunk_nav_row = None;
            self.list_state
                .reset_with_uniform_height(new_item_count, self.estimated_row_height);
        } else {
            let old_slice = &old_rows[..old_non_spacer];
            let new_slice = &projected.rows[..new_non_spacer];
            let prefix = old_slice
                .iter()
                .zip(new_slice)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let max_suffix = old_non_spacer.min(new_non_spacer) - prefix;
            let suffix = old_slice[prefix..]
                .iter()
                .rev()
                .zip(new_slice[prefix..].iter().rev())
                .take(max_suffix)
                .take_while(|(a, b)| a.key == b.key)
                .count();
            let old_mid_end = old_non_spacer - suffix;
            let new_mid_len = new_non_spacer - prefix - suffix;
            let content_changed = prefix < old_mid_end || new_mid_len > 0;
            let spacer_changed = old_spacer_slots != new_spacer_slots;
            if content_changed || spacer_changed {
                let top_before = self.list_state.logical_scroll_top();
                self.active_hunk_nav_row = None;
                if content_changed {
                    self.list_state.splice(prefix..old_mid_end, new_mid_len);
                }
                if spacer_changed {
                    self.list_state.splice(
                        new_non_spacer..new_non_spacer + old_spacer_slots,
                        new_spacer_slots,
                    );
                }
                // Apply uniform height hints to newly inserted off-screen rows
                // without wiping measured heights of unchanged rows or resetting scroll.
                let _ = self
                    .list_state
                    .clone()
                    .with_uniform_item_height(self.estimated_row_height);
                // When the spliced edit is strictly below the current viewport top,
                // visible rows above it did not shift, so skip calling `scroll_to`
                // to avoid waking the scroll handler / flashing the scrollbar.
                if prefix > top_before.item_ix {
                    needs_restore = false;
                }
            } else {
                needs_restore = false;
            }
        }
        self.projected = Arc::new(projected);
        self.doc_revision = self.doc_revision.wrapping_add(1);
        if needs_restore && let Some(anchor) = anchor {
            self.restore_scroll_anchor(&anchor);
        }
        self.last_sticky_path = self.sticky_file().map(|(_, p)| p);
    }

    pub(crate) fn has_bottom_spacer(&self) -> bool {
        has_bottom_spacer_row(&self.projected)
    }

    pub(crate) fn non_spacer_row_count(&self) -> usize {
        if self.has_bottom_spacer() {
            self.projected.rows.len() - 1
        } else {
            self.projected.rows.len()
        }
    }

    pub(crate) fn bottom_spacer_height_px(&self) -> Pixels {
        compute_effective_bottom_spacer_height(self.last_list_height, self.estimated_row_height)
    }

    pub(crate) fn bottom_spacer_slot_count(&self) -> usize {
        if self.has_bottom_spacer() {
            compute_bottom_spacer_slot_count(self.last_list_height, self.estimated_row_height)
        } else {
            0
        }
    }

    pub(crate) fn list_item_count(&self) -> usize {
        self.non_spacer_row_count() + self.bottom_spacer_slot_count()
    }

    #[cfg(test)]
    pub(crate) fn estimated_row_height(&self) -> Pixels {
        self.estimated_row_height
    }

    /// Re-applies uniform height hints when row height changes or after GPUI's
    /// `List::prepaint` wipes `size_hint` on first layout / width resize.
    pub(crate) fn sync_layout_metrics(
        &mut self,
        row_height: Pixels,
        list_width: Pixels,
        list_height: Pixels,
    ) -> bool {
        let height_changed = (self.estimated_row_height - row_height).abs() > px(0.5);
        let width_changed =
            list_width > px(0.0) && (self.last_list_width - list_width).abs() > px(0.5);
        let list_height_changed =
            list_height > px(0.0) && (self.last_list_height - list_height).abs() > px(0.5);
        if !height_changed && !width_changed && !list_height_changed {
            return false;
        }
        let prev_slots = self.bottom_spacer_slot_count();
        if list_height > px(0.0) {
            self.last_list_height = list_height;
        }
        let next_slots = self.bottom_spacer_slot_count();
        if !height_changed && !width_changed && prev_slots == next_slots {
            if self.has_bottom_spacer() {
                let last = self.list_item_count().saturating_sub(1);
                self.list_state.remeasure_items(last..last + 1);
            }
            return true;
        }
        let anchor = self.capture_scroll_anchor();
        self.estimated_row_height = row_height;
        if list_width > px(0.0) {
            self.last_list_width = list_width;
        }
        self.list_state
            .reset_with_uniform_height(self.list_item_count(), row_height);
        self.restore_scroll_anchor(&anchor);
        true
    }

    pub(super) fn restore_scroll_anchor(&self, anchor: &ScrollAnchor) {
        if self.projected.rows.is_empty() {
            return;
        }
        let scroll_if_needed = |target: ListOffset| {
            let current = self.list_state.logical_scroll_top();
            if current.item_ix != target.item_ix
                || (current.offset_in_item - target.offset_in_item).abs() > px(0.5)
            {
                self.list_state.scroll_to(target);
            }
        };
        if anchor.at_top {
            scroll_if_needed(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
            return;
        }
        if let Some(row_ix) = anchor
            .primary_line
            .as_ref()
            .and_then(|p| self.projected.row_for_line(p))
            .or_else(|| {
                anchor
                    .alt_line
                    .as_ref()
                    .and_then(|p| self.projected.row_for_line(p))
            })
            .or_else(|| {
                self.projected
                    .rows
                    .iter()
                    .position(|r| r.key == anchor.row_key)
            })
        {
            scroll_if_needed(ListOffset {
                item_ix: row_ix,
                offset_in_item: anchor.offset_in_item,
            });
            return;
        }
        if let Some(path) = anchor.file_path.as_deref()
            && let Some((hdr_ix, _)) = self
                .projected
                .file_header_rows
                .iter()
                .find(|(_, p)| p == path)
        {
            let offset = if anchor.offset_in_item <= px(0.5) {
                px(0.0)
            } else {
                anchor.offset_in_item
            };
            scroll_if_needed(ListOffset {
                item_ix: *hdr_ix,
                offset_in_item: offset,
            });
            return;
        }
        let fallback = self
            .list_state
            .logical_scroll_top()
            .item_ix
            .min(self.projected.rows.len().saturating_sub(1));
        scroll_if_needed(ListOffset {
            item_ix: fallback,
            offset_in_item: px(0.0),
        });
    }
}

pub(super) fn has_bottom_spacer_row(projected: &ProjectedDiff) -> bool {
    matches!(
        projected.rows.last().map(|r| &r.kind),
        Some(crate::document::DisplayRowKind::BottomSpacer)
    )
}

pub(super) fn compute_effective_bottom_spacer_height(
    _viewport_height: Pixels,
    _row_height: Pixels,
) -> Pixels {
    crate::viewport::CODE_VIEW_PADDING_Y
}

pub(super) fn compute_bottom_spacer_slot_count(
    viewport_height: Pixels,
    row_height: Pixels,
) -> usize {
    let spacer_h = f32::from(compute_effective_bottom_spacer_height(
        viewport_height,
        row_height,
    ));
    let rh = f32::from(row_height).max(1.0);
    (spacer_h / rh).ceil().max(1.0) as usize
}

pub(super) fn compute_list_item_count(
    projected: &ProjectedDiff,
    viewport_height: Pixels,
    row_height: Pixels,
) -> usize {
    if has_bottom_spacer_row(projected) {
        projected.rows.len() - 1 + compute_bottom_spacer_slot_count(viewport_height, row_height)
    } else {
        projected.rows.len()
    }
}
