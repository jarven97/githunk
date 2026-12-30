mod dep_audit;
mod plugin_matrix;
#[cfg(test)]
mod tests;
mod web;

use self::web::{run_web, run_web_build, run_web_bundle};

use std::env;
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
  cargo xtask plugin-matrix   Verify Desktop & Web compile with 0 plugins and each plugin isolated
  cargo xtask dep-audit       Verify workspace crate dependency boundaries against architecture rules

Plugin options (cargo desktop & cargo desktop-bundle):
  --plugins <list>           Comma-separated plugins: pet,activity,terminal,log-panel,git-cli,remote,github,gitlab,review, all, or none (default: all)
  --no-plugins               Disable all desktop plugins
  --with-<plugin>            Enable a desktop plugin (e.g. --with-remote, --with-github, --with-pet)
  --no-<plugin>              Disable a desktop plugin (e.g. --no-gitlab, --no-pet)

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
    pet: bool,
    activity: bool,
    terminal: bool,
    log_panel: bool,
    git_cli: bool,
    remote: bool,
    github: bool,
    gitlab: bool,
    review: bool,
}

impl Default for DesktopPluginSelection {
    fn default() -> Self {
        Self::all()
    }
}

impl DesktopPluginSelection {
    const fn all() -> Self {
        Self {
            pet: true,
            activity: true,
            terminal: true,
            log_panel: true,
            git_cli: true,
            remote: true,
            github: true,
            gitlab: true,
            review: true,
        }
    }

    const fn none() -> Self {
        Self {
            pet: false,
            activity: false,
            terminal: false,
            log_panel: false,
            git_cli: false,
            remote: false,
            github: false,
            gitlab: false,
            review: false,
        }
    }

    fn set_by_name(&mut self, name: &str, enabled: bool) -> bool {
        match name.to_ascii_lowercase().as_str() {
            "pet" => self.pet = enabled,
            "activity" => self.activity = enabled,
            "terminal" => self.terminal = enabled,
            "log-panel" | "log_panel" => self.log_panel = enabled,
            "git-cli" | "git_cli" => self.git_cli = enabled,
            "remote" => self.remote = enabled,
            "github" => self.github = enabled,
            "gitlab" => self.gitlab = enabled,
            "review" => self.review = enabled,
            _ => return false,
        }
        true
    }

    fn enabled_entries(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        for (enabled, name, feature) in [
            (self.pet, "pet", "plugin-pet"),
            (self.activity, "activity", "plugin-activity"),
            (self.terminal, "terminal", "plugin-terminal"),
            (self.log_panel, "log-panel", "plugin-log-panel"),
            (self.git_cli, "git-cli", "plugin-git-cli"),
            (self.remote, "remote", "plugin-remote"),
            (self.github, "github", "plugin-github"),
            (self.gitlab, "gitlab", "plugin-gitlab"),
            (self.review, "review", "plugin-review"),
        ] {
            if enabled {
                out.push((name, feature));
            }
        }
        out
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
                "all" => selection = Self::all(),
                "none" => selection = Self::none(),
                other => {
                    if !selection.set_by_name(other, true) {
                        return Err(format!(
                            "unknown desktop plugin '{other}' (expected one of: pet, activity, terminal, log-panel, git-cli, remote, github, gitlab, review, all, none)"
                        ));
                    }
                }
            }
        }
        Ok(selection)
    }

    fn cargo_feature_args(&self) -> Vec<String> {
        if *self == Self::all() {
            return Vec::new();
        }
        let mut args = vec!["--no-default-features".to_owned()];
        let features: Vec<&'static str> = self
            .enabled_entries()
            .into_iter()
            .map(|(_, feat)| feat)
            .collect();
        if !features.is_empty() {
            args.push("--features".to_owned());
            args.push(features.join(","));
        }
        args
    }

    fn summary(&self) -> String {
        let enabled: Vec<&'static str> = self
            .enabled_entries()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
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
    if arg == "--plugins" {
        *index += 1;
        let value = args
            .get(*index)
            .ok_or_else(|| "missing value for --plugins".to_owned())?;
        *selection = DesktopPluginSelection::parse_list(value)?;
        return Ok(true);
    }
    if arg == "--no-plugins" {
        *selection = DesktopPluginSelection::none();
        return Ok(true);
    }
    if let Some(name) = arg.strip_prefix("--with-")
        && selection.set_by_name(name, true)
    {
        return Ok(true);
    }
    if let Some(name) = arg.strip_prefix("--no-")
        && selection.set_by_name(name, false)
    {
        return Ok(true);
    }
    Ok(false)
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
    let server_bin = root
        .join("target")
        .join(profile)
        .join(format!("githunk-server{}", std::env::consts::EXE_SUFFIX));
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
        "plugin-matrix" => plugin_matrix::run_plugin_matrix(&root, rest),
        "dep-audit" => dep_audit::run_dep_audit(&root, rest),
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
