use std::path::PathBuf;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::*;
use vmux_api::workflow::{
    ActiveWorkflowRunRow, CancelWorkflowRunRequest, OpenWorkflowSessionRequest, RunWorkflowRequest,
};
use vmux_command::{CommandBarWorkspaceSnapshot, ContributedCommand, ContributedPages};
use vmux_ecs::{ActiveWorkflowRun, ContributedCommandChosen, PageOpenRequest, PageOpenTarget};
use vmux_feature::manifest::{AgentWorkflow, FeatureManifest, WorkflowExecution, WorkflowSurface};
use vmux_session::{AgentId, Route, RunState, Session, SessionId};

use super::session::StartRequest;

pub(super) struct WorkflowRunPlugin;

impl Plugin for WorkflowRunPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<ContributedCommandChosen>()
            .add_plugins(UiEventPlugin::<(
                RunWorkflowRequest,
                CancelWorkflowRunRequest,
                OpenWorkflowSessionRequest,
            )>::default())
            .add_systems(Startup, spawn_active_projection)
            .add_observer(run_workflow)
            .add_observer(cancel_workflow)
            .add_observer(open_workflow_session)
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
    session_id: SessionId,
    session_url: String,
}

fn spawn_active_projection(mut commands: Commands) {
    commands.spawn((
        Name::new("Active workflow run"),
        ActiveWorkflowRun::default(),
    ));
}

pub(super) fn expand_slash_workflow<'a>(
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
                return Some(compose_prompt(
                    workflow,
                    None,
                    &workflow.default_tools,
                    extra,
                ));
            }
        }
    }
    None
}

fn find_workflow<'a>(
    manifests: impl Iterator<Item = &'a FeatureManifest>,
    workflow_id: &str,
) -> Option<&'a AgentWorkflow> {
    for manifest in manifests {
        for workflow in &manifest.workflows {
            if workflow.id == workflow_id {
                return Some(workflow);
            }
        }
    }
    None
}

fn compose_prompt(
    workflow: &AgentWorkflow,
    target_url: Option<&str>,
    selected_tools: &[String],
    extra_prompt: Option<&str>,
) -> String {
    let tools = if selected_tools.is_empty() {
        &workflow.default_tools
    } else {
        selected_tools
    };
    let mut prompt = workflow.prompt.clone();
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

fn run_workflow(
    trigger: On<UiInput<RunWorkflowRequest>>,
    manifests: Query<&FeatureManifest>,
    contributed_pages: ContributedPages,
    workspace: Option<Single<&CommandBarWorkspaceSnapshot>>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut starts: MessageWriter<StartRequest>,
    mut commands: Commands,
) {
    let payload = &trigger.event().payload;
    let Some(workflow) = find_workflow(manifests.iter(), payload.workflow_id.trim()) else {
        return;
    };
    let prompt = compose_prompt(
        workflow,
        payload.target_url.as_deref(),
        &payload.selected_tools,
        payload.extra_prompt.as_deref(),
    );
    let agent = contributed_pages
        .prompt_url(None)
        .and_then(|url| Route::requested_agent(&url))
        .unwrap_or_else(|| AgentId("claude".to_string()));
    let cwd = workspace
        .and_then(|snapshot| snapshot.project_root.as_deref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let request = match workflow.execution {
        WorkflowExecution::BackgroundOneShot => {
            StartRequest::from_prompt_background(prompt, cwd, agent)
        }
        WorkflowExecution::ForegroundSession => {
            StartRequest::from_prompt(prompt, cwd, agent, PageOpenTarget::NewStack, Vec::new())
        }
    };
    let session_id = request.id().clone();
    let run_id = session_id.0.clone();
    let session_url = Route::Session(session_id.clone()).url();
    let title = if workflow.title_message_id.is_empty() {
        workflow.title.clone()
    } else {
        vmux_ui::i18n::translate(&workflow.title_message_id)
    };
    starts.write(request);
    commands.spawn((
        Name::new(format!("Workflow run {}", workflow.id)),
        WorkflowRun {
            run_id: run_id.clone(),
            workflow_id: workflow.id.clone(),
            title: title.clone(),
            session_id,
            session_url: session_url.clone(),
        },
    ));
    for mut active in &mut active_runs {
        active.0 = Some(ActiveWorkflowRunRow {
            run_id: run_id.clone(),
            workflow_id: workflow.id.clone(),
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
        commands.trigger(UiInput {
            webview: event.stack.unwrap_or(Entity::PLACEHOLDER),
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
    runs: Query<(Entity, &WorkflowRun)>,
    sessions: Query<(&SessionId, Option<&RunState>), With<Session>>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut commands: Commands,
) {
    let mut latest = None;
    for (entity, run) in &runs {
        let state = sessions
            .iter()
            .find(|(id, _)| *id == &run.session_id)
            .and_then(|(_, state)| state.copied());
        match state {
            Some(RunState::Idle | RunState::Errored) => {
                commands.entity(entity).despawn();
            }
            Some(RunState::AwaitingApproval) => {
                latest = Some(ActiveWorkflowRunRow {
                    run_id: run.run_id.clone(),
                    workflow_id: run.workflow_id.clone(),
                    title: run.title.clone(),
                    phase: "awaiting_approval".to_string(),
                    awaiting_approval: true,
                    session_url: run.session_url.clone(),
                });
            }
            Some(RunState::Streaming) | None => {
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

fn cancel_workflow(
    trigger: On<UiInput<CancelWorkflowRunRequest>>,
    runs: Query<(Entity, &WorkflowRun)>,
    mut active_runs: Query<&mut ActiveWorkflowRun>,
    mut commands: Commands,
) {
    let target = trigger.event().payload.run_id.trim();
    for (entity, run) in &runs {
        if run.run_id == target {
            commands.entity(entity).despawn();
        }
    }
    for mut active in &mut active_runs {
        if active.0.as_ref().is_some_and(|item| item.run_id == target) {
            active.0 = None;
        }
    }
}

fn open_workflow_session(
    trigger: On<UiInput<OpenWorkflowSessionRequest>>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_run_spawns_background_start_request_and_tracks_open_and_cancel() {
        let mut app = App::new();
        app.add_plugins(WorkflowRunPlugin);
        let manifest = FeatureManifest::parse(
            r#"(
                workflows: [
                    (
                        id: "knowledge_note_from_page",
                        slash: "note",
                        title: "Take note from page",
                        description: "Save note",
                        icon: "Brain",
                        surfaces: [BrowserToolbar, SlashCommand, CommandBar],
                        default_tools: ["browser_read_page", "write_knowledge"],
                        optional_tools: ["search_knowledge"],
                        execution: BackgroundOneShot,
                        prompt: "Read the page and save a note.",
                    ),
                ],
            )"#,
        );
        app.world_mut().spawn(manifest);
        app.update();

        let webview = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiInput {
            webview,
            payload: RunWorkflowRequest {
                workflow_id: "knowledge_note_from_page".into(),
                target_url: Some("https://example.com/article".into()),
                selected_tools: vec![
                    "browser_read_page".into(),
                    "write_knowledge".into(),
                    "search_knowledge".into(),
                ],
                extra_prompt: Some("Focus on benchmarks".into()),
            },
        });
        app.update();

        let starts: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<StartRequest>>()
            .drain()
            .collect();
        assert_eq!(starts.len(), 1);
        assert!(starts[0].prompt.contains("https://example.com/article"));
        assert!(starts[0].prompt.contains("search_knowledge"));
        assert!(starts[0].prompt.contains("Focus on benchmarks"));
        let run_id = starts[0].id().0.clone();

        let active = app
            .world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .clone()
            .expect("active workflow run");
        assert_eq!(active.run_id, run_id);
        assert_eq!(active.phase, "running");

        app.world_mut().trigger(UiInput {
            webview,
            payload: OpenWorkflowSessionRequest {
                run_id: run_id.clone(),
            },
        });
        app.update();
        let opens: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .collect();
        assert_eq!(opens.len(), 1);
        assert!(opens[0].url.contains(&run_id));

        app.world_mut().trigger(UiInput {
            webview,
            payload: CancelWorkflowRunRequest { run_id },
        });
        app.update();
        let active = app
            .world_mut()
            .query::<&ActiveWorkflowRun>()
            .single(app.world())
            .unwrap()
            .0
            .clone();
        assert!(active.is_none());

        let manifests = [FeatureManifest::parse(
            r#"(
                workflows: [
                    (
                        id: "knowledge_note_from_page",
                        slash: "note",
                        title: "Take note from page",
                        surfaces: [SlashCommand],
                        default_tools: ["browser_read_page", "write_knowledge"],
                        prompt: "Read and save.",
                    ),
                ],
            )"#,
        )];
        let expanded = expand_slash_workflow(manifests.iter(), "/note keep quotes").unwrap();
        assert!(expanded.contains("Read and save."));
        assert!(expanded.contains("browser_read_page, write_knowledge"));
        assert!(expanded.contains("keep quotes"));
        assert!(expand_slash_workflow(manifests.iter(), "/unknown").is_none());
    }
}
