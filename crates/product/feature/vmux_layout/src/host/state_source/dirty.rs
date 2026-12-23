use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::HostWindow;
use vmux_api::bookmark::SmartBookmarkFolder;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::notify::AgentDoneUnseen;
use vmux_ecs::page::{HostHistory, PageReady};
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{
    Active, Bookmark, BookmarkOrder, Collapsed, Folder, PageIdentity, PageMetadata, Pin, Uuid,
};
use vmux_flex::prelude::*;
use vmux_git::{GitDiffSource, RepoInfoCache};

use crate::cef::{Browser, LayoutCef};
use crate::page_slot::Current;
use crate::pane::{Pane, PaneSplit, SideSheetCardCollapsed, SynchronizePanes, Zoomed};
use crate::presentation::Retiring;
use crate::settings::LayoutSettings;
use crate::side_sheet::{SideSheet, SideSheetPosition, SideSheetSectionsExpanded};
use crate::space::{CurrentSpace, Space, SpaceId};
use crate::stack::{FocusedStack, Stack};
use crate::tab::Tab;
use crate::toggle::{LayoutHidden, UrlBarHidden};
use crate::window::{FocusedWindow, VmuxWindow};
use crate::zen_peek::ZenPeek;
use crate::{Header, Loading, NavigationState, Open};

use super::{LayoutGeometryRevision, LayoutStateSourceSet, StateRevision};

pub(super) struct DirtyPlugin;

impl Plugin for DirtyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(retire_window_geometry)
            .add_observer(retire_window_focus)
            .add_systems(
                PostUpdate,
                (detect_window_changes, detect_state_changes)
                    .chain()
                    .in_set(LayoutStateSourceSet::MarkDirty),
            );
    }
}

type PageProjectionChanged = Or<(
    Changed<Current>,
    Changed<PageMetadata>,
    Changed<PageIdentity>,
    Changed<NavigationState>,
    Changed<HostHistory>,
    Changed<Loading>,
    Changed<GitDiffSource>,
    Changed<AgentDoneUnseen>,
)>;

type LayoutProjectionChanged = Or<(
    Changed<ChildOf>,
    Changed<Children>,
    Changed<LastActivatedAt>,
    Changed<Open>,
    Changed<SideSheetPosition>,
    Changed<SideSheetCardCollapsed>,
    Changed<Tab>,
    Changed<HostWindow>,
    Changed<SpaceId>,
    Changed<SideSheetSectionsExpanded>,
)>;

type LayoutGeometryChanged = Or<(
    Changed<Node>,
    Changed<Open>,
    Changed<SideSheetPosition>,
    Changed<HostWindow>,
    Changed<LayoutHidden>,
    Changed<UrlBarHidden>,
    Changed<ZenPeek>,
)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowGeometryState {
    width: u32,
    height: u32,
    scale: u32,
}

impl WindowGeometryState {
    fn of(window: &Window) -> Self {
        Self {
            width: window.resolution.physical_width(),
            height: window.resolution.physical_height(),
            scale: window.resolution.scale_factor().to_bits(),
        }
    }
}

#[derive(Component)]
struct WindowGeometryReceipt(WindowGeometryState);

#[derive(Component)]
struct WindowFocusReceipt(Option<Entity>);

fn retire_window_geometry(removed: On<Remove<Window>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<WindowGeometryReceipt>();
}

fn retire_window_focus(removed: On<Remove<StateRevision>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<WindowFocusReceipt>();
}

type LayoutMarkerChanged = Or<(
    Changed<Browser>,
    Changed<Header>,
    Changed<LayoutCef>,
    Changed<PageReady>,
    Changed<UiIpcReady>,
    Changed<SideSheet>,
    Changed<VmuxWindow>,
    Changed<Stack>,
    Changed<Pane>,
    Changed<PaneSplit>,
    Changed<Zoomed>,
    Changed<Space>,
    Changed<CurrentSpace>,
    Changed<Active>,
    Or<(
        Changed<LayoutHidden>,
        Changed<UrlBarHidden>,
        Changed<ZenPeek>,
        Changed<Retiring>,
        Changed<SynchronizePanes>,
    )>,
)>;

type BookmarkProjectionChanged = Or<(
    Changed<Uuid>,
    Changed<BookmarkOrder>,
    Changed<Bookmark>,
    Changed<Pin>,
    Changed<Folder>,
    Changed<Name>,
    Changed<Collapsed>,
    Changed<SmartBookmarkFolder>,
)>;

#[derive(SystemParam)]
struct StateChanges<'w, 's> {
    pages: Query<'w, 's, (), PageProjectionChanged>,
    layout: Query<'w, 's, (), LayoutProjectionChanged>,
    markers: Query<'w, 's, (), LayoutMarkerChanged>,
    bookmarks: Query<'w, 's, (), BookmarkProjectionChanged>,
}

#[derive(SystemParam)]
struct LayoutGeometryChanges<'w, 's> {
    changed: Query<'w, 's, (), LayoutGeometryChanged>,
}

impl LayoutGeometryChanges<'_, '_> {
    fn any(&self) -> bool {
        !self.changed.is_empty()
    }
}

impl StateChanges<'_, '_> {
    fn any(&self) -> bool {
        !self.pages.is_empty()
            || !self.layout.is_empty()
            || !self.markers.is_empty()
            || !self.bookmarks.is_empty()
    }
}

#[derive(SystemParam)]
struct PageStateRemovals<'w, 's> {
    current: RemovedComponents<'w, 's, Current>,
    browser: RemovedComponents<'w, 's, Browser>,
    child_of: RemovedComponents<'w, 's, ChildOf>,
    children: RemovedComponents<'w, 's, Children>,
    page_metadata: RemovedComponents<'w, 's, PageMetadata>,
    page_identity: RemovedComponents<'w, 's, PageIdentity>,
    page_ready: RemovedComponents<'w, 's, PageReady>,
    navigation: RemovedComponents<'w, 's, NavigationState>,
    history: RemovedComponents<'w, 's, HostHistory>,
    loading: RemovedComponents<'w, 's, Loading>,
    git_diff: RemovedComponents<'w, 's, GitDiffSource>,
    done: RemovedComponents<'w, 's, AgentDoneUnseen>,
    active: RemovedComponents<'w, 's, Active>,
    header: RemovedComponents<'w, 's, Header>,
    open: RemovedComponents<'w, 's, Open>,
    side_sheet: RemovedComponents<'w, 's, SideSheet>,
    side_sheet_position: RemovedComponents<'w, 's, SideSheetPosition>,
    collapsed_pane: RemovedComponents<'w, 's, SideSheetCardCollapsed>,
    vmux_window: RemovedComponents<'w, 's, VmuxWindow>,
    window: RemovedComponents<'w, 's, Window>,
    node: RemovedComponents<'w, 's, Node>,
    layout_cef: RemovedComponents<'w, 's, LayoutCef>,
    host_window: RemovedComponents<'w, 's, HostWindow>,
    tab: RemovedComponents<'w, 's, Tab>,
    stack: RemovedComponents<'w, 's, Stack>,
    last_activated: RemovedComponents<'w, 's, LastActivatedAt>,
    pane: RemovedComponents<'w, 's, Pane>,
    pane_split: RemovedComponents<'w, 's, PaneSplit>,
    zoomed: RemovedComponents<'w, 's, Zoomed>,
    sync_panes: RemovedComponents<'w, 's, SynchronizePanes>,
    space: RemovedComponents<'w, 's, Space>,
    space_id: RemovedComponents<'w, 's, SpaceId>,
    current_space: RemovedComponents<'w, 's, CurrentSpace>,
    sections_expanded: RemovedComponents<'w, 's, SideSheetSectionsExpanded>,
    uuid: RemovedComponents<'w, 's, Uuid>,
    bookmark_order: RemovedComponents<'w, 's, BookmarkOrder>,
    bookmark: RemovedComponents<'w, 's, Bookmark>,
    pin: RemovedComponents<'w, 's, Pin>,
    folder: RemovedComponents<'w, 's, Folder>,
    name: RemovedComponents<'w, 's, Name>,
    collapsed: RemovedComponents<'w, 's, Collapsed>,
    smart_folder: RemovedComponents<'w, 's, SmartBookmarkFolder>,
    layout_hidden: RemovedComponents<'w, 's, LayoutHidden>,
    url_bar_hidden: RemovedComponents<'w, 's, UrlBarHidden>,
    zen_peek: RemovedComponents<'w, 's, ZenPeek>,
    retiring: RemovedComponents<'w, 's, Retiring>,
}

impl PageStateRemovals<'_, '_> {
    fn changes(&mut self) -> PageStateRemovalChanges {
        let header = self.header.read().count() > 0;
        let open = self.open.read().count() > 0;
        let side_sheet = self.side_sheet.read().count() > 0;
        let side_sheet_position = self.side_sheet_position.read().count() > 0;
        let vmux_window = self.vmux_window.read().count() > 0;
        let window = self.window.read().count() > 0;
        let node = self.node.read().count() > 0;
        let host_window = self.host_window.read().count() > 0;
        let layout_hidden = self.layout_hidden.read().count() > 0;
        let url_bar_hidden = self.url_bar_hidden.read().count() > 0;
        let zen_peek = self.zen_peek.read().count() > 0;
        let geometry = header
            || open
            || side_sheet
            || side_sheet_position
            || vmux_window
            || window
            || node
            || host_window
            || layout_hidden
            || url_bar_hidden
            || zen_peek;
        let mut state = geometry;
        state |= self.current.read().count() > 0;
        state |= self.browser.read().count() > 0;
        state |= self.child_of.read().count() > 0;
        state |= self.children.read().count() > 0;
        state |= self.page_metadata.read().count() > 0;
        state |= self.page_identity.read().count() > 0;
        state |= self.page_ready.read().count() > 0;
        state |= self.navigation.read().count() > 0;
        state |= self.history.read().count() > 0;
        state |= self.loading.read().count() > 0;
        state |= self.git_diff.read().count() > 0;
        state |= self.done.read().count() > 0;
        state |= self.active.read().count() > 0;
        state |= self.collapsed_pane.read().count() > 0;
        state |= self.layout_cef.read().count() > 0;
        state |= self.tab.read().count() > 0;
        state |= self.stack.read().count() > 0;
        state |= self.last_activated.read().count() > 0;
        state |= self.pane.read().count() > 0;
        state |= self.pane_split.read().count() > 0;
        state |= self.zoomed.read().count() > 0;
        state |= self.sync_panes.read().count() > 0;
        state |= self.space.read().count() > 0;
        state |= self.space_id.read().count() > 0;
        state |= self.current_space.read().count() > 0;
        state |= self.sections_expanded.read().count() > 0;
        state |= self.uuid.read().count() > 0;
        state |= self.bookmark_order.read().count() > 0;
        state |= self.bookmark.read().count() > 0;
        state |= self.pin.read().count() > 0;
        state |= self.folder.read().count() > 0;
        state |= self.name.read().count() > 0;
        state |= self.collapsed.read().count() > 0;
        state |= self.smart_folder.read().count() > 0;
        state |= self.retiring.read().count() > 0;
        PageStateRemovalChanges { state, geometry }
    }
}

#[derive(Clone, Copy)]
struct PageStateRemovalChanges {
    state: bool,
    geometry: bool,
}

type RevisionWindowTarget<'w, 's> = Single<
    'w,
    's,
    (
        Entity,
        &'static mut StateRevision,
        &'static mut LayoutGeometryRevision,
        Option<&'static WindowFocusReceipt>,
    ),
>;

fn detect_window_changes(
    focused_window: FocusedWindow,
    windows: Query<
        (Entity, Ref<Window>, Option<&WindowGeometryReceipt>),
        Or<(Changed<Window>, Without<WindowGeometryReceipt>)>,
    >,
    mut revision: RevisionWindowTarget,
    mut commands: Commands,
) {
    let current = focused_window.entity();
    let (owner, state_revision, geometry_revision, focus) = &mut *revision;
    let previous = focus.and_then(|focus| focus.0);
    let focused_window_changed = previous != current;
    if focus.is_none() || focused_window_changed {
        commands.entity(*owner).insert(WindowFocusReceipt(current));
    }
    let mut window_geometry_changed = false;
    for (entity, window, previous) in &windows {
        let next = WindowGeometryState::of(&window);
        if window.is_added() || previous.is_none_or(|previous| previous.0 != next) {
            window_geometry_changed = true;
            commands.entity(entity).insert(WindowGeometryReceipt(next));
        }
    }
    if focused_window_changed {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
    if focused_window_changed || window_geometry_changed {
        geometry_revision.0 = geometry_revision.0.wrapping_add(1);
    }
}

fn detect_state_changes(
    changes: StateChanges,
    geometry: LayoutGeometryChanges,
    mut removals: PageStateRemovals,
    focused_stack: FocusedStack,
    settings: Option<Res<LayoutSettings>>,
    repo_info: Option<Single<Ref<RepoInfoCache>>>,
    mut revision: Single<(&mut StateRevision, &mut LayoutGeometryRevision)>,
) {
    let removals = removals.changes();
    let settings_changed = settings.as_ref().is_some_and(|s| s.is_changed());
    let resource_changed = focused_stack.is_changed()
        || settings_changed
        || repo_info.as_ref().is_some_and(|value| value.is_changed());
    let (state_revision, geometry_revision) = &mut *revision;
    if resource_changed || changes.any() || removals.state {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
    if settings_changed || geometry.any() || removals.geometry {
        geometry_revision.0 = geometry_revision.0.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_focus_does_not_dirty_layout_geometry() {
        let mut window = Window::default();
        let before = WindowGeometryState::of(&window);
        window.focused = !window.focused;

        assert_eq!(WindowGeometryState::of(&window), before);
    }
}
