use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_api::bookmark::BookmarkStateEvent;
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{CascadeRemovePlugin, PageIdentity, PageMetadata};

use crate::cef::LayoutCef;
use crate::event::{LayoutGeometry, PaneTreeState, StackNavigationState, TabListState};
use crate::presentation::PresentationFlushSet;
use crate::window::{FocusedWindow, WindowHierarchy};

use bookmarks::BookmarksPlugin;
use dirty::DirtyPlugin;
use geometry::GeometryPlugin;
pub use geometry::{LayoutFixedOffsets, LayoutWindowPadding};
use panes::PanesPlugin;
use stacks::StacksPlugin;
pub use tabs::TabProjectionData;
use tabs::TabsPlugin;
use update_notice::UpdateNoticePlugin;
pub use update_notice::UpdateNoticeReceipt;

mod bookmarks;
mod dirty;
mod geometry;
mod panes;
mod stacks;
mod tabs;
mod update_notice;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutStateSourceSet {
    MarkDirty,
}

pub struct LayoutStateSourcePlugin;

impl Plugin for LayoutStateSourcePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_revision)
            .configure_sets(
                PostUpdate,
                LayoutStateSourceSet::MarkDirty
                    .after(PresentationFlushSet)
                    .before(vmux_ecs::LayoutProjectionSet::Source),
            )
            .add_plugins((
                CascadeRemovePlugin::<
                    LayoutCef,
                    (
                        ProjectionReceipt<LayoutGeometry>,
                        ProjectionReceipt<StackNavigationState>,
                        ProjectionReceipt<PaneTreeState>,
                        ProjectionReceipt<BookmarkStateEvent>,
                        ProjectionReceipt<TabListState>,
                    ),
                >::default(),
                DirtyPlugin,
                GeometryPlugin,
                StacksPlugin,
                PanesPlugin,
                TabsPlugin,
                BookmarksPlugin,
                UpdateNoticePlugin,
            ));
    }
}

pub struct PagePresentation<'a> {
    pub metadata: &'a PageMetadata,
    pub identity: Option<&'a PageIdentity>,
    pub title: String,
}

impl<'a> PagePresentation<'a> {
    pub fn resolve(
        pending: Option<&'a PageMetadata>,
        presented: Option<&'a PageMetadata>,
        identity: Option<&'a PageIdentity>,
    ) -> Option<Self> {
        let metadata = pending
            .filter(|metadata| !metadata.url.is_empty())
            .or(presented)?;
        let identity = presented
            .is_some_and(|presented| presented.url == metadata.url)
            .then_some(identity)
            .flatten();
        Some(Self::from_metadata(metadata, identity))
    }

    pub fn from_metadata(metadata: &'a PageMetadata, identity: Option<&'a PageIdentity>) -> Self {
        let title = match identity.and_then(|identity| identity.title.as_deref()) {
            Some(title) if !title.is_empty() => title.to_string(),
            _ => metadata.title.clone(),
        };
        Self {
            metadata,
            identity,
            title,
        }
    }
}

#[derive(SystemParam)]
pub struct FocusedLayout<'w, 's> {
    focused: FocusedWindow<'w, 's>,
    layouts: Query<'w, 's, (Entity, Ref<'static, PageReady>), With<LayoutCef>>,
    pub hierarchy: WindowHierarchy<'w, 's>,
}

impl FocusedLayout<'_, '_> {
    pub fn get(&self) -> Option<(Entity, bool)> {
        let entity = if self.hierarchy.is_empty() {
            self.layouts.iter().next().map(|(entity, _)| entity)
        } else if let Some(window) = self.focused.entity() {
            self.layouts.iter().find_map(|(entity, _)| {
                (self.hierarchy.get(entity) == Some(window)).then_some(entity)
            })
        } else {
            None
        }?;
        let (_, ready) = self.layouts.get(entity).ok()?;
        Some((entity, ready.is_changed()))
    }
}

fn spawn_revision(mut commands: Commands) {
    commands.spawn((
        Name::new("Page state revision"),
        StateRevision::default(),
        LayoutGeometryRevision::default(),
    ));
}

#[derive(Component, Default)]
pub struct StateRevision(pub u64);

#[derive(Component, Default)]
pub struct LayoutGeometryRevision(pub u64);

#[derive(Component)]
pub struct ProjectionReceipt<T: Send + Sync + 'static> {
    revision: u64,
    body: String,
    payload: PhantomData<fn() -> T>,
}

#[derive(SystemParam)]
pub struct LayoutDelivery<'w, 's> {
    browsers: Option<NonSend<'w, Browsers>>,
    layouts: Query<'w, 's, Has<UiIpcReady>, With<LayoutCef>>,
}

impl LayoutDelivery<'_, '_> {
    pub fn available(&self, entity: Entity) -> bool {
        let Ok(surface_ready) = self.layouts.get(entity) else {
            return false;
        };
        surface_ready
            || self
                .browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity))
    }
}

#[derive(SystemParam)]
pub struct LayoutProjection<'w, 's, T: Send + Sync + 'static> {
    pub commands: Commands<'w, 's>,
    delivery: LayoutDelivery<'w, 's>,
    pub layout: FocusedLayout<'w, 's>,
    revision: Single<'w, 's, &'static StateRevision>,
    receipts: Query<
        'w,
        's,
        (
            Ref<'static, LayoutCef>,
            Option<&'static ProjectionReceipt<T>>,
        ),
    >,
}

#[derive(Clone, Copy)]
pub struct ProjectionTarget {
    pub entity: Entity,
    revision: u64,
    page_ready_changed: bool,
}

impl<T: Send + Sync + 'static> LayoutProjection<'_, '_, T> {
    pub fn target(&self) -> Option<ProjectionTarget> {
        self.target_for_revision(self.revision.0, false)
    }

    pub fn target_for(&self, force: bool) -> Option<ProjectionTarget> {
        self.target_for_revision(self.revision.0, force)
    }

    pub(super) fn target_for_revision(
        &self,
        revision: u64,
        force: bool,
    ) -> Option<ProjectionTarget> {
        let (entity, ready_changed) = self.layout.get()?;
        if !self.delivery.available(entity) {
            return None;
        }
        let (owner, receipt) = self.receipts.get(entity).ok()?;
        let page_ready_changed = ready_changed || owner.is_added();
        if !force
            && !page_ready_changed
            && receipt.is_some_and(|receipt| receipt.revision == revision)
        {
            return None;
        }
        Some(ProjectionTarget {
            entity,
            revision,
            page_ready_changed,
        })
    }

    pub fn should_emit(&mut self, target: ProjectionTarget, body: String) -> bool {
        let previous = self
            .receipts
            .get(target.entity)
            .ok()
            .and_then(|(_, receipt)| receipt);
        let changed =
            target.page_ready_changed || previous.is_none_or(|previous| previous.body != body);
        self.commands
            .entity(target.entity)
            .insert(ProjectionReceipt::<T> {
                revision: target.revision,
                body,
                payload: PhantomData,
            });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_cef::prelude::HostWindow;
    use vmux_ecs::LastActivatedAt;
    use vmux_ecs::{Active, UiStateWrite};

    use crate::pane::Pane;
    use crate::stack::Stack;
    use crate::state::LayoutUiState;
    use crate::tab::Tab;

    #[test]
    fn surface_ready_layout_emits_without_cef_browsers() {
        #[derive(Resource, Default)]
        struct Seen {
            tabs: bool,
            panes: bool,
            layout: bool,
        }

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, LayoutStateSourcePlugin))
            .init_resource::<Seen>()
            .add_observer(
                |write: On<UiStateWrite<LayoutUiState>>, mut seen: ResMut<Seen>| {
                    let patch = &write.update;
                    seen.tabs |= patch.tabs.is_some();
                    seen.panes |= patch.pane_tree.is_some();
                    seen.layout |= patch.layout.is_some();
                },
            );
        let window = app.world_mut().spawn((Window::default(), Active)).id();
        let root = app.world_mut().spawn(HostWindow(window)).id();
        app.world_mut()
            .spawn((LayoutCef, PageReady {}, UiIpcReady, ChildOf(root)));
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(1), ChildOf(root)))
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane, Active, LastActivatedAt(1), ChildOf(tab)))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                Active,
                LastActivatedAt(1),
                ChildOf(pane),
                PageMetadata {
                    title: "Terminal".into(),
                    url: "vmux://terminal/".into(),
                    ..Default::default()
                },
            ))
            .id();
        let active = crate::active_pane::ActiveStack {
            tab: Some(tab),
            pane: Some(pane),
            stack: Some(stack),
        };
        app.world_mut().spawn(active.local_bundle());

        app.update();

        let seen = app.world().resource::<Seen>();
        assert!(seen.tabs);
        assert!(seen.panes);
        assert!(seen.layout);
    }
}
