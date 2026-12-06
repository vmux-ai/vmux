use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy::prelude::{
    Add, App, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Last, On,
    Plugin, Query, Remove, Update,
};
use bevy_cef::prelude::UiInput;
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::{PageMetadata, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite};

use crate::driver::{RunSignal, WorkflowIo};
use crate::{
    JobNodeView, WorkflowCancelRequest, WorkflowRefreshRequest, WorkflowRunRequest,
    WorkflowSelectJobRequest, WorkflowSelectRequest, WorkflowStatus, WorkflowSummaryRow,
    WorkflowUiState,
};

use super::plan::{build_dag, discover_workflows};

const MAX_LOG_LINES: usize = 500;

pub(super) struct SessionPlugin;

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<WorkflowUiState>::default())
            .add_observer(on_add)
            .add_observer(on_remove)
            .add_observer(on_refresh)
            .add_observer(on_select)
            .add_observer(on_select_job)
            .add_observer(on_run)
            .add_observer(on_cancel)
            .add_systems(
                Update,
                (sync_url, drain_runs).after(bevy_cef::prelude::UiEventSystems::Flush),
            )
            .add_systems(Last, publish_state.before(UiStateEmitSet));
    }
}

#[derive(Component)]
#[require(UiState<WorkflowUiState>)]
pub(crate) struct WorkflowSession {
    root: PathBuf,
    workflows: Vec<WorkflowSummaryRow>,
    selected_workflow: Option<String>,
    selected_job: Option<String>,
    jobs: Vec<JobNodeView>,
    active_run_status: WorkflowStatus,
    logs: Vec<String>,
    status_error: Option<String>,
    cancel_flag: Option<Arc<AtomicBool>>,
    rx: Option<Mutex<mpsc::Receiver<RunSignal>>>,
    dirty: bool,
}

impl Default for WorkflowSession {
    fn default() -> Self {
        Self {
            root: WorkflowIo::default_root(),
            workflows: Vec::new(),
            selected_workflow: None,
            selected_job: None,
            jobs: Vec::new(),
            active_run_status: WorkflowStatus::Idle,
            logs: Vec::new(),
            status_error: None,
            cancel_flag: None,
            rx: None,
            dirty: true,
        }
    }
}

impl WorkflowSession {
    fn reload(&mut self) {
        self.workflows = discover_workflows(&self.root);
        let keep = self
            .selected_workflow
            .as_ref()
            .is_some_and(|id| self.workflows.iter().any(|w| &w.id == id));
        if !keep {
            self.selected_workflow = self.workflows.first().map(|w| w.id.clone());
            self.selected_job = None;
        }
        self.load_selected_dag();
        self.dirty = true;
    }

    fn load_selected_dag(&mut self) {
        self.status_error = None;
        let Some(id) = self.selected_workflow.as_deref() else {
            self.jobs.clear();
            return;
        };
        match build_dag(&self.root, id, None) {
            Ok((views, _)) => self.jobs = views,
            Err(err) => {
                self.jobs.clear();
                self.status_error = Some(err);
            }
        }
    }

    fn start_run(&mut self, workflow_id: String, job_id: Option<String>) {
        self.stop_run();
        self.selected_workflow = Some(workflow_id.clone());
        self.selected_job = job_id.clone();
        self.logs.clear();
        self.status_error = None;
        match build_dag(&self.root, &workflow_id, job_id.as_deref()) {
            Ok((views, specs)) => {
                let (tx, rx) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                self.jobs = views;
                self.active_run_status = WorkflowStatus::Running;
                self.cancel_flag = Some(Arc::clone(&cancel));
                self.rx = Some(Mutex::new(rx));
                WorkflowIo::new(self.root.clone()).spawn_dag_run(specs, cancel, tx);
            }
            Err(err) => {
                self.status_error = Some(err);
                self.active_run_status = WorkflowStatus::Failed;
            }
        }
        self.dirty = true;
    }

    fn stop_run(&mut self) {
        if let Some(flag) = self.cancel_flag.take() {
            flag.store(true, Ordering::Release);
        }
        self.rx = None;
    }

    fn address(&self, url: &str) -> PageAddress {
        PageAddress {
            url: url.to_owned(),
            current: AddressOption {
                label_key: "workflows-title".into(),
                icon: Some(vmux_api::BuiltinIcon::GitBranch),
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

fn on_add(add: On<Add<WorkflowSession>>, mut sessions: Query<&mut WorkflowSession>) {
    if let Ok(mut session) = sessions.get_mut(add.event_target()) {
        session.reload();
    }
}

fn on_remove(remove: On<Remove<WorkflowSession>>, mut sessions: Query<&mut WorkflowSession>) {
    if let Ok(mut session) = sessions.get_mut(remove.event_target()) {
        session.stop_run();
    }
}

fn on_refresh(
    event: On<UiInput<WorkflowRefreshRequest>>,
    mut sessions: Query<&mut WorkflowSession>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(root) = event
        .payload
        .root
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        session.root = PathBuf::from(root.trim());
    }
    session.reload();
}

fn on_select(event: On<UiInput<WorkflowSelectRequest>>, mut sessions: Query<&mut WorkflowSession>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    session.selected_workflow = Some(event.payload.workflow_id.clone());
    session.selected_job = None;
    session.load_selected_dag();
    session.dirty = true;
}

fn on_select_job(
    event: On<UiInput<WorkflowSelectJobRequest>>,
    mut sessions: Query<&mut WorkflowSession>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    session.selected_job = event.payload.job_id.clone();
    session.dirty = true;
}

fn on_run(event: On<UiInput<WorkflowRunRequest>>, mut sessions: Query<&mut WorkflowSession>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    session.start_run(
        event.payload.workflow_id.clone(),
        event.payload.job_id.clone(),
    );
}

fn on_cancel(event: On<UiInput<WorkflowCancelRequest>>, mut sessions: Query<&mut WorkflowSession>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(flag) = &session.cancel_flag {
        flag.store(true, Ordering::Release);
        session.dirty = true;
    }
}

fn sync_url(mut pages: Query<(&PageMetadata, &mut WorkflowSession), Changed<PageMetadata>>) {
    for (meta, mut session) in &mut pages {
        if let Some(route) = vmux_api::VmuxRoute::parse(&meta.url)
            && let Some(id) = route.path_segments().next()
            && session.selected_workflow.as_deref() != Some(id)
        {
            session.selected_workflow = Some(id.to_owned());
            session.load_selected_dag();
            session.dirty = true;
        }
    }
}

fn drain_runs(mut sessions: Query<&mut WorkflowSession>) {
    for mut session in &mut sessions {
        let mut drained = Vec::new();
        if let Some(rx) = &session.rx
            && let Ok(guard) = rx.lock()
        {
            while let Ok(signal) = guard.try_recv() {
                drained.push(signal);
            }
        }
        if drained.is_empty() {
            continue;
        }
        let mut finished = false;
        for signal in drained {
            match signal {
                RunSignal::JobStatus(job_id, status) => {
                    if let Some(job) = session.jobs.iter_mut().find(|j| j.id == job_id) {
                        job.status = status;
                    }
                }
                RunSignal::StepStatus(job_id, idx, status, dur) => {
                    if let Some(job) = session.jobs.iter_mut().find(|j| j.id == job_id)
                        && let Some(step) = job.steps.get_mut(idx)
                    {
                        step.status = status;
                        if dur.is_some() {
                            step.duration_ms = dur;
                        }
                    }
                }
                RunSignal::Log(line) => {
                    if session.logs.len() >= MAX_LOG_LINES {
                        session.logs.remove(0);
                    }
                    session.logs.push(line);
                }
                RunSignal::Finished(status) => {
                    session.active_run_status = status;
                    finished = true;
                }
            }
        }
        if finished {
            session.rx = None;
            session.cancel_flag = None;
        }
        session.dirty = true;
    }
}

fn publish_state(
    mut sessions: Query<(Entity, &mut WorkflowSession, Option<&PageMetadata>)>,
    mut commands: Commands,
) {
    for (entity, mut session, meta) in &mut sessions {
        if !session.dirty {
            continue;
        }
        session.dirty = false;
        let url = meta.map(|m| m.url.as_str()).unwrap_or("vmux://workflows/");
        let snapshot = WorkflowUiState {
            address: session.address(url),
            root_path: session.root.display().to_string(),
            workflows: session.workflows.clone(),
            selected_workflow: session.selected_workflow.clone(),
            selected_job: session.selected_job.clone(),
            jobs: session.jobs.clone(),
            active_run_status: session.active_run_status,
            logs: session.logs.clone(),
            status_error: session.status_error.clone(),
        };
        commands.trigger(UiStateWrite::<WorkflowUiState>::from_event(
            entity, &snapshot,
        ));
    }
}
