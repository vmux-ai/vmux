use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_command::CommandRuntimePlugin;
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::terminal::TerminalLaunch;
use vmux_ecs::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, CreatedAt, PageArchiveRequest,
    PageMetadata, PageOpenRequest, PaneStep, SplitAxis, UnixMillis, WorkspaceKind,
};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_history::LastActivatedAt;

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
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.register_stored::<ArchivedPage>()
            .register_stored::<ArchivedPagePosition>()
            .register_stored::<ArchivedTabPage>()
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
            .init_resource::<LayoutSettings>()
            .add_systems(
                Update,
                maintain
                    .after(topology::TopologySet)
                    .before(restore::RestoreAdmissionSet),
            );
    }
}

fn maintain(roots: Query<(Entity, &CreatedAt), With<topology::Root>>, mut commands: Commands) {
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

#[derive(SystemParam)]
pub(super) struct TabArchiveLayout<'w, 's> {
    focus: crate::stack::LayoutFocus<'w, 's>,
    surfaces: crate::hosted_page::StackSurface<'w, 's>,
    surface_metadata: Query<'w, 's, &'static PageMetadata, With<crate::Browser>>,
    stack_pages: Query<
        'w,
        's,
        (
            Entity,
            &'static PageMetadata,
            Option<&'static TerminalLaunch>,
            Option<&'static LastActivatedAt>,
            Option<&'static WorkspaceKind>,
        ),
        (With<Stack>, Without<Retiring>),
    >,
    child_of: Query<'w, 's, &'static ChildOf>,
    children_q: Query<'w, 's, &'static Children>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
    tabs: Query<'w, 's, (), With<Tab>>,
    stacks: Query<'w, 's, (), (With<Stack>, Without<Retiring>)>,
    pane_ids: Query<'w, 's, &'static PaneId>,
    splits: Query<'w, 's, &'static PaneSplit>,
    pane_sizes: Query<'w, 's, &'static PaneSize>,
    panes: Query<'w, 's, (), With<Pane>>,
    window_hierarchy: crate::window::WindowHierarchy<'w, 's>,
}

impl TabArchiveLayout<'_, '_> {
    pub(super) fn capture_stack(&self, stack: Entity, commands: &mut Commands) {
        let Some(request) = self.request(stack) else {
            return;
        };
        if let Some(bundle) = PageCaptureIntent::new(&request, UnixMillis::now().0, false) {
            let operation = commands
                .spawn((
                    vmux_ecs::Operation::bundle("archive.capture-page").unwrap(),
                    vmux_ecs::OperationRetained,
                    bundle,
                ))
                .id();
            commands.trigger(CapturePage { operation });
        }
    }

    fn request(&self, stack: Entity) -> Option<PageArchiveRequest> {
        self.request_page(stack, false)
    }

    fn request_page(&self, stack: Entity, include_empty: bool) -> Option<PageArchiveRequest> {
        let (_, metadata, launch, _, workspace) = self.stack_pages.get(stack).ok()?;
        let source = self.surfaces.current(stack);
        let metadata = source
            .and_then(|source| self.surface_metadata.get(source).ok())
            .unwrap_or(metadata);
        if metadata.url.is_empty() && !include_empty {
            return None;
        }
        let space = self.space_hierarchy.get(stack);
        let (leaf_pane_id, stack_index, pane_path) = self.pane_path(stack).unwrap_or_default();
        Some(PageArchiveRequest {
            source,
            url: metadata.url.clone(),
            title: metadata.title.clone(),
            space_id: self.space_hierarchy.id(stack).unwrap_or_default(),
            launch: launch.cloned(),
            tab_index: space.and_then(|space| self.tab_index(stack, space)),
            leaf_pane_id,
            stack_index,
            pane_path,
            workspace: workspace.copied(),
        })
    }

    fn tab_index(&self, stack: Entity, space: Entity) -> Option<usize> {
        let mut current = stack;
        let tab = loop {
            if self.tabs.contains(current) {
                break current;
            }
            current = self.child_of.get(current).ok()?.parent();
        };
        self.children_q
            .get(space)
            .ok()?
            .iter()
            .filter(|entity| self.tabs.contains(*entity))
            .position(|entity| entity == tab)
    }

    fn pane_path(&self, stack: Entity) -> Option<(String, usize, Vec<PaneStep>)> {
        let leaf = self.child_of.get(stack).ok()?.parent();
        if !self.panes.contains(leaf) {
            return None;
        }
        let leaf_pane_id = self.pane_ids.get(leaf).ok()?.0.clone();
        let stack_index = self
            .children_q
            .get(leaf)
            .ok()?
            .iter()
            .filter(|entity| self.stacks.contains(*entity))
            .position(|entity| entity == stack)?;

        let mut steps = Vec::new();
        let mut current = leaf;
        loop {
            let parent = self.child_of.get(current).ok()?.parent();
            if self.tabs.contains(parent) {
                break;
            }
            let split = self.splits.get(parent).ok()?;
            let pane_children = self
                .children_q
                .get(parent)
                .map(|children| {
                    children
                        .iter()
                        .filter(|entity| self.panes.contains(*entity))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let child_index = pane_children.iter().position(|entity| *entity == current)?;
            let flex_weights = pane_children
                .iter()
                .map(|entity| {
                    self.pane_sizes
                        .get(*entity)
                        .map(|size| size.flex_grow)
                        .unwrap_or(1.0)
                })
                .collect();
            steps.push(PaneStep {
                split_id: self.pane_ids.get(parent).ok()?.0.clone(),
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
    }
}
