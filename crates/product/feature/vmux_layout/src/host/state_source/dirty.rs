use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_window::prelude::*;
use vmux_api::bookmark::SmartBookmarkFolder;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::notify::AgentDoneUnseen;
use vmux_ecs::page::{HostHistory, PageReady};
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{
    Active, Bookmark, BookmarkOrder, CascadeRemovePlugin, Collapsed, Folder, PageIdentity,
    PageMetadata, Pin, Uuid,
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
        app.add_plugins((
            CascadeRemovePlugin::<Window, WindowGeometryReceipt>::default(),
            CascadeRemovePlugin::<StateRevision, WindowFocusReceipt>::default(),
        ))
        .add_systems(
            PostUpdate,
            (
                detect_window_changes,
                detect_state_changes,
                detect_window_shell_removals,
                detect_geometry_toggle_removals,
                detect_page_removals,
                detect_page_activity_removals,
                detect_hierarchy_pane_removals,
                detect_space_sheet_removals,
                detect_bookmark_removals,
                detect_folder_removals,
            )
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
    geometry: Query<'w, 's, (), LayoutGeometryChanged>,
}

impl StateChanges<'_, '_> {
    fn any(&self) -> bool {
        !self.pages.is_empty()
            || !self.layout.is_empty()
            || !self.markers.is_empty()
            || !self.bookmarks.is_empty()
    }

    fn geometry_any(&self) -> bool {
        !self.geometry.is_empty()
    }
}

fn detect_window_shell_removals(
    mut header: RemovedComponents<Header>,
    mut open: RemovedComponents<Open>,
    mut side_sheet: RemovedComponents<SideSheet>,
    mut side_sheet_position: RemovedComponents<SideSheetPosition>,
    mut vmux_window: RemovedComponents<VmuxWindow>,
    mut window: RemovedComponents<Window>,
    mut revision: Single<(&mut StateRevision, &mut LayoutGeometryRevision)>,
) {
    let mut dirty = false;
    dirty |= header.read().count() > 0;
    dirty |= open.read().count() > 0;
    dirty |= side_sheet.read().count() > 0;
    dirty |= side_sheet_position.read().count() > 0;
    dirty |= vmux_window.read().count() > 0;
    dirty |= window.read().count() > 0;
    if dirty {
        let (state_revision, geometry_revision) = &mut *revision;
        state_revision.0 = state_revision.0.wrapping_add(1);
        geometry_revision.0 = geometry_revision.0.wrapping_add(1);
    }
}

fn detect_geometry_toggle_removals(
    mut node: RemovedComponents<Node>,
    mut host_window: RemovedComponents<HostWindow>,
    mut layout_hidden: RemovedComponents<LayoutHidden>,
    mut url_bar_hidden: RemovedComponents<UrlBarHidden>,
    mut zen_peek: RemovedComponents<ZenPeek>,
    mut revision: Single<(&mut StateRevision, &mut LayoutGeometryRevision)>,
) {
    let mut dirty = false;
    dirty |= node.read().count() > 0;
    dirty |= host_window.read().count() > 0;
    dirty |= layout_hidden.read().count() > 0;
    dirty |= url_bar_hidden.read().count() > 0;
    dirty |= zen_peek.read().count() > 0;
    if dirty {
        let (state_revision, geometry_revision) = &mut *revision;
        state_revision.0 = state_revision.0.wrapping_add(1);
        geometry_revision.0 = geometry_revision.0.wrapping_add(1);
    }
}

fn detect_page_removals(
    mut current: RemovedComponents<Current>,
    mut browser: RemovedComponents<Browser>,
    mut page_metadata: RemovedComponents<PageMetadata>,
    mut page_identity: RemovedComponents<PageIdentity>,
    mut page_ready: RemovedComponents<PageReady>,
    mut navigation: RemovedComponents<NavigationState>,
    mut history: RemovedComponents<HostHistory>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= current.read().count() > 0;
    dirty |= browser.read().count() > 0;
    dirty |= page_metadata.read().count() > 0;
    dirty |= page_identity.read().count() > 0;
    dirty |= page_ready.read().count() > 0;
    dirty |= navigation.read().count() > 0;
    dirty |= history.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
}

fn detect_page_activity_removals(
    mut loading: RemovedComponents<Loading>,
    mut git_diff: RemovedComponents<GitDiffSource>,
    mut done: RemovedComponents<AgentDoneUnseen>,
    mut active: RemovedComponents<Active>,
    mut layout_cef: RemovedComponents<LayoutCef>,
    mut retiring: RemovedComponents<Retiring>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= loading.read().count() > 0;
    dirty |= git_diff.read().count() > 0;
    dirty |= done.read().count() > 0;
    dirty |= active.read().count() > 0;
    dirty |= layout_cef.read().count() > 0;
    dirty |= retiring.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
}

fn detect_hierarchy_pane_removals(
    mut child_of: RemovedComponents<ChildOf>,
    mut children: RemovedComponents<Children>,
    mut tab: RemovedComponents<Tab>,
    mut stack: RemovedComponents<Stack>,
    mut last_activated: RemovedComponents<LastActivatedAt>,
    mut pane: RemovedComponents<Pane>,
    mut pane_split: RemovedComponents<PaneSplit>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= child_of.read().count() > 0;
    dirty |= children.read().count() > 0;
    dirty |= tab.read().count() > 0;
    dirty |= stack.read().count() > 0;
    dirty |= last_activated.read().count() > 0;
    dirty |= pane.read().count() > 0;
    dirty |= pane_split.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
}

fn detect_space_sheet_removals(
    mut zoomed: RemovedComponents<Zoomed>,
    mut sync_panes: RemovedComponents<SynchronizePanes>,
    mut space: RemovedComponents<Space>,
    mut space_id: RemovedComponents<SpaceId>,
    mut current_space: RemovedComponents<CurrentSpace>,
    mut collapsed_pane: RemovedComponents<SideSheetCardCollapsed>,
    mut sections_expanded: RemovedComponents<SideSheetSectionsExpanded>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= zoomed.read().count() > 0;
    dirty |= sync_panes.read().count() > 0;
    dirty |= space.read().count() > 0;
    dirty |= space_id.read().count() > 0;
    dirty |= current_space.read().count() > 0;
    dirty |= collapsed_pane.read().count() > 0;
    dirty |= sections_expanded.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
}

fn detect_bookmark_removals(
    mut uuid: RemovedComponents<Uuid>,
    mut bookmark_order: RemovedComponents<BookmarkOrder>,
    mut bookmark: RemovedComponents<Bookmark>,
    mut pin: RemovedComponents<Pin>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= uuid.read().count() > 0;
    dirty |= bookmark_order.read().count() > 0;
    dirty |= bookmark.read().count() > 0;
    dirty |= pin.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
}

fn detect_folder_removals(
    mut folder: RemovedComponents<Folder>,
    mut name: RemovedComponents<Name>,
    mut collapsed: RemovedComponents<Collapsed>,
    mut smart_folder: RemovedComponents<SmartBookmarkFolder>,
    mut state_revision: Single<&mut StateRevision>,
) {
    let mut dirty = false;
    dirty |= folder.read().count() > 0;
    dirty |= name.read().count() > 0;
    dirty |= collapsed.read().count() > 0;
    dirty |= smart_folder.read().count() > 0;
    if dirty {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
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
    focused_stack: FocusedStack,
    settings: Query<Ref<LayoutSettings>>,
    repo_info: Option<Single<Ref<RepoInfoCache>>>,
    mut revision: Single<(&mut StateRevision, &mut LayoutGeometryRevision)>,
) {
    let settings_changed = settings.iter().next().is_some_and(|s| s.is_changed());
    let resource_changed = focused_stack.is_changed()
        || settings_changed
        || repo_info.as_ref().is_some_and(|value| value.is_changed());
    let (state_revision, geometry_revision) = &mut *revision;
    if resource_changed || changes.any() {
        state_revision.0 = state_revision.0.wrapping_add(1);
    }
    if settings_changed || changes.geometry_any() {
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
