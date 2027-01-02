use std::env;
use std::path::PathBuf;
use vmux_api::session::{SessionManagerFilter, SessionManagerRoute, SessionRouteUrl};
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, SharedMessage};
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
};
use vmux_contract::ActiveWorkflowRun;
use vmux_contract::ContributedCommandChosen;
use vmux_ecs::{OperationState, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::{
    CommandBarWorkspaceSnapshot, ContributedCommand, ContributedPage, ContributedPromptUrl,
};
use vmux_manifest::manifest::{FeatureManifest, WorkflowExecution, WorkflowSurface};
use vmux_session::{AgentId, QueuedPrompts, Route, RunState, Session, SessionId};
use vmux_transport::ServiceRequest;
use vmux_ui::i18n;

use super::session::{PendingStart, StartRequest};

#[cfg(test)]
mod tests;

pub(super) struct WorkflowRunPlugin;

impl Plugin for WorkflowRunPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartRequest>()
            .add_message::<ServiceRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<ContributedCommandChosen>()
            .add_plugins(UiIpcEventPlugin::<(
                RunWorkflowRequest,
                CancelWorkflowRunRequest,
                OpenWorkflowSessionRequest,
            )>::default())
            .add_systems(Startup, spawn_active_projection)
            .add_observer(run)
            .add_observer(on_added)
            .add_observer(cancel)
            .add_observer(open)
            .add_systems(
                Update,
                (
                    sync_command_bar_entries,
                    run_command_bar_choice,
                    sync_active_runs,
                ),
            );
    }
}

#[derive(Component)]
struct WorkflowCommandOwner;

#[derive(Component)]
struct WorkflowRun {
    run_id: String,
    workflow_id: String,
    title: String,
    session_url: String,
    started: bool,
}

#[derive(Component)]
#[relationship(relationship_target = SessionWorkflowRuns)]
struct WorkflowRunSession(Entity);

#[derive(Component)]
#[relationship_target(relationship = WorkflowRunSession, linked_spawn)]
struct SessionWorkflowRuns(Vec<Entity>);

fn spawn_active_projection(mut commands: Commands) {
    commands.spawn((
        Name::new("Active workflow run"),
        ActiveWorkflowRun::default(),
    ));
}

pub(super) struct WorkflowPrompt<'a, I> {
    pub(super) manifests: I,
    pub(super) raw: &'a str,
}

impl<'a, I: Iterator<Item = &'a FeatureManifest>> TryFrom<WorkflowPrompt<'_, I>> for String {
    type Error = ();

    fn try_from(input: WorkflowPrompt<'_, I>) -> Result<Self, Self::Error> {
        let trimmed = input.raw.trim();
        let rest = trimmed.strip_prefix('/').ok_or(())?;
        let mut parts = rest.splitn(2, char::is_whitespace);
        let slash = parts.next().ok_or(())?.trim();
        if slash.is_empty() {
            return Err(());
        }
        let extra = parts
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        for manifest in input.manifests {
            for workflow in &manifest.workflows {
                if workflow.surfaces.contains(&WorkflowSurface::SlashCommand)
                    && workflow.slash.eq_ignore_ascii_case(slash)
                {
                    let mut prompt = workflow.prompt.clone();
                    if !workflow.default_tools.is_empty() {
                        prompt.push_str(&format!(
                            "\nPreferred tools: {}",
                            workflow.default_tools.join(", ")
                        ));
                    }
                    if let Some(extra) = extra {
                        prompt.push_str(&format!("\nAdditional instructions: {extra}"));
                    }
                    return Ok(prompt);
                }
            }
        }
        Err(())
    }
}

fn run(
    trigger: On<vmux_ecs::UiEvent<RunWorkflowRequest>>,
    manifests: Query<&FeatureManifest>,
    contributed_pages: Query<&ContributedPage>,
    workspace: Option<Single<&CommandBarWorkspaceSnapshot>>,
    mut starts: MessageWriter<StartRequest>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    let workflow_id = payload.workflow_id.trim();
    let (title_id, title_fallback, execution, mut prompt, default_tools) = if let Some(workflow) =
        manifests
            .iter()
            .flat_map(|manifest| &manifest.workflows)
            .find(|workflow| workflow.id == workflow_id)
    {
        (
            workflow.title_message_id.as_str(),
            workflow.title.as_str(),
            workflow.execution,
            workflow.prompt.clone(),
            workflow.default_tools.clone(),
        )
    } else if let Some(tool_name) = workflow_id.strip_prefix("tool:")
        && let Some((tool, action)) = manifests.iter().flat_map(|m| &m.tools).find_map(|tool| {
            (tool.name == tool_name)
                .then_some(tool.pane_action.as_ref().map(|action| (tool, action)))
                .flatten()
        })
    {
        let base = if action.prompt.trim().is_empty() {
            format!("Use {} on the active pane.", tool.name)
        } else {
            action.prompt.clone()
        };
        (
            action.title_message_id.as_str(),
            action.title.as_str(),
            action.execution,
            base,
            vec![tool.name.clone()],
        )
    } else {
        return;
    };
    let title = if title_id.is_empty() {
        title_fallback.to_string()
    } else {
        i18n::translate(title_id)
    };
    let tools = if payload.selected_tools.is_empty() {
        default_tools.as_slice()
    } else {
        payload.selected_tools.as_slice()
    };
    if let Some(url) = payload.target_url.as_deref().map(str::trim)
        && !url.is_empty()
    {
        prompt.push_str(&format!("\n\nTarget page URL: {url}"));
    }
    if !tools.is_empty() {
        prompt.push_str(&format!("\nPreferred tools: {}", tools.join(", ")));
    }
    if let Some(extra) = payload.extra_prompt.as_deref().map(str::trim)
        && !extra.is_empty()
    {
        prompt.push_str(&format!("\nAdditional instructions: {extra}"));
    }
    let prompt_url = ContributedPromptUrl::from((contributed_pages.iter(), None)).0;
    let agent = prompt_url
        .as_deref()
        .and_then(|u| Option::<String>::from(SessionManagerFilter(SessionManagerRoute(u), "agent")))
        .map_or_else(|| AgentId("claude".to_string()), AgentId);
    let cwd = [
        workspace.and_then(|snapshot| snapshot.project_root.as_deref().map(PathBuf::from)),
        vmux_path::UserHome::try_from(()).ok().map(PathBuf::from),
        env::current_dir().ok(),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_absolute())
    .unwrap_or_else(env::temp_dir);
    let request = match execution {
        WorkflowExecution::BackgroundOneShot => StartRequest {
            background: true,
            ..StartRequest::from((prompt, cwd, agent, PageOpenTarget::NewStack, Vec::new()))
        },
        WorkflowExecution::ForegroundSession => {
            StartRequest::from((prompt, cwd, agent, PageOpenTarget::NewStack, Vec::new()))
        }
    };
    let session_id = request.create.id.clone();
    let run_id = session_id.0.clone();
    let session_url = String::from(SessionRouteUrl(&Route::Session(session_id), "vmux"));
    starts.write(request);
    commands.spawn((
        Name::new(format!("Workflow run {workflow_id}")),
        WorkflowRun {
            run_id,
            workflow_id: workflow_id.to_string(),
            title,
            session_url,
            started: false,
        },
    ));
}

fn on_added(
    trigger: On<Add<WorkflowRun>>,
    runs: Query<&WorkflowRun>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
) {
    let Ok(run) = runs.get(trigger.event_target()) else {
        return;
    };
    for mut active in &mut active_runs {
        active.0 = Some(ActiveWorkflowRunRow {
            run_id: run.run_id.clone(),
            workflow_id: run.workflow_id.clone(),
            title: run.title.clone(),
            phase: "running".to_string(),
            awaiting_approval: false,
            session_url: run.session_url.clone(),
        });
    }
}

fn sync_command_bar_entries(
    manifests: Query<&FeatureManifest>,
    changed: Query<(), Changed<FeatureManifest>>,
    existing: Query<(Entity, &ContributedCommand), With<WorkflowCommandOwner>>,
    mut commands: Commands,
) {
    if changed.is_empty() && !existing.is_empty() {
        return;
    }
    let mut desired = Vec::new();
    for manifest in &manifests {
        for workflow in &manifest.workflows {
            if workflow.surfaces.contains(&WorkflowSurface::CommandBar) {
                desired.push((
                    format!("workflow:{}", workflow.id),
                    if workflow.title_message_id.is_empty() {
                        workflow.title.clone()
                    } else {
                        workflow.title_message_id.clone()
                    },
                ));
            }
        }
    }
    desired.sort_by(|first, second| first.0.cmp(&second.0));
    desired.dedup_by(|first, second| first.0 == second.0);
    let current: Vec<_> = existing
        .iter()
        .map(|(_, entry)| (entry.id.clone(), entry.message_id.clone()))
        .collect();
    if current == desired {
        return;
    }
    for (entity, _) in &existing {
        commands.entity(entity).despawn();
    }
    for (id, message_id) in desired {
        commands.spawn((
            WorkflowCommandOwner,
            ContributedCommand {
                id,
                message_id,
                args: Vec::new(),
            },
        ));
    }
}

fn run_command_bar_choice(
    mut chosen: PopulatedMessageReader<ContributedCommandChosen>,
    mut commands: Commands,
) {
    for event in chosen.read() {
        let Some(workflow_id) = event.id.strip_prefix("workflow:") else {
            continue;
        };
        commands.trigger(vmux_ecs::UiEvent {
            page: event.stack.unwrap_or(Entity::PLACEHOLDER),
            payload: RunWorkflowRequest {
                workflow_id: workflow_id.to_owned(),
                target_url: None,
                selected_tools: Vec::new(),
                extra_prompt: None,
            },
        });
    }
}

fn sync_active_runs(
    mut runs: Query<(Entity, &mut WorkflowRun, Option<&WorkflowRunSession>)>,
    sessions: Query<(Entity, &SessionId, Option<&RunState>), With<Session>>,
    starts: Query<(&PendingStart, &OperationState)>,
    queues: QueuedPrompts,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut commands: Commands,
) {
    let mut latest = None;
    for (entity, mut run, bound) in &mut runs {
        let session = match bound {
            Some(link) => sessions.get(link.0).ok(),
            None => {
                let found = sessions.iter().find(|(_, id, _)| id.0 == run.run_id);
                if let Some((session_entity, _, _)) = found {
                    commands
                        .entity(entity)
                        .insert(WorkflowRunSession(session_entity));
                }
                found
            }
        };
        let state = session.and_then(|(_, _, state)| state.copied());
        let has_queued =
            session.is_some_and(|(session_entity, _, _)| !queues.empty(session_entity));
        let creation_ended = starts.iter().any(|(start, op_state)| {
            start.0.create.id.0 == run.run_id
                && matches!(
                    op_state,
                    OperationState::Failed | OperationState::Canceled | OperationState::Succeeded
                )
        });
        match state {
            Some(RunState::Errored) => {
                commands.entity(entity).despawn();
            }
            Some(RunState::Idle) if run.started && !has_queued => {
                commands.entity(entity).despawn();
            }
            None if run.started || (session.is_none() && creation_ended) => {
                commands.entity(entity).despawn();
            }
            Some(RunState::AwaitingApproval) => {
                run.started = true;
                latest = Some(ActiveWorkflowRunRow {
                    run_id: run.run_id.clone(),
                    workflow_id: run.workflow_id.clone(),
                    title: run.title.clone(),
                    phase: "awaiting_approval".to_string(),
                    awaiting_approval: true,
                    session_url: run.session_url.clone(),
                });
            }
            Some(RunState::Streaming) => {
                run.started = true;
                latest = Some(ActiveWorkflowRunRow {
                    run_id: run.run_id.clone(),
                    workflow_id: run.workflow_id.clone(),
                    title: run.title.clone(),
                    phase: "running".to_string(),
                    awaiting_approval: false,
                    session_url: run.session_url.clone(),
                });
            }
            Some(RunState::Idle) | None => {
                latest = Some(ActiveWorkflowRunRow {
                    run_id: run.run_id.clone(),
                    workflow_id: run.workflow_id.clone(),
                    title: run.title.clone(),
                    phase: "running".to_string(),
                    awaiting_approval: false,
                    session_url: run.session_url.clone(),
                });
            }
        }
    }
    for mut active in &mut active_runs {
        if active.0 != latest {
            active.0 = latest.clone();
        }
    }
}

fn cancel(
    trigger: On<vmux_ecs::UiEvent<CancelWorkflowRunRequest>>,
    runs: Query<(Entity, &WorkflowRun, Option<&WorkflowRunSession>)>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    mut queues: QueuedPrompts,
    mut requests: MessageWriter<ServiceRequest>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut commands: Commands,
) {
    let target = trigger.event().payload.run_id.trim();
    for (entity, run, bound) in &runs {
        if run.run_id == target {
            let sid = bound
                .and_then(|link| sessions.get(link.0).ok().map(|(_, id)| id.0.clone()))
                .unwrap_or_else(|| run.run_id.clone());
            requests.write(ServiceRequest(ClientMessage::Shared(
                SharedMessage::AgentCancel { sid },
            )));
            if let Some(session_entity) = bound.map(|link| link.0).or_else(|| {
                sessions
                    .iter()
                    .find(|(_, id)| id.0 == run.run_id)
                    .map(|(session_entity, _)| session_entity)
            }) {
                queues.clear(session_entity);
            }
            commands.entity(entity).despawn();
        }
    }
    for mut active in &mut active_runs {
        if active.0.as_ref().is_some_and(|item| item.run_id == target) {
            active.0 = None;
        }
    }
}

fn open(
    trigger: On<vmux_ecs::UiEvent<OpenWorkflowSessionRequest>>,
    runs: Query<&WorkflowRun>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let target = trigger.event().payload.run_id.trim();
    if let Some(run) = runs.iter().find(|run| run.run_id == target) {
        opens.write(PageOpenRequest {
            target: PageOpenTarget::NewStack,
            url: run.session_url.clone(),
            request_id: None,
        });
    }
}
