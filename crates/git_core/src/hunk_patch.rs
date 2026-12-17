pub use githunk_git_types::hunk_patch::*;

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
