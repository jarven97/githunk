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
  cargo desktop [options] [-- <app-args...>]
                              Build and launch Desktop with selectable plugins
  cargo desktop-bundle [options]
                              Build and bundle Desktop app with selectable plugins
  cargo web [options]         Build githunk-web wasm and start githunk-server web
  cargo web-build [options]   Build githunk-web wasm into apps/web/pkg
  cargo web-bundle [options]  Package GitHunk-<version>-web.tar.gz into dist/
  cargo ssh-dev [options]     Build githunk-server, start daemon, and launch Desktop for SSH testing

Plugin options (cargo desktop & cargo desktop-bundle):
  --plugins <list>           Comma-separated plugins: remote,github,gitlab, all, or none (default: all)
  --no-plugins               Disable all optional plugins (remote, github, gitlab)
  --with-remote              Enable the remote (SSH/HTTPS) plugin
  --no-remote                Disable the remote (SSH/HTTPS) plugin
  --with-github              Enable the GitHub forge plugin
  --no-github                Disable the GitHub forge plugin
  --with-gitlab              Enable the GitLab forge plugin
  --no-gitlab                Disable the GitLab forge plugin

Options (cargo desktop):
  --release                  Build and run Desktop in release mode
  --offline                  Pass --offline to cargo
  -- <app-args...>           Forward remaining arguments to the githunk binary

Options (cargo desktop-bundle):
  --release                  Build Desktop in release mode (default)
  --debug                    Build Desktop in debug mode
  --offline                  Pass --offline to cargo build
  --target <triple>          Build for a specific Rust target triple
  --out <dir>                Bundle output directory (default: target/macos or target/windows)
  --package                  (macOS) Also run scripts/package-macos.sh to build .dmg and .zip
  --package-out <dir>        (macOS) Output directory for --package artifacts (default: dist)
  --name <name>              (macOS) Base artifact name for --package
  --setup-out <dir>          (Windows) Output directory for Inno Setup installer
  --require-installer        (Windows) Fail if Inno Setup (ISCC) is unavailable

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
  --profile <p>        Build profile: release or dev (default: release)

Options (cargo ssh-dev):
  --socket <path>      Daemon Unix socket path (default: /tmp/githunk.sock)
  --root <path>        Allowed repository root (optional)
  --read-only          Run githunk-server daemon in read-only mode
  --trust-repo-hooks   Allow repo-configured git hooks and fsmonitor
  --release            Build/run in release mode
  --skip-build         Skip building githunk-server before starting daemon
  --daemon-only        Only run githunk-server daemon without launching Desktop"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DesktopPluginSelection {
    remote: bool,
    github: bool,
    gitlab: bool,
}

impl Default for DesktopPluginSelection {
    fn default() -> Self {
        Self::all()
    }
}

impl DesktopPluginSelection {
    const fn all() -> Self {
        Self {
            remote: true,
            github: true,
            gitlab: true,
        }
    }

    const fn none() -> Self {
        Self {
            remote: false,
            github: false,
            gitlab: false,
        }
    }

    fn parse_list(spec: &str) -> Result<Self, String> {
        let trimmed = spec.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return Ok(Self::none());
        }
        if trimmed.eq_ignore_ascii_case("all") {
            return Ok(Self::all());
        }
        let mut selection = Self::none();
        for raw_token in trimmed.split(',') {
            let token = raw_token.trim();
            if token.is_empty() {
                continue;
            }
            match token.to_ascii_lowercase().as_str() {
                "remote" => selection.remote = true,
                "github" => selection.github = true,
                "gitlab" => selection.gitlab = true,
                "all" => selection = Self::all(),
                "none" => selection = Self::none(),
                other => {
                    return Err(format!(
                        "unknown desktop plugin '{other}' (expected one of: remote, github, gitlab, all, none)"
                    ));
                }
            }
        }
        Ok(selection)
    }

    fn cargo_feature_args(&self) -> Vec<String> {
        if self.remote && self.github && self.gitlab {
            return Vec::new();
        }
        let mut args = vec!["--no-default-features".to_owned()];
        let mut features = Vec::new();
        if self.remote {
            features.push("plugin-remote");
        }
        if self.github {
            features.push("plugin-github");
        }
        if self.gitlab {
            features.push("plugin-gitlab");
        }
        if !features.is_empty() {
            args.push("--features".to_owned());
            args.push(features.join(","));
        }
        args
    }

    fn summary(&self) -> String {
        let mut enabled = Vec::new();
        if self.remote {
            enabled.push("remote");
        }
        if self.github {
            enabled.push("github");
        }
        if self.gitlab {
            enabled.push("gitlab");
        }
        if enabled.is_empty() {
            "none".to_owned()
        } else {
            enabled.join(", ")
        }
    }
}

fn try_parse_plugin_flag(
    args: &[String],
    index: &mut usize,
    selection: &mut DesktopPluginSelection,
) -> Result<bool, String> {
    let arg = args[*index].as_str();
    if let Some(value) = arg.strip_prefix("--plugins=") {
        *selection = DesktopPluginSelection::parse_list(value)?;
        return Ok(true);
    }
    match arg {
        "--plugins" => {
            *index += 1;
            let value = args
                .get(*index)
                .ok_or_else(|| "missing value for --plugins".to_owned())?;
            *selection = DesktopPluginSelection::parse_list(value)?;
            Ok(true)
        }
        "--no-plugins" => {
            *selection = DesktopPluginSelection::none();
            Ok(true)
        }
        "--with-remote" => {
            selection.remote = true;
            Ok(true)
        }
        "--no-remote" => {
            selection.remote = false;
            Ok(true)
        }
        "--with-github" => {
            selection.github = true;
            Ok(true)
        }
        "--no-github" => {
            selection.github = false;
            Ok(true)
        }
        "--with-gitlab" => {
            selection.gitlab = true;
            Ok(true)
        }
        "--no-gitlab" => {
            selection.gitlab = false;
            Ok(true)
        }
        _ => Ok(false),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DesktopRunOptions {
    plugins: DesktopPluginSelection,
    release: bool,
    offline: bool,
    show_help: bool,
    app_args: Vec<String>,
}

fn parse_desktop_args(args: &[String]) -> Result<DesktopRunOptions, String> {
    let mut plugins = DesktopPluginSelection::default();
    let mut release = false;
    let mut offline = false;
    let mut show_help = false;
    let mut app_args = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if args[i] == "--" {
            app_args.extend(args[i + 1..].iter().cloned());
            break;
        }
        if try_parse_plugin_flag(args, &mut i, &mut plugins)? {
            i += 1;
            continue;
        }
        match args[i].as_str() {
            "--release" => release = true,
            "--offline" => offline = true,
            "-h" | "--help" => show_help = true,
            other => return Err(format!("unknown option for `cargo desktop`: {other}")),
        }
        i += 1;
    }

    Ok(DesktopRunOptions {
        plugins,
        release,
        offline,
        show_help,
        app_args,
    })
}

fn run_desktop(root: &Path, args: &[String]) -> Result<(), String> {
    let opts = parse_desktop_args(args)?;
    if opts.show_help {
        print_usage();
        return Ok(());
    }

    let profile = if opts.release { "release" } else { "debug" };
    eprintln!(
        "[desktop] Launching GitHunk (profile: {profile}, plugins: {})",
        opts.plugins.summary()
    );

    let mut cmd = Command::new("cargo");
    cmd.current_dir(root)
        .args(["run", "--locked", "-p", "githunk"]);
    if opts.offline {
        cmd.arg("--offline");
    }
    if opts.release {
        cmd.arg("--release");
    }
    cmd.args(opts.plugins.cargo_feature_args());
    if !opts.app_args.is_empty() {
        cmd.arg("--").args(&opts.app_args);
    }

    let status = cmd
        .status()
        .map_err(|e| format!("failed to launch Desktop: {e}"))?;
    if !status.success() {
        return Err("Desktop exited with non-zero status".to_owned());
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct DesktopBundleOptions {
    plugins: DesktopPluginSelection,
    debug: bool,
    offline: bool,
    target: Option<String>,
    out_dir: Option<PathBuf>,
    package: bool,
    package_out: Option<PathBuf>,
    package_name: Option<String>,
    setup_out: Option<PathBuf>,
    require_installer: bool,
    show_help: bool,
}

fn parse_desktop_bundle_args(args: &[String]) -> Result<DesktopBundleOptions, String> {
    let mut plugins = DesktopPluginSelection::default();
    let mut debug = false;
    let mut offline = false;
    let mut target = None;
    let mut out_dir = None;
    let mut package = false;
    let mut package_out = None;
    let mut package_name = None;
    let mut setup_out = None;
    let mut require_installer = false;
    let mut show_help = false;

    let mut i = 0;
    while i < args.len() {
        if try_parse_plugin_flag(args, &mut i, &mut plugins)? {
            i += 1;
            continue;
        }
        match args[i].as_str() {
            "--release" => debug = false,
            "--debug" => debug = true,
            "--offline" => offline = true,
            "--target" => {
                i += 1;
                target = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --target".to_owned())?
                        .clone(),
                );
            }
            "--out" => {
                i += 1;
                out_dir = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "missing value for --out".to_owned())?,
                ));
            }
            "--package" => package = true,
            "--package-out" => {
                i += 1;
                package_out =
                    Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        "missing value for --package-out".to_owned()
                    })?));
            }
            "--name" => {
                i += 1;
                package_name = Some(
                    args.get(i)
                        .ok_or_else(|| "missing value for --name".to_owned())?
                        .clone(),
                );
            }
            "--setup-out" => {
                i += 1;
                setup_out = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "missing value for --setup-out".to_owned())?,
                ));
            }
            "--require-installer" => require_installer = true,
            "-h" | "--help" => show_help = true,
            other => {
                return Err(format!(
                    "unknown option for `cargo desktop-bundle`: {other}"
                ));
            }
        }
        i += 1;
    }

    Ok(DesktopBundleOptions {
        plugins,
        debug,
        offline,
        target,
        out_dir,
        package,
        package_out,
        package_name,
        setup_out,
        require_installer,
        show_help,
    })
}

fn desktop_binary_path(root: &Path, target: Option<&str>, debug: bool) -> PathBuf {
    let mut path = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    if let Some(triple) = target {
        path = path.join(triple);
    }
    path = path.join(if debug { "debug" } else { "release" });
    let bin_name = if cfg!(target_os = "windows") {
        "githunk.exe"
    } else {
        "githunk"
    };
    path.join(bin_name)
}

fn run_desktop_bundle(root: &Path, args: &[String]) -> Result<(), String> {
    let opts = parse_desktop_bundle_args(args)?;
    if opts.show_help {
        print_usage();
        return Ok(());
    }

    let profile = if opts.debug { "debug" } else { "release" };
    eprintln!(
        "[desktop-bundle] Building GitHunk (profile: {profile}, plugins: {})",
        opts.plugins.summary()
    );

    let mut build = Command::new("cargo");
    build
        .current_dir(root)
        .args(["build", "--locked", "-p", "githunk"]);
    if opts.offline {
        build.arg("--offline");
    }
    if !opts.debug {
        build.arg("--release");
    }
    if let Some(target) = &opts.target {
        build.args(["--target", target]);
    }
    build.args(opts.plugins.cargo_feature_args());

    if !build.status().map_err(|e| e.to_string())?.success() {
        return Err("cargo build for githunk failed".to_owned());
    }

    let built_bin = desktop_binary_path(root, opts.target.as_deref(), opts.debug);
    if !built_bin.exists() {
        return Err(format!(
            "built desktop binary not found at {}",
            built_bin.display()
        ));
    }

    if cfg!(target_os = "macos") {
        let bundle_out = opts
            .out_dir
            .clone()
            .unwrap_or_else(|| root.join("target").join("macos"));
        let mut bundle = Command::new("bash");
        bundle
            .current_dir(root)
            .arg(root.join("scripts").join("bundle-macos.sh"))
            .arg("--bin")
            .arg(&built_bin)
            .arg("--out")
            .arg(&bundle_out);
        if let Some(target) = &opts.target {
            bundle.args(["--target", target]);
        }
        let status = bundle
            .status()
            .map_err(|e| format!("failed to execute scripts/bundle-macos.sh: {e}"))?;
        if !status.success() {
            return Err("scripts/bundle-macos.sh failed".to_owned());
        }

        if opts.package {
            let app_path = bundle_out.join("GitHunk.app");
            let mut pkg = Command::new("bash");
            pkg.current_dir(root)
                .arg(root.join("scripts").join("package-macos.sh"))
                .arg("--app")
                .arg(&app_path);
            if let Some(package_out) = &opts.package_out {
                pkg.arg("--out").arg(package_out);
            }
            if let Some(name) = &opts.package_name {
                pkg.args(["--name", name]);
            }
            let status = pkg
                .status()
                .map_err(|e| format!("failed to execute scripts/package-macos.sh: {e}"))?;
            if !status.success() {
                return Err("scripts/package-macos.sh failed".to_owned());
            }
        }
        return Ok(());
    }

    if cfg!(target_os = "windows") {
        let mut bundle = Command::new("bash");
        bundle
            .current_dir(root)
            .arg(root.join("scripts").join("bundle-windows.sh"))
            .arg("--bin")
            .arg(&built_bin);
        if let Some(out_dir) = &opts.out_dir {
            bundle.arg("--out").arg(out_dir);
        }
        if let Some(target) = &opts.target {
            bundle.args(["--target", target]);
        }
        if let Some(setup_out) = &opts.setup_out {
            bundle.arg("--setup-out").arg(setup_out);
        }
        if opts.require_installer {
            bundle.arg("--require-installer");
        }
        let status = bundle
            .status()
            .map_err(|e| format!("failed to execute scripts/bundle-windows.sh: {e}"))?;
        if !status.success() {
            return Err("scripts/bundle-windows.sh failed".to_owned());
        }
        return Ok(());
    }

    Err(format!(
        "desktop bundling is currently supported on macOS and Windows (built binary is at {})",
        built_bin.display()
    ))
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

struct ChildGuard(std::process::Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check_loopback_ssh_hint(server_bin: &Path) {
    let user = env::var("USER").unwrap_or_else(|_| "user".to_owned());
    let dest = format!("{user}@127.0.0.1");

    let ssh_ok = Command::new("ssh")
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ConnectTimeout=2",
            &dest,
            "which githunk-server",
        ])
        .output();

    match ssh_ok {
        Ok(out) if out.status.success() => {
            let found = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            eprintln!("[ssh-dev] SSH loopback ready: {dest} -> {found}");
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            eprintln!("[ssh-dev] 提示: 本机 SSH 免密或远端 PATH 检查未通过 ({dest})。");
            if !stderr.is_empty() {
                eprintln!("[ssh-dev]   ssh: {stderr}");
            }
            eprintln!(
                "[ssh-dev]   如需用 Desktop 连本机，请确保:\n\
                 [ssh-dev]     1) 已开启远程登录且 `ssh -o BatchMode=yes {dest} true` 能直接通过\n\
                 [ssh-dev]     2) 将 githunk-server 放入非交互 PATH，例如:\n\
                 [ssh-dev]        sudo ln -sf \"{}\" /usr/local/bin/githunk-server",
                server_bin.display()
            );
        }
        Err(err) => {
            eprintln!("[ssh-dev] 提示: 无法执行 ssh 命令: {err}");
        }
    }
}

fn run_ssh_dev(root: &Path, args: &[String]) -> Result<(), String> {
    let mut socket = PathBuf::from("/tmp/githunk.sock");
    let mut repo_root: Option<PathBuf> = None;
    let mut read_only = false;
    let mut trust_repo_hooks = false;
    let mut release = false;
    let mut skip_build = false;
    let mut daemon_only = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" => {
                i += 1;
                socket = PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "missing value for --socket".to_owned())?,
                );
            }
            "--root" => {
                i += 1;
                repo_root = Some(PathBuf::from(
                    args.get(i)
                        .ok_or_else(|| "missing value for --root".to_owned())?,
                ));
            }
            "--read-only" => read_only = true,
            "--trust-repo-hooks" => trust_repo_hooks = true,
            "--release" => release = true,
            "--skip-build" => skip_build = true,
            "--daemon-only" => daemon_only = true,
            "-h" | "--help" => {
                print_usage();
                return Ok(());
            }
            other => return Err(format!("unknown option for `cargo ssh-dev`: {other}")),
        }
        i += 1;
    }

    if !skip_build {
        let mut build = Command::new("cargo");
        build
            .current_dir(root)
            .args(["build", "--locked", "-p", "githunk-server"]);
        if release {
            build.arg("--release");
        }
        if !build.status().map_err(|e| e.to_string())?.success() {
            return Err("cargo build for githunk-server failed".to_owned());
        }
    }

    let profile = if release { "release" } else { "debug" };
    let server_bin = root.join("target").join(profile).join("githunk-server");
    if !server_bin.exists() {
        return Err(format!(
            "githunk-server binary not found at {}; re-run without --skip-build",
            server_bin.display()
        ));
    }

    check_loopback_ssh_hint(&server_bin);

    let mut daemon_cmd = Command::new(&server_bin);
    daemon_cmd.args(["daemon", "--socket"]).arg(&socket);
    if let Some(repo_root) = &repo_root {
        daemon_cmd.arg("--root").arg(repo_root);
    }
    if read_only {
        daemon_cmd.arg("--read-only");
    }
    if trust_repo_hooks {
        daemon_cmd.arg("--trust-repo-hooks");
    }

    eprintln!(
        "[ssh-dev] Starting daemon: {} daemon --socket {}",
        server_bin.display(),
        socket.display()
    );
    let child = daemon_cmd
        .spawn()
        .map_err(|e| format!("failed to launch githunk-server daemon: {e}"))?;
    let mut guard = ChildGuard(child);

    // Wait briefly for the socket to be created before launching Desktop.
    for _ in 0..30 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    let user = env::var("USER").unwrap_or_else(|_| "user".to_owned());
    eprintln!(
        "\n[ssh-dev] 在 Desktop 命令面板执行「连接远端 SSH 仓库...」(repo.connect_remote_ssh) 并填入:\n\
         [ssh-dev]   SSH 目标主机: {user}@127.0.0.1\n\
         [ssh-dev]   远端仓库路径: {}\n\
         [ssh-dev]   端口: (留空默认 22)\n\
         [ssh-dev]   Daemon Socket: {}\n",
        root.display(),
        socket.display()
    );

    if daemon_only {
        let status = guard
            .0
            .wait()
            .map_err(|e| format!("failed waiting on githunk-server daemon: {e}"))?;
        if !status.success() {
            return Err("githunk-server daemon exited with non-zero status".to_owned());
        }
        return Ok(());
    }

    let mut desktop = Command::new("cargo");
    desktop
        .current_dir(root)
        .args(["run", "--locked", "-p", "githunk"]);
    if release {
        desktop.arg("--release");
    }
    let status = desktop
        .status()
        .map_err(|e| format!("failed to launch Desktop: {e}"))?;
    drop(guard);
    if !status.success() {
        return Err("Desktop exited with non-zero status".to_owned());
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
        "desktop" => run_desktop(&root, rest),
        "desktop-bundle" => run_desktop_bundle(&root, rest),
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
        "ssh-dev" => run_ssh_dev(&root, rest),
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
}
