use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{CreatedAt, Cwd, Operation, OperationState};
use vmux_job::Job;
use vmux_path::BoundedFile;

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;
use crate::fs_jobs::{ReadDir, ReadMetadata};
use crate::host_steps::{NativeReady, NativeRunner};
use crate::platform::{DxPlatform, Host};
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::routing::Planned;
use crate::storage::Storage;
use crate::tui::progress_feed::ProgressFeed;
use crate::workflow_plan::{WorkflowCatalog, WorkflowDagLoader};
use crate::{
    Accepted, Attempt, ExecuteStep, ExecutionSet, Incoming, Parallel, Predecessor, Predecessors,
    Settings, Step, Tail,
};

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

pub(crate) struct WorkflowPlugin;

impl bevy_app::Plugin for WorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (handle_list, prepare_run)
                .chain()
                .in_set(ExecuteStep::Prepare),
        )
        .add_systems(Update, execute_step.in_set(ExecutionSet::RunNative));
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkflowStep {
    pub script: String,
    pub workdir: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub continue_on_error: bool,
}

fn handle_list(requests: Incoming, mut commands: Commands) {
    for (entity, invocation, _, _) in &requests {
        if !vmux_ecs::cli::CliInvocationOps(invocation).is("dx.workflow.list") {
            continue;
        }
        let root = match WorkflowRoot::try_from(invocation) {
            Ok(WorkflowRoot(path)) => path,
            Err(error) => {
                commands.entity(entity).insert(CliResult(Err(error)));
                continue;
            }
        };
        let items = WorkflowCatalog(&root).discover();
        if items.is_empty() {
            println!(
                "No workflows found in {}/.vmux/workflows or {}/.github/workflows",
                root.display(),
                root.display()
            );
        } else {
            for (id, name, path, jobs, steps) in items {
                let rel = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                println!("{id:<18} {name:<24} {jobs} jobs, {steps} steps  ({rel})");
            }
        }
        commands.entity(entity).insert(CliResult::default());
    }
}

fn prepare_run(requests: Incoming, mut commands: Commands) {
    for (entity, invocation, _, _) in &requests {
        if !vmux_ecs::cli::CliInvocationOps(invocation).is("dx.workflow.run") {
            continue;
        }
        let root = match WorkflowRoot::try_from(invocation) {
            Ok(WorkflowRoot(path)) => path,
            Err(error) => {
                commands.entity(entity).insert(CliResult(Err(error)));
                continue;
            }
        };
        let Some(selector) = vmux_ecs::cli::CliInvocationOps(invocation).value("name") else {
            commands
                .entity(entity)
                .insert(CliResult(Err("Missing workflow name".into())));
            continue;
        };
        let (wf_name, jobs) = match WorkflowDagLoader(&root).load(
            selector,
            vmux_ecs::cli::CliInvocationOps(invocation).value("job"),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        let environment = Environment::current();
        let storage = match Policy::configured(&environment) {
            Ok(policy) => Storage::new(policy),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
        };
        let checkout = Checkout {
            root: root.clone(),
            target: root.join("target"),
            build_target: Some(env!("VMUX_DX_HOST_TARGET").into()),
        };
        let mut job_tails: HashMap<String, Entity> = HashMap::new();
        let mut last_entity = None;
        for (job_id, needs, steps) in jobs {
            let dep_entities: Vec<Entity> = needs
                .iter()
                .filter_map(|dep| job_tails.get(dep).copied())
                .collect();
            let mut prev_in_job = None;
            for (label, work) in steps {
                let mut step = commands.spawn((
                    Step,
                    Parallel,
                    Name::new(label),
                    work,
                    OperationState::Pending,
                    CreatedAt::now(),
                    ChildOf(entity),
                    Attempt(1),
                ));
                if let Some(prev) = prev_in_job {
                    step.insert(Predecessor(prev));
                } else if !dep_entities.is_empty() {
                    step.insert(Predecessors(dep_entities.clone()));
                }
                let id = step.id();
                prev_in_job = Some(id);
                last_entity = Some(id);
            }
            if let Some(tail) = prev_in_job {
                job_tails.insert(job_id, tail);
            }
        }
        commands.entity(entity).insert((
            Accepted,
            Planned,
            Tail(last_entity),
            Operation::bundle("dx.workflow.run").unwrap().running(),
            Name::new(wf_name),
            CreatedAt::now(),
            Cwd(root),
            checkout,
            storage,
            Settings(environment),
        ));
    }
}

fn execute_step(steps: NativeReady<WorkflowStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let script = step.script.clone();
        let workdir = step.workdir.clone();
        let env_pairs = step.env.clone();
        let continue_on_error = step.continue_on_error;
        let _ = runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Run workflow step",
            move |checkout, env, _, _, _| {
                WorkflowFiles::new(checkout.root.clone()).run_shell(
                    &env,
                    &script,
                    workdir.as_deref(),
                    &env_pairs,
                    continue_on_error,
                )
            },
        );
    }
}

pub(crate) struct WorkflowFiles {
    root: PathBuf,
}

impl WorkflowFiles {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn list_yaml_files(&self) -> Vec<(String, PathBuf)> {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [
            self.root.join(".vmux/workflows"),
            self.root.join(".github/workflows"),
        ] {
            let Ok(entries) = ReadDir(dir).run() else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries
                .into_iter()
                .flatten()
                .map(|entry| entry.path())
                .collect();
            paths.sort();
            for path in paths {
                let Ok(meta) = ReadMetadata(path.clone()).run() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                let is_yaml = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml")
                });
                if !is_yaml {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                by_id.entry(stem.to_owned()).or_insert(path);
            }
        }
        by_id.into_iter().collect()
    }

    pub(crate) fn resolve_direct(&self, selector: &str) -> Option<PathBuf> {
        let direct = Path::new(selector);
        if ReadMetadata(direct.to_path_buf())
            .run()
            .is_ok_and(|meta| meta.is_file())
        {
            return Some(direct.to_path_buf());
        }
        let relative = self.root.join(selector);
        if ReadMetadata(relative.clone())
            .run()
            .is_ok_and(|meta| meta.is_file())
        {
            return Some(relative);
        }
        None
    }

    pub(crate) fn read_yaml(&self, path: &Path) -> Result<String> {
        let metadata = ReadMetadata(path.to_path_buf()).run()?;
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()).into());
        }
        Ok(BoundedFile::read_regular_to_string(
            path,
            MAX_WORKFLOW_BYTES,
        )?)
    }

    pub(crate) fn run_shell(
        &self,
        env: &Environment,
        script: &str,
        workdir: Option<&Path>,
        step_env: &[(String, String)],
        continue_on_error: bool,
    ) -> Result<()> {
        let cwd = match workdir {
            Some(rel) if rel.is_absolute() => rel.to_path_buf(),
            Some(rel) => self.root.join(rel),
            None => self.root.clone(),
        };
        let mut command = env.command("sh", &cwd);
        command.args(["-e", "-c", script]);
        for (key, value) in step_env {
            command.env(key, value);
        }
        match Execution::new(command).run() {
            Ok(()) => Ok(()),
            Err(error)
                if continue_on_error
                    && Host::signal_pending().is_none()
                    && !vmux_job::blocking::BlockingCancellation::canceled() =>
            {
                ProgressFeed::global()
                    .push_recent_log(&format!("! step failed (continue-on-error): {error}"));
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

struct WorkflowRoot(PathBuf);

impl TryFrom<&CliInvocation> for WorkflowRoot {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> std::result::Result<Self, Self::Error> {
        match vmux_ecs::cli::CliInvocationOps(invocation).value_os("root") {
            Some(path) => Ok(Self(PathBuf::from(path))),
            None => std::env::current_dir()
                .map(Self)
                .map_err(|error| error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::workflow_plan::{WorkflowCatalog, WorkflowDagLoader};

    #[test]
    fn workflow_yaml_orders_jobs_topologically_and_filters_transitive_needs() {
        let yaml = r#"
name: CI
env:
  SHARED: "1"
jobs:
  deploy:
    needs: [test, lint]
    steps:
      - name: Deploy
        run: echo deploy
  lint:
    steps:
      - name: Format check
        run: cargo fmt --check
  test:
    needs: lint
    env:
      SHARED: "2"
    steps:
      - uses: actions/checkout@v5
      - name: Unit tests
        run: cargo test
        continue-on-error: true
"#;
        let dir = tempfile::tempdir().unwrap();
        let wf_dir = dir.path().join(".vmux/workflows");
        fs::create_dir_all(&wf_dir).unwrap();
        fs::write(wf_dir.join("ci.yml"), yaml).unwrap();

        let (name, all) = WorkflowDagLoader(dir.path()).load_plan("ci", None).unwrap();
        assert_eq!(name, "CI");
        let labels: Vec<&str> = all.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["lint: Format check", "test: Unit tests", "deploy: Deploy"]
        );
        assert!(all[1].1.continue_on_error);
        assert_eq!(all[1].1.env, vec![("SHARED".into(), "2".into())]);

        let (_, filtered) = WorkflowDagLoader(dir.path())
            .load_plan("ci", Some("test"))
            .unwrap();
        let filtered_labels: Vec<&str> = filtered.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            filtered_labels,
            vec!["lint: Format check", "test: Unit tests"]
        );
    }

    #[test]
    fn workflow_yaml_rejects_cycles_and_prefers_vmux_workflows_over_github() {
        let cyclic = r#"
name: Cyclic
jobs:
  a:
    needs: b
    steps: [{ run: echo a }]
  b:
    needs: a
    steps: [{ run: echo b }]
"#;
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".vmux/workflows")).unwrap();
        fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
        fs::write(dir.path().join(".vmux/workflows/cycle.yml"), cyclic).unwrap();
        assert!(
            WorkflowDagLoader(dir.path())
                .load_plan("cycle", None)
                .unwrap_err()
                .to_string()
                .contains("cycle")
        );

        fs::write(
            dir.path().join(".vmux/workflows/check.yml"),
            "name: Local Check\njobs:\n  ok:\n    steps: [{ run: echo local }]\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".github/workflows/check.yml"),
            "name: GitHub Check\njobs:\n  ok:\n    steps: [{ run: echo gh }]\n",
        )
        .unwrap();
        let summaries = WorkflowCatalog(dir.path()).discover();
        let check = summaries
            .iter()
            .find(|(id, _, _, _, _)| id == "check")
            .unwrap();
        assert_eq!(check.1, "Local Check");
    }
}
