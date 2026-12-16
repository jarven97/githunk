//! Unified diff hunk parsing and partial (hunk-level & line-level) patch
//! construction for selective staging, unstaging, and discarding.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchLineKind {
    Context,
    Added,
    Removed,
    NoNewline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchLine {
    pub kind: PatchLineKind,
    /// Line text without the leading diff prefix (`' '`, `'+'`, `'-'`) and
    /// without trailing newline. For `NoNewline`, holds the full marker line
    /// (e.g. `\ No newline at end of file`).
    pub text: String,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchHunk {
    pub index: usize,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub heading: String,
    pub lines: Vec<PatchLine>,
    pub first_old_change: Option<usize>,
    pub first_new_change: Option<usize>,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedPatch {
    pub headers: Vec<String>,
    pub hunks: Vec<PatchHunk>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchSelectionSide {
    Original,
    Modified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialPatchMode {
    /// Used when applying a subset of unstaged changes forward onto the
    /// pre-image (`git apply --cached`).
    Forward,
    /// Used when reverting a subset of changes in reverse from the post-image
    /// (`git apply --cached --reverse` for unstaging, or `git apply --reverse`
    /// for discarding from the working tree).
    Reverse,
}

/// Parses a single-file unified diff patch into file headers and structured hunks.
pub fn parse_single_file_patch(patch: &str) -> Option<ParsedPatch> {
    if patch.trim().is_empty() {
        return None;
    }
    let mut headers = Vec::new();
    let mut hunks = Vec::new();
    let mut current: Option<PatchHunk> = None;
    let mut old_line = 0usize;
    let mut new_line = 0usize;

    // Split strictly on `\n` (not `str::lines()`) so CRLF (`\r\n`) content lines
    // retain their trailing `\r` when reconstructed for `git apply`.
    let mut lines_iter = patch.split('\n').peekable();
    while let Some(raw) = lines_iter.next() {
        if raw.is_empty() && lines_iter.peek().is_none() {
            break;
        }
        let header_line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some((o_start, o_count, n_start, n_count, heading)) = parse_hunk_header(header_line)
        {
            if let Some(hunk) = current.take() {
                hunks.push(hunk);
            }
            old_line = o_start;
            new_line = n_start;
            current = Some(PatchHunk {
                index: hunks.len(),
                old_start: o_start,
                old_count: o_count,
                new_start: n_start,
                new_count: n_count,
                heading,
                lines: Vec::new(),
                first_old_change: None,
                first_new_change: None,
                added: 0,
                removed: 0,
            });
            continue;
        }

        let Some(hunk) = current.as_mut() else {
            headers.push(header_line.to_owned());
            continue;
        };

        if let Some(content) = raw.strip_prefix(' ') {
            hunk.lines.push(PatchLine {
                kind: PatchLineKind::Context,
                text: content.to_owned(),
                old_line: Some(old_line),
                new_line: Some(new_line),
            });
            old_line += 1;
            new_line += 1;
        } else if let Some(content) = raw.strip_prefix('+') {
            if hunk.first_new_change.is_none() {
                hunk.first_new_change = Some(new_line);
            }
            hunk.added += 1;
            hunk.lines.push(PatchLine {
                kind: PatchLineKind::Added,
                text: content.to_owned(),
                old_line: None,
                new_line: Some(new_line),
            });
            new_line += 1;
        } else if let Some(content) = raw.strip_prefix('-') {
            if hunk.first_old_change.is_none() {
                hunk.first_old_change = Some(old_line);
            }
            hunk.removed += 1;
            hunk.lines.push(PatchLine {
                kind: PatchLineKind::Removed,
                text: content.to_owned(),
                old_line: Some(old_line),
                new_line: None,
            });
            old_line += 1;
        } else if header_line.starts_with('\\') {
            hunk.lines.push(PatchLine {
                kind: PatchLineKind::NoNewline,
                text: header_line.to_owned(),
                old_line: None,
                new_line: None,
            });
        }
    }

    if let Some(hunk) = current.take() {
        hunks.push(hunk);
    }

    if headers.is_empty() || hunks.is_empty() {
        return None;
    }

    Some(ParsedPatch { headers, hunks })
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize, usize, usize, String)> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let range_part = &rest[..end];
    let heading = rest[end + 3..].trim().to_owned();
    let (old_part, new_part) = range_part.split_once(" +")?;
    let (old_start, old_count) = parse_range_pair(old_part)?;
    let (new_start, new_count) = parse_range_pair(new_part)?;
    Some((old_start, old_count, new_start, new_count, heading))
}

fn parse_range_pair(part: &str) -> Option<(usize, usize)> {
    if let Some((start, count)) = part.split_once(',') {
        Some((start.parse().ok()?, count.parse().ok()?))
    } else {
        Some((part.parse().ok()?, 1))
    }
}

fn write_patch_headers(out: &mut String, headers: &[String]) {
    for h in headers {
        out.push_str(h);
        out.push('\n');
    }
}

fn write_hunk_header(
    out: &mut String,
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
) {
    out.push_str(&format!(
        "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
    ));
}

/// Builds a standalone unified patch for a single hunk by index.
pub fn build_hunk_patch(parsed: &ParsedPatch, hunk_index: usize) -> Option<String> {
    let hunk = parsed.hunks.get(hunk_index)?;
    let mut out = String::new();
    write_patch_headers(&mut out, &parsed.headers);
    write_hunk_header(
        &mut out,
        hunk.old_start,
        hunk.old_count,
        hunk.new_start,
        hunk.new_count,
    );
    for line in &hunk.lines {
        match line.kind {
            PatchLineKind::Context => {
                out.push(' ');
                out.push_str(&line.text);
                out.push('\n');
            }
            PatchLineKind::Added => {
                out.push('+');
                out.push_str(&line.text);
                out.push('\n');
            }
            PatchLineKind::Removed => {
                out.push('-');
                out.push_str(&line.text);
                out.push('\n');
            }
            PatchLineKind::NoNewline => {
                out.push_str(&line.text);
                out.push('\n');
            }
        }
    }
    Some(out)
}

/// Zero-allocation check for whether `start_line..=end_line` on `side` selects
/// at least one added or removed line (matching `build_line_selection_patch(...).is_some()`).
pub fn has_line_selection_changes(
    parsed: &ParsedPatch,
    side: PatchSelectionSide,
    start_line: usize,
    end_line: usize,
) -> bool {
    let lo = start_line.min(end_line);
    let hi = start_line.max(end_line);
    parsed.hunks.iter().any(|hunk| {
        hunk.lines.iter().any(|line| match line.kind {
            PatchLineKind::Added => {
                side == PatchSelectionSide::Modified
                    && line.new_line.is_some_and(|l| l >= lo && l <= hi)
            }
            PatchLineKind::Removed => {
                side == PatchSelectionSide::Original
                    && line.old_line.is_some_and(|l| l >= lo && l <= hi)
            }
            PatchLineKind::Context | PatchLineKind::NoNewline => false,
        })
    })
}

/// Builds a valid unified patch containing only the changed lines within
/// `start_line..=end_line` (inclusive, 1-based) on `side`.
pub fn build_line_selection_patch(
    parsed: &ParsedPatch,
    side: PatchSelectionSide,
    start_line: usize,
    end_line: usize,
    mode: PartialPatchMode,
) -> Option<String> {
    let lo = start_line.min(end_line);
    let hi = start_line.max(end_line);
    let mut emitted_hunks = String::new();
    let mut delta_new: isize = 0;

    for hunk in &parsed.hunks {
        let mut out_lines: Vec<(char, &str)> = Vec::new();
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        let mut has_selected_change = false;
        let mut prev_emitted_for_no_newline = false;

        for line in &hunk.lines {
            match line.kind {
                PatchLineKind::Context => {
                    out_lines.push((' ', line.text.as_str()));
                    old_count += 1;
                    new_count += 1;
                    prev_emitted_for_no_newline = true;
                }
                PatchLineKind::Added => {
                    let selected = side == PatchSelectionSide::Modified
                        && line.new_line.is_some_and(|l| l >= lo && l <= hi);
                    if selected {
                        out_lines.push(('+', line.text.as_str()));
                        new_count += 1;
                        has_selected_change = true;
                        prev_emitted_for_no_newline = true;
                    } else {
                        match mode {
                            PartialPatchMode::Forward => {
                                prev_emitted_for_no_newline = false;
                            }
                            PartialPatchMode::Reverse => {
                                out_lines.push((' ', line.text.as_str()));
                                old_count += 1;
                                new_count += 1;
                                prev_emitted_for_no_newline = true;
                            }
                        }
                    }
                }
                PatchLineKind::Removed => {
                    let selected = side == PatchSelectionSide::Original
                        && line.old_line.is_some_and(|l| l >= lo && l <= hi);
                    if selected {
                        out_lines.push(('-', line.text.as_str()));
                        old_count += 1;
                        has_selected_change = true;
                        prev_emitted_for_no_newline = true;
                    } else {
                        match mode {
                            PartialPatchMode::Forward => {
                                out_lines.push((' ', line.text.as_str()));
                                old_count += 1;
                                new_count += 1;
                                prev_emitted_for_no_newline = true;
                            }
                            PartialPatchMode::Reverse => {
                                prev_emitted_for_no_newline = false;
                            }
                        }
                    }
                }
                PatchLineKind::NoNewline => {
                    if prev_emitted_for_no_newline {
                        out_lines.push(('\\', line.text.as_str()));
                    }
                }
            }
        }

        if !has_selected_change {
            continue;
        }

        let adjusted_new_start = if mode == PartialPatchMode::Forward {
            (hunk.old_start as isize + delta_new).max(0) as usize
        } else {
            hunk.new_start
        };
        write_hunk_header(
            &mut emitted_hunks,
            hunk.old_start,
            old_count,
            adjusted_new_start,
            new_count,
        );
        for (prefix, text) in out_lines {
            if prefix == '\\' {
                emitted_hunks.push_str(text);
                emitted_hunks.push('\n');
            } else {
                emitted_hunks.push(prefix);
                emitted_hunks.push_str(text);
                emitted_hunks.push('\n');
            }
        }
        delta_new += new_count as isize - old_count as isize;
    }

    if emitted_hunks.is_empty() {
        return None;
    }

    let mut out = String::new();
    write_patch_headers(&mut out, &parsed.headers);
    out.push_str(&emitted_hunks);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GitCli, RepoContext, RepoContextExt, discard_patch, stage_patch, unstage_patch};
    use std::path::Path;
    use std::process::Command;

    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-hunk-patch-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn init_repo_with_file(content: &str) -> (TempDir, RepoContext) {
        let dir = TempDir::new("repo");
        let run = |args: &[&str]| {
            let status = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-b", "main"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "core.autocrlf", "false"]);
        run(&["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.path().join("demo.txt"), content).unwrap();
        run(&["add", "demo.txt"]);
        run(&["commit", "-m", "initial"]);
        let context = RepoContext::open(dir.path()).unwrap();
        (dir, context)
    }

    fn git_diff_text(dir: &Path, cached: bool) -> String {
        let mut args = vec!["diff"];
        if cached {
            args.push("--cached");
        }
        let out = Command::new("git")
            .args(&args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[test]
    fn stage_unstage_and_discard_individual_hunks() {
        let initial = (1..=20).map(|i| format!("line {i}\n")).collect::<String>();
        let (dir, ctx) = init_repo_with_file(&initial);
        let cli = GitCli::default();

        // Modify line 2 (hunk 0) and line 18 (hunk 1).
        let modified = (1..=20)
            .map(|i| match i {
                2 => "line 2 changed\n".to_owned(),
                18 => "line 18 changed\n".to_owned(),
                _ => format!("line {i}\n"),
            })
            .collect::<String>();
        std::fs::write(dir.path().join("demo.txt"), &modified).unwrap();

        let patch = git_diff_text(dir.path(), false);
        let parsed = parse_single_file_patch(&patch).expect("should parse 2 hunks");
        assert_eq!(parsed.hunks.len(), 2);

        // Stage only hunk 0.
        let hunk0 = build_hunk_patch(&parsed, 0).unwrap();
        stage_patch(&cli, &ctx, hunk0.as_bytes()).unwrap();

        let staged_after = git_diff_text(dir.path(), true);
        let unstaged_after = git_diff_text(dir.path(), false);
        assert!(staged_after.contains("line 2 changed"));
        assert!(!staged_after.contains("line 18 changed"));
        assert!(!unstaged_after.contains("line 2 changed"));
        assert!(unstaged_after.contains("line 18 changed"));

        // Unstage hunk 0.
        let parsed_staged = parse_single_file_patch(&staged_after).unwrap();
        let staged_hunk0 = build_hunk_patch(&parsed_staged, 0).unwrap();
        unstage_patch(&cli, &ctx, staged_hunk0.as_bytes()).unwrap();
        assert!(git_diff_text(dir.path(), true).is_empty());

        // Discard only hunk 1 from worktree.
        let full_unstaged = git_diff_text(dir.path(), false);
        let parsed_full = parse_single_file_patch(&full_unstaged).unwrap();
        let hunk1 = build_hunk_patch(&parsed_full, 1).unwrap();
        discard_patch(&cli, &ctx, hunk1.as_bytes()).unwrap();

        let final_content = std::fs::read_to_string(dir.path().join("demo.txt")).unwrap();
        assert!(final_content.contains("line 2 changed"));
        assert!(!final_content.contains("line 18 changed"));
        assert!(final_content.contains("line 18\n"));
    }

    #[test]
    fn stage_unstage_and_discard_selected_lines_inside_hunk() {
        let initial = "a\nb\nc\nd\n";
        let (dir, ctx) = init_repo_with_file(initial);
        let cli = GitCli::default();

        // Insert 3 new lines after "b": lines 3, 4, 5 in modified file.
        let modified = "a\nb\nadd_1\nadd_2\nadd_3\nc\nd\n";
        std::fs::write(dir.path().join("demo.txt"), modified).unwrap();

        let patch = git_diff_text(dir.path(), false);
        let parsed = parse_single_file_patch(&patch).unwrap();

        // Context-only selection reports false; changed line selection reports true.
        assert!(!has_line_selection_changes(
            &parsed,
            PatchSelectionSide::Modified,
            1,
            2
        ));
        assert!(has_line_selection_changes(
            &parsed,
            PatchSelectionSide::Modified,
            4,
            4
        ));

        // Stage ONLY line 4 ("add_2").
        let line_patch = build_line_selection_patch(
            &parsed,
            PatchSelectionSide::Modified,
            4,
            4,
            PartialPatchMode::Forward,
        )
        .expect("should build line selection patch");
        stage_patch(&cli, &ctx, line_patch.as_bytes()).unwrap();

        let staged = git_diff_text(dir.path(), true);
        let unstaged = git_diff_text(dir.path(), false);
        assert!(staged.contains("+add_2"));
        assert!(!staged.contains("+add_1"));
        assert!(!staged.contains("+add_3"));
        assert!(unstaged.contains("+add_1"));
        assert!(unstaged.contains("+add_3"));

        // Unstage line 3 in index ("add_2" is now line 3 in staged diff).
        let parsed_staged = parse_single_file_patch(&staged).unwrap();
        let unstage_line = build_line_selection_patch(
            &parsed_staged,
            PatchSelectionSide::Modified,
            3,
            3,
            PartialPatchMode::Reverse,
        )
        .unwrap();
        unstage_patch(&cli, &ctx, unstage_line.as_bytes()).unwrap();
        assert!(git_diff_text(dir.path(), true).is_empty());

        // Discard ONLY line 4 ("add_2") from worktree.
        let patch_again = git_diff_text(dir.path(), false);
        let parsed_again = parse_single_file_patch(&patch_again).unwrap();
        let discard_line = build_line_selection_patch(
            &parsed_again,
            PatchSelectionSide::Modified,
            4,
            4,
            PartialPatchMode::Reverse,
        )
        .unwrap();
        discard_patch(&cli, &ctx, discard_line.as_bytes()).unwrap();

        let content = std::fs::read_to_string(dir.path().join("demo.txt")).unwrap();
        assert_eq!(content, "a\nb\nadd_1\nadd_3\nc\nd\n");
    }

    #[test]
    fn stage_unstage_and_discard_crlf_hunks_and_selected_lines() {
        let initial = "a\r\nb\r\nc\r\nd\r\n";
        let (dir, ctx) = init_repo_with_file(initial);
        let cli = GitCli::default();

        let modified = "a\r\nb\r\nadd_1\r\nadd_2\r\nadd_3\r\nc\r\nd\r\n";
        std::fs::write(dir.path().join("demo.txt"), modified).unwrap();

        let patch = git_diff_text(dir.path(), false);
        let parsed = parse_single_file_patch(&patch).expect("parse CRLF patch");

        // Stage ONLY line 4 ("add_2\r") onto the CRLF index.
        let line_patch = build_line_selection_patch(
            &parsed,
            PatchSelectionSide::Modified,
            4,
            4,
            PartialPatchMode::Forward,
        )
        .expect("build CRLF line patch");
        stage_patch(&cli, &ctx, line_patch.as_bytes()).expect("git apply CRLF line patch");

        let staged = git_diff_text(dir.path(), true);
        assert!(staged.contains("+add_2\r\n"));
        assert!(!staged.contains("+add_1"));
        assert!(!staged.contains("+add_3"));

        // Unstage the CRLF hunk cleanly.
        let parsed_staged = parse_single_file_patch(&staged).unwrap();
        let hunk_patch = build_hunk_patch(&parsed_staged, 0).unwrap();
        unstage_patch(&cli, &ctx, hunk_patch.as_bytes()).expect("git apply reverse CRLF hunk");
        assert!(git_diff_text(dir.path(), true).is_empty());

        // Discard ONLY line 4 ("add_2\r") from the CRLF worktree.
        let full_patch = git_diff_text(dir.path(), false);
        let parsed_full = parse_single_file_patch(&full_patch).unwrap();
        let discard_line = build_line_selection_patch(
            &parsed_full,
            PatchSelectionSide::Modified,
            4,
            4,
            PartialPatchMode::Reverse,
        )
        .unwrap();
        discard_patch(&cli, &ctx, discard_line.as_bytes()).expect("git apply reverse CRLF line");

        let content = std::fs::read_to_string(dir.path().join("demo.txt")).unwrap();
        assert_eq!(content, "a\r\nb\r\nadd_1\r\nadd_3\r\nc\r\nd\r\n");
    }
}
