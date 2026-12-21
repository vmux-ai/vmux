use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_ecs::{CreatedAt, Cwd, Operation, OperationState};

use crate::driver::workflow::WorkflowIo;
use crate::environment::Environment;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::routing::Planned;
use crate::storage::Storage;
use crate::workflow_plan::{WorkflowCatalog, WorkflowDagLoader};
use crate::{
    Accepted, Attempt, ExecuteStep, ExecutionSet, Incoming, Parallel, Predecessor, Predecessors,
    Settings, Step, Tail,
};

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
                WorkflowIo::new(checkout.root.clone()).run_shell(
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
