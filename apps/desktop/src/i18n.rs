use crate::settings::LanguagePreference;

pub(crate) fn resolve(preference: LanguagePreference) -> &'static str {
    match preference {
        LanguagePreference::SimplifiedChinese => "zh-CN",
        LanguagePreference::English => "en",
        LanguagePreference::Auto => match sys_locale::get_locale() {
            Some(locale) if locale.to_ascii_lowercase().starts_with("zh") => "zh-CN",
            _ => "en",
        },
    }
}

pub(crate) fn apply(preference: LanguagePreference) {
    let locale = resolve(preference);
    rust_i18n::set_locale(locale);
    gpui_kit::component::set_locale(locale);
    githunk_pet::set_locale(locale);
    githunk_terminal::set_locale(locale);
    githunk_file_tree::set_locale(locale);
    githunk_activity::set_locale(locale);
    log::info!("UI locale: {locale}");
}

pub(crate) fn current() -> String {
    rust_i18n::locale().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_language_wins_and_auto_is_valid() {
        assert_eq!(resolve(LanguagePreference::SimplifiedChinese), "zh-CN");
        assert_eq!(resolve(LanguagePreference::English), "en");
        assert!(matches!(resolve(LanguagePreference::Auto), "zh-CN" | "en"));
    }

    #[test]
    fn locales_have_identical_keys() {
        let keys = |source: &str| {
            source
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                        return None;
                    }
                    line.split_once(':').map(|(key, _)| key.to_string())
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(
            keys(include_str!("../locales/en.yml")),
            keys(include_str!("../locales/zh-CN.yml"))
        );
    }
}
