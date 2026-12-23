use crate::settings::LanguagePreference;

pub fn resolve(preference: LanguagePreference) -> &'static str {
    match preference {
        LanguagePreference::SimplifiedChinese => "zh-CN",
        LanguagePreference::English => "en",
        LanguagePreference::Auto => {
            #[cfg(not(target_family = "wasm"))]
            {
                match sys_locale::get_locale() {
                    Some(locale) if locale.to_ascii_lowercase().starts_with("zh") => "zh-CN",
                    _ => "en",
                }
            }
            #[cfg(target_family = "wasm")]
            {
                match web_sys::window().and_then(|w| w.navigator().language()) {
                    Some(locale) if locale.to_ascii_lowercase().starts_with("zh") => "zh-CN",
                    _ => "en",
                }
            }
        }
    }
}

pub fn apply_locale(locale: &str) {
    rust_i18n::set_locale(locale);
    gpui_kit::component::set_locale(locale);
    githunk_diff::set_locale(locale);
    githunk_file_tree::set_locale(locale);
    githunk_command_palette::set_locale(locale);
    githunk_commit_graph::set_locale(locale);
}

pub fn apply(preference: LanguagePreference) {
    let locale = resolve(preference);
    apply_locale(locale);
    log::info!("UI locale: {locale}");
}

pub fn current() -> String {
    rust_i18n::locale().to_string()
}

pub fn text(key: &str) -> String {
    crate::t!(key).into_owned()
}
