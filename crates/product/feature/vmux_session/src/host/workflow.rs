use std::path::PathBuf;
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, SharedMessage};
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
};
use vmux_command::{CommandBarWorkspaceSnapshot, ContributedCommand, ContributedPages};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{
    ActiveWorkflowRun, ContributedCommandChosen, OperationState, PageOpenRequest, PageOpenTarget,
};
use vmux_feature::manifest::{AgentWorkflow, FeatureManifest, WorkflowExecution, WorkflowSurface};
use vmux_session::{AgentId, QueuedPrompts, Route, RunState, Session, SessionId};

use super::session::StartRequest;

#[cfg(test)]
mod tests;

pub(super) struct WorkflowRunPlugin;

impl Plugin for WorkflowRunPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::QueuePlugin>() {
            app.add_plugins(crate::QueuePlugin);
        }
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
            .add_observer(cancel)
            .add_observer(open)
            .add_systems(
                Update,
                (
                    sync_command_bar_entries,
                    handle_command_bar_choice,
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

#[derive(Clone, Copy)]
pub(super) struct WorkflowPrompt<'a>(pub(super) &'a AgentWorkflow);

impl<'a> WorkflowPrompt<'a> {
    pub(super) fn expand_slash(
        manifests: impl Iterator<Item = &'a FeatureManifest>,
        raw: &str,
    ) -> Option<String> {
        let trimmed = raw.trim();
        let rest = trimmed.strip_prefix('/')?;
        let mut parts = rest.splitn(2, char::is_whitespace);
        let slash = parts.next()?.trim();
        if slash.is_empty() {
            return None;
        }
        let extra = parts
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        for manifest in manifests {
            for workflow in &manifest.workflows {
                if workflow.has_surface(WorkflowSurface::SlashCommand)
                    && workflow.slash.eq_ignore_ascii_case(slash)
                {
                    return Some(Self(workflow).compose(None, &workflow.default_tools, extra));
                }
            }
        }
        None
    }

    fn find(
        manifests: impl Iterator<Item = &'a FeatureManifest>,
        workflow_id: &str,
    ) -> Option<Self> {
        for manifest in manifests {
            for workflow in &manifest.workflows {
                if workflow.id == workflow_id {
                    return Some(Self(workflow));
                }
            }
        }
        None
    }

    fn compose_text(
        base: &str,
        target_url: Option<&str>,
        tools: &[String],
        extra_prompt: Option<&str>,
    ) -> String {
        let mut prompt = base.to_string();
        if let Some(url) = target_url.map(str::trim).filter(|value| !value.is_empty()) {
            prompt.push_str(&format!("\n\nTarget page URL: {url}"));
        }
        if !tools.is_empty() {
            prompt.push_str(&format!("\nPreferred tools: {}", tools.join(", ")));
        }
        if let Some(extra) = extra_prompt
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            prompt.push_str(&format!("\nAdditional instructions: {extra}"));
        }
        prompt
    }

    fn compose(
        self,
        target_url: Option<&str>,
        selected_tools: &[String],
        extra_prompt: Option<&str>,
    ) -> String {
        let tools = if selected_tools.is_empty() {
            &self.0.default_tools
        } else {
            selected_tools
        };
        Self::compose_text(&self.0.prompt, target_url, tools, extra_prompt)
    }

    fn resolve_workflow(
        manifests: impl Iterator<Item = &'a FeatureManifest>,
        payload: &RunWorkflowRequest,
    ) -> Option<(String, String, WorkflowExecution, String)> {
        let workflow = Self::find(manifests, payload.workflow_id.trim())?;
        let title = if workflow.0.title_message_id.is_empty() {
            workflow.0.title.clone()
        } else {
            vmux_ui::i18n::translate(&workflow.0.title_message_id)
        };
        let prompt = workflow.compose(
            payload.target_url.as_deref(),
            &payload.selected_tools,
            payload.extra_prompt.as_deref(),
        );
        Some((workflow.0.id.clone(), title, workflow.0.execution, prompt))
    }
}

fn run(
    trigger: On<vmux_ecs::UiEvent<RunWorkflowRequest>>,
    manifests: Query<&FeatureManifest>,
    contributed_pages: ContributedPages,
    workspace: Option<Single<&CommandBarWorkspaceSnapshot>>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut starts: MessageWriter<StartRequest>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    let resolved = WorkflowPrompt::resolve_workflow(manifests.iter(), payload).or_else(|| {
        let tool_name = payload.workflow_id.trim().strip_prefix("tool:")?;
        let (tool, action) = manifests.iter().find_map(|manifest| {
            manifest.tools.iter().find_map(|tool| {
                (tool.name == tool_name)
                    .then_some(tool.pane_action.as_ref().map(|action| (tool, action)))
                    .flatten()
            })
        })?;
        let title = if action.title_message_id.is_empty() {
            action.title.clone()
        } else {
            vmux_ui::i18n::translate(&action.title_message_id)
        };
        let base = if action.prompt.trim().is_empty() {
            format!("Use {} on the active pane.", tool.name)
        } else {
            action.prompt.clone()
        };
        let tools = if payload.selected_tools.is_empty() {
            vec![tool.name.clone()]
        } else {
            payload.selected_tools.clone()
        };
        let prompt = WorkflowPrompt::compose_text(
            &base,
            payload.target_url.as_deref(),
            &tools,
            payload.extra_prompt.as_deref(),
        );
        Some((
            payload.workflow_id.trim().to_string(),
            title,
            action.execution,
            prompt,
        ))
    });
    let Some((workflow_id, title, execution, prompt)) = resolved else {
        return;
    };
    let agent = contributed_pages
        .prompt_url(None)
        .and_then(|url| Route::requested_agent(&url))
        .unwrap_or_else(|| AgentId("claude".to_string()));
    let cwd = workspace
        .and_then(|snapshot| snapshot.project_root.as_deref().map(PathBuf::from))
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        })
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .filter(|path| path.is_absolute())
        })
        .unwrap_or_else(std::env::temp_dir);
    let request = match execution {
        WorkflowExecution::BackgroundOneShot => {
            StartRequest::from_prompt_background(prompt, cwd, agent)
        }
        WorkflowExecution::ForegroundSession => {
            StartRequest::from_prompt(prompt, cwd, agent, PageOpenTarget::NewStack, Vec::new())
        }
    };
    let session_id = crate::host::session::start::StartRequestOps(&request)
        .id()
        .clone();
    let run_id = session_id.0.clone();
    let session_url = Route::Session(session_id.clone()).url();
    starts.write(request);
    commands.spawn((
        Name::new(format!("Workflow run {workflow_id}")),
        WorkflowRun {
            run_id: run_id.clone(),
            workflow_id: workflow_id.clone(),
            title: title.clone(),
            session_url: session_url.clone(),
            started: false,
        },
    ));
    for mut active in &mut active_runs {
        active.0 = Some(ActiveWorkflowRunRow {
            run_id: run_id.clone(),
            workflow_id: workflow_id.clone(),
            title: title.clone(),
            phase: "running".to_string(),
            awaiting_approval: false,
            session_url: session_url.clone(),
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
            if workflow.has_surface(WorkflowSurface::CommandBar) {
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

fn handle_command_bar_choice(
    mut chosen: MessageReader<ContributedCommandChosen>,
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
    starts: Query<(&StartRequest, &OperationState)>,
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
            crate::host::session::start::StartRequestOps(start).id().0 == run.run_id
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
