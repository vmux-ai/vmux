use bevy::prelude::*;
use bevy_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision};
use bevy_cef::prelude::HostWindow;
use vmux_api::PageIcon;
use vmux_ecs::PageMetadata;
use vmux_layout::LayoutCef;
use vmux_layout::overlay::{LayoutOverlayDismissRevision, LayoutOverlayOpened};
use vmux_page::{LifecycleUpdate, PageInteractiveState};

use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use vmux_webview::mailbox::{
    PageLifecycleBatchEnvelope, PageLifecycleEnvelope, PageLifecycleReceiver, PageMetadataReceiver,
};

pub(crate) struct PageLifecyclePlugin;

impl Plugin for PageLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LayoutOverlayOpened>()
            .add_message::<PageLifecycleEnvelope>()
            .add_message::<PageLifecycleBatchEnvelope>()
            .configure_sets(
                Update,
                (
                    PageLifecycleSet::Interaction,
                    PageLifecycleSet::Apply,
                    PageLifecycleSet::Metadata,
                    PageLifecycleSet::Dropdowns,
                    PageLifecycleSet::Paint,
                )
                    .chain()
                    .after(crate::native_history::NativeHistoryReceiveSet),
            )
            .add_systems(
                Update,
                sync_interaction.in_set(PageLifecycleSet::Interaction),
            )
            .add_systems(
                Update,
                (receive, invalidate_documents, apply_semantic, apply_batches)
                    .chain()
                    .in_set(PageLifecycleSet::Apply),
            )
            .add_systems(Update, apply_metadata.in_set(PageLifecycleSet::Metadata))
            .add_systems(
                Update,
                dismiss_dropdowns.in_set(PageLifecycleSet::Dropdowns),
            )
            .add_systems(Update, mark_handoff_painted.in_set(PageLifecycleSet::Paint));
        let world = app.world_mut();
        if world
            .query::<&OpenPageDropdown>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Open page dropdown"), OpenPageDropdown::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PageLifecycleSet {
    Interaction,
    Apply,
    Metadata,
    Dropdowns,
    Paint,
}

#[derive(EntityEvent)]
pub(crate) struct ClosePageDropdownsRequested {
    #[event_target]
    pub(crate) surface: Entity,
}

#[derive(Component, Default)]
pub(crate) struct OpenPageDropdown(pub(crate) Option<Entity>);

fn receive(
    receiver: Single<&PageLifecycleReceiver>,
    mut batch_events: MessageWriter<PageLifecycleBatchEnvelope>,
    mut semantic_events: MessageWriter<PageLifecycleEnvelope>,
) {
    let mut batches = Vec::new();
    let mut semantic = Vec::new();
    receiver.0.drain_into(&mut batches, &mut semantic);
    for (key, batch) in batches {
        batch_events.write(PageLifecycleBatchEnvelope { key, batch });
    }
    for envelope in semantic {
        semantic_events.write(envelope);
    }
}

fn invalidate_documents(
    mut batches: MessageReader<PageLifecycleBatchEnvelope>,
    mut semantic: MessageReader<PageLifecycleEnvelope>,
    pages: Query<(
        &HostedSurfaceGeneration,
        &BinIpcEpoch,
        &BinIpcNavigationRevision,
    )>,
    mut history: crate::native_history::HistoryClaims,
) {
    let semantic: Vec<_> = semantic.read().collect();
    for envelope in batches.read() {
        let key = &envelope.key;
        let batch = &envelope.batch;
        let Some(at) = batch.document_observed_at else {
            continue;
        };
        let Ok((generation, epoch, navigation)) = pages.get(key.webview) else {
            continue;
        };
        if generation.0 != key.generation || epoch.0 != key.ipc_epoch {
            continue;
        }
        let mut latest_navigation = navigation.0;
        for envelope in &semantic {
            if envelope.webview != key.webview
                || envelope.generation != key.generation
                || envelope.ipc_epoch != key.ipc_epoch
            {
                continue;
            }
            if let LifecycleUpdate::Navigated(revision) = envelope.update
                && revision == envelope.navigation_revision
                && revision >= latest_navigation
            {
                latest_navigation = revision;
            }
        }
        if latest_navigation == key.navigation_revision {
            history.invalidate(key.webview, at);
        }
    }
}

fn apply_semantic(
    mut semantic: MessageReader<PageLifecycleEnvelope>,
    mut pages: Query<(
        &HostedSurfaceGeneration,
        &BinIpcEpoch,
        &mut BinIpcNavigationRevision,
        &mut crate::HostedPageLifecycle,
    )>,
    blocked: Query<(), With<vmux_layout::hosted_page::SurfaceBlocked>>,
    hierarchy: vmux_layout::window::WindowHierarchy,
    mut layouts: Query<(Entity, &HostWindow, &mut LayoutOverlayDismissRevision), With<LayoutCef>>,
    mut open_dropdowns: Query<&mut OpenPageDropdown>,
    mut history: crate::native_history::HistoryClaims,
    mut commands: Commands,
) {
    let Ok(mut open_dropdown) = open_dropdowns.single_mut() else {
        return;
    };
    for envelope in semantic.read() {
        let Ok((generation, epoch, mut navigation, mut page)) = pages.get_mut(envelope.webview)
        else {
            continue;
        };
        if generation.0 != envelope.generation || epoch.0 != envelope.ipc_epoch {
            continue;
        }
        match envelope.update {
            LifecycleUpdate::Navigated(revision) => {
                if revision != envelope.navigation_revision || revision < navigation.0 {
                    continue;
                }
                navigation.0 = revision;
                history.invalidate(envelope.webview, envelope.at);
                page.navigation_revision = page.navigation_revision.max(revision);
                page.hydration_frame_count = None;
                continue;
            }
            LifecycleUpdate::DropdownOpened
            | LifecycleUpdate::PageInteracted
            | LifecycleUpdate::HistoryRequested(_) => {}
            _ => continue,
        }
        if navigation.0 != envelope.navigation_revision || blocked.contains(envelope.webview) {
            continue;
        }
        let previous = match envelope.update {
            LifecycleUpdate::HistoryRequested(direction) => {
                let operation = match direction {
                    vmux_page::HistoryDirection::Back => crate::NavigationOperation::Back,
                    vmux_page::HistoryDirection::Forward => crate::NavigationOperation::Forward,
                };
                if !history.claim(envelope.webview, operation, envelope.at) {
                    continue;
                }
                commands.write_message(crate::NavigationRequest::surface(
                    envelope.webview,
                    operation,
                ));
                continue;
            }
            LifecycleUpdate::DropdownOpened => open_dropdown
                .0
                .replace(envelope.webview)
                .filter(|previous| *previous != envelope.webview),
            LifecycleUpdate::PageInteracted => match open_dropdown.0 {
                Some(previous) if previous != envelope.webview => {
                    open_dropdown.0 = None;
                    Some(previous)
                }
                _ => None,
            },
            _ => continue,
        };
        if let Some(previous) = previous {
            commands.trigger(ClosePageDropdownsRequested { surface: previous });
        }
        if layouts.contains(envelope.webview) {
            continue;
        }
        let Some(source_window) = hierarchy.get(envelope.webview) else {
            continue;
        };
        let Some((layout, _, mut revision)) = layouts
            .iter_mut()
            .find(|(_, host, _)| host.0 == source_window)
        else {
            continue;
        };
        revision.0 = revision.0.wrapping_add(1).max(1);
        commands.trigger(
            vmux_ecs::UiStateWrite::<vmux_layout::state::LayoutUiState>::from_event(
                layout,
                &vmux_layout::event::LayoutOverlayDismissEffect {
                    revision: revision.0,
                },
            ),
        );
    }
}

fn apply_batches(
    mut batches: MessageReader<PageLifecycleBatchEnvelope>,
    mut pages: Query<(
        &HostedSurfaceGeneration,
        &BinIpcEpoch,
        &BinIpcNavigationRevision,
        &mut crate::HostedPageLifecycle,
    )>,
    handoffs: Query<(), With<vmux_layout::hosted_page::SurfaceHandoff>>,
    mut commands: Commands,
) {
    for envelope in batches.read() {
        let key = &envelope.key;
        let batch = &envelope.batch;
        let Ok((generation, epoch, navigation, mut page)) = pages.get_mut(key.webview) else {
            continue;
        };
        if generation.0 != key.generation || navigation.0 != key.navigation_revision {
            continue;
        }
        let current_epoch = epoch.0 == key.ipc_epoch;
        if !current_epoch {
            continue;
        }
        page.navigation_revision = page.navigation_revision.max(navigation.0);
        if batch.mounts > 0 {
            page.mount_revision = page.mount_revision.wrapping_add(batch.mounts);
            page.navigation_revision = page.navigation_revision.max(1);
        }
        if batch.remounts > 0 {
            page.remount_revision = page.remount_revision.wrapping_add(batch.remounts);
            page.hydration_frame_count = None;
        }
        if batch.ready == Some(navigation.0) {
            commands
                .entity(key.webview)
                .remove::<vmux_layout::Loading>();
            commands.trigger(vmux_ecs::UiPageReady { page: key.webview });
        }
        if let Some(pending) = batch.frame_pending {
            page.frame_pending = pending;
        }
        if let Some(revision) = batch.frame_delivered {
            page.frame_revision_delivered = page.frame_revision_delivered.max(revision);
        }
        if batch.frames_applied > 0 {
            page.frames_applied = page
                .frames_applied
                .wrapping_add(batch.frames_applied)
                .max(1);
        }
        if let Some(revision) = batch.frame_applied {
            page.frame_revision_applied = page.frame_revision_applied.max(revision);
        }
        if batch.remounts > 0 {
            page.frame_revision_painted = 0;
        }
        if let Some(revision) = batch.frame_painted {
            page.frame_revision_painted = page.frame_revision_painted.max(revision);
        }
        if batch.frame_failed == Some(navigation.0) && handoffs.contains(key.webview) {
            commands
                .entity(key.webview)
                .try_insert(vmux_layout::hosted_page::SurfaceHandoffFailed);
        }
        page.ui_events = page.ui_events.wrapping_add(batch.ui_events);
        page.host_events = page.host_events.wrapping_add(batch.host_events);
        if batch.host_events > 0 && page.hydration_frame_count.is_none() {
            page.hydration_frame_count = Some(page.frames_applied);
        }
        if batch.listeners_cleared {
            page.listeners = batch.listeners_added;
        } else {
            page.listeners = page.listeners.saturating_add(batch.listeners_added);
        }
        let measurements = if batch.measurements_cleared {
            0
        } else {
            page.measurements
        };
        page.measurements = if batch.measurement_delta >= 0 {
            measurements.saturating_add(batch.measurement_delta as usize)
        } else {
            measurements.saturating_sub(batch.measurement_delta.unsigned_abs() as usize)
        };
    }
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

fn dismiss_dropdowns(
    mut opened: MessageReader<LayoutOverlayOpened>,
    layouts: Query<&HostWindow, With<LayoutCef>>,
    surfaces: Query<&HostedSurface>,
    mut open_dropdowns: Query<&mut OpenPageDropdown>,
    mut commands: Commands,
) {
    let Ok(mut open_dropdown) = open_dropdowns.single_mut() else {
        return;
    };
    for event in opened.read() {
        let Ok(host) = layouts.get(event.layout) else {
            continue;
        };
        let Some(owner) = open_dropdown.0 else {
            continue;
        };
        let Ok(surface_state) = surfaces.get(owner) else {
            open_dropdown.0 = None;
            continue;
        };
        if surface_state.window != host.0 {
            continue;
        }
        commands.trigger(ClosePageDropdownsRequested { surface: owner });
        open_dropdown.0 = None;
    }
}

fn mark_handoff_painted(
    pending: Query<
        (
            Entity,
            &crate::HostedPageLifecycle,
            &vmux_layout::hosted_page::SurfaceHandoff,
            &ChildOf,
        ),
        (
            With<vmux_layout::hosted_page::SurfaceHandoff>,
            Without<vmux_layout::hosted_page::SurfacePaintReady>,
        ),
    >,
    navigations: Query<&vmux_ecs::PageNavigation>,
    mut commands: Commands,
) {
    for (entity, lifecycle, handoff, parent) in &pending {
        let Ok(navigation) = navigations.get(parent.parent()) else {
            continue;
        };
        if !vmux_ecs::PageNavigationOps(*navigation).matches(handoff.navigation) {
            continue;
        }
        let painted_after = lifecycle.navigation_revision > handoff.baseline_navigation_revision
            && lifecycle.frame_revision_painted >= lifecycle.navigation_revision;
        if !handoff.navigation_started || !painted_after {
            continue;
        }
        commands
            .entity(entity)
            .insert(vmux_layout::hosted_page::SurfacePaintReady);
    }
}

fn sync_interaction(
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
    mut states: Query<&mut PageInteractiveState>,
    mut commands: Commands,
) {
    for entity in &blocked {
        if let Ok(mut state) = states.get_mut(entity) {
            *state = state.with_interactive(false);
            commands
                .entity(entity)
                .try_insert(BinIpcEpoch(state.ipc_epoch));
        }
    }
    for entity in &restore {
        let mut entity_commands = commands.entity(entity);
        if let Ok(mut state) = states.get_mut(entity) {
            *state = state.with_interactive(true);
            entity_commands.try_insert(BinIpcEpoch(state.ipc_epoch));
        }
        entity_commands.try_remove::<vmux_layout::hosted_page::SurfaceInteractionRestore>();
        commands.queue_silenced(bevy::ecs::system::command::trigger(
            vmux_ecs::page::PageActivated::new(entity),
        ));
    }
}

#[cfg(test)]
mod tests;
