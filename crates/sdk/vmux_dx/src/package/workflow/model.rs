use std::error::Error;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use serde_json::Value;

use super::state::Phase;
use crate::Result;
use crate::environment::Environment;
use crate::product::ProductMetadata;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;

#[derive(EntityEvent)]
pub(crate) struct Requested<T: Component> {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub input: T,
}

#[derive(Component, Clone)]
pub(crate) struct Binaries;

#[derive(Component, Clone)]
pub(crate) struct Before {
    pub app: PathBuf,
    pub format: OsString,
    pub force: bool,
}

#[derive(Component, Clone)]
pub(crate) struct Desktop {
    pub profile: String,
}

#[derive(Component)]
pub(super) struct Fast(pub(super) bool);

#[derive(Component)]
pub(super) struct Manifest(pub(super) toml::Table);

pub(super) struct PackagerConfig(pub(super) Value);

impl TryFrom<(&Manifest, &ProductMetadata)> for PackagerConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((manifest, product): (&Manifest, &ProductMetadata)) -> Result<Self> {
        let metadata = manifest
            .0
            .get("package")
            .and_then(|value| value.get("metadata"))
            .and_then(|value| value.get("packager"))
            .ok_or("Missing packaging configuration")?;
        let mut config = serde_json::to_value(metadata)?;
        config["icons"] = serde_json::json!([product.value("VMUX_HOST_ICON")]);
        config["dmg"]["background"] = product.value("VMUX_HOST_DMG_BACKGROUND").into();
        config["macos"]["entitlements"] = product.value("VMUX_HOST_ENTITLEMENTS").into();
        config["macos"]["info-plist-path"] = product.value("VMUX_HOST_USAGE_DESCRIPTIONS").into();
        for binary in config["binaries"]
            .as_array_mut()
            .ok_or("Missing packaging binaries")?
        {
            if binary["path"] == "Vmux Service" {
                binary["path"] = product.value("VMUX_HOST_SERVICE_NAME").into();
            }
        }
        config["before-packaging-command"] = "\"$VMUX_DX_BIN\" internal package-binaries".into();
        config["before-each-package-command"] = "\"$VMUX_DX_BIN\" internal before-package".into();
        Ok(Self(config))
    }
}

#[derive(Component)]
pub(super) struct Version(pub(super) String);

#[derive(Component)]
pub(super) struct Title(pub(super) String);

#[derive(Component)]
pub(super) struct Staging(pub(super) Arc<Temporary>);

#[derive(Component)]
pub(super) struct SigningDirectory(pub(super) Arc<Temporary>);

#[derive(Component)]
pub(super) struct Keychain(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct OriginalKeychain(pub(super) OsString);

#[derive(Component)]
pub(super) struct GuardRef(pub(super) Entity);

#[derive(Component)]
#[require(CleanupPhase)]
pub(super) struct KeychainScope {
    pub(super) owner: Entity,
    pub(super) context: Entity,
    pub(super) attempt: u64,
    pub(super) directory: PathBuf,
    pub(super) environment: Environment,
    pub(super) lease: Option<Arc<TargetLock>>,
}

#[derive(Component)]
pub(super) struct ReleaseKeychain;

#[derive(Component)]
pub(super) struct GuardIo(pub(super) Entity);

#[derive(Component)]
pub(super) struct Witness {
    pub(super) owner: Entity,
    pub(super) context: Entity,
}

#[derive(Component)]
pub(super) struct Password(pub(super) String);

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum CleanupPhase {
    #[default]
    Start,
    Restore,
    Delete,
    Done,
}

#[derive(Component)]
pub(super) struct Published(pub(super) Entity);

#[derive(Component)]
pub(super) struct Observation(pub(super) Entity);

#[derive(Component)]
pub(super) struct CertificateDirectory(pub(super) Arc<Temporary>);

#[derive(Component)]
pub(super) struct Bundle(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Framework(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct SignTarget;

#[derive(Component)]
pub(super) struct Signed;

#[derive(Component)]
pub(super) struct Mach;

#[derive(Component)]
pub(super) struct Signing;

#[derive(Component)]
pub(super) struct Identifier(pub(super) Option<String>);

#[derive(Component, Clone)]
pub(crate) struct Verify {
    pub app: PathBuf,
}

#[derive(Component, Clone)]
pub(crate) struct Web {
    pub directory: PathBuf,
}

#[derive(Component)]
#[require(Phase)]
pub(super) struct Scope {
    pub(super) context: Entity,
    pub(super) attempt: u64,
}
