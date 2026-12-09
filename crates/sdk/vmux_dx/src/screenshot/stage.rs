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
        let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("page") else {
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
        (first.kind == "browser" && StageTreeBuilder::is_http_url(&first.url))
            .then_some(first.url.as_str())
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
        let root = StageTreeBuilder {
            arrangement: self.arrangement,
            pages: &self.pages,
        }
        .fallback_root();
        tabs.push(json!({ "name": STAGED_TAB_NAME, "is_active": true, "root": root }));
        Ok(json!({ "tabs": tabs, "focused": {} }))
    }

    fn build_anchored(&self, original: &Value) -> Option<Value> {
        let pane_id = original.pointer("/focused/pane").and_then(Value::as_str)?;
        let tabs = original.get("tabs").and_then(Value::as_array)?;
        let idx = tabs
            .iter()
            .position(|t| t.get("is_active").and_then(Value::as_bool) == Some(true))?;
        let mut anchor = LayoutSnapshot(&tabs[idx]["root"])
            .find_pane(pane_id)?
            .clone();
        if let Some(obj) = anchor.as_object_mut() {
            obj.insert("is_zoomed".to_owned(), Value::Bool(false));
        }
        let (children, weights) = StageTreeBuilder {
            arrangement: self.arrangement,
            pages: &self.pages,
        }
        .anchor_children(self.navigate_url().is_some(), anchor);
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

#[derive(Clone, Copy)]
pub(super) struct LayoutSnapshot<'a>(pub(super) &'a Value);

impl<'a> LayoutSnapshot<'a> {
    #[cfg(any(target_os = "macos", test))]
    pub(super) fn anchor_url(self) -> Option<String> {
        let pane_id = self.0.pointer("/focused/pane").and_then(Value::as_str)?;
        let anchor = Self(&self.active_tab()?["root"]).find_pane(pane_id)?;
        anchor
            .pointer("/stacks/0/url")
            .and_then(Value::as_str)
            .filter(|url| StageTreeBuilder::is_http_url(url))
            .map(str::to_owned)
    }

    #[cfg(any(target_os = "macos", test))]
    pub(super) fn is_loading(self) -> bool {
        self.active_tab()
            .is_some_and(|tab| Self(&tab["root"]).node_loading())
    }

    #[cfg(any(target_os = "macos", test))]
    fn active_tab(self) -> Option<&'a Value> {
        let tabs = self.0.get("tabs")?.as_array()?;
        tabs.iter()
            .find(|tab| tab.get("is_active").and_then(Value::as_bool) == Some(true))
            .or_else(|| tabs.last())
    }

    fn find_pane(self, pane_id: &str) -> Option<&'a Value> {
        match self.0.get("kind").and_then(Value::as_str) {
            Some("pane") => {
                (self.0.get("id").and_then(Value::as_str) == Some(pane_id)).then_some(self.0)
            }
            Some("split") => self
                .0
                .get("children")
                .and_then(Value::as_array)?
                .iter()
                .find_map(|child| Self(child).find_pane(pane_id)),
            _ => None,
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn node_loading(self) -> bool {
        match self.0.get("kind").and_then(Value::as_str) {
            Some("pane") => self
                .0
                .get("stacks")
                .and_then(Value::as_array)
                .is_some_and(|stacks| {
                    stacks
                        .iter()
                        .any(|stack| stack.get("is_loading").and_then(Value::as_bool) == Some(true))
                }),
            Some("split") => self
                .0
                .get("children")
                .and_then(Value::as_array)
                .is_some_and(|children| children.iter().any(|child| Self(child).node_loading())),
            _ => false,
        }
    }
}

struct StageTreeBuilder<'a> {
    arrangement: StageArrangement,
    pages: &'a [StagePage],
}

impl StageTreeBuilder<'_> {
    fn pane(page: &StagePage) -> Value {
        json!({ "kind": "pane", "is_zoomed": false, "stacks": [{ "url": page.url, "kind": page.kind }] })
    }

    fn is_http_url(url: &str) -> bool {
        let lower = url.trim().to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://")
    }

    fn anchor_children(&self, navigates_first: bool, anchor: Value) -> (Vec<Value>, Vec<f32>) {
        let mut children = vec![anchor];
        if navigates_first {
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
