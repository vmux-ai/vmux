use std::collections::{BTreeSet, HashMap, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};

use yaml_rust2::{Yaml, YamlLoader};

use crate::Result;
use crate::workflow::{WorkflowFiles, WorkflowStep};

type StepSpec = (
    String,
    Option<String>,
    Option<String>,
    Vec<(String, String)>,
    Option<PathBuf>,
    bool,
);

type JobSpec = (
    String,
    String,
    Vec<String>,
    Vec<(String, String)>,
    Option<PathBuf>,
    Vec<StepSpec>,
);

pub(crate) type WorkflowListing = (String, String, PathBuf, usize, usize);

pub(crate) type PlannedJob = (String, Vec<String>, Vec<(String, WorkflowStep)>);

#[derive(Clone, Copy)]
pub(crate) struct WorkflowCatalog<'a>(pub(crate) &'a Path);

impl WorkflowCatalog<'_> {
    pub(crate) fn discover(self) -> Vec<WorkflowListing> {
        let io = WorkflowFiles::new(self.0.to_path_buf());
        let mut out = Vec::new();
        for (id, path) in io.list_yaml_files() {
            let Ok(source) = io.read_yaml(&path) else {
                continue;
            };
            let Ok(ParsedWorkflowYaml(name, jobs)) =
                ParsedWorkflowYaml::try_from((source.as_str(), id.as_str()))
            else {
                continue;
            };
            let step_count: usize = jobs
                .iter()
                .map(|job| job.5.iter().filter(|s| s.1.is_some()).count())
                .sum();
            out.push((id, name, path, jobs.len(), step_count));
        }
        out
    }
}

struct ResolvedWorkflowPath(PathBuf);

impl TryFrom<(&Path, &WorkflowFiles, &str)> for ResolvedWorkflowPath {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, io, selector): (&Path, &WorkflowFiles, &str)) -> Result<Self> {
        if let Some(direct) = io.resolve_direct(selector) {
            return Ok(Self(direct));
        }
        let discovered = WorkflowCatalog(root).discover();
        if let Some((_, _, path, _, _)) = discovered
            .iter()
            .find(|(id, _, _, _, _)| id.eq_ignore_ascii_case(selector))
        {
            return Ok(Self(path.clone()));
        }
        if let Some((_, _, path, _, _)) = discovered
            .iter()
            .find(|(_, name, _, _, _)| name.eq_ignore_ascii_case(selector))
        {
            return Ok(Self(path.clone()));
        }
        let ids: Vec<&str> = discovered
            .iter()
            .map(|(id, _, _, _, _)| id.as_str())
            .collect();
        if ids.is_empty() {
            Err(format!(
                "Workflow '{selector}' not found (no YAML files in .vmux/workflows or .github/workflows)"
            )
            .into())
        } else {
            Err(format!(
                "Workflow '{selector}' not found; available: {}",
                ids.join(", ")
            )
            .into())
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WorkflowDagLoader<'a>(pub(crate) &'a Path);

impl WorkflowDagLoader<'_> {
    pub(crate) fn load(
        self,
        selector: &str,
        job_filter: Option<&str>,
    ) -> Result<(String, Vec<PlannedJob>)> {
        let io = WorkflowFiles::new(self.0.to_path_buf());
        let path = ResolvedWorkflowPath::try_from((self.0, &io, selector))?.0;
        let source = io.read_yaml(&path)?;
        let fallback = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("workflow");
        let ParsedWorkflowYaml(wf_name, jobs) =
            ParsedWorkflowYaml::try_from((source.as_str(), fallback))?;
        let ordered = OrderedJobs::try_from((jobs.as_slice(), job_filter))?.0;
        let multi_job = ordered.len() > 1;
        let mut planned_jobs = Vec::new();
        let mut resolved_needs: HashMap<String, Vec<String>> = HashMap::new();
        let mut skipped_uses = 0usize;
        let mut total_steps = 0usize;
        for job in ordered {
            let mut expanded_needs = Vec::new();
            for dep in &job.2 {
                if let Some(forwarded) = resolved_needs.get(dep) {
                    for pred in forwarded {
                        if !expanded_needs.contains(pred) {
                            expanded_needs.push(pred.clone());
                        }
                    }
                } else if !expanded_needs.contains(dep) {
                    expanded_needs.push(dep.clone());
                }
            }
            let mut steps = Vec::new();
            for (step_name, run, uses, step_env, step_workdir, continue_on_error) in &job.5 {
                let Some(script) = run else {
                    if uses.is_some() {
                        skipped_uses += 1;
                    }
                    continue;
                };
                let label = if multi_job {
                    format!("{}: {step_name}", job.1)
                } else {
                    step_name.clone()
                };
                let merged = MergedEnv::from((job.3.clone(), step_env.as_slice())).0;
                steps.push((
                    label,
                    WorkflowStep {
                        script: script.clone(),
                        workdir: step_workdir.clone().or_else(|| job.4.clone()),
                        env: merged,
                        continue_on_error: *continue_on_error,
                    },
                ));
            }
            total_steps += steps.len();
            if !steps.is_empty() {
                resolved_needs.insert(job.0.clone(), vec![job.0.clone()]);
                planned_jobs.push((job.0.clone(), expanded_needs, steps));
            } else {
                resolved_needs.insert(job.0.clone(), expanded_needs);
            }
        }
        if total_steps == 0 {
            if skipped_uses > 0 {
                return Err(format!(
                    "Workflow '{wf_name}' has no local 'run:' steps ({skipped_uses} external 'uses:' steps skipped)"
                )
                .into());
            }
            return Err(format!("Workflow '{wf_name}' contains no runnable steps").into());
        }
        Ok((wf_name, planned_jobs))
    }

    #[cfg(test)]
    pub(crate) fn load_plan(
        self,
        selector: &str,
        job_filter: Option<&str>,
    ) -> Result<(String, Vec<(String, WorkflowStep)>)> {
        let (wf_name, jobs) = self.load(selector, job_filter)?;
        let steps = jobs.into_iter().flat_map(|(_, _, steps)| steps).collect();
        Ok((wf_name, steps))
    }
}

struct ParsedWorkflowYaml(String, Vec<JobSpec>);

impl TryFrom<(&str, &str)> for ParsedWorkflowYaml {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((source, fallback_name): (&str, &str)) -> Result<Self> {
        let docs = YamlLoader::load_from_str(source)
            .map_err(|error| format!("Invalid workflow YAML: {error}"))?;
        let Some(doc) = docs.first() else {
            return Err("Workflow YAML document is empty".into());
        };
        let wf_name = doc["name"].as_str().unwrap_or(fallback_name).to_owned();
        let top_env = YamlEnv::from(&doc["env"]).0;
        let top_workdir = doc["defaults"]["run"]["working-directory"]
            .as_str()
            .map(PathBuf::from);
        let Some(jobs_hash) = doc["jobs"].as_hash() else {
            return Err(format!("Workflow '{wf_name}' is missing a 'jobs' mapping").into());
        };
        let mut jobs = Vec::with_capacity(jobs_hash.len());
        for (key, job_yaml) in jobs_hash {
            let Some(id) = key.as_str() else {
                continue;
            };
            let label = job_yaml["name"].as_str().unwrap_or(id).to_owned();
            let needs = YamlNeeds::from(&job_yaml["needs"]).0;
            let job_env = YamlEnv::from(&job_yaml["env"]).0;
            let env = MergedEnv::from((top_env.clone(), job_env.as_slice())).0;
            let workdir = job_yaml["defaults"]["run"]["working-directory"]
                .as_str()
                .map(PathBuf::from)
                .or_else(|| top_workdir.clone());
            let steps = YamlSteps::from(&job_yaml["steps"]).0;
            jobs.push((id.to_owned(), label, needs, env, workdir, steps));
        }
        Ok(Self(wf_name, jobs))
    }
}

struct YamlSteps(Vec<StepSpec>);

impl From<&Yaml> for YamlSteps {
    fn from(section: &Yaml) -> Self {
        let Some(list) = section.as_vec() else {
            return Self(Vec::new());
        };
        let mut steps = Vec::with_capacity(list.len());
        for (index, item) in list.iter().enumerate() {
            let run = item["run"].as_str().map(str::to_owned);
            let uses = item["uses"].as_str().map(str::to_owned);
            let default_name = run
                .as_deref()
                .and_then(|r| r.lines().find(|l| !l.trim().is_empty()))
                .map(|l| l.trim().to_owned())
                .unwrap_or_else(|| format!("Step {}", index + 1));
            let name = item["name"]
                .as_str()
                .or_else(|| item["id"].as_str())
                .map(str::to_owned)
                .unwrap_or(default_name);
            steps.push((
                name,
                run,
                uses,
                YamlEnv::from(&item["env"]).0,
                item["working-directory"].as_str().map(PathBuf::from),
                item["continue-on-error"].as_bool().unwrap_or(false),
            ));
        }
        Self(steps)
    }
}

struct YamlNeeds(Vec<String>);

impl From<&Yaml> for YamlNeeds {
    fn from(section: &Yaml) -> Self {
        if let Some(single) = section.as_str() {
            return Self(vec![single.to_owned()]);
        }
        if let Some(list) = section.as_vec() {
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

struct YamlEnv(Vec<(String, String)>);

impl From<&Yaml> for YamlEnv {
    fn from(section: &Yaml) -> Self {
        let Some(hash) = section.as_hash() else {
            return Self(Vec::new());
        };
        let mut out = Vec::with_capacity(hash.len());
        for (key, value) in hash {
            let Some(k) = key.as_str() else {
                continue;
            };
            let v = match value {
                Yaml::String(s) => s.clone(),
                Yaml::Integer(i) => i.to_string(),
                Yaml::Real(r) => r.clone(),
                Yaml::Boolean(b) => b.to_string(),
                _ => continue,
            };
            out.push((k.to_owned(), v));
        }
        Self(out)
    }
}

struct OrderedJobs<'a>(Vec<&'a JobSpec>);

impl<'a> TryFrom<(&'a [JobSpec], Option<&str>)> for OrderedJobs<'a> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((jobs, job_filter): (&'a [JobSpec], Option<&str>)) -> Result<Self> {
        let index_by_id: HashMap<&str, usize> = jobs
            .iter()
            .enumerate()
            .map(|(idx, job)| (job.0.as_str(), idx))
            .collect();
        for job in jobs {
            for dep in &job.2 {
                if !index_by_id.contains_key(dep.as_str()) {
                    return Err(format!("Job '{}' depends on unknown job '{dep}'", job.0).into());
                }
            }
        }
        let selected = SelectedJobIndices::try_from((jobs, &index_by_id, job_filter))?.0;
        let mut indegree: HashMap<usize, usize> = HashMap::new();
        let mut dependents: HashMap<usize, Vec<usize>> = HashMap::new();
        for &idx in &selected {
            let mut deg = 0usize;
            for dep in &jobs[idx].2 {
                let dep_idx = index_by_id[dep.as_str()];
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
            .filter(|idx| indegree[idx] == 0)
            .collect();
        let mut ordered = Vec::with_capacity(selected.len());
        while let Some(idx) = queue.pop_front() {
            ordered.push(&jobs[idx]);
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
        Ok(Self(ordered))
    }
}

struct SelectedJobIndices(BTreeSet<usize>);

impl TryFrom<(&[JobSpec], &HashMap<&str, usize>, Option<&str>)> for SelectedJobIndices {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (jobs, index_by_id, job_filter): (&[JobSpec], &HashMap<&str, usize>, Option<&str>),
    ) -> Result<Self> {
        let Some(target) = job_filter else {
            return Ok(Self((0..jobs.len()).collect()));
        };
        let Some(&start) = index_by_id.get(target) else {
            let ids: Vec<&str> = jobs.iter().map(|j| j.0.as_str()).collect();
            return Err(format!(
                "Job '{target}' not found; available jobs: {}",
                ids.join(", ")
            )
            .into());
        };
        let mut set = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(idx) = stack.pop() {
            if set.insert(idx) {
                for dep in &jobs[idx].2 {
                    stack.push(index_by_id[dep.as_str()]);
                }
            }
        }
        Ok(Self(set))
    }
}

struct MergedEnv(Vec<(String, String)>);

impl From<(Vec<(String, String)>, &[(String, String)])> for MergedEnv {
    fn from((mut target, overrides): (Vec<(String, String)>, &[(String, String)])) -> Self {
        for (key, value) in overrides {
            if let Some(existing) = target.iter_mut().find(|(k, _)| k == key) {
                existing.1 = value.clone();
            } else {
                target.push((key.clone(), value.clone()));
            }
        }
        Self(target)
    }
}
