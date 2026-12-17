include!(concat!(env!("OUT_DIR"), "/embedded_web.rs"));

pub fn get(relative_path: &str) -> Option<&'static [u8]> {
    EMBEDDED_WEB_FILES
        .binary_search_by_key(&relative_path, |&(path, _)| path)
        .ok()
        .map(|idx| EMBEDDED_WEB_FILES[idx].1)
}
