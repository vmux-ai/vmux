use std::error::Error;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::Result;

use super::quality::{PngSurface, StepExpect};
use super::session::{CheckedDemoToolCall, DemoSession, DemoToolCall};

pub(crate) struct DemoExpectVerifier<'a> {
    pub session: &'a mut DemoSession,
    pub expect: &'a StepExpect,
    pub label: &'a str,
}

impl TryFrom<DemoExpectVerifier<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(verifier: DemoExpectVerifier<'_>) -> Result<Self> {
        let DemoExpectVerifier {
            session,
            expect,
            label,
        } = verifier;
        let layout_txt = String::try_from(CheckedDemoToolCall(session, "read_layout", json!({})))?;
        let snap: Value = serde_json::from_str(&layout_txt)?;
        let snapshot_expect = SnapshotExpect::try_from((expect, &snap, label))?;
        if bool::from(expect) {
            let (is_err, dom_txt) =
                <(bool, String)>::try_from(DemoToolCall(session, "browser_snapshot", json!({})))?;
            if is_err && dom_txt.contains("no browser page to snapshot") {
                eprintln!(
                    "  [note] [{label}] skipping browser_snapshot check on native vmux_page surface"
                );
            } else if is_err {
                let preview: String = dom_txt.chars().take(240).collect();
                return Err(format!("demo MCP tool 'browser_snapshot' failed: {preview}").into());
            } else {
                let dom_snap: Value = serde_json::from_str(&dom_txt)?;
                <()>::try_from(SnapshotExpectCheck {
                    expect: &snapshot_expect,
                    snap: &dom_snap,
                    label,
                })?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub(crate) struct SnapshotExpect {
    #[serde(default)]
    pub dom_contains: Vec<String>,
    #[serde(default)]
    pub dom_absent: Vec<String>,
    #[serde(default)]
    pub roles_present: Vec<String>,
}

pub(crate) struct SnapshotExpectCheck<'a> {
    pub expect: &'a SnapshotExpect,
    pub snap: &'a Value,
    pub label: &'a str,
}

impl TryFrom<SnapshotExpectCheck<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(check: SnapshotExpectCheck<'_>) -> Result<Self> {
        let SnapshotExpectCheck {
            expect,
            snap,
            label,
        } = check;
        if expect.dom_contains.is_empty()
            && expect.dom_absent.is_empty()
            && expect.roles_present.is_empty()
        {
            return Ok(());
        }
        let mut texts = Vec::new();
        let mut roles = Vec::new();
        if let Some(title) = snap.get("title").and_then(Value::as_str) {
            texts.push(title.to_ascii_lowercase());
        }
        if let Some(url) = snap.get("url").and_then(Value::as_str) {
            texts.push(url.to_ascii_lowercase());
        }
        if let Some(nodes) = snap.get("nodes").and_then(Value::as_array) {
            for node in nodes {
                for field in ["name", "text", "value"] {
                    if let Some(v) = node.get(field).and_then(Value::as_str)
                        && !v.trim().is_empty()
                    {
                        texts.push(v.to_ascii_lowercase());
                    }
                }
                if let Some(role) = node.get("role").and_then(Value::as_str) {
                    roles.push(role.to_ascii_lowercase());
                }
            }
        }
        for needle in &expect.dom_contains {
            let low = needle.to_ascii_lowercase();
            if !texts.iter().any(|text| text.contains(&low)) {
                return Err(format!(
                    "[{label}] QA expect failed: DOM snapshot missing text '{needle}'"
                )
                .into());
            }
        }
        for forbidden in &expect.dom_absent {
            let low = forbidden.to_ascii_lowercase();
            if texts.iter().any(|text| text.contains(&low)) {
                return Err(format!(
                    "[{label}] QA expect failed: DOM snapshot contains forbidden text '{forbidden}'"
                )
                .into());
            }
        }
        for wanted in &expect.roles_present {
            let low = wanted.to_ascii_lowercase();
            if !roles.iter().any(|role| role == &low) {
                return Err(format!(
                    "[{label}] QA expect failed: DOM snapshot missing ARIA role '{wanted}'"
                )
                .into());
            }
        }
        Ok(())
    }
}

pub(crate) struct LogAudit<'a>(pub &'a str, pub &'a str);

impl TryFrom<LogAudit<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(LogAudit(text, label): LogAudit<'_>) -> Result<Self> {
        const ERROR_SIGNATURES: &[&str] = &[
            "panicked at ",
            "Uncaught ",
            "CONSOLE(ERROR)",
            "\"level\":\"ERROR\"",
            "API KEY REQUIRED",
        ];
        let mut offenders = Vec::new();
        for (idx, line) in text.lines().enumerate() {
            if ERROR_SIGNATURES.iter().any(|sig| line.contains(sig)) {
                let preview: String = line.chars().take(160).collect();
                offenders.push(format!("L{}: {preview}", idx + 1));
                if offenders.len() >= 5 {
                    break;
                }
            }
        }
        if !offenders.is_empty() {
            return Err(format!(
                "[{label}] runtime log audit found errors:\n  {}",
                offenders.join("\n  ")
            )
            .into());
        }
        Ok(())
    }
}

pub(crate) struct PngDiff<'a> {
    pub baseline: &'a PngSurface,
    pub candidate: &'a PngSurface,
    pub tolerance: u8,
    pub limit: Option<(f32, &'a str)>,
}

impl TryFrom<PngDiff<'_>> for f32 {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(diff: PngDiff<'_>) -> Result<Self> {
        if diff.baseline.width != diff.candidate.width
            || diff.baseline.height != diff.candidate.height
        {
            return Err(format!(
                "visual diff dimension mismatch: baseline {}x{} vs candidate {}x{}",
                diff.baseline.width,
                diff.baseline.height,
                diff.candidate.width,
                diff.candidate.height
            )
            .into());
        }
        let total = diff.baseline.width.saturating_mul(diff.baseline.height);
        let ratio = if total == 0 {
            0.0
        } else {
            let mut changed = 0usize;
            for pixel_idx in 0..total {
                let a = pixel_idx * diff.baseline.channels;
                let b = pixel_idx * diff.candidate.channels;
                let dr = diff.baseline.pixels[a].abs_diff(diff.candidate.pixels[b]);
                let dg = diff.baseline.pixels[a + 1].abs_diff(diff.candidate.pixels[b + 1]);
                let db = diff.baseline.pixels[a + 2].abs_diff(diff.candidate.pixels[b + 2]);
                if dr.max(dg).max(db) > diff.tolerance {
                    changed += 1;
                }
            }
            changed as f32 / total as f32
        };
        if let Some((max_diff_ratio, label)) = diff.limit
            && ratio > max_diff_ratio
        {
            return Err(format!(
                "[{label}] visual diff {:.2}% exceeds budget {:.2}%",
                ratio * 100.0,
                max_diff_ratio * 100.0
            )
            .into());
        }
        Ok(ratio)
    }
}

pub(crate) struct PngDiffReport<'a> {
    pub existing_bytes: &'a [u8],
    pub candidate: &'a PngSurface,
    pub max_diff_ratio: Option<f32>,
    pub label: &'a str,
}

impl TryFrom<PngDiffReport<'_>> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(report: PngDiffReport<'_>) -> Result<Self> {
        let PngDiffReport {
            existing_bytes,
            candidate,
            max_diff_ratio,
            label,
        } = report;
        let Ok(baseline) = PngSurface::try_from(existing_bytes) else {
            return Ok(());
        };
        if let Some(limit) = max_diff_ratio {
            let ratio = f32::try_from(PngDiff {
                baseline: &baseline,
                candidate,
                tolerance: 6,
                limit: Some((limit, label)),
            })?;
            println!("  [visual-diff] {label}: {:.2}%", ratio * 100.0);
        } else if let Ok(ratio) = f32::try_from(PngDiff {
            baseline: &baseline,
            candidate,
            tolerance: 6,
            limit: None,
        }) {
            println!("  [visual-diff] {label}: {:.2}%", ratio * 100.0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshot_expect_verifies_dom_contains_absent_and_aria_roles() {
        let snap = json!({
            "title": "UI Component Library",
            "url": "vmux://ui/",
            "nodes": [
                { "role": "tablist", "name": "Tabs" },
                { "role": "button", "name": "Open Dialog" },
                { "role": "status", "name": "All checks passed" }
            ]
        });
        let ok_expect = SnapshotExpect {
            dom_contains: vec!["open dialog".into(), "all checks passed".into()],
            dom_absent: vec!["api key required".into(), "panic".into()],
            roles_present: vec!["tablist".into(), "button".into()],
        };
        assert!(
            <()>::try_from(SnapshotExpectCheck {
                expect: &ok_expect,
                snap: &snap,
                label: "ui",
            })
            .is_ok()
        );

        let bad_absent = SnapshotExpect {
            dom_absent: vec!["open dialog".into()],
            ..Default::default()
        };
        assert!(
            <()>::try_from(SnapshotExpectCheck {
                expect: &bad_absent,
                snap: &snap,
                label: "ui",
            })
            .is_err()
        );

        let bad_role = SnapshotExpect {
            roles_present: vec!["dialog".into()],
            ..Default::default()
        };
        assert!(
            <()>::try_from(SnapshotExpectCheck {
                expect: &bad_role,
                snap: &snap,
                label: "ui",
            })
            .is_err()
        );
    }

    #[test]
    fn log_audit_flags_runtime_panics_and_console_errors() {
        assert!(<()>::try_from(LogAudit("INFO startup complete\nDEBUG ready", "clean")).is_ok());
        assert!(
            <()>::try_from(LogAudit(
                "INFO boot\nUncaught TypeError: cannot read x",
                "js"
            ))
            .is_err()
        );
        assert!(
            <()>::try_from(LogAudit("thread 'main' panicked at src/lib.rs:42", "rust")).is_err()
        );
    }

    #[test]
    fn png_diff_measures_pixel_change_ratio_and_enforces_budget() {
        let base = PngSurface {
            width: 2,
            height: 2,
            channels: 3,
            pixels: vec![10, 10, 10, 20, 20, 20, 30, 30, 30, 40, 40, 40],
        };
        let same = PngSurface {
            width: 2,
            height: 2,
            channels: 3,
            pixels: vec![10, 10, 10, 21, 20, 20, 30, 30, 30, 40, 40, 40],
        };
        let changed = PngSurface {
            width: 2,
            height: 2,
            channels: 3,
            pixels: vec![250, 10, 10, 20, 20, 20, 30, 30, 30, 40, 40, 40],
        };
        assert_eq!(
            f32::try_from(PngDiff {
                baseline: &base,
                candidate: &same,
                tolerance: 6,
                limit: Some((0.01, "same")),
            })
            .unwrap(),
            0.0
        );
        assert!(
            f32::try_from(PngDiff {
                baseline: &base,
                candidate: &changed,
                tolerance: 6,
                limit: Some((0.10, "changed")),
            })
            .is_err()
        );
    }
}
