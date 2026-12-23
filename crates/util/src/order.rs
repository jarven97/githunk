//! Ordering for the file and folder names shown in file trees and change lists.
//!
//! Case is ignored first, and runs of ASCII digits compare as numbers without
//! heap allocation per comparison.

use std::cmp::Ordering;
use std::path::Path;

/// Orders two names the way an editor's explorer does.
///
/// Case is ignored unless the names only differ in case, and runs of digits
/// compare as numbers. The byte order of the original names breaks ties so the
/// result is total: `app.ts` < `README.md` and `part2.ts` < `part10.ts`.
pub fn compare_file_names(left: &str, right: &str) -> Ordering {
    compare_naturally(left, right).then_with(|| left.cmp(right))
}

/// Orders two paths segment by segment with [`compare_file_names`], so a
/// directory's files stay together exactly as they do in the tree view.
pub fn compare_paths(left: &Path, right: &Path) -> Ordering {
    let mut left = left.components();
    let mut right = right.components();
    loop {
        match (left.next(), right.next()) {
            (Some(left), Some(right)) => {
                let ordering = compare_file_names(
                    &left.as_os_str().to_string_lossy(),
                    &right.as_os_str().to_string_lossy(),
                );
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

/// Zero-allocation natural comparison ignoring ASCII/Unicode case and comparing
/// runs of ASCII digits numerically.
pub fn compare_naturally(left: &str, right: &str) -> Ordering {
    let mut lb = left.as_bytes();
    let mut rb = right.as_bytes();

    while !lb.is_empty() && !rb.is_empty() {
        if lb[0].is_ascii_digit() && rb[0].is_ascii_digit() {
            let (ld, lrest) = take_digits_bytes(lb);
            let (rd, rrest) = take_digits_bytes(rb);
            let ordering = ld.len().cmp(&rd.len()).then_with(|| ld.cmp(rd));
            if ordering != Ordering::Equal {
                return ordering;
            }
            lb = lrest;
            rb = rrest;
            continue;
        }

        // Fast ASCII path avoids UTF-8 decoding and allocation for typical paths.
        if lb[0].is_ascii() && rb[0].is_ascii() {
            let ordering = lb[0].to_ascii_lowercase().cmp(&rb[0].to_ascii_lowercase());
            if ordering != Ordering::Equal {
                return ordering;
            }
            lb = &lb[1..];
            rb = &rb[1..];
            continue;
        }

        let ls = std::str::from_utf8(lb).unwrap_or("");
        let rs = std::str::from_utf8(rb).unwrap_or("");
        let mut lchars = ls.chars();
        let mut rchars = rs.chars();
        let (Some(lc), Some(rc)) = (lchars.next(), rchars.next()) else {
            break;
        };
        let ordering = lowercase(lc).cmp(&lowercase(rc));
        if ordering != Ordering::Equal {
            return ordering;
        }
        lb = &lb[lc.len_utf8()..];
        rb = &rb[rc.len_utf8()..];
    }
    lb.len().cmp(&rb.len())
}

fn take_digits_bytes(bytes: &[u8]) -> (&[u8], &[u8]) {
    let end = bytes
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(bytes.len());
    let digits = &bytes[..end];
    let significant = digits
        .iter()
        .position(|b| *b != b'0')
        .unwrap_or(digits.len());
    (&digits[significant..], &bytes[end..])
}

fn lowercase(character: char) -> char {
    character.to_lowercase().next().unwrap_or(character)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut names: Vec<&str>) -> Vec<&str> {
        names.sort_by(|left, right| compare_file_names(left, right));
        names
    }

    #[test]
    fn names_compare_case_insensitively() {
        assert_eq!(
            sorted(vec!["README.md", "app.ts", "Button.tsx", "index.ts"]),
            ["app.ts", "Button.tsx", "index.ts", "README.md"]
        );
    }

    #[test]
    fn digit_runs_compare_as_numbers() {
        assert_eq!(
            sorted(vec!["part10.ts", "part2.ts", "part1.ts"]),
            ["part1.ts", "part2.ts", "part10.ts"]
        );
        assert_eq!(compare_file_names("v1.9.0", "v1.10.0"), Ordering::Less);
        assert_eq!(compare_file_names("file007", "file7"), Ordering::Less);
    }

    #[test]
    fn prefixes_sort_before_longer_names() {
        assert_eq!(compare_file_names("app", "app.ts"), Ordering::Less);
        assert_eq!(compare_file_names("src", "srcs"), Ordering::Less);
        assert_eq!(compare_file_names("café", "cafe"), Ordering::Greater);
    }

    #[test]
    fn paths_compare_segment_by_segment() {
        let mut paths = vec![
            Path::new("src/ui/Zeta.rs"),
            Path::new("src/ui/alpha.rs"),
            Path::new("src/App.rs"),
            Path::new("docs/readme.md"),
        ];
        paths.sort_by(|left, right| compare_paths(left, right));
        assert_eq!(
            paths,
            [
                Path::new("docs/readme.md"),
                Path::new("src/App.rs"),
                Path::new("src/ui/alpha.rs"),
                Path::new("src/ui/Zeta.rs"),
            ]
        );
    }
}
