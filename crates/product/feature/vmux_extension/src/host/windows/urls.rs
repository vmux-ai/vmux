use std::collections::HashSet;

use bevy_ecs::prelude::*;
use serde_json::{Map, Value};

use crate::protocol::ExtensionApiError;

use super::super::model::{ExtensionModel, ExtensionTabSnapshot};
use super::VirtualWindows;

#[derive(Component, Clone, Debug)]
pub(super) struct VirtualWindowUrls(pub(super) Vec<String>);

pub(super) struct WindowUrlMatch<'a>(pub(super) &'a str);

impl WindowUrlMatch<'_> {
    pub(super) fn same_document(&self, actual: &str) -> bool {
        let (Ok(mut expected), Ok(mut actual)) = (url::Url::parse(self.0), url::Url::parse(actual))
        else {
            return self.0 == actual;
        };
        expected.set_fragment(None);
        actual.set_fragment(None);
        expected == actual
    }

    pub(super) fn page_matches(&self, actual: &str) -> bool {
        if self.same_document(actual) {
            return true;
        }
        let (Ok(expected), Ok(actual)) = (url::Url::parse(self.0), url::Url::parse(actual)) else {
            return false;
        };
        expected.scheme() == "chrome-extension"
            && expected.scheme() == actual.scheme()
            && expected.host_str() == actual.host_str()
            && expected.path() == actual.path()
    }
}

#[derive(Component, Clone, Debug, Default)]
pub(super) struct VirtualWindowTabs(pub(super) Vec<i32>, pub(super) HashSet<i32>);

pub(super) struct VirtualWindowTabView<'a>(pub(super) &'a VirtualWindowTabs);

impl VirtualWindowTabView<'_> {
    pub(super) fn snapshots(&self, model: &ExtensionModel) -> Vec<ExtensionTabSnapshot> {
        let mut tabs = Vec::new();
        for id in &self.0.0 {
            if let Some(tab) = model.tabs.iter().find(|tab| tab.id == *id) {
                tabs.push(tab.clone());
            }
        }
        tabs
    }
}

pub(super) struct VirtualWindowTabSync<'a>(pub(super) &'a mut VirtualWindowTabs);

impl VirtualWindowTabSync<'_> {
    pub(super) fn refresh(
        &mut self,
        window_id: i32,
        urls: &[String],
        has_popup: bool,
        model: &ExtensionModel,
        claimed: &mut HashSet<i32>,
    ) {
        self.0
            .0
            .retain(|id| model.tabs.iter().any(|tab| tab.id == *id));
        claimed.extend(self.0.0.iter().copied());
        for tab in &model.tabs {
            if tab.window_id == window_id && !claimed.contains(&tab.id) {
                self.0.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        for url in urls.iter().skip(usize::from(has_popup)) {
            if let Some(tab) = model.tabs.iter().find(|tab| {
                !claimed.contains(&tab.id)
                    && !self.0.1.contains(&tab.id)
                    && WindowUrlMatch(url).same_document(&tab.url)
            }) {
                self.0.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        self.0.0.sort_unstable();
        self.0.0.dedup();
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CloseExtensionWindowRequest {
    pub window_id: Option<i32>,
    pub tab_ids: Vec<i32>,
    pub urls: Vec<String>,
}

pub(super) struct CloseWindowMatch<'a>(pub(super) &'a CloseExtensionWindowRequest);

impl CloseWindowMatch<'_> {
    pub(super) fn matches_document(&self, actual: &str) -> bool {
        self.0
            .urls
            .iter()
            .any(|expected| WindowUrlMatch(expected).same_document(actual))
    }

    pub(super) fn matches_page(&self, actual: &str) -> bool {
        self.0
            .urls
            .iter()
            .any(|expected| WindowUrlMatch(expected).page_matches(actual))
    }
}

const MAX_CREATE_URLS: usize = 16;

impl VirtualWindows<'_, '_> {
    pub(super) fn parse_create_urls(
        fields: &Map<String, Value>,
        extension_id: &str,
    ) -> Result<Vec<String>, ExtensionApiError> {
        match fields.get("url") {
            Some(Value::String(url)) => Ok(vec![Self::resolve_create_url(url, extension_id)?]),
            Some(Value::Array(values)) => {
                if values.len() > MAX_CREATE_URLS {
                    return Err(ExtensionApiError::new(
                        "invalid_arguments",
                        "too many window URLs",
                    ));
                }
                let mut urls = Vec::with_capacity(values.len());
                for value in values {
                    let Some(url) = value.as_str() else {
                        return Err(ExtensionApiError::new(
                            "invalid_arguments",
                            "window URL is invalid",
                        ));
                    };
                    urls.push(Self::resolve_create_url(url, extension_id)?);
                }
                Ok(urls)
            }
            Some(_) => Err(ExtensionApiError::new(
                "invalid_arguments",
                "window URL is invalid",
            )),
            None => Ok(Vec::new()),
        }
    }

    fn resolve_create_url(url: &str, extension_id: &str) -> Result<String, ExtensionApiError> {
        let parsed = url::Url::parse(url).or_else(|_| {
            url::Url::parse(&format!("chrome-extension://{extension_id}/"))?.join(url)
        });
        let parsed =
            parsed.map_err(|_| ExtensionApiError::new("invalid_url", "window URL is invalid"))?;
        match parsed.scheme() {
            "http" | "https" => {}
            "chrome-extension" if parsed.host_str() == Some(extension_id) => {}
            _ => {
                return Err(ExtensionApiError::new(
                    "invalid_url",
                    "window URL uses an unsupported scheme",
                ));
            }
        }
        Ok(parsed.to_string())
    }
}
