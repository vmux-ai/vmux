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

    pub fn navigate_url(&self) -> Option<&str> {
        let first = self.pages.first()?;
        (first.kind == "browser" && is_http_url(&first.url)).then_some(first.url.as_str())
    }

    pub fn build(&self, original: &Value) -> Result<Value> {
        if self.pages.is_empty() {
            return Err("At least one page URL is required to stage a screenshot layout".into());
        }
        if let Some(anchored) = self.build_anchored(original) {
            return Ok(anchored);
        }
        let existing = original
            .get("tabs")
            .and_then(Value::as_array)
            .ok_or("Layout snapshot is missing 'tabs' array")?;
        let mut tabs = Vec::with_capacity(existing.len() + 1);
        for mut tab in existing.iter().cloned() {
            if let Some(obj) = tab.as_object_mut() {
                obj.insert("is_active".to_owned(), Value::Bool(false));
            }
            tabs.push(tab);
        }
        let root = fallback_root(self.arrangement, &self.pages);
        tabs.push(json!({ "name": STAGED_TAB_NAME, "is_active": true, "root": root }));
        Ok(json!({ "tabs": tabs, "focused": {} }))
    }

    fn build_anchored(&self, original: &Value) -> Option<Value> {
        let pane_id = original.pointer("/focused/pane").and_then(Value::as_str)?;
        let tabs = original.get("tabs").and_then(Value::as_array)?;
        let idx = tabs
            .iter()
            .position(|t| t.get("is_active").and_then(Value::as_bool) == Some(true))?;
        let mut anchor = find_pane(&tabs[idx]["root"], pane_id)?.clone();
        if let Some(obj) = anchor.as_object_mut() {
            obj.insert("is_zoomed".to_owned(), Value::Bool(false));
        }
        let (children, weights) = anchor_children(
            self.arrangement,
            self.navigate_url().is_some(),
            &self.pages,
            anchor,
        );
        let mut root = json!({ "kind": "split", "direction": "row", "flex_weights": weights, "children": children });
        if let Some(id) = tabs[idx].pointer("/root/id").and_then(Value::as_str)
            && let Some(obj) = root.as_object_mut()
        {
            obj.insert("id".to_owned(), Value::String(id.to_owned()));
        }
        let mut next = original.clone();
        next["tabs"][idx]["root"] = root;
        Some(next)
    }
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn anchor_url(snapshot: &Value) -> Option<String> {
    let pane_id = snapshot.pointer("/focused/pane").and_then(Value::as_str)?;
    let anchor = find_pane(&active_tab(snapshot)?["root"], pane_id)?;
    anchor
        .pointer("/stacks/0/url")
        .and_then(Value::as_str)
        .filter(|url| is_http_url(url))
        .map(str::to_owned)
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn is_loading(snapshot: &Value) -> bool {
    active_tab(snapshot).is_some_and(|tab| node_loading(&tab["root"]))
}

fn pane(page: &StagePage) -> Value {
    json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": page.url, "kind": page.kind }] })
}

fn anchor_children(
    arrangement: StageArrangement,
    navigates_first: bool,
    pages: &[StagePage],
    anchor: Value,
) -> (Vec<Value>, Vec<f32>) {
    let mut children = vec![anchor];
    if navigates_first {
        let rest = &pages[1..];
        if arrangement == StageArrangement::PrimaryWithColumn && rest.len() == 2 {
            children.push(json!({
                "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0],
                "children": [pane(&rest[0]), pane(&rest[1])],
            }));
            return (children, vec![1.15, 1.0]);
        }
        children.extend(rest.iter().map(pane));
        let weights = vec![1.0; children.len()];
        return (children, weights);
    }
    if pages.len() == 1 {
        let mut target = pane(&pages[0]);
        if let Some(obj) = target.as_object_mut() {
            obj.insert("is_zoomed".to_owned(), Value::Bool(true));
        }
        children.push(target);
        return (children, vec![1.0, 1.0]);
    }
    children.extend(pages.iter().map(pane));
    let mut weights = vec![1.0; children.len()];
    weights[0] = 0.0;
    (children, weights)
}

fn fallback_root(arrangement: StageArrangement, pages: &[StagePage]) -> Value {
    if arrangement == StageArrangement::PrimaryWithColumn && pages.len() == 3 {
        return json!({
            "kind": "split", "direction": "row", "flex_weights": [1.2, 1.0],
            "children": [
                pane(&pages[0]),
                { "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0], "children": [pane(&pages[1]), pane(&pages[2])] },
            ],
        });
    }
    let children: Vec<Value> = pages.iter().map(pane).collect();
    let weights = vec![1.0; children.len()];
    json!({ "kind": "split", "direction": "row", "flex_weights": weights, "children": children })
}

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[cfg(any(target_os = "macos", test))]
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

#[cfg(any(target_os = "macos", test))]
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
