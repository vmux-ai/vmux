use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use ron::ser;
use vmux_api::bookmark::BookmarkStateEvent;
use vmux_cef::prelude::Browsers;
pub use vmux_contract::layout::{LayoutGeometryRevision, ProjectionReceipt, StateRevision};
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{CascadeRemovePlugin, PageIdentity, PageMetadata, UiStateWrite};

use crate::cef::LayoutCef;
use crate::event::{LayoutGeometry, PaneTreeState, StackNavigationState, TabListState};
use crate::presentation::PresentationFlushSet;
use crate::projection::{
    BookmarkProjection, LayoutUiProjectionSet, PaneTreeProjection, StackProjection,
};
use crate::state::LayoutUiState;
use crate::window::{FocusedWindow, WindowHierarchy};

use bookmarks::BookmarkRows;
use dirty::DirtyPlugin;
use geometry::GeometryPlugin;
pub use geometry::{LayoutFixedOffsets, LayoutWindowPadding};
use panes::PaneRows;
use stacks::NavigationRows;
pub use tabs::TabProjectionData;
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
                    .before(vmux_ecs::LayoutProjectionSet::Source)
                    .before(LayoutUiProjectionSet::Source),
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
                UpdateNoticePlugin,
            ))
            .add_systems(
                PostUpdate,
                (push_stacks, push_panes, push_tabs, push_bookmarks)
                    .in_set(LayoutUiProjectionSet::Source),
            );
    }
}

pub struct PagePresentation<'a> {
    pub metadata: &'a PageMetadata,
    pub identity: Option<&'a PageIdentity>,
    pub title: String,
}

impl<'a> From<(&'a PageMetadata, Option<&'a PageIdentity>)> for PagePresentation<'a> {
    fn from((metadata, identity): (&'a PageMetadata, Option<&'a PageIdentity>)) -> Self {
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

impl<'a>
    TryFrom<(
        Option<&'a PageMetadata>,
        Option<&'a PageMetadata>,
        Option<&'a PageIdentity>,
    )> for PagePresentation<'a>
{
    type Error = ();

    fn try_from(
        (pending, presented, identity): (
            Option<&'a PageMetadata>,
            Option<&'a PageMetadata>,
            Option<&'a PageIdentity>,
        ),
    ) -> Result<Self, Self::Error> {
        let metadata = pending
            .filter(|metadata| !metadata.url.is_empty())
            .or(presented)
            .ok_or(())?;
        let identity = presented
            .is_some_and(|presented| presented.url == metadata.url)
            .then_some(identity)
            .flatten();
        Ok(Self::from((metadata, identity)))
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

fn push_bookmarks(mut projection: LayoutProjection<BookmarkStateEvent>, rows: BookmarkRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let payload = rows.snapshot();
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(BookmarkProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

fn push_panes(mut projection: LayoutProjection<PaneTreeState>, rows: PaneRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let Some(payload) = rows.snapshot() else {
        return;
    };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(PaneTreeProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

fn push_stacks(mut projection: LayoutProjection<StackNavigationState>, mut rows: NavigationRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let payload = rows.snapshot();
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(StackProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

fn push_tabs(mut projection: LayoutProjection<TabListState>, tabs: TabProjectionData) {
    let Some(target) = projection.target() else {
        return;
    };
    let cef_e = target.entity;
    let payload = TabListState { tabs: tabs.rows() };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(cef_e, &payload));
}

#[derive(SystemParam)]
pub struct LayoutProjection<'w, 's, T: Send + Sync + 'static> {
    pub commands: Commands<'w, 's>,
    browsers: Option<NonSend<'w, Browsers>>,
    pub layout: FocusedLayout<'w, 's>,
    revision: Single<'w, 's, &'static StateRevision>,
    receipts: Query<
        'w,
        's,
        (
            Ref<'static, LayoutCef>,
            Has<UiIpcReady>,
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
        let (owner, surface_ready, receipt) = self.receipts.get(entity).ok()?;
        let delivery_ready = surface_ready
            || self
                .browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity));
        if !delivery_ready {
            return None;
        }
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
            .and_then(|(_, _, receipt)| receipt);
        let changed =
            target.page_ready_changed || previous.is_none_or(|previous| previous.body != body);
        self.commands
            .entity(target.entity)
            .insert(ProjectionReceipt::<T>::from((target.revision, body)));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_window::prelude::*;
    use vmux_cef::prelude::HostWindow;
    use vmux_ecs::Active;
    use vmux_ecs::LastActivatedAt;

    use crate::active_pane::LocalActiveStackBundle;
    use crate::pane::Pane;
    use crate::stack::Stack;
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
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            LayoutStateSourcePlugin,
        ))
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
        let root = app
            .world_mut()
            .spawn((HostWindow(window), crate::window::WindowHost(window)))
            .id();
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
        app.world_mut().spawn(LocalActiveStackBundle::from(active));

        app.update();

        let seen = app.world().resource::<Seen>();
        assert!(seen.tabs);
        assert!(seen.panes);
        assert!(seen.layout);
    }
}
