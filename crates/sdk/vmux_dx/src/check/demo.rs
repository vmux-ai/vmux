use vmux_path::BoundedFile;

use super::{CheckDemoRequest, GateStatus};

const MAX_RON_BYTES: u64 = 16 * 1024 * 1024;

pub(super) struct DemoValidation {
    pub(super) status: GateStatus,
    pub(super) summary: String,
    pub(super) details: Vec<String>,
}

impl From<&CheckDemoRequest> for DemoValidation {
    fn from(request: &CheckDemoRequest) -> Self {
        let spec_path = request
            .spec
            .clone()
            .unwrap_or_else(|| request.root.join("website/demo-scenarios.ron"));
        let demos_path = request
            .demos_ron
            .clone()
            .unwrap_or_else(|| request.root.join("website/demos.ron"));
        let mut details = Vec::new();
        let mut checked = 0usize;
        for (label, path) in [("demo-scenarios", spec_path), ("demos", demos_path)] {
            if !path.is_file() {
                details.push(format!("{label}: missing file {}", path.display()));
                continue;
            }
            match BoundedFile::read_following_symlinks_to_string(&path, MAX_RON_BYTES) {
                Ok(source) => {
                    let parsed: std::result::Result<ron::Value, ron::error::SpannedError> =
                        ron::Options::default()
                            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
                            .from_str(&source);
                    match parsed {
                        Ok(_) => checked += 1,
                        Err(error) => {
                            details.push(format!("{label} ({}): {error}", path.display()));
                        }
                    }
                }
                Err(error) => {
                    details.push(format!("{label} ({}): {error}", path.display()));
                }
            }
        }
        if !details.is_empty() {
            return Self {
                status: if request.warn_only {
                    GateStatus::Passed
                } else {
                    GateStatus::Failed
                },
                summary: format!("demo validation found {} issue(s)", details.len()),
                details,
            };
        }
        Self {
            status: GateStatus::Passed,
            summary: format!("validated {checked} declarative demo RON manifest(s)"),
            details,
        }
    }
}
