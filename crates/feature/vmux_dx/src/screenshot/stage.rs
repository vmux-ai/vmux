use serde_json::{Value, json};
use vmux_ecs::cli::CliInvocation;

use crate::Result;
use crate::screenshot::preset::{StageArrangement, StagePage};

pub const STAGED_TAB_NAME: &str = "Studio Screenshot";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedLayout {
    pub arrangement: StageArrangement,
    pub pages: Vec<StagePage>,
}

impl StagedLayout {
    pub fn parse_explicit_pages(invocation: &CliInvocation) -> Result<Option<Vec<StagePage>>> {
        let Some(raw) = invocation.value("page") else {
            return Ok(None);
        };
        let mut pages = Vec::new();
        for item in raw
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            pages.push(StagePage::parse_spec(item)?);
        }
        if pages.is_empty() {
            return Err("Page URL list must not be empty".into());
        }
        Ok(Some(pages))
    }

    pub fn pane(page: &StagePage) -> Value {
        json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": page.url, "kind": page.kind }] })
    }

    pub fn navigate_url(&self) -> Option<&str> {
        let first = self.pages.first()?;
        (first.kind == "browser" && is_http_url(&first.url)).then_some(first.url.as_str())
    }

    pub fn anchor_url(snapshot: &Value) -> Option<String> {
        let pane_id = snapshot.pointer("/focused/pane").and_then(Value::as_str)?;
        let anchor = find_pane(&active_tab(snapshot)?["root"], pane_id)?;
        anchor
            .pointer("/stacks/0/url")
            .and_then(Value::as_str)
            .filter(|url| is_http_url(url))
            .map(str::to_owned)
    }

    pub fn is_loading(snapshot: &Value) -> bool {
        active_tab(snapshot).is_some_and(|tab| node_loading(&tab["root"]))
    }

    pub fn build(&self, original: &Value) -> Result<Value> {
        if self.pages.is_empty() {
            return Err("At least one page URL is required to stage a screenshot layout".into());
        }
        if let Some(pane_id) = original.pointer("/focused/pane").and_then(Value::as_str)
            && let Some(tabs) = original.get("tabs").and_then(Value::as_array)
            && let Some(idx) = tabs
                .iter()
                .position(|t| t.get("is_active").and_then(Value::as_bool) == Some(true))
            && let Some(mut anchor) = find_pane(&tabs[idx]["root"], pane_id).cloned()
        {
            if let Some(obj) = anchor.as_object_mut() {
                obj.insert("is_zoomed".to_owned(), Value::Bool(false));
            }
            let (children, weights) = self.anchor_children(anchor);
            let mut root = json!({ "kind": "split", "direction": "row", "flex_weights": weights, "children": children });
            if let Some(id) = tabs[idx].pointer("/root/id").and_then(Value::as_str)
                && let Some(obj) = root.as_object_mut()
            {
                obj.insert("id".to_owned(), Value::String(id.to_owned()));
            }
            let mut next = original.clone();
            next["tabs"][idx]["root"] = root;
            return Ok(next);
        }
        let existing = original
            .get("tabs")
            .and_then(Value::as_array)
            .ok_or("Layout snapshot is missing 'tabs' array")?;
        let mut tabs: Vec<Value> = existing
            .iter()
            .cloned()
            .map(|mut tab| {
                if let Some(obj) = tab.as_object_mut() {
                    obj.insert("is_active".to_owned(), Value::Bool(false));
                }
                tab
            })
            .collect();
        let root = self.fallback_root();
        tabs.push(json!({ "name": STAGED_TAB_NAME, "is_active": true, "root": root }));
        Ok(json!({ "tabs": tabs, "focused": {} }))
    }

    fn anchor_children(&self, anchor: Value) -> (Vec<Value>, Vec<f32>) {
        let mut children = vec![anchor];
        if self.navigate_url().is_some() {
            let rest = &self.pages[1..];
            if self.arrangement == StageArrangement::PrimaryWithColumn && rest.len() == 2 {
                children.push(json!({
                    "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0],
                    "children": [Self::pane(&rest[0]), Self::pane(&rest[1])],
                }));
                return (children, vec![1.15, 1.0]);
            }
            children.extend(rest.iter().map(Self::pane));
            let weights = vec![1.0; children.len()];
            return (children, weights);
        }
        if self.pages.len() == 1 {
            let mut target = Self::pane(&self.pages[0]);
            if let Some(obj) = target.as_object_mut() {
                obj.insert("is_zoomed".to_owned(), Value::Bool(true));
            }
            children.push(target);
            return (children, vec![1.0, 1.0]);
        }
        children.extend(self.pages.iter().map(Self::pane));
        let mut weights = vec![1.0; children.len()];
        weights[0] = 0.0;
        (children, weights)
    }

    fn fallback_root(&self) -> Value {
        if self.arrangement == StageArrangement::PrimaryWithColumn && self.pages.len() == 3 {
            return json!({
                "kind": "split", "direction": "row", "flex_weights": [1.2, 1.0],
                "children": [
                    Self::pane(&self.pages[0]),
                    { "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0], "children": [Self::pane(&self.pages[1]), Self::pane(&self.pages[2])] },
                ],
            });
        }
        let children: Vec<Value> = self.pages.iter().map(Self::pane).collect();
        let weights = vec![1.0; children.len()];
        json!({ "kind": "split", "direction": "row", "flex_weights": weights, "children": children })
    }
}

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn active_tab(snapshot: &Value) -> Option<&Value> {
    let tabs = snapshot.get("tabs")?.as_array()?;
    tabs.iter()
        .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
        .or_else(|| tabs.last())
}

fn find_pane<'a>(node: &'a Value, pane_id: &str) -> Option<&'a Value> {
    match node.get("kind").and_then(Value::as_str) {
        Some("pane") => (node.get("id").and_then(Value::as_str) == Some(pane_id)).then_some(node),
        Some("split") => node
            .get("children")
            .and_then(Value::as_array)?
            .iter()
            .find_map(|child| find_pane(child, pane_id)),
        _ => None,
    }
}

fn node_loading(node: &Value) -> bool {
    match node.get("kind").and_then(Value::as_str) {
        Some("pane") => node
            .get("stacks")
            .and_then(Value::as_array)
            .is_some_and(|stacks| {
                stacks
                    .iter()
                    .any(|stack| stack.get("is_loading").and_then(Value::as_bool) == Some(true))
            }),
        Some("split") => node
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|children| children.iter().any(node_loading)),
        _ => false,
    }
}
