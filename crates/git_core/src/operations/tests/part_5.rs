use super::*;

#[test]
fn merge_branch_always_creates_merge_commit_without_fast_forward() {
    let repo = TestRepo::new(true);
    let cli = GitCli::default();
    let ctx = context(&repo);
    let base_branch = String::from_utf8_lossy(
        &cli.output(&repo.0, &["rev-parse", "--abbrev-ref", "HEAD"], None)
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    let base_oid = head(&repo, &cli);

    cli.run(&repo.0, &["checkout", "-b", "feature/no-ff"])
        .unwrap();
    std::fs::write(repo.0.join("feature.txt"), "hello\n").unwrap();
    cli.run(&repo.0, &["add", "feature.txt"]).unwrap();
    cli.run(&repo.0, &["commit", "-m", "feat: add feature"])
        .unwrap();
    let feature_oid = head(&repo, &cli);

    cli.run(&repo.0, &["checkout", &base_branch]).unwrap();
    assert_eq!(head(&repo, &cli), base_oid);

    merge_branch(&cli, &ctx, "feature/no-ff").unwrap();

    let merged_oid = head(&repo, &cli);
    assert_ne!(merged_oid, base_oid);
    assert_ne!(
        merged_oid, feature_oid,
        "merge_branch must create a merge commit instead of fast-forwarding"
    );
    let parents_out = cli
        .output(&repo.0, &["rev-list", "--parents", "-n", "1", "HEAD"], None)
        .unwrap();
    let parents: Vec<String> = String::from_utf8_lossy(&parents_out.stdout)
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect();
    assert_eq!(parents, vec![base_oid, feature_oid]);
}

#[cfg(unix)]
struct TempDirGuard(PathBuf);

#[cfg(unix)]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn setup_parent_with_submodules(
    cli: &GitCli,
    root: &Path,
    count: usize,
    upload_pack_for_idx: impl Fn(usize) -> PathBuf,
) -> (PathBuf, Vec<(String, String)>) {
    let parent = root.join("parent");
    std::fs::create_dir_all(&parent).unwrap();
    cli.run(&parent, &["init", "-q", "-b", "main"]).unwrap();
    cli.run(&parent, &["config", "user.name", "GitHunk Test"])
        .unwrap();
    cli.run(&parent, &["config", "user.email", "test@example.com"])
        .unwrap();
    cli.run(&parent, &["config", "commit.gpgsign", "false"])
        .unwrap();
    std::fs::write(parent.join("README.md"), "parent\n").unwrap();
    cli.run(&parent, &["add", "README.md"]).unwrap();
    cli.run(&parent, &["commit", "-qm", "parent init"]).unwrap();

    let mut sub_seeds = Vec::new();
    for idx in 0..count {
        let seed = root.join(format!("sub-seed-{idx}"));
        let bare = root.join(format!("sub-{idx}.git"));
        std::fs::create_dir_all(&seed).unwrap();
        cli.run(&seed, &["init", "-q", "-b", "main"]).unwrap();
        cli.run(&seed, &["config", "user.name", "GitHunk Test"])
            .unwrap();
        cli.run(&seed, &["config", "user.email", "test@example.com"])
            .unwrap();
        cli.run(&seed, &["config", "commit.gpgsign", "false"])
            .unwrap();
        std::fs::write(seed.join("lib.txt"), format!("v1-{idx}\n")).unwrap();
        cli.run(&seed, &["add", "lib.txt"]).unwrap();
        cli.run(&seed, &["commit", "-qm", "sub v1"]).unwrap();
        cli.run(
            root,
            &[
                "clone",
                "--bare",
                "-q",
                seed.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        )
        .unwrap();
        cli.run(&seed, &["remote", "add", "origin", bare.to_str().unwrap()])
            .unwrap();

        let rel_path = format!("vendor/sub-{idx}");
        cli.run(
            &parent,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                "-q",
                bare.to_str().unwrap(),
                &rel_path,
            ],
        )
        .unwrap();
        let wrapper = upload_pack_for_idx(idx);
        cli.run(
            &parent.join(&rel_path),
            &[
                "config",
                "remote.origin.uploadpack",
                wrapper.to_str().unwrap(),
            ],
        )
        .unwrap();
        sub_seeds.push((seed, rel_path));
    }
    cli.run(&parent, &["commit", "-qm", "add submodules"])
        .unwrap();

    let mut expected_v2 = Vec::new();
    for (idx, (seed, rel_path)) in sub_seeds.iter().enumerate() {
        std::fs::write(seed.join("lib.txt"), format!("v2-{idx}\n")).unwrap();
        cli.run(seed, &["add", "lib.txt"]).unwrap();
        cli.run(seed, &["commit", "-qm", "sub v2"]).unwrap();
        cli.run(seed, &["push", "-q", "origin", "main"]).unwrap();
        let oid = String::from_utf8(
            cli.output(seed, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        expected_v2.push((rel_path.clone(), oid));
    }

    (parent, expected_v2)
}

#[cfg(unix)]
#[test]
fn fetch_all_background_fetches_multiple_submodules_in_parallel() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempDirGuard(std::env::temp_dir().join(format!(
        "githunk-parallel-sub-fetch-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir_all(&root.0).unwrap();

    let active_dir = root.0.join("active");
    let max_file = root.0.join("max_concurrent");
    let lock_dir = root.0.join("counter.lock");
    std::fs::create_dir_all(&active_dir).unwrap();
    std::fs::write(&max_file, "0\n").unwrap();

    // Wrapper that records actual observed peak concurrency via an atomic
    // lock directory instead of asserting against a fragile wall-clock bound.
    let delayed_upload_pack = root.0.join("delayed-upload-pack.sh");
    let script = format!(
        r#"#!/bin/sh
MARKER="{active}/$$"
touch "$MARKER"
while ! mkdir "{lock}" 2>/dev/null; do sleep 0.01; done
CUR=$(ls -1 "{active}" | wc -l | tr -d ' ')
PREV=$(cat "{max}")
if [ "$CUR" -gt "$PREV" ]; then
    echo "$CUR" > "{max}"
fi
rmdir "{lock}"
sleep 0.3
rm -f "$MARKER"
exec git-upload-pack "$@"
"#,
        active = active_dir.display(),
        lock = lock_dir.display(),
        max = max_file.display(),
    );
    std::fs::write(&delayed_upload_pack, script).unwrap();
    std::fs::set_permissions(&delayed_upload_pack, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (parent, expected_v2) =
        setup_parent_with_submodules(&cli, &root.0, 3, |_| delayed_upload_pack.clone());

    let parent_ctx = RepoContext::open(&parent).unwrap();
    fetch_all_background_with_timeout(&cli, &parent_ctx, Duration::from_secs(10), None).unwrap();

    for (rel_path, expected_oid) in expected_v2 {
        let fetched_oid = String::from_utf8(
            cli.output(
                &parent.join(&rel_path),
                &["rev-parse", "refs/remotes/origin/main"],
                None,
            )
            .unwrap()
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        assert_eq!(
            fetched_oid, expected_oid,
            "submodule {rel_path} should have fetched v2"
        );
    }

    let max_concurrent: usize = std::fs::read_to_string(&max_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        max_concurrent >= 2,
        "expected concurrent submodule background fetches (peak >= 2), observed peak={max_concurrent}"
    );
}

#[cfg(unix)]
#[test]
fn fetch_all_fetches_multiple_submodules_in_parallel_without_straggler_blocking() {
    use std::os::unix::fs::PermissionsExt;

    let cli = GitCli::default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = TempDirGuard(std::env::temp_dir().join(format!(
        "githunk-parallel-fg-sub-fetch-{}-{nonce}",
        std::process::id()
    )));
    std::fs::create_dir_all(&root.0).unwrap();

    let sub0_done = root.0.join("sub0.done");
    let sub3_started_before_sub0_done = root.0.join("sub3.before_sub0_done");

    let slow_sub0 = root.0.join("slow-sub0.sh");
    std::fs::write(
        &slow_sub0,
        format!(
            r#"#!/bin/sh
i=0
while [ ! -f "{gate}" ] && [ "$i" -lt 250 ]; do
    sleep 0.02
    i=$((i + 1))
done
touch "{done}"
exec git-upload-pack "$@"
"#,
            gate = sub3_started_before_sub0_done.display(),
            done = sub0_done.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&slow_sub0, std::fs::Permissions::from_mode(0o755)).unwrap();

    let fast_sub = root.0.join("fast-sub.sh");
    std::fs::write(&fast_sub, "#!/bin/sh\nexec git-upload-pack \"$@\"\n").unwrap();
    std::fs::set_permissions(&fast_sub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let sub3_probe = root.0.join("sub3-probe.sh");
    std::fs::write(
        &sub3_probe,
        format!(
            "#!/bin/sh\nif [ ! -f \"{}\" ]; then\n  touch \"{}\"\nfi\nexec git-upload-pack \"$@\"\n",
            sub0_done.display(),
            sub3_started_before_sub0_done.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&sub3_probe, std::fs::Permissions::from_mode(0o755)).unwrap();

    // 4 submodules: sub-0 is a slow straggler; sub-1 & sub-2 finish quickly so a
    // freed worker slot must immediately pick up sub-3 before sub-0 completes.
    let (parent, expected_v2) = setup_parent_with_submodules(&cli, &root.0, 4, |idx| match idx {
        0 => slow_sub0.clone(),
        3 => sub3_probe.clone(),
        _ => fast_sub.clone(),
    });

    let parent_ctx = RepoContext::open(&parent).unwrap();
    fetch_all(&cli, &parent_ctx).unwrap();

    for (rel_path, expected_oid) in expected_v2 {
        let fetched_oid = String::from_utf8(
            cli.output(
                &parent.join(&rel_path),
                &["rev-parse", "refs/remotes/origin/main"],
                None,
            )
            .unwrap()
            .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        assert_eq!(
            fetched_oid, expected_oid,
            "submodule {rel_path} should have fetched v2"
        );
    }

    assert!(
        sub3_started_before_sub0_done.exists(),
        "expected sub-3 to start on a freed worker slot before slow sub-0 finished"
    );
}
