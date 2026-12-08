use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::TaskItem;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TasksIo;

impl TasksIo {
    pub(crate) fn default_root() -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(crate) fn store_dir(root: &Path) -> PathBuf {
        root.join(".vmux").join("tasks")
    }

    pub(crate) fn list(root: &Path) -> Vec<TaskItem> {
        let dir = Self::store_dir(root);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        let mut items = Vec::new();
        for path in paths {
            let is_md = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
            if !is_md || !std::fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let fallback = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("task");
            if let Ok(item) = TaskItem::try_from((fallback, raw.as_str())) {
                items.push(item);
            }
        }
        items
    }

    pub(crate) fn write(root: &Path, task: &TaskItem) -> Result<(), String> {
        let path = TaskFile(root, &task.id).path()?;
        let dir = Self::store_dir(root);
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let body = String::from(task);
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{nonce}.md", std::process::id()));
        std::fs::write(&tmp, body).map_err(|error| error.to_string())?;
        if let Err(error) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(error.to_string());
        }
        Self::remove_duplicate_files(&dir, &task.id, Some(&path));
        Ok(())
    }

    pub(crate) fn delete(root: &Path, task_id: &str) -> Result<(), String> {
        let path = TaskFile(root, task_id).path()?;
        if std::fs::metadata(&path).is_ok() {
            std::fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Self::remove_duplicate_files(&Self::store_dir(root), task_id, None);
        Ok(())
    }

    fn remove_duplicate_files(dir: &Path, task_id: &str, keep: Option<&Path>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let candidate = entry.path();
            if keep.is_some_and(|kept| kept == candidate) {
                continue;
            }
            let is_md = candidate
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
            if !is_md || !std::fs::metadata(&candidate).is_ok_and(|meta| meta.is_file()) {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&candidate) else {
                continue;
            };
            let fallback = candidate
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("task");
            if let Ok(parsed) = TaskItem::try_from((fallback, raw.as_str()))
                && parsed.id.eq_ignore_ascii_case(task_id)
            {
                let _ = std::fs::remove_file(&candidate);
            }
        }
    }
}

struct TaskFile<'a>(&'a Path, &'a str);

impl TaskFile<'_> {
    fn path(&self) -> Result<PathBuf, String> {
        let id = self.1;
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("invalid task id: {id}"));
        }
        Ok(TasksIo::store_dir(self.0).join(format!("{}.md", id.to_ascii_lowercase())))
    }
}
