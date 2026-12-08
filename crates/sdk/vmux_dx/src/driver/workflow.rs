use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::driver::tui::LiveProgress;
use crate::environment::Environment;
use crate::execution::Execution;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

pub(crate) struct WorkflowIo {
    root: PathBuf,
}

impl WorkflowIo {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn list_yaml_files(&self) -> Vec<(String, PathBuf)> {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [
            self.root.join(".vmux/workflows"),
            self.root.join(".github/workflows"),
        ] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths {
                let Ok(meta) = fs::metadata(&path) else {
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
        if fs::metadata(direct).is_ok_and(|meta| meta.is_file()) {
            return Some(direct.to_path_buf());
        }
        let relative = self.root.join(selector);
        if fs::metadata(&relative).is_ok_and(|meta| meta.is_file()) {
            return Some(relative);
        }
        None
    }

    pub(crate) fn read_yaml(&self, path: &Path) -> Result<String> {
        let metadata = fs::metadata(path)?;
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()).into());
        }
        Ok(fs::read_to_string(path)?)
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
                    && crate::signals::SignalDriver::pending().is_none()
                    && !vmux_job::blocking::BlockingCancellation::canceled() =>
            {
                LiveProgress::push_recent_log(&format!(
                    "! step failed (continue-on-error): {error}"
                ));
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}
