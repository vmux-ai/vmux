use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use serde_json::Value;

use crate::match_pattern::ExtensionMatchPattern;
use crate::protocol::ExtensionApiError;

use super::method::{ExtensionApiSet, ExtensionCall, ExtensionMethodPlugin, ExtensionResponse};
use super::model::{DisclosedTab, ExtensionModel, TabUrlDisclosable};
use super::windows::WINDOW_ID_CURRENT;

pub(crate) struct ExtensionTabsPlugin;

impl Plugin for ExtensionTabsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtensionMethodPlugin::<QueryMethod>::default(),
            ExtensionMethodPlugin::<GetMethod>::default(),
            ExtensionMethodPlugin::<CreateMethod>::default(),
        ))
        .add_systems(
            Update,
            (
                query
                    .pipe(apply_responses)
                    .run_if(any_with_component::<QueryMethod>),
                get.pipe(apply_responses)
                    .run_if(any_with_component::<GetMethod>),
                create
                    .pipe(apply_responses)
                    .run_if(any_with_component::<CreateMethod>),
            )
                .in_set(ExtensionApiSet::Handle),
        );
    }
}

#[crate::method("tabs.query")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct QueryMethod {
    active: Option<bool>,
    pinned: Option<bool>,
    highlighted: Option<bool>,
    status: Option<String>,
    window_id: Option<i64>,
    index: Option<u64>,
    current_window: Option<bool>,
    last_focused_window: Option<bool>,
    url: Option<Value>,
}

#[crate::method("tabs.get", positional, error_code = "invalid_argument")]
#[derive(Component, Clone, Debug, Deserialize)]
struct GetMethod {
    tab_id: i32,
}

#[crate::method("tabs.create")]
#[derive(Component, Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CreateMethod {
    url: Option<Value>,
}

fn query(
    requests: Query<(Entity, &ExtensionCall, &QueryMethod), Added<QueryMethod>>,
    model: Single<&ExtensionModel>,
) -> Vec<(Entity, Result<Value, ExtensionApiError>)> {
    let focused_window = model
        .windows
        .iter()
        .find(|window| window.focused)
        .or_else(|| model.windows.first())
        .map(|window| window.id);
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let filter = TabFilter::from(method);
        let mut matched = Vec::new();
        for tab in &model.tabs {
            let matches = !filter.unsatisfiable
                && !filter.active.is_some_and(|active| active != tab.active)
                && !filter.pinned.is_some_and(|pinned| pinned != tab.pinned)
                && !filter
                    .highlighted
                    .is_some_and(|highlighted| highlighted != tab.highlighted)
                && !filter
                    .status
                    .as_ref()
                    .is_some_and(|status| status != &tab.status)
                && !filter.window_id.is_some_and(|id| id != tab.window_id)
                && !filter.index.is_some_and(|index| index != tab.index)
                && !(filter.current_window
                    && focused_window.is_some_and(|focused| focused != tab.window_id))
                && match &filter.urls {
                    None => true,
                    Some(urls) => {
                        bool::from(TabUrlDisclosable {
                            tab,
                            request: &pending.request,
                            authorization: &pending.authorization,
                        }) && UrlMatch::from((urls, tab.url.as_str())).0
                    }
                };
            if matches {
                matched.push(Value::from(DisclosedTab {
                    tab: tab.clone(),
                    window_id: tab.window_id,
                    index: tab.index,
                    request: &pending.request,
                    authorization: &pending.authorization,
                }));
            }
        }
        outcomes.push((entity, Ok(Value::Array(matched))));
    }
    outcomes
}

fn get(
    requests: Query<(Entity, &ExtensionCall, &GetMethod), Added<GetMethod>>,
    model: Single<&ExtensionModel>,
) -> Vec<(Entity, Result<Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let response = match model.tabs.iter().find(|tab| tab.id == method.tab_id) {
            Some(tab) => Ok(Value::from(DisclosedTab {
                tab: tab.clone(),
                window_id: tab.window_id,
                index: tab.index,
                request: &pending.request,
                authorization: &pending.authorization,
            })),
            None => Err(ExtensionApiError::from((
                "no_such_tab",
                format!("No tab with id: {}.", method.tab_id),
            ))),
        };
        outcomes.push((entity, response));
    }
    outcomes
}

fn create(
    requests: Query<(Entity, &ExtensionCall, &CreateMethod), Added<CreateMethod>>,
    mut stack: MessageWriter<vmux_contract::OpenRequest>,
) -> Vec<(Entity, Result<Value, ExtensionApiError>)> {
    let mut outcomes = Vec::new();
    for (entity, pending, method) in &requests {
        let raw_url = method
            .url
            .as_ref()
            .and_then(|url| match url {
                Value::String(url) => Some(url.as_str()),
                Value::Array(urls) => urls.first().and_then(Value::as_str),
                _ => None,
            })
            .filter(|url| !url.is_empty());
        let open = match raw_url {
            None => Ok(vmux_contract::OpenRequest {
                url: None,
                policy: vmux_contract::OpenPolicy::ReplaceStartup,
            }),
            Some(url) => {
                let extension_id = pending.request.caller_context.as_ref();
                let parsed = url::Url::parse(url)
                    .or_else(|_| {
                        url::Url::parse(&format!("chrome-extension://{extension_id}/"))?.join(url)
                    })
                    .map_err(|_| {
                        ExtensionApiError::from(("invalid_url", "extension page URL is invalid"))
                    });
                parsed.and_then(|parsed| match parsed.scheme() {
                    "http" | "https" => Ok(vmux_contract::OpenRequest {
                        url: Some(parsed.to_string()),
                        policy: vmux_contract::OpenPolicy::ReplaceStartup,
                    }),
                    "chrome-extension" if parsed.host_str() == Some(extension_id) => {
                        Ok(vmux_contract::OpenRequest {
                            url: Some(parsed.to_string()),
                            policy: vmux_contract::OpenPolicy::ReplaceStartup,
                        })
                    }
                    _ => Err(ExtensionApiError::from((
                        "invalid_url",
                        "extension page URL uses an unsupported scheme",
                    ))),
                })
            }
        };
        let response = match open {
            Ok(open_request) => {
                stack.write(open_request);
                Ok(Value::Null)
            }
            Err(error) => Err(error),
        };
        outcomes.push((entity, response));
    }
    outcomes
}

fn apply_responses(
    In(outcomes): In<Vec<(Entity, Result<Value, ExtensionApiError>)>>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        commands.entity(entity).insert(ExtensionResponse(response));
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

struct UrlMatch(bool);

impl From<(&UrlFilter, &str)> for UrlMatch {
    fn from((filter, url): (&UrlFilter, &str)) -> Self {
        for pattern in &filter.patterns {
            if let Ok(parsed) = ExtensionMatchPattern::try_from(pattern.as_str()) {
                if url::Url::parse(url).is_ok_and(|url| parsed == url) {
                    return Self(true);
                }
                continue;
            }
            let starts_with_wildcard = pattern.starts_with('*');
            let ends_with_wildcard = pattern.ends_with('*');
            let parts = pattern
                .split('*')
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>();
            if parts.is_empty() {
                if starts_with_wildcard || url.is_empty() {
                    return Self(true);
                }
                continue;
            }
            let mut offset = 0;
            let mut matched = true;
            for (index, part) in parts.iter().enumerate() {
                let first = index == 0;
                let last = index + 1 == parts.len();
                if first && !starts_with_wildcard {
                    if !url.starts_with(part) {
                        matched = false;
                        break;
                    }
                    offset = part.len();
                    continue;
                }
                let Some(tail) = url.get(offset..) else {
                    matched = false;
                    break;
                };
                if last && !ends_with_wildcard {
                    matched = tail.ends_with(part);
                    offset = url.len();
                    break;
                }
                let Some(found) = tail.find(part) else {
                    matched = false;
                    break;
                };
                offset += found + part.len();
            }
            if matched && (ends_with_wildcard || offset == url.len()) {
                return Self(true);
            }
        }
        Self(false)
    }
}

impl From<&QueryMethod> for TabFilter {
    fn from(options: &QueryMethod) -> Self {
        let parsed_window = options.window_id.map(i32::try_from).transpose();
        let parsed_index = options.index.map(u32::try_from).transpose();
        let (Ok(requested_window), Ok(requested_index)) = (parsed_window, parsed_index) else {
            return Self {
                unsatisfiable: true,
                active: None,
                pinned: None,
                highlighted: None,
                status: None,
                window_id: None,
                index: None,
                current_window: false,
                urls: None,
            };
        };
        let current_window = options.current_window.unwrap_or_default()
            || options.last_focused_window.unwrap_or_default()
            || requested_window == Some(WINDOW_ID_CURRENT);
        Self {
            unsatisfiable: false,
            active: options.active,
            pinned: options.pinned,
            highlighted: options.highlighted,
            status: options.status.clone(),
            window_id: requested_window.filter(|id| *id != WINDOW_ID_CURRENT),
            index: requested_index,
            current_window,
            urls: options.url.as_ref().map(UrlFilter::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::bridge::BridgeAuthorization;
    use super::super::model::{ExtensionTabSnapshot, ExtensionWindowSnapshot};
    use super::*;
    use crate::protocol::{ApiRequest, ExtensionCallerContext};
    use serde_json::json;
    use std::collections::HashSet;

    struct Fixture {
        app: App,
    }

    impl Fixture {
        fn new(model: ExtensionModel) -> Self {
            let mut app = App::new();
            app.add_plugins((
                super::super::method::ExtensionMethodRuntimePlugin,
                ExtensionTabsPlugin,
            ))
            .add_message::<vmux_contract::OpenRequest>();
            app.world_mut().spawn(model);
            Self { app }
        }

        fn default_model() -> ExtensionModel {
            ExtensionModel {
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
                    Self::tab(10, 1, 0, false, "https://example.test/one"),
                    Self::tab(11, 2, 0, false, "https://example.test/two"),
                    Self::tab(12, 2, 1, true, "https://accounts.google.com/signin"),
                ],
            }
        }

        fn tab(
            id: i32,
            window_id: i32,
            index: u32,
            active: bool,
            url: &str,
        ) -> ExtensionTabSnapshot {
            ExtensionTabSnapshot {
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

        fn tabs_auth() -> BridgeAuthorization {
            BridgeAuthorization {
                permissions: HashSet::from(["tabs".to_string()]),
                host_permissions: Vec::new(),
                conformance: false,
            }
        }

        fn dispatch(
            &mut self,
            method: &str,
            arguments: Vec<Value>,
            authorization: BridgeAuthorization,
        ) -> Result<Value, ExtensionApiError> {
            let entity = self
                .app
                .world_mut()
                .spawn(ExtensionCall {
                    extension_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                    session_id: 1,
                    request: ApiRequest {
                        request_id: "1".into(),
                        namespace: "tabs".into(),
                        method: method.into(),
                        arguments: Value::Array(arguments),
                        caller_context: ExtensionCallerContext::ServiceWorker {
                            extension_id: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
                            context_id: "ctx".into(),
                            url: None,
                        },
                    },
                    authorization,
                    conformance_enabled: false,
                    send_to_bridge: false,
                })
                .id();
            self.app.update();
            let result = self
                .app
                .world()
                .get::<ExtensionResponse>(entity)
                .expect("extension response")
                .0
                .clone();
            self.app.world_mut().entity_mut(entity).despawn();
            result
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
        let mut fixture = Fixture::new(Fixture::default_model());
        let result = fixture
            .dispatch(
                "query",
                vec![json!({ "active": true, "currentWindow": true })],
                Fixture::tabs_auth(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&result), [12]);
    }

    #[test]
    fn a_url_pattern_narrows_the_query_to_the_pages_it_matches() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let result = fixture
            .dispatch(
                "query",
                vec![json!({ "url": ["https://accounts.google.com/*"] })],
                Fixture::tabs_auth(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&result), [12]);
    }

    #[test]
    fn a_scheme_chrome_patterns_cannot_express_still_narrows_the_query() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let result = fixture
            .dispatch(
                "query",
                vec![
                    json!({ "url": "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup/*" }),
                ],
                Fixture::tabs_auth(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&result), [] as [i64; 0]);
    }

    #[test]
    fn getting_a_tab_the_model_does_not_hold_fails_the_way_chrome_fails() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let error = fixture
            .dispatch("get", vec![json!(1)], Fixture::tabs_auth())
            .expect_err("no such tab");
        assert_eq!(error.message, "No tab with id: 1.");
    }

    #[test]
    fn the_current_window_sentinel_is_not_a_window_id() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let result = fixture
            .dispatch(
                "query",
                vec![json!({ "active": true, "windowId": -2 })],
                Fixture::tabs_auth(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&result), [12]);
    }

    #[test]
    fn an_id_too_large_for_a_tab_is_refused_rather_than_truncated() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let error = fixture
            .dispatch("get", vec![json!(4294967306i64)], Fixture::tabs_auth())
            .expect_err("out of range");
        assert_eq!(error.code, "invalid_argument");
    }

    #[test]
    fn an_extension_without_the_tabs_permission_is_told_no_url() {
        let mut fixture = Fixture::new(Fixture::default_model());
        let authorization = BridgeAuthorization {
            permissions: HashSet::new(),
            ..Fixture::tabs_auth()
        };
        let result = fixture
            .dispatch("get", vec![json!(12)], authorization)
            .expect("get answers");
        assert_eq!(result["id"], json!(12));
        assert!(result.get("url").is_none());
    }

    #[test]
    fn url_query_excludes_tabs_caller_cannot_disclose() {
        let mut model = Fixture::default_model();
        model.tabs.push(Fixture::tab(
            13,
            2,
            2,
            false,
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/popup.html",
        ));
        model.tabs.push(Fixture::tab(
            14,
            2,
            3,
            false,
            "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/popup.html",
        ));
        let mut fixture = Fixture::new(model);
        let no_perms = BridgeAuthorization::default();
        let probed = fixture
            .dispatch(
                "query",
                vec![json!({ "url": ["https://accounts.google.com/*"] })],
                no_perms.clone(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&probed), [] as [i64; 0]);
        let own_origin = fixture
            .dispatch(
                "query",
                vec![json!({ "url": ["chrome-extension://*/*"] })],
                no_perms,
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&own_origin), [13]);
        let host_perm = BridgeAuthorization {
            permissions: HashSet::new(),
            host_permissions: vec![
                ExtensionMatchPattern::try_from("https://accounts.google.com/*").unwrap(),
            ],
            conformance: false,
        };
        let allowed_host = fixture
            .dispatch("query", vec![json!({ "url": ["https://*/*"] })], host_perm)
            .expect("query answers");
        assert_eq!(Fixture::ids(&allowed_host), [12]);
    }

    #[test]
    fn url_glob_matches_trailing_literal_even_when_repeated_earlier() {
        let mut model = Fixture::default_model();
        model.tabs.push(Fixture::tab(
            15,
            2,
            2,
            false,
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/a.html/b.html",
        ));
        let mut fixture = Fixture::new(model);
        let result = fixture
            .dispatch(
                "query",
                vec![
                    json!({ "url": "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/*.html" }),
                ],
                Fixture::tabs_auth(),
            )
            .expect("query answers");
        assert_eq!(Fixture::ids(&result), [15]);
        assert!(UrlMatch::from((&UrlFilter::from(&json!("*foo")), "foofoo")).0);
        assert!(!UrlMatch::from((&UrlFilter::from(&json!("a*a")), "a")).0);
        assert!(UrlMatch::from((&UrlFilter::from(&json!("")), "")).0);
        assert!(!UrlMatch::from((&UrlFilter::from(&json!("")), "a")).0);
    }
}
