use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Changed, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, On, Query, Remove,
    Res,
};
use vmux_api::address::{AddressOption, PageAddress};
use vmux_ecs::{
    JobWake, PageMetadata, UiEvent, UiIpcSet, UiState, UiStateEmitSet, UiStatePlugin, UiStateWrite,
};

use super::plan::WorkflowPlanner;
use super::runner::{RunSignal, StageExecutor};
use crate::{
    JobNodeView, SlashWorkflowRow, WorkflowCancelRequest, WorkflowRefreshRequest,
    WorkflowRunRequest, WorkflowSelectJobRequest, WorkflowSelectRequest, WorkflowStatus,
    WorkflowSummaryRow, WorkflowUiState,
};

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
            .add_systems(Update, (sync_url, drain_runs).after(UiIpcSet::Dispatch))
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
            root: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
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

fn on_add(add: On<Add<WorkflowSession>>, mut sessions: Query<&mut WorkflowSession>) {
    let Ok(mut session) = sessions.get_mut(add.event_target()) else {
        return;
    };
    session.workflows = WorkflowPlanner(&session.root).discover();
    let canonical = session.selected_workflow.as_deref().and_then(|id| {
        session
            .workflows
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case(id))
            .map(|w| w.id.clone())
    });
    if let Some(id) = canonical {
        session.selected_workflow = Some(id);
    } else {
        session.selected_workflow = session.workflows.first().map(|w| w.id.clone());
        session.selected_job = None;
    }
    if session.active_run_workflow != session.selected_workflow || session.rx.is_none() {
        if session.active_run_workflow != session.selected_workflow {
            session.logs.clear();
            session.active_run_status = WorkflowStatus::Idle;
        }
        session.status_error = None;
        if let Some(id) = session.selected_workflow.as_deref() {
            match WorkflowPlanner(&session.root).build_dag(id, None) {
                Ok((views, _)) => session.jobs = views,
                Err(err) => {
                    session.jobs.clear();
                    session.status_error = Some(err);
                }
            }
        } else {
            session.jobs.clear();
        }
    } else if session.active_run_workflow.is_some() {
        session.jobs = session.active_run_jobs.clone();
        session.logs = session.active_run_logs.clone();
        session.active_run_status = session.active_run_live_status;
        session.status_error = None;
    }
    session.dirty = true;
}

fn on_remove(remove: On<Remove<WorkflowSession>>, mut sessions: Query<&mut WorkflowSession>) {
    if let Ok(mut session) = sessions.get_mut(remove.event_target()) {
        if let Some(flag) = session.cancel_flag.take() {
            flag.store(true, Ordering::Release);
        }
        session.rx = None;
        session.active_run_workflow = None;
    }
}

fn on_refresh(
    event: On<UiEvent<WorkflowRefreshRequest>>,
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
        let next_root = PathBuf::from(root.trim());
        if session.root != next_root {
            if let Some(flag) = session.cancel_flag.take() {
                flag.store(true, Ordering::Release);
            }
            session.rx = None;
            session.active_run_workflow = None;
            session.logs.clear();
            session.active_run_status = WorkflowStatus::Idle;
            session.root = next_root;
        }
    }
    session.workflows = WorkflowPlanner(&session.root).discover();
    let canonical = session.selected_workflow.as_deref().and_then(|id| {
        session
            .workflows
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case(id))
            .map(|w| w.id.clone())
    });
    if let Some(id) = canonical {
        session.selected_workflow = Some(id);
    } else {
        session.selected_workflow = session.workflows.first().map(|w| w.id.clone());
        session.selected_job = None;
    }
    if session.active_run_workflow != session.selected_workflow || session.rx.is_none() {
        if session.active_run_workflow != session.selected_workflow {
            session.logs.clear();
            session.active_run_status = WorkflowStatus::Idle;
        }
        session.status_error = None;
        if let Some(id) = session.selected_workflow.as_deref() {
            match WorkflowPlanner(&session.root).build_dag(id, None) {
                Ok((views, _)) => session.jobs = views,
                Err(err) => {
                    session.jobs.clear();
                    session.status_error = Some(err);
                }
            }
        } else {
            session.jobs.clear();
        }
    } else if session.active_run_workflow.is_some() {
        session.jobs = session.active_run_jobs.clone();
        session.logs = session.active_run_logs.clone();
        session.active_run_status = session.active_run_live_status;
        session.status_error = None;
    }
    session.dirty = true;
}

fn on_select(event: On<UiEvent<WorkflowSelectRequest>>, mut sessions: Query<&mut WorkflowSession>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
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
        session.status_error = None;
    } else {
        session.logs.clear();
        session.active_run_status = WorkflowStatus::Idle;
        session.status_error = None;
        if let Some(id) = session.selected_workflow.as_deref() {
            match WorkflowPlanner(&session.root).build_dag(id, None) {
                Ok((views, _)) => session.jobs = views,
                Err(err) => {
                    session.jobs.clear();
                    session.status_error = Some(err);
                }
            }
        } else {
            session.jobs.clear();
        }
    }
    session.dirty = true;
}

fn on_select_job(
    event: On<UiEvent<WorkflowSelectJobRequest>>,
    mut sessions: Query<&mut WorkflowSession>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    session.selected_job = event.payload.job_id.clone();
    session.dirty = true;
}

fn on_run(
    event: On<UiEvent<WorkflowRunRequest>>,
    wake: Option<Res<JobWake>>,
    mut sessions: Query<&mut WorkflowSession>,
) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(flag) = session.cancel_flag.take() {
        flag.store(true, Ordering::Release);
    }
    session.rx = None;
    session.active_run_workflow = None;
    let workflow_id = event.payload.workflow_id.clone();
    let job_id = event.payload.job_id.clone();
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
            StageExecutor::spawn(
                session.root.clone(),
                specs,
                cancel,
                tx,
                wake.as_deref().map(|wake: &JobWake| wake.0.clone()),
            );
        }
        Err(err) => {
            session.jobs.clear();
            session.status_error = Some(err);
            session.active_run_status = WorkflowStatus::Failed;
        }
    }
    session.dirty = true;
}

fn on_cancel(event: On<UiEvent<WorkflowCancelRequest>>, mut sessions: Query<&mut WorkflowSession>) {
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
        {
            let canonical = session
                .workflows
                .iter()
                .find(|w| w.id.eq_ignore_ascii_case(id))
                .map(|w| w.id.clone())
                .unwrap_or_else(|| id.to_owned());
            if session.selected_workflow.as_deref() == Some(canonical.as_str()) {
                continue;
            }
            session.selected_workflow = Some(canonical);
            session.selected_job = None;
            if session.active_run_workflow.is_some()
                && session.active_run_workflow == session.selected_workflow
            {
                session.jobs = session.active_run_jobs.clone();
                session.logs = session.active_run_logs.clone();
                session.active_run_status = session.active_run_live_status;
                session.status_error = None;
            } else {
                session.logs.clear();
                session.active_run_status = WorkflowStatus::Idle;
                session.status_error = None;
                if let Some(id) = session.selected_workflow.as_deref() {
                    match WorkflowPlanner(&session.root).build_dag(id, None) {
                        Ok((views, _)) => session.jobs = views,
                        Err(err) => {
                            session.jobs.clear();
                            session.status_error = Some(err);
                        }
                    }
                } else {
                    session.jobs.clear();
                }
            }
            session.dirty = true;
        }
    }
}

fn drain_runs(mut sessions: Query<&mut WorkflowSession>) {
    for mut session in &mut sessions {
        let (mut drained, mut disconnected) = (Vec::new(), false);
        if let Some(rx) = &session.rx
            && let Ok(guard) = rx.lock()
        {
            loop {
                match guard.try_recv() {
                    Ok(signal) => drained.push(signal),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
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
        let (mut finished, mut changed) = (false, false);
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
                        step.duration_ms = dur.or(step.duration_ms);
                    }
                    if applies_to_selected
                        && let Some(job) = session.jobs.iter_mut().find(|j| j.id == job_id)
                        && let Some(step) = job.steps.get_mut(idx)
                    {
                        step.status = status;
                        step.duration_ms = dur.or(step.duration_ms);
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
        let session = &mut *session;
        for logs in [&mut session.active_run_logs, &mut session.logs] {
            if logs.len() > MAX_LOG_LINES {
                let excess = logs.len() - MAX_LOG_LINES;
                logs.drain(..excess);
            }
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
        app.add_plugins((vmux_ecs::UiIpcPlugin, SessionPlugin));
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

        app.world_mut().trigger(UiEvent {
            page: entity,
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
        app.add_plugins((vmux_ecs::UiIpcPlugin, SessionPlugin));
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
        app.world_mut().trigger(UiEvent {
            page: entity,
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

    #[test]
    fn refresh_fallback_onto_active_run_restores_live_state_and_clears_error() {
        let dir = tempfile::tempdir().unwrap();
        write_two_workflows(dir.path());

        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, SessionPlugin));
        let entity = app
            .world_mut()
            .spawn((
                PageMetadata {
                    url: "vmux://workflows/alpha".to_string(),
                    ..Default::default()
                },
                WorkflowSession {
                    root: dir.path().to_path_buf(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();

        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<WorkflowSession>(entity).unwrap();
            let mut live_jobs = session.jobs.clone();
            live_jobs[0].status = WorkflowStatus::Running;
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_jobs = live_jobs.clone();
            session.active_run_logs = vec!["[build] running".to_string()];
            session.active_run_live_status = WorkflowStatus::Running;
            session.jobs = live_jobs;
            session.logs = vec!["[build] running".to_string()];
            session.active_run_status = WorkflowStatus::Running;
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().get_mut::<PageMetadata>(entity).unwrap().url =
            "vmux://workflows/missing".to_string();
        app.update();
        assert!(
            app.world()
                .get::<WorkflowSession>(entity)
                .unwrap()
                .status_error
                .is_some()
        );

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: WorkflowRefreshRequest { root: None },
        });
        app.update();

        let _keep_tx = tx;
        let session = app.world().get::<WorkflowSession>(entity).unwrap();
        assert_eq!(session.selected_workflow.as_deref(), Some("alpha"));
        assert_eq!(session.active_run_status, WorkflowStatus::Running);
        assert_eq!(session.jobs[0].status, WorkflowStatus::Running);
        assert_eq!(session.logs, vec!["[build] running".to_string()]);
        assert!(session.status_error.is_none());
    }
}
