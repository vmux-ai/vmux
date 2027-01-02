use std::error::Error;
use std::fs::{File, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use vmux_job::CancelToken;
use vmux_path::{BoundedRegular, ExclusiveFileLock};

use crate::Result;
use crate::environment::{EnvVar, Environment};
use crate::fs_jobs::{CreateDirAll, ReadSymlinkMetadata};
use crate::platform::{OpenedLockNofollow, PermissionsModeSet, SignalChecked};
use crate::tui::progress_feed::{FEED, LockHolder, LockHolderSet};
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

impl<R: AsRef<Path>, T: AsRef<Path>> TryFrom<(R, T)> for TargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target): (R, T)) -> Result<Self> {
        Self::try_from((root.as_ref(), target.as_ref(), &CancelToken::default()))
    }
}

impl TryFrom<(&Path, &Path, &CancelToken)> for TargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target, cancel): (&Path, &Path, &CancelToken)) -> Result<Self> {
        ActiveAcquisition::try_from(cancel)?;
        let path = TargetLockPath::try_from((root, target))?.0;
        Self::try_from((
            path.as_path(),
            || {
                if !TerminalProbe::from(&Environment::default()).interactive {
                    if let Some(holder) = LockHolder::from(&*FEED).0 {
                        eprintln!(
                            "waiting for target cache lock: {} (held by {holder})",
                            target.display()
                        );
                    } else {
                        eprintln!("waiting for target cache lock: {}", target.display());
                    }
                }
            },
            cancel,
        ))
    }
}

impl TryFrom<(&PathBuf, &PathBuf, &CancelToken)> for TargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target, cancel): (&PathBuf, &PathBuf, &CancelToken)) -> Result<Self> {
        Self::try_from((root.as_path(), target.as_path(), cancel))
    }
}

impl<F: FnMut()> TryFrom<(&Path, F, &CancelToken)> for TargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((path, mut on_wait, cancel): (&Path, F, &CancelToken)) -> Result<Self> {
        ActiveAcquisition::try_from(cancel)?;
        let (mut waiting, mut last_pid) = (false, None);
        let file = Arc::new(OpenedLockNofollow::try_from(path)?.0);
        loop {
            ActiveAcquisition::try_from(cancel)?;
            match ExclusiveFileLock::try_from(file.as_ref()).map(|_| ()) {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
            let pid = LockHolderPid::from(path).0;
            if pid != last_pid {
                last_pid = pid;
                let holder = pid.map(|pid| match ProcessCommand::from(pid).0 {
                    Some(cmd) => format!("PID {pid}: {cmd}"),
                    None => format!("PID {pid}"),
                });
                let _ = LockHolderSet::from((&*FEED, holder));
            }
            if !waiting {
                on_wait();
                waiting = true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = WrittenLockHolder::from(file.as_ref());
        let _ = LockHolderSet::from((&*FEED, None));
        ActiveAcquisition::try_from(cancel)?;
        Ok(Self {
            _guard: TargetLockGuard(file),
        })
    }
}

pub struct TryTargetLock(pub Option<TargetLock>);

impl TryFrom<&Path> for TryTargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(path: &Path) -> Result<Self> {
        let file = Arc::new(OpenedLockNofollow::try_from(path)?.0);
        match ExclusiveFileLock::try_from(file.as_ref()).map(|_| ()) {
            Ok(()) => {
                let _ = WrittenLockHolder::from(file.as_ref());
                Ok(Self(Some(TargetLock {
                    _guard: TargetLockGuard(file),
                })))
            }
            Err(TryLockError::WouldBlock) => Ok(Self(None)),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

impl TryFrom<(&Path, &Path)> for TryTargetLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target): (&Path, &Path)) -> Result<Self> {
        let path = TargetLockPath::try_from((root, target))?.0;
        Self::try_from(path.as_path())
    }
}

struct ActiveAcquisition(());

impl TryFrom<&CancelToken> for ActiveAcquisition {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(cancel: &CancelToken) -> Result<Self> {
        SignalChecked::try_from(())?;
        if bool::from(&cancel) {
            return Err("Target lock acquisition canceled".into());
        }
        Ok(Self(()))
    }
}

struct TargetLockPath(PathBuf);

impl TryFrom<(&Path, &Path)> for TargetLockPath {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target): (&Path, &Path)) -> Result<Self> {
        let resolved = PathBuf::from(vmux_path::PathIdentity::from(target));
        let key = TargetHash::try_from((root, resolved.as_path()))?.0;
        let uid = CurrentUid::try_from(())?.0;
        let environment = Environment::default();
        let lock_root = match EnvVar::from((&environment, "VMUX_TARGET_LOCK_ROOT")).0 {
            Some(path) if !path.is_empty() => PathBuf::from(path),
            _ => {
                let temporary = match EnvVar::from((&environment, "TMPDIR")).0 {
                    Some(path) if !path.is_empty() => PathBuf::from(path),
                    _ => PathBuf::from("/tmp"),
                };
                temporary.join(format!("vmux-target-locks-{}", uid.trim()))
            }
        };
        if ReadSymlinkMetadata::try_from(lock_root.clone())
            .is_ok_and(|metadata| metadata.0.is_symlink())
        {
            return Err("Unsafe target lock root".into());
        }
        CreateDirAll::try_from(lock_root.clone())?;
        PermissionsModeSet::try_from((lock_root.as_ref(), 0o700))?;
        Ok(Self(lock_root.join(format!("{}.lock", key.trim()))))
    }
}

struct WrittenLockHolder(());

impl From<&File> for WrittenLockHolder {
    fn from(mut file: &File) -> Self {
        if file.set_len(0).is_ok() && file.seek(SeekFrom::Start(0)).is_ok() {
            let _ = writeln!(file, "{}", process::id());
        }
        Self(())
    }
}

struct TargetHash(String);

impl TryFrom<(&Path, &Path)> for TargetHash {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, target): (&Path, &Path)) -> Result<Self> {
        let mut git = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["hash-object", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        {
            let mut input = git.stdin.take().ok_or("Missing lock hash input")?;
            input.write_all(target.as_os_str().as_encoded_bytes())?;
            input.write_all(b"\n")?;
        }
        let output = git.wait_with_output()?;
        if !output.status.success() {
            return Err("Cannot compute target lock key".into());
        }
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

struct CurrentUid(String);

impl TryFrom<()> for CurrentUid {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        let uid = Command::new("id").arg("-u").output()?;
        if !uid.status.success() {
            return Err("Cannot determine target lock owner".into());
        }
        Ok(Self(String::from_utf8(uid.stdout)?))
    }
}

struct ProcessCommand(Option<String>);

impl From<u32> for ProcessCommand {
    fn from(pid: u32) -> Self {
        let Ok(output) = Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "command="])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Self(None);
        };
        let cmd = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if cmd.is_empty() {
            return Self(None);
        }
        Self(Some(match cmd.char_indices().nth(64) {
            Some((idx, _)) => format!("{}…", cmd.get(..idx).unwrap_or(&cmd)),
            None => cmd,
        }))
    }
}

struct LockHolderPid(Option<u32>);

impl From<&Path> for LockHolderPid {
    fn from(path: &Path) -> Self {
        Self(
            String::try_from(BoundedRegular(path, 64))
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok()),
        )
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
        let result = TargetLock::try_from((
            missing_dir_lock.as_path(),
            || waits += 1,
            &CancelToken::default(),
        ));
        assert!(result.is_err());
        assert_eq!(waits, 0);

        let readonly_lock = directory.path().join("readonly.lock");
        fs::write(&readonly_lock, b"").unwrap();
        fs::set_permissions(&readonly_lock, Permissions::from_mode(0o400)).unwrap();
        let mut readonly_waits = 0usize;
        let result = TargetLock::try_from((
            readonly_lock.as_path(),
            || readonly_waits += 1,
            &CancelToken::default(),
        ));
        let _ = fs::set_permissions(&readonly_lock, Permissions::from_mode(0o600));
        assert!(result.is_err());
        assert_eq!(readonly_waits, 0);
    }

    #[test]
    fn target_lock_excludes_contenders_and_truncates_holder_pid_on_drop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("exclusive.lock");
        let held = TargetLock::try_from((
            path.as_path(),
            || panic!("unexpected wait"),
            &CancelToken::default(),
        ))
        .unwrap();
        assert_eq!(LockHolderPid::from(path.as_path()).0, Some(process::id()));
        assert!(TryTargetLock::try_from(path.as_path()).unwrap().0.is_none());
        drop(held);
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        assert!(TryTargetLock::try_from(path.as_path()).unwrap().0.is_some());
    }
}
