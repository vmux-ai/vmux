use serde_json::{Value, json};
use vmux_ecs::cli::CliInvocation;

use crate::Result;
use crate::screenshot::preset::ScreenshotPreset;

pub const STAGED_TAB_NAME: &str = "Studio Screenshot";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedLayout {
    pub preset: ScreenshotPreset,
    pub urls: Vec<String>,
}

impl StagedLayout {
    pub fn parse_urls(preset: ScreenshotPreset, invocation: &CliInvocation) -> Result<Vec<String>> {
        if invocation.flag("no-stage") {
            return Ok(Vec::new());
        }
        if let Some(raw) = invocation.value("page") {
            let urls: Vec<String> = raw
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect();
            if urls.is_empty() {
                return Err("Page URL list must not be empty".into());
            }
            return Ok(urls);
        }
        Ok(preset
            .default_stage_urls()
            .iter()
            .map(|url| (*url).to_owned())
            .collect())
    }

    pub fn stack_kind(url: &str) -> &'static str {
        let trimmed = url.trim().to_ascii_lowercase();
        if trimmed == "vmux://terminal" || trimmed.starts_with("vmux://terminal/") {
            "terminal"
        } else {
            "browser"
        }
    }

    pub fn pane(url: &str) -> Value {
        json!({
            "kind": "pane",
            "stacks": [{
                "url": url,
                "kind": Self::stack_kind(url),
            }],
        })
    }

    pub fn build(&self, original: &Value) -> Result<Value> {
        if self.urls.is_empty() {
            return Err("At least one page URL is required to stage a screenshot layout".into());
        }
        let existing_tabs = original
            .get("tabs")
            .and_then(Value::as_array)
            .ok_or("Layout snapshot is missing 'tabs' array")?;
        let mut tabs = Vec::with_capacity(existing_tabs.len() + 1);
        for tab in existing_tabs {
            let mut cloned = tab.clone();
            if let Some(obj) = cloned.as_object_mut() {
                obj.insert("is_active".to_owned(), Value::Bool(false));
            }
            tabs.push(cloned);
        }
        tabs.push(json!({
            "name": STAGED_TAB_NAME,
            "is_active": true,
            "root": self.root_node(),
        }));
        Ok(json!({
            "tabs": tabs,
            "focused": {},
        }))
    }

    fn root_node(&self) -> Value {
        if self.preset == ScreenshotPreset::LayoutPanes && self.urls.len() == 3 {
            return json!({
                "kind": "split",
                "direction": "row",
                "flex_weights": [1.2, 1.0],
                "children": [
                    Self::pane(&self.urls[0]),
                    {
                        "kind": "split",
                        "direction": "column",
                        "flex_weights": [1.0, 1.0],
                        "children": [Self::pane(&self.urls[1]), Self::pane(&self.urls[2])],
                    },
                ],
            });
        }
        let children: Vec<Value> = self.urls.iter().map(|url| Self::pane(url)).collect();
        let weights: Vec<f32> = vec![1.0; children.len()];
        json!({
            "kind": "split",
            "direction": "row",
            "flex_weights": weights,
            "children": children,
        })
    }
}
