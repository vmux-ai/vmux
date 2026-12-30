use super::download::{PACKAGE_MAX_BYTES, RemoteArtifact};
use super::package_path::{PackageName, PackagePath, Sha256Digest};
use super::target::Asset;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vmux_api::lsp::{InstallPhase, LspInstallProgress};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::AsyncChannel;
use vmux_os::installer::install_io::InstallIoPlugin;
use vmux_os::installer::temporary::TemporaryIoPlugin;

use super::activation;
use super::install_io::Transferred;
use super::purl::Purl;
use super::store::{PackageStore, Receipt};

mod acquire;
mod finalize;
mod staging;
#[cfg(test)]
mod tests;

pub struct InstallPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstallSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InstallStage {
    Staging,
    Acquire,
    Finalize,
}

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Retry>()
            .configure_sets(
                Update,
                (
                    InstallStage::Staging,
                    InstallStage::Acquire,
                    InstallStage::Finalize,
                )
                    .chain()
                    .in_set(InstallSet)
                    .before(activation::ActivationSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_plugins((
                activation::PackageActivationPlugin,
                TemporaryIoPlugin,
                InstallIoPlugin,
                staging::StagingPlugin,
                acquire::AcquirePlugin,
                finalize::FinalizePlugin,
            ));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_tool::io::ObservationIoPlugin>(),
            "InstallPlugin requires vmux_tool::io::ObservationIoPlugin"
        );
    }
}

#[derive(Component)]
pub struct PendingInstall {
    pub package: Entity,
    pub store: PackageStore,
}

#[derive(Component)]
pub struct Completed(pub Result<Receipt, String>);

#[derive(Component)]
pub struct Released;

#[derive(Message)]
pub struct Retry {
    pub entity: Entity,
}

#[derive(Component)]
pub struct Progress(pub LspInstallProgress);

impl From<(&Source, InstallPhase, Option<u8>, &str)> for Progress {
    fn from((source, phase, pct, message): (&Source, InstallPhase, Option<u8>, &str)) -> Self {
        Self(LspInstallProgress {
            name: source.name.as_ref().into(),
            phase,
            pct,
            message: message.into(),
        })
    }
}

#[derive(Component)]
struct Source {
    name: PackageName,
    id: String,
    purl: Purl,
    assets: Vec<Asset>,
    bin: BTreeMap<PackageName, String>,
}

#[derive(Component, Clone)]
pub(super) struct Lease(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ConfigurationPending;

#[derive(Component)]
struct SelectedAsset {
    asset: Asset,
    binary: PackagePath,
}

#[derive(Component)]
struct Creating;

#[derive(Component)]
struct Preparing;

#[derive(Component)]
struct Resolving;

#[derive(Component, serde::Deserialize)]
struct ReleaseMetadata {
    assets: Vec<ReleaseAsset>,
}

#[derive(serde::Deserialize)]
struct ReleaseAsset {
    name: String,
    size: Option<u64>,
    digest: Option<String>,
    browser_download_url: Option<String>,
}

impl TryFrom<&ReleaseAsset> for RemoteArtifact {
    type Error = String;

    fn try_from(asset: &ReleaseAsset) -> Result<Self, Self::Error> {
        let size = asset.size.ok_or("GitHub release asset size missing")?;
        if size > PACKAGE_MAX_BYTES {
            return Err("GitHub release asset exceeds size limit".into());
        }
        let digest = asset
            .digest
            .as_deref()
            .ok_or("GitHub release asset digest missing")?;
        let url = asset
            .browser_download_url
            .as_deref()
            .ok_or("GitHub release asset URL missing")?;
        Ok(Self {
            url: url.into(),
            sha256: Sha256Digest::try_from(digest).map_err(|error| error.to_string())?,
        })
    }
}

#[derive(Component)]
struct Downloading(AsyncChannel<Transferred>);

#[derive(Component)]
struct Extracting;

#[derive(Component)]
struct Toolchain;

#[derive(Component)]
struct Executing;

#[derive(Component)]
struct Venv;

#[derive(Component)]
struct Files;

#[derive(Component)]
struct ExecutableFor(Entity);

#[derive(Component)]
struct Writing;

#[derive(Component)]
struct Activating(Entity);

#[derive(Component)]
struct Linking;

#[derive(Component)]
struct LinkFor(Entity);

#[derive(Component)]
struct Outcome(Result<Receipt, String>);

#[derive(Component)]
struct CleanupFor(Entity);

#[derive(Component)]
struct CleanupFailed;

#[derive(Component)]
struct RetriedCleanup;

struct ReleaseUrl(String);

impl TryFrom<&Source> for ReleaseUrl {
    type Error = String;

    fn try_from(source: &Source) -> Result<Self, Self::Error> {
        let owner = source
            .purl
            .namespace
            .as_deref()
            .ok_or("github purl missing owner")?;
        let tag = source
            .purl
            .version
            .as_deref()
            .ok_or("github purl missing version")?;
        let mut endpoint =
            url::Url::parse("https://api.github.com").map_err(|error| error.to_string())?;
        endpoint
            .path_segments_mut()
            .map_err(|_| "invalid GitHub API base URL")?
            .extend(["repos", owner, &source.purl.name, "releases", "tags", tag]);
        Ok(Self(endpoint.to_string()))
    }
}
