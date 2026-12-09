use crate::match_pattern::ExtensionMatchPattern;
use crate::protocol::{ApiRequest, ExtensionApiError};
use serde_json::Value;

use super::bridge::BridgeAuthorization;
use super::model::{ExtensionModel, ExtensionTabSnapshot};
use super::windows::WINDOW_ID_CURRENT;

pub(crate) struct ExtensionTabs<'a> {
    model: &'a ExtensionModel,
}

impl<'a> From<&'a ExtensionModel> for ExtensionTabs<'a> {
    fn from(model: &'a ExtensionModel) -> Self {
        Self { model }
    }
}

impl ExtensionTabs<'_> {
    pub(crate) fn dispatch(
        &self,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        match request.method.as_str() {
            "query" => Ok(self.query(request, authorization)),
            "get" => self.get(request, authorization),
            method => Err(ExtensionApiError::new(
                "unsupported_api",
                format!("tabs.{method} is not supported"),
            )),
        }
    }

    fn query(&self, request: &ApiRequest, authorization: &BridgeAuthorization) -> Value {
        let filter = TabFilter::from_options(request.argument(0));
        let mut matched = Vec::new();
        for tab in &self.model.tabs {
            if filter.matches(tab, self.focused_window(), request, authorization) {
                matched.push(tab.clone().disclosed_value(
                    tab.window_id,
                    tab.index,
                    request,
                    authorization,
                ));
            }
        }
        Value::Array(matched)
    }

    fn get(
        &self,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> Result<Value, ExtensionApiError> {
        let id = request
            .argument(0)
            .and_then(Value::as_i64)
            .and_then(|id| i32::try_from(id).ok());
        let Some(id) = id else {
            return Err(ExtensionApiError::new(
                "invalid_argument",
                "tabs.get needs a tab id",
            ));
        };
        let Some(tab) = self.model.tabs.iter().find(|tab| tab.id == id) else {
            return Err(ExtensionApiError::new(
                "no_such_tab",
                format!("No tab with id: {id}."),
            ));
        };
        Ok(tab
            .clone()
            .disclosed_value(tab.window_id, tab.index, request, authorization))
    }

    fn focused_window(&self) -> Option<i32> {
        for window in &self.model.windows {
            if window.focused {
                return Some(window.id);
            }
        }
        self.model.windows.first().map(|window| window.id)
    }
}

struct TabFilter {
    unsatisfiable: bool,
    active: Option<bool>,
    pinned: Option<bool>,
    highlighted: Option<bool>,
    status: Option<String>,
    window_id: Option<i32>,
    index: Option<u32>,
    current_window: bool,
    urls: Option<UrlFilter>,
}

struct UrlFilter {
    patterns: Vec<String>,
}

impl From<&Value> for UrlFilter {
    fn from(url: &Value) -> Self {
        let mut patterns = Vec::new();
        match url {
            Value::String(single) => patterns.push(single.clone()),
            Value::Array(many) => {
                for entry in many {
                    if let Some(pattern) = entry.as_str() {
                        patterns.push(pattern.to_string());
                    }
                }
            }
            _ => {}
        }
        Self { patterns }
    }
}

impl UrlFilter {
    fn matches(&self, url: &str) -> bool {
        for pattern in &self.patterns {
            if let Ok(parsed) = ExtensionMatchPattern::parse(pattern) {
                if url::Url::parse(url).is_ok_and(|url| parsed.matches(&url)) {
                    return true;
                }
                continue;
            }
            if Self::glob(pattern, url) {
                return true;
            }
        }
        false
    }

    fn glob(pattern: &str, value: &str) -> bool {
        let starts_with_wildcard = pattern.starts_with('*');
        let ends_with_wildcard = pattern.ends_with('*');
        let parts = pattern
            .split('*')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return starts_with_wildcard || value.is_empty();
        }
        let mut offset = 0;
        for (index, part) in parts.iter().enumerate() {
            let first = index == 0;
            let last = index + 1 == parts.len();
            if first && !starts_with_wildcard {
                if !value.starts_with(part) {
                    return false;
                }
                offset = part.len();
                continue;
            }
            let Some(tail) = value.get(offset..) else {
                return false;
            };
            if last && !ends_with_wildcard {
                return tail.ends_with(part);
            }
            let Some(found) = tail.find(part) else {
                return false;
            };
            offset += found + part.len();
        }
        ends_with_wildcard || offset == value.len()
    }
}

impl TabFilter {
    fn from_options(options: Option<&Value>) -> Self {
        let Some(options) = options.and_then(Value::as_object) else {
            return Self::everything();
        };
        let read_bool = |key: &str| options.get(key).and_then(Value::as_bool);
        let parsed_window = options
            .get("windowId")
            .and_then(Value::as_i64)
            .map(i32::try_from)
            .transpose();
        let parsed_index = options
            .get("index")
            .and_then(Value::as_u64)
            .map(u32::try_from)
            .transpose();
        let (Ok(requested_window), Ok(requested_index)) = (parsed_window, parsed_index) else {
            return Self {
                unsatisfiable: true,
                ..Self::everything()
            };
        };
        let current_window = read_bool("currentWindow").unwrap_or_default()
            || read_bool("lastFocusedWindow").unwrap_or_default()
            || requested_window == Some(WINDOW_ID_CURRENT);
        Self {
            unsatisfiable: false,
            active: read_bool("active"),
            pinned: read_bool("pinned"),
            highlighted: read_bool("highlighted"),
            status: options
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_string),
            window_id: requested_window.filter(|id| *id != WINDOW_ID_CURRENT),
            index: requested_index,
            current_window,
            urls: options.get("url").map(UrlFilter::from),
        }
    }

    fn everything() -> Self {
        Self {
            unsatisfiable: false,
            active: None,
            pinned: None,
            highlighted: None,
            status: None,
            window_id: None,
            index: None,
            current_window: false,
            urls: None,
        }
    }

    fn matches(
        &self,
        tab: &ExtensionTabSnapshot,
        focused_window: Option<i32>,
        request: &ApiRequest,
        authorization: &BridgeAuthorization,
    ) -> bool {
        if self.unsatisfiable {
            return false;
        }
        if self.active.is_some_and(|active| active != tab.active) {
            return false;
        }
        if self.pinned.is_some_and(|pinned| pinned != tab.pinned) {
            return false;
        }
        if self
            .highlighted
            .is_some_and(|highlighted| highlighted != tab.highlighted)
        {
            return false;
        }
        if self
            .status
            .as_ref()
            .is_some_and(|status| status != &tab.status)
        {
            return false;
        }
        if self.window_id.is_some_and(|id| id != tab.window_id) {
            return false;
        }
        if self.index.is_some_and(|index| index != tab.index) {
            return false;
        }
        if self.current_window && focused_window.is_some_and(|focused| focused != tab.window_id) {
            return false;
        }
        let Some(urls) = &self.urls else {
            return true;
        };
        if !tab.can_disclose_url(request, authorization) {
            return false;
        }
        urls.matches(&tab.url)
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::ExtensionWindowSnapshot;
    use super::*;
    use crate::protocol::ExtensionCallerContext;
    use serde_json::json;
    use std::collections::HashSet;

    impl ExtensionModel {
        fn fixture() -> Self {
            Self {
                windows: vec![
                    ExtensionWindowSnapshot {
                        id: 1,
                        focused: false,
                        left: 0,
                        top: 0,
                        width: 800,
                        height: 600,
                        incognito: false,
                        window_type: "normal".into(),
                        state: "normal".into(),
                        always_on_top: false,
                    },
                    ExtensionWindowSnapshot {
                        id: 2,
                        focused: true,
                        left: 0,
                        top: 0,
                        width: 800,
                        height: 600,
                        incognito: false,
                        window_type: "normal".into(),
                        state: "normal".into(),
                        always_on_top: false,
                    },
                ],
                tabs: vec![
                    ExtensionTabSnapshot::fixture(10, 1, 0, false, "https://example.test/one"),
                    ExtensionTabSnapshot::fixture(11, 2, 0, false, "https://example.test/two"),
                    ExtensionTabSnapshot::fixture(
                        12,
                        2,
                        1,
                        true,
                        "https://accounts.google.com/signin",
                    ),
                ],
            }
        }
    }

    impl ExtensionTabSnapshot {
        fn fixture(id: i32, window_id: i32, index: u32, active: bool, url: &str) -> Self {
            Self {
                id,
                window_id,
                index,
                active,
                highlighted: active,
                pinned: false,
                url: url.into(),
                title: "page".into(),
                status: "complete".into(),
            }
        }
    }

    impl BridgeAuthorization {
        fn fixture() -> Self {
            Self {
                permissions: HashSet::from(["tabs".to_string()]),
                host_permissions: Vec::new(),
                conformance: false,
            }
        }
    }

    impl ExtensionTabs<'_> {
        fn to(method: &str, arguments: Vec<Value>) -> ApiRequest {
            ApiRequest {
                request_id: "1".into(),
                namespace: "tabs".into(),
                method: method.into(),
                arguments: Value::Array(arguments),
                caller_context: ExtensionCallerContext::ServiceWorker {
                    extension_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    context_id: "ctx".into(),
                    url: None,
                },
            }
        }

        fn ids(value: &Value) -> Vec<i64> {
            value
                .as_array()
                .expect("array")
                .iter()
                .map(|tab| tab["id"].as_i64().expect("id"))
                .collect()
        }
    }

    #[test]
    fn the_active_tab_of_the_focused_window_is_the_one_a_content_script_sits_in() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to(
            "query",
            vec![json!({ "active": true, "currentWindow": true })],
        );

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect("query answers");

        assert_eq!(ExtensionTabs::ids(&result), [12]);
    }

    #[test]
    fn a_url_pattern_narrows_the_query_to_the_pages_it_matches() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to(
            "query",
            vec![json!({ "url": ["https://accounts.google.com/*"] })],
        );

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect("query answers");

        assert_eq!(ExtensionTabs::ids(&result), [12]);
    }

    #[test]
    fn a_scheme_chrome_patterns_cannot_express_still_narrows_the_query() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to(
            "query",
            vec![json!({ "url": "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup/*" })],
        );

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect("query answers");

        assert_eq!(ExtensionTabs::ids(&result), [] as [i64; 0]);
    }

    #[test]
    fn getting_a_tab_the_model_does_not_hold_fails_the_way_chrome_fails() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to("get", vec![json!(1)]);

        let error = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect_err("no such tab");

        assert_eq!(error.message, "No tab with id: 1.");
    }

    #[test]
    fn the_current_window_sentinel_is_not_a_window_id() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to("query", vec![json!({ "active": true, "windowId": -2 })]);

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect("query answers");

        assert_eq!(ExtensionTabs::ids(&result), [12]);
    }

    #[test]
    fn an_id_too_large_for_a_tab_is_refused_rather_than_truncated() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to("get", vec![json!(4294967306i64)]);

        let error = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect_err("out of range");

        assert_eq!(error.code, "invalid_argument");
    }

    #[test]
    fn an_extension_without_the_tabs_permission_is_told_no_url() {
        let model = ExtensionModel::fixture();
        let request = ExtensionTabs::to("get", vec![json!(12)]);
        let authorization = BridgeAuthorization {
            permissions: HashSet::new(),
            ..BridgeAuthorization::fixture()
        };

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &authorization)
            .expect("get answers");

        assert_eq!(result["id"], json!(12));
        assert!(result.get("url").is_none());
    }

    #[test]
    fn url_query_excludes_tabs_caller_cannot_disclose() {
        let mut model = ExtensionModel::fixture();
        model.tabs.push(ExtensionTabSnapshot::fixture(
            13,
            2,
            2,
            false,
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html",
        ));
        model.tabs.push(ExtensionTabSnapshot::fixture(
            14,
            2,
            3,
            false,
            "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/popup.html",
        ));
        let no_perms = BridgeAuthorization {
            permissions: HashSet::new(),
            host_permissions: Vec::new(),
            conformance: false,
        };

        let probed = ExtensionTabs::from(&model)
            .dispatch(
                &ExtensionTabs::to(
                    "query",
                    vec![json!({ "url": ["https://accounts.google.com/*"] })],
                ),
                &no_perms,
            )
            .expect("query answers");
        assert_eq!(ExtensionTabs::ids(&probed), [] as [i64; 0]);

        let own_origin = ExtensionTabs::from(&model)
            .dispatch(
                &ExtensionTabs::to("query", vec![json!({ "url": ["chrome-extension://*/*"] })]),
                &no_perms,
            )
            .expect("query answers");
        assert_eq!(ExtensionTabs::ids(&own_origin), [13]);

        let host_perm = BridgeAuthorization {
            permissions: HashSet::new(),
            host_permissions: vec![
                ExtensionMatchPattern::parse("https://accounts.google.com/*").unwrap(),
            ],
            conformance: false,
        };
        let allowed_host = ExtensionTabs::from(&model)
            .dispatch(
                &ExtensionTabs::to("query", vec![json!({ "url": ["https://*/*"] })]),
                &host_perm,
            )
            .expect("query answers");
        assert_eq!(ExtensionTabs::ids(&allowed_host), [12]);
    }

    #[test]
    fn url_glob_matches_trailing_literal_even_when_repeated_earlier() {
        let mut model = ExtensionModel::fixture();
        model.tabs.push(ExtensionTabSnapshot::fixture(
            15,
            2,
            2,
            false,
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/a.html/b.html",
        ));
        let request = ExtensionTabs::to(
            "query",
            vec![json!({ "url": "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/*.html" })],
        );

        let result = ExtensionTabs::from(&model)
            .dispatch(&request, &BridgeAuthorization::fixture())
            .expect("query answers");

        assert_eq!(ExtensionTabs::ids(&result), [15]);
        assert!(UrlFilter::glob("*foo", "foofoo"));
        assert!(!UrlFilter::glob("a*a", "a"));
        assert!(UrlFilter::glob("", ""));
        assert!(!UrlFilter::glob("", "a"));
    }
}
