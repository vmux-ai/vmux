use std::fs::{File, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use vmux_job::blocking::Lane;
use vmux_job::{CancelToken, Job};
use vmux_path::{BoundedFile, FileLock};

use crate::Result;
use crate::fs_jobs::{CreateDirAll, ReadSymlinkMetadata};
use crate::platform::{DxPlatform, Host};
use crate::tui::progress_feed::ProgressFeed;
use crate::tui::terminal::TerminalProbe;

struct TargetLockGuard(Arc<File>);

impl Drop for TargetLockGuard {
    fn drop(&mut self) {
        let _ = self.0.set_len(0);
        let _ = self.0.unlock();
    }
}

pub struct TargetLock {
    _guard: TargetLockGuard,
}

impl TargetLock {
    pub fn try_acquire(root: &Path, target: &Path) -> Result<Option<Self>> {
        let path = Self::path(root, target)?;
        Self::try_acquire_at(&path)
    }

    fn try_acquire_at(path: &Path) -> Result<Option<Self>> {
        let file = Arc::new(Host::open_lock_nofollow(path)?);
        match FileLock::try_lock_exclusive(&file) {
            Ok(()) => {
                WriteLockHolder(file.clone()).run();
                Ok(Some(Self {
                    _guard: TargetLockGuard(file),
                }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub fn acquire(root: &Path, target: &Path) -> Result<Self> {
        Self::acquire_cancellable(root, target, &CancelToken::none())
    }

    pub fn acquire_cancellable(root: &Path, target: &Path, cancel: &CancelToken) -> Result<Self> {
        Self::check(cancel)?;
        let path = Self::path(root, target)?;
        Self::acquire_at(&path, || Self::waiting(target), cancel)
    }

    fn acquire_at(path: &Path, mut on_wait: impl FnMut(), cancel: &CancelToken) -> Result<Self> {
        Self::check(cancel)?;
        let (mut waiting, mut last_pid) = (false, None);
        let file = Arc::new(Host::open_lock_nofollow(path)?);
        loop {
            Self::check(cancel)?;
            match FileLock::try_lock_exclusive(&file) {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
            LockHolderProbe(path).refresh(&mut last_pid);
            if !waiting {
                on_wait();
                waiting = true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        WriteLockHolder(file.clone()).run();
        ProgressFeed::global().set_lock_holder(None);
        Self::check(cancel)?;
        Ok(Self {
            _guard: TargetLockGuard(file),
        })
    }

    fn check(cancel: &CancelToken) -> Result<()> {
        Host::check_signal()?;
        if cancel.is_canceled() {
            return Err("Target lock acquisition canceled".into());
        }
        Ok(())
    }

    fn waiting(target: &Path) {
        if !TerminalProbe::current().interactive {
            if let Some(holder) = ProgressFeed::global().lock_holder() {
                eprintln!(
                    "waiting for target cache lock: {} (held by {holder})",
                    target.display()
                );
            } else {
                eprintln!("waiting for target cache lock: {}", target.display());
            }
        }
    }

    fn path(root: &Path, target: &Path) -> Result<PathBuf> {
        let resolved = PathBuf::from(vmux_path::PathIdentity::resolve(target));
        let key = HashTargetJob {
            root: root.to_path_buf(),
            target: resolved,
        }
        .run()?;
        let uid = CurrentUidJob.run()?;
        let lock_root = match std::env::var_os("VMUX_TARGET_LOCK_ROOT") {
            Some(path) if !path.is_empty() => PathBuf::from(path),
            _ => {
                let temporary = match std::env::var_os("TMPDIR") {
                    Some(path) if !path.is_empty() => PathBuf::from(path),
                    _ => PathBuf::from("/tmp"),
                };
                temporary.join(format!("vmux-target-locks-{}", uid.trim()))
            }
        };
        if ReadSymlinkMetadata(lock_root.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_symlink())
        {
            return Err("Unsafe target lock root".into());
        }
        CreateDirAll(lock_root.clone()).run()?;
        Host::set_permissions_mode(&lock_root, 0o700)?;
        Ok(lock_root.join(format!("{}.lock", key.trim())))
    }
}

#[derive(Clone)]
struct WriteLockHolder(Arc<File>);

impl Job for WriteLockHolder {
    type Output = ();

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut file = &*self.0;
        if file.set_len(0).is_ok() && file.seek(SeekFrom::Start(0)).is_ok() {
            let _ = writeln!(file, "{}", std::process::id());
        }
    }
}

#[derive(Clone)]
struct HashTargetJob {
    root: PathBuf,
    target: PathBuf,
}

impl Job for HashTargetJob {
    type Output = Result<String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut git = Command::new("git")
            .arg("-C")
            .arg(self.root)
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        {
            let mut input = git.stdin.take().ok_or("Missing lock hash input")?;
            input.write_all(self.target.as_os_str().as_encoded_bytes())?;
            input.write_all(b"\n")?;
        }
        let output = git.wait_with_output()?;
        if !output.status.success() {
            return Err("Cannot compute target lock key".into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }
}

#[derive(Clone)]
struct CurrentUidJob;

impl Job for CurrentUidJob {
    type Output = Result<String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let uid = Command::new("id").arg("-u").output()?;
        if !uid.status.success() {
            return Err("Cannot determine target lock owner".into());
        }
        Ok(String::from_utf8(uid.stdout)?)
    }
}

#[derive(Clone)]
struct ProcessCommandJob(u32);

impl Job for ProcessCommandJob {
    type Output = Option<String>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let output = Command::new("ps")
            .args(["-p", &self.0.to_string(), "-o", "command="])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let cmd = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if cmd.is_empty() {
            return None;
        }
        Some(match cmd.char_indices().nth(64) {
            Some((idx, _)) => format!("{}…", cmd.get(..idx).unwrap_or(&cmd)),
            None => cmd,
        })
    }
}

#[derive(Clone, Copy)]
struct LockHolderProbe<'a>(&'a Path);

impl LockHolderProbe<'_> {
    fn pid(self) -> Option<u32> {
        BoundedFile::read_regular_to_string(self.0, 64)
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
    }

    fn refresh(self, last_pid: &mut Option<u32>) {
        let pid = self.pid();
        if pid == *last_pid {
            return;
        }
        *last_pid = pid;
        let holder = pid.map(|pid| match ProcessCommandJob(pid).run() {
            Some(cmd) => format!("PID {pid}: {cmd}"),
            None => format!("PID {pid}"),
        });
        ProgressFeed::global().set_lock_holder(holder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions, Permissions, TryLockError};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn releasing_a_target_lock_unlocks_a_still_open_duplicate_handle() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("target.lock");
        let file = File::create(&path).unwrap();
        file.try_lock().unwrap();
        let duplicate = file.try_clone().unwrap();
        let lock = TargetLock {
            _guard: TargetLockGuard(Arc::new(file)),
        };
        let contender = OpenOptions::new().write(true).open(&path).unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        drop(lock);
        contender.try_lock().unwrap();
        contender.unlock().unwrap();
        drop(duplicate);
    }

    #[test]
    fn acquire_fails_fast_on_filesystem_errors_instead_of_spinning() {
        let directory = tempfile::tempdir().unwrap();
        let missing_dir_lock = directory.path().join("missing/target.lock");
        let mut waits = 0usize;
        let result = TargetLock::acquire_at(
            &missing_dir_lock,
            || waits += 1,
            &vmux_job::CancelToken::none(),
        );
        assert!(result.is_err());
        assert_eq!(waits, 0);

        let readonly_lock = directory.path().join("readonly.lock");
        fs::write(&readonly_lock, b"").unwrap();
        fs::set_permissions(&readonly_lock, Permissions::from_mode(0o400)).unwrap();
        let mut readonly_waits = 0usize;
        let result = TargetLock::acquire_at(
            &readonly_lock,
            || readonly_waits += 1,
            &vmux_job::CancelToken::none(),
        );
        let _ = fs::set_permissions(&readonly_lock, Permissions::from_mode(0o600));
        assert!(result.is_err());
        assert_eq!(readonly_waits, 0);
    }

    #[test]
    fn target_lock_excludes_contenders_and_truncates_holder_pid_on_drop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("exclusive.lock");
        let held = TargetLock::acquire_at(
            &path,
            || panic!("unexpected wait"),
            &vmux_job::CancelToken::none(),
        )
        .unwrap();
        assert_eq!(LockHolderProbe(&path).pid(), Some(std::process::id()));
        assert!(TargetLock::try_acquire_at(&path).unwrap().is_none());
        drop(held);
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(TargetLock::try_acquire_at(&path).unwrap().is_some());
    }
}
