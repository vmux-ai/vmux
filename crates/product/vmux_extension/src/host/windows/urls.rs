use std::collections::HashSet;

use bevy_ecs::prelude::*;
use serde_json::Value;

use crate::protocol::ExtensionApiError;

#[derive(Component, Clone, Debug)]
pub(crate) struct VirtualWindowUrls(pub(crate) Vec<String>);

pub(crate) struct SameDocumentUrl<'a>(pub(crate) &'a str, pub(crate) &'a str);

impl From<SameDocumentUrl<'_>> for bool {
    fn from(SameDocumentUrl(expected, actual): SameDocumentUrl<'_>) -> Self {
        let (Ok(mut expected), Ok(mut actual)) =
            (url::Url::parse(expected), url::Url::parse(actual))
        else {
            return expected == actual;
        };
        expected.set_fragment(None);
        actual.set_fragment(None);
        expected == actual
    }
}

pub(crate) struct MatchingPageUrl<'a>(pub(crate) &'a str, pub(crate) &'a str);

impl From<MatchingPageUrl<'_>> for bool {
    fn from(MatchingPageUrl(expected, actual): MatchingPageUrl<'_>) -> Self {
        if bool::from(SameDocumentUrl(expected, actual)) {
            return true;
        }
        let (Ok(expected), Ok(actual)) = (url::Url::parse(expected), url::Url::parse(actual))
        else {
            return false;
        };
        expected.scheme() == "chrome-extension"
            && expected.scheme() == actual.scheme()
            && expected.host_str() == actual.host_str()
            && expected.path() == actual.path()
    }
}

#[derive(Component, Clone, Debug, Default)]
pub(crate) struct VirtualWindowTabs(pub(crate) Vec<i32>, pub(crate) HashSet<i32>);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CloseExtensionWindowRequest {
    pub window_id: Option<i32>,
    pub tab_ids: Vec<i32>,
    pub urls: Vec<String>,
}

const MAX_CREATE_URLS: usize = 16;

pub(super) struct CreateUrlList<'a>(pub(super) &'a str);

struct ResolvedCreateUrl(String);

impl TryFrom<(CreateUrlList<'_>, &str)> for ResolvedCreateUrl {
    type Error = ExtensionApiError;

    fn try_from(
        (CreateUrlList(extension_id), url): (CreateUrlList<'_>, &str),
    ) -> Result<Self, Self::Error> {
        let parsed = url::Url::parse(url).or_else(|_| {
            url::Url::parse(&format!("chrome-extension://{extension_id}/"))?.join(url)
        });
        let parsed = parsed
            .map_err(|_| ExtensionApiError::from(("invalid_url", "window URL is invalid")))?;
        match parsed.scheme() {
            "http" | "https" => {}
            "chrome-extension" if parsed.host_str() == Some(extension_id) => {}
            _ => {
                return Err(ExtensionApiError::from((
                    "invalid_url",
                    "window URL uses an unsupported scheme",
                )));
            }
        }
        Ok(Self(parsed.to_string()))
    }
}

pub(super) struct ParsedCreateUrls(pub(super) Vec<String>);

impl TryFrom<(CreateUrlList<'_>, Option<&Value>)> for ParsedCreateUrls {
    type Error = ExtensionApiError;

    fn try_from((list, raw): (CreateUrlList<'_>, Option<&Value>)) -> Result<Self, Self::Error> {
        match raw {
            Some(Value::String(url)) => Ok(Self(vec![
                ResolvedCreateUrl::try_from((list, url.as_str()))?.0,
            ])),
            Some(Value::Array(values)) => {
                if values.len() > MAX_CREATE_URLS {
                    return Err(ExtensionApiError::from((
                        "invalid_arguments",
                        "too many window URLs",
                    )));
                }
                let mut urls = Vec::with_capacity(values.len());
                for value in values {
                    let Some(url) = value.as_str() else {
                        return Err(ExtensionApiError::from((
                            "invalid_arguments",
                            "window URL is invalid",
                        )));
                    };
                    urls.push(ResolvedCreateUrl::try_from((CreateUrlList(list.0), url))?.0);
                }
                Ok(Self(urls))
            }
            None => Ok(Self(Vec::new())),
            Some(_) => Err(ExtensionApiError::from((
                "invalid_arguments",
                "window URL is invalid",
            ))),
        }
    }
}
