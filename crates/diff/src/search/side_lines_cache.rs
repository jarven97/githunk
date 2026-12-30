use crate::{DiffDocumentFile as DiffFile, DiffLinePosition, DiffSide};

/// Cached per-side source lines extracted from the full patch so Split mode
/// can search and highlight Left (`Original`) and Right (`Modified`) completely
/// independently without cross-contaminating unchanged context lines.
#[derive(Clone, Debug, Default)]
pub struct SideLinesCache {
    pub original: Vec<(DiffLinePosition, String)>,
    pub modified: Vec<(DiffLinePosition, String)>,
}

impl SideLinesCache {
    pub fn from_files(files: &[DiffFile]) -> Self {
        let mut cache = Self::default();
        for file in files {
            for hunk in &file.hunks {
                for line in &hunk.lines {
                    match line.kind {
                        crate::LineKind::Context => {
                            if let Some(old_line) = line.old_line {
                                cache.original.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Original,
                                        old_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                            if let Some(new_line) = line.new_line {
                                cache.modified.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Modified,
                                        new_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                        crate::LineKind::Removed => {
                            if let Some(old_line) = line.old_line {
                                cache.original.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Original,
                                        old_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                        crate::LineKind::Added => {
                            if let Some(new_line) = line.new_line {
                                cache.modified.push((
                                    DiffLinePosition::new(
                                        file.path.as_str(),
                                        DiffSide::Modified,
                                        new_line,
                                    ),
                                    line.text.to_string(),
                                ));
                            }
                        }
                    }
                }
            }
        }
        cache
    }

    pub fn from_patch(patch: &str, files: &[DiffFile]) -> Self {
        if !files.is_empty() {
            return Self::from_files(files);
        }
        let mut cache = Self::default();
        if patch.is_empty() {
            return cache;
        }

        let mut file_sections: Vec<&str> = Vec::new();
        let mut current_start: Option<usize> = None;
        let mut offset = 0usize;
        for line in patch.split_inclusive('\n') {
            if line.starts_with("diff --git ") {
                if let Some(start) = current_start {
                    file_sections.push(&patch[start..offset]);
                }
                current_start = Some(offset);
            }
            offset += line.len();
        }
        if let Some(start) = current_start {
            file_sections.push(&patch[start..]);
        } else {
            file_sections.push(patch);
        }

        for section in file_sections {
            let path = extract_patch_section_path(section);
            let mut old_line = 0usize;
            let mut new_line = 0usize;
            let mut in_hunk = false;

            for raw_line in section.lines() {
                let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                if let Some((o_start, n_start)) = parse_hunk_header_starts(line) {
                    old_line = o_start;
                    new_line = n_start;
                    in_hunk = true;
                    continue;
                }
                if !in_hunk {
                    continue;
                }
                if let Some(content) = line.strip_prefix(' ') {
                    if old_line > 0 {
                        cache.original.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Modified, new_line),
                            content.to_owned(),
                        ));
                        new_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('-') {
                    if old_line > 0 {
                        cache.original.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Original, old_line),
                            content.to_owned(),
                        ));
                        old_line += 1;
                    }
                } else if let Some(content) = line.strip_prefix('+') {
                    if new_line > 0 {
                        cache.modified.push((
                            DiffLinePosition::new(path.as_str(), DiffSide::Modified, new_line),
                            content.to_owned(),
                        ));
                        new_line += 1;
                    }
                } else if line.starts_with('\\') {
                    // "\ No newline at end of file" — ignore.
                }
            }
        }

        cache
    }

    pub(super) fn lines_for_side(&self, side: DiffSide) -> &[(DiffLinePosition, String)] {
        match side {
            DiffSide::Original => &self.original,
            DiffSide::Modified => &self.modified,
        }
    }
}

fn extract_patch_section_path(section: &str) -> String {
    let mut from_git_header: Option<String> = None;
    let mut from_old_header: Option<String> = None;
    for raw_line in section.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.starts_with("@@ ") {
            break;
        }
        if let Some(rest) = line.strip_prefix("+++ ") {
            let trimmed = rest.trim().trim_matches('"');
            if trimmed != "/dev/null" {
                return trimmed.strip_prefix("b/").unwrap_or(trimmed).to_owned();
            }
        } else if let Some(rest) = line.strip_prefix("--- ") {
            let trimmed = rest.trim().trim_matches('"');
            if trimmed != "/dev/null" {
                from_old_header = Some(trimmed.strip_prefix("a/").unwrap_or(trimmed).to_owned());
            }
        } else if let Some(rest) = line.strip_prefix("diff --git ")
            && let Some((_, b_part)) = rest.rsplit_once(" b/")
        {
            from_git_header = Some(b_part.trim().trim_matches('"').to_owned());
        }
    }
    from_old_header.or(from_git_header).unwrap_or_default()
}

fn parse_hunk_header_starts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let header = &rest[..end];
    let (old_part, new_part) = header.split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}
