use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_ecs::prelude::Local;
use bevy_ecs::system::SystemParam;

use crate::TaskItem;
use crate::platform::{Host, TasksPlatform};

const MAX_TASK_FILE_BYTES: u64 = 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(SystemParam)]
pub(super) struct TaskStore<'s> {
    _scope: Local<'s, ()>,
}

impl TaskStore<'_> {
    pub(super) fn list(&self, root: &Path) -> Vec<TaskItem> {
        Self::scan_markdown(&root.join(".vmux").join("tasks"))
            .into_iter()
            .map(|(_, item)| item)
            .collect()
    }

    pub(super) fn write(&self, root: &Path, task: &TaskItem) -> Result<(), String> {
        let dir = root.join(".vmux").join("tasks");
        let path = Self::task_path(&dir, &task.id)?;
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let body = String::from(task);
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{nonce}.md", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        Host::apply_create_flags(&mut options);
        let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
        let write_result = (|| -> std::io::Result<()> {
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(error.to_string());
        }
        Self::remove_duplicates(&dir, &task.id, Some(&path));
        Ok(())
    }

    pub(super) fn delete(&self, root: &Path, task_id: &str) -> Result<(), String> {
        let dir = root.join(".vmux").join("tasks");
        let path = Self::task_path(&dir, task_id)?;
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Self::remove_duplicates(&dir, task_id, None);
        Ok(())
    }

    fn task_path(dir: &Path, id: &str) -> Result<PathBuf, String> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("invalid task id: {id}"));
        }
        Ok(dir.join(format!("{}.md", id.to_ascii_lowercase())))
    }

    fn scan_markdown(dir: &Path) -> Vec<(PathBuf, TaskItem)> {
        let Ok(entries) = fs::read_dir(dir) else {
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
            if !is_md {
                continue;
            }
            let Some(raw) = Host::read_regular_text(&path, MAX_TASK_FILE_BYTES) else {
                continue;
            };
            let fallback = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("task");
            if let Ok(item) = TaskItem::try_from((fallback, raw.as_str())) {
                items.push((path, item));
            }
        }
        items
    }

    fn remove_duplicates(dir: &Path, task_id: &str, keep: Option<&Path>) {
        for (candidate, parsed) in Self::scan_markdown(dir) {
            if keep.is_some_and(|kept| kept == candidate) {
                continue;
            }
            if parsed.id.eq_ignore_ascii_case(task_id) {
                let _ = fs::remove_file(&candidate);
            }
        }
    }
}

#[cfg(test)]
impl TaskStore<'_> {
    pub(super) fn list_at(root: &Path) -> Vec<TaskItem> {
        Self::scan_markdown(&root.join(".vmux").join("tasks"))
            .into_iter()
            .map(|(_, item)| item)
            .collect()
    }

    pub(super) fn write_at(root: &Path, task: &TaskItem) -> Result<(), String> {
        let dir = root.join(".vmux").join("tasks");
        let path = Self::task_path(&dir, &task.id)?;
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let body = String::from(task);
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{nonce}.md", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        Host::apply_create_flags(&mut options);
        let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
        file.write_all(body.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                fs::rename(&tmp, &path)
            })
            .map_err(|error| {
                let _ = fs::remove_file(&tmp);
                error.to_string()
            })?;
        Self::remove_duplicates(&dir, &task.id, Some(&path));
        Ok(())
    }

    pub(super) fn delete_at(root: &Path, task_id: &str) -> Result<(), String> {
        let dir = root.join(".vmux").join("tasks");
        let path = Self::task_path(&dir, task_id)?;
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Self::remove_duplicates(&dir, task_id, None);
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn list_skips_symlinks_fifos_and_oversized_and_delete_removes_dangling_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join(".vmux").join("tasks");
        fs::create_dir_all(&dir).unwrap();
        let outside = temp.path().join("secret.md");
        fs::write(&outside, "---\nid: secret\ntitle: Secret\n---\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("secret.md")).unwrap();

        let fifo = dir.join("pipe.md");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

        fs::write(dir.join("huge.md"), "x".repeat(1024 * 1024 + 64)).unwrap();
        fs::write(dir.join("ok.md"), "---\nid: tsk-1\ntitle: Valid\n---\n").unwrap();

        let items = TaskStore::list_at(temp.path());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "tsk-1");

        let dangling = dir.join("tsk-9.md");
        std::os::unix::fs::symlink("/nonexistent/target", &dangling).unwrap();
        TaskStore::delete_at(temp.path(), "tsk-9").unwrap();
        assert!(fs::symlink_metadata(&dangling).is_err());
    }
}
