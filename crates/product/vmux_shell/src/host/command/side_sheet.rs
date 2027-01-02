use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use std::path::Path;
use vmux_ecs::{LastActivatedAt, PageOpenRequest, PageOpenTarget, UiEvent};
use vmux_flex::prelude::{Node, Val};
use vmux_manifest::settings::SettingsSaveRequest;
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};

use crate::event::{
    ClampedSideSheetWidth, SideSheetProjectOpenRequest, SideSheetProjectPageOpenRequest,
    SideSheetResizeEvent, SideSheetSectionRequest, SideSheetStackActivateRequest,
    SideSheetStackCloseRequest, SideSheetStackCreateRequest,
};
use crate::{
    pane::{Pane, PaneHoverCooldown, PaneSplit, SideSheetCardCollapsed},
    presentation::Retiring,
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPaneExpanded, SideSheetPosition, SideSheetSectionsExpanded},
    space::{Space, SpaceHierarchy},
    stack::{CloseStackReason, CloseStackRequest, Stack},
    window::WindowScope,
};

pub(super) struct SideSheetCommandPlugin;

impl Plugin for SideSheetCommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CloseStackRequest>()
            .add_observer(activate_stack)
            .add_observer(close_stack)
            .add_observer(create_stack)
            .add_observer(open_project)
            .add_observer(open_project_page)
            .add_observer(toggle_section)
            .add_observer(resize);
    }
}

fn resize(
    trigger: On<UiEvent<SideSheetResizeEvent>>,
    mut sheets: Query<(Entity, &SideSheetPosition, &mut Node), With<SideSheet>>,
    scope: WindowScope,
    mut settings: Query<&mut LayoutSettings>,
    saves: Option<MessageWriter<SettingsSaveRequest>>,
) {
    let resize = trigger.event().payload;
    let next = ClampedSideSheetWidth::from(resize.width).0;
    let mut accepted = false;
    for (entity, position, mut node) in &mut sheets {
        if scope.contains(trigger.event_target(), entity) && *position == SideSheetPosition::Left {
            accepted = true;
            if node.width != Val::Px(next) {
                node.width = Val::Px(next);
            }
        }
    }
    if !accepted || !resize.settled {
        return;
    }
    let Some(mut settings) = settings.iter_mut().next() else {
        return;
    };
    settings.side_sheet.width = next;
    if let Some(mut saves) = saves {
        saves.write(SettingsSaveRequest);
    }
}

fn activate_stack(
    trigger: On<UiEvent<SideSheetStackActivateRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    pane_children: Query<&Children, With<Pane>>,
    stack_q: Query<Entity, (With<Stack>, Without<Retiring>)>,
    scope: WindowScope,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == request.pane_id
            && scope.contains_current_space(trigger.event().page, *entity)
    }) else {
        return;
    };
    let Ok(children) = pane_children.get(target_pane) else {
        return;
    };
    let target_stack = children
        .iter()
        .find(|&entity| stack_q.contains(entity) && entity.to_bits() == request.stack_id);
    let Some(target_stack) = target_stack else {
        return;
    };
    commands.trigger(vmux_ecs::ActivateRequest {
        entity: target_stack,
    });
    commands
        .entity(target_pane)
        .insert(PaneHoverCooldown::default());
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}

fn close_stack(
    trigger: On<UiEvent<SideSheetStackCloseRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    pane_children: Query<&Children, With<Pane>>,
    stack_q: Query<Entity, (With<Stack>, Without<Retiring>)>,
    scope: WindowScope,
    mut requests: MessageWriter<CloseStackRequest>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == request.pane_id
            && scope.contains_current_space(trigger.event_target(), *entity)
    }) else {
        return;
    };
    let Ok(children) = pane_children.get(target_pane) else {
        return;
    };
    let target_stack = children
        .iter()
        .find(|&entity| stack_q.contains(entity) && entity.to_bits() == request.stack_id);
    let Some(target_stack) = target_stack else {
        return;
    };
    requests.write(CloseStackRequest {
        stack: target_stack,
        reason: CloseStackReason::ByUser,
    });
    commands
        .entity(target_pane)
        .insert(PaneHoverCooldown::default());
}

fn create_stack(
    trigger: On<UiEvent<SideSheetStackCreateRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    spaces: SpaceHierarchy,
    startup_urls: Query<&vmux_contract::EffectiveStartupUrl, With<Space>>,
    scope: WindowScope,
    mut requests: MessageWriter<PageOpenRequest>,
    mut commands: Commands,
) {
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == trigger.event().payload.pane_id
            && scope.contains_current_space(trigger.event_target(), *entity)
    }) else {
        return;
    };
    let Some(url) = spaces
        .get(target_pane)
        .and_then(|space| startup_urls.get(space).ok())
        .map(|url| url.0.clone())
    else {
        return;
    };
    commands
        .entity(target_pane)
        .insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
    requests.write(PageOpenRequest {
        target: PageOpenTarget::NewStackInPane(target_pane),
        url,
        request_id: None,
    });
}

fn open_project(
    trigger: On<UiEvent<SideSheetProjectOpenRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    scope: WindowScope,
    mut requests: MessageWriter<PageOpenRequest>,
) {
    let request = &trigger.event().payload;
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == request.pane_id
            && scope.contains_current_space(trigger.event_target(), *entity)
    }) else {
        return;
    };
    let Ok(url) = url::Url::from_file_path(&request.path) else {
        return;
    };
    requests.write(PageOpenRequest {
        target: PageOpenTarget::ActiveStackInPane(target_pane),
        url: url.to_string(),
        request_id: None,
    });
}

fn open_project_page(
    trigger: On<UiEvent<SideSheetProjectPageOpenRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
    scope: WindowScope,
    mut requests: MessageWriter<PageOpenRequest>,
) {
    let request = &trigger.event().payload;
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == request.pane_id
            && scope.contains_current_space(trigger.event_target(), *entity)
    }) else {
        return;
    };
    let Some(project) = &request.project else {
        requests.write(PageOpenRequest {
            target: PageOpenTarget::ActiveStackInPane(target_pane),
            url: "vmux://projects/".to_string(),
            request_id: None,
        });
        return;
    };
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(<&Path>::try_from)
    else {
        return;
    };
    if !matches!(
        vmux_project::DirectoryLookup::try_from((&registrations, root, project.0.as_str())),
        Ok(vmux_project::DirectoryLookup(Some(_)))
    ) {
        return;
    }
    requests.write(PageOpenRequest {
        target: PageOpenTarget::ActiveStackInPane(target_pane),
        url: project.0.clone(),
        request_id: None,
    });
}

fn toggle_section(
    trigger: On<UiEvent<SideSheetSectionRequest>>,
    leaf_panes: Query<Entity, (With<Pane>, Without<PaneSplit>)>,
    spaces: SpaceHierarchy,
    sections_expanded: Query<&SideSheetSectionsExpanded, With<Space>>,
    scope: WindowScope,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Some(target_pane) = leaf_panes.iter().find(|entity| {
        entity.to_bits() == request.pane_id
            && scope.contains_current_space(trigger.event_target(), *entity)
    }) else {
        return;
    };
    if request.path == "pane" {
        let mut pane = commands.entity(target_pane);
        if request.expanded {
            pane.remove::<SideSheetCardCollapsed>()
                .remove::<SideSheetPaneExpanded>();
        } else {
            pane.insert(SideSheetCardCollapsed)
                .remove::<SideSheetPaneExpanded>();
        }
        return;
    }
    let Some(space) = spaces.get(target_pane) else {
        return;
    };
    let mut state = sections_expanded.get(space).copied().unwrap_or_default();
    match request.path.as_str() {
        "projects" => state.projects = request.expanded,
        "bookmarks" => state.bookmarks = request.expanded,
        "knowledge" => state.knowledge = request.expanded,
        "tools" => state.tools = request.expanded,
        _ => return,
    }
    if state == SideSheetSectionsExpanded::default() {
        commands.entity(space).remove::<SideSheetSectionsExpanded>();
    } else {
        commands.entity(space).insert(state);
    }
}
