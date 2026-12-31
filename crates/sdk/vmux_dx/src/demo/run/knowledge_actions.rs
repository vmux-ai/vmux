use std::error::Error;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;

use super::quality::SegmentKind;
use super::session::{DemoSession, DemoSettleWait, DemoToolCall};
use super::spec::StepSpec;

pub(crate) struct DemoKnowledgeActions<'a> {
    pub session: &'a mut DemoSession,
    pub step: &'a StepSpec,
}

impl TryFrom<(DemoKnowledgeActions<'_>, Duration)> for SegmentKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((actions, hold): (DemoKnowledgeActions<'_>, Duration)) -> Result<Self> {
        match actions.step.action.as_str() {
            "write_knowledge" => {
                let title = actions
                    .step
                    .title
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or("write_knowledge step requires title")?;
                let content = actions
                    .step
                    .value
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or("write_knowledge step requires value")?;
                let mut args = json!({ "title": title, "content": content });
                if let Some(path) = actions
                    .step
                    .path
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                {
                    args["path"] = json!(path);
                }
                let (err, txt) = <(bool, String)>::try_from(DemoToolCall(
                    actions.session,
                    "write_knowledge",
                    args,
                ))?;
                if err {
                    return Err(format!("write_knowledge failed: {txt}").into());
                }
                let _ = Option::<Value>::from(DemoSettleWait(actions.session, 12.0));
                thread::sleep(hold);
                Ok(Self::Action)
            }
            "patch_knowledge" => {
                let path = actions
                    .step
                    .path
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or("patch_knowledge step requires path")?;
                let content = actions
                    .step
                    .value
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or("patch_knowledge step requires value")?;
                let mut args = json!({ "path": path, "content": content });
                if let Some(section) = actions
                    .step
                    .section
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                {
                    args["section"] = json!(section);
                }
                if let Some(mode) = actions
                    .step
                    .mode
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                {
                    args["mode"] = json!(mode);
                }
                let (err, txt) = <(bool, String)>::try_from(DemoToolCall(
                    actions.session,
                    "patch_knowledge",
                    args,
                ))?;
                if err {
                    return Err(format!("patch_knowledge failed: {txt}").into());
                }
                let _ = Option::<Value>::from(DemoSettleWait(actions.session, 12.0));
                thread::sleep(hold);
                Ok(Self::Action)
            }
            other => Err(format!("unknown knowledge step action '{other}'").into()),
        }
    }
}

pub(crate) struct KnowledgeStepValidator<'a>(pub &'a StepSpec, pub &'a str, pub usize);

impl From<KnowledgeStepValidator<'_>> for Vec<String> {
    fn from(KnowledgeStepValidator(step, slug, step_num): KnowledgeStepValidator<'_>) -> Self {
        let mut errors = Vec::new();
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
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knowledge_step_validator_checks_required_fields() {
        let bad_write = StepSpec {
            action: "write_knowledge".into(),
            ..Default::default()
        };
        let errors = Vec::<String>::from(KnowledgeStepValidator(&bad_write, "demo", 1));
        assert_eq!(errors.len(), 2);

        let good_patch = StepSpec {
            action: "patch_knowledge".into(),
            path: Some("projects/kyoto.md".into()),
            value: Some("- Verified opening hours".into()),
            ..Default::default()
        };
        let errors = Vec::<String>::from(KnowledgeStepValidator(&good_patch, "demo", 2));
        assert!(errors.is_empty());
    }
}
