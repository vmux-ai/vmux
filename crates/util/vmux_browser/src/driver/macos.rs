use std::sync::Mutex;

use bevy::prelude::*;
use bevy_cef_core::prelude::{BinIpcEpoch, BinIpcNavigationRevision};
use vmux_api::PageIcon;
use vmux_ecs::{PageMetadata, PageOpenSet};

use super::native_focus::{HostedSurfaceGeneration, NativeFocusPlugin};
use discovery::PageDiscoveryPlugin;
use embedder::PageWaker;
use lifecycle::{OpenPageDropdown, PageLifecyclePlugin, PageLifecycleSet};
use mailbox::{
    PageLifecycleMailbox, PageLifecycleReceiver, PageLifecycleSender, PageMetadataMailbox,
    PageMetadataReceiver, PageMetadataSender,
};
use presentation::SurfacePresentationPlugin;
use renderer::{PageRenderer, PageRendererPlugin};
use surface_open::SurfaceOpenPlugin;

mod discovery;
mod embedder;
mod lifecycle;
mod mailbox;
mod presentation;
mod renderer;
mod simulator_frame;
mod surface_open;
mod surface_state;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MacosUpdateSet {
    Discover,
    Open,
    Interaction,
    Metadata,
    Dropdowns,
    Paint,
    Appearance,
}

pub(super) struct MacosBrowserPlugin;

impl Plugin for MacosBrowserPlugin {
    fn build(&self, app: &mut App) {
        let metadata = PageMetadataMailbox::default();
        let lifecycle = PageLifecycleMailbox::default();
        let startup = Mutex::new(Some((metadata, lifecycle)));
        app.configure_sets(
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
                MacosUpdateSet::Discover,
                MacosUpdateSet::Open,
                MacosUpdateSet::Interaction,
                PageLifecycleSet,
                MacosUpdateSet::Metadata,
                MacosUpdateSet::Dropdowns,
                MacosUpdateSet::Paint,
                MacosUpdateSet::Appearance,
            )
                .chain()
                .after(PageOpenSet::HandleKnownPages),
        )
        .add_message::<vmux_layout::presentation::NativeSurfaceReused>()
        .add_message::<vmux_ecs::overlay::PopupDismissRequest>()
        .add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
        .add_plugins((
            NativeFocusPlugin,
            SurfacePresentationPlugin,
            PageLifecyclePlugin,
            PageDiscoveryPlugin,
            SurfaceOpenPlugin,
            PageRendererPlugin,
        ))
        .init_resource::<OpenPageDropdown>()
        .add_systems(Startup, move |mut commands: Commands| {
            let (metadata, lifecycle) = startup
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
            ));
        })
        .add_systems(First, accept_wakes)
        .add_systems(
            Update,
            sync_surface_interaction.in_set(MacosUpdateSet::Interaction),
        )
        .add_systems(Update, apply_metadata.in_set(MacosUpdateSet::Metadata));
    }
}

fn accept_wakes(_: bevy::ecs::system::NonSendMarker) {
    PageWaker::accept_wakes();
}

fn apply_metadata(
    receiver: Single<&PageMetadataReceiver>,
    mut pages: Query<(
        &HostedSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
        &mut PageMetadata,
    )>,
) {
    let mut updates = Vec::new();
    receiver.0.drain_into(&mut updates);
    for update in updates.drain(..) {
        let Ok((generation, navigation, epoch, mut metadata)) = pages.get_mut(update.webview)
        else {
            continue;
        };
        if generation.0 != update.generation
            || navigation.0 != update.navigation_revision
            || epoch.0 != update.ipc_epoch
        {
            continue;
        }
        if metadata.url != update.page_url {
            continue;
        }
        if let Some(title) = update.title
            && !title.is_empty()
        {
            metadata.title = title;
        }
        if let Some(favicon) = update.favicon
            && !favicon.is_empty()
            && !metadata.url.starts_with("vmux://")
        {
            metadata.icon = PageIcon::favicon(favicon);
        }
    }
}

fn sync_surface_interaction(
    blocked: Query<
        Entity,
        Or<(
            Added<vmux_layout::hosted_page::SurfaceBlocked>,
            Added<vmux_ecs::PageTransition>,
        )>,
    >,
    restore: Query<
        Entity,
        (
            With<vmux_layout::hosted_page::SurfaceInteractionRestore>,
            Without<vmux_layout::hosted_page::SurfaceBlocked>,
            Without<vmux_ecs::PageTransition>,
        ),
    >,
    renderer: Option<NonSend<PageRenderer>>,
    mut commands: Commands,
) {
    let Some(renderer) = renderer else {
        return;
    };
    for entity in &blocked {
        if let Some(surface) = renderer.active.get(&entity) {
            let epoch = surface.set_interactive(false);
            commands.entity(entity).try_insert(BinIpcEpoch(epoch));
        }
    }
    for entity in &restore {
        let mut entity_commands = commands.entity(entity);
        if let Some(surface) = renderer.active.get(&entity) {
            let epoch = surface.set_interactive(true);
            entity_commands.try_insert(BinIpcEpoch(epoch));
        }
        entity_commands.try_remove::<vmux_layout::hosted_page::SurfaceInteractionRestore>();
        commands.queue_silenced(bevy::ecs::system::command::trigger(
            vmux_ecs::page::PageActivated::new(entity),
        ));
    }
}

#[cfg(test)]
mod tests;
