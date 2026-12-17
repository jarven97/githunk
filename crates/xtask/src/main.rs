use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/xtask must live inside workspace root")
        .to_path_buf()
}

fn print_usage() {
    eprintln!(
        "Usage:
  cargo web [options]         Build githunk-web wasm and start githunk-server web
  cargo web-build [options]   Build githunk-web wasm into apps/web/pkg
  cargo web-bundle [options]  Package GitHunk-<version>-web.tar.gz into dist/

Options (cargo web):
  --root <path>              Allowed repository root (optional on loopback; required on non-loopback)
  --listen <addr>            Listen address (default: 127.0.0.1:4173)
  --read-only                Run githunk-server in read-only mode
  --auth-token <tok>         Use an explicit connection token
  --auth-token-file <path>   Read connection token from a file
  --without-connection-token Disable token auth (loopback only)
  --trust-repo-hooks         Allow repo-configured git hooks and fsmonitor
  --release                  Build githunk-web and githunk-server in release mode
  --skip-build               Start githunk-server without rebuilding wasm

Options (cargo web-bundle):
  --out <dir>          Output directory (default: dist)
  --profile <p>        Build profile: release or dev (default: release)"
    );
}

fn parse_wasm_bindgen_version_from_lock(lock_contents: &str) -> Option<String> {
    let mut in_wasm_bindgen = false;
    for line in lock_contents.lines() {
        let trimmed = line.trim();
        if trimmed == "[[package]]" {
            in_wasm_bindgen = false;
            continue;
        }
        if trimmed == r#"name = "wasm-bindgen""# {
            in_wasm_bindgen = true;
            continue;
        }
        if in_wasm_bindgen && let Some(rest) = trimmed.strip_prefix("version = ") {
            let version = rest.trim_matches('"');
            if !version.is_empty() {
                return Some(version.to_owned());
            }
        }
    }
    None
}

fn locked_wasm_bindgen_version(root: &Path) -> Result<String, String> {
    let lock_path = root.join("Cargo.lock");
    let contents = fs::read_to_string(&lock_path)
        .map_err(|e| format!("failed to read {}: {e}", lock_path.display()))?;
    parse_wasm_bindgen_version_from_lock(&contents)
        .ok_or_else(|| "wasm-bindgen version not found in Cargo.lock".to_owned())
}

fn parse_installed_version(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    trimmed
        .strip_prefix("wasm-bindgen ")
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn installed_wasm_bindgen_version() -> Option<String> {
    let output = Command::new("wasm-bindgen")
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_installed_version(&stdout)
}

fn ensure_wasm_bindgen(root: &Path) -> Result<(), String> {
    let required = locked_wasm_bindgen_version(root)?;
    let installed = installed_wasm_bindgen_version();
    if installed.as_deref() == Some(required.as_str()) {
        return Ok(());
    }

    match installed {
        Some(found) => eprintln!(
            "wasm-bindgen-cli version mismatch (found {found}, Cargo.lock requires {required}); installing {required}..."
        ),
        None => eprintln!(
            "wasm-bindgen-cli not found; installing version {required} from Cargo.lock..."
        ),
    }

    let status = Command::new("cargo")
        .args([
            "install",
            "wasm-bindgen-cli",
            "--version",
            &required,
            "--locked",
        ])
        .status()
        .map_err(|e| format!("failed to execute cargo install wasm-bindgen-cli: {e}"))?;
    if !status.success() {
        return Err(format!(
            "failed to install wasm-bindgen-cli@{required}; install it manually with:\n  \
             cargo install wasm-bindgen-cli --version {required} --locked"
        ));
    }
    Ok(())
}

fn run_web_build(root: &Path, release: bool) -> Result<(), String> {
    ensure_wasm_bindgen(root)?;

    let mut build = Command::new("cargo");
    build.current_dir(root).args([
        "build",
        "--locked",
        "--target",
        "wasm32-unknown-unknown",
        "-p",
        "githunk-web",
    ]);
    if release {
        build.arg("--release");
    }
    if !build.status().map_err(|e| e.to_string())?.success() {
        return Err("cargo build for githunk-web (wasm32-unknown-unknown) failed".to_owned());
    }

    let profile = if release { "release" } else { "debug" };
    let wasm_path = root
        .join("target")
        .join("wasm32-unknown-unknown")
        .join(profile)
        .join("githunk_web.wasm");
    let out_dir = root.join("apps").join("web").join("pkg");

    let status = Command::new("wasm-bindgen")
        .current_dir(root)
        .args(["--target", "web", "--out-dir"])
        .arg(&out_dir)
        .arg(&wasm_path)
        .status()
        .map_err(|e| format!("failed to execute wasm-bindgen: {e}"))?;
    if !status.success() {
        return Err("wasm-bindgen failed".to_owned());
    }
    Ok(())
}

fn run_web(root: &Path, args: &[String]) -> Result<(), String> {
    let mut repo_root: Option<PathBuf> = None;
    let mut listen = "127.0.0.1:4173".to_owned();
    let mut read_only = false;
    let mut auth_token: Option<String> = None;
    let mut auth_token_file: Option<PathBuf> = None;
    let mut without_connection_token = false;
    let mut trust_repo_hooks = false;
    let mut release = false;
    let mut skip_build = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                repo_root = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "missing value for --root".to_owned())?,
                ));
            }
            "--listen" => {
                i += 1;
                listen = args
                    .get(i)
                    .ok_or_else(|| "missing value for --listen".to_owned())?
                    .clone();
            }
            "--read-only" => read_only = true,
            "--auth-token" => {
                i += 1;
                auth_token = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --auth-token".to_owned())?
                        .clone(),
                );
            }
            "--auth-token-file" => {
                i += 1;
                auth_token_file =
                    Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        "missing value for --auth-token-file".to_owned()
                    })?));
            }
            "--without-connection-token" => without_connection_token = true,
            "--trust-repo-hooks" => trust_repo_hooks = true,
            "--release" => release = true,
            "--skip-build" => skip_build = true,
            "-h" | "--help" => {
                print_usage();
                return Ok(());
            }
            other => return Err(format!("unknown option for `cargo web`: {other}")),
        }
        i += 1;
    }

    if !skip_build {
        run_web_build(root, release)?;
    }

    let mut server = Command::new("cargo");
    server.current_dir(root).args([
        "run",
        "--locked",
        "-p",
        "githunk-server",
        "--features",
        "embedded-web",
    ]);
    if release {
        server.arg("--release");
    }
    server.args(["--", "web", "--listen", &listen]);
    if let Some(repo_root) = &repo_root {
        server.arg("--root").arg(repo_root);
    }
    if read_only {
        server.arg("--read-only");
    }
    if let Some(tok) = auth_token {
        server.args(["--auth-token", &tok]);
    }
    if let Some(path) = auth_token_file {
        server.arg("--auth-token-file").arg(path);
    }
    if without_connection_token {
        server.arg("--without-connection-token");
    }
    if trust_repo_hooks {
        server.arg("--trust-repo-hooks");
    }

    let status = server
        .status()
        .map_err(|e| format!("failed to launch githunk-server: {e}"))?;
    if !status.success() {
        return Err("githunk-server exited with non-zero status".to_owned());
    }
    Ok(())
}

fn run_web_bundle(root: &Path, args: &[String]) -> Result<(), String> {
    let status = Command::new("bash")
        .current_dir(root)
        .arg(root.join("scripts").join("bundle-web.sh"))
        .args(args)
        .status()
        .map_err(|e| format!("failed to execute scripts/bundle-web.sh: {e}"))?;
    if !status.success() {
        return Err("scripts/bundle-web.sh failed".to_owned());
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::FAILURE;
    };
    let root = workspace_root();
    let rest = &args[1..];

    let result = match cmd {
        "web" => run_web(&root, rest),
        "web-build" => (|| -> Result<(), String> {
            let mut release = false;
            for arg in rest {
                match arg.as_str() {
                    "--release" => release = true,
                    "-h" | "--help" => {
                        print_usage();
                        return Ok(());
                    }
                    other => return Err(format!("unknown option for `cargo web-build`: {other}")),
                }
            }
            run_web_build(&root, release)
        })(),
        "web-bundle" => run_web_bundle(&root, rest),
        "-h" | "--help" => {
            print_usage();
            Ok(())
        }
        other => Err(format!("unknown xtask command: {other}")),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
