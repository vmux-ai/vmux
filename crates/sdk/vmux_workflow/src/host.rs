use std::env;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bevy_app::prelude::{App, Last, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Commands, Component, Entity, EntityEvent, IntoScheduleConfigs, MessageWriter, On,
    Populated, Query, Remove, Res, Single, With,
};
use vmux_ecs::{
    FeatureHydrationPlugin, JobWake, PageHydration, PageHydrationCompleted, PageHydrationSet,
    PageHydrationState,
};

use crate::plan::{DiscoveredWorkflows, PlannedDag};
use crate::runner::{RunSignal, StageDispatch, StageRun};
use crate::{JobNodeView, RunStatus, SummaryRow};

const MAX_LOG_LINES: usize = 500;

pub struct WorkflowPlugin;

impl Plugin for WorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeatureHydrationPlugin::<WorkflowPlugin>::default())
            .add_observer(on_add)
            .add_observer(on_remove)
            .add_observer(on_refresh)
            .add_observer(on_select)
            .add_observer(on_select_job)
            .add_observer(on_run)
            .add_observer(on_cancel)
            .add_systems(Update, hydrate_sessions.in_set(PageHydrationSet::Hydrate))
            .add_systems(Update, drain_runs)
            .add_systems(Last, sync_snapshot);
    }
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RefreshRequest {
    #[event_target]
    pub entity: Entity,
    pub root: Option<String>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct SelectRequest {
    #[event_target]
    pub entity: Entity,
    pub workflow_id: String,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct SelectJobRequest {
    #[event_target]
    pub entity: Entity,
    pub job_id: Option<String>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct RunRequest {
    #[event_target]
    pub entity: Entity,
    pub workflow_id: String,
    pub job_id: Option<String>,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct CancelRequest {
    #[event_target]
    pub entity: Entity,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub root_path: String,
    pub workflows: Vec<SummaryRow>,
    pub selected_workflow: Option<String>,
    pub selected_job: Option<String>,
    pub jobs: Vec<JobNodeView>,
    pub active_run_status: RunStatus,
    pub logs: Vec<String>,
    pub status_error: Option<String>,
}

#[derive(Component)]
#[require(Snapshot)]
pub struct Session {
    pub root: PathBuf,
    workflows: Vec<SummaryRow>,
    selected_workflow: Option<String>,
    selected_job: Option<String>,
    active_run_workflow: Option<String>,
    active_run_jobs: Vec<JobNodeView>,
    active_run_logs: Vec<String>,
    active_run_live_status: RunStatus,
    jobs: Vec<JobNodeView>,
    active_run_status: RunStatus,
    logs: Vec<String>,
    status_error: Option<String>,
    cancel_flag: Option<Arc<AtomicBool>>,
    rx: Option<Mutex<mpsc::Receiver<RunSignal>>>,
    dirty: bool,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            root: env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            workflows: Vec::new(),
            selected_workflow: None,
            selected_job: None,
            active_run_workflow: None,
            active_run_jobs: Vec::new(),
            active_run_logs: Vec::new(),
            active_run_live_status: RunStatus::Idle,
            jobs: Vec::new(),
            active_run_status: RunStatus::Idle,
            logs: Vec::new(),
            status_error: None,
            cancel_flag: None,
            rx: None,
            dirty: true,
        }
    }
}

fn on_add(
    add: On<Add<Session>>,
    mut sessions: Query<(&mut Session, Option<&PageHydrationState>)>,
    mut commands: Commands,
) {
    let entity = add.event_target();
    let Ok((mut session, page_state)) = sessions.get_mut(entity) else {
        return;
    };
    if page_state.is_some_and(|state| *state == PageHydrationState::Dormant) {
        session.dirty = false;
        return;
    }
    commands.trigger(RefreshRequest { entity, root: None });
}

fn hydrate_sessions(
    mut feature: Single<&mut PageHydration<WorkflowPlugin>>,
    sessions: Query<(Entity, &PageHydrationState), With<Session>>,
    mut completed: MessageWriter<PageHydrationCompleted<WorkflowPlugin>>,
    mut commands: Commands,
) {
    let feature_hydrating = feature.state == PageHydrationState::Hydrating;
    let mut hydrated_any = false;
    for (entity, state) in &sessions {
        if *state == PageHydrationState::Active {
            continue;
        }
        if *state == PageHydrationState::Dormant && !feature_hydrating {
            continue;
        }
        commands.trigger(RefreshRequest { entity, root: None });
        if feature.first_page.is_none() {
            feature.first_page = Some(entity);
        }
        hydrated_any = true;
    }
    if feature_hydrating {
        completed.write(PageHydrationCompleted {
            marker: PhantomData,
        });
    } else if hydrated_any && feature.state == PageHydrationState::Dormant {
        feature.state = PageHydrationState::Active;
    }
}

fn on_remove(remove: On<Remove<Session>>, mut sessions: Query<&mut Session>) {
    if let Ok(mut session) = sessions.get_mut(remove.event_target()) {
        if let Some(flag) = session.cancel_flag.take() {
            flag.store(true, Ordering::Release);
        }
        session.rx = None;
        session.active_run_workflow = None;
    }
}

fn on_refresh(
    event: On<RefreshRequest>,
    mut sessions: Query<(&mut Session, Option<&mut PageHydrationState>)>,
    mut hydration: Query<&mut PageHydration<WorkflowPlugin>>,
) {
    let Ok((mut session, page_state)) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(mut state) = page_state {
        *state = PageHydrationState::Active;
    }
    if let Ok(mut feature) = hydration.single_mut() {
        feature.state = PageHydrationState::Active;
        if feature.first_page.is_none() {
            feature.first_page = Some(event.event_target());
        }
    }
    if let Some(root) = event.root.as_deref().filter(|s| !s.trim().is_empty()) {
        let next_root = PathBuf::from(root.trim());
        if session.root != next_root {
            if let Some(flag) = session.cancel_flag.take() {
                flag.store(true, Ordering::Release);
            }
            session.rx = None;
            session.active_run_workflow = None;
            session.logs.clear();
            session.active_run_status = RunStatus::Idle;
            session.root = next_root;
        }
    }
    session.workflows = DiscoveredWorkflows::from(session.root.as_path()).0;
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
            session.active_run_status = RunStatus::Idle;
        }
        session.status_error = None;
        if let Some(id) = session.selected_workflow.as_deref() {
            match PlannedDag::try_from((session.root.as_path(), id, None)) {
                Ok(dag) => session.jobs = dag.jobs,
                Err(err) => {
                    session.jobs.clear();
                    session.status_error = Some(err.to_string());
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

fn on_select(
    event: On<SelectRequest>,
    mut sessions: Query<(&mut Session, Option<&mut PageHydrationState>)>,
    mut hydration: Query<&mut PageHydration<WorkflowPlugin>>,
) {
    let Ok((mut session, page_state)) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(mut state) = page_state
        && *state != PageHydrationState::Active
    {
        session.workflows = DiscoveredWorkflows::from(session.root.as_path()).0;
        *state = PageHydrationState::Active;
    }
    if let Ok(mut feature) = hydration.single_mut() {
        feature.state = PageHydrationState::Active;
        if feature.first_page.is_none() {
            feature.first_page = Some(event.event_target());
        }
    }
    let canonical = session
        .workflows
        .iter()
        .find(|w| w.id.eq_ignore_ascii_case(&event.workflow_id))
        .map(|w| w.id.clone())
        .unwrap_or_else(|| event.workflow_id.clone());
    if session.selected_workflow.as_deref() == Some(canonical.as_str()) {
        return;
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
        session.active_run_status = RunStatus::Idle;
        session.status_error = None;
        if let Some(id) = session.selected_workflow.as_deref() {
            match PlannedDag::try_from((session.root.as_path(), id, None)) {
                Ok(dag) => session.jobs = dag.jobs,
                Err(err) => {
                    session.jobs.clear();
                    session.status_error = Some(err.to_string());
                }
            }
        } else {
            session.jobs.clear();
        }
    }
    session.dirty = true;
}

fn on_select_job(event: On<SelectJobRequest>, mut sessions: Query<&mut Session>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    session.selected_job = event.job_id.clone();
    session.dirty = true;
}

fn on_run(
    event: On<RunRequest>,
    wake: Option<Res<JobWake>>,
    mut sessions: Query<(&mut Session, Option<&mut PageHydrationState>)>,
    mut hydration: Query<&mut PageHydration<WorkflowPlugin>>,
) {
    let Ok((mut session, page_state)) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(mut state) = page_state
        && *state != PageHydrationState::Active
    {
        session.workflows = DiscoveredWorkflows::from(session.root.as_path()).0;
        *state = PageHydrationState::Active;
    }
    if let Ok(mut feature) = hydration.single_mut() {
        feature.state = PageHydrationState::Active;
        if feature.first_page.is_none() {
            feature.first_page = Some(event.event_target());
        }
    }
    if let Some(flag) = session.cancel_flag.take() {
        flag.store(true, Ordering::Release);
    }
    session.rx = None;
    session.active_run_workflow = None;
    let workflow_id = event.workflow_id.clone();
    let job_id = event.job_id.clone();
    session.selected_workflow = Some(workflow_id.clone());
    session.selected_job = job_id.clone();
    session.logs.clear();
    session.status_error = None;
    match PlannedDag::try_from((
        session.root.as_path(),
        workflow_id.as_str(),
        job_id.as_deref(),
    )) {
        Ok(dag) => {
            let (tx, rx) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(false));
            session.active_run_jobs = dag.jobs.clone();
            session.active_run_logs.clear();
            session.active_run_live_status = RunStatus::Running;
            session.jobs = dag.jobs;
            session.active_run_workflow = Some(workflow_id);
            session.active_run_status = RunStatus::Running;
            session.cancel_flag = Some(Arc::clone(&cancel));
            session.rx = Some(Mutex::new(rx));
            let _ = StageDispatch::from(StageRun {
                root: session.root.clone(),
                jobs: dag.specs,
                cancel,
                tx,
                waker: wake.as_deref().map(|wake: &JobWake| wake.0.clone()),
            });
        }
        Err(err) => {
            session.jobs.clear();
            session.status_error = Some(err.to_string());
            session.active_run_status = RunStatus::Failed;
        }
    }
    session.dirty = true;
}

fn on_cancel(event: On<CancelRequest>, mut sessions: Query<&mut Session>) {
    let Ok(mut session) = sessions.get_mut(event.event_target()) else {
        return;
    };
    if let Some(flag) = &session.cancel_flag {
        flag.store(true, Ordering::Release);
        session.dirty = true;
    }
}

fn drain_runs(mut sessions: Populated<&mut Session>) {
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
            session.active_run_live_status = RunStatus::Failed;
            if applies_to_selected {
                session.active_run_status = RunStatus::Failed;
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

fn sync_snapshot(mut sessions: Populated<(&mut Session, &mut Snapshot)>) {
    for (mut session, mut snapshot) in &mut sessions {
        if !session.dirty {
            continue;
        }
        session.dirty = false;
        snapshot.root_path = session.root.display().to_string();
        snapshot.workflows = session.workflows.clone();
        snapshot.selected_workflow = session.selected_workflow.clone();
        snapshot.selected_job = session.selected_job.clone();
        snapshot.jobs = session.jobs.clone();
        snapshot.active_run_status = session.active_run_status;
        snapshot.logs = session.logs.clone();
        snapshot.status_error = session.status_error.clone();
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TempDir;

    use super::*;

    fn write_two_workflows(prefix: &str) -> TempDir {
        let dir = TempDir::new(prefix).unwrap();
        for (file, name) in [("alpha.yml", "Alpha"), ("beta.yml", "Beta")] {
            dir.write_file(
                format!(".vmux/workflows/{file}"),
                format!(
                    "name: {name}\njobs:\n  build:\n    steps: [{{ name: Build, run: echo {name} }}]\n"
                ),
            )
            .unwrap();
        }
        dir
    }

    fn session_app() -> App {
        let mut app = App::new();
        app.add_plugins(WorkflowPlugin);
        app
    }

    #[test]
    fn switching_workflows_mid_run_ignores_old_run_signals() {
        let dir = write_two_workflows("vmux-wf-switch");

        let mut app = session_app();
        let entity = app
            .world_mut()
            .spawn(Session {
                root: dir.path().to_path_buf(),
                ..Default::default()
            })
            .id();
        app.update();

        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<Session>(entity).unwrap();
            session.selected_workflow = Some("alpha".to_string());
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_status = RunStatus::Running;
            session.logs = vec!["[build] alpha old".to_string()];
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().trigger(SelectRequest {
            entity,
            workflow_id: "beta".to_string(),
        });
        tx.send(RunSignal::JobStatus("build".to_string(), RunStatus::Failed))
            .unwrap();
        tx.send(RunSignal::StepStatus(
            "build".to_string(),
            0,
            RunStatus::Failed,
            Some(12),
        ))
        .unwrap();
        tx.send(RunSignal::Log("[build] alpha late".to_string()))
            .unwrap();
        tx.send(RunSignal::Finished(RunStatus::Failed)).unwrap();
        app.update();

        let session = app.world().get::<Session>(entity).unwrap();
        assert_eq!(session.selected_workflow.as_deref(), Some("beta"));
        assert_eq!(session.active_run_status, RunStatus::Idle);
        assert!(session.logs.is_empty());
        assert_eq!(session.jobs[0].id, "build");
        assert_eq!(session.jobs[0].status, RunStatus::Pending);
        assert_eq!(session.jobs[0].steps[0].status, RunStatus::Pending);
        assert!(session.rx.is_none());
        assert!(session.active_run_workflow.is_none());

        let snapshot = app.world().get::<Snapshot>(entity).unwrap();
        assert_eq!(snapshot.selected_workflow.as_deref(), Some("beta"));
        assert_eq!(snapshot.active_run_status, RunStatus::Idle);
    }

    #[test]
    fn root_refresh_cancels_active_run_and_isolates_signals() {
        let first = write_two_workflows("vmux-wf-first");
        let second = write_two_workflows("vmux-wf-second");

        let mut app = session_app();
        let entity = app
            .world_mut()
            .spawn(Session {
                root: first.path().to_path_buf(),
                ..Default::default()
            })
            .id();
        app.update();

        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<Session>(entity).unwrap();
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_status = RunStatus::Running;
            session.cancel_flag = Some(Arc::clone(&cancel));
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().trigger(RefreshRequest {
            entity,
            root: Some(second.path().display().to_string()),
        });
        let _ = tx.send(RunSignal::JobStatus("build".to_string(), RunStatus::Failed));
        app.update();

        let session = app.world().get::<Session>(entity).unwrap();
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(session.root, second.path());
        assert_eq!(session.active_run_status, RunStatus::Idle);
        assert_eq!(session.jobs[0].status, RunStatus::Pending);
    }

    #[test]
    fn refresh_fallback_onto_active_run_restores_live_state_and_clears_error() {
        let dir = write_two_workflows("vmux-wf-fallback");

        let mut app = session_app();
        let entity = app
            .world_mut()
            .spawn(Session {
                root: dir.path().to_path_buf(),
                ..Default::default()
            })
            .id();
        app.update();

        let (tx, rx) = mpsc::channel();
        {
            let mut session = app.world_mut().get_mut::<Session>(entity).unwrap();
            let mut live_jobs = session.jobs.clone();
            live_jobs[0].status = RunStatus::Running;
            session.active_run_workflow = Some("alpha".to_string());
            session.active_run_jobs = live_jobs.clone();
            session.active_run_logs = vec!["[build] running".to_string()];
            session.active_run_live_status = RunStatus::Running;
            session.jobs = live_jobs;
            session.logs = vec!["[build] running".to_string()];
            session.active_run_status = RunStatus::Running;
            session.rx = Some(Mutex::new(rx));
        }

        app.world_mut().trigger(SelectRequest {
            entity,
            workflow_id: "missing".to_string(),
        });
        app.update();
        assert!(
            app.world()
                .get::<Session>(entity)
                .unwrap()
                .status_error
                .is_some()
        );

        app.world_mut()
            .trigger(RefreshRequest { entity, root: None });
        app.update();

        let _keep_tx = tx;
        let session = app.world().get::<Session>(entity).unwrap();
        assert_eq!(session.selected_workflow.as_deref(), Some("alpha"));
        assert_eq!(session.active_run_status, RunStatus::Running);
        assert_eq!(session.jobs[0].status, RunStatus::Running);
        assert_eq!(session.logs, vec!["[build] running".to_string()]);
        assert!(session.status_error.is_none());
    }
}
