use std::fmt;

use bevy_app::{App, Plugin, Startup};
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::{BinEvent, PageReady, UiEvent};
use vmux_ecs::{EffectiveStartupUrl, Ready};

use crate::manifest::{
    FeatureManifest, FeatureManifestOwner, FeatureManifestSource, FeaturePlugin,
};

pub struct FeatureHostPlugin {
    contract: Contract,
    package: Package,
}

impl FeatureHostPlugin {
    pub fn new(contract: Contract, package: Package) -> Self {
        Self { contract, package }
    }
}

impl Plugin for FeatureHostPlugin {
    fn build(&self, app: &mut App) {
        assert!(
            !app.world().contains_resource::<Contract>(),
            "web host contract is already selected"
        );
        app.insert_resource(self.contract.clone())
            .add_plugins(FeaturePlugin::<Namespace>::from_manifest(
                self.package.manifest.clone(),
            ))
            .add_observer(validate)
            .add_message::<HostedApplicationReady>()
            .add_systems(Startup, publish);
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<FeatureManifestOwner<Namespace>>>()
            .single(world)
            .expect("one web application manifest");
        world.entity_mut(entity).insert((
            HostedApplication,
            Header {
                schema_version: self.package.schema_version,
                sdk_revision: self.package.sdk_revision.clone(),
                entry: self.package.entry.clone(),
            },
        ));
    }

    fn finish(&self, app: &mut App) {
        let world = app.world_mut();
        let entity = world
            .query_filtered::<Entity, With<HostedApplication>>()
            .single(world)
            .expect("one web application");
        world.trigger(Validate { entity });
        world.flush();
        if let Some(failure) = world.get::<Failure>(entity) {
            panic!("invalid prebuilt host package: {}", failure.0);
        }
        assert!(
            world.get::<Ready>(entity).is_some(),
            "web package validation must finish"
        );
    }
}

#[derive(Clone, Debug, Resource)]
pub struct Contract {
    pub sdk_revision: String,
    events: Vec<String>,
}

impl Contract {
    pub fn new(sdk_revision: impl Into<String>) -> Self {
        Self {
            sdk_revision: sdk_revision.into(),
            events: vec![PageReady::PERMISSION.into()],
        }
    }

    pub fn event<T: UiEvent>(mut self) -> Self {
        if !self.events.iter().any(|event| event == T::PERMISSION) {
            self.events.push(T::PERMISSION.into());
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostingPackageError {
    TooLarge,
    InvalidRon(String),
}

impl fmt::Display for HostingPackageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => formatter.write_str("web application package exceeds 1 MiB"),
            Self::InvalidRon(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for HostingPackageError {}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub schema_version: u16,
    pub sdk_revision: String,
    pub entry: String,
    pub manifest: FeatureManifest,
}

impl Package {
    pub fn try_parse(source: &str) -> Result<Self, HostingPackageError> {
        if source.len() > 1024 * 1024 {
            return Err(HostingPackageError::TooLarge);
        }
        ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(source)
            .map_err(|error| HostingPackageError::InvalidRon(error.to_string()))
    }
}

#[derive(Component)]
pub struct HostedApplication;

#[derive(Message, Clone, Copy)]
pub struct HostedApplicationReady {
    pub entity: Entity,
}

struct Namespace;

impl FeatureManifestSource for Namespace {
    const SOURCE: &'static str = "()";

    fn cache() -> &'static std::sync::OnceLock<FeatureManifest> {
        static CACHE: std::sync::OnceLock<FeatureManifest> = std::sync::OnceLock::new();
        &CACHE
    }
}

#[derive(Component)]
struct Header {
    schema_version: u16,
    sdk_revision: String,
    entry: String,
}

#[derive(EntityEvent)]
struct Validate {
    entity: Entity,
}

#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct Published;

fn validate(
    event: On<Validate>,
    contract: Res<Contract>,
    packages: Query<(&Header, &FeatureManifest), With<HostedApplication>>,
    mut commands: Commands,
) {
    let Ok((header, manifest)) = packages.get(event.entity) else {
        return;
    };
    let mut entity = commands.entity(event.entity);
    entity.remove::<Header>();
    if header.schema_version != 1 {
        entity.insert(Failure(format!(
            "unsupported package schema {}",
            header.schema_version
        )));
        return;
    }
    for revision in [&header.sdk_revision, &contract.sdk_revision] {
        if revision.len() != 40 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            entity.insert(Failure(
                "host and package need an immutable Git revision".into(),
            ));
            return;
        }
    }
    if header.sdk_revision != contract.sdk_revision {
        entity.insert(Failure(
            "package SDK revision does not match the host".into(),
        ));
        return;
    }
    let Some(metadata) = manifest.metadata.as_ref() else {
        entity.insert(Failure("package needs feature metadata".into()));
        return;
    };
    if !metadata.provides.is_empty()
        || manifest.root
        || !manifest.flags.is_empty()
        || !manifest.auth_providers.is_empty()
        || !manifest.commands.is_empty()
        || !manifest.tools.is_empty()
        || manifest.cli.is_some()
        || !manifest.mcp_servers.is_empty()
        || !manifest.command_bar.is_empty()
        || !manifest.search_engines.is_empty()
        || !manifest.tool_providers.is_empty()
    {
        entity.insert(Failure(
            "native contributions must come from linked feature plugins".into(),
        ));
        return;
    }
    let mut entry = false;
    for page in &manifest.pages {
        let url = match url::Url::parse(&page.url) {
            Ok(url) => url,
            Err(error) => {
                entity.insert(Failure(error.to_string()));
                return;
            }
        };
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            entity.insert(Failure(
                "web package pages need credential-free HTTP(S) URLs".into(),
            ));
            return;
        }
        if !page.asset_host.is_empty() || !page.replaces_command.is_empty() {
            entity.insert(Failure(
                "web package cannot claim embedded asset hosts or native command replacements"
                    .into(),
            ));
            return;
        }
        if page.url == header.entry && page.startup {
            entry = true;
        } else if page.startup {
            entity.insert(Failure("web package has an unexpected startup page".into()));
            return;
        }
        for permission in &page.permissions {
            if !contract.events.contains(permission) {
                entity.insert(Failure(format!(
                    "host does not provide page event {permission}"
                )));
                return;
            }
        }
    }
    if !entry {
        entity.insert(Failure(
            "package entry must name its declared startup page".into(),
        ));
        return;
    }
    entity.insert((Ready, EffectiveStartupUrl(header.entry.clone())));
}

type Applications<'w, 's> =
    Query<'w, 's, Entity, (With<HostedApplication>, With<Ready>, Without<Published>)>;

fn publish(
    applications: Applications,
    mut ready: MessageWriter<HostedApplicationReady>,
    mut commands: Commands,
) {
    for entity in &applications {
        ready.write(HostedApplicationReady { entity });
        commands.entity(entity).insert(Published);
    }
}
