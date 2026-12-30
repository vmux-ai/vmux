use std::path::Path;

use bevy_ecs::prelude::Component;

use crate::storage::file::RemoteFileText;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub struct RemoteExposure(pub bool);

impl From<&Path> for RemoteExposure {
    fn from(path: &Path) -> Self {
        Self(RemoteFileText::try_from(path).is_ok_and(|state| state.0.trim() == "enabled"))
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn reads_exposure_marker() {
        let directory = TempDir::new("vmux-svc-exposure").unwrap();
        let path = directory.join("remote-state");
        assert!(!RemoteExposure::from(path.as_path()).0);
        directory.write_file("remote-state", b"disabled\n").unwrap();
        assert!(!RemoteExposure::from(path.as_path()).0);
        directory.write_file("remote-state", b"enabled\n").unwrap();
        assert!(RemoteExposure::from(path.as_path()).0);
    }
}
