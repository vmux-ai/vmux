use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::signals::SignalDriver;

pub struct TargetLock {
    file: File,
}

impl TargetLock {
    pub fn try_acquire(root: &Path, target: &Path) -> Result<Option<Self>> {
        let path = Self::path(root, target)?;
        Self::try_acquire_at(&path)
    }

    fn try_acquire_at(path: &Path) -> Result<Option<Self>> {
        let mut file = crate::driver::fs::DxFsIo::open_lock(path)?;
        if crate::driver::fs::DxFsIo::try_lock_file(&file)? {
            crate::driver::fs::DxFsIo::write_lock_holder(&mut file);
            Ok(Some(Self { file }))
        } else {
            Ok(None)
        }
    }

    pub fn acquire(root: &Path, target: &Path) -> Result<Self> {
        Self::acquire_with(root, target, || Self::waiting(target))
    }

    pub fn acquire_with(root: &Path, target: &Path, on_wait: impl FnMut()) -> Result<Self> {
        Self::check()?;
        let path = Self::path(root, target)?;
        Self::acquire_at(&path, on_wait)
    }

    fn acquire_at(path: &Path, mut on_wait: impl FnMut()) -> Result<Self> {
        Self::check()?;
        let mut waiting = false;
        let mut last_pid: Option<u32> = None;
        let mut file = crate::driver::fs::DxFsIo::open_lock(path)?;
        loop {
            Self::check()?;
            if crate::driver::fs::DxFsIo::try_lock_file(&file)? {
                break;
            }
            LockHolderProbe(path).refresh(&mut last_pid);
            if !waiting {
                on_wait();
                waiting = true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        crate::driver::fs::DxFsIo::write_lock_holder(&mut file);
        crate::driver::tui::LiveProgress::set_lock_holder(None);
        let lease = Self { file };
        Self::check()?;
        Ok(lease)
    }

    fn check() -> Result<()> {
        SignalDriver::check()?;
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err("Target lock acquisition canceled".into());
        }
        Ok(())
    }

    fn waiting(target: &Path) {
        if !crate::driver::tui::Terminal::probe().0 {
            if let Some(holder) = crate::driver::tui::LiveProgress::lock_holder() {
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
        let resolved = vmux_path::PathIdentity::resolve(target).into_path_buf();
        let key = crate::driver::fs::DxFsIo::git_hash_target(root, &resolved)?;
        let uid = crate::driver::fs::DxFsIo::current_uid()?;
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
        crate::driver::fs::DxFsIo::ensure_private_dir_all(&lock_root)?;
        Ok(lock_root.join(format!("{}.lock", key.trim())))
    }
}

impl Drop for TargetLock {
    fn drop(&mut self) {
        crate::driver::fs::DxFsIo::clear_lock_holder(&self.file);
        let _ = self.file.unlock();
    }
}

#[derive(Clone, Copy)]
struct LockHolderProbe<'a>(&'a Path);

impl LockHolderProbe<'_> {
    fn refresh(self, last_pid: &mut Option<u32>) {
        let pid = crate::driver::fs::DxFsIo::lock_holder_pid(self.0);
        if pid == *last_pid {
            return;
        }
        *last_pid = pid;
        let holder = pid.map(
            |pid| match crate::driver::fs::DxFsIo::process_command(pid) {
                Some(cmd) => format!("PID {pid}: {cmd}"),
                None => format!("PID {pid}"),
            },
        );
        crate::driver::tui::LiveProgress::set_lock_holder(holder);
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
        let lock = TargetLock { file };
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
        let result = TargetLock::acquire_at(&missing_dir_lock, || waits += 1);
        assert!(result.is_err());
        assert_eq!(waits, 0);

        let readonly_lock = directory.path().join("readonly.lock");
        fs::write(&readonly_lock, b"").unwrap();
        fs::set_permissions(&readonly_lock, Permissions::from_mode(0o400)).unwrap();
        let mut readonly_waits = 0usize;
        let result = TargetLock::acquire_at(&readonly_lock, || readonly_waits += 1);
        let _ = fs::set_permissions(&readonly_lock, Permissions::from_mode(0o600));
        assert!(result.is_err());
        assert_eq!(readonly_waits, 0);
    }

    #[test]
    fn target_lock_excludes_contenders_and_truncates_holder_pid_on_drop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("exclusive.lock");
        let held = TargetLock::acquire_at(&path, || panic!("unexpected wait")).unwrap();
        assert_eq!(
            crate::driver::fs::DxFsIo::lock_holder_pid(&path),
            Some(std::process::id())
        );
        assert!(TargetLock::try_acquire_at(&path).unwrap().is_none());
        drop(held);
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(TargetLock::try_acquire_at(&path).unwrap().is_some());
    }
}
