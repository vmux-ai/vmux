use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use bevy_app::{App, Plugin, Startup};
use bevy_asset::io::embedded::EmbeddedAssetRegistry;
use bevy_ecs::prelude::{
    Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Message, On, Query, ResMut, With,
};
use bevy_ecs::system::SystemParam;
pub use vmux_api::PageReady;

use crate::ui::{UiIpcEventPlugin, UiPageReady};

pub use crate::component::{
    HandlesPaneFontZoom, HandlesPaneRestart, PaneFontZoomChange, PaneFontZoomRequest,
    PaneRestartRequest,
};
pub(crate) use history::HostHistoryPlugin;
pub use history::{
    HostHistory, HostHistoryDelta, HostHistoryEntry, HostHistoryObserve, HostHistoryOps,
    HostHistorySet, HostHistoryStep, HostHistoryTraversed,
};
pub use hosted_ui::HostedUiPlugin;
pub use manifest::{
    BindsEditingChords, HostedPage, HostedPageOps, HostsPage, PageManifest, PageManifestOps,
    PageManifestPlugin, PageMetadataCatalog, PagePlacement, PagePlacementCatalog, PageReuse,
    PageSplitAxis, PageSplitPreference, PrewarmPage, PrewarmPageOps, StartupPage, StartupPageUrl,
};
pub use route::{PageRoute, PageRoutePlugin};

use crate::KeyboardOwner;
use crate::platform::{Host, PageAssetsPlatform};

mod history;
mod hosted_ui;
mod manifest;
mod route;
#[cfg(test)]
mod tests;

#[derive(Component, Clone, Debug, PartialEq)]
#[require(crate::address::EffectRevision)]
pub struct AddressContribution(pub vmux_api::address::PageAddress);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveTaskProjection(pub vmux_api::page_metadata::ActiveTask);

#[derive(EntityEvent, Clone)]
pub struct AddressIntentRequest {
    #[event_target]
    pub entity: Entity,
    pub revision: u64,
    pub url: String,
    pub intent: vmux_api::address::AddressIntent,
}

#[derive(EntityEvent, Clone)]
pub struct CloseItemRequest {
    #[event_target]
    pub entity: Entity,
    handled: Arc<AtomicBool>,
}

impl CloseItemRequest {
    pub fn new(entity: Entity) -> Self {
        Self {
            entity,
            handled: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[derive(Clone, Copy)]
pub struct CloseItemRequestOps<'a>(pub &'a CloseItemRequest);

impl CloseItemRequestOps<'_> {
    pub fn handle(self) {
        self.0.handled.store(true, Ordering::Release);
    }

    pub fn handled(self) -> bool {
        self.0.handled.load(Ordering::Acquire)
    }
}

#[derive(EntityEvent, Clone)]
pub struct ReopenItemRequest {
    #[event_target]
    pub entity: Entity,
    pub closed_after: i64,
    handled: Arc<AtomicBool>,
}

impl ReopenItemRequest {
    pub fn new(entity: Entity, closed_after: i64) -> Self {
        Self {
            entity,
            closed_after,
            handled: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ReopenItemRequestOps<'a>(pub &'a ReopenItemRequest);

impl ReopenItemRequestOps<'_> {
    pub fn handle(self) {
        self.0.handled.store(true, Ordering::Release);
    }

    pub fn handled(self) -> bool {
        self.0.handled.load(Ordering::Acquire)
    }
}

#[derive(EntityEvent, Clone, Copy)]
pub struct ArchiveCaptureRequest {
    #[event_target]
    pub archive: Entity,
    pub source: Entity,
}

#[derive(EntityEvent, Clone, Copy)]
pub struct ArchiveRestoreRequest {
    #[event_target]
    pub stack: Entity,
    pub archive: Entity,
}

#[derive(Component, Clone, Copy)]
pub struct PageItemHistory {
    pub closed_at: i64,
}

#[derive(Clone, Copy, EntityEvent)]
pub struct PageActivated {
    #[event_target]
    pub webview: Entity,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrewarmedPage;

impl PageActivated {
    pub fn new(webview: Entity) -> Self {
        Self { webview }
    }
}

type PresentPages<'w, 's, M> = Query<'w, 's, (), (With<M>, With<PageReady>)>;
type ActivePages<'w, 's, M> = Query<'w, 's, (), (With<M>, With<PageReady>, With<KeyboardOwner>)>;

#[derive(SystemParam)]
pub struct Activity<'w, 's, M: Component> {
    present: PresentPages<'w, 's, M>,
    active: ActivePages<'w, 's, M>,
}

impl<M: Component> Activity<'_, '_, M> {
    pub fn present(activity: Activity<M>) -> bool {
        !activity.present.is_empty()
    }

    pub fn active(activity: Activity<M>) -> bool {
        !activity.active.is_empty()
    }
}

pub struct PagePlugin;

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::address::AddressPlugin>() {
            app.add_plugins(crate::address::AddressPlugin);
        }
        app.add_plugins(UiIpcEventPlugin::<(
            PageReady,
            vmux_api::address::PageAddressRequest,
        )>::default())
            .add_plugins(crate::page_location::PageLocationPlugin)
            .add_plugins(HostHistoryPlugin)
            .add_observer(mark_webview_ready)
            .configure_sets(Startup, PageEmbedSet)
            .add_systems(Startup, embed_static_assets.in_set(PageEmbedSet));
    }
}

#[crate::system_set]
pub struct PageEmbedSet;

fn mark_webview_ready(trigger: On<UiPageReady>, mut commands: Commands) {
    commands.entity(trigger.event().page).insert(PageReady {});
}

fn embed_static_assets(
    manifests: Query<&PageManifest>,
    registry: Option<ResMut<EmbeddedAssetRegistry>>,
) {
    let Some(mut reg) = registry else {
        return;
    };
    let resources_dir = Host::current_resources();
    for manifest in &manifests {
        let bundle_root = Host::page_root(manifest, resources_dir.as_deref());
        if !bundle_root.is_dir() {
            tracing::warn!("PagePlugin: skip {:?}: not a directory", bundle_root);
            continue;
        }
        if let Err(e) = Host::embed_page_assets(&mut reg, manifest, &bundle_root) {
            tracing::error!("PagePlugin: failed to embed {:?}: {e}", bundle_root);
        }
    }
}

#[derive(Message, Debug, Clone)]
pub struct SettingsPageSpawnRequest {
    pub target_stack: Entity,
}

#[derive(Message, Debug, Clone)]
pub struct SpacesPageSpawnRequest {
    pub target_stack: Entity,
}
