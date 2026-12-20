#[cfg(not(target_family = "wasm"))]
use std::fs::{File, OpenOptions};
#[cfg(not(target_family = "wasm"))]
use std::io;
#[cfg(not(target_family = "wasm"))]
use std::io::{BufRead, BufReader, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
#[cfg(not(target_family = "wasm"))]
use std::process::ExitStatus;
use std::sync::Mutex;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::Ordering;
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::{self, Sender};

#[cfg(not(target_family = "wasm"))]
use chrono::NaiveDate;

#[cfg(not(target_family = "wasm"))]
use super::*;

#[cfg(not(target_family = "wasm"))]
pub(super) fn is_enabled() -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        SINK.get()
            .and_then(|slot| slot.lock().ok())
            .is_some_and(|sink| sink.is_some())
    }
    #[cfg(target_family = "wasm")]
    {
        false
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn spawn_writer_thread(
    mut directory: PathBuf,
    mut date: String,
    file: File,
    mut retention_days: Option<u32>,
) -> Sender<WriterCommand> {
    let (tx, rx) = mpsc::channel::<WriterCommand>();
    let _ = std::thread::Builder::new()
        .name("githunk-oplog-writer".to_owned())
        .spawn(move || {
            let mut writer = BufWriter::new(file);
            while let Ok(first) = rx.recv() {
                let mut dirty = false;
                let mut pending = Some(first);
                while let Some(cmd) = pending.take().or_else(|| rx.try_recv().ok()) {
                    match cmd {
                        WriterCommand::Line(line) => {
                            let current_date = today();
                            if current_date != date {
                                let _ = writer.flush();
                                if let Ok(new_file) = open(&directory, &current_date) {
                                    writer = BufWriter::new(new_file);
                                    date = current_date;
                                    if retention_days.is_some() {
                                        let prune_dir = directory.clone();
                                        let days = retention_days;
                                        let _ = std::thread::Builder::new()
                                            .name("githunk-oplog-prune".to_owned())
                                            .spawn(move || {
                                                if prune_directory(&prune_dir, days) {
                                                    REVISION.fetch_add(1, Ordering::Release);
                                                    crate::app_log::bump_revision();
                                                }
                                            });
                                    }
                                }
                            }
                            let _ = writer.write_all(line.as_bytes());
                            dirty = true;
                        }
                        WriterCommand::SetRetention(days) => {
                            retention_days = days;
                        }
                        WriterCommand::Reopen {
                            directory: new_dir,
                            date: new_date,
                            retention_days: new_retention,
                            ack,
                        } => {
                            let _ = writer.flush();
                            dirty = false;
                            let res = open(&new_dir, &new_date).map(|new_file| {
                                directory = new_dir;
                                date = new_date;
                                retention_days = new_retention;
                                writer = BufWriter::new(new_file);
                            });
                            let _ = ack.send(res);
                        }
                        WriterCommand::Flush(ack) => {
                            if dirty {
                                let _ = writer.flush();
                                dirty = false;
                            }
                            let _ = ack.send(());
                        }
                    }
                }
                if dirty {
                    let _ = writer.flush();
                }
            }
            let _ = writer.flush();
        });
    tx
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn flush_tx(tx: &Sender<WriterCommand>) {
    let (ack_tx, ack_rx) = mpsc::sync_channel(1);
    if tx.send(WriterCommand::Flush(ack_tx)).is_ok() {
        let _ = ack_rx.recv();
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn flush_sink() {
    let tx = SINK
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| guard.as_ref().map(|sink| sink.tx.clone()));
    if let Some(tx) = tx {
        flush_tx(&tx);
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn write_with_timestamp(timestamp: &str, arguments: std::fmt::Arguments<'_>) {
    let tx = SINK
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| guard.as_ref().map(|sink| sink.tx.clone()));
    let Some(tx) = tx else {
        return;
    };
    let line = format!("{timestamp} {arguments}\n");
    let _ = tx.send(WriterCommand::Line(line));
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn open(directory: &Path, date: &str) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(format!("githunk-{date}.log")))
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn sorted_log_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("githunk-") && name.ends_with(".log"))
        })
        .collect();
    files.sort();
    files
}

/// Releases any cached parsed disk log entries from memory.
pub fn release_disk_cache() {
    #[cfg(not(target_family = "wasm"))]
    {
        *lock(disk_cache()) = None;
    }
}

#[cfg(not(target_family = "wasm"))]
fn select_tail_log_files(directory: &Path) -> Vec<PathBuf> {
    let all = sorted_log_files(directory);
    let mut selected = Vec::new();
    let mut acc_bytes = 0u64;
    for path in all.into_iter().rev() {
        let len = std::fs::metadata(&path).map_or(0, |m| m.len());
        if selected.is_empty() || acc_bytes.saturating_add(len) <= DISK_CACHE_MAX_TAIL_BYTES {
            acc_bytes = acc_bytes.saturating_add(len);
            selected.push(path);
        } else {
            break;
        }
    }
    selected.reverse();
    selected
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn sync_disk_cache<'a>(
    slot: &'a mut Option<DiskLogCache>,
    directory: &Path,
) -> &'a mut DiskLogCache {
    let files = select_tail_log_files(directory);
    let needs_reset = match slot.as_ref() {
        None => true,
        Some(cache) => {
            cache.directory != directory
                || cache.files.len() > files.len()
                || cache.files.iter().enumerate().any(|(idx, old_path)| {
                    files.get(idx) != Some(old_path) || {
                        let prev_bytes = cache
                            .file_states
                            .get(old_path)
                            .map_or(0, |(bytes, _)| *bytes);
                        let cur_bytes = std::fs::metadata(old_path).map_or(0, |m| m.len());
                        cur_bytes < prev_bytes
                    }
                })
        }
    };
    if needs_reset {
        *slot = Some(DiskLogCache::new(directory.to_path_buf()));
    }
    let cache = slot.as_mut().expect("disk cache initialized");
    let mut raw_buf = Vec::new();
    for (file_idx, path) in files.iter().enumerate() {
        let Ok(meta) = std::fs::metadata(path) else {
            continue;
        };
        let (mut bytes_read, mut lines_read) =
            cache.file_states.get(path).copied().unwrap_or((0, 0));
        if meta.len() <= bytes_read {
            continue;
        }
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        let mut seek_offset = bytes_read;
        let mut discard_first_partial = false;
        if seek_offset == 0 && meta.len() > DISK_CACHE_MAX_TAIL_BYTES {
            seek_offset = meta.len() - DISK_CACHE_MAX_TAIL_BYTES;
            discard_first_partial = true;
        }
        if seek_offset > 0 && file.seek(SeekFrom::Start(seek_offset)).is_err() {
            continue;
        }
        bytes_read = seek_offset;
        let mut reader = BufReader::new(file);
        if discard_first_partial {
            raw_buf.clear();
            if let Ok(skipped) = reader.read_until(b'\n', &mut raw_buf) {
                bytes_read = bytes_read.saturating_add(skipped as u64);
            }
        }
        loop {
            raw_buf.clear();
            let Ok(read) = reader.read_until(b'\n', &mut raw_buf) else {
                break;
            };
            if read == 0 {
                break;
            }
            bytes_read = bytes_read.saturating_add(read as u64);
            lines_read = lines_read.saturating_add(1);
            let lossy = String::from_utf8_lossy(&raw_buf);
            let line = lossy.trim_end_matches(['\r', '\n']);
            let Some((timestamp, rest)) = split_timestamp_prefix(line) else {
                continue;
            };
            let id = ((file_idx as u64 + 1) << 32) | lines_read;
            if rest.starts_with("[app][") {
                if let Some(entry) = crate::app_log::parse_disk_line(id, timestamp, rest) {
                    push_bounded(&mut cache.app_entries, entry, DISK_CACHE_MAX_ENTRIES);
                }
            } else if let Some(entry) = parse_repo_disk_line(id, timestamp, rest) {
                push_bounded(&mut cache.repo_entries, entry, DISK_CACHE_MAX_ENTRIES);
            }
        }
        cache
            .file_states
            .insert(path.clone(), (bytes_read, lines_read));
    }
    cache.files = files;
    cache
}

pub(crate) fn stream_app_entries_from_disk(
    directory: &Path,
    watermark: Option<&str>,
) -> Vec<crate::app_log::AppLogEntry> {
    #[cfg(target_family = "wasm")]
    {
        let _ = (directory, watermark);
        Vec::new()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        flush_sink();
        let mut guard = lock(disk_cache());
        let cache = sync_disk_cache(&mut guard, directory);
        match watermark {
            None => cache.app_entries.iter().cloned().collect(),
            Some(wm) => cache
                .app_entries
                .iter()
                .filter(|entry| entry.timestamp.as_str() > wm)
                .cloned()
                .collect(),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn stream_entries_from_disk(directory: &Path, targets: &[PathBuf]) -> Vec<OpLogEntry> {
    flush_sink();
    let watermark = {
        let map = lock(cleared_before());
        targets
            .iter()
            .filter_map(|target| map.get(target))
            .max()
            .cloned()
    };
    let mut guard = lock(disk_cache());
    let cache = sync_disk_cache(&mut guard, directory);
    let canonical_dirs = &mut cache.canonical_dirs;
    let mut results = Vec::new();
    for entry in &cache.repo_entries {
        if let Some(ref wm) = watermark
            && entry.timestamp.as_str() <= wm.as_str()
        {
            continue;
        }
        if entry
            .directory
            .as_deref()
            .is_some_and(|dir| path_matches_targets_cached(dir, targets, canonical_dirs))
        {
            results.push(entry.clone());
        }
    }
    results
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn split_timestamp_prefix(line: &str) -> Option<(String, &str)> {
    // Timestamp format: "YYYY-MM-DD HH:MM:SS.mmm +ZZZZ " (29 chars + space)
    if line.len() < 31 {
        return None;
    }
    let bytes = line.as_bytes();
    if bytes[4] == b'-' && bytes[7] == b'-' && bytes[10] == b' ' && bytes[29] == b' ' {
        return Some((line[..29].to_owned(), &line[30..]));
    }
    None
}

#[cfg(not(target_family = "wasm"))]
fn parse_dir_field(after_dir: &str) -> Option<(PathBuf, &str)> {
    if let Some(rest) = after_dir.strip_prefix('"') {
        let mut dir = String::new();
        let mut chars = rest.char_indices();
        while let Some((idx, ch)) = chars.next() {
            match ch {
                '\\' => {
                    let (_, escaped) = chars.next()?;
                    match escaped {
                        '\\' => dir.push('\\'),
                        '"' => dir.push('"'),
                        'n' => dir.push('\n'),
                        other => {
                            dir.push('\\');
                            dir.push(other);
                        }
                    }
                }
                '"' => {
                    let after_quote = rest[idx + 1..].strip_prefix(' ')?;
                    return Some((PathBuf::from(dir), after_quote));
                }
                other => dir.push(other),
            }
        }
        None
    } else {
        let (dir_str, rest) = after_dir.split_once(' ')?;
        Some((PathBuf::from(dir_str), rest))
    }
}

#[cfg(not(target_family = "wasm"))]
fn parse_repo_disk_line(id: u64, timestamp: String, rest: &str) -> Option<OpLogEntry> {
    if let Some(after_action) = rest.strip_prefix("[action] ") {
        let (directory, body) = if let Some(after_dir) = after_action.strip_prefix("dir=") {
            match parse_dir_field(after_dir) {
                Some((dir, b)) => (Some(dir), b),
                None => (None, after_action),
            }
        } else {
            (None, after_action)
        };
        let (name, detail) = match body.split_once(' ') {
            Some((n, d)) => (n.to_owned(), d.replace("\\n", "\n")),
            None => (body.to_owned(), String::new()),
        };
        return Some(OpLogEntry {
            id,
            timestamp,
            directory,
            kind: OpLogKind::Action { name, detail },
        });
    }
    if let Some(after_git) = rest.strip_prefix("[git] ")
        && let Some((directory, kind)) = parse_git_disk_line(after_git)
    {
        return Some(OpLogEntry {
            id,
            timestamp,
            directory: Some(directory),
            kind,
        });
    }
    None
}

#[cfg(not(target_family = "wasm"))]
fn parse_git_disk_line(rest: &str) -> Option<(PathBuf, OpLogKind)> {
    // Format: `<outcome> <elapsed>ms dir=<dir> <program> <arguments>[ stdout=<N>B][ out=...][ stderr=...]`
    let (succeeded, exit_code, after_outcome) = if let Some(r) = rest.strip_prefix("ok ") {
        (true, Some(0), r)
    } else if let Some(r) = rest.strip_prefix("spawn-failed ") {
        (false, None, r)
    } else {
        let r = rest.strip_prefix("exit ")?;
        let (code_str, r) = r.split_once(' ')?;
        (false, code_str.parse::<i32>().ok(), r)
    };

    let (elapsed_str, after_elapsed) = after_outcome.split_once("ms ")?;
    let duration_ms = elapsed_str.parse::<u128>().ok()?;

    let after_dir = after_elapsed.strip_prefix("dir=")?;
    let (directory, mut cmd_and_tail) = parse_dir_field(after_dir)?;

    // Strip optional trailing ` stderr=...`, ` out=...`, ` stdout=<N>B`
    let mut stderr = String::new();
    if let Some((before, err_part)) = cmd_and_tail.rsplit_once(" stderr=") {
        stderr = err_part.replace("\\n", "\n");
        cmd_and_tail = before;
    }
    let mut stdout = String::new();
    if let Some((before, out_part)) = cmd_and_tail.rsplit_once(" out=") {
        stdout = out_part.replace("\\n", "\n");
        cmd_and_tail = before;
    }
    let mut stdout_len = stdout.len();
    if let Some((before, len_part)) = cmd_and_tail.rsplit_once(" stdout=")
        && let Some(num_str) = len_part.strip_suffix('B')
        && let Ok(parsed_len) = num_str.parse::<usize>()
    {
        stdout_len = parsed_len;
        cmd_and_tail = before;
    }

    let (program, arguments) = match cmd_and_tail.split_once(' ') {
        Some((p, a)) => (p.replace("\\n", "\n"), a.replace("\\n", "\n")),
        None => (cmd_and_tail.replace("\\n", "\n"), String::new()),
    };

    Some((
        directory,
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            running: false,
            succeeded,
            stdout_len,
            stdout,
            stderr,
        },
    ))
}

/// Removes daily log files older than `retention_days` (measured by the date
/// embedded in `githunk-YYYY-MM-DD.log`). Returns `true` if any file was removed.
#[cfg(not(target_family = "wasm"))]
pub fn prune_directory(directory: &Path, retention_days: Option<u32>) -> bool {
    let Some(days) = retention_days else {
        return false;
    };
    let days = i64::from(days.max(1));
    let today_date = chrono::Local::now().date_naive();
    let mut removed = false;
    for path in sorted_log_files(directory) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(date_str) = name
            .strip_prefix("githunk-")
            .and_then(|rest| rest.strip_suffix(".log"))
        else {
            continue;
        };
        let Ok(file_date) = NaiveDate::parse_from_str(date_str, "%Y-%m-%d") else {
            continue;
        };
        if (today_date - file_date).num_days() >= days && std::fs::remove_file(&path).is_ok() {
            removed = true;
        }
    }
    if removed {
        invalidate_disk_cache();
    }
    removed
}

pub(super) fn now() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f %z")
        .to_string()
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn display(path: &Path) -> String {
    let escaped = escape_single_line(&path.to_string_lossy());
    if escaped.contains(|c: char| c.is_whitespace() || c == '"' || c == '\\') {
        let quoted = escaped.replace('\\', "\\\\").replace('"', "\\\"");
        format!("dir=\"{quoted}\"")
    } else {
        format!("dir={escaped}")
    }
}

/// Escapes newlines so every log record stays on a single streamable line
/// without truncating any content.
pub(super) fn escape_single_line(text: &str) -> String {
    text.replace('\r', "")
        .replace('\n', "\\n")
        .trim()
        .to_owned()
}

/// Preserves full multi-line output (collapsing `\r` progress overwrites)
/// without truncating characters.
#[cfg(not(target_family = "wasm"))]
pub(super) fn normalize_multiline(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(normalized.len());
    for ch in normalized.chars() {
        if ch == '\r' {
            if let Some(pos) = out.rfind('\n') {
                out.truncate(pos + 1);
            } else {
                out.clear();
            }
        } else {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

/// Formats captured command output for disk persistence and Console display.
///
/// Detects raw binary blobs (e.g. image/archive data from `git show` or
/// `git cat-file`) so the log file and UI never store raw binary bytes,
/// while rendering Git's machine-readable text delimiters (`\x1e`, `\x1f`,
/// `\0`) as readable line/column separators instead of control-char boxes.
#[cfg(not(target_family = "wasm"))]
pub(super) fn format_captured_output(bytes: &[u8]) -> String {
    format_captured_output_with_total(bytes, bytes.len())
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn format_captured_output_with_total(bytes: &[u8], total_len: usize) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let total = total_len.max(bytes.len());
    if looks_like_binary(bytes) {
        return format!("<binary output: {total} bytes>");
    }
    let text = String::from_utf8_lossy(bytes);
    let mut readable = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\x1e' | '\0' => readable.push('\n'),
            '\x1f' => readable.push_str(" | "),
            _ => readable.push(ch),
        }
    }
    normalize_multiline(&readable)
}

#[cfg(not(target_family = "wasm"))]
fn looks_like_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    if sample.starts_with(b"\x89PNG\r\n\x1a\n")
        || sample.starts_with(b"\xff\xd8\xff")
        || sample.starts_with(b"GIF8")
        || sample.starts_with(b"%PDF-")
        || sample.starts_with(b"PK\x03\x04")
        || sample.starts_with(b"\x1f\x8b")
    {
        return true;
    }
    let bad_ctrl = sample
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0 | 0x1e | 0x1f))
        .count();
    if bad_ctrl * 20 > sample.len() {
        return true;
    }
    let decoded = String::from_utf8_lossy(sample);
    let replacements = decoded.chars().filter(|&c| c == '\u{FFFD}').count();
    replacements * 10 > sample.len().max(1)
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn exit_status_reason(status: ExitStatus) -> Option<String> {
    if status.success() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                1 => Some("SIGHUP"),
                2 => Some("SIGINT"),
                3 => Some("SIGQUIT"),
                4 => Some("SIGILL"),
                6 => Some("SIGABRT"),
                8 => Some("SIGFPE"),
                9 => Some("SIGKILL"),
                11 => Some("SIGSEGV"),
                13 => Some("SIGPIPE"),
                14 => Some("SIGALRM"),
                15 => Some("SIGTERM"),
                #[cfg(target_os = "macos")]
                10 => Some("SIGBUS"),
                #[cfg(target_os = "linux")]
                7 => Some("SIGBUS"),
                _ => None,
            };
            return Some(match name {
                Some(name) => format!("Process terminated by signal {signal} ({name})"),
                None => format!("Process terminated by signal {signal}"),
            });
        }
    }
    None
}
