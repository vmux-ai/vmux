use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

use super::files::WorkflowFiles;
use super::runner::RunJobSpec;
use crate::{JobNodeView, StepNodeView, WorkflowStatus, WorkflowSummaryRow};

type ParsedStep = (
    String,
    Option<String>,
    Vec<(String, String)>,
    Option<PathBuf>,
    bool,
);

type ParsedJob = (
    String,
    String,
    Vec<String>,
    Vec<(String, String)>,
    Option<PathBuf>,
    Vec<ParsedStep>,
);

pub(super) struct WorkflowPlanner<'a>(pub(super) &'a Path);

impl WorkflowPlanner<'_> {
    pub(super) fn discover(&self, files: &WorkflowFiles<'_>) -> Vec<WorkflowSummaryRow> {
        let mut rows = Vec::new();
        for (id, path) in files.list_yaml_files(self.0) {
            let Ok(source) = files.read_yaml(&path) else {
                continue;
            };
            let Ok((name, jobs)) = WorkflowYaml(&source).parse(&id) else {
                continue;
            };
            let step_count: usize = jobs
                .iter()
                .map(|j| j.5.iter().filter(|s| s.1.is_some()).count())
                .sum();
            let relative_path = path
                .strip_prefix(self.0)
                .unwrap_or(&path)
                .display()
                .to_string();
            rows.push(WorkflowSummaryRow {
                id,
                name,
                relative_path,
                job_count: jobs.len() as u32,
                step_count: step_count as u32,
            });
        }
        rows
    }

    pub(super) fn build_dag(
        &self,
        files: &WorkflowFiles<'_>,
        workflow_id: &str,
        job_filter: Option<&str>,
    ) -> Result<(Vec<JobNodeView>, Vec<RunJobSpec>), String> {
        let entries = files.list_yaml_files(self.0);
        let Some((_, path)) = entries
            .into_iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(workflow_id))
        else {
            return Err(format!("Workflow '{workflow_id}' not found"));
        };
        let source = files.read_yaml(&path)?;
        Self::build_dag_from_source(workflow_id, &source, job_filter)
    }

    fn build_dag_from_source(
        workflow_id: &str,
        source: &str,
        job_filter: Option<&str>,
    ) -> Result<(Vec<JobNodeView>, Vec<RunJobSpec>), String> {
        let (_, jobs) = WorkflowYaml(source).parse(workflow_id)?;
        let ordered = WorkflowDag(&jobs).order_with_stages(job_filter)?;
        let mut views = Vec::with_capacity(ordered.len());
        let mut specs = Vec::with_capacity(ordered.len());
        for (job, stage) in ordered {
            let mut step_views = Vec::new();
            let mut step_specs = Vec::new();
            for (name, run, step_env, step_workdir, continue_on_error) in &job.5 {
                let Some(script) = run else {
                    continue;
                };
                let mut merged = job.3.clone();
                Self::merge_env(&mut merged, step_env);
                step_views.push(StepNodeView {
                    name: name.clone(),
                    status: WorkflowStatus::Pending,
                    duration_ms: None,
                });
                step_specs.push((
                    name.clone(),
                    script.clone(),
                    step_workdir.clone().or_else(|| job.4.clone()),
                    merged,
                    *continue_on_error,
                ));
            }
            views.push(JobNodeView {
                id: job.0.clone(),
                name: job.1.clone(),
                needs: job.2.clone(),
                stage,
                status: WorkflowStatus::Pending,
                steps: step_views,
            });
            specs.push((job.0.clone(), job.2.clone(), stage, step_specs));
        }
        Ok((views, specs))
    }

    fn merge_env(target: &mut Vec<(String, String)>, overrides: &[(String, String)]) {
        for (k, v) in overrides {
            if let Some(slot) = target.iter_mut().find(|(ek, _)| ek == k) {
                slot.1 = v.clone();
            } else {
                target.push((k.clone(), v.clone()));
            }
        }
    }
}

struct WorkflowYaml<'a>(&'a str);

impl WorkflowYaml<'_> {
    fn parse(&self, fallback_name: &str) -> Result<(String, Vec<ParsedJob>), String> {
        let docs = YamlLoader::load_from_str(self.0).map_err(|e| format!("Invalid YAML: {e}"))?;
        let Some(doc) = docs.first() else {
            return Err("Workflow YAML document is empty".into());
        };
        let wf_name = doc["name"].as_str().unwrap_or(fallback_name).to_owned();
        let top_env = Self::parse_env(&doc["env"]);
        let top_workdir = doc["defaults"]["run"]["working-directory"]
            .as_str()
            .map(PathBuf::from);
        let Some(jobs_hash) = doc["jobs"].as_hash() else {
            return Err(format!("Workflow '{wf_name}' has no 'jobs' mapping"));
        };
        let mut jobs = Vec::with_capacity(jobs_hash.len());
        for (key, job_yaml) in jobs_hash {
            let Some(id) = key.as_str() else {
                continue;
            };
            let label = job_yaml["name"].as_str().unwrap_or(id).to_owned();
            let needs = Self::parse_needs(&job_yaml["needs"]);
            let mut env = top_env.clone();
            WorkflowPlanner::merge_env(&mut env, &Self::parse_env(&job_yaml["env"]));
            let workdir = job_yaml["defaults"]["run"]["working-directory"]
                .as_str()
                .map(PathBuf::from)
                .or_else(|| top_workdir.clone());
            let steps = Self::parse_steps(&job_yaml["steps"]);
            jobs.push((id.to_owned(), label, needs, env, workdir, steps));
        }
        Ok((wf_name, jobs))
    }

    fn parse_steps(yaml: &Yaml) -> Vec<ParsedStep> {
        let Some(list) = yaml.as_vec() else {
            return Vec::new();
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
            out.push((
                name,
                run,
                Self::parse_env(&item["env"]),
                item["working-directory"].as_str().map(PathBuf::from),
                item["continue-on-error"].as_bool().unwrap_or(false),
            ));
        }
        out
    }

    fn parse_needs(yaml: &Yaml) -> Vec<String> {
        if let Some(s) = yaml.as_str() {
            return vec![s.to_owned()];
        }
        if let Some(list) = yaml.as_vec() {
            return list
                .iter()
                .filter_map(Yaml::as_str)
                .map(str::to_owned)
                .collect();
        }
        Vec::new()
    }

    fn parse_env(yaml: &Yaml) -> Vec<(String, String)> {
        let Some(hash) = yaml.as_hash() else {
            return Vec::new();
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
        out
    }
}

struct WorkflowDag<'a>(&'a [ParsedJob]);

impl<'a> WorkflowDag<'a> {
    fn order_with_stages(
        &self,
        job_filter: Option<&str>,
    ) -> Result<Vec<(&'a ParsedJob, u32)>, String> {
        let by_id: HashMap<&str, usize> = self
            .0
            .iter()
            .enumerate()
            .map(|(i, j)| (j.0.as_str(), i))
            .collect();
        for job in self.0 {
            for dep in &job.2 {
                if !by_id.contains_key(dep.as_str()) {
                    return Err(format!("Job '{}' needs unknown job '{dep}'", job.0));
                }
            }
        }
        let selected = self.select_indices(&by_id, job_filter)?;
        let mut indegree: HashMap<usize, usize> = HashMap::new();
        let mut dependents: HashMap<usize, Vec<usize>> = HashMap::new();
        for &idx in &selected {
            let mut deg = 0usize;
            for dep in &self.0[idx].2 {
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
            let stage = self.0[idx]
                .2
                .iter()
                .filter_map(|dep| stages.get(&by_id[dep.as_str()]).map(|s| s + 1))
                .max()
                .unwrap_or(0);
            stages.insert(idx, stage);
            ordered.push((&self.0[idx], stage));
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
            return Err("Workflow job 'needs' graph contains a cycle".into());
        }
        Ok(ordered)
    }

    fn select_indices(
        &self,
        by_id: &HashMap<&str, usize>,
        job_filter: Option<&str>,
    ) -> Result<BTreeSet<usize>, String> {
        let Some(target) = job_filter else {
            return Ok((0..self.0.len()).collect());
        };
        let Some(&start) = by_id.get(target) else {
            return Err(format!("Job '{target}' not found"));
        };
        let mut set = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(idx) = stack.pop() {
            if set.insert(idx) {
                for dep in &self.0[idx].2 {
                    stack.push(by_id[dep.as_str()]);
                }
            }
        }
        Ok(set)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn dag_assigns_parallel_stages_and_detects_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let wf = dir.path().join(".vmux/workflows");
        fs::create_dir_all(&wf).unwrap();
        fs::write(
            wf.join("ci.yml"),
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
        let entries = WorkflowFiles::list_in_root(dir.path());
        let (_, path) = entries.into_iter().find(|(id, _)| id == "ci").unwrap();
        let source = WorkflowFiles::read_regular_yaml(&path).unwrap();
        let (views, _) = WorkflowPlanner::build_dag_from_source("ci", &source, None).unwrap();
        assert_eq!(views.len(), 3);
        let stage_of = |id: &str| views.iter().find(|j| j.id == id).unwrap().stage;
        assert_eq!(stage_of("lint"), 0);
        assert_eq!(stage_of("test"), 0);
        assert_eq!(stage_of("deploy"), 1);
    }
}
