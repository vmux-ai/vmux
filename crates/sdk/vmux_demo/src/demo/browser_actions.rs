use std::collections::BTreeSet;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Result;

use super::quality::SegmentKind;
use super::session::{DemoPageActions, DemoSession};
use super::spec::{DemoSpec, StepSpec};

pub(crate) struct SnapshotNodePicker<'a>(pub &'a Value);

impl SnapshotNodePicker<'_> {
    pub(crate) fn find_input(&self, match_text: Option<&str>) -> Option<u64> {
        let nodes = self.0.get("nodes")?.as_array()?;
        let needle = match_text.map(str::to_ascii_lowercase);
        let is_input_role = |role: &str| {
            matches!(
                role.to_ascii_lowercase().as_str(),
                "textbox" | "searchbox" | "combobox" | "textarea" | "input"
            )
        };
        if let Some(ref needle) = needle
            && let Some(node) = nodes.iter().find(|node| {
                let role = node.get("role").and_then(Value::as_str).unwrap_or("");
                let name = node.get("name").and_then(Value::as_str).unwrap_or("");
                is_input_role(role) && name.to_ascii_lowercase().contains(needle)
            })
        {
            return node.get("ref").and_then(Value::as_u64);
        }
        nodes
            .iter()
            .find(|node| {
                let role = node.get("role").and_then(Value::as_str).unwrap_or("");
                is_input_role(role)
            })
            .and_then(|node| node.get("ref").and_then(Value::as_u64))
    }

    pub(crate) fn find_clickable(
        &self,
        match_text: &str,
        role_filter: Option<&str>,
    ) -> Option<(u64, bool)> {
        let nodes = self.0.get("nodes")?.as_array()?;
        let needle = match_text.trim().to_ascii_lowercase();
        let wanted_role = role_filter.map(|r| r.trim().to_ascii_lowercase());
        let matches_node = |node: &Value, require_role: bool| {
            let role = node.get("role").and_then(Value::as_str).unwrap_or("");
            let name = node.get("name").and_then(Value::as_str).unwrap_or("");
            let role_ok = !require_role
                || wanted_role
                    .as_deref()
                    .is_none_or(|wanted| role.to_ascii_lowercase() == wanted);
            role_ok && name.to_ascii_lowercase().contains(&needle)
        };
        for require_role in [true, false] {
            if !require_role && wanted_role.is_none() {
                continue;
            }
            if let Some(node) = nodes.iter().find(|node| {
                matches_node(node, require_role)
                    && node
                        .get("inViewport")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
            }) && let Some(r) = node.get("ref").and_then(Value::as_u64)
            {
                return Some((r, true));
            }
            if let Some(node) = nodes.iter().find(|node| matches_node(node, require_role))
                && let Some(r) = node.get("ref").and_then(Value::as_u64)
            {
                return Some((r, false));
            }
        }
        None
    }
}

pub(crate) struct DemoBrowserActions<'a> {
    pub session: &'a mut DemoSession,
    pub step: &'a StepSpec,
}

impl DemoBrowserActions<'_> {
    pub(crate) fn run(&mut self, hold: Duration) -> Result<SegmentKind> {
        match self.step.action.as_str() {
            "browser_fill" => self.run_fill(hold),
            "browser_click" => self.run_click(hold),
            "browser_scroll" => self.run_scroll(hold),
            "browser_key" => DemoKeyAction {
                session: self.session,
                step: self.step,
            }
            .run(hold),
            other => Err(format!("unknown browser step action '{other}'").into()),
        }
    }

    fn run_fill(&mut self, hold: Duration) -> Result<SegmentKind> {
        let value = self
            .step
            .value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("browser_fill step requires non-empty value")?;
        let mut target_ref = None;
        for _ in 0..30 {
            if let Ok((false, txt)) = self.session.call("browser_snapshot", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some(found) =
                    SnapshotNodePicker(&snap).find_input(self.step.match_text.as_deref())
            {
                target_ref = Some(found);
                break;
            }
            thread::sleep(Duration::from_millis(400));
        }
        let node_ref = target_ref.ok_or("browser_fill could not find an input in snapshot")?;
        let (err, txt) = self.session.call(
            "browser_fill",
            json!({ "ref": node_ref, "value": value, "submit": self.step.submit }),
        )?;
        if err {
            return Err(format!("browser_fill failed: {txt}").into());
        }
        let _ = self.session.wait_settled(10.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    fn run_click(&mut self, hold: Duration) -> Result<SegmentKind> {
        let match_text = self
            .step
            .match_text
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("browser_click step requires non-empty match_text")?;
        let mut target_ref = None;
        for _ in 0..32 {
            if let Ok((false, txt)) = self.session.call("browser_snapshot", json!({}))
                && let Ok(snap) = serde_json::from_str::<Value>(&txt)
                && let Some((found, in_viewport)) =
                    SnapshotNodePicker(&snap).find_clickable(match_text, self.step.role.as_deref())
            {
                if in_viewport {
                    target_ref = Some(found);
                    break;
                }
                let _ = self.session.call("browser_scroll", json!({ "delta": 380 }));
            }
            thread::sleep(Duration::from_millis(450));
        }
        let node_ref = target_ref.ok_or_else(|| {
            format!("browser_click could not find element matching '{match_text}' in snapshot")
        })?;
        let (err, txt) = self
            .session
            .call("browser_click", json!({ "ref": node_ref }))?;
        if err {
            return Err(format!("browser_click failed: {txt}").into());
        }
        thread::sleep(Duration::from_millis(900));
        let _ = self.session.wait_settled(14.0);
        let _ = DemoPageActions {
            session: self.session,
        }
        .wait_pane_painted((0.20, 0.14, 0.98, 0.95), 10.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }

    fn run_scroll(&mut self, hold: Duration) -> Result<SegmentKind> {
        let args = if let Some(to) = self.step.scroll_to.as_deref() {
            json!({ "to": to })
        } else if let Some(delta) = self.step.scroll_delta {
            json!({ "delta": delta })
        } else {
            return Err("browser_scroll step requires scroll_delta or scroll_to".into());
        };
        let (err, txt) = self.session.call("browser_scroll", args)?;
        if err {
            return Err(format!("browser_scroll failed: {txt}").into());
        }
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }
}

pub(crate) struct DemoKeyAction<'a> {
    pub session: &'a mut DemoSession,
    pub step: &'a StepSpec,
}

impl DemoKeyAction<'_> {
    pub(crate) fn run(&mut self, hold: Duration) -> Result<SegmentKind> {
        let key = self
            .step
            .key
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .ok_or("browser_key step requires non-empty key")?;
        let (err, txt) = self.session.call("browser_key", json!({ "key": key }))?;
        if err {
            return Err(format!("browser_key failed: {txt}").into());
        }
        let _ = self.session.wait_settled(8.0);
        thread::sleep(hold);
        Ok(SegmentKind::Action)
    }
}

pub(crate) struct BrowserStepValidator<'a> {
    pub step: &'a StepSpec,
    pub slug: &'a str,
}

impl BrowserStepValidator<'_> {
    pub(crate) fn validate(self, step_num: usize, errors: &mut Vec<String>) {
        let step = self.step;
        let slug = self.slug;
        match step.action.as_str() {
            "browser_fill" if step.value.as_deref().is_none_or(|v| v.trim().is_empty()) => {
                errors.push(format!(
                    "[{slug}] step {step_num} browser_fill requires value"
                ));
            }
            "browser_click"
                if step
                    .match_text
                    .as_deref()
                    .is_none_or(|v| v.trim().is_empty()) =>
            {
                errors.push(format!(
                    "[{slug}] step {step_num} browser_click requires match_text"
                ));
            }
            "browser_scroll" if step.scroll_delta.is_none() && step.scroll_to.is_none() => {
                errors.push(format!(
                    "[{slug}] step {step_num} browser_scroll requires scroll_delta or scroll_to"
                ));
            }
            "browser_key" if step.key.as_deref().is_none_or(|v| v.trim().is_empty()) => {
                errors.push(format!("[{slug}] step {step_num} browser_key requires key"));
            }
            _ => {}
        }
    }
}

pub(crate) struct DemoScenarioRules<'a> {
    pub demo: &'a DemoSpec,
    pub urls: &'a [&'a str],
}

impl DemoScenarioRules<'_> {
    pub(crate) fn validate(self, actions: &BTreeSet<&str>, errors: &mut Vec<String>) {
        let demo = self.demo;
        let urls = self.urls;
        let slug = demo.slug.as_str();
        if slug == "containers"
            && (!demo.boot_vm || !urls.iter().any(|u| u.contains("127.0.0.1:8080")))
        {
            errors.push("[containers] requires boot_vm and live 127.0.0.1:8080".into());
        }
        if slug == "shopping" && !urls.iter().any(|u| u.contains("/shop/buy-")) {
            errors.push("[shopping] requires real product buy/checkout URL".into());
        }
        if slug == "layout" {
            for req in ["create_space", "add_tab", "open_in_new_stack"] {
                if !actions.contains(req) {
                    errors.push(format!("[layout] missing '{req}' action"));
                }
            }
        }
        if slug == "browser" {
            for req in ["browser_fill", "browser_click"] {
                if !actions.contains(req) {
                    errors.push(format!("[browser] missing interactive '{req}' action"));
                }
            }
        }
        if slug != "bookmarks" && !demo.bookmarks.is_empty() {
            errors.push(format!(
                "[{slug}] seeds arbitrary bookmarks; keep default vmux:// pins clean"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_picker_matches_start_input_and_dropdown_or_result_links() {
        let snap = json!({
            "url": "https://duckduckgo.com/?q=Kyoto",
            "title": "Kyoto at DuckDuckGo",
            "nodes": [
                { "ref": 1, "role": "textbox", "name": "Type / for commands or @ for files", "inViewport": true },
                { "ref": 2, "role": "button", "name": "Search DuckDuckGo for Kyoto", "inViewport": true },
                { "ref": 7, "role": "link", "name": "Kyoto - Wikipedia", "inViewport": true },
                { "ref": 9, "role": "link", "name": "Kyoto Travel Guide", "inViewport": false }
            ]
        });
        let picker = SnapshotNodePicker(&snap);
        assert_eq!(picker.find_input(None), Some(1));
        assert_eq!(picker.find_clickable("duckduckgo", None), Some((2, true)));
        assert_eq!(
            picker.find_clickable("wikipedia", Some("link")),
            Some((7, true))
        );
        assert_eq!(
            picker.find_clickable("travel guide", Some("link")),
            Some((9, false))
        );
        assert_eq!(picker.find_clickable("missing", None), None);
    }
}
