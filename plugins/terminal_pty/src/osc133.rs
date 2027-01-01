//! OSC 133 (FinalTerm / iTerm2 / VS Code Shell Integration) parser and command mark tracker.
//!
//! Tracks prompt start (`133;A`), command input start (`133;B`), command execution
//! start (`133;C`), and command completion with optional exit code (`133;D[;exit_code]`).

use std::time::Instant;

const MAX_COMMAND_MARKS: usize = 512;
const MAX_OSC_PAYLOAD_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Osc133Event {
    PromptStart,
    CommandStart,
    CommandExecuted,
    CommandFinished { exit_code: Option<i32> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtyCommandMark {
    pub line: i32,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanState {
    Ground,
    Escape,
    OscPayload,
    OscEscape,
}

/// Streaming byte scanner for OSC 133 sequences terminated by BEL (`\x07`) or ST (`\x1b\\`).
#[derive(Debug, Default)]
pub struct Osc133Scanner {
    state: Option<ScanState>,
    buf: Vec<u8>,
}

impl Osc133Scanner {
    pub fn new() -> Self {
        Self {
            state: Some(ScanState::Ground),
            buf: Vec::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<Osc133Event>) {
        let mut state = self.state.unwrap_or(ScanState::Ground);
        for &b in bytes {
            match state {
                ScanState::Ground => {
                    if b == 0x1B {
                        state = ScanState::Escape;
                    }
                }
                ScanState::Escape => {
                    if b == b']' {
                        self.buf.clear();
                        state = ScanState::OscPayload;
                    } else if b == 0x1B {
                        state = ScanState::Escape;
                    } else {
                        state = ScanState::Ground;
                    }
                }
                ScanState::OscPayload => {
                    if b == 0x07 {
                        if let Some(ev) = parse_osc133_payload(&self.buf) {
                            out.push(ev);
                        }
                        self.buf.clear();
                        state = ScanState::Ground;
                    } else if b == 0x1B {
                        state = ScanState::OscEscape;
                    } else if self.buf.len() < MAX_OSC_PAYLOAD_BYTES {
                        self.buf.push(b);
                    }
                }
                ScanState::OscEscape => {
                    if b == b'\\' {
                        if let Some(ev) = parse_osc133_payload(&self.buf) {
                            out.push(ev);
                        }
                        self.buf.clear();
                        state = ScanState::Ground;
                    } else {
                        self.buf.clear();
                        state = if b == b']' {
                            ScanState::OscPayload
                        } else {
                            ScanState::Ground
                        };
                    }
                }
            }
        }
        self.state = Some(state);
    }
}

fn parse_osc133_payload(payload: &[u8]) -> Option<Osc133Event> {
    let text = std::str::from_utf8(payload).ok()?;
    let rest = text.strip_prefix("133;")?;
    let mut parts = rest.split(';');
    let kind = parts.next()?;
    match kind {
        "A" => Some(Osc133Event::PromptStart),
        "B" => Some(Osc133Event::CommandStart),
        "C" => Some(Osc133Event::CommandExecuted),
        "D" => {
            let exit_code = parts.next().and_then(|raw| raw.trim().parse::<i32>().ok());
            Some(Osc133Event::CommandFinished { exit_code })
        }
        _ => None,
    }
}

/// Maintains an ordered list of prompt/command marks for navigation and scrollbar annotations.
#[derive(Debug, Default)]
pub struct CommandMarkTracker {
    marks: Vec<PtyCommandMark>,
    active_command_started: Option<Instant>,
}

impl CommandMarkTracker {
    pub fn record(&mut self, event: Osc133Event, line: i32, now: Instant) {
        match event {
            Osc133Event::PromptStart => {
                if self.marks.last().is_some_and(|m| m.line == line) {
                    return;
                }
                self.marks.push(PtyCommandMark {
                    line,
                    exit_code: None,
                    duration_ms: None,
                });
                if self.marks.len() > MAX_COMMAND_MARKS {
                    let excess = self.marks.len() - MAX_COMMAND_MARKS;
                    self.marks.drain(0..excess);
                }
            }
            Osc133Event::CommandStart => {}
            Osc133Event::CommandExecuted => {
                self.active_command_started = Some(now);
            }
            Osc133Event::CommandFinished { exit_code } => {
                let duration_ms = self
                    .active_command_started
                    .take()
                    .map(|started| now.saturating_duration_since(started).as_millis() as u64);
                if let Some(last) = self.marks.last_mut() {
                    last.exit_code = exit_code;
                    last.duration_ms = duration_ms;
                } else {
                    self.marks.push(PtyCommandMark {
                        line,
                        exit_code,
                        duration_ms,
                    });
                }
            }
        }
    }

    pub fn marks(&self) -> &[PtyCommandMark] {
        &self.marks
    }

    pub fn clear(&mut self) {
        self.marks.clear();
        self.active_command_started = None;
    }

    /// Finds the previous (`delta < 0`) or next (`delta > 0`) prompt line relative to `current_line`.
    pub fn adjacent_prompt_line(&self, current_line: i32, delta: i32) -> Option<i32> {
        if delta < 0 {
            self.marks
                .iter()
                .rev()
                .find(|m| m.line < current_line)
                .map(|m| m.line)
        } else if delta > 0 {
            self.marks
                .iter()
                .find(|m| m.line > current_line)
                .map(|m| m.line)
        } else {
            None
        }
    }
}

/// Lightweight fallback heuristic for locating shell prompt lines when OSC 133 hooks are absent.
pub fn looks_like_shell_prompt(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return false;
    }
    trimmed.starts_with("$ ")
        || trimmed.starts_with("% ")
        || trimmed.starts_with("❯ ")
        || trimmed.starts_with("➜ ")
        || trimmed.contains(" $ ")
        || trimmed.contains(" % ")
        || trimmed.contains(" ❯ ")
        || trimmed.ends_with(" $")
        || trimmed.ends_with(" %")
        || trimmed.ends_with(" ❯")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn scanner_parses_bel_and_st_and_split_chunks() {
        let mut scanner = Osc133Scanner::new();
        let mut events = Vec::new();
        scanner.feed(b"hello \x1b]133;A\x07world \x1b]133;", &mut events);
        scanner.feed(b"C\x1b\\output\x1b]133;D;127\x07", &mut events);
        assert_eq!(
            events,
            vec![
                Osc133Event::PromptStart,
                Osc133Event::CommandExecuted,
                Osc133Event::CommandFinished {
                    exit_code: Some(127)
                }
            ]
        );
    }

    #[test]
    fn tracker_records_exit_codes_duration_and_jumps_prompts() {
        let mut tracker = CommandMarkTracker::default();
        let t0 = Instant::now();
        tracker.record(Osc133Event::PromptStart, -20, t0);
        tracker.record(Osc133Event::CommandExecuted, -20, t0);
        tracker.record(
            Osc133Event::CommandFinished { exit_code: Some(0) },
            -18,
            t0 + Duration::from_millis(45),
        );
        tracker.record(Osc133Event::PromptStart, -5, t0 + Duration::from_millis(50));
        tracker.record(
            Osc133Event::CommandExecuted,
            -5,
            t0 + Duration::from_millis(50),
        );
        tracker.record(
            Osc133Event::CommandFinished { exit_code: Some(1) },
            -2,
            t0 + Duration::from_millis(100),
        );

        assert_eq!(tracker.marks().len(), 2);
        assert_eq!(tracker.marks()[0].exit_code, Some(0));
        assert_eq!(tracker.marks()[0].duration_ms, Some(45));
        assert_eq!(tracker.marks()[1].exit_code, Some(1));
        assert_eq!(tracker.marks()[1].duration_ms, Some(50));

        assert_eq!(tracker.adjacent_prompt_line(0, -1), Some(-5));
        assert_eq!(tracker.adjacent_prompt_line(-5, -1), Some(-20));
        assert_eq!(tracker.adjacent_prompt_line(-20, -1), None);
        assert_eq!(tracker.adjacent_prompt_line(-20, 1), Some(-5));
        assert_eq!(tracker.adjacent_prompt_line(-5, 1), None);
    }
}
