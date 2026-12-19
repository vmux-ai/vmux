#[cfg(target_os = "macos")]
use std::sync::Mutex;

#[cfg(target_os = "macos")]
use bevy::prelude::*;
#[cfg(target_os = "macos")]
use vmux_ecs::PageOpenSet;
#[cfg(target_os = "macos")]
use vmux_page::{WryWebViewPlugin, WryWebViewSet};

#[cfg(target_os = "macos")]
use crate::native_focus::NativeFocusPlugin;
#[cfg(target_os = "macos")]
use crate::page_discovery::{PageDiscoveryPlugin, PageDiscoverySet};
#[cfg(target_os = "macos")]
use crate::page_lifecycle::{PageLifecyclePlugin, PageLifecycleSet};
#[cfg(target_os = "macos")]
use crate::page_mailbox::{
    PageConsoleMailbox, PageConsoleReceiver, PageConsoleSender, PageLifecycleMailbox,
    PageLifecycleReceiver, PageLifecycleSender, PageMetadataMailbox, PageMetadataReceiver,
    PageMetadataSender,
};
#[cfg(target_os = "macos")]
use embedder::PageWaker;
#[cfg(target_os = "macos")]
use presentation::SurfacePresentationPlugin;
#[cfg(target_os = "macos")]
use renderer::PageRendererPlugin;
#[cfg(target_os = "macos")]
use surface_open::SurfaceOpenPlugin;

#[cfg(target_os = "macos")]
mod embedder;
pub(crate) mod favicon;
pub(crate) mod map_tile;
#[cfg(target_os = "macos")]
mod presentation;
#[cfg(target_os = "macos")]
pub(crate) mod renderer;
#[cfg(target_os = "macos")]
mod simulator_frame;
#[cfg(target_os = "macos")]
mod surface_open;
#[cfg(target_os = "macos")]
mod surface_state;

#[cfg(target_os = "macos")]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MacosUpdateSet {
    Retire,
    Open,
    Appearance,
}

#[cfg(target_os = "macos")]
pub(crate) struct MacosBrowserPlugin;

#[cfg(target_os = "macos")]
impl Plugin for MacosBrowserPlugin {
    fn build(&self, app: &mut App) {
        let metadata = PageMetadataMailbox::default();
        let lifecycle = PageLifecycleMailbox::default();
        let console = PageConsoleMailbox::default();
        let startup = Mutex::new(Some((metadata, lifecycle, console)));
        app.configure_sets(
            PostUpdate,
            WryWebViewSet::Sync.before(vmux_ecs::UiStateFlushSet),
        )
        .configure_sets(
            PostUpdate,
            vmux_ecs::UiStateFlushSet
                .after(crate::BrowserSystemSet::SyncWindowedFrames)
                .after(vmux_layout::projection::LayoutUiProjectionSet::Publish),
        )
        .configure_sets(
            PostUpdate,
            crate::BrowserSystemSet::HostFocusApplied
                .after(vmux_layout::presentation::NativePresentationSet::Finalize),
        )
        .configure_sets(
            Update,
            (
                PageDiscoverySet,
                MacosUpdateSet::Retire,
                MacosUpdateSet::Open,
                PageLifecycleSet::Interaction,
                PageLifecycleSet::Apply,
                PageLifecycleSet::Metadata,
                PageLifecycleSet::Dropdowns,
                PageLifecycleSet::Paint,
                MacosUpdateSet::Appearance,
            )
                .chain()
                .after(PageOpenSet::HandleKnownPages),
        )
        .add_message::<vmux_layout::presentation::NativeSurfaceReused>()
        .add_message::<vmux_ecs::overlay::PopupDismissRequest>()
        .add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
        .add_plugins((
            WryWebViewPlugin,
            NativeFocusPlugin,
            SurfacePresentationPlugin,
            PageLifecyclePlugin,
            PageDiscoveryPlugin,
            SurfaceOpenPlugin,
            PageRendererPlugin,
        ))
        .add_systems(Startup, move |mut commands: Commands| {
            let (metadata, lifecycle, console) = startup
                .lock()
                .unwrap()
                .take()
                .expect("page metadata runtime can only start once");
            commands.spawn((
                Name::new("Page metadata"),
                PageMetadataSender(metadata.clone()),
                PageMetadataReceiver(metadata),
                PageLifecycleSender(lifecycle.clone()),
                PageLifecycleReceiver(lifecycle),
                PageConsoleSender(console.clone()),
                PageConsoleReceiver(console),
            ));
        })
        .add_systems(First, accept_wakes);
    }
}

#[cfg(target_os = "macos")]
fn accept_wakes(_: bevy::ecs::system::NonSendMarker) {
    PageWaker::accept_wakes();
}

#[cfg(all(test, target_os = "macos"))]
mod tests;
