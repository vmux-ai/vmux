use std::convert::Infallible;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemState};
use vmux_contract::WorkspaceKind;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::terminal::TerminalLaunch;
use vmux_contract::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
use vmux_ecs::{CreatedAt, PageMetadata, PageOpenRequest, UnixMillis};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;
use vmux_manifest::settings::SettingsSection;

use super::command::LayoutRequestSet;
use crate::TabLayoutSpawnRequest;
use crate::pane::{Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection};
use crate::presentation::Retiring;
use crate::settings::LayoutSettings;
use crate::space::SpaceHierarchy;
use crate::stack::{CloseStackRequest, Stack};
use crate::tab::{CloseTabRequest, Tab};
use page_capture::{CapturePage, PageCaptureIntent};

mod page_capture;
mod reopen;
mod restore;
mod tab_capture;
mod tab_close;
#[cfg(test)]
mod tests;
mod topology;

pub struct ArchivePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CaptureEarlySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CaptureLateSet;

impl Plugin for ArchivePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_plugins((
            WorkspaceStoredPlugin::<ArchivedPage>::default(),
            WorkspaceStoredPlugin::<ArchivedPagePosition>::default(),
            WorkspaceStoredPlugin::<ArchivedTabPage>::default(),
        ))
        .register_type::<PaneStep>()
        .register_type::<SplitAxis>()
        .register_type::<Vec<PaneStep>>()
        .add_plugins((
            topology::TopologyPlugin,
            restore::RestorePlugin,
            page_capture::PageCapturePlugin,
            tab_close::TabClosePlugin,
            reopen::ReopenPlugin,
        ))
        .add_message::<PageArchiveRequest>()
        .add_message::<CloseStackRequest>()
        .add_message::<CloseTabRequest>()
        .add_message::<TabLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>()
        .add_systems(
            Update,
            maintain
                .after(topology::TopologySet)
                .before(restore::RestoreAdmissionSet),
        );
        <LayoutSettings as SettingsSection>::ensure_in(app.world_mut());
    }
}

fn maintain(roots: Populated<(Entity, &CreatedAt), With<topology::Root>>, mut commands: Commands) {
    let now = UnixMillis::now().0;
    let mut retained = Vec::new();
    for (root, closed_at) in &roots {
        if now - closed_at.0 > topology::Root::TTL_MS {
            commands.entity(root).despawn();
        } else {
            retained.push((closed_at.0, root));
        }
    }
    retained.sort_by_key(|(closed_at, root)| (*closed_at, root.to_bits()));
    let excess = retained.len().saturating_sub(topology::Root::CAPACITY);
    for (_, root) in retained.into_iter().take(excess) {
        commands.entity(root).despawn();
    }
}

pub(super) struct CaptureStack {
    pub(super) stack: Entity,
}

impl Command for CaptureStack {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(Some(request)) = (ResolveArchivePage {
            stack: self.stack,
            include_empty: false,
        })
        .apply(world)
            && let Ok(intent) = PageCaptureIntent::try_from((&request, UnixMillis::now().0))
        {
            let operation = world
                .spawn((
                    vmux_ecs::OperationBundle::named("archive.capture-page"),
                    vmux_ecs::OperationRetained,
                    intent,
                ))
                .id();
            world.trigger(CapturePage { operation });
        }
    }
}

pub(super) struct ResolveArchivePage {
    pub(super) stack: Entity,
    pub(super) include_empty: bool,
}

impl Command for ResolveArchivePage {
    type Out = Result<Option<PageArchiveRequest>, Infallible>;

    fn apply(self, world: &mut World) -> Self::Out {
        let stack = self.stack;
        let Some(metadata) = world
            .get::<PageMetadata>(stack)
            .filter(|_| {
                world.get::<Stack>(stack).is_some() && world.get::<Retiring>(stack).is_none()
            })
            .cloned()
        else {
            return Ok(None);
        };
        let mut state =
            SystemState::<(crate::hosted_page::StackSurface, SpaceHierarchy)>::new(world);
        let Ok((surfaces, spaces)) = state.get(world) else {
            return Ok(None);
        };
        let (source, space, space_id) = (
            surfaces.current(stack),
            spaces.get(stack),
            spaces.id(stack).unwrap_or_default(),
        );
        let metadata = source
            .filter(|source| world.get::<crate::Browser>(*source).is_some())
            .and_then(|source| world.get::<PageMetadata>(source).cloned())
            .unwrap_or(metadata);
        if metadata.url.is_empty() && !self.include_empty {
            return Ok(None);
        }
        let tab_index = space.and_then(|space| {
            let mut current = stack;
            let tab = loop {
                if world.get::<Tab>(current).is_some() {
                    break current;
                }
                current = world.get::<ChildOf>(current)?.parent();
            };
            world
                .get::<Children>(space)?
                .iter()
                .filter(|entity| world.get::<Tab>(*entity).is_some())
                .position(|entity| entity == tab)
        });
        let pane_path = (|| -> Option<(String, usize, Vec<PaneStep>)> {
            let leaf = world.get::<ChildOf>(stack)?.parent();
            world.get::<Pane>(leaf)?;
            let leaf_pane_id = world.get::<PaneId>(leaf)?.0.clone();
            let stack_index = world
                .get::<Children>(leaf)?
                .iter()
                .filter(|entity| {
                    world.get::<Stack>(*entity).is_some()
                        && world.get::<Retiring>(*entity).is_none()
                })
                .position(|entity| entity == stack)?;
            let mut steps = Vec::new();
            let mut current = leaf;
            loop {
                let parent = world.get::<ChildOf>(current)?.parent();
                if world.get::<Tab>(parent).is_some() {
                    break;
                }
                let split = world.get::<PaneSplit>(parent)?;
                let panes: Vec<Entity> = world
                    .get::<Children>(parent)?
                    .iter()
                    .filter(|entity| world.get::<Pane>(*entity).is_some())
                    .collect();
                let child_index = panes.iter().position(|entity| *entity == current)?;
                let flex_weights = panes
                    .iter()
                    .map(|entity| world.get::<PaneSize>(*entity).map_or(1.0, |s| s.flex_grow))
                    .collect();
                steps.push(PaneStep {
                    split_id: world.get::<PaneId>(parent)?.0.clone(),
                    axis: match split.direction {
                        PaneSplitDirection::Row => SplitAxis::Row,
                        PaneSplitDirection::Column => SplitAxis::Column,
                    },
                    child_index,
                    flex_weights,
                });
                current = parent;
            }
            steps.reverse();
            Some((leaf_pane_id, stack_index, steps))
        })();
        let (leaf_pane_id, stack_index, pane_path) = pane_path.unwrap_or_default();
        Ok(Some(PageArchiveRequest {
            source,
            url: metadata.url,
            title: metadata.title,
            space_id,
            launch: world.get::<TerminalLaunch>(stack).cloned(),
            tab_index,
            leaf_pane_id,
            stack_index,
            pane_path,
            workspace: world.get::<WorkspaceKind>(stack).copied(),
        }))
    }
}
