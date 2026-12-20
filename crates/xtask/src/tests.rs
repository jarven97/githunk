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
            remote: true,
            github: true,
            gitlab: false,
        }
    );
    assert!(opts.release);
    assert_eq!(opts.app_args, args(&["/tmp/repo", "--flag"]));

    let from_none = parse_desktop_args(&args(&["--no-plugins", "--with-github"])).unwrap();
    assert_eq!(
        from_none.plugins,
        DesktopPluginSelection {
            remote: false,
            github: true,
            gitlab: false,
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
            github: false,
            gitlab: true,
        }
    );
    assert!(opts.debug);
    assert_eq!(opts.target.as_deref(), Some("aarch64-apple-darwin"));
    assert_eq!(opts.out_dir, Some(PathBuf::from("target/custom")));
    assert!(opts.package);
    assert_eq!(opts.package_out, Some(PathBuf::from("dist/custom")));
    assert_eq!(opts.package_name.as_deref(), Some("GitHunk-custom"));
}
