use std::fs;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use vmux_api::space::ProjectRow;
use vmux_contract::event::team::{TeamMemberRow, TeamUiState};
use vmux_contract::git_url::GIT_PAGE_URL;
use vmux_contract::page::ActiveTaskProjection;

use crate::cef::LayoutCef;
use crate::event::{
    ActiveSession, ActiveTask, ActiveWorkspaceProject, PaneNode, PaneTreeState, StackNode,
    TabBoundary, TabBoundaryState,
};
use crate::state::LayoutUiState;

use super::super::active_session::{ActiveSessionProjection, GitPageSelection, TaskProjection};
use super::super::{LayoutUiProjectionPlugin, PaneTreeProjection};

#[derive(Resource, Default)]
struct ActiveSessionWrites(Vec<(Entity, Option<ActiveSession>)>);

fn capture_active_sessions(
    update: On<vmux_ecs::UiStateWrite<LayoutUiState>>,
    mut writes: ResMut<ActiveSessionWrites>,
) {
    if let Some(active) = &update.event().update.active_session {
        writes
            .0
            .push((update.event().webview, active.session.clone()));
    }
}

struct ActiveSessionPages {
    app: App,
    layout: Entity,
    page: Entity,
}

impl ActiveSessionPages {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(LayoutUiProjectionPlugin)
            .init_resource::<ActiveSessionWrites>()
            .add_observer(capture_active_sessions);
        let pane = app.world_mut().spawn_empty().id();
        let page = app.world_mut().spawn_empty().id();
        let layout = app
            .world_mut()
            .spawn((
                LayoutCef,
                PaneTreeProjection(PaneTreeState {
                    panes: vec![PaneNode {
                        id: pane.to_bits(),
                        is_active: true,
                        collapsed: false,
                        bookmarks_expanded: false,
                        stacks: vec![StackNode {
                            id: page.to_bits(),
                            agent_id: None,
                            title: "Terminal".into(),
                            url: "vmux://terminal/first".into(),
                            icon: Default::default(),
                            is_active: true,
                            is_loading: false,
                            is_dirty: false,
                            bg_color: None,
                        }],
                    }],
                }),
            ))
            .id();
        app.update();
        Self { app, layout, page }
    }

    fn pending(&mut self, page: Entity) {
        let mut panes = self
            .app
            .world_mut()
            .get_mut::<PaneTreeProjection>(self.layout)
            .unwrap();
        let stack = &mut panes.0.panes[0].stacks[0];
        stack.id = page.to_bits();
        stack.url.clear();
        stack.is_loading = true;
    }

    fn current(&self) -> Option<&ActiveSession> {
        let writes = self.app.world().resource::<ActiveSessionWrites>();
        let (_, session) = writes
            .0
            .iter()
            .rev()
            .find(|(entity, _)| *entity == self.layout)
            .unwrap();
        session.as_ref()
    }

    fn writes(&self) -> usize {
        self.app
            .world()
            .resource::<ActiveSessionWrites>()
            .0
            .iter()
            .filter(|(entity, _)| *entity == self.layout)
            .count()
    }
}

#[derive(Resource, Default)]
struct TaskProjectionChanges(u32);

fn count_changes(mut tasks: TaskProjection, mut changes: ResMut<TaskProjectionChanges>) {
    if tasks.is_changed() {
        changes.0 += 1;
    }
}

#[test]
fn loading_retains_only_a_page_still_owned_by_the_current_layout() {
    let mut pages = ActiveSessionPages::new();
    assert_eq!(pages.current().unwrap().page.url, "vmux://terminal/first");
    let writes = pages.writes();
    pages.pending(pages.page);
    pages.app.update();
    assert_eq!(pages.current().unwrap().page.url, "vmux://terminal/first");
    assert_eq!(pages.writes(), writes);
    let other = pages.app.world_mut().spawn_empty().id();
    pages.pending(other);
    pages.app.update();
    assert!(pages.current().is_none());
    assert_eq!(pages.writes(), writes + 1);
}

#[test]
fn reattaching_a_layout_cannot_inherit_a_retired_active_session() {
    for same_update in [false, true] {
        let mut pages = ActiveSessionPages::new();
        pages.pending(pages.page);
        pages
            .app
            .world_mut()
            .entity_mut(pages.layout)
            .remove::<LayoutCef>();
        if !same_update {
            pages.app.update();
            assert!(
                pages
                    .app
                    .world()
                    .get::<ActiveSessionProjection>(pages.layout)
                    .is_none()
            );
        }
        pages
            .app
            .world_mut()
            .entity_mut(pages.layout)
            .insert(LayoutCef);
        pages.app.update();
        assert!(
            pages.current().is_none(),
            "same-update attachment: {same_update}"
        );
    }
}

#[test]
fn stable_layout_sources_publish_once_and_title_changes_publish_current_state() {
    let mut pages = ActiveSessionPages::new();
    let writes = pages.writes();
    pages.app.update();
    pages.app.update();
    assert_eq!(pages.writes(), writes);
    pages
        .app
        .world_mut()
        .get_mut::<PaneTreeProjection>(pages.layout)
        .unwrap()
        .0
        .panes[0]
        .stacks[0]
        .title = "Renamed".into();
    pages.app.update();
    assert_eq!(pages.current().unwrap().page.title, "Renamed");
    assert_eq!(pages.writes(), writes + 1);
}

#[test]
fn a_retained_loading_page_reads_current_canonical_task_state() {
    let mut pages = ActiveSessionPages::new();
    pages
        .app
        .world_mut()
        .entity_mut(pages.page)
        .insert(ActiveTaskProjection(ActiveTask {
            name: "Task".into(),
            description: String::new(),
            stage: "in_progress".into(),
            stage_name: "in_progress".into(),
            runtime: "idle".into(),
        }));
    pages.app.update();
    assert_eq!(
        pages.current().unwrap().task.as_ref().unwrap().runtime,
        "idle"
    );
    pages.pending(pages.page);
    pages
        .app
        .world_mut()
        .get_mut::<ActiveTaskProjection>(pages.page)
        .unwrap()
        .0
        .runtime = "streaming".into();
    pages.app.update();
    assert_eq!(
        pages.current().unwrap().task.as_ref().unwrap().runtime,
        "streaming"
    );
}

#[test]
fn task_projection_reads_task_stage_and_runtime_from_the_stack() {
    let mut world = World::new();
    let stack = world
        .spawn(ActiveTaskProjection(ActiveTask {
            name: "Ship session manager".into(),
            description: "End-to-end slice".into(),
            stage: "in_review".into(),
            stage_name: "session-stage-in-review".into(),
            runtime: "streaming".into(),
        }))
        .id();
    let page = StackNode {
        id: stack.to_bits(),
        agent_id: None,
        title: String::new(),
        url: "vmux://sessions/session-1".into(),
        icon: Default::default(),
        is_active: true,
        is_loading: false,
        is_dirty: false,
        bg_color: None,
    };

    let task = world
        .run_system_once(move |tasks: TaskProjection| tasks.task(&page))
        .unwrap()
        .unwrap();

    assert_eq!(task.name, "Ship session manager");
    assert_eq!(task.description, "End-to-end slice");
    assert_eq!(task.stage, "in_review");
    assert_eq!(task.stage_name, "session-stage-in-review");
    assert_eq!(task.runtime, "streaming");
}

#[test]
fn task_projection_reacts_to_component_removal() {
    let mut app = App::new();
    app.init_resource::<TaskProjectionChanges>()
        .add_systems(Update, count_changes);
    let stack = app
        .world_mut()
        .spawn(ActiveTaskProjection(ActiveTask {
            name: "Task".into(),
            description: String::new(),
            stage: "in_progress".into(),
            stage_name: "In progress".into(),
            runtime: "idle".into(),
        }))
        .id();

    app.update();
    let initial = app.world().resource::<TaskProjectionChanges>().0;

    app.world_mut()
        .get_mut::<ActiveTaskProjection>(stack)
        .unwrap()
        .0
        .runtime = "inactive".into();
    app.update();
    app.world_mut()
        .entity_mut(stack)
        .remove::<ActiveTaskProjection>();
    app.update();

    assert_eq!(
        app.world().resource::<TaskProjectionChanges>().0,
        initial + 2
    );
}

#[test]
fn task_projection_ignores_unrelated_component_removal() {
    let mut app = App::new();
    app.init_resource::<TaskProjectionChanges>()
        .add_systems(Update, count_changes);
    let unrelated = app.world_mut().spawn(Name::new("Unrelated")).id();

    app.update();
    let initial = app.world().resource::<TaskProjectionChanges>().0;
    app.world_mut().despawn(unrelated);
    app.update();
    app.update();

    assert_eq!(app.world().resource::<TaskProjectionChanges>().0, initial);
}

#[test]
fn active_session_matches_the_agent_by_entity_id() {
    let page = StackNode {
        id: 1,
        agent_id: Some("second".into()),
        title: String::new(),
        url: "vmux://sessions/codex/cli/session-two".into(),
        icon: Default::default(),
        is_active: true,
        is_loading: false,
        is_dirty: false,
        bg_color: None,
    };
    let team = vec![
        TeamMemberRow {
            id: "first".into(),
            name: "Codex one".into(),
            url: "vmux://sessions/codex/".into(),
            sid: "session-one".into(),
            ..Default::default()
        },
        TeamMemberRow {
            id: "second".into(),
            name: "Codex two".into(),
            url: "vmux://sessions/codex/".into(),
            sid: "session-two".into(),
            ..Default::default()
        },
    ];

    let panes = PaneTreeState {
        panes: vec![PaneNode {
            id: 1,
            is_active: true,
            collapsed: false,
            bookmarks_expanded: false,
            stacks: vec![page],
        }],
    };
    let team = TeamUiState {
        members: team,
        ..Default::default()
    };
    let agent = ActiveSession::try_from((&panes, &TabBoundaryState::default(), &team))
        .unwrap()
        .agent
        .unwrap();

    assert_eq!(agent.id, "second");
}

#[test]
fn active_terminal_does_not_present_a_stale_agent() {
    let page = StackNode {
        id: 1,
        agent_id: Some("agent".into()),
        title: "Terminal".into(),
        url: "vmux://terminal/15284".into(),
        icon: Default::default(),
        is_active: true,
        is_loading: false,
        is_dirty: false,
        bg_color: None,
    };
    let panes = PaneTreeState {
        panes: vec![PaneNode {
            id: 1,
            is_active: true,
            collapsed: false,
            bookmarks_expanded: false,
            stacks: vec![page],
        }],
    };
    let team = TeamUiState {
        members: vec![TeamMemberRow {
            id: "agent".into(),
            name: "Codex".into(),
            url: "vmux://sessions/codex/".into(),
            ..Default::default()
        }],
        ..Default::default()
    };

    assert_eq!(
        ActiveSession::try_from((&panes, &TabBoundaryState::default(), &team))
            .unwrap()
            .agent,
        None
    );
}

#[test]
fn active_project_choices_reuse_projected_repository_identity() {
    let active = ProjectRow {
        path: "/repo/vmux/.worktrees/vmx-226".into(),
        label: "vmux".into(),
        display_path: "/repo/vmux".into(),
        is_active: true,
        is_worktree: true,
        ..Default::default()
    };
    let duplicate = ProjectRow {
        path: "/repo/vmux".into(),
        label: "vmux".into(),
        display_path: "/repo/vmux".into(),
        ..Default::default()
    };
    let projects = TabBoundaryState {
        projects: vec![active.clone(), duplicate],
        ..Default::default()
    };

    let projected = ActiveWorkspaceProject::try_from(&projects).unwrap();

    assert_eq!(projected.root, active);
    assert_eq!(projected.choices.len(), 1);
    assert_eq!(projected.choices[0].path, "/repo/vmux/.worktrees/vmx-226");
    assert_eq!(projected.choices[0].display_path, "/repo/vmux");
    assert!(!projected.choices[0].is_worktree);
}

#[test]
fn git_selection_keeps_a_nested_projects_pending_branch() {
    let repository = vmux_test::TempDir::new("vmux-layout-active").unwrap();
    let nested = repository.path().join("crates/app");
    fs::create_dir_all(&nested).unwrap();
    let pending = crate::page_context::PendingWorkspaceSelection::from((
        nested.to_string_lossy().into_owned(),
        "feature".into(),
        1,
    ));
    let selection = GitPageSelection {
        path: repository.path().to_string_lossy().into_owned(),
        name: "vmux".into(),
        branch: "main".into(),
    };
    let active = ActiveSession {
        page: StackNode {
            id: 1,
            agent_id: None,
            title: String::new(),
            url: GIT_PAGE_URL.to_string(),
            icon: Default::default(),
            is_active: true,
            is_loading: false,
            is_dirty: false,
            bg_color: None,
        },
        task: None,
        agent: None,
        project: None,
        boundary: Some(TabBoundary {
            project_dir: nested.to_string_lossy().into_owned(),
            branch: "main".into(),
            ..Default::default()
        }),
        pane_id: 1,
    };

    let active = ActiveSession::from((
        active,
        &TabBoundaryState::default(),
        Some(&selection),
        Some(&pending),
        true,
    ));

    assert_eq!(
        active
            .project
            .as_ref()
            .map(|project| project.branch.as_str()),
        Some("feature")
    );
    assert_eq!(
        active
            .boundary
            .as_ref()
            .map(|boundary| boundary.branch.as_str()),
        Some("feature")
    );

    let pending = crate::page_context::PendingWorkspaceSelection::from((
        repository.path().to_string_lossy().into_owned(),
        "feature".into(),
        2,
    ));
    let active = ActiveSession {
        page: active.page,
        task: None,
        agent: None,
        project: None,
        boundary: None,
        pane_id: 1,
    };

    let active = ActiveSession::from((
        active,
        &TabBoundaryState::default(),
        Some(&selection),
        Some(&pending),
        true,
    ));

    assert_eq!(
        active
            .project
            .as_ref()
            .map(|project| project.branch.as_str()),
        Some("feature")
    );
}
