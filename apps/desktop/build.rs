#[cfg(any(target_os = "windows", test))]
use std::fmt;
#[cfg(target_os = "windows")]
use std::{env, fs, path::Path};

#[cfg(any(target_os = "windows", test))]
fn fail_or_warn(message: impl fmt::Display, profile: &str) {
    if profile == "debug" {
        println!("cargo:warning={message}");
    } else {
        panic!("{message}");
    }
}

#[cfg(target_os = "windows")]
fn main() {
    println!("cargo:rerun-if-changed=locales");
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/githunk.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-env-changed=EMBED_RESOURCE_PATH");
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let Some(out_dir) = env::var_os("OUT_DIR") else {
        fail_or_warn(
            "OUT_DIR is not set; Windows icon was not embedded",
            &profile,
        );
        return;
    };
    // rc.exe does not resolve ICON paths relative to the resource script reliably.
    let icon = icon.display().to_string().replace('\\', "/");
    let resource = Path::new(&out_dir).join("githunk.rc");
    if let Err(error) = fs::write(&resource, format!("1 ICON \"{icon}\"\n")) {
        fail_or_warn(
            format!("could not write Windows icon resource: {error}"),
            &profile,
        );
        return;
    }
    if let Err(error) = embed_resource::compile(&resource, embed_resource::NONE).manifest_optional()
    {
        fail_or_warn(
            format!("failed to embed the Windows icon: {error}"),
            &profile,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn main() {
    println!("cargo:rerun-if-changed=locales");
}

#[cfg(test)]
mod tests {
    use super::fail_or_warn;

    #[test]
    fn release_icon_failures_are_fatal() {
        let error = std::panic::catch_unwind(|| fail_or_warn("icon missing", "release"))
            .expect_err("release builds must reject a missing icon");
        assert_eq!(
            error.downcast_ref::<String>().map(String::as_str),
            Some("icon missing")
        );
    }

    #[test]
    fn debug_icon_failures_remain_warnings() {
        assert!(std::panic::catch_unwind(|| fail_or_warn("icon missing", "debug")).is_ok());
    }
}
