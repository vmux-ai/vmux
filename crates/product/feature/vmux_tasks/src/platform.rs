use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::TaskItem;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

const MAX_TASK_FILE_BYTES: u64 = 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TaskReadFlags(pub(crate) ());

pub(crate) struct TaskCreateFlags(pub(crate) ());

struct RegularTaskText(Option<String>);

impl From<(&Path, u64)> for RegularTaskText {
    fn from((path, max_bytes): (&Path, u64)) -> Self {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return Self(None);
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > max_bytes {
            return Self(None);
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = TaskReadFlags::from(&mut options);
        let Ok(file) = options.open(path) else {
            return Self(None);
        };
        let Ok(opened) = file.metadata() else {
            return Self(None);
        };
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return Self(None);
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err() {
            return Self(None);
        }
        Self(
            (bytes.len() as u64 <= max_bytes)
                .then(|| String::from_utf8(bytes).ok())
                .flatten(),
        )
    }
}

struct ScannedTasks(Vec<(PathBuf, TaskItem)>);

impl From<&Path> for ScannedTasks {
    fn from(dir: &Path) -> Self {
        let Ok(entries) = fs::read_dir(dir) else {
            return Self(Vec::new());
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
            let Some(raw) = RegularTaskText::from((path.as_path(), MAX_TASK_FILE_BYTES)).0 else {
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
        Self(items)
    }
}

struct DuplicatesRemoved(());

impl From<(&Path, &str, Option<&Path>)> for DuplicatesRemoved {
    fn from((dir, task_id, keep): (&Path, &str, Option<&Path>)) -> Self {
        for (candidate, parsed) in ScannedTasks::from(dir).0 {
            if keep.is_some_and(|kept| kept == candidate) {
                continue;
            }
            if parsed.id.eq_ignore_ascii_case(task_id) {
                let _ = fs::remove_file(&candidate);
            }
        }
        Self(())
    }
}

pub(crate) struct TaskList(pub(crate) Vec<TaskItem>);

impl From<&Path> for TaskList {
    fn from(root: &Path) -> Self {
        let dir = root.join(".vmux").join("tasks");
        let Ok(entries) = fs::read_dir(&dir) else {
            return Self(Vec::new());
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
            let Some(raw) = RegularTaskText::from((path.as_path(), MAX_TASK_FILE_BYTES)).0 else {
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
        Self(items)
    }
}

pub(crate) struct TaskWritten(pub(crate) ());

impl TryFrom<(&Path, &TaskItem)> for TaskWritten {
    type Error = String;

    fn try_from((root, task): (&Path, &TaskItem)) -> Result<Self, String> {
        let id = task.id.as_str();
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("invalid task id: {id}"));
        }
        let dir = root.join(".vmux").join("tasks");
        let path = dir.join(format!("{}.md", id.to_ascii_lowercase()));
        fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let body = String::from(task);
        let nonce = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp-{}-{nonce}.md", process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let _ = TaskCreateFlags::from(&mut options);
        let mut file = options.open(&tmp).map_err(|error| error.to_string())?;
        let write_result = (|| -> io::Result<()> {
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
        let _ = DuplicatesRemoved::from((dir.as_path(), task.id.as_str(), Some(path.as_path())));
        Ok(Self(()))
    }
}

pub(crate) struct TaskDeleted(pub(crate) ());

impl TryFrom<(&Path, &str)> for TaskDeleted {
    type Error = String;

    fn try_from((root, task_id): (&Path, &str)) -> Result<Self, String> {
        if task_id.is_empty()
            || task_id.len() > 128
            || !task_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("invalid task id: {task_id}"));
        }
        let dir = root.join(".vmux").join("tasks");
        let path = dir.join(format!("{}.md", task_id.to_ascii_lowercase()));
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        let _ = DuplicatesRemoved::from((dir.as_path(), task_id, None));
        Ok(Self(()))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;

    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn list_skips_symlinks_fifos_and_oversized_and_delete_removes_dangling_symlink() {
        let temp = TestTempDir::new("vmux-tasks-list").unwrap();
        let dir = temp.create_dir(".vmux/tasks").unwrap();
        let outside = temp
            .write_file("secret.md", "---\nid: secret\ntitle: Secret\n---\n")
            .unwrap();
        symlink(&outside, dir.join("secret.md")).unwrap();

        let fifo = dir.join("pipe.md");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);

        temp.write_file(".vmux/tasks/huge.md", "x".repeat(1024 * 1024 + 64))
            .unwrap();
        temp.write_file(".vmux/tasks/ok.md", "---\nid: tsk-1\ntitle: Valid\n---\n")
            .unwrap();

        let items = TaskList::from(temp.path()).0;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "tsk-1");

        let dangling = dir.join("tsk-9.md");
        symlink("/nonexistent/target", &dangling).unwrap();
        TaskDeleted::try_from((temp.path(), "tsk-9")).unwrap();
        assert!(fs::symlink_metadata(&dangling).is_err());
    }
}
