use std::path::{Path, PathBuf};

use crate::TaskItem;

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
        std::fs::write(path, body).map_err(|error| error.to_string())
    }

    pub(crate) fn delete(root: &Path, task_id: &str) -> Result<(), String> {
        let path = TaskFile(root, task_id).path()?;
        if std::fs::metadata(&path).is_ok() {
            std::fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Ok(())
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
