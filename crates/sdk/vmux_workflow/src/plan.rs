use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

use crate::platform::{YamlFiles, YamlSource};
use crate::{JobNodeView, JobSpec, RunStatus, StepNodeView, StepSpec, SummaryRow, WorkflowError};

struct ParsedStep {
    name: String,
    run: Option<String>,
    env: Vec<(String, String)>,
    workdir: Option<PathBuf>,
    continue_on_error: bool,
}

struct ParsedJob {
    id: String,
    label: String,
    needs: Vec<String>,
    env: Vec<(String, String)>,
    workdir: Option<PathBuf>,
    steps: Vec<ParsedStep>,
}

pub struct DiscoveredWorkflows(pub Vec<SummaryRow>);

impl From<&Path> for DiscoveredWorkflows {
    fn from(root: &Path) -> Self {
        let mut rows = Vec::new();
        for (id, path) in YamlFiles::from(root).0 {
            let Ok(source) = YamlSource::try_from(path.as_path()).map(|value| value.0) else {
                continue;
            };
            let Ok(parsed) = ParsedDocument::try_from((source.as_str(), id.as_str())) else {
                continue;
            };
            let step_count: usize = parsed
                .jobs
                .iter()
                .map(|j| j.steps.iter().filter(|s| s.run.is_some()).count())
                .sum();
            let relative_path = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            rows.push(SummaryRow {
                id,
                name: parsed.name,
                relative_path,
                job_count: parsed.jobs.len() as u32,
                step_count: step_count as u32,
            });
        }
        Self(rows)
    }
}

pub struct PlannedDag {
    pub jobs: Vec<JobNodeView>,
    pub specs: Vec<JobSpec>,
}

impl TryFrom<(&Path, &str, Option<&str>)> for PlannedDag {
    type Error = WorkflowError;

    fn try_from(
        (root, workflow_id, job_filter): (&Path, &str, Option<&str>),
    ) -> Result<Self, WorkflowError> {
        let entries = YamlFiles::from(root).0;
        let Some((_, path)) = entries
            .into_iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(workflow_id))
        else {
            return Err(WorkflowError::NotFound(workflow_id.to_owned()));
        };
        let source = YamlSource::try_from(path.as_path())?.0;
        let parsed = ParsedDocument::try_from((source.as_str(), workflow_id))?;
        let ordered = OrderedDag::try_from((parsed.jobs.as_slice(), job_filter))?.0;
        let mut views = Vec::with_capacity(ordered.len());
        let mut specs = Vec::with_capacity(ordered.len());
        for (job, stage) in ordered {
            let mut step_views = Vec::new();
            let mut step_specs = Vec::new();
            for step in &job.steps {
                let Some(script) = &step.run else {
                    continue;
                };
                let merged = MergedEnv::from((job.env.as_slice(), step.env.as_slice())).0;
                step_views.push(StepNodeView {
                    name: step.name.clone(),
                    status: RunStatus::Pending,
                    duration_ms: None,
                });
                step_specs.push(StepSpec {
                    name: step.name.clone(),
                    script: script.clone(),
                    workdir: step.workdir.clone().or_else(|| job.workdir.clone()),
                    env: merged,
                    continue_on_error: step.continue_on_error,
                });
            }
            views.push(JobNodeView {
                id: job.id.clone(),
                name: job.label.clone(),
                needs: job.needs.clone(),
                stage,
                status: RunStatus::Pending,
                steps: step_views,
            });
            specs.push(JobSpec {
                id: job.id.clone(),
                needs: job.needs.clone(),
                stage,
                steps: step_specs,
            });
        }
        Ok(Self { jobs: views, specs })
    }
}

struct MergedEnv(Vec<(String, String)>);

impl From<(&[(String, String)], &[(String, String)])> for MergedEnv {
    fn from((base, overrides): (&[(String, String)], &[(String, String)])) -> Self {
        let mut target = base.to_vec();
        for (k, v) in overrides {
            if let Some(slot) = target.iter_mut().find(|(ek, _)| ek == k) {
                slot.1 = v.clone();
            } else {
                target.push((k.clone(), v.clone()));
            }
        }
        Self(target)
    }
}

struct ParsedDocument {
    name: String,
    jobs: Vec<ParsedJob>,
}

impl TryFrom<(&str, &str)> for ParsedDocument {
    type Error = WorkflowError;

    fn try_from((source, fallback_name): (&str, &str)) -> Result<Self, WorkflowError> {
        let docs = YamlLoader::load_from_str(source)
            .map_err(|e| WorkflowError::InvalidYaml(e.to_string()))?;
        let Some(doc) = docs.first() else {
            return Err(WorkflowError::EmptyDocument);
        };
        let wf_name = doc["name"].as_str().unwrap_or(fallback_name).to_owned();
        let top_env = ParsedEnv::from(&doc["env"]).0;
        let top_workdir = doc["defaults"]["run"]["working-directory"]
            .as_str()
            .map(PathBuf::from);
        let Some(jobs_hash) = doc["jobs"].as_hash() else {
            return Err(WorkflowError::MissingJobs(wf_name));
        };
        let mut jobs = Vec::with_capacity(jobs_hash.len());
        for (key, job_yaml) in jobs_hash {
            let Some(id) = key.as_str() else {
                continue;
            };
            let label = job_yaml["name"].as_str().unwrap_or(id).to_owned();
            let needs = ParsedNeeds::from(&job_yaml["needs"]).0;
            let job_env = ParsedEnv::from(&job_yaml["env"]).0;
            let env = MergedEnv::from((top_env.as_slice(), job_env.as_slice())).0;
            let workdir = job_yaml["defaults"]["run"]["working-directory"]
                .as_str()
                .map(PathBuf::from)
                .or_else(|| top_workdir.clone());
            let steps = ParsedSteps::from(&job_yaml["steps"]).0;
            jobs.push(ParsedJob {
                id: id.to_owned(),
                label,
                needs,
                env,
                workdir,
                steps,
            });
        }
        Ok(Self {
            name: wf_name,
            jobs,
        })
    }
}

struct ParsedSteps(Vec<ParsedStep>);

impl From<&Yaml> for ParsedSteps {
    fn from(yaml: &Yaml) -> Self {
        let Some(list) = yaml.as_vec() else {
            return Self(Vec::new());
        };
        let mut out = Vec::with_capacity(list.len());
        for (idx, item) in list.iter().enumerate() {
            let run = item["run"].as_str().map(str::to_owned);
            let default_name = run
                .as_deref()
                .and_then(|r| r.lines().find(|l| !l.trim().is_empty()))
                .map(|l| l.trim().to_owned())
                .unwrap_or_else(|| format!("Step {}", idx + 1));
            let name = item["name"]
                .as_str()
                .or_else(|| item["id"].as_str())
                .map(str::to_owned)
                .unwrap_or(default_name);
            out.push(ParsedStep {
                name,
                run,
                env: ParsedEnv::from(&item["env"]).0,
                workdir: item["working-directory"].as_str().map(PathBuf::from),
                continue_on_error: item["continue-on-error"].as_bool().unwrap_or(false),
            });
        }
        Self(out)
    }
}

struct ParsedNeeds(Vec<String>);

impl From<&Yaml> for ParsedNeeds {
    fn from(yaml: &Yaml) -> Self {
        if let Some(s) = yaml.as_str() {
            return Self(vec![s.to_owned()]);
        }
        if let Some(list) = yaml.as_vec() {
            return Self(
                list.iter()
                    .filter_map(Yaml::as_str)
                    .map(str::to_owned)
                    .collect(),
            );
        }
        Self(Vec::new())
    }
}

struct ParsedEnv(Vec<(String, String)>);

impl From<&Yaml> for ParsedEnv {
    fn from(yaml: &Yaml) -> Self {
        let Some(hash) = yaml.as_hash() else {
            return Self(Vec::new());
        };
        let mut out = Vec::with_capacity(hash.len());
        for (k, v) in hash {
            let Some(key) = k.as_str() else {
                continue;
            };
            let val = match v {
                Yaml::String(s) => s.clone(),
                Yaml::Integer(i) => i.to_string(),
                Yaml::Real(r) => r.clone(),
                Yaml::Boolean(b) => b.to_string(),
                _ => continue,
            };
            out.push((key.to_owned(), val));
        }
        Self(out)
    }
}

struct OrderedDag<'a>(Vec<(&'a ParsedJob, u32)>);

impl<'a> TryFrom<(&'a [ParsedJob], Option<&str>)> for OrderedDag<'a> {
    type Error = WorkflowError;

    fn try_from(
        (jobs, job_filter): (&'a [ParsedJob], Option<&str>),
    ) -> Result<Self, WorkflowError> {
        let by_id: HashMap<&str, usize> = jobs
            .iter()
            .enumerate()
            .map(|(i, j)| (j.id.as_str(), i))
            .collect();
        for job in jobs {
            for dep in &job.needs {
                if !by_id.contains_key(dep.as_str()) {
                    return Err(WorkflowError::UnknownDependency {
                        job: job.id.clone(),
                        dependency: dep.clone(),
                    });
                }
            }
        }
        let selected = SelectedIndices::try_from((jobs, &by_id, job_filter))?.0;
        let mut indegree: HashMap<usize, usize> = HashMap::new();
        let mut dependents: HashMap<usize, Vec<usize>> = HashMap::new();
        for &idx in &selected {
            let mut deg = 0usize;
            for dep in &jobs[idx].needs {
                let dep_idx = by_id[dep.as_str()];
                if selected.contains(&dep_idx) {
                    deg += 1;
                    dependents.entry(dep_idx).or_default().push(idx);
                }
            }
            indegree.insert(idx, deg);
        }
        let mut queue: VecDeque<usize> = selected
            .iter()
            .copied()
            .filter(|i| indegree[i] == 0)
            .collect();
        let mut stages: HashMap<usize, u32> = HashMap::new();
        let mut ordered = Vec::with_capacity(selected.len());
        while let Some(idx) = queue.pop_front() {
            let stage = jobs[idx]
                .needs
                .iter()
                .filter_map(|dep| stages.get(&by_id[dep.as_str()]).map(|s| s + 1))
                .max()
                .unwrap_or(0);
            stages.insert(idx, stage);
            ordered.push((&jobs[idx], stage));
            if let Some(children) = dependents.get(&idx) {
                for &child in children {
                    if let Some(deg) = indegree.get_mut(&child) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(child);
                        }
                    }
                }
            }
        }
        if ordered.len() != selected.len() {
            return Err(WorkflowError::Cycle);
        }
        Ok(Self(ordered))
    }
}

struct SelectedIndices(BTreeSet<usize>);

impl TryFrom<(&[ParsedJob], &HashMap<&str, usize>, Option<&str>)> for SelectedIndices {
    type Error = WorkflowError;

    fn try_from(
        (jobs, by_id, job_filter): (&[ParsedJob], &HashMap<&str, usize>, Option<&str>),
    ) -> Result<Self, WorkflowError> {
        let Some(target) = job_filter else {
            return Ok(Self((0..jobs.len()).collect()));
        };
        let Some(&start) = by_id.get(target) else {
            return Err(WorkflowError::JobNotFound(target.to_owned()));
        };
        let mut set = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(idx) = stack.pop() {
            if set.insert(idx) {
                for dep in &jobs[idx].needs {
                    stack.push(by_id[dep.as_str()]);
                }
            }
        }
        Ok(Self(set))
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn dag_assigns_parallel_stages_and_detects_cycles() {
        let dir = TestTempDir::new("vmux-wf-plan").unwrap();
        dir.write_file(
            ".vmux/workflows/ci.yml",
            r#"
name: CI
jobs:
  lint:
    steps: [{ name: Fmt, run: echo fmt }]
  test:
    steps: [{ name: Test, run: echo test }]
  deploy:
    needs: [lint, test]
    steps: [{ name: Deploy, run: echo deploy }]
"#,
        )
        .unwrap();
        let dag = PlannedDag::try_from((dir.path(), "ci", None)).unwrap();
        assert_eq!(dag.jobs.len(), 3);
        let stage_of = |id: &str| dag.jobs.iter().find(|j| j.id == id).unwrap().stage;
        assert_eq!(stage_of("lint"), 0);
        assert_eq!(stage_of("test"), 0);
        assert_eq!(stage_of("deploy"), 1);

        dir.write_file(
            ".vmux/workflows/cycle.yml",
            r#"
name: Cycle
jobs:
  a:
    needs: b
    steps: [{ run: echo a }]
  b:
    needs: a
    steps: [{ run: echo b }]
"#,
        )
        .unwrap();
        assert_eq!(
            PlannedDag::try_from((dir.path(), "cycle", None)).err(),
            Some(WorkflowError::Cycle)
        );
    }
}
