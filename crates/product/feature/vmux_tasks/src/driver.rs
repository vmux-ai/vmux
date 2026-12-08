use std::fs::OpenOptions;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::TaskItem;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TasksIo;

impl TasksIo {
    const MAX_TASK_FILE_BYTES: u64 = 1024 * 1024;

    pub(crate) fn default_root() -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(crate) fn store_dir(root: &Path) -> PathBuf {
        root.join(".vmux").join("tasks")
    }

    fn read_regular_markdown(path: &Path) -> Option<String> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        if meta.file_type().is_symlink()
            || !meta.file_type().is_file()
            || meta.len() > Self::MAX_TASK_FILE_BYTES
        {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = options.open(path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.file_type().is_file() || opened.len() > Self::MAX_TASK_FILE_BYTES {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_TASK_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > Self::MAX_TASK_FILE_BYTES {
            return None;
        }
        String::from_utf8(bytes).ok()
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
            if !is_md {
                continue;
            }
            let Some(raw) = Self::read_regular_markdown(&path) else {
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
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW);
        let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
        let write_result = (|| -> std::io::Result<()> {
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&tmp);
            return Err(error.to_string());
        }
        Self::remove_duplicate_files(&dir, &task.id, Some(&path));
        Ok(())
    }

    pub(crate) fn delete(root: &Path, task_id: &str) -> Result<(), String> {
        let path = TaskFile(root, task_id).path()?;
        if std::fs::symlink_metadata(&path).is_ok() {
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
            if !is_md {
                continue;
            }
            let Some(raw) = Self::read_regular_markdown(&candidate) else {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn list_skips_symlinks_fifos_and_oversized_and_delete_removes_dangling_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let dir = TasksIo::store_dir(temp.path());
        std::fs::create_dir_all(&dir).unwrap();
        let outside = temp.path().join("secret.md");
        std::fs::write(&outside, "---\nid: secret\ntitle: Secret\n---\n").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("secret.md")).unwrap();

        let fifo = dir.join("pipe.md");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

        std::fs::write(dir.join("huge.md"), "x".repeat(1024 * 1024 + 64)).unwrap();
        std::fs::write(dir.join("ok.md"), "---\nid: tsk-1\ntitle: Valid\n---\n").unwrap();

        let items = TasksIo::list(temp.path());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "tsk-1");

        let dangling = dir.join("tsk-9.md");
        std::os::unix::fs::symlink("/nonexistent/target", &dangling).unwrap();
        TasksIo::delete(temp.path(), "tsk-9").unwrap();
        assert!(std::fs::symlink_metadata(&dangling).is_err());
    }
}
