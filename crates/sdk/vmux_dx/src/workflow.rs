use std::collections::{BTreeMap, HashMap};
use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::result;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliInvocation, CliOutcome};
use vmux_ecs::{CreatedAt, Cwd, OperationBundle, OperationState};
use vmux_path::BoundedRegular;

use crate::Result;
use crate::environment::{CommandSpec, Environment};
use crate::execution::Execution;
use crate::fs_jobs::{ReadDir, ReadMetadata};
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::routing::Planned;
use crate::storage::Storage;
use crate::tui::progress_feed::AnsiText;
use crate::workflow_plan::{DiscoveredWorkflows, LoadedWorkflowDag};
use crate::{
    Accepted, Attempt, ExecuteStep, ExecutionSet, IncomingFilter, IncomingRow, Parallel,
    Predecessor, Predecessors, Settings, Step, Tail,
};
use std::process::Command;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

pub(crate) struct WorkflowPlugin;

impl bevy_app::Plugin for WorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (list, prepare_run).chain().in_set(ExecuteStep::Prepare),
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

fn list(requests: Query<IncomingRow, IncomingFilter>, mut commands: Commands) {
    for row in &requests {
        let (entity, invocation) = (row.entity, row.invocation);
        if !(invocation.command == "dx.workflow.list") {
            continue;
        }
        let root = match WorkflowRoot::try_from(invocation) {
            Ok(WorkflowRoot(path)) => path,
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(error)));
                continue;
            }
        };
        let items = DiscoveredWorkflows::from(root.as_path()).0;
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
        commands.entity(entity).insert(CliOutcome::default());
    }
}

fn prepare_run(requests: Query<IncomingRow, IncomingFilter>, mut commands: Commands) {
    for row in &requests {
        let (entity, invocation) = (row.entity, row.invocation);
        if !(invocation.command == "dx.workflow.run") {
            continue;
        }
        let root = match WorkflowRoot::try_from(invocation) {
            Ok(WorkflowRoot(path)) => path,
            Err(error) => {
                commands.entity(entity).insert(CliOutcome(Err(error)));
                continue;
            }
        };
        let Some(selector) = CliArgValue::from((invocation, "name")).0 else {
            commands
                .entity(entity)
                .insert(CliOutcome(Err("Missing workflow name".into())));
            continue;
        };
        let LoadedWorkflowDag(dag_root, wf_name, jobs) = match LoadedWorkflowDag::try_from((
            root.as_path(),
            selector,
            CliArgValue::from((invocation, "job")).0,
        )) {
            Ok(plan) => plan,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let environment = Environment::default();
        let storage = match Policy::try_from(&environment) {
            Ok(policy) => Storage::from(policy),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
        };
        let checkout = Checkout {
            root: dag_root.to_path_buf(),
            target: dag_root.join("target"),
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
                    CreatedAt(vmux_ecs::UnixMillis::now().0),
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
            OperationBundle::named("dx.workflow.run").running(),
            Name::new(wf_name),
            CreatedAt(vmux_ecs::UnixMillis::now().0),
            Cwd(root),
            checkout,
            storage,
            Settings(environment),
        ));
    }
}

fn execute_step(
    steps: Query<(&WorkflowStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let script = step.script.clone();
        let workdir = step.workdir.clone();
        let env_pairs = step.env.clone();
        let continue_on_error = step.continue_on_error;
        let _ = runner.spawn(
            &target,
            "Run workflow step",
            move |checkout, env, _, _, _| {
                let cwd = match workdir.as_deref() {
                    Some(rel) if rel.is_absolute() => rel.to_path_buf(),
                    Some(rel) => checkout.root.join(rel),
                    None => checkout.root.clone(),
                };
                let mut command = Command::from(CommandSpec(&env, "sh", &cwd));
                command.args(["-e", "-c", &script]);
                for (key, value) in &env_pairs {
                    command.env(key, value);
                }
                match <()>::try_from(Execution::from(command)) {
                    Ok(()) => Ok(()),
                    Err(error)
                        if continue_on_error
                            && crate::platform::SignalPending::from(()).0.is_none() =>
                    {
                        let () =
                            AnsiText(&format!("! step failed (continue-on-error): {error}")).into();
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            },
        );
    }
}

pub(crate) struct WorkflowYamlFiles(pub(crate) Vec<(String, PathBuf)>);

impl From<&Path> for WorkflowYamlFiles {
    fn from(root: &Path) -> Self {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [root.join(".vmux/workflows"), root.join(".github/workflows")] {
            let Ok(ReadDir(entries)) = ReadDir::try_from(dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries
                .into_iter()
                .flatten()
                .map(|entry| entry.path())
                .collect();
            paths.sort();
            for path in paths {
                let Ok(ReadMetadata(meta)) = ReadMetadata::try_from(path.clone()) else {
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
        Self(by_id.into_iter().collect())
    }
}

pub(crate) struct DirectWorkflowPath(pub(crate) Option<PathBuf>);

impl From<(&Path, &str)> for DirectWorkflowPath {
    fn from((root, selector): (&Path, &str)) -> Self {
        let direct = Path::new(selector);
        if ReadMetadata::try_from(direct.to_path_buf()).is_ok_and(|meta| meta.0.is_file()) {
            return Self(Some(direct.to_path_buf()));
        }
        let relative = root.join(selector);
        if ReadMetadata::try_from(relative.clone()).is_ok_and(|meta| meta.0.is_file()) {
            return Self(Some(relative));
        }
        Self(None)
    }
}

pub(crate) struct WorkflowYamlText(pub(crate) String);

impl TryFrom<&Path> for WorkflowYamlText {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(path: &Path) -> Result<Self> {
        let metadata = ReadMetadata::try_from(path.to_path_buf())?.0;
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()).into());
        }
        Ok(Self(String::try_from(BoundedRegular(
            path,
            MAX_WORKFLOW_BYTES,
        ))?))
    }
}

struct WorkflowRoot(PathBuf);

impl TryFrom<&CliInvocation> for WorkflowRoot {
    type Error = String;

    fn try_from(invocation: &CliInvocation) -> result::Result<Self, Self::Error> {
        match CliArgOsValue::from((invocation, "root")).0 {
            Some(path) => Ok(Self(PathBuf::from(path))),
            None => env::current_dir()
                .map(Self)
                .map_err(|error| error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::workflow_plan::{DiscoveredWorkflows, LoadedWorkflowDag};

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

        let LoadedWorkflowDag(_, name, all_jobs) =
            LoadedWorkflowDag::try_from((dir.path(), "ci", None)).unwrap();
        let all: Vec<_> = all_jobs
            .into_iter()
            .flat_map(|(_, _, steps)| steps)
            .collect();
        assert_eq!(name, "CI");
        let labels: Vec<&str> = all.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["lint: Format check", "test: Unit tests", "deploy: Deploy"]
        );
        assert!(all[1].1.continue_on_error);
        assert_eq!(all[1].1.env, vec![("SHARED".into(), "2".into())]);

        let LoadedWorkflowDag(_, _, filtered_jobs) =
            LoadedWorkflowDag::try_from((dir.path(), "ci", Some("test"))).unwrap();
        let filtered: Vec<_> = filtered_jobs
            .into_iter()
            .flat_map(|(_, _, steps)| steps)
            .collect();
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
            LoadedWorkflowDag::try_from((dir.path(), "cycle", None))
                .err()
                .unwrap()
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
        let summaries = DiscoveredWorkflows::from(dir.path()).0;
        let check = summaries
            .iter()
            .find(|(id, _, _, _, _)| id == "check")
            .unwrap();
        assert_eq!(check.1, "Local Check");
    }
}
