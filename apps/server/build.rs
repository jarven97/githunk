use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn is_embeddable_pkg_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.starts_with('.') || name.ends_with(".d.ts") {
        return false;
    }
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some(
            "js" | "mjs"
                | "wasm"
                | "css"
                | "html"
                | "json"
                | "svg"
                | "png"
                | "jpg"
                | "jpeg"
                | "ico"
        )
    )
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let entries = fs::read_dir(dir).unwrap_or_else(|err| {
        panic!(
            "failed to read web asset directory {}: {err}",
            dir.display()
        )
    });
    for entry in entries {
        let entry = entry.expect("failed to read directory entry");
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() && is_embeddable_pkg_file(&path) {
            let rel = path
                .strip_prefix(root)
                .expect("asset must live under web dist root");
            let rel_posix = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let canonical = fs::canonicalize(&path).unwrap_or(path);
            println!("cargo:rerun-if-changed={}", canonical.display());
            out.push((rel_posix, canonical));
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=GITHUNK_WEB_DIST");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR not set"));
    let generated_path = out_dir.join("embedded_web.rs");

    if env::var_os("CARGO_FEATURE_EMBEDDED_WEB").is_none() {
        fs::write(
            &generated_path,
            "pub const EMBEDDED_WEB_FILES: &[(&str, &[u8])] = &[];\n",
        )
        .expect("failed to write empty embedded_web.rs");
        return;
    }

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("apps/server must live inside workspace root");

    let web_dir = match env::var_os("GITHUNK_WEB_DIST").filter(|v| !v.is_empty()) {
        Some(raw) => {
            let path = PathBuf::from(raw);
            if path.is_absolute() {
                path
            } else {
                workspace_root.join(path)
            }
        }
        None => workspace_root.join("apps").join("web"),
    };

    let index_html = web_dir.join("index.html");
    let pkg_dir = web_dir.join("pkg");
    let entry_js = pkg_dir.join("githunk_web.js");
    let entry_wasm = pkg_dir.join("githunk_web_bg.wasm");

    if !index_html.is_file() || !entry_js.is_file() || !entry_wasm.is_file() {
        panic!(
            "feature `embedded-web` requires built web assets in {} \
             (expected index.html, pkg/githunk_web.js, and pkg/githunk_web_bg.wasm). \
             Run `cargo web-build --release` or set GITHUNK_WEB_DIST to an extracted web bundle.",
            web_dir.display()
        );
    }

    let mut files = Vec::new();
    let canonical_index = fs::canonicalize(&index_html).unwrap_or(index_html);
    println!("cargo:rerun-if-changed={}", canonical_index.display());
    files.push(("index.html".to_owned(), canonical_index));

    let boot_js = web_dir.join("boot.js");
    if boot_js.is_file() {
        let canonical_boot = fs::canonicalize(&boot_js).unwrap_or(boot_js);
        println!("cargo:rerun-if-changed={}", canonical_boot.display());
        files.push(("boot.js".to_owned(), canonical_boot));
    }

    collect_files(&web_dir, &pkg_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::from("pub const EMBEDDED_WEB_FILES: &[(&str, &[u8])] = &[\n");
    for (rel_path, abs_path) in files {
        code.push_str(&format!(
            "    ({rel_path:?}, include_bytes!({:?})),\n",
            abs_path.to_string_lossy()
        ));
    }
    code.push_str("];\n");

    fs::write(&generated_path, code).expect("failed to write embedded_web.rs");
}
