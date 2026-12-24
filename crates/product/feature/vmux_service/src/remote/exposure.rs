use bevy_ecs::prelude::Component;

use crate::RemotePaths;
use crate::storage::file::RemoteFs;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct RemoteExposure(pub bool);

impl RemoteExposure {
    pub fn current() -> Self {
        Self::read(&RemotePaths::current().state())
    }

    fn read(path: &std::path::Path) -> Self {
        Self(RemoteFs::read_to_string(path).is_ok_and(|state| state.trim() == "enabled"))
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn reads_exposure_marker() {
        let directory = TestTempDir::new("vmux-svc-exposure").unwrap();
        let path = directory.join("remote-state");
        assert!(!RemoteExposure::read(&path).0);
        directory.write_file("remote-state", b"disabled\n").unwrap();
        assert!(!RemoteExposure::read(&path).0);
        directory.write_file("remote-state", b"enabled\n").unwrap();
        assert!(RemoteExposure::read(&path).0);
    }
}
