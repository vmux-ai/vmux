use super::download::{PACKAGE_MAX_BYTES, RemoteArtifact};
use super::package_path::{PackageName, PackagePath, Sha256Digest};
use super::target::Asset;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vmux_ecs::event::InstallPhase;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::temporary::{CloseTemporary, CreateTemporary};
use vmux_ecs::event::LspInstallProgress;
use vmux_job::JobPlugin;

use super::activation;
use super::install_io::{
    Download, Extract, Link, MakeExecutable, Prepare, Transferred, WriteReceipt,
};
use super::purl::Purl;
use super::store::{PackageStore, Receipt};

mod acquire;
mod finalize;
mod staging;
#[cfg(test)]
mod tests;

pub(super) struct InstallPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct InstallSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum InstallStage {
    Staging,
    Acquire,
    Finalize,
}

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_tool::io::ObservationIoPlugin>() {
            app.add_plugins(vmux_tool::io::ObservationIoPlugin);
        }
        if !app.is_plugin_added::<activation::PackageActivationPlugin>() {
            app.add_plugins(activation::PackageActivationPlugin);
        }
        if !app.is_plugin_added::<JobPlugin<CreateTemporary>>() {
            app.add_plugins(JobPlugin::<CreateTemporary>::default());
        }
        if !app.is_plugin_added::<JobPlugin<CloseTemporary>>() {
            app.add_plugins(JobPlugin::<CloseTemporary>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Prepare>>() {
            app.add_plugins(JobPlugin::<Prepare>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Download>>() {
            app.add_plugins(JobPlugin::<Download>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Extract>>() {
            app.add_plugins(JobPlugin::<Extract>::default());
        }
        if !app.is_plugin_added::<JobPlugin<MakeExecutable>>() {
            app.add_plugins(JobPlugin::<MakeExecutable>::default());
        }
        if !app.is_plugin_added::<JobPlugin<WriteReceipt>>() {
            app.add_plugins(JobPlugin::<WriteReceipt>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Link>>() {
            app.add_plugins(JobPlugin::<Link>::default());
        }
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
                staging::StagingPlugin,
                acquire::AcquirePlugin,
                finalize::FinalizePlugin,
            ));
    }
}

#[derive(Component)]
pub(super) struct Request {
    pub package: Entity,
    pub store: PackageStore,
}

#[derive(Component)]
pub(super) struct Completed(pub Result<Receipt, String>);

#[derive(Component)]
pub(super) struct Released;

#[derive(Message)]
pub(super) struct Retry {
    pub entity: Entity,
}

#[derive(Component)]
pub(super) struct Progress(pub LspInstallProgress);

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

impl ReleaseAsset {
    fn artifact(&self) -> Result<RemoteArtifact, String> {
        let size = self.size.ok_or("GitHub release asset size missing")?;
        if size > PACKAGE_MAX_BYTES {
            return Err("GitHub release asset exceeds size limit".into());
        }
        let digest = self
            .digest
            .as_deref()
            .ok_or("GitHub release asset digest missing")?;
        let url = self
            .browser_download_url
            .as_deref()
            .ok_or("GitHub release asset URL missing")?;
        Ok(RemoteArtifact::new(url, Sha256Digest::parse(digest)?))
    }
}

#[derive(Component)]
struct Downloading(crossbeam_channel::Receiver<Transferred>);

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

struct SourceOps<'a>(&'a Source);

impl SourceOps<'_> {
    fn progress(
        &self,
        phase: InstallPhase,
        pct: Option<u8>,
        message: impl Into<String>,
    ) -> Progress {
        Progress(LspInstallProgress {
            name: self.0.name.as_str().into(),
            phase,
            pct,
            message: message.into(),
        })
    }

    fn release_url(&self) -> Result<String, String> {
        let owner = self
            .0
            .purl
            .namespace
            .as_deref()
            .ok_or("github purl missing owner")?;
        let tag = self
            .0
            .purl
            .version
            .as_deref()
            .ok_or("github purl missing version")?;
        let mut endpoint =
            url::Url::parse("https://api.github.com").map_err(|error| error.to_string())?;
        endpoint
            .path_segments_mut()
            .map_err(|_| "invalid GitHub API base URL")?
            .extend(["repos", owner, &self.0.purl.name, "releases", "tags", tag]);
        Ok(endpoint.to_string())
    }
}
