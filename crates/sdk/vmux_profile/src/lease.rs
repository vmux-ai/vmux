use std::fs::File;
use std::path::Path;

use crate::storage::lease::LeaseStorage;

struct LockedFile(File);

impl Drop for LockedFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub struct DataLease {
    locks: Vec<LockedFile>,
}

impl DataLease {
    pub fn reserve_desktop() -> std::io::Result<Self> {
        let paths = crate::ProfilePaths::current();
        let mut lease = Self { locks: Vec::new() };
        lease.exclusive(&paths.shared_data().join("desktop.lock"))?;
        Ok(lease)
    }

    pub fn activate_runtime(&mut self) -> std::io::Result<()> {
        let paths = crate::ProfilePaths::current();
        self.join(&paths.shared_data(), &Self::owner())?;
        paths.prepare_browser_profile()
    }

    pub fn active_build(&self) -> std::io::Result<String> {
        Self::active_build_in(&crate::ProfilePaths::current().shared_data())
    }

    fn active_build_in(data: &Path) -> std::io::Result<String> {
        let owner = LeaseStorage::read_shared(&data.join("runtime.lock"))?;
        let (build, _) = owner.split_once(':').ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Invalid Vmux runtime owner",
            )
        })?;
        if build.is_empty()
            || !build
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Invalid Vmux build profile",
            ));
        }
        Ok(build.to_string())
    }

    pub fn daemon() -> std::io::Result<Self> {
        let paths = crate::ProfilePaths::current();
        let mut lease = Self { locks: Vec::new() };
        lease.join(&paths.shared_data(), &Self::owner())?;
        lease.exclusive(&crate::ServicePaths::current().daemon_lock())?;
        Ok(lease)
    }

    fn owner() -> String {
        format!("{}:{}", crate::BUILD_PROFILE, env!("VMUX_WORKTREE_ID"))
    }

    fn exclusive(&mut self, path: &Path) -> std::io::Result<()> {
        self.locks.push(LockedFile(LeaseStorage::exclusive(path)?));
        Ok(())
    }

    fn join(&mut self, data: &Path, owner: &str) -> std::io::Result<()> {
        self.locks
            .push(LockedFile(LeaseStorage::join(data, owner)?));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        std::fs::write(&store, "persisted workspace").unwrap();
        std::os::unix::fs::symlink(&store, directory.path().join("runtime.lock")).unwrap();
        let mut lease = DataLease { locks: Vec::new() };
        assert!(lease.join(directory.path(), "dev:worktree").is_err());
        assert_eq!(
            std::fs::read_to_string(&store).unwrap(),
            "persisted workspace"
        );
    }

    #[test]
    fn exclusive_lease_prevents_duplicate_writers_without_truncating_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("desktop.lock");
        std::fs::write(&path, "existing owner").unwrap();
        let mut first = DataLease { locks: Vec::new() };
        first.exclusive(&path).unwrap();
        let mut second = DataLease { locks: Vec::new() };
        assert!(second.exclusive(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "existing owner");
        drop(first);
        second.exclusive(&path).unwrap();
    }

    #[test]
    fn concurrent_same_owner_joins_succeed_without_downgrade_race() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        for _ in 0..10 {
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(6));
            let mut handles = Vec::new();
            for _ in 0..6 {
                let root = root.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                handles.push(std::thread::spawn(move || {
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
            assert_eq!(DataLease::active_build_in(&root).unwrap(), "local");
            drop(leases);
        }
    }

    #[test]
    fn active_build_waits_for_shared_lock_while_runtime_lock_is_being_written() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("runtime.lock");
        let mut writer = LeaseStorage::exclusive(&path).unwrap();
        writer.set_len(0).unwrap();

        let root = directory.path().to_path_buf();
        let reader = std::thread::spawn(move || DataLease::active_build_in(&root));

        std::thread::sleep(std::time::Duration::from_millis(25));
        std::io::Write::write_all(&mut writer, b"local:worktree-a").unwrap();
        std::io::Write::flush(&mut writer).unwrap();
        drop(writer);

        assert_eq!(reader.join().unwrap().unwrap(), "local");
    }
}
