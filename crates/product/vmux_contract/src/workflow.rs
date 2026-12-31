#[cfg(feature = "workflow")]
use std::collections::BTreeSet;

#[cfg(feature = "workflow")]
use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::Component;
#[cfg(feature = "workflow")]
use bevy_ecs::prelude::{
    Changed, Commands, Entity, EntityEvent, IntoScheduleConfigs, On, Or, Populated, Query, With,
};
#[cfg(feature = "workflow")]
use vmux_api::address::{AddressOption, PageAddress};
use vmux_api::workflow::ActiveWorkflowRunRow;
#[cfg(feature = "workflow")]
use vmux_api::{BuiltinIcon, VmuxRoute};
#[cfg(feature = "workflow")]
use vmux_ecs::{
    PageMetadata, UiEvent, UiIpcEventPlugin, UiIpcSet, UiState, UiStateEmitSet, UiStatePlugin,
    UiStateWrite,
};
#[cfg(feature = "workflow")]
use vmux_manifest::manifest::FeatureManifest;
#[cfg(feature = "workflow")]
use vmux_workflow::{
    CancelRequest, JobNodeView, RefreshRequest, RunRequest, RunStatus, SelectJobRequest,
    SelectRequest, Session, SlashEntry, Snapshot, SummaryRow,
};

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveWorkflowRun(pub Option<ActiveWorkflowRunRow>);

#[cfg(feature = "workflow")]
#[vmux_api::ui_state(Default)]
pub struct WorkflowUiState {
    pub address: PageAddress,
    pub root_path: String,
    pub workflows: Vec<SummaryRow>,
    pub slash_workflows: Vec<SlashEntry>,
    pub selected_workflow: Option<String>,
    pub selected_job: Option<String>,
    pub jobs: Vec<JobNodeView>,
    pub active_run_status: RunStatus,
    pub logs: Vec<String>,
    pub status_error: Option<String>,
}

#[cfg(feature = "workflow")]
#[vmux_api::ui_event]
pub struct WorkflowRefreshRequest {
    pub root: Option<String>,
}

#[cfg(feature = "workflow")]
#[vmux_api::ui_event]
pub struct WorkflowSelectRequest {
    pub workflow_id: String,
}

#[cfg(feature = "workflow")]
#[vmux_api::ui_event]
pub struct WorkflowSelectJobRequest {
    pub job_id: Option<String>,
}

#[cfg(feature = "workflow")]
#[vmux_api::ui_event]
pub struct WorkflowRunRequest {
    pub workflow_id: String,
    pub job_id: Option<String>,
}

#[cfg(feature = "workflow")]
#[vmux_api::ui_event]
pub struct WorkflowCancelRequest {}

#[cfg(feature = "workflow")]
pub struct WorkflowPageBridgePlugin;

#[cfg(feature = "workflow")]
impl Plugin for WorkflowPageBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<WorkflowUiState>::default(),
            UiIpcEventPlugin::<(
                WorkflowRefreshRequest,
                WorkflowSelectRequest,
                WorkflowSelectJobRequest,
                WorkflowRunRequest,
                WorkflowCancelRequest,
            )>::default(),
        ))
        .add_observer(on_refresh_ipc)
        .add_observer(on_select_ipc)
        .add_observer(on_select_job_ipc)
        .add_observer(on_run_ipc)
        .add_observer(on_cancel_ipc)
        .add_systems(Update, sync_url.after(UiIpcSet::Dispatch))
        .add_systems(Last, publish_state.before(UiStateEmitSet));
    }
}

#[cfg(feature = "workflow")]
fn on_refresh_ipc(event: On<UiEvent<WorkflowRefreshRequest>>, mut commands: Commands) {
    commands.trigger(RefreshRequest {
        entity: event.event_target(),
        root: event.payload.root.clone(),
    });
}

#[cfg(feature = "workflow")]
fn on_select_ipc(event: On<UiEvent<WorkflowSelectRequest>>, mut commands: Commands) {
    commands.trigger(SelectRequest {
        entity: event.event_target(),
        workflow_id: event.payload.workflow_id.clone(),
    });
}

#[cfg(feature = "workflow")]
fn on_select_job_ipc(event: On<UiEvent<WorkflowSelectJobRequest>>, mut commands: Commands) {
    commands.trigger(SelectJobRequest {
        entity: event.event_target(),
        job_id: event.payload.job_id.clone(),
    });
}

#[cfg(feature = "workflow")]
fn on_run_ipc(event: On<UiEvent<WorkflowRunRequest>>, mut commands: Commands) {
    commands.trigger(RunRequest {
        entity: event.event_target(),
        workflow_id: event.payload.workflow_id.clone(),
        job_id: event.payload.job_id.clone(),
    });
}

#[cfg(feature = "workflow")]
fn on_cancel_ipc(event: On<UiEvent<WorkflowCancelRequest>>, mut commands: Commands) {
    commands.trigger(CancelRequest {
        entity: event.event_target(),
    });
}

#[cfg(feature = "workflow")]
fn sync_url(
    pages: Populated<(Entity, &PageMetadata), (Changed<PageMetadata>, With<Session>)>,
    mut commands: Commands,
) {
    for (entity, meta) in &pages {
        if let Ok(route) = VmuxRoute::try_from(meta.url.as_str())
            && let Some(id) = Vec::<&str>::from(&route).first().copied()
        {
            commands.trigger(SelectRequest {
                entity,
                workflow_id: id.to_owned(),
            });
        }
    }
}

#[cfg(feature = "workflow")]
fn publish_state(
    sessions: Query<
        (
            Entity,
            &Snapshot,
            Option<&PageMetadata>,
            Option<&UiState<WorkflowUiState>>,
        ),
        Or<(Changed<Snapshot>, Changed<PageMetadata>)>,
    >,
    manifests: Query<&FeatureManifest>,
    mut commands: Commands,
) {
    if sessions.is_empty() {
        return;
    }
    let mut slash_workflows: Vec<SlashEntry> = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for manifest in &manifests {
        for wf in &manifest.workflows {
            if !wf.slash.is_empty() && seen_ids.insert(wf.id.clone()) {
                slash_workflows.push(SlashEntry {
                    id: wf.id.clone(),
                    slash: wf.slash.clone(),
                    title: wf.title.clone(),
                    description: wf.description.clone(),
                    tools: wf.default_tools.clone(),
                });
            }
        }
    }
    slash_workflows.sort_by(|a, b| a.slash.cmp(&b.slash));
    for (entity, state, meta, _) in &sessions {
        let url = meta.map(|m| m.url.as_str()).unwrap_or("vmux://workflows/");
        let snapshot = WorkflowUiState {
            address: PageAddress {
                url: url.to_owned(),
                current: AddressOption {
                    label_key: "workflows-title".into(),
                    icon: Some(BuiltinIcon::GitBranch),
                    ..Default::default()
                },
                ..Default::default()
            },
            root_path: state.root_path.clone(),
            workflows: state.workflows.clone(),
            slash_workflows: slash_workflows.clone(),
            selected_workflow: state.selected_workflow.clone(),
            selected_job: state.selected_job.clone(),
            jobs: state.jobs.clone(),
            active_run_status: state.active_run_status,
            logs: state.logs.clone(),
            status_error: state.status_error.clone(),
        };
        commands.trigger(UiStateWrite::<WorkflowUiState>::from_event(
            entity, &snapshot,
        ));
    }
}
