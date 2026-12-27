use std::path::Path;
use std::process::Command;

pub(crate) const DESKTOP_PLUGIN_FEATURES: &[&str] = &[
    "plugin-pet",
    "plugin-activity",
    "plugin-terminal",
    "plugin-log-panel",
    "plugin-git-cli",
    "plugin-remote",
    "plugin-github",
    "plugin-gitlab",
    "plugin-review",
];

pub(crate) const WEB_PLUGIN_FEATURES: &[&str] = &[
    "plugin-pet",
    "plugin-activity",
    "plugin-terminal",
    "plugin-log-panel",
    "plugin-review",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginMatrixOptions {
    pub desktop: bool,
    pub web: bool,
    pub with_tests: bool,
    pub offline: bool,
    pub show_help: bool,
}

impl Default for PluginMatrixOptions {
    fn default() -> Self {
        Self {
            desktop: true,
            web: true,
            with_tests: false,
            offline: false,
            show_help: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatrixStep {
    pub label: String,
    pub cargo_args: Vec<String>,
}

pub(crate) fn parse_plugin_matrix_args(args: &[String]) -> Result<PluginMatrixOptions, String> {
    let mut opts = PluginMatrixOptions::default();
    let mut desktop_only = false;
    let mut web_only = false;

    for arg in args {
        match arg.as_str() {
            "--desktop-only" => desktop_only = true,
            "--web-only" => web_only = true,
            "--with-tests" => opts.with_tests = true,
            "--offline" => opts.offline = true,
            "-h" | "--help" => opts.show_help = true,
            other => {
                return Err(format!(
                    "unknown option for `cargo xtask plugin-matrix`: {other}"
                ));
            }
        }
    }

    if desktop_only && web_only {
        return Err("cannot pass both --desktop-only and --web-only".to_owned());
    }
    if desktop_only {
        opts.web = false;
    } else if web_only {
        opts.desktop = false;
    }

    Ok(opts)
}

pub(crate) fn build_plugin_matrix_steps(opts: &PluginMatrixOptions) -> Vec<MatrixStep> {
    let mut steps = Vec::new();
    let mut push_target = |pkg: &str, features: &[&str], target: Option<&str>| {
        let mut base = vec!["check".to_owned(), "-p".to_owned(), pkg.to_owned()];
        if let Some(target_triple) = target {
            base.extend(["--target".to_owned(), target_triple.to_owned()]);
        }
        base.push("--no-default-features".to_owned());
        if target.is_none() {
            base.push("--all-targets".to_owned());
        }
        if opts.offline {
            base.push("--offline".to_owned());
        }
        steps.push(MatrixStep {
            label: format!("{pkg} --no-default-features"),
            cargo_args: base,
        });

        if opts.with_tests && target.is_none() {
            let mut test_args = vec![
                "test".to_owned(),
                "-p".to_owned(),
                pkg.to_owned(),
                "--no-default-features".to_owned(),
            ];
            if opts.offline {
                test_args.push("--offline".to_owned());
            }
            test_args.extend(["--".to_owned(), "--test-threads=1".to_owned()]);
            steps.push(MatrixStep {
                label: format!("{pkg} --no-default-features (tests)"),
                cargo_args: test_args,
            });
        }

        for feat in features {
            let mut feat_args = vec!["check".to_owned(), "-p".to_owned(), pkg.to_owned()];
            if let Some(target_triple) = target {
                feat_args.extend(["--target".to_owned(), target_triple.to_owned()]);
            }
            feat_args.extend([
                "--no-default-features".to_owned(),
                "--features".to_owned(),
                (*feat).to_owned(),
            ]);
            if opts.offline {
                feat_args.push("--offline".to_owned());
            }
            steps.push(MatrixStep {
                label: format!("{pkg} --no-default-features --features {feat}"),
                cargo_args: feat_args,
            });
        }
    };

    if opts.desktop {
        push_target("githunk", DESKTOP_PLUGIN_FEATURES, None);
    }
    if opts.web {
        push_target(
            "githunk-web",
            WEB_PLUGIN_FEATURES,
            Some("wasm32-unknown-unknown"),
        );
    }
    steps
}

pub(crate) fn run_plugin_matrix(root: &Path, args: &[String]) -> Result<(), String> {
    let opts = parse_plugin_matrix_args(args)?;
    if opts.show_help {
        super::print_usage();
        return Ok(());
    }

    let steps = build_plugin_matrix_steps(&opts);
    let total = steps.len();
    for (idx, step) in steps.iter().enumerate() {
        eprintln!("[plugin-matrix] ({}/{total}) {}", idx + 1, step.label);
        let status = Command::new("cargo")
            .current_dir(root)
            .args(&step.cargo_args)
            .status()
            .map_err(|e| format!("failed to run cargo for {}: {e}", step.label))?;
        if !status.success() {
            return Err(format!("plugin matrix step failed: {}", step.label));
        }
    }
    eprintln!("[plugin-matrix] All {total} checks passed.");
    Ok(())
}
