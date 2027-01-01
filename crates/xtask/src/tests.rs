use super::web::{parse_installed_version, parse_wasm_bindgen_version_from_lock};
use super::*;

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn parses_wasm_bindgen_version_from_cargo_lock() {
    let sample = r#"
[[package]]
name = "serde"
version = "1.0.230"

[[package]]
name = "wasm-bindgen"
version = "0.2.130"
source = "registry+example"

[[package]]
name = "wasm-bindgen-futures"
version = "0.4.80"
"#;
    assert_eq!(
        parse_wasm_bindgen_version_from_lock(sample).as_deref(),
        Some("0.2.130")
    );
    assert_eq!(
        parse_wasm_bindgen_version_from_lock("[[package]]\nname = \"other\"\nversion = \"1\""),
        None
    );
}

#[test]
fn parses_installed_wasm_bindgen_version() {
    assert_eq!(
        parse_installed_version("wasm-bindgen 0.2.130\n").as_deref(),
        Some("0.2.130")
    );
    assert_eq!(parse_installed_version("unexpected output"), None);
}

#[test]
fn desktop_plugin_selection_generates_expected_cargo_feature_args() {
    assert!(
        DesktopPluginSelection::all()
            .cargo_feature_args()
            .is_empty()
    );
    assert_eq!(
        DesktopPluginSelection::none().cargo_feature_args(),
        args(&["--no-default-features"])
    );
    let only_remote = DesktopPluginSelection::parse_list("remote").unwrap();
    assert_eq!(
        only_remote.cargo_feature_args(),
        args(&["--no-default-features", "--features", "plugin-remote"])
    );
    let github_gitlab = DesktopPluginSelection::parse_list("github, gitlab").unwrap();
    assert_eq!(
        github_gitlab.cargo_feature_args(),
        args(&[
            "--no-default-features",
            "--features",
            "plugin-github,plugin-gitlab"
        ])
    );
    assert!(DesktopPluginSelection::parse_list("remote,unknown").is_err());
}

#[test]
fn parse_desktop_args_supports_plugin_toggles_and_app_arg_passthrough() {
    let opts = parse_desktop_args(&args(&[
        "--no-gitlab",
        "--release",
        "--",
        "/tmp/repo",
        "--flag",
    ]))
    .unwrap();
    assert_eq!(
        opts.plugins,
        DesktopPluginSelection {
            gitlab: false,
            ..DesktopPluginSelection::all()
        }
    );
    assert_eq!(
        opts.plugins.cargo_feature_args(),
        args(&[
            "--no-default-features",
            "--features",
            "plugin-pet,plugin-activity,plugin-terminal,plugin-log-panel,plugin-git-cli,plugin-remote,plugin-github,plugin-review"
        ])
    );
    assert!(opts.release);
    assert_eq!(opts.app_args, args(&["/tmp/repo", "--flag"]));

    let from_none = parse_desktop_args(&args(&["--no-plugins", "--with-github"])).unwrap();
    assert_eq!(
        from_none.plugins,
        DesktopPluginSelection {
            github: true,
            ..DesktopPluginSelection::none()
        }
    );
    assert_eq!(from_none.plugins.summary(), "github");
}

#[test]
fn parse_desktop_bundle_args_supports_plugins_and_packaging_flags() {
    let opts = parse_desktop_bundle_args(&args(&[
        "--plugins=remote,gitlab",
        "--debug",
        "--target",
        "aarch64-apple-darwin",
        "--out",
        "target/custom",
        "--package",
        "--package-out",
        "dist/custom",
        "--name",
        "GitHunk-custom",
    ]))
    .unwrap();
    assert_eq!(
        opts.plugins,
        DesktopPluginSelection {
            remote: true,
            gitlab: true,
            ..DesktopPluginSelection::none()
        }
    );
    assert!(opts.debug);
    assert_eq!(opts.target.as_deref(), Some("aarch64-apple-darwin"));
    assert_eq!(opts.out_dir, Some(PathBuf::from("target/custom")));
    assert!(opts.package);
    assert_eq!(opts.package_out, Some(PathBuf::from("dist/custom")));
    assert_eq!(opts.package_name.as_deref(), Some("GitHunk-custom"));
}

#[test]
fn plugin_matrix_builds_expected_desktop_and_web_steps() {
    let default_opts = plugin_matrix::parse_plugin_matrix_args(&[]).unwrap();
    let steps = plugin_matrix::build_plugin_matrix_steps(&default_opts);
    // 1 no-default-features + 9 desktop features + 1 no-default-features + 5 web features = 16
    assert_eq!(steps.len(), 16);
    assert_eq!(steps[0].label, "githunk --no-default-features");
    assert!(
        steps
            .iter()
            .any(|s| s.label == "githunk --no-default-features --features plugin-review")
    );
    assert!(
        steps
            .iter()
            .any(|s| s.label == "githunk-web --no-default-features --features plugin-pet")
    );
    for step in &steps {
        let is_web = step.label.starts_with("githunk-web ");
        let has_wasm_target = step
            .cargo_args
            .windows(2)
            .any(|w| w[0] == "--target" && w[1] == "wasm32-unknown-unknown");
        assert_eq!(
            has_wasm_target, is_web,
            "unexpected wasm target flag for step {}: {:?}",
            step.label, step.cargo_args
        );
        if is_web {
            assert!(
                !step.cargo_args.iter().any(|a| a == "--all-targets"),
                "wasm step must not pass --all-targets: {:?}",
                step.cargo_args
            );
        }
    }

    let desktop_tests =
        plugin_matrix::parse_plugin_matrix_args(&args(&["--desktop-only", "--with-tests"]))
            .unwrap();
    let dt_steps = plugin_matrix::build_plugin_matrix_steps(&desktop_tests);
    assert_eq!(dt_steps.len(), 11);
    assert_eq!(dt_steps[1].label, "githunk --no-default-features (tests)");

    assert!(
        plugin_matrix::parse_plugin_matrix_args(&args(&["--desktop-only", "--web-only"])).is_err()
    );
}

#[test]
fn dep_audit_passes_clean_graph_and_catches_all_fifteen_boundary_rules() {
    use dep_audit::{
        DepKind, PackageDep, WorkspacePackage, audit_workspace_packages,
        parse_cargo_metadata_packages,
    };

    let dep = |name: &str, kind: DepKind, target: Option<&str>| PackageDep {
        name: name.to_owned(),
        kind,
        target: target.map(str::to_owned),
    };

    let clean = vec![
        WorkspacePackage {
            name: "githunk".to_owned(),
            dependencies: vec![
                dep("githunk-workbench", DepKind::Normal, None),
                dep("githunk-local-backend", DepKind::Normal, None),
                dep("githunk-plugin-terminal-pty", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-web".to_owned(),
            dependencies: vec![
                dep("githunk-workbench", DepKind::Normal, None),
                dep("githunk-demo-backend", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-workbench".to_owned(),
            dependencies: vec![
                dep("githunk-shell-services", DepKind::Normal, None),
                dep("githunk-demo-backend", DepKind::Dev, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-plugin-review-remote".to_owned(),
            dependencies: vec![
                dep("githunk-remote-client", DepKind::Normal, None),
                dep("githunk-remote-proto", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-diff".to_owned(),
            dependencies: vec![
                dep("githunk-util", DepKind::Normal, None),
                dep(
                    "githunk-executor",
                    DepKind::Normal,
                    Some("cfg(not(target_family = \"wasm\"))"),
                ),
            ],
        },
    ];
    assert!(
        audit_workspace_packages(&clean).is_empty(),
        "clean architecture graph should have zero violations"
    );

    let broken = vec![
        WorkspacePackage {
            name: "githunk".to_owned(),
            dependencies: vec![
                dep("githunk-diff", DepKind::Dev, None),
                dep("alacritty_terminal", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-git-core".to_owned(),
            dependencies: vec![dep("githunk-backend", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-backend".to_owned(),
            dependencies: vec![
                dep("githunk-platform", DepKind::Normal, None),
                dep("githunk-demo-backend", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-plugin-review-ledger".to_owned(),
            dependencies: vec![dep("githunk-backend", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-plugin-api".to_owned(),
            dependencies: vec![dep("githunk-shell-services", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-ui".to_owned(),
            dependencies: vec![
                dep("githunk-shell-services", DepKind::Normal, None),
                dep("githunk-git-core", DepKind::Dev, None),
                dep("githunk-workbench", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-motion".to_owned(),
            dependencies: vec![dep("githunk-util", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-diff".to_owned(),
            dependencies: vec![dep("githunk-core", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-commit-graph".to_owned(),
            dependencies: vec![dep("githunk-ui", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-plugin-forge-ui".to_owned(),
            dependencies: vec![
                dep("githunk-plugin-review-api", DepKind::Normal, None),
                dep("githunk-demo-backend", DepKind::Normal, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-plugin-review-api".to_owned(),
            dependencies: vec![dep("gpui-kit", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-updater".to_owned(),
            dependencies: vec![dep("gpui-kit", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-workbench".to_owned(),
            dependencies: vec![
                dep("tree-sitter", DepKind::Normal, None),
                dep("githunk-plugin-activity", DepKind::Dev, None),
            ],
        },
        WorkspacePackage {
            name: "githunk-plugin-terminal-pty".to_owned(),
            dependencies: vec![dep("gpui-kit", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-web".to_owned(),
            dependencies: vec![dep("githunk-helper", DepKind::Normal, None)],
        },
        WorkspacePackage {
            name: "githunk-helper".to_owned(),
            dependencies: vec![dep("githunk-local-backend", DepKind::Normal, None)],
        },
    ];
    let rules: Vec<&str> = audit_workspace_packages(&broken)
        .into_iter()
        .map(|v| v.rule)
        .collect();
    for expected in [
        "R1-desktop-isolation",
        "R2-git-core-purity",
        "R3-backend-purity",
        "R4-review-ledger-purity",
        "R5-plugin-api-isolation",
        "R6-shell-services-scope",
        "R7-demo-backend-scope",
        "R8-cross-plugin-family",
        "R9-web-wasm-purity",
        "R10-review-api-headless",
        "R11-updater-headless",
        "R12-ui-git-core-purity",
        "R13-workbench-tree-sitter-isolation",
        "R14-terminal-pty-headless",
        "R15-workbench-no-plugin-deps",
        "R18-standalone-ui-purity",
        "R19-ui-isolation",
    ] {
        assert!(
            rules.contains(&expected),
            "expected violation {expected}, got: {rules:?}"
        );
    }

    let sample_json = r#"{
        "packages": [
            {
                "name": "githunk-web",
                "dependencies": [
                    {"name": "githunk-demo-backend", "kind": null, "target": null},
                    {"name": "githunk-plugin-api", "kind": "dev", "target": "cfg(not(target_family = \"wasm\"))"}
                ]
            }
        ]
    }"#;
    let parsed = parse_cargo_metadata_packages(sample_json).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].name, "githunk-web");
    assert_eq!(parsed[0].dependencies.len(), 2);
    assert_eq!(parsed[0].dependencies[0].kind, DepKind::Normal);
    assert_eq!(parsed[0].dependencies[1].kind, DepKind::Dev);
    assert_eq!(
        parsed[0].dependencies[1].target.as_deref(),
        Some("cfg(not(target_family = \"wasm\"))")
    );
}
