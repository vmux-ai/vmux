use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::Waker;

use bevy::ecs::system::SystemParam;
use bevy::prelude::{
    Add, App, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, Last, On,
    Plugin, Query, Remove, Res, Update,
};
use bevy_cef::prelude::UiInput;
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::{JobWake, PageMetadata, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite};

use crate::driver::{RunSignal, WorkflowIo};
use crate::{
    JobNodeView, SlashWorkflowRow, WorkflowCancelRequest, WorkflowRefreshRequest,
    WorkflowRunRequest, WorkflowSelectJobRequest, WorkflowSelectRequest, WorkflowStatus,
    WorkflowSummaryRow, WorkflowUiState,
};

use super::plan::WorkflowPlanner;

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
    active_run_workflow: Option<String>,
    active_run_jobs: Vec<JobNodeView>,
    active_run_logs: Vec<String>,
    active_run_live_status: WorkflowStatus,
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
            active_run_workflow: None,
            active_run_jobs: Vec::new(),
            active_run_logs: Vec::new(),
            active_run_live_status: WorkflowStatus::Idle,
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

#[derive(SystemParam)]
struct WorkflowSessions<'w, 's> {
    sessions: Query<'w, 's, &'static mut WorkflowSession>,
}

impl WorkflowSessions<'_, '_> {
    fn reload(session: &mut WorkflowSession) {
        session.workflows = WorkflowPlanner(&session.root).discover();
        let keep = session
            .selected_workflow
            .as_ref()
            .is_some_and(|id| session.workflows.iter().any(|w| &w.id == id));
        if !keep {
            session.selected_workflow = session.workflows.first().map(|w| w.id.clone());
            session.selected_job = None;
        }
        if session.active_run_workflow != session.selected_workflow {
            session.logs.clear();
            session.active_run_status = WorkflowStatus::Idle;
            Self::load_selected_dag(session);
        } else if session.rx.is_none() {
            Self::load_selected_dag(session);
        }
        session.dirty = true;
    }

    fn load_selected_dag(session: &mut WorkflowSession) {
        session.status_error = None;
        let Some(id) = session.selected_workflow.as_deref() else {
            session.jobs.clear();
            return;
        };
        match WorkflowPlanner(&session.root).build_dag(id, None) {
            Ok((views, _)) => session.jobs = views,
            Err(err) => {
                session.jobs.clear();
                session.status_error = Some(err);
            }
        }
    }

    fn start_run(
        session: &mut WorkflowSession,
        workflow_id: String,
        job_id: Option<String>,
        waker: Option<Waker>,
    ) {
        Self::stop_run(session);
        session.selected_workflow = Some(workflow_id.clone());
        session.selected_job = job_id.clone();
        session.logs.clear();
        session.status_error = None;
        match WorkflowPlanner(&session.root).build_dag(&workflow_id, job_id.as_deref()) {
            Ok((views, specs)) => {
                let (tx, rx) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                session.active_run_jobs = views.clone();
                session.active_run_logs.clear();
                session.active_run_live_status = WorkflowStatus::Running;
                session.jobs = views;
                session.active_run_workflow = Some(workflow_id);
                session.active_run_status = WorkflowStatus::Running;
                session.cancel_flag = Some(Arc::clone(&cancel));
                session.rx = Some(Mutex::new(rx));
                WorkflowIo::new(session.root.clone()).spawn_dag_run(specs, cancel, tx, waker);
            }
            Err(err) => {
                session.status_error = Some(err);
                session.active_run_status = WorkflowStatus::Failed;
            }
        }
        session.dirty = true;
    }

    fn stop_run(session: &mut WorkflowSession) {
        if let Some(flag) = session.cancel_flag.take() {
            flag.store(true, Ordering::Release);
        }
        session.rx = None;
        session.active_run_workflow = None;
    }
}

fn on_add(add: On<Add<WorkflowSession>>, mut sessions: WorkflowSessions) {
    if let Ok(mut session) = sessions.sessions.get_mut(add.event_target()) {
        WorkflowSessions::reload(&mut session);
    }
}

fn on_remove(remove: On<Remove<WorkflowSession>>, mut sessions: WorkflowSessions) {
    if let Ok(mut session) = sessions.sessions.get_mut(remove.event_target()) {
        WorkflowSessions::stop_run(&mut session);
    }
}

fn on_refresh(event: On<UiInput<WorkflowRefreshRequest>>, mut sessions: WorkflowSessions) {
    let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(root) = event
        .payload
        .root
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let next_root = PathBuf::from(root.trim());
        if session.root != next_root {
            WorkflowSessions::stop_run(&mut session);
            session.logs.clear();
            session.active_run_status = WorkflowStatus::Idle;
            session.root = next_root;
        }
    }
    WorkflowSessions::reload(&mut session);
}

fn on_select(event: On<UiInput<WorkflowSelectRequest>>, mut sessions: WorkflowSessions) {
    let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) else {
        return;
    };
    if session.selected_workflow.as_deref() == Some(event.payload.workflow_id.as_str()) {
        return;
    }
    session.selected_workflow = Some(event.payload.workflow_id.clone());
    session.selected_job = None;
    if session.active_run_workflow.is_some()
        && session.active_run_workflow == session.selected_workflow
    {
        session.jobs = session.active_run_jobs.clone();
        session.logs = session.active_run_logs.clone();
        session.active_run_status = session.active_run_live_status;
    } else {
        session.logs.clear();
        session.active_run_status = WorkflowStatus::Idle;
        WorkflowSessions::load_selected_dag(&mut session);
    }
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

fn on_run(
    event: On<UiInput<WorkflowRunRequest>>,
    wake: Option<Res<JobWake>>,
    mut sessions: WorkflowSessions,
) {
    let Ok(mut session) = sessions.sessions.get_mut(event.event_target()) else {
        return;
    };
    WorkflowSessions::start_run(
        &mut session,
        event.payload.workflow_id.clone(),
        event.payload.job_id.clone(),
        JobWake::optional_waker(wake.as_deref()),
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
            session.selected_job = None;
            if session.active_run_workflow.is_some()
                && session.active_run_workflow == session.selected_workflow
            {
                session.jobs = session.active_run_jobs.clone();
                session.logs = session.active_run_logs.clone();
                session.active_run_status = session.active_run_live_status;
            } else {
                session.logs.clear();
                session.active_run_status = WorkflowStatus::Idle;
                WorkflowSessions::load_selected_dag(&mut session);
            }
            session.dirty = true;
        }
    }
}

fn drain_runs(mut sessions: Query<&mut WorkflowSession>) {
    for mut session in &mut sessions {
        let mut drained = Vec::new();
        let mut disconnected = false;
        if let Some(rx) = &session.rx
            && let Ok(guard) = rx.lock()
        {
            loop {
                match guard.try_recv() {
                    Ok(signal) => drained.push(signal),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if drained.is_empty() && !disconnected {
            continue;
        }
        let applies_to_selected = session.active_run_workflow.is_some()
            && session.active_run_workflow == session.selected_workflow;
        let mut finished = false;
        let mut changed = false;
        for signal in drained {
            match signal {
                RunSignal::JobStatus(job_id, status) => {
                    if let Some(job) = session.active_run_jobs.iter_mut().find(|j| j.id == job_id) {
                        job.status = status;
                    }
                    if applies_to_selected
                        && let Some(job) = session.jobs.iter_mut().find(|j| j.id == job_id)
                    {
                        job.status = status;
                        changed = true;
                    }
                }
                RunSignal::StepStatus(job_id, idx, status, dur) => {
                    if let Some(job) = session.active_run_jobs.iter_mut().find(|j| j.id == job_id)
                        && let Some(step) = job.steps.get_mut(idx)
                    {
                        step.status = status;
                        if dur.is_some() {
                            step.duration_ms = dur;
                        }
                    }
                    if applies_to_selected
                        && let Some(job) = session.jobs.iter_mut().find(|j| j.id == job_id)
                        && let Some(step) = job.steps.get_mut(idx)
                    {
                        step.status = status;
                        if dur.is_some() {
                            step.duration_ms = dur;
                        }
                        changed = true;
                    }
                }
                RunSignal::Log(line) => {
                    session.active_run_logs.push(line.clone());
                    if applies_to_selected {
                        session.logs.push(line);
                        changed = true;
                    }
                }
                RunSignal::Finished(status) => {
                    session.active_run_live_status = status;
                    if applies_to_selected {
                        session.active_run_status = status;
                        changed = true;
                    }
                    finished = true;
                }
            }
        }
        if session.active_run_logs.len() > MAX_LOG_LINES {
            let excess = session.active_run_logs.len() - MAX_LOG_LINES;
            session.active_run_logs.drain(..excess);
        }
        if session.logs.len() > MAX_LOG_LINES {
            let excess = session.logs.len() - MAX_LOG_LINES;
            session.logs.drain(..excess);
        }
        if disconnected && !finished {
            session.active_run_live_status = WorkflowStatus::Failed;
            if applies_to_selected {
                session.active_run_status = WorkflowStatus::Failed;
            }
            session.status_error = Some("Workflow runner terminated unexpectedly".into());
            finished = true;
            changed = true;
        }
        if finished {
            session.rx = None;
            session.cancel_flag = None;
            session.active_run_workflow = None;
        }
        if changed {
            session.dirty = true;
        }
    }
}

fn publish_state(
    mut sessions: Query<(Entity, &mut WorkflowSession, Option<&PageMetadata>)>,
    manifests: Query<&vmux_feature::manifest::FeatureManifest>,
    mut commands: Commands,
) {
    let mut slash_workflows: Vec<SlashWorkflowRow> = Vec::new();
    let mut seen_ids = std::collections::BTreeSet::new();
    for manifest in &manifests {
        for wf in &manifest.workflows {
            if !wf.slash.is_empty() && seen_ids.insert(wf.id.clone()) {
                slash_workflows.push(SlashWorkflowRow {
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
    for (entity, mut session, meta) in &mut sessions {
        if !session.dirty {
            continue;
        }
        session.dirty = false;
        let url = meta.map(|m| m.url.as_str()).unwrap_or("vmux://workflows/");
        let snapshot = WorkflowUiState {
            address: PageAddress {
                url: url.to_owned(),
                current: AddressOption {
                    label_key: "workflows-title".into(),
                    icon: Some(vmux_api::BuiltinIcon::GitBranch),
                    ..Default::default()
                },
                ..Default::default()
            },
            root_path: session.root.display().to_string(),
            workflows: session.workflows.clone(),
            slash_workflows: slash_workflows.clone(),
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn write_two_workflows(root: &std::path::Path) {
        let dir = root.join(".vmux/workflows");
        fs::create_dir_all(&dir).unwrap();
        for (file, name) in [("alpha.yml", "Alpha"), ("beta.yml", "Beta")] {
            fs::write(
                dir.join(file),
                format!(
                    "name: {name}\njobs:\n  build:\n    steps: [{{ name: Build, run: echo {name} }}]\n"
                ),
            )
            .unwrap();
        }
    }

    #[test]
    fn switching_workflows_mid_run_ignores_old_run_signals() {
        let dir = tempfile::tempdir().unwrap();
        write_two_workflows(dir.path());

        let mut app = App::new();
        app.add_plugins(SessionPlugin);
        let entity = app
            .world_mut()
            .spawn(WorkflowSession {
                root: dir.path().to_path_buf(),
                ..Default::default()
            })
            .id();
        app.update();

        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<WorkflowSession>(entity).unwrap();
            session.selected_workflow = Some("alpha".to_string());
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_status = WorkflowStatus::Running;
            session.logs = vec!["[build] alpha old".to_string()];
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().trigger(UiInput {
            webview: entity,
            payload: WorkflowSelectRequest {
                workflow_id: "beta".to_string(),
            },
        });
        tx.send(RunSignal::JobStatus(
            "build".to_string(),
            WorkflowStatus::Failed,
        ))
        .unwrap();
        tx.send(RunSignal::StepStatus(
            "build".to_string(),
            0,
            WorkflowStatus::Failed,
            Some(12),
        ))
        .unwrap();
        tx.send(RunSignal::Log("[build] alpha late".to_string()))
            .unwrap();
        tx.send(RunSignal::Finished(WorkflowStatus::Failed))
            .unwrap();
        app.update();

        let session = app.world().get::<WorkflowSession>(entity).unwrap();
        assert_eq!(session.selected_workflow.as_deref(), Some("beta"));
        assert_eq!(session.active_run_status, WorkflowStatus::Idle);
        assert!(session.logs.is_empty());
        assert_eq!(session.jobs[0].id, "build");
        assert_eq!(session.jobs[0].status, WorkflowStatus::Pending);
        assert_eq!(session.jobs[0].steps[0].status, WorkflowStatus::Pending);
        assert!(session.rx.is_none());
        assert!(session.active_run_workflow.is_none());
    }

    #[test]
    fn url_switch_and_root_refresh_isolate_active_run_signals() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        write_two_workflows(first.path());
        write_two_workflows(second.path());

        let mut app = App::new();
        app.add_plugins(SessionPlugin);
        let entity = app
            .world_mut()
            .spawn((
                PageMetadata {
                    url: "vmux://workflows/alpha".to_string(),
                    ..Default::default()
                },
                WorkflowSession {
                    root: first.path().to_path_buf(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();

        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<WorkflowSession>(entity).unwrap();
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_status = WorkflowStatus::Running;
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().get_mut::<PageMetadata>(entity).unwrap().url =
            "vmux://workflows/beta".to_string();
        tx.send(RunSignal::JobStatus(
            "build".to_string(),
            WorkflowStatus::Succeeded,
        ))
        .unwrap();
        app.update();

        let session = app.world().get::<WorkflowSession>(entity).unwrap();
        assert_eq!(session.selected_workflow.as_deref(), Some("beta"));
        assert_eq!(session.jobs[0].status, WorkflowStatus::Pending);
        assert_eq!(session.active_run_status, WorkflowStatus::Idle);

        let cancel = Arc::new(AtomicBool::new(false));
        let (tx2, rx2) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<WorkflowSession>(entity).unwrap();
            session.active_run_workflow = Some("beta".to_string());
            session.active_run_status = WorkflowStatus::Running;
            session.cancel_flag = Some(Arc::clone(&cancel));
            session.rx = Some(Mutex::new(rx2));
        }
        app.world_mut().trigger(UiInput {
            webview: entity,
            payload: WorkflowRefreshRequest {
                root: Some(second.path().display().to_string()),
            },
        });
        let _ = tx2.send(RunSignal::JobStatus(
            "build".to_string(),
            WorkflowStatus::Failed,
        ));
        app.update();

        let session = app.world().get::<WorkflowSession>(entity).unwrap();
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(session.root, second.path());
        assert_eq!(session.active_run_status, WorkflowStatus::Idle);
        assert_eq!(session.jobs[0].status, WorkflowStatus::Pending);
    }
}
