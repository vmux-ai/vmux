use std::fs::File;
use std::io;
use std::path::Path;

use crate::isolation::BrowserProfilePrepared;
use crate::storage::lease::{ExclusiveLease, JoinedLease, SharedLeaseOwner};
use crate::{BUILD_PROFILE, Paths, ServicePaths};

struct LockedFile(File);

impl Drop for LockedFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

struct LeaseOwner;

impl From<LeaseOwner> for String {
    fn from(LeaseOwner: LeaseOwner) -> Self {
        format!("{BUILD_PROFILE}:{}", env!("VMUX_WORKTREE_ID"))
    }
}

struct ActiveBuild<'a>(&'a Path);

impl TryFrom<ActiveBuild<'_>> for String {
    type Error = io::Error;

    fn try_from(ActiveBuild(data): ActiveBuild<'_>) -> io::Result<Self> {
        let owner = SharedLeaseOwner::try_from(data.join("runtime.lock").as_path())?.0;
        let (build, _) = owner.split_once(':').ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Invalid Vmux runtime owner")
        })?;
        if build.is_empty()
            || !build
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid Vmux build profile",
            ));
        }
        Ok(build.to_string())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DaemonLease;

#[derive(Clone, Copy, Debug)]
pub struct DesktopLease;

#[derive(Clone, Copy, Debug)]
pub struct RuntimeActivated;

#[derive(Clone, Copy)]
pub struct ActiveLeaseBuild<'a>(pub &'a DataLease);

pub struct DataLease {
    locks: Vec<LockedFile>,
}

impl TryFrom<DaemonLease> for DataLease {
    type Error = io::Error;

    fn try_from(DaemonLease: DaemonLease) -> io::Result<Self> {
        let paths = Paths::from(());
        let owner = String::from(LeaseOwner);
        let joined = JoinedLease::try_from((paths.data.as_path(), owner.as_str()))?.0;
        let daemon_lock = ExclusiveLease::try_from(ServicePaths::from(()).daemon_lock.as_path())?.0;
        Ok(Self {
            locks: vec![LockedFile(joined), LockedFile(daemon_lock)],
        })
    }
}

impl TryFrom<DesktopLease> for DataLease {
    type Error = io::Error;

    fn try_from(DesktopLease: DesktopLease) -> io::Result<Self> {
        let paths = Paths::from(());
        let lock = ExclusiveLease::try_from(paths.data.join("desktop.lock").as_path())?.0;
        Ok(Self {
            locks: vec![LockedFile(lock)],
        })
    }
}

impl TryFrom<&mut DataLease> for RuntimeActivated {
    type Error = io::Error;

    fn try_from(lease: &mut DataLease) -> io::Result<Self> {
        let paths = Paths::from(());
        let owner = String::from(LeaseOwner);
        let lock = JoinedLease::try_from((paths.data.as_path(), owner.as_str()))?.0;
        lease.locks.push(LockedFile(lock));
        BrowserProfilePrepared::try_from(&paths)?;
        Ok(Self)
    }
}

impl TryFrom<ActiveLeaseBuild<'_>> for String {
    type Error = io::Error;

    fn try_from(ActiveLeaseBuild(_lease): ActiveLeaseBuild<'_>) -> io::Result<Self> {
        Self::try_from(ActiveBuild(Paths::from(()).data.as_path()))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use std::sync::{Arc, Barrier};
    use std::thread;
    use std::time::Duration;

    use super::*;

    impl DataLease {
        fn exclusive(&mut self, path: &Path) -> io::Result<()> {
            self.locks
                .push(LockedFile(ExclusiveLease::try_from(path)?.0));
            Ok(())
        }

        fn join(&mut self, data: &Path, owner: &str) -> io::Result<()> {
            self.locks
                .push(LockedFile(JoinedLease::try_from((data, owner))?.0));
            Ok(())
        }
    }

    #[test]
    fn runtime_owner_can_join_but_another_build_waits_for_every_holder() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = DataLease { locks: Vec::new() };
        desktop.join(directory.path(), "local:worktree-a").unwrap();
        let mut daemon = DataLease { locks: Vec::new() };
        daemon.join(directory.path(), "local:worktree-a").unwrap();
        let mut next = DataLease { locks: Vec::new() };
        assert!(next.join(directory.path(), "dev:worktree-b").is_err());
        drop(desktop);
        assert!(next.join(directory.path(), "dev:worktree-b").is_err());
        drop(daemon);
        next.join(directory.path(), "dev:worktree-b").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn runtime_lock_symlink_is_rejected_without_modifying_its_target() {
        let directory = tempfile::tempdir().unwrap();
        let store = directory.path().join("store.ron");
        fs::write(&store, "persisted workspace").unwrap();
        symlink(&store, directory.path().join("runtime.lock")).unwrap();
        let mut lease = DataLease { locks: Vec::new() };
        assert!(lease.join(directory.path(), "dev:worktree").is_err());
        assert_eq!(fs::read_to_string(&store).unwrap(), "persisted workspace");
    }

    #[test]
    fn exclusive_lease_prevents_duplicate_writers_without_truncating_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("desktop.lock");
        fs::write(&path, "existing owner").unwrap();
        let mut first = DataLease { locks: Vec::new() };
        first.exclusive(&path).unwrap();
        let mut second = DataLease { locks: Vec::new() };
        assert!(second.exclusive(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "existing owner");
        drop(first);
        second.exclusive(&path).unwrap();
    }

    #[test]
    fn concurrent_same_owner_joins_succeed_without_downgrade_race() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        for _ in 0..10 {
            let barrier = Arc::new(Barrier::new(6));
            let mut handles = Vec::new();
            for _ in 0..6 {
                let root = root.clone();
                let barrier = Arc::clone(&barrier);
                handles.push(thread::spawn(move || {
                    barrier.wait();
                    let mut lease = DataLease { locks: Vec::new() };
                    lease.join(&root, "local:worktree-a").unwrap();
                    lease
                }));
            }
            let leases: Vec<_> = handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect();
            assert_eq!(
                String::try_from(ActiveBuild(root.as_path())).unwrap(),
                "local"
            );
            drop(leases);
        }
    }

    #[test]
    fn active_build_waits_for_shared_lock_while_runtime_lock_is_being_written() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runtime.lock");
        let mut writer = ExclusiveLease::try_from(path.as_path()).unwrap().0;
        writer.set_len(0).unwrap();

        let root = directory.path().to_path_buf();
        let reader = thread::spawn(move || String::try_from(ActiveBuild(root.as_path())));

        thread::sleep(Duration::from_millis(25));
        io::Write::write_all(&mut writer, b"local:worktree-a").unwrap();
        io::Write::flush(&mut writer).unwrap();
        drop(writer);

        assert_eq!(reader.join().unwrap().unwrap(), "local");
    }
}
