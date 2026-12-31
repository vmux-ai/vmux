use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_time::prelude::*;
use vmux_cef::core::prelude::WebviewLoadingStateEvent;
use vmux_cef::prelude::*;
use vmux_contract::layout::pane::{Pane, PaneSplit};
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::surface::{Loading, NavigationState, SurfaceHandoff};
use vmux_ecs::page::{HostsPage, PageManifest, PageReady};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenTarget};

use crate::WebviewLoadCompleted;
pub(crate) struct PageLifePlugin;

impl Plugin for PageLifePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<WebviewLoadingStateEvent>().add_systems(
            Update,
            (
                apply_fallback_page_icons
                    .in_set(crate::BrowserSystemSet::ApplyFallbackPageIcons)
                    .after(vmux_ecs::LayoutSet::CefStateApply),
                receive.before(drain_loading_state),
                drain_loading_state
                    .in_set(crate::BrowserSystemSet::DrainLoadingState)
                    .in_set(crate::BrowserLoadSet),
                finish_windowed_handoffs.after(crate::BrowserSystemSet::DrainLoadingState),
                spawn_popup_stacks.in_set(crate::BrowserSystemSet::SpawnPopupStacks),
            ),
        );
    }
}

fn finish_windowed_handoffs(
    mut completed: PopulatedMessageReader<WebviewLoadCompleted>,
    handoffs: Query<(), With<SurfaceHandoff>>,
    hosted: Query<(), With<HostsPage>>,
    mut commands: Commands,
) {
    for event in completed.read() {
        if !handoffs.contains(event.webview) || hosted.contains(event.webview) {
            continue;
        }
        commands.entity(event.webview).insert(PageReady);
    }
}

fn receive(
    receiver: Res<WebviewLoadingStateReceiver>,
    mut events: MessageWriter<WebviewLoadingStateEvent>,
) {
    while let Some(event) = receiver.0.try_recv() {
        events.write(event);
    }
}

fn drain_loading_state(
    mut events: PopulatedMessageReader<WebviewLoadingStateEvent>,
    browsers: Option<NonSend<Browsers>>,
    time: Res<Time>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    mut commands: Commands,
    mut completed: MessageWriter<WebviewLoadCompleted>,
) {
    for ev in events.read() {
        if browsers
            .as_deref()
            .and_then(|browsers| loading_identity(browsers, &ev.webview))
            != Some((ev.surface_generation, ev.navigation_epoch))
        {
            continue;
        }
        if ev.is_loading
            && let Ok(mut handoff) = handoffs.get_mut(ev.webview)
            && !handoff.navigation_started
        {
            handoff.navigation_started = true;
            handoff.started_at = time.elapsed();
        }
        let Ok(mut ecmds) = commands.get_entity(ev.webview) else {
            continue;
        };
        if ev.is_loading {
            ecmds.insert(Loading);
        } else {
            ecmds.remove::<Loading>();
            completed.write(WebviewLoadCompleted {
                at: ev.at,
                webview: ev.webview,
            });
        }
        ecmds.insert(NavigationState {
            can_go_back: ev.can_go_back,
            can_go_forward: ev.can_go_forward,
        });
    }
}

fn spawn_popup_stacks(
    popup_rx: Res<WebviewPopupReceiver>,
    popup_webviews: Query<(), With<crate::PopupWebview>>,
    source_meta: Query<&PageMetadata>,
    child_of_q: Query<&ChildOf>,
    stack_q: Query<(), With<Stack>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    while let Some(ev) = popup_rx.0.try_recv() {
        if ev.target_url.is_empty() {
            continue;
        }
        let source_url = source_meta
            .get(ev.webview)
            .ok()
            .map(|meta| meta.url.as_str());
        if !bool::from(PopupNavigation {
            source: source_url,
            target: &ev.target_url,
        }) {
            bevy_log::warn!(
                webview = ?ev.webview,
                target = %ev.target_url,
                "blocked popup request targeting non-web scheme from untrusted origin"
            );
            continue;
        }
        if popup_webviews.contains(ev.webview) {
            commands.trigger(RequestNavigate {
                webview: ev.webview,
                url: ev.target_url,
            });
            continue;
        }
        let Ok(stack_co) = child_of_q.get(ev.webview) else {
            continue;
        };
        let stack = stack_co.get();
        if !stack_q.contains(stack) {
            continue;
        }
        let Ok(pane_co) = child_of_q.get(stack) else {
            continue;
        };
        let pane = pane_co.get();
        if !leaf_panes.contains(pane) {
            continue;
        }
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::NewStackInPane(pane),
            url: ev.target_url,
            request_id: None,
        });
    }
}

struct PopupNavigation<'a> {
    source: Option<&'a str>,
    target: &'a str,
}

impl From<PopupNavigation<'_>> for bool {
    fn from(navigation: PopupNavigation<'_>) -> Self {
        let t = navigation.target.trim().to_ascii_lowercase();
        if t.starts_with("https://") || t.starts_with("http://") {
            return true;
        }
        let internal = navigation
            .source
            .is_some_and(|url| url.trim().to_ascii_lowercase().starts_with("vmux://"));
        internal
            && (t.starts_with("vmux://")
                || t.starts_with("file://")
                || t.starts_with("chrome-extension://")
                || t == "about:blank")
    }
}

fn apply_fallback_page_icons(
    mut metas: Populated<&mut PageMetadata, Changed<PageMetadata>>,
    manifests: Query<&PageManifest>,
) {
    for mut meta in &mut metas {
        if meta.icon == vmux_api::PageIcon::None && meta.url.starts_with("file:") {
            meta.icon = vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Code);
        } else if meta.icon == vmux_api::PageIcon::None
            && meta.url.starts_with("chrome-extension://")
        {
            meta.icon = vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Puzzle);
        } else if let Some(icon) = manifests
            .iter()
            .find(|manifest| {
                bool::from(vmux_api::RouteMatch(
                    vmux_api::RoutePattern::from((manifest.url, manifest.owns_subtree)),
                    &meta.url,
                ))
            })
            .and_then(|manifest| manifest.icon)
            && matches!(
                meta.icon,
                vmux_api::PageIcon::None | vmux_api::PageIcon::Builtin(_)
            )
        {
            meta.icon = vmux_api::PageIcon::Builtin(icon);
        }
    }
}

#[cfg(test)]
mod apply_fallback_page_icons_tests {
    use super::*;
    use vmux_api::{BuiltinIcon, PageIcon};
    use vmux_ecs::PageMetadata;
    use vmux_ecs::page::PagePlacement;

    fn resolve(url: &str, seed: PageIcon, manifest_icon: Option<BuiltinIcon>) -> PageIcon {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, apply_fallback_page_icons);
        if let Some(icon) = manifest_icon {
            app.world_mut().spawn(PageManifest {
                route: "vmux://sessions/",
                url: "vmux://sessions/",
                asset_host: "sessions",
                owns_subtree: true,
                title: "Sessions",
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: Some(icon),
                command_bar: true,
                startup: false,
                reports_title: true,
                placement: PagePlacement::DEFAULT,
            });
        }
        let entity = app
            .world_mut()
            .spawn(PageMetadata {
                title: String::new(),
                url: url.to_string(),
                icon: seed,
                bg_color: None,
            })
            .id();
        app.update();
        app.world()
            .get::<PageMetadata>(entity)
            .unwrap()
            .icon
            .clone()
    }

    #[test]
    fn file_url_gets_files_icon() {
        let icon = resolve("file:///a/b.rs", PageIcon::None, None);
        assert_eq!(icon, PageIcon::Builtin(BuiltinIcon::Code));
    }

    #[test]
    fn vmux_page_uses_its_manifest_icon() {
        assert_eq!(
            resolve(
                "vmux://sessions/",
                PageIcon::None,
                Some(BuiltinIcon::MessagesRound),
            ),
            PageIcon::Builtin(BuiltinIcon::MessagesRound)
        );
    }

    #[test]
    fn existing_favicon_is_not_overwritten() {
        assert_eq!(
            resolve(
                "vmux://sessions/",
                PageIcon::Favicon("x".into()),
                Some(BuiltinIcon::MessagesRound),
            ),
            PageIcon::Favicon("x".into())
        );
    }

    #[test]
    fn legacy_builtin_icon_is_updated_from_manifest() {
        assert_eq!(
            resolve(
                "vmux://sessions/",
                PageIcon::Builtin(BuiltinIcon::ListTodo),
                Some(BuiltinIcon::MessagesRound),
            ),
            PageIcon::Builtin(BuiltinIcon::MessagesRound)
        );
    }

    #[test]
    fn allows_popup_restricts_privileged_schemes_to_vmux_origins() {
        assert!(bool::from(PopupNavigation {
            source: Some("https://example.com"),
            target: "https://example.org",
        }));
        assert!(bool::from(PopupNavigation {
            source: Some("vmux://start/"),
            target: "vmux://settings/",
        }));
        assert!(!bool::from(PopupNavigation {
            source: Some("file:///tmp/evil.html"),
            target: "vmux://settings/",
        }));
        assert!(!bool::from(PopupNavigation {
            source: Some("file:///tmp/evil.html"),
            target: "file:///etc/passwd",
        }));
        assert!(!bool::from(PopupNavigation {
            source: Some("chrome-extension://abcd/index.html"),
            target: "vmux://settings/",
        }));
        assert!(!bool::from(PopupNavigation {
            source: Some("vmux://start/"),
            target: "javascript:alert(1)",
        }));
        assert!(!bool::from(PopupNavigation {
            source: Some("vmux://start/"),
            target: "data:text/html,<script>alert(1)</script>",
        }));
    }
}
