use std::env;
use std::io;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use tokio::net::UnixStream;
use vmux_transport::service_peer::{CodeRequirement, LocalPeer};

use crate::platform::EffectiveUid;
use crate::storage::file::BundleFileText;

#[derive(Component)]
pub struct TrustedDesktop {
    pub(super) requirement: Option<CodeRequirement>,
    pub(super) uid: u32,
}

impl TrustedDesktop {
    pub const DEFAULT_FALLBACK_EXECUTABLE: &'static str = "vmux_desktop";
}

impl TryFrom<&Path> for TrustedDesktop {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Ok(Self {
            requirement: Some(CodeRequirement::try_from(path)?),
            uid: EffectiveUid::from(()).0,
        })
    }
}

impl Default for TrustedDesktop {
    fn default() -> Self {
        let mut policy = Self {
            requirement: None,
            uid: EffectiveUid::from(()).0,
        };
        let Ok(exe) = env::current_exe() else {
            return policy;
        };
        let mut application = None;
        for parent in exe.ancestors() {
            if parent
                .extension()
                .is_some_and(|extension| extension == "app")
            {
                application = Some(parent);
            }
        }
        let Some(application) = application else {
            return policy;
        };
        let desktop = BundleExecutable::from(application).0;
        if let Ok(requirement) = CodeRequirement::try_from(desktop.as_path()) {
            policy.requirement = Some(requirement);
        }
        policy
    }
}

struct BundleExecutable(PathBuf);

impl From<(&Path, &str)> for BundleExecutable {
    fn from((bundle, fallback_executable): (&Path, &str)) -> Self {
        let executable = BundleFileText::try_from(bundle.join("Contents/Info.plist").as_path())
            .ok()
            .and_then(|plist| {
                let after_key = plist.0.split_once("<key>CFBundleExecutable</key>")?.1;
                let after_open = after_key.split_once("<string>")?.1;
                let value = after_open.split_once("</string>")?.0.trim();
                let valid = !value.is_empty()
                    && !value.contains('/')
                    && !value.contains('\\')
                    && value != "."
                    && value != "..";
                valid.then(|| value.to_owned())
            })
            .unwrap_or_else(|| fallback_executable.to_string());
        Self(bundle.join("Contents/MacOS").join(executable))
    }
}

impl From<&Path> for BundleExecutable {
    fn from(bundle: &Path) -> Self {
        Self::from((bundle, TrustedDesktop::DEFAULT_FALLBACK_EXECUTABLE))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(super) struct ClientPeer(pub(super) LocalPeer);

#[derive(Component)]
pub(super) struct DesktopPeer;

#[derive(Component)]
pub(super) struct PendingClient(pub(super) Option<UnixStream>);

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;

    use super::BundleExecutable;

    #[test]
    fn parse_plist_executable_reads_custom_name_and_rejects_traversal() {
        let root = env::temp_dir().join(format!("vmux-bundle-test-{}", uuid::Uuid::new_v4()));
        let custom = root.join("custom.app");
        fs::create_dir_all(custom.join("Contents")).unwrap();
        fs::write(
            custom.join("Contents/Info.plist"),
            r#"<plist><dict><key>CFBundleExecutable</key><string>atlas_desktop</string></dict></plist>"#,
        )
        .unwrap();
        assert_eq!(
            BundleExecutable::from(custom.as_path()).0,
            custom.join("Contents/MacOS/atlas_desktop")
        );

        let traversal = root.join("traversal.app");
        fs::create_dir_all(traversal.join("Contents")).unwrap();
        fs::write(
            traversal.join("Contents/Info.plist"),
            r#"<plist><dict><key>CFBundleExecutable</key><string>../evil</string></dict></plist>"#,
        )
        .unwrap();
        assert_eq!(
            BundleExecutable::from(traversal.as_path()).0,
            traversal.join("Contents/MacOS/vmux_desktop")
        );
        let _ = fs::remove_dir_all(&root);
    }
}
