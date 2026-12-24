use std::collections::HashSet;

use bevy::prelude::*;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

use super::super::model::ExtensionWindowId;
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

pub(super) type VirtualWindowTabsQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ExtensionWindowId,
        &'static mut VirtualWindowTabs,
    ),
    With<VirtualExtensionWindow>,
>;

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
