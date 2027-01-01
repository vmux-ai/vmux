use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use vmux_api::editor::TreeWidth;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::FileUiStateWrite;
use vmux_contract::event::{
    ExplorerDocument, ExplorerFilesToggle, ExplorerFindInFilesRequest, ExplorerOpenEditorsToggle,
    ExplorerOutlineToggle, ExplorerPanelConfig, ExplorerPanelEvent, ExplorerPanelSetVisible,
    ExplorerPanelViewSet, ExplorerPanelViewportWidth, ExplorerPanelWidth, ExplorerPanelWidthSaved,
    ExplorerReveal, ExplorerRevealRequest, ExplorerToggleRequest,
};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::page::PageReady;
use vmux_ecs::{UiEvent, UiPageReady};

use super::{ExplorerPanelDefaults, ExplorerPanelSent, RevealCurrent};

const SQUEEZE_TOLERANCE_PX: u32 = 160;
const EDITOR_MIN_WIDTH_PX: u32 = 320;
const NOTE_MAX_CONTENT_WIDTH_PX: u32 = 768;

pub(super) struct PanelPlugin;

impl Plugin for PanelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_defaults)
            .add_plugins(WorkspaceStoredPlugin::<StackExplorerVisibility>::default())
            .configure_sets(Update, (Phase::Prepare, Phase::Sync).chain())
            .add_systems(
                Update,
                (load_defaults, ApplyDeferred)
                    .chain()
                    .in_set(Phase::Prepare),
            )
            .add_systems(
                Update,
                (mark_document, reflow, emit).chain().in_set(Phase::Sync),
            )
            .add_observer(reset_sent)
            .add_observer(apply_visibility)
            .add_observer(apply_search_view)
            .add_observer(mark_scope_unsent)
            .add_observer(toggle)
            .add_observer(reveal_in)
            .add_observer(open_find_in_files)
            .add_observer(set_visible)
            .add_observer(view_set)
            .add_observer(open_editors)
            .add_observer(files)
            .add_observer(outline)
            .add_observer(viewport_width)
            .add_observer(width);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Prepare,
    Sync,
}

fn spawn_defaults(mut commands: Commands) {
    commands.spawn((
        Name::new("Explorer panel defaults"),
        ExplorerPanelDefaults {
            default_visible: false,
            width: TreeWidth::DEFAULT,
            loaded: false,
        },
    ));
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_editor::plugin"]
pub struct StackExplorerVisibility {
    pub visible: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct StackExplorerView {
    search: bool,
    search_focus_revision: u64,
    open_editors: bool,
    files: bool,
    outline: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ExplorerPanelViewport {
    width: u32,
    visible: bool,
    user_chose: bool,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ExplorerPanelReflow;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ExplorerPanelAutoShow;

impl Default for StackExplorerView {
    fn default() -> Self {
        Self {
            search: false,
            search_focus_revision: 0,
            open_editors: true,
            files: true,
            outline: true,
        }
    }
}

fn reset_sent(
    trigger: On<UiPageReady>,
    views: Query<(), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    if views.contains(entity) {
        commands.entity(entity).remove::<ExplorerPanelSent>();
    }
}

fn load_defaults(
    configs: Populated<&ExplorerPanelConfig>,
    mut panel: Single<&mut ExplorerPanelDefaults>,
    views: Query<Entity, With<ExplorerDocument>>,
    mut commands: Commands,
) {
    if panel.loaded {
        return;
    }
    let Some(config) = configs.iter().next() else {
        return;
    };
    panel.default_visible = config.default_visible;
    panel.width = config.width.clamp(TreeWidth::MIN, TreeWidth::MAX);
    panel.loaded = true;
    for entity in &views {
        commands
            .entity(entity)
            .insert(ExplorerPanelReflow)
            .remove::<ExplorerPanelSent>();
    }
}

fn emit(
    views: Populated<
        (Entity, Option<&ChildOf>, Option<&ExplorerPanelViewport>),
        (
            With<ExplorerDocument>,
            Without<ExplorerPanelSent>,
            With<PageReady>,
        ),
    >,
    visibility: Query<&StackExplorerVisibility>,
    panel_views: Query<&StackExplorerView>,
    panel: Single<&ExplorerPanelDefaults>,
    If(browsers): If<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, child_of, viewport) in &views {
        if !can_emit_to(&browsers, &entity) {
            continue;
        }
        let scope = child_of.map(ChildOf::parent).unwrap_or(entity);
        let preferred_visible = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(panel.default_visible);
        let visible = viewport
            .map(|viewport| viewport.visible)
            .unwrap_or(preferred_visible);
        let view = panel_views.get(scope).copied().unwrap_or_default();
        commands.trigger(FileUiStateWrite::from_event(
            entity,
            &ExplorerPanelEvent {
                visible,
                width: panel.width,
                search: view.search,
                open_editors: view.open_editors,
                files: view.files,
                outline: view.outline,
                search_focus_revision: view.search_focus_revision,
            },
        ));
        commands.entity(entity).insert(ExplorerPanelSent);
    }
}

#[derive(EntityEvent)]
struct SetPanelVisibility {
    #[event_target]
    scope: Entity,
    visible: bool,
}

#[derive(EntityEvent)]
struct SetPanelSearchView {
    #[event_target]
    scope: Entity,
    search: bool,
}

fn apply_visibility(
    trigger: On<SetPanelVisibility>,
    mut visibility: Query<&mut StackExplorerVisibility>,
    mut viewports: Query<&mut ExplorerPanelViewport>,
    editors: Query<(Entity, Option<&ChildOf>), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let next = StackExplorerVisibility {
        visible: event.visible,
    };
    if let Ok(mut state) = visibility.get_mut(event.scope) {
        *state = next;
    } else {
        commands.entity(event.scope).insert(next);
    }
    for (entity, parent) in &editors {
        if parent.map(ChildOf::parent).unwrap_or(entity) != event.scope {
            continue;
        }
        if let Ok(mut viewport) = viewports.get_mut(entity) {
            viewport.visible = event.visible;
            viewport.user_chose = true;
        }
        commands
            .entity(entity)
            .remove::<(ExplorerPanelAutoShow, ExplorerPanelSent)>();
    }
}

#[derive(EntityEvent)]
struct MarkScopeUnsent {
    #[event_target]
    scope: Entity,
}

fn mark_scope_unsent(
    trigger: On<MarkScopeUnsent>,
    editors: Query<(Entity, Option<&ChildOf>), With<ExplorerDocument>>,
    mut commands: Commands,
) {
    let scope = trigger.event().scope;
    for (editor, parent) in &editors {
        if parent.map(ChildOf::parent).unwrap_or(editor) == scope {
            commands.entity(editor).remove::<ExplorerPanelSent>();
        }
    }
}

fn apply_search_view(
    trigger: On<SetPanelSearchView>,
    mut panel_views: Query<&mut StackExplorerView>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if let Ok(mut view) = panel_views.get_mut(event.scope) {
        view.search = event.search;
        if event.search {
            view.search_focus_revision = view.search_focus_revision.wrapping_add(1).max(1);
        }
    } else {
        commands.entity(event.scope).insert(StackExplorerView {
            search: event.search,
            search_focus_revision: u64::from(event.search),
            ..Default::default()
        });
    }
    commands.trigger(MarkScopeUnsent { scope: event.scope });
}

fn toggle(
    trigger: On<ExplorerToggleRequest>,
    panel: Single<&ExplorerPanelDefaults>,
    child_of: Query<&ChildOf>,
    visibility: Query<&StackExplorerVisibility>,
    viewports: Query<&ExplorerPanelViewport>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    let visible = viewports
        .get(entity)
        .map(|viewport| viewport.visible)
        .unwrap_or_else(|_| {
            visibility
                .get(scope)
                .map(|state| state.visible)
                .unwrap_or(panel.default_visible)
        });
    commands.trigger(SetPanelVisibility {
        scope,
        visible: !visible,
    });
}

fn reveal_in(
    trigger: On<ExplorerRevealRequest>,
    child_of: Query<&ChildOf>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    commands.trigger(SetPanelVisibility {
        scope,
        visible: true,
    });
    commands.trigger(SetPanelSearchView {
        scope,
        search: false,
    });
    commands.trigger(RevealCurrent {
        entity,
        reveal: ExplorerReveal::Requested,
    });
}

fn open_find_in_files(
    trigger: On<ExplorerFindInFilesRequest>,
    child_of: Query<&ChildOf>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    commands.trigger(SetPanelVisibility {
        scope,
        visible: true,
    });
    commands.trigger(SetPanelSearchView {
        scope,
        search: true,
    });
}

fn set_visible(
    trigger: On<UiEvent<ExplorerPanelSetVisible>>,
    child_of: Query<&ChildOf>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    let visible = trigger.event().payload.visible;
    commands.trigger(SetPanelVisibility { scope, visible });
    if visible {
        commands.trigger(RevealCurrent {
            entity,
            reveal: ExplorerReveal::Followed,
        });
    }
}

fn view_set(
    trigger: On<UiEvent<ExplorerPanelViewSet>>,
    child_of: Query<&ChildOf>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    commands.trigger(SetPanelSearchView {
        scope,
        search: trigger.event().payload.search,
    });
}

fn open_editors(
    trigger: On<UiEvent<ExplorerOpenEditorsToggle>>,
    child_of: Query<&ChildOf>,
    mut panel_views: Query<&mut StackExplorerView>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    if let Ok(mut view) = panel_views.get_mut(scope) {
        view.open_editors = !view.open_editors;
    } else {
        commands.entity(scope).insert(StackExplorerView {
            open_editors: false,
            ..Default::default()
        });
    }
    commands.trigger(MarkScopeUnsent { scope });
}

fn files(
    trigger: On<UiEvent<ExplorerFilesToggle>>,
    child_of: Query<&ChildOf>,
    mut panel_views: Query<&mut StackExplorerView>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    if let Ok(mut view) = panel_views.get_mut(scope) {
        view.files = !view.files;
    } else {
        commands.entity(scope).insert(StackExplorerView {
            files: false,
            ..Default::default()
        });
    }
    commands.trigger(MarkScopeUnsent { scope });
}

fn outline(
    trigger: On<UiEvent<ExplorerOutlineToggle>>,
    child_of: Query<&ChildOf>,
    mut panel_views: Query<&mut StackExplorerView>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let scope = child_of.get(entity).map(ChildOf::parent).unwrap_or(entity);
    if let Ok(mut view) = panel_views.get_mut(scope) {
        view.outline = !view.outline;
    } else {
        commands.entity(scope).insert(StackExplorerView {
            outline: false,
            ..Default::default()
        });
    }
    commands.trigger(MarkScopeUnsent { scope });
}

fn viewport_width(
    trigger: On<UiEvent<ExplorerPanelViewportWidth>>,
    mut viewports: Query<&mut ExplorerPanelViewport>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let width = trigger.event().payload.px;
    if let Ok(mut viewport) = viewports.get_mut(entity) {
        if viewport.width == width {
            return;
        }
        viewport.width = width;
    } else {
        commands.entity(entity).insert(ExplorerPanelViewport {
            width,
            ..Default::default()
        });
    }
    commands
        .entity(entity)
        .insert(ExplorerPanelReflow)
        .remove::<ExplorerPanelSent>();
}

fn mark_document(views: Populated<Entity, Changed<ExplorerDocument>>, mut commands: Commands) {
    for entity in &views {
        commands
            .entity(entity)
            .insert(ExplorerPanelReflow)
            .remove::<ExplorerPanelSent>();
    }
}

fn reflow(
    mut views: Populated<
        (
            Entity,
            Option<&ChildOf>,
            &mut ExplorerPanelViewport,
            Option<&ExplorerPanelAutoShow>,
        ),
        With<ExplorerPanelReflow>,
    >,
    mut visibility: Query<&mut StackExplorerVisibility>,
    panel: Single<&ExplorerPanelDefaults>,
    mut commands: Commands,
) {
    for (entity, child_of, mut viewport, auto_show) in &mut views {
        if viewport.width == 0 {
            continue;
        }
        let scope = child_of.map(ChildOf::parent).unwrap_or(entity);
        let mut preferred = visibility
            .get(scope)
            .map(|state| state.visible)
            .unwrap_or(panel.default_visible);
        let mut needed = NOTE_MAX_CONTENT_WIDTH_PX.saturating_add(panel.width);
        if viewport.visible {
            needed = needed.saturating_sub(SQUEEZE_TOLERANCE_PX);
        }
        let fits = viewport.width >= needed;
        let leaves_editor_usable =
            viewport.width >= panel.width.saturating_add(EDITOR_MIN_WIDTH_PX);
        if auto_show.is_some() && fits {
            preferred = true;
            viewport.visible = true;
            if let Ok(mut state) = visibility.get_mut(scope) {
                state.visible = true;
            } else {
                commands
                    .entity(scope)
                    .insert(StackExplorerVisibility { visible: true });
            }
        } else {
            viewport.visible = preferred && (viewport.user_chose || fits && leaves_editor_usable);
        }
        commands
            .entity(entity)
            .remove::<(ExplorerPanelAutoShow, ExplorerPanelReflow)>()
            .remove::<ExplorerPanelSent>();
    }
}

fn width(
    trigger: On<UiEvent<ExplorerPanelWidth>>,
    mut panel: Single<&mut ExplorerPanelDefaults>,
    editors: Query<Entity, With<ExplorerDocument>>,
    mut commands: Commands,
) {
    panel.width = trigger
        .event()
        .payload
        .px
        .clamp(TreeWidth::MIN, TreeWidth::MAX);
    commands.trigger(ExplorerPanelWidthSaved { width: panel.width });
    for entity in &editors {
        commands
            .entity(entity)
            .insert(ExplorerPanelReflow)
            .remove::<ExplorerPanelSent>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::component::StorageType;

    #[test]
    fn panel_markers_use_sparse_set_storage() {
        let mut world = World::new();
        for id in [
            world.register_component::<ExplorerPanelReflow>(),
            world.register_component::<ExplorerPanelAutoShow>(),
        ] {
            assert_eq!(
                world.components().get_info(id).unwrap().storage_type(),
                StorageType::SparseSet
            );
        }
    }
}
