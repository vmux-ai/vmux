use std::collections::HashMap;

use crate::host::Binding;
use crate::webstore::ChromeWebStore;
use crate::{
    CatalogSnapshot, ExtensionInstallCompleted, ExtensionInstallRequest, OpenManagerRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::extension::ExtBrowseStoreRequest;
use vmux_cef::prelude::{
    Browsers, JsEmitEventPlugin, Receive, TransitionCore, WebviewCommittedNavigationEvent,
    can_emit_to, execute_js,
};
use vmux_contract::browser::WebviewLoadCompleted;
use vmux_contract::layout::surface::Browser;
use vmux_ecs::{PageMetadata, PipelinePlugin, PresentSet, UiEvent, UiIpcEventPlugin};
use vmux_profile::ActiveProfileQuery;

use super::super::template::RenderedTemplate;

const ADD_CHANNEL: &str = "vmux-add-extension";
const MANAGE_CHANNEL: &str = "vmux-manage-extension";
const INJECTOR_JS: &str = include_str!("../add_to_vmux.js");

pub(super) struct WebStorePlugin;

impl Plugin for WebStorePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            UiIpcEventPlugin::<(ExtBrowseStoreRequest,)>::default(),
            JsEmitEventPlugin::<AddExtensionRequest>::default(),
        ))
        .add_observer(browse_request)
        .add_observer(add)
        .add_systems(
            PostUpdate,
            (
                inject_on_navigation,
                ApplyDeferred,
                inject_on_load,
                emit_install_result,
            )
                .chain()
                .in_set(PresentSet::Present),
        );
    }
}

#[derive(Component, Clone)]
struct WebStoreInjector {
    nonce: String,
    extension_id: Option<String>,
}

impl From<(Option<&WebStoreInjector>, Option<String>, bool)> for WebStoreInjector {
    fn from(
        (current, extension_id, rotate): (Option<&WebStoreInjector>, Option<String>, bool),
    ) -> Self {
        if !rotate && let Some(current) = current {
            return Self {
                nonce: current.nonce.clone(),
                extension_id,
            };
        }
        Self {
            nonce: uuid::Uuid::new_v4().to_string(),
            extension_id,
        }
    }
}

#[derive(serde::Deserialize)]
struct AddExtensionRequest {
    channel: String,
    id: String,
    nonce: String,
}

fn browse_request(
    trigger: On<UiEvent<ExtBrowseStoreRequest>>,
    mut requests: MessageWriter<vmux_contract::OpenRequest>,
) {
    requests.write(vmux_contract::OpenRequest {
        url: Some(String::from(WebStoreUrl(
            trigger.event().payload.query.trim(),
        ))),
        policy: vmux_contract::OpenPolicy::ReplaceStartup,
    });
}

struct WebStoreUrl<'a>(&'a str);

impl WebStoreUrl<'_> {
    const HOME: &'static str = "https://chromewebstore.google.com/category/extensions";
}

impl From<WebStoreUrl<'_>> for String {
    fn from(query: WebStoreUrl<'_>) -> Self {
        if query.0.is_empty() {
            return WebStoreUrl::HOME.to_string();
        }
        let mut encoded = String::with_capacity(query.0.len());
        for byte in query.0.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    encoded.push(byte as char)
                }
                _ => encoded.push_str(&format!("%{byte:02X}")),
            }
        }
        format!("https://chromewebstore.google.com/search/{encoded}")
    }
}

impl From<WebStoreUrl<'_>> for bool {
    fn from(url: WebStoreUrl<'_>) -> Self {
        url.0
            .strip_prefix("https://")
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .is_some_and(|authority| authority == "chromewebstore.google.com")
    }
}

fn inject_on_navigation(
    mut events: PopulatedMessageReader<WebviewCommittedNavigationEvent>,
    browsers: NonSend<Browsers>,
    entities: Query<()>,
    injectors: Query<&WebStoreInjector>,
    profiles: Query<ActiveProfileQuery>,
    roots: Query<&CatalogSnapshot, With<Binding>>,
    mut commands: Commands,
) {
    let mut frame_injectors: HashMap<Entity, Option<WebStoreInjector>> = HashMap::new();
    for event in events.read() {
        if !event.is_main_frame {
            continue;
        }
        let webview = event.webview;
        let url = event.url.as_str();
        let rotate = event.transition == TransitionCore::Reload;
        if !entities.contains(webview) {
            continue;
        }
        if !bool::from(WebStoreUrl(url)) {
            frame_injectors.insert(webview, None);
            commands.entity(webview).try_remove::<WebStoreInjector>();
            continue;
        }
        let extension_id = ChromeWebStore::try_from(url).ok().map(|store| store.0);
        let existing = match frame_injectors.get(&webview) {
            Some(cached) => cached.as_ref(),
            None => injectors.get(webview).ok(),
        };
        let injector = WebStoreInjector::from((existing, extension_id, rotate));
        let nonce = injector.nonce.clone();
        let has_extension = injector.extension_id.is_some();
        frame_injectors.insert(webview, Some(injector.clone()));
        commands.entity(webview).try_insert(injector);
        if !has_extension {
            continue;
        }
        let Ok(current) = profiles.single() else {
            continue;
        };
        let profile = current.profile.0.id.as_str();
        let Ok(catalog) = roots.single() else {
            continue;
        };
        let Ok(index) = &catalog.index else {
            continue;
        };
        let installed = index
            .entries
            .iter()
            .filter(|entry| entry.profile_enabled.contains_key(profile))
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>();
        let (Ok(installed_json), Ok(nonce_json)) = (
            serde_json::to_string(&installed),
            serde_json::to_string(&nonce),
        ) else {
            continue;
        };
        let replacements = [
            ("__VMUX_WEBSTORE_INSTALLED__", installed_json),
            ("__VMUX_WEBSTORE_NONCE__", nonce_json),
        ];
        if let Ok(script) = String::try_from(RenderedTemplate {
            source: INJECTOR_JS,
            replacements: &replacements,
        }) {
            execute_js(&browsers, &webview, &script);
        }
    }
}

fn inject_on_load(
    mut events: PopulatedMessageReader<WebviewLoadCompleted>,
    browser_meta: Query<&PageMetadata, With<Browser>>,
    browsers: NonSend<Browsers>,
    entities: Query<()>,
    injectors: Query<&WebStoreInjector>,
    profiles: Query<ActiveProfileQuery>,
    roots: Query<&CatalogSnapshot, With<Binding>>,
    mut commands: Commands,
) {
    let mut frame_injectors: HashMap<Entity, Option<WebStoreInjector>> = HashMap::new();
    for event in events.read() {
        let Ok(meta) = browser_meta.get(event.webview) else {
            continue;
        };
        let webview = event.webview;
        let url = meta.url.as_str();
        if !entities.contains(webview) {
            continue;
        }
        if !bool::from(WebStoreUrl(url)) {
            frame_injectors.insert(webview, None);
            commands.entity(webview).try_remove::<WebStoreInjector>();
            continue;
        }
        let extension_id = ChromeWebStore::try_from(url).ok().map(|store| store.0);
        let existing = match frame_injectors.get(&webview) {
            Some(cached) => cached.as_ref(),
            None => injectors.get(webview).ok(),
        };
        let injector = WebStoreInjector::from((existing, extension_id, false));
        let nonce = injector.nonce.clone();
        let has_extension = injector.extension_id.is_some();
        frame_injectors.insert(webview, Some(injector.clone()));
        commands.entity(webview).try_insert(injector);
        if !has_extension {
            continue;
        }
        let Ok(current) = profiles.single() else {
            continue;
        };
        let profile = current.profile.0.id.as_str();
        let Ok(catalog) = roots.single() else {
            continue;
        };
        let Ok(index) = &catalog.index else {
            continue;
        };
        let installed = index
            .entries
            .iter()
            .filter(|entry| entry.profile_enabled.contains_key(profile))
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>();
        let (Ok(installed_json), Ok(nonce_json)) = (
            serde_json::to_string(&installed),
            serde_json::to_string(&nonce),
        ) else {
            continue;
        };
        let replacements = [
            ("__VMUX_WEBSTORE_INSTALLED__", installed_json),
            ("__VMUX_WEBSTORE_NONCE__", nonce_json),
        ];
        if let Ok(script) = String::try_from(RenderedTemplate {
            source: INJECTOR_JS,
            replacements: &replacements,
        }) {
            execute_js(&browsers, &webview, &script);
        }
    }
}

fn add(
    trigger: On<Receive<AddExtensionRequest>>,
    injectors: Query<&WebStoreInjector>,
    mut installs: MessageWriter<ExtensionInstallRequest>,
    mut manager: MessageWriter<OpenManagerRequest>,
) {
    let request = &trigger.payload;
    let Ok(injector) = injectors.get(trigger.event().webview) else {
        return;
    };
    let Ok(ChromeWebStore(id)) = ChromeWebStore::try_from(request.id.as_str()) else {
        return;
    };
    if injector.nonce != request.nonce || injector.extension_id.as_deref() != Some(id.as_str()) {
        return;
    }
    match request.channel.as_str() {
        ADD_CHANNEL => {
            installs.write(ExtensionInstallRequest {
                source: id,
                requester: Some(trigger.event().webview),
            });
        }
        MANAGE_CHANNEL => {
            manager.write(OpenManagerRequest);
        }
        _ => {}
    }
}

fn emit_install_result(
    mut completed: PopulatedMessageReader<ExtensionInstallCompleted>,
    injectors: Query<&WebStoreInjector>,
    browsers: NonSend<Browsers>,
) {
    for result in completed.read() {
        if !injectors.contains(result.requester) || !can_emit_to(&browsers, &result.requester) {
            continue;
        }
        let detail = serde_json::json!({ "id": result.id, "success": result.success });
        let script = format!(
            "globalThis.dispatchEvent(new CustomEvent('__vmuxWebStoreInstallResult',{{detail:{detail}}}));"
        );
        execute_js(&browsers, &result.requester, &script);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_store_injector_renders_without_page_globals() {
        let replacements = [
            ("__VMUX_WEBSTORE_INSTALLED__", "[]".into()),
            ("__VMUX_WEBSTORE_NONCE__", "\"nonce\"".into()),
        ];
        let source = String::try_from(RenderedTemplate {
            source: INJECTOR_JS,
            replacements: &replacements,
        })
        .unwrap();

        assert!(!source.contains("__VMUX_"));
        assert!(!source.contains("window.__VMUX_NONCE__"));
        assert!(!source.contains("window.__VMUX_INSTALLED__"));
    }

    #[test]
    fn web_store_injector_keeps_nonce_across_spa_navigations_and_rotates_on_reload() {
        let id_a = "a".repeat(32);
        let id_b = "b".repeat(32);
        let first = WebStoreInjector::from((None, Some(id_a.clone()), false));
        let category = WebStoreInjector::from((Some(&first), None, false));
        let second = WebStoreInjector::from((Some(&category), Some(id_b.clone()), false));
        let reloaded = WebStoreInjector::from((Some(&second), Some(id_b.clone()), true));
        let reentered = WebStoreInjector::from((None, Some(id_b.clone()), false));

        assert_eq!(category.nonce, first.nonce);
        assert_eq!(category.extension_id, None);
        assert_eq!(second.nonce, first.nonce);
        assert_eq!(second.extension_id.as_deref(), Some(id_b.as_str()));
        assert_ne!(reloaded.nonce, first.nonce);
        assert_ne!(reentered.nonce, reloaded.nonce);
    }

    #[test]
    fn web_store_add_requires_matching_nonce_and_current_extension_id() {
        let mut app = App::new();
        app.add_message::<ExtensionInstallRequest>()
            .add_message::<OpenManagerRequest>()
            .add_observer(add);
        let id_a = "a".repeat(32);
        let id_b = "b".repeat(32);
        let webview = app
            .world_mut()
            .spawn(WebStoreInjector {
                nonce: "live-nonce".into(),
                extension_id: None,
            })
            .id();

        app.world_mut().trigger(Receive {
            webview,
            payload: AddExtensionRequest {
                channel: ADD_CHANNEL.into(),
                id: id_a.clone(),
                nonce: "live-nonce".into(),
            },
        });
        assert!(
            app.world()
                .resource::<Messages<ExtensionInstallRequest>>()
                .is_empty()
        );

        app.world_mut()
            .entity_mut(webview)
            .insert(WebStoreInjector {
                nonce: "live-nonce".into(),
                extension_id: Some(id_b.clone()),
            });
        app.world_mut().trigger(Receive {
            webview,
            payload: AddExtensionRequest {
                channel: ADD_CHANNEL.into(),
                id: id_a.clone(),
                nonce: "live-nonce".into(),
            },
        });
        assert!(
            app.world()
                .resource::<Messages<ExtensionInstallRequest>>()
                .is_empty()
        );

        app.world_mut().trigger(Receive {
            webview,
            payload: AddExtensionRequest {
                channel: ADD_CHANNEL.into(),
                id: id_b.clone(),
                nonce: "wrong-nonce".into(),
            },
        });
        assert!(
            app.world()
                .resource::<Messages<ExtensionInstallRequest>>()
                .is_empty()
        );

        app.world_mut().trigger(Receive {
            webview,
            payload: AddExtensionRequest {
                channel: ADD_CHANNEL.into(),
                id: id_b.clone(),
                nonce: "live-nonce".into(),
            },
        });
        let installs = app
            .world_mut()
            .resource_mut::<Messages<ExtensionInstallRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(installs.len(), 1);
        assert_eq!(installs[0].source, id_b);
        assert_eq!(installs[0].requester, Some(webview));
    }
}
