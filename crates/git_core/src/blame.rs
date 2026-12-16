use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::cli_runner::GitCli;
use crate::context::RepoContext;
use crate::error::CliError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    /// 1-based line number in the blamed file.
    pub line: usize,
    /// 20-byte commit OID (`None` for uncommitted working tree lines).
    pub oid: Option<[u8; 20]>,
    /// Short 7-character commit hash (`"0000000"` for uncommitted lines).
    pub short_oid: String,
    pub author: String,
    pub author_mail: String,
    /// Author timestamp in Unix seconds.
    pub author_time: i64,
    pub summary: String,
    /// Parent commit 40-char hex SHA from `previous <sha> <filename>`, if any.
    pub previous_oid: Option<String>,
    /// File path in the parent commit from `previous <sha> <filename>`, if any.
    pub previous_filename: Option<PathBuf>,
    /// Exact source line text emitted by `git blame --line-porcelain`.
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileBlame {
    pub lines: Vec<BlameLine>,
    pub min_time: i64,
    pub max_time: i64,
}

impl FileBlame {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Looks up blame metadata for a 1-based line number.
    pub fn line(&self, line_number: usize) -> Option<&BlameLine> {
        if line_number == 0 {
            return None;
        }
        if let Some(entry) = self.lines.get(line_number - 1)
            && entry.line == line_number
        {
            return Some(entry);
        }
        self.lines
            .binary_search_by_key(&line_number, |entry| entry.line)
            .ok()
            .and_then(|idx| self.lines.get(idx))
    }
}

/// Runs `git blame --line-porcelain` for `path` at `rev` (or the working tree when `rev` is `None`).
pub fn load_file_blame(
    context: &RepoContext,
    cli: &GitCli,
    rev: Option<&str>,
    path: &Path,
) -> Result<FileBlame, CliError> {
    let mut args: Vec<OsString> = vec![OsString::from("blame"), OsString::from("--line-porcelain")];
    if let Some(rev) = rev {
        if rev.is_empty() || rev.starts_with('-') {
            return Err(CliError::Output {
                program: "git".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("invalid git revision argument: {rev}"),
                ),
            });
        }
        args.push(OsString::from(rev));
    }
    args.push(OsString::from("--"));
    args.push(path.as_os_str().to_os_string());

    let output = cli.output(&context.work_dir, &args, None)?;
    let raw = String::from_utf8_lossy(&output.stdout);
    Ok(parse_line_porcelain(&raw))
}

/// Parses `git blame --line-porcelain` output into per-line blame records.
pub fn parse_line_porcelain(raw: &str) -> FileBlame {
    let mut lines = Vec::new();
    let mut min_time: Option<i64> = None;
    let mut max_time: Option<i64> = None;

    let mut current_oid: Option<[u8; 20]> = None;
    let mut current_short_oid = String::new();
    let mut current_line: Option<usize> = None;
    let mut current_author = String::new();
    let mut current_mail = String::new();
    let mut current_time: i64 = 0;
    let mut current_summary = String::new();
    let mut current_previous_oid: Option<String> = None;
    let mut current_previous_filename: Option<PathBuf> = None;

    for raw_line in raw.lines() {
        if let Some(content) = raw_line.strip_prefix('\t') {
            if let Some(line_no) = current_line.take() {
                if current_oid.is_some() && current_time > 0 {
                    min_time = Some(min_time.map_or(current_time, |m| m.min(current_time)));
                    max_time = Some(max_time.map_or(current_time, |m| m.max(current_time)));
                }
                lines.push(BlameLine {
                    line: line_no,
                    oid: current_oid.take(),
                    short_oid: std::mem::take(&mut current_short_oid),
                    author: std::mem::take(&mut current_author),
                    author_mail: std::mem::take(&mut current_mail),
                    author_time: current_time,
                    summary: std::mem::take(&mut current_summary),
                    previous_oid: current_previous_oid.take(),
                    previous_filename: current_previous_filename.take(),
                    content: content.to_owned(),
                });
                current_time = 0;
            }
            continue;
        }

        if current_line.is_none() {
            let mut parts = raw_line.split_whitespace();
            if let (Some(sha), Some(_orig), Some(final_line)) =
                (parts.next(), parts.next(), parts.next())
                && sha.len() == 40
                && let Ok(parsed_oid) = parse_hex_oid(sha)
                && let Ok(line_no) = final_line.parse::<usize>()
            {
                let is_uncommitted = parsed_oid == [0u8; 20];
                current_oid = (!is_uncommitted).then_some(parsed_oid);
                current_short_oid = sha[..7].to_owned();
                current_line = Some(line_no);
                current_author.clear();
                current_mail.clear();
                current_time = 0;
                current_summary.clear();
                current_previous_oid = None;
                current_previous_filename = None;
            }
            continue;
        }

        if let Some(rest) = raw_line.strip_prefix("author ") {
            current_author = rest.to_owned();
        } else if let Some(rest) = raw_line.strip_prefix("author-mail ") {
            current_mail = rest
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned();
        } else if let Some(rest) = raw_line.strip_prefix("author-time ") {
            current_time = rest.trim().parse::<i64>().unwrap_or(0);
        } else if let Some(rest) = raw_line.strip_prefix("summary ") {
            current_summary = rest.to_owned();
        } else if let Some(rest) = raw_line.strip_prefix("previous ")
            && let Some((prev_sha, prev_path)) = rest.split_once(' ')
            && prev_sha.len() == 40
        {
            current_previous_oid = Some(prev_sha.to_owned());
            current_previous_filename = Some(PathBuf::from(prev_path));
        }
    }

    FileBlame {
        lines,
        min_time: min_time.unwrap_or(0),
        max_time: max_time.unwrap_or(0),
    }
}

fn parse_hex_oid(hex: &str) -> Result<[u8; 20], ()> {
    if hex.len() != 40 {
        return Err(());
    }
    let bytes = hex.as_bytes();
    let mut oid = [0u8; 20];
    for i in 0..20 {
        let hi = hex_nibble(bytes[i * 2])?;
        let lo = hex_nibble(bytes[i * 2 + 1])?;
        oid[i] = (hi << 4) | lo;
    }
    Ok(oid)
}

fn hex_nibble(byte: u8) -> Result<u8, ()> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::RepoContextExt;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-blame-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn parses_committed_and_uncommitted_line_porcelain_entries() {
        let sample = "\
1111111111111111111111111111111111111111 1 1 1
author Alice
author-mail <alice@example.com>
author-time 1700000000
author-tz +0800
committer Alice
committer-mail <alice@example.com>
committer-time 1700000000
committer-tz +0800
summary Initial commit
previous 2222222222222222222222222222222222222222 old_demo.rs
filename demo.rs
\tfn main() {}
0000000000000000000000000000000000000000 2 2 1
author Not Committed Yet
author-mail <not.committed.yet>
author-time 1700001000
author-tz +0800
committer Not Committed Yet
committer-mail <not.committed.yet>
committer-time 1700001000
committer-tz +0800
summary Version of demo.rs from the working tree
filename demo.rs
\tlet x = 42;
";
        let blame = parse_line_porcelain(sample);
        assert_eq!(blame.lines.len(), 2);
        assert_eq!(blame.min_time, 1700000000);
        assert_eq!(blame.max_time, 1700000000);

        let l1 = blame.line(1).expect("line 1");
        assert_eq!(l1.oid, Some([0x11; 20]));
        assert_eq!(l1.short_oid, "1111111");
        assert_eq!(l1.author, "Alice");
        assert_eq!(l1.author_mail, "alice@example.com");
        assert_eq!(l1.summary, "Initial commit");
        assert_eq!(
            l1.previous_oid.as_deref(),
            Some("2222222222222222222222222222222222222222")
        );
        assert_eq!(
            l1.previous_filename.as_deref(),
            Some(Path::new("old_demo.rs"))
        );
        assert_eq!(l1.content, "fn main() {}");

        let l2 = blame.line(2).expect("line 2");
        assert_eq!(l2.oid, None);
        assert_eq!(l2.short_oid, "0000000");
        assert_eq!(l2.author, "Not Committed Yet");
        assert_eq!(l2.previous_oid, None);
        assert_eq!(l2.content, "let x = 42;");
    }

    #[test]
    fn loads_blame_for_committed_revision_and_working_tree() {
        let root = temp_dir("repo");
        let cli = GitCli::default();
        cli.run(&root, &["init", "-q"]).unwrap();
        cli.run(&root, &["config", "user.name", "Alice"]).unwrap();
        cli.run(&root, &["config", "user.email", "alice@example.com"])
            .unwrap();

        std::fs::write(root.join("file.txt"), "line one\nline two\n").unwrap();
        cli.run(&root, &["add", "file.txt"]).unwrap();
        cli.run(&root, &["commit", "-m", "Add file.txt"]).unwrap();
        let rev1 = String::from_utf8(
            cli.output(&root, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();

        // Add an uncommitted line in working tree.
        std::fs::write(root.join("file.txt"), "line one\nline two\nline three\n").unwrap();

        let context = RepoContext::open(&root).unwrap();
        let wt_blame = load_file_blame(&context, &cli, None, Path::new("file.txt")).unwrap();
        assert_eq!(wt_blame.lines.len(), 3);
        assert!(wt_blame.line(1).unwrap().oid.is_some());
        assert_eq!(wt_blame.line(1).unwrap().author, "Alice");
        assert_eq!(wt_blame.line(1).unwrap().summary, "Add file.txt");
        assert_eq!(wt_blame.line(3).unwrap().oid, None);

        let rev_blame =
            load_file_blame(&context, &cli, Some(&rev1), Path::new("file.txt")).unwrap();
        assert_eq!(rev_blame.lines.len(), 2);
        assert!(rev_blame.line(2).unwrap().oid.is_some());

        assert!(load_file_blame(&context, &cli, Some("-L1,1"), Path::new("file.txt")).is_err());

        std::fs::remove_dir_all(root).unwrap();
    }
}
