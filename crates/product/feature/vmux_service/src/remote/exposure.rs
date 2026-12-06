use bevy_ecs::prelude::Component;

use crate::RemotePaths;
use crate::driver::file::RemoteFs;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct RemoteExposure(pub bool);

impl RemoteExposure {
    pub fn current() -> Self {
        Self::read(&RemotePaths::current().state())
    }

    pub fn persisted() -> Option<bool> {
        RemoteFs::read_to_string(&RemotePaths::current().state())
            .ok()
            .map(|state| state.trim() == "enabled")
    }

    pub fn set_enabled(enabled: bool) -> std::io::Result<()> {
        RemoteFs::write(
            &RemotePaths::current().state(),
            if enabled { "enabled\n" } else { "disabled\n" },
        )
    }

    pub fn clear() -> std::io::Result<()> {
        match RemoteFs::remove_file(&RemotePaths::current().state()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn read(path: &std::path::Path) -> Self {
        Self(RemoteFs::read_to_string(path).is_ok_and(|state| state.trim() == "enabled"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_exposure_marker() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("remote-state");
        assert!(!RemoteExposure::read(&path).0);
        std::fs::write(&path, b"disabled\n").unwrap();
        assert!(!RemoteExposure::read(&path).0);
        std::fs::write(&path, b"enabled\n").unwrap();
        assert!(RemoteExposure::read(&path).0);
    }
}
