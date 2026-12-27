use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DepKind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PackageDep {
    pub name: String,
    pub kind: DepKind,
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkspacePackage {
    pub name: String,
    pub dependencies: Vec<PackageDep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuditViolation {
    pub rule: &'static str,
    pub package: String,
    pub dependency: String,
    pub detail: String,
}

impl std::fmt::Display for AuditViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "[{}] {} -> {}: {}",
            self.rule, self.package, self.dependency, self.detail
        )
    }
}

fn plugin_family(pkg_name: &str) -> Option<&str> {
    match pkg_name {
        "githunk-pet" => return Some("pet"),
        "githunk-activity" => return Some("activity"),
        "githunk-terminal" => return Some("terminal"),
        _ => {}
    }
    let rest = pkg_name.strip_prefix("githunk-plugin-")?;
    if rest == "core" || rest == "api" {
        return None;
    }
    if rest == "log-panel" {
        return Some("log-panel");
    }
    Some(rest.split('-').next().unwrap_or(rest))
}

const HEADLESS_CRATES: &[&str] = &[
    "githunk-util",
    "githunk-logger",
    "githunk-executor",
    "githunk-external-apps",
    "githunk-updater",
    "githunk-terminal-pty",
    "githunk-core",
    "githunk-backend",
    "githunk-local-backend",
    "githunk-demo-backend",
    "githunk-platform",
    "githunk-plugin-core",
    "githunk-plugin-forge-api",
    "githunk-plugin-forge-github",
    "githunk-plugin-forge-gitlab",
    "githunk-plugin-forge-vfs",
    "githunk-plugin-remote-api",
    "githunk-plugin-remote-proto",
    "githunk-plugin-remote-client",
    "githunk-plugin-review-api",
    "githunk-plugin-review-ledger",
    "githunk-plugin-review-remote",
    "githunk-git-core",
    "githunk-xtask",
    "githunk-server",
];

fn is_native_only_target(target: Option<&str>) -> bool {
    let Some(t) = target else {
        return false;
    };
    let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("not(target_family=\"wasm\")")
        || compact.contains("not(target_arch=\"wasm32\")")
        || compact.contains("target_os=\"macos\"")
        || compact.contains("target_os=\"windows\"")
        || compact.contains("target_os=\"linux\"")
        || compact.contains("unix")
        || compact.contains("windows")
}

pub(crate) fn audit_workspace_packages(packages: &[WorkspacePackage]) -> Vec<AuditViolation> {
    let mut violations = Vec::new();
    let pkg_map: BTreeMap<&str, &WorkspacePackage> =
        packages.iter().map(|p| (p.name.as_str(), p)).collect();

    for pkg in packages {
        let name = pkg.name.as_str();
        for dep in &pkg.dependencies {
            let dep_name = dep.name.as_str();

            // Rule 1: apps/desktop (githunk) must not depend on githunk-diff or directly on alacritty_terminal.
            if name == "githunk" && (dep_name == "githunk-diff" || dep_name == "alacritty_terminal")
            {
                violations.push(AuditViolation {
                    rule: "R1-desktop-isolation",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "apps/desktop must not depend on githunk-diff or directly on alacritty_terminal"
                        .to_owned(),
                });
            }

            // Rule 2: githunk-git-core must not depend on githunk-backend.
            if name == "githunk-git-core" && dep_name == "githunk-backend" {
                violations.push(AuditViolation {
                    rule: "R2-git-core-purity",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-git-core must remain independent of githunk-backend"
                        .to_owned(),
                });
            }

            // Rule 3: githunk-backend must not depend on githunk-platform, githunk-demo-backend, or githunk-local-backend.
            if name == "githunk-backend"
                && matches!(
                    dep_name,
                    "githunk-platform" | "githunk-demo-backend" | "githunk-local-backend"
                )
            {
                violations.push(AuditViolation {
                    rule: "R3-backend-purity",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-backend must stay a pure contract crate without platform or concrete backend deps"
                        .to_owned(),
                });
            }

            // Rule 4: githunk-plugin-review-ledger must not depend on githunk-backend.
            if name == "githunk-plugin-review-ledger" && dep_name == "githunk-backend" {
                violations.push(AuditViolation {
                    rule: "R4-review-ledger-purity",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-plugin-review-ledger must use githunk-executor instead of githunk-backend"
                        .to_owned(),
                });
            }

            // Rule 5: githunk-plugin-api must not depend on githunk-shell-services or concrete UI/plugin crates.
            if name == "githunk-plugin-api"
                && (matches!(
                    dep_name,
                    "githunk-shell-services"
                        | "githunk-ui"
                        | "githunk-activity"
                        | "githunk-terminal"
                        | "githunk-workbench"
                ) || (dep_name.starts_with("githunk-plugin-")
                    && dep_name != "githunk-plugin-core"))
            {
                violations.push(AuditViolation {
                    rule: "R5-plugin-api-isolation",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-plugin-api must not depend on shell-services or concrete UI/plugin crates"
                        .to_owned(),
                });
            }

            // Rule 6: githunk-ui, githunk-pet, forge/*, and remote/* must not depend on githunk-shell-services.
            if dep_name == "githunk-shell-services"
                && (matches!(name, "githunk-ui" | "githunk-pet")
                    || name.starts_with("githunk-plugin-forge-")
                    || name.starts_with("githunk-plugin-remote-"))
            {
                violations.push(AuditViolation {
                    rule: "R6-shell-services-scope",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail:
                        "non-host UI/external plugins must not depend on githunk-shell-services"
                            .to_owned(),
                });
            }

            // Rule 7: githunk-demo-backend is only allowed as a normal dep of githunk-web, or dev-dep elsewhere.
            if dep_name == "githunk-demo-backend"
                && dep.kind == DepKind::Normal
                && name != "githunk-web"
            {
                violations.push(AuditViolation {
                    rule: "R7-demo-backend-scope",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-demo-backend may only be a normal dependency of githunk-web (use dev-dependencies in tests)"
                        .to_owned(),
                });
            }

            // Rule 8: No forbidden cross-plugin-family normal dependencies.
            // Integration tests in dev-dependencies may mount sibling plugins together
            // against AppShell without introducing any production cross-plugin coupling.
            if dep.kind == DepKind::Normal
                && let (Some(src_family), Some(dst_family)) =
                    (plugin_family(name), plugin_family(dep_name))
                && src_family != dst_family
            {
                let allowed_bridge = name == "githunk-plugin-review-remote"
                    && matches!(
                        dep_name,
                        "githunk-plugin-remote-client" | "githunk-plugin-remote-proto"
                    );
                if !allowed_bridge {
                    violations.push(AuditViolation {
                        rule: "R8-cross-plugin-family",
                        package: pkg.name.clone(),
                        dependency: dep.name.clone(),
                        detail: format!(
                            "forbidden cross-plugin-family dependency ({src_family} -> {dst_family})"
                        ),
                    });
                }
            }

            // Rule 10: githunk-plugin-review-api must stay headless (no gpui-kit, plugin-api, or shell-services).
            if name == "githunk-plugin-review-api"
                && matches!(
                    dep_name,
                    "gpui-kit" | "githunk-plugin-api" | "githunk-shell-services"
                )
            {
                violations.push(AuditViolation {
                    rule: "R10-review-api-headless",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-plugin-review-api must remain headless without gpui-kit or shell/plugin UI deps"
                        .to_owned(),
                });
            }

            // Rule 11: githunk-updater must stay headless without gpui-kit.
            if name == "githunk-updater" && dep_name == "gpui-kit" {
                violations.push(AuditViolation {
                    rule: "R11-updater-headless",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail:
                        "githunk-updater must remain headless; GPUI state belongs in apps/desktop"
                            .to_owned(),
                });
            }

            // Rule 12: githunk-ui must not depend on githunk-git-core (normal or dev).
            if name == "githunk-ui" && dep_name == "githunk-git-core" {
                violations.push(AuditViolation {
                    rule: "R12-ui-git-core-purity",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail:
                        "githunk-ui must not depend on githunk-git-core (use githunk-core instead)"
                            .to_owned(),
                });
            }

            // Rule 13: githunk-workbench must not directly depend on tree-sitter.
            if name == "githunk-workbench" && dep_name == "tree-sitter" {
                violations.push(AuditViolation {
                    rule: "R13-workbench-tree-sitter-isolation",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-workbench must not directly depend on tree-sitter (keep syntax registration in githunk-ui)"
                        .to_owned(),
                });
            }

            // Rule 14: githunk-terminal-pty must stay a pure headless OS PTY engine.
            if name == "githunk-terminal-pty"
                && matches!(
                    dep_name,
                    "gpui-kit" | "githunk-terminal" | "githunk-backend"
                )
            {
                violations.push(AuditViolation {
                    rule: "R14-terminal-pty-headless",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-terminal-pty must stay headless without gpui-kit, githunk-terminal, or githunk-backend"
                        .to_owned(),
                });
            }

            // Rule 15: githunk-workbench must not depend on built-in plugin crates (normal or dev).
            if name == "githunk-workbench"
                && (matches!(
                    dep_name,
                    "githunk-activity" | "githunk-terminal" | "githunk-pet"
                ) || (dep_name.starts_with("githunk-plugin-")
                    && !matches!(dep_name, "githunk-plugin-core" | "githunk-plugin-api")))
            {
                violations.push(AuditViolation {
                    rule: "R15-workbench-no-plugin-deps",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-workbench must not depend on concrete built-in plugin crates (even in dev-dependencies)"
                        .to_owned(),
                });
            }

            // Rule 16: workspace crates must use gpui-kit, never direct gpui.
            if dep_name == "gpui" {
                violations.push(AuditViolation {
                    rule: "R16-no-direct-gpui",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "use gpui-kit instead of depending directly on gpui".to_owned(),
                });
            }

            // Rule 17: all headless crates must stay free of gpui-kit.
            if dep_name == "gpui-kit" && HEADLESS_CRATES.contains(&name) {
                violations.push(AuditViolation {
                    rule: "R17-headless-no-gpui-kit",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "headless crate must remain decoupled from gpui-kit".to_owned(),
                });
            }

            // Rule 18: standalone UI component crates must stay decoupled from higher-level githunk-* crates.
            if dep_name.starts_with("githunk-") && dep_name != name {
                let forbidden_standalone = match name {
                    "githunk-motion" => true,
                    "githunk-diff"
                    | "githunk-file-tree"
                    | "githunk-command-palette"
                    | "githunk-comment-ui" => dep_name != "githunk-util",
                    "githunk-commit-graph" => !matches!(dep_name, "githunk-util" | "githunk-core"),
                    _ => false,
                };
                if forbidden_standalone {
                    violations.push(AuditViolation {
                        rule: "R18-standalone-ui-purity",
                        package: pkg.name.clone(),
                        dependency: dep.name.clone(),
                        detail: "standalone UI crate must only depend on its allowed lower-level githunk-* crates"
                            .to_owned(),
                    });
                }
            }

            // Rule 19: githunk-ui must not depend on workbench, backends, or concrete plugins.
            if name == "githunk-ui"
                && (matches!(
                    dep_name,
                    "githunk-workbench"
                        | "githunk-backend"
                        | "githunk-local-backend"
                        | "githunk-demo-backend"
                        | "githunk-activity"
                        | "githunk-terminal"
                        | "githunk-pet"
                ) || (dep_name.starts_with("githunk-plugin-")
                    && !matches!(dep_name, "githunk-plugin-api" | "githunk-plugin-core")))
            {
                violations.push(AuditViolation {
                    rule: "R19-ui-isolation",
                    package: pkg.name.clone(),
                    dependency: dep.name.clone(),
                    detail: "githunk-ui must remain decoupled from workbench, backends, and concrete plugin crates"
                        .to_owned(),
                });
            }
        }
    }

    // Rule 9: githunk-web must not transitively pull in native-only crates on wasm32.
    if pkg_map.contains_key("githunk-web") {
        let forbidden_native = [
            "githunk-local-backend",
            "githunk-terminal-pty",
            "githunk-git-core",
            "alacritty_terminal",
        ];
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        let mut queue: VecDeque<(&str, Vec<String>)> = VecDeque::new();
        visited.insert("githunk-web");
        queue.push_back(("githunk-web", vec!["githunk-web".to_owned()]));

        while let Some((curr, path)) = queue.pop_front() {
            let Some(pkg) = pkg_map.get(curr) else {
                continue;
            };
            for dep in &pkg.dependencies {
                if dep.kind != DepKind::Normal || is_native_only_target(dep.target.as_deref()) {
                    continue;
                }
                let dep_name = dep.name.as_str();
                if forbidden_native.contains(&dep_name) {
                    let mut chain = path.clone();
                    chain.push(dep.name.clone());
                    violations.push(AuditViolation {
                        rule: "R9-web-wasm-purity",
                        package: "githunk-web".to_owned(),
                        dependency: dep.name.clone(),
                        detail: format!(
                            "githunk-web must not pull in native-only crate (path: {})",
                            chain.join(" -> ")
                        ),
                    });
                    continue;
                }
                if pkg_map.contains_key(dep_name) && visited.insert(dep_name) {
                    let mut next_path = path.clone();
                    next_path.push(dep.name.clone());
                    queue.push_back((dep_name, next_path));
                }
            }
        }
    }

    violations
}

pub(crate) fn run_dep_audit(root: &Path, args: &[String]) -> Result<(), String> {
    if let Some(arg) = args.first() {
        match arg.as_str() {
            "-h" | "--help" => {
                super::print_usage();
                return Ok(());
            }
            other => {
                return Err(format!(
                    "unknown option for `cargo xtask dep-audit`: {other}"
                ));
            }
        }
    }

    let output = Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("failed to run cargo metadata: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cargo metadata failed: {}", stderr.trim()));
    }
    let json = String::from_utf8(output.stdout)
        .map_err(|e| format!("cargo metadata output is not valid UTF-8: {e}"))?;
    let packages = parse_cargo_metadata_packages(&json)?;
    let violations = audit_workspace_packages(&packages);
    if violations.is_empty() {
        eprintln!(
            "[dep-audit] All 19 architecture boundary rules passed across {} workspace crates.",
            packages.len()
        );
        return Ok(());
    }
    for v in &violations {
        eprintln!("[dep-audit] VIOLATION: {v}");
    }
    Err(format!(
        "dep-audit failed with {} violation(s)",
        violations.len()
    ))
}

// ---------------------------------------------------------------------------
// Minimal zero-dependency JSON parser for `cargo metadata --format-version 1`
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool,
    Number,
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            Self::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => {
                self.expect_literal(b"true")?;
                Ok(JsonValue::Bool)
            }
            Some(b'f') => {
                self.expect_literal(b"false")?;
                Ok(JsonValue::Bool)
            }
            Some(b'n') => {
                self.expect_literal(b"null")?;
                Ok(JsonValue::Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                self.skip_number();
                Ok(JsonValue::Number)
            }
            other => Err(format!(
                "unexpected JSON byte {:?} at offset {}",
                other.map(char::from),
                self.pos
            )),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("invalid JSON literal at offset {}", self.pos))
        }
    }

    fn skip_number(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected '\"' at offset {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape in JSON string".to_owned())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex_slice = self
                            .bytes
                            .get(self.pos..self.pos + 4)
                            .ok_or_else(|| "truncated \\u escape in JSON string".to_owned())?;
                        let hex_str = std::str::from_utf8(hex_slice)
                            .map_err(|_| "invalid UTF-8 in \\u escape".to_owned())?;
                        let code = u32::from_str_radix(hex_str, 16)
                            .map_err(|_| format!("invalid \\u escape: {hex_str}"))?;
                        self.pos += 4;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                    other => out.push(char::from(other)),
                }
            } else {
                // Copy UTF-8 chunk up to next quote or backslash for multibyte safety.
                let start = self.pos - 1;
                while self.pos < self.bytes.len()
                    && self.bytes[self.pos] != b'"'
                    && self.bytes[self.pos] != b'\\'
                {
                    self.pos += 1;
                }
                let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|e| format!("invalid UTF-8 in JSON string: {e}"))?;
                out.push_str(chunk);
            }
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at offset {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
            }
        }
    }
}

pub(crate) fn parse_cargo_metadata_packages(input: &str) -> Result<Vec<WorkspacePackage>, String> {
    let root = JsonParser::new(input).parse_value()?;
    let pkgs = root
        .get("packages")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "cargo metadata JSON missing 'packages' array".to_owned())?;
    let mut out = Vec::with_capacity(pkgs.len());
    for pkg in pkgs {
        let name = pkg
            .get("name")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "package entry missing 'name'".to_owned())?
            .to_owned();
        let deps = pkg
            .get("dependencies")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| format!("package '{name}' missing 'dependencies'"))?;
        let mut dependencies = Vec::with_capacity(deps.len());
        for dep in deps {
            let dep_name = dep
                .get("name")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| format!("dependency of '{name}' missing 'name'"))?
                .to_owned();
            let kind = match dep.get("kind").and_then(JsonValue::as_str) {
                None => DepKind::Normal,
                Some("dev") => DepKind::Dev,
                Some("build") => DepKind::Build,
                Some(other) => {
                    return Err(format!(
                        "unknown dependency kind '{other}' in '{name}' -> '{dep_name}'"
                    ));
                }
            };
            let target = dep
                .get("target")
                .and_then(JsonValue::as_str)
                .map(str::to_owned);
            dependencies.push(PackageDep {
                name: dep_name,
                kind,
                target,
            });
        }
        out.push(WorkspacePackage { name, dependencies });
    }
    Ok(out)
}
