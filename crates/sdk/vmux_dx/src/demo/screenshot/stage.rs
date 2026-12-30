use std::error::Error;

use serde_json::{Value, json};

use crate::Result;
use crate::demo::screenshot::preset::{StageArrangement, StagePage};

pub const STAGED_TAB_NAME: &str = "Studio Screenshot";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedLayout {
    pub arrangement: StageArrangement,
    pub pages: Vec<StagePage>,
}

impl TryFrom<&str> for StagedLayout {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(raw: &str) -> Result<Self> {
        let mut pages = Vec::new();
        for item in raw
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            pages.push(StagePage::try_from(item)?);
        }
        if pages.is_empty() {
            return Err("Page URL list must not be empty".into());
        }
        Ok(Self {
            arrangement: StageArrangement::Row,
            pages,
        })
    }
}

impl<'a> From<&'a StagedLayout> for Option<&'a str> {
    fn from(layout: &'a StagedLayout) -> Self {
        let first = layout.pages.first()?;
        let lower = first.url.trim().to_ascii_lowercase();
        let is_http = lower.starts_with("http://") || lower.starts_with("https://");
        (first.kind == "browser" && is_http).then_some(first.url.as_str())
    }
}

#[derive(Clone, Copy)]
pub(super) struct LayoutSnapshot<'a>(pub(super) &'a Value);

impl From<LayoutSnapshot<'_>> for Option<String> {
    fn from(LayoutSnapshot(value): LayoutSnapshot<'_>) -> Self {
        let pane_id = value.pointer("/focused/pane").and_then(Value::as_str)?;
        let tabs = value.get("tabs")?.as_array()?;
        let active = tabs
            .iter()
            .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .or_else(|| tabs.last())?;
        let mut stack = vec![&active["root"]];
        let mut anchor = None;
        while let Some(node) = stack.pop() {
            match node.get("kind").and_then(Value::as_str) {
                Some("pane") if node.get("id").and_then(Value::as_str) == Some(pane_id) => {
                    anchor = Some(node);
                    break;
                }
                Some("split") => {
                    if let Some(children) = node.get("children").and_then(Value::as_array) {
                        stack.extend(children.iter().rev());
                    }
                }
                _ => {}
            }
        }
        anchor?
            .pointer("/stacks/0/url")
            .and_then(Value::as_str)
            .filter(|url| {
                let lower = url.trim().to_ascii_lowercase();
                lower.starts_with("http://") || lower.starts_with("https://")
            })
            .map(str::to_owned)
    }
}

impl From<LayoutSnapshot<'_>> for bool {
    fn from(LayoutSnapshot(value): LayoutSnapshot<'_>) -> Self {
        let Some(tabs) = value.get("tabs").and_then(Value::as_array) else {
            return false;
        };
        let Some(active) = tabs
            .iter()
            .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .or_else(|| tabs.last())
        else {
            return false;
        };
        let mut stack = vec![&active["root"]];
        while let Some(node) = stack.pop() {
            match node.get("kind").and_then(Value::as_str) {
                Some("pane") => {
                    if node
                        .get("stacks")
                        .and_then(Value::as_array)
                        .is_some_and(|stacks| {
                            stacks.iter().any(|stack| {
                                stack.get("is_loading").and_then(Value::as_bool) == Some(true)
                            })
                        })
                    {
                        return true;
                    }
                }
                Some("split") => {
                    if let Some(children) = node.get("children").and_then(Value::as_array) {
                        stack.extend(children);
                    }
                }
                _ => {}
            }
        }
        false
    }
}

pub(super) struct StageTreeBuilder<'a> {
    pub(super) layout: &'a StagedLayout,
    pub(super) original: &'a Value,
}

impl TryFrom<StageTreeBuilder<'_>> for Value {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(StageTreeBuilder { layout, original }: StageTreeBuilder<'_>) -> Result<Self> {
        if layout.pages.is_empty() {
            return Err("At least one page URL is required to stage a screenshot layout".into());
        }
        let pane = |page: &StagePage| json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": page.url, "kind": page.kind }] });
        let build_tree = |anchor: Option<(bool, Self)>| -> Self {
            if let Some((navigates_first, anchor)) = anchor {
                let mut children = vec![anchor];
                let weights = if navigates_first {
                    let rest = &layout.pages[1..];
                    if layout.arrangement == StageArrangement::PrimaryWithColumn && rest.len() == 2
                    {
                        children.push(json!({
                            "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0],
                            "children": [pane(&rest[0]), pane(&rest[1])],
                        }));
                        vec![1.0f32, 1.0]
                    } else {
                        children.extend(rest.iter().map(pane));
                        vec![1.0f32; children.len()]
                    }
                } else if layout.pages.len() == 1 {
                    let mut target = pane(&layout.pages[0]);
                    if let Some(obj) = target.as_object_mut() {
                        obj.insert("is_zoomed".to_owned(), Self::Bool(true));
                    }
                    children.push(target);
                    vec![1.0f32, 1.0]
                } else {
                    children.extend(layout.pages.iter().map(pane));
                    let mut weights = vec![1.0f32; children.len()];
                    weights[0] = 0.0;
                    weights
                };
                return json!({ "kind": "split", "direction": "row", "flex_weights": weights, "children": children });
            }
            if layout.arrangement == StageArrangement::PrimaryWithColumn && layout.pages.len() == 3
            {
                return json!({
                    "kind": "split", "direction": "row", "flex_weights": [1.0, 1.0],
                    "children": [
                        pane(&layout.pages[0]),
                        { "kind": "split", "direction": "column", "flex_weights": [1.0, 1.0], "children": [pane(&layout.pages[1]), pane(&layout.pages[2])] },
                    ],
                });
            }
            let children: Vec<Self> = layout.pages.iter().map(pane).collect();
            json!({ "kind": "split", "direction": "row", "flex_weights": vec![1.0; children.len()], "children": children })
        };
        if let Some(pane_id) = original.pointer("/focused/pane").and_then(Self::as_str)
            && let Some(tabs) = original.get("tabs").and_then(Self::as_array)
            && let Some(idx) = tabs
                .iter()
                .position(|t| t.get("is_active").and_then(Self::as_bool) == Some(true))
        {
            let mut stack = vec![&tabs[idx]["root"]];
            while let Some(node) = stack.pop() {
                match node.get("kind").and_then(Self::as_str) {
                    Some("pane") if node.get("id").and_then(Self::as_str) == Some(pane_id) => {
                        let mut anchor = node.clone();
                        if let Some(obj) = anchor.as_object_mut() {
                            obj.insert("is_zoomed".to_owned(), Self::Bool(false));
                        }
                        let mut root =
                            build_tree(Some((Option::<&str>::from(layout).is_some(), anchor)));
                        if let Some(id) = tabs[idx].pointer("/root/id").and_then(Self::as_str)
                            && let Some(obj) = root.as_object_mut()
                        {
                            obj.insert("id".to_owned(), Self::String(id.to_owned()));
                        }
                        let mut next = original.clone();
                        next["tabs"][idx]["root"] = root;
                        return Ok(next);
                    }
                    Some("split") => {
                        if let Some(children) = node.get("children").and_then(Self::as_array) {
                            stack.extend(children.iter().rev());
                        }
                    }
                    _ => {}
                }
            }
        }
        let existing = original
            .get("tabs")
            .and_then(Self::as_array)
            .ok_or("Layout snapshot is missing 'tabs' array")?;
        let mut tabs: Vec<Self> = existing
            .iter()
            .cloned()
            .map(|mut tab| {
                if let Some(obj) = tab.as_object_mut() {
                    obj.insert("is_active".to_owned(), Self::Bool(false));
                }
                tab
            })
            .collect();
        tabs.push(json!({ "name": STAGED_TAB_NAME, "is_active": true, "root": build_tree(None) }));
        Ok(json!({ "tabs": tabs, "focused": {} }))
    }
}
