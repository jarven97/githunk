use std::borrow::Cow;
#[cfg(not(target_family = "wasm"))]
use std::collections::HashMap;
use std::collections::HashSet;
#[cfg(not(target_family = "wasm"))]
use std::sync::OnceLock;

use gpui_kit::component::combobox::ComboboxState;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::prelude::*;
use gpui_kit::{App, Global, SharedString, Window, div};

pub const DEFAULT_CODE_FONT_FAMILY: &str = "JetBrains Mono";

#[cfg(not(target_family = "wasm"))]
pub const BUILTIN_CODE_FONTS: &[&str] = &["JetBrains Mono", "Cascadia Mono"];
#[cfg(target_family = "wasm")]
pub const BUILTIN_CODE_FONTS: &[&str] = &["JetBrains Mono"];

const JETBRAINS_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
const JETBRAINS_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
#[cfg(not(target_family = "wasm"))]
const CASCADIA_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/CascadiaMono-Regular.ttf");
#[cfg(not(target_family = "wasm"))]
const CASCADIA_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/CascadiaMono-Bold.ttf");

struct BuiltinFontsRegistered;

impl Global for BuiltinFontsRegistered {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeFontOption {
    pub name: String,
}

impl SearchableListItem for CodeFontOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.name
    }

    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        self.name.to_ascii_lowercase().contains(&q)
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let name = self.name.clone();
        div()
            .w_full()
            .min_w_0()
            .truncate()
            .font_family(name.clone())
            .child(name)
    }
}

pub type CodeFontComboboxState = ComboboxState<SearchableVec<CodeFontOption>>;

/// Registers GitHunk's bundled coding fonts (`JetBrains Mono` and `Cascadia Mono`,
/// static Regular + Bold faces) once per GPUI `App`.
pub fn register_builtin_fonts(cx: &mut App) {
    if cx.has_global::<BuiltinFontsRegistered>() {
        return;
    }
    cx.set_global(BuiltinFontsRegistered);
    #[cfg(not(target_family = "wasm"))]
    let fonts = vec![
        Cow::Borrowed(JETBRAINS_MONO_REGULAR),
        Cow::Borrowed(JETBRAINS_MONO_BOLD),
        Cow::Borrowed(CASCADIA_MONO_REGULAR),
        Cow::Borrowed(CASCADIA_MONO_BOLD),
    ];
    #[cfg(target_family = "wasm")]
    let fonts = vec![
        Cow::Borrowed(JETBRAINS_MONO_REGULAR),
        Cow::Borrowed(JETBRAINS_MONO_BOLD),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::warn!("failed to register bundled coding fonts: {err}");
    }
}

/// Builds the ordered list of selectable code font families: bundled coding fonts
/// first, followed by installed desktop monospace system fonts (excluding private `.` faces).
pub fn available_code_font_families(cx: &App) -> Vec<String> {
    #[cfg(target_family = "wasm")]
    {
        let _ = cx;
        merge_font_families(&[], None)
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let installed = cx.text_system().all_font_names();
        merge_font_families(&installed, Some(system_monospace_font_families()))
    }
}

/// Builds [`CodeFontOption`] entries for the Settings code font combobox.
pub fn code_font_options(cx: &App) -> Vec<CodeFontOption> {
    available_code_font_families(cx)
        .into_iter()
        .map(|name| CodeFontOption { name })
        .collect()
}

/// Checks whether a TrueType/OpenType face renders representative ASCII code
/// glyphs with identical positive horizontal advance.
///
/// Using glyph advance metrics instead of relying solely on `post.isFixedPitch`
/// keeps patched Nerd Fonts (whose `isFixedPitch` flag is often cleared due to
/// double-width icons) while excluding symbol/emoji fonts that lack ASCII glyphs.
#[cfg(not(target_family = "wasm"))]
fn is_ttf_face_monospace(data: &[u8], face_index: u32) -> bool {
    const SAMPLE_CHARS: &[char] = &['i', 'l', 'I', 'W', '0', '1', '.', ' '];

    let Ok(face) = ttf_parser::Face::parse(data, face_index) else {
        return false;
    };
    let Some(base_advance) = face
        .glyph_index('m')
        .and_then(|gid| face.glyph_hor_advance(gid))
        .filter(|&adv| adv > 0)
    else {
        return false;
    };

    SAMPLE_CHARS.iter().all(|&ch| {
        face.glyph_index(ch)
            .and_then(|gid| face.glyph_hor_advance(gid))
            == Some(base_advance)
    })
}

/// Scans installed desktop fonts once and returns the set of lowercased family
/// names whose representative face is monospace for ASCII code rendering.
#[cfg(not(target_family = "wasm"))]
fn system_monospace_font_families() -> &'static HashSet<String> {
    static MONOSPACE_FAMILIES: OnceLock<HashSet<String>> = OnceLock::new();
    MONOSPACE_FAMILIES.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();

        // Pick one representative face per primary family (preferring upright Regular).
        let mut best_face_by_family: HashMap<String, (u32, fontdb::ID)> = HashMap::new();
        for face in db.faces() {
            let Some((primary_name, _)) = face.families.first() else {
                continue;
            };
            let trimmed = primary_name.trim();
            if trimmed.is_empty() || trimmed.starts_with('.') {
                continue;
            }
            let style_penalty = match face.style {
                fontdb::Style::Normal => 0,
                fontdb::Style::Oblique => 1_000,
                fontdb::Style::Italic => 2_000,
            };
            let weight_penalty = u32::from(face.weight.0.abs_diff(fontdb::Weight::NORMAL.0));
            let score = style_penalty + weight_penalty;
            let key = trimmed.to_ascii_lowercase();
            best_face_by_family
                .entry(key)
                .and_modify(|entry| {
                    if score < entry.0 {
                        *entry = (score, face.id);
                    }
                })
                .or_insert((score, face.id));
        }

        let mut monospace = HashSet::new();
        for (_, face_id) in best_face_by_family.values() {
            let is_mono = db
                .with_face_data(*face_id, |data, index| is_ttf_face_monospace(data, index))
                .unwrap_or(false);
            if is_mono && let Some(face) = db.face(*face_id) {
                for (family_name, _) in &face.families {
                    let trimmed = family_name.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('.') {
                        monospace.insert(trimmed.to_ascii_lowercase());
                    }
                }
            }
        }
        monospace
    })
}

fn merge_font_families(
    installed: &[String],
    allowed_monospace: Option<&HashSet<String>>,
) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<String> = Vec::new();
    for builtin in BUILTIN_CODE_FONTS {
        let name = (*builtin).to_owned();
        if seen.insert(name.to_ascii_lowercase()) {
            result.push(name);
        }
    }
    let mut extras: Vec<String> = installed
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with('.'))
        .filter(|s| {
            let lower = s.to_ascii_lowercase();
            if let Some(allowed) = allowed_monospace
                && !allowed.contains(&lower)
            {
                return false;
            }
            seen.insert(lower)
        })
        .map(str::to_owned)
        .collect();
    extras.sort_by_key(|name| name.to_ascii_lowercase());
    result.extend(extras);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_bytes_are_valid_truetype() {
        for bytes in [
            JETBRAINS_MONO_REGULAR,
            JETBRAINS_MONO_BOLD,
            CASCADIA_MONO_REGULAR,
            CASCADIA_MONO_BOLD,
        ] {
            assert!(bytes.len() > 10_000);
            assert_eq!(&bytes[..4], &[0x00, 0x01, 0x00, 0x00]);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn bundled_fonts_pass_monospace_metric_check() {
        for bytes in [
            JETBRAINS_MONO_REGULAR,
            JETBRAINS_MONO_BOLD,
            CASCADIA_MONO_REGULAR,
            CASCADIA_MONO_BOLD,
        ] {
            assert!(is_ttf_face_monospace(bytes, 0));
        }
        assert!(!is_ttf_face_monospace(b"not a valid font", 0));
    }

    #[test]
    fn merge_font_families_puts_builtins_first_and_filters_non_monospace() {
        let installed = vec![
            ".AppleSystemUIFont".to_owned(),
            "Helvetica".to_owned(),
            "Times New Roman".to_owned(),
            "Menlo".to_owned(),
            "JetBrains Mono".to_owned(),
            "Fira Code".to_owned(),
            "menlo".to_owned(),
        ];
        let allowed: HashSet<String> = ["menlo", "fira code", "jetbrains mono"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let merged = merge_font_families(&installed, Some(&allowed));
        assert_eq!(
            merged,
            vec!["JetBrains Mono", "Cascadia Mono", "Fira Code", "Menlo"]
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn system_monospace_scan_excludes_proportional_fonts() {
        let families = system_monospace_font_families();
        for proportional in ["helvetica", "arial", "times new roman", "georgia"] {
            assert!(
                !families.contains(proportional),
                "proportional font `{proportional}` should not be classified as monospace"
            );
        }
        #[cfg(target_os = "macos")]
        assert!(
            families.contains("menlo") || families.contains("monaco"),
            "expected macOS built-in monospace font (Menlo or Monaco) in detected set: {families:?}"
        );
    }

    #[test]
    fn code_font_option_matches_case_insensitively() {
        let opt = CodeFontOption {
            name: "JetBrains Mono".to_owned(),
        };
        assert!(opt.matches(""));
        assert!(opt.matches("jetbrains"));
        assert!(opt.matches("MONO"));
        assert!(!opt.matches("Cascadia"));
    }
}
