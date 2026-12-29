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
    pub fn for_binary(path: &Path) -> io::Result<Self> {
        Ok(Self {
            requirement: Some(CodeRequirement::for_binary(path)?),
            uid: EffectiveUid::from(()).0,
        })
    }

    pub(super) fn current() -> Self {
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
        let desktop = BundleExecutable(application).resolve();
        if let Ok(requirement) = CodeRequirement::for_binary(&desktop) {
            policy.requirement = Some(requirement);
        }
        policy
    }
}

struct BundleExecutable<'a>(&'a Path);

impl BundleExecutable<'_> {
    fn resolve(&self) -> PathBuf {
        let executable = BundleFileText::try_from(self.0.join("Contents/Info.plist").as_path())
            .ok()
            .and_then(|plist| Self::parse_plist_executable(&plist.0).map(str::to_owned))
            .unwrap_or_else(|| "vmux_desktop".to_string());
        self.0.join("Contents/MacOS").join(executable)
    }

    fn parse_plist_executable(plist: &str) -> Option<&str> {
        let key_tag = "<key>CFBundleExecutable</key>";
        let after_key = plist.split_once(key_tag)?.1;
        let after_open = after_key.split_once("<string>")?.1;
        let value = after_open.split_once("</string>")?.0.trim();
        let valid = !value.is_empty()
            && !value.contains('/')
            && !value.contains('\\')
            && value != "."
            && value != "..";
        valid.then_some(value)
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
    use super::BundleExecutable;

    #[test]
    fn parse_plist_executable_reads_custom_name_and_rejects_traversal() {
        let xml = r#"<plist><dict><key>CFBundleExecutable</key><string>atlas_desktop</string></dict></plist>"#;
        assert_eq!(
            BundleExecutable::parse_plist_executable(xml),
            Some("atlas_desktop")
        );

        let traversal =
            r#"<plist><dict><key>CFBundleExecutable</key><string>../evil</string></dict></plist>"#;
        assert_eq!(BundleExecutable::parse_plist_executable(traversal), None);
    }
}
