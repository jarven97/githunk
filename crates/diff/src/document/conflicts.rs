use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffConflictResolution {
    Current,
    Incoming,
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffConflictBlock {
    pub current_lines: Vec<String>,
    pub incoming_lines: Vec<String>,
    pub base_lines: Option<Vec<String>>,
}

/// Parses Git conflict markers (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>`)
/// into structured [`DiffConflictBlock`] entries.
pub fn parse_conflict_blocks(text: &str) -> Vec<DiffConflictBlock> {
    enum Phase {
        Outside,
        Current,
        Base,
        Incoming,
    }

    let mut blocks = Vec::new();
    let mut phase = Phase::Outside;
    let mut current_lines = Vec::new();
    let mut base_lines: Option<Vec<String>> = None;
    let mut incoming_lines = Vec::new();

    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        match phase {
            Phase::Outside => {
                if line.starts_with("<<<<<<<") {
                    current_lines.clear();
                    base_lines = None;
                    incoming_lines.clear();
                    phase = Phase::Current;
                }
            }
            Phase::Current => {
                if line.starts_with("|||||||") {
                    base_lines = Some(Vec::new());
                    phase = Phase::Base;
                } else if line.starts_with("=======") {
                    phase = Phase::Incoming;
                } else {
                    current_lines.push(line.to_owned());
                }
            }
            Phase::Base => {
                if line.starts_with("=======") {
                    phase = Phase::Incoming;
                } else if let Some(base) = base_lines.as_mut() {
                    base.push(line.to_owned());
                }
            }
            Phase::Incoming => {
                if line.starts_with(">>>>>>>") {
                    blocks.push(DiffConflictBlock {
                        current_lines: std::mem::take(&mut current_lines),
                        incoming_lines: std::mem::take(&mut incoming_lines),
                        base_lines: base_lines.take(),
                    });
                    phase = Phase::Outside;
                } else {
                    incoming_lines.push(line.to_owned());
                }
            }
        }
    }
    blocks
}

/// Rebuilds conflict-free text if every block in `text` has a resolution.
pub fn resolve_conflict_text(
    text: &str,
    resolutions: &[Option<DiffConflictResolution>],
) -> Option<String> {
    enum Phase {
        Outside,
        Current,
        Base,
        Incoming,
    }

    let mut out: Vec<String> = Vec::new();
    let mut phase = Phase::Outside;
    let mut block_ix = 0usize;
    let mut current_lines = Vec::new();
    let mut incoming_lines = Vec::new();

    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        match phase {
            Phase::Outside => {
                if line.starts_with("<<<<<<<") {
                    current_lines.clear();
                    incoming_lines.clear();
                    phase = Phase::Current;
                } else {
                    out.push(line.to_owned());
                }
            }
            Phase::Current => {
                if line.starts_with("|||||||") {
                    phase = Phase::Base;
                } else if line.starts_with("=======") {
                    phase = Phase::Incoming;
                } else {
                    current_lines.push(line.to_owned());
                }
            }
            Phase::Base => {
                if line.starts_with("=======") {
                    phase = Phase::Incoming;
                }
            }
            Phase::Incoming => {
                if line.starts_with(">>>>>>>") {
                    let choice = (*resolutions.get(block_ix)?)?;
                    match choice {
                        DiffConflictResolution::Current => {
                            out.extend(std::mem::take(&mut current_lines));
                        }
                        DiffConflictResolution::Incoming => {
                            out.extend(std::mem::take(&mut incoming_lines));
                        }
                        DiffConflictResolution::Both => {
                            out.extend(std::mem::take(&mut current_lines));
                            out.extend(std::mem::take(&mut incoming_lines));
                        }
                    }
                    block_ix += 1;
                    phase = Phase::Outside;
                } else {
                    incoming_lines.push(line.to_owned());
                }
            }
        }
    }

    if !matches!(phase, Phase::Outside) {
        return None;
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') && !joined.is_empty() {
        joined.push('\n');
    }
    Some(joined)
}
