use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::Result;

use super::quality::SegmentKind;
use super::session::DemoSession;
use super::spec::StepSpec;

pub(crate) struct DemoKnowledgeActions<'a> {
    pub session: &'a mut DemoSession,
    pub step: &'a StepSpec,
}

impl DemoKnowledgeActions<'_> {
    pub(crate) fn run(&mut self, hold: Duration) -> Result<SegmentKind> {
        match self.step.action.as_str() {
            "write_knowledge" => self.run_write(hold),
            "patch_knowledge" => self.run_patch(hold),
            other => Err(format!("unknown knowledge step action '{other}'").into()),
        }
    }

    fn run_write(&mut self, hold: Duration) -> Result<SegmentKind> {
        let title = self
            .step
            .title
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("write_knowledge step requires title")?;
        let content = self
            .step
            .value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("write_knowledge step requires value")?;
        let mut args = json!({ "title": title, "content": content });
        if let Some(path) = self.step.path.as_deref().filter(|v| !v.trim().is_empty()) {
            args["path"] = json!(path);
        }
        let (err, txt) = self.session.call("write_knowledge", args)?;
        if err {
            return Err(format!("write_knowledge failed: {txt}").into());
        }
        let _ = self.session.wait_settled(12.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    fn run_patch(&mut self, hold: Duration) -> Result<SegmentKind> {
        let path = self
            .step
            .path
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("patch_knowledge step requires path")?;
        let content = self
            .step
            .value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("patch_knowledge step requires value")?;
        let mut args = json!({ "path": path, "content": content });
        if let Some(section) = self
            .step
            .section
            .as_deref()
            .filter(|v| !v.trim().is_empty())
        {
            args["section"] = json!(section);
        }
        if let Some(mode) = self.step.mode.as_deref().filter(|v| !v.trim().is_empty()) {
            args["mode"] = json!(mode);
        }
        let (err, txt) = self.session.call("patch_knowledge", args)?;
        if err {
            return Err(format!("patch_knowledge failed: {txt}").into());
        }
        let _ = self.session.wait_settled(12.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }
}

pub(crate) struct KnowledgeStepValidator<'a>(pub &'a StepSpec);

impl KnowledgeStepValidator<'_> {
    pub(crate) fn validate(self, slug: &str, step_num: usize, errors: &mut Vec<String>) {
        let step = self.0;
        match step.action.as_str() {
            "write_knowledge" => {
                if step.title.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    errors.push(format!(
                        "[{slug}] step {step_num} write_knowledge requires title"
                    ));
                }
                if step.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    errors.push(format!(
                        "[{slug}] step {step_num} write_knowledge requires value"
                    ));
                }
            }
            "patch_knowledge" => {
                if step.path.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    errors.push(format!(
                        "[{slug}] step {step_num} patch_knowledge requires path"
                    ));
                }
                if step.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    errors.push(format!(
                        "[{slug}] step {step_num} patch_knowledge requires value"
                    ));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knowledge_step_validator_checks_required_fields() {
        let mut errors = Vec::new();
        let bad_write = StepSpec {
            action: "write_knowledge".into(),
            ..Default::default()
        };
        KnowledgeStepValidator(&bad_write).validate("demo", 1, &mut errors);
        assert_eq!(errors.len(), 2);

        errors.clear();
        let good_patch = StepSpec {
            action: "patch_knowledge".into(),
            path: Some("projects/kyoto.md".into()),
            value: Some("- Verified opening hours".into()),
            ..Default::default()
        };
        KnowledgeStepValidator(&good_patch).validate("demo", 2, &mut errors);
        assert!(errors.is_empty());
    }
}
