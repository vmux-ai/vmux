use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::model::{ExtensionModel, ExtensionTabSnapshot, ExtensionWindowId};
use super::VirtualExtensionWindow;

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

#[derive(SystemParam)]
pub(super) struct VirtualWindowTabsAccess<'w, 's> {
    tabs: Query<
        'w,
        's,
        (
            Entity,
            &'static ExtensionWindowId,
            &'static mut VirtualWindowTabs,
        ),
        With<VirtualExtensionWindow>,
    >,
}

impl VirtualWindowTabsAccess<'_, '_> {
    pub(super) fn claimed_except(
        &self,
        exclude_window_id: i32,
        exclude_entities: &HashSet<Entity>,
    ) -> HashSet<i32> {
        self.tabs
            .iter()
            .filter(|(entity, wid, _)| {
                wid.0 != exclude_window_id && !exclude_entities.contains(entity)
            })
            .flat_map(|(_, _, tabs)| tabs.0.iter().copied())
            .collect()
    }

    pub(super) fn refresh(
        &mut self,
        entity: Entity,
        window_id: i32,
        urls: &[String],
        has_popup: bool,
        model: &ExtensionModel,
        claimed: &mut HashSet<i32>,
    ) -> bool {
        let Ok((_, _, mut tabs)) = self.tabs.get_mut(entity) else {
            return false;
        };
        tabs.0
            .retain(|id| model.tabs.iter().any(|tab| tab.id == *id));
        claimed.extend(tabs.0.iter().copied());
        for tab in &model.tabs {
            if tab.window_id == window_id && !claimed.contains(&tab.id) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        for url in urls.iter().skip(usize::from(has_popup)) {
            if let Some(tab) = model.tabs.iter().find(|tab| {
                !claimed.contains(&tab.id)
                    && !tabs.1.contains(&tab.id)
                    && WindowUrlMatch(url).same_document(&tab.url)
            }) {
                tabs.0.push(tab.id);
                claimed.insert(tab.id);
            }
        }
        tabs.0.sort_unstable();
        tabs.0.dedup();
        true
    }

    pub(super) fn snapshots(
        &self,
        entity: Entity,
        model: &ExtensionModel,
    ) -> Vec<ExtensionTabSnapshot> {
        let Ok((_, _, tabs)) = self.tabs.get(entity) else {
            return Vec::new();
        };
        let mut snapshots = Vec::new();
        for id in &tabs.0 {
            if let Some(tab) = model.tabs.iter().find(|tab| tab.id == *id) {
                snapshots.push(tab.clone());
            }
        }
        snapshots
    }

    pub(super) fn tab_ids(&self, entity: Entity) -> Vec<i32> {
        self.tabs
            .get(entity)
            .map_or_else(|_| Vec::new(), |(_, _, tabs)| tabs.0.clone())
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CloseExtensionWindowRequest {
    pub window_id: Option<i32>,
    pub tab_ids: Vec<i32>,
    pub urls: Vec<String>,
}

const MAX_CREATE_URLS: usize = 16;

pub(super) struct CreateUrlList<'a>(pub(super) &'a str);

impl CreateUrlList<'_> {
    pub(super) fn parse(&self, raw: Option<&Value>) -> Result<Vec<String>, ExtensionApiError> {
        match raw {
            Some(Value::String(url)) => Ok(vec![self.resolve(url)?]),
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
                    urls.push(self.resolve(url)?);
                }
                Ok(urls)
            }
            None => Ok(Vec::new()),
            Some(_) => Err(ExtensionApiError::new(
                "invalid_arguments",
                "window URL is invalid",
            )),
        }
    }

    fn resolve(&self, url: &str) -> Result<String, ExtensionApiError> {
        let parsed = url::Url::parse(url)
            .or_else(|_| url::Url::parse(&format!("chrome-extension://{}/", self.0))?.join(url));
        let parsed =
            parsed.map_err(|_| ExtensionApiError::new("invalid_url", "window URL is invalid"))?;
        match parsed.scheme() {
            "http" | "https" => {}
            "chrome-extension" if parsed.host_str() == Some(self.0) => {}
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
