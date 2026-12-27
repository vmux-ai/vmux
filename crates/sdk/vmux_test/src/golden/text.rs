use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use bevy_ecs::message::Message;
use bevy_ecs::prelude::{Component, Entity};

use super::{GoldenError, GoldenMode};

const CONTEXT_LINES: usize = 2;
const MAX_LCS_CELLS: usize = 250_000;
const MAX_GOLDEN_TEXT_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GoldenTextDiff {
    pub passed: bool,
    pub unified_diff: String,
    pub changed_lines: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct GoldenTextDiffRequest {
    pub target: Entity,
    pub actual: String,
    pub expected: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GoldenTextDiffOutcome {
    pub report: GoldenTextDiff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldenTextCheck {
    pub path: PathBuf,
    pub updated: bool,
    pub diff: GoldenTextDiff,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffTag {
    Context,
    Removed,
    Added,
}

#[derive(Clone, Copy)]
struct DiffLine<'a> {
    tag: DiffTag,
    line: &'a str,
}

#[derive(Clone, Copy)]
struct LineOpsBuilder;

impl<'a> From<(&[&'a str], &[&'a str], &mut Vec<DiffLine<'a>>)> for LineOpsBuilder {
    fn from((expected, actual, ops): (&[&'a str], &[&'a str], &mut Vec<DiffLine<'a>>)) -> Self {
        let rows = expected.len();
        let cols = actual.len();
        if rows.saturating_mul(cols) <= MAX_LCS_CELLS {
            let width = cols + 1;
            let mut dp = vec![0u32; (rows + 1) * width];
            for r in (0..rows).rev() {
                for c in (0..cols).rev() {
                    dp[r * width + c] = if expected[r] == actual[c] {
                        dp[(r + 1) * width + c + 1] + 1
                    } else {
                        dp[(r + 1) * width + c].max(dp[r * width + c + 1])
                    };
                }
            }
            let mut r = 0usize;
            let mut c = 0usize;
            while r < rows && c < cols {
                if expected[r] == actual[c] {
                    ops.push(DiffLine {
                        tag: DiffTag::Context,
                        line: expected[r],
                    });
                    r += 1;
                    c += 1;
                } else if dp[(r + 1) * width + c] >= dp[r * width + c + 1] {
                    ops.push(DiffLine {
                        tag: DiffTag::Removed,
                        line: expected[r],
                    });
                    r += 1;
                } else {
                    ops.push(DiffLine {
                        tag: DiffTag::Added,
                        line: actual[c],
                    });
                    c += 1;
                }
            }
            while r < rows {
                ops.push(DiffLine {
                    tag: DiffTag::Removed,
                    line: expected[r],
                });
                r += 1;
            }
            while c < cols {
                ops.push(DiffLine {
                    tag: DiffTag::Added,
                    line: actual[c],
                });
                c += 1;
            }
            return Self;
        }
        let shared = rows.min(cols);
        for idx in 0..shared {
            if expected[idx] == actual[idx] {
                ops.push(DiffLine {
                    tag: DiffTag::Context,
                    line: expected[idx],
                });
            } else {
                ops.push(DiffLine {
                    tag: DiffTag::Removed,
                    line: expected[idx],
                });
                ops.push(DiffLine {
                    tag: DiffTag::Added,
                    line: actual[idx],
                });
            }
        }
        for line in &expected[shared..] {
            ops.push(DiffLine {
                tag: DiffTag::Removed,
                line,
            });
        }
        for line in &actual[shared..] {
            ops.push(DiffLine {
                tag: DiffTag::Added,
                line,
            });
        }
        Self
    }
}

impl From<(&str, &str)> for GoldenTextDiff {
    fn from((actual, expected): (&str, &str)) -> Self {
        if actual == expected {
            return Self {
                passed: true,
                unified_diff: String::new(),
                changed_lines: 0,
            };
        }
        let expected_lines: Vec<&str> = expected.lines().collect();
        let actual_lines: Vec<&str> = actual.lines().collect();
        let mut ops: Vec<DiffLine<'_>> = Vec::new();
        let _ =
            LineOpsBuilder::from((expected_lines.as_slice(), actual_lines.as_slice(), &mut ops));
        let changed_lines = ops
            .iter()
            .filter(|entry| entry.tag != DiffTag::Context)
            .count()
            .max(1);
        let mut include = vec![false; ops.len()];
        for (idx, entry) in ops.iter().enumerate() {
            if entry.tag != DiffTag::Context {
                let start = idx.saturating_sub(CONTEXT_LINES);
                let end = (idx + CONTEXT_LINES + 1).min(ops.len());
                for slot in &mut include[start..end] {
                    *slot = true;
                }
            }
        }
        let mut unified_diff = String::from("--- expected\n+++ actual\n");
        let mut idx = 0usize;
        let mut exp_line = 1usize;
        let mut act_line = 1usize;
        while idx < ops.len() {
            if !include[idx] {
                exp_line += 1;
                act_line += 1;
                idx += 1;
                continue;
            }
            let hunk_start = idx;
            let hunk_exp_start = exp_line;
            let hunk_act_start = act_line;
            let mut hunk_exp_len = 0usize;
            let mut hunk_act_len = 0usize;
            while idx < ops.len() && include[idx] {
                match ops[idx].tag {
                    DiffTag::Context => {
                        hunk_exp_len += 1;
                        hunk_act_len += 1;
                        exp_line += 1;
                        act_line += 1;
                    }
                    DiffTag::Removed => {
                        hunk_exp_len += 1;
                        exp_line += 1;
                    }
                    DiffTag::Added => {
                        hunk_act_len += 1;
                        act_line += 1;
                    }
                }
                idx += 1;
            }
            let _ = writeln!(
                unified_diff,
                "@@ -{hunk_exp_start},{hunk_exp_len} +{hunk_act_start},{hunk_act_len} @@"
            );
            for entry in &ops[hunk_start..idx] {
                let prefix = match entry.tag {
                    DiffTag::Context => ' ',
                    DiffTag::Removed => '-',
                    DiffTag::Added => '+',
                };
                let _ = writeln!(unified_diff, "{prefix}{}", entry.line);
            }
        }
        if ops.is_empty() || !include.iter().any(|&flag| flag) {
            let _ = writeln!(unified_diff, "@@ -1,1 +1,1 @@\n-{expected:?}\n+{actual:?}");
        }
        Self {
            passed: false,
            unified_diff,
            changed_lines,
        }
    }
}

impl TryFrom<(&Path, &str, GoldenMode)> for GoldenTextCheck {
    type Error = GoldenError;

    fn try_from((path, actual, mode): (&Path, &str, GoldenMode)) -> Result<Self, Self::Error> {
        match mode {
            GoldenMode::Update => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent).map_err(|error| GoldenError::Io {
                        path: parent.to_path_buf(),
                        message: error.to_string(),
                    })?;
                }
                let mut file = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(path)
                    .map_err(|error| GoldenError::Io {
                        path: path.to_path_buf(),
                        message: error.to_string(),
                    })?;
                file.write_all(actual.as_bytes())
                    .map_err(|error| GoldenError::Io {
                        path: path.to_path_buf(),
                        message: error.to_string(),
                    })?;
                Ok(Self {
                    path: path.to_path_buf(),
                    updated: true,
                    diff: GoldenTextDiff {
                        passed: true,
                        unified_diff: String::new(),
                        changed_lines: 0,
                    },
                })
            }
            GoldenMode::Verify => {
                if !path.exists() {
                    return Err(GoldenError::MissingGolden {
                        path: path.to_path_buf(),
                    });
                }
                let file =
                    OpenOptions::new()
                        .read(true)
                        .open(path)
                        .map_err(|error| GoldenError::Io {
                            path: path.to_path_buf(),
                            message: error.to_string(),
                        })?;
                let mut expected = String::new();
                file.take(MAX_GOLDEN_TEXT_BYTES)
                    .read_to_string(&mut expected)
                    .map_err(|error| GoldenError::Io {
                        path: path.to_path_buf(),
                        message: error.to_string(),
                    })?;
                let diff = GoldenTextDiff::from((actual, expected.as_str()));
                if !diff.passed {
                    return Err(GoldenError::TextMismatch {
                        path: path.to_path_buf(),
                        diff,
                    });
                }
                Ok(Self {
                    path: path.to_path_buf(),
                    updated: false,
                    diff,
                })
            }
        }
    }
}
