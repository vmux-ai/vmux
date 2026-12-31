use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use bevy_ecs::prelude::Component;

use vmux_profile::{Product, ServicePaths};

use crate::storage::file::{CanonicalRemotePath, RemoteFileMetadata};
use crate::storage::service::{ServiceFs, ServiceWriteFn};

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct DaemonBinary(pub PathBuf);

impl From<&Path> for DaemonBinary {
    fn from(exe: &Path) -> Self {
        let filename = exe.file_name().and_then(|name| name.to_str());
        if filename == Some("vmux_service") || filename == Some(Product::SERVICE_NAME) {
            return Self(exe.to_path_buf());
        }

        if let Ok(bundle) = super::bundle::AppBundle::try_from(exe) {
            return Self(
                bundle
                    .0
                    .join("Contents")
                    .join("Library")
                    .join("LoginItems")
                    .join(Product::SERVICE_BUNDLE)
                    .join("Contents")
                    .join("MacOS")
                    .join(Product::SERVICE_NAME),
            );
        }

        let mut path = exe.to_path_buf();
        path.pop();
        path.push("vmux_service");
        Self(path)
    }
}

impl TryFrom<()> for DaemonBinary {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        Ok(Self::from(env::current_exe()?.as_path()))
    }
}

#[derive(Clone, Debug, Eq)]
pub struct DaemonIdentity(String);

impl PartialEq for DaemonIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.trim() == other.0.trim()
    }
}

impl From<&str> for DaemonIdentity {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}

impl AsRef<str> for DaemonIdentity {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&Path> for DaemonIdentity {
    type Error = io::Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let path = CanonicalRemotePath::try_from(path)?.0;
        let metadata = RemoteFileMetadata::try_from(path.as_path())?.0;
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        Ok(Self(format!(
            "{}\n{}\n{modified}",
            path.display(),
            metadata.len()
        )))
    }
}

impl TryFrom<&DaemonIdentity> for () {
    type Error = io::Error;

    fn try_from(identity: &DaemonIdentity) -> io::Result<Self> {
        ServiceWriteFn::from(ServiceFs(&ServicePaths::current().identity()))(
            identity.as_ref().as_bytes(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn executable_identity_changes_when_file_changes() {
        let dir = TempDir::new("vmux-svc-identity").unwrap();
        let path = dir.write_file("binary", b"old").unwrap();
        let old_identity = DaemonIdentity::try_from(path.as_path()).expect("old identity");

        thread::sleep(Duration::from_millis(2));
        dir.write_file("binary", b"newer").unwrap();
        let new_identity = DaemonIdentity::try_from(path.as_path()).expect("new identity");

        assert_ne!(old_identity, new_identity);
    }

    #[test]
    fn bundled_main_app_resolves_named_service_app_executable() {
        let exe = PathBuf::from("/Applications/Vmux.app/Contents/MacOS/Vmux");

        assert_eq!(
            DaemonBinary::from(exe.as_path()).0.as_path(),
            Path::new(
                "/Applications/Vmux.app/Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service"
            )
        );
    }

    #[test]
    fn bundled_service_app_resolves_to_self() {
        let exe = PathBuf::from(
            "/Applications/Vmux.app/Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service",
        );

        assert_eq!(DaemonBinary::from(exe.as_path()).0, exe);
    }

    #[test]
    fn unbundled_debug_app_resolves_legacy_service_binary() {
        let exe = PathBuf::from("/Users/x/repo/target/debug/vmux_desktop");

        assert_eq!(
            DaemonBinary::from(exe.as_path()).0.as_path(),
            Path::new("/Users/x/repo/target/debug/vmux_service")
        );
    }

    #[test]
    fn service_identity_match_requires_exact_record() {
        assert_eq!(
            DaemonIdentity::from("a\n1\n2\n"),
            DaemonIdentity::from("a\n1\n2")
        );
        assert_ne!(
            DaemonIdentity::from("a\n1\n2"),
            DaemonIdentity::from("a\n1\n3")
        );
    }
}
