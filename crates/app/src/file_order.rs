//! Ordering for the file and folder names shown in the change lists.
//!
//! The lists used to sort by raw bytes, which puts `README.md` before `app.ts`
//! and `part10.ts` before `part2.ts`. Editors order names the way a person
//! reads them: case is ignored first, and a run of digits is one number. The
//! tree, the flat list and the change navigation all sort through here so they
//! never disagree about what file comes next.

use std::cmp::Ordering;
use std::path::Path;

/// Orders two names the way an editor's explorer does.
///
/// Case is ignored unless the names only differ in case, and runs of digits
/// compare as numbers. The byte order of the original names breaks ties so the
/// result is total: `app.ts` < `README.md` and `part2.ts` < `part10.ts`.
pub(crate) fn compare_file_names(left: &str, right: &str) -> Ordering {
    compare_naturally(left, right).then_with(|| left.cmp(right))
}

/// Orders two paths segment by segment with [`compare_file_names`], so a
/// directory's files stay together exactly as they do in the tree view.
pub(crate) fn compare_paths(left: &Path, right: &Path) -> Ordering {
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

fn compare_naturally(left: &str, right: &str) -> Ordering {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut i = 0;
    let mut j = 0;
    while i < left.len() && j < right.len() {
        if left[i].is_ascii_digit() && right[j].is_ascii_digit() {
            let left_digits = take_digits(&left, &mut i);
            let right_digits = take_digits(&right, &mut j);
            let ordering = left_digits
                .len()
                .cmp(&right_digits.len())
                .then_with(|| left_digits.cmp(&right_digits));
            if ordering != Ordering::Equal {
                return ordering;
            }
            continue;
        }
        let ordering = lowercase(left[i]).cmp(&lowercase(right[j]));
        if ordering != Ordering::Equal {
            return ordering;
        }
        i += 1;
        j += 1;
    }
    (left.len() - i).cmp(&(right.len() - j))
}

/// Takes the run of ASCII digits at `index`, without its leading zeros, and
/// moves `index` past the run.
fn take_digits(chars: &[char], index: &mut usize) -> Vec<char> {
    let start = *index;
    while *index < chars.len() && chars[*index].is_ascii_digit() {
        *index += 1;
    }
    let digits = &chars[start..*index];
    let significant = digits
        .iter()
        .position(|digit| *digit != '0')
        .unwrap_or(digits.len());
    digits[significant..].to_vec()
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
            ["app.ts", "Button.tsx", "index.ts", "README.md"],
            "upper case names mix into the alphabet instead of leading it"
        );
    }

    #[test]
    fn digit_runs_compare_as_numbers() {
        assert_eq!(
            sorted(vec!["part10.ts", "part2.ts", "part1.ts"]),
            ["part1.ts", "part2.ts", "part10.ts"]
        );
        assert_eq!(
            compare_file_names("v1.9.0", "v1.10.0"),
            Ordering::Less,
            "a version keeps its numeric order"
        );
        assert_eq!(
            compare_file_names("file007", "file7"),
            Ordering::Less,
            "names that only differ in padding still have a stable order"
        );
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
