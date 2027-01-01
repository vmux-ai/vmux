use std::collections::HashMap;
use std::path::PathBuf;
use std::str;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use serde_json::Value;
use vmux_ecs::{
    OperationBundle, OperationRetained, OperationState, OperationTarget, ToolOperationSet,
};
use vmux_job::{WorkerTaskFailed, WorkerTaskRunning};
use vmux_os::installer::http::{Authorization, EnvAuthorizationRequest, Get, GetOutcome};
use vmux_profile::{ActiveProfile, Paths, ProfileDirectories};
use vmux_tool::io::{ReadFile, ReadFileOutcome, WriteFile, WriteFileOutcome};

use super::catalog::{CatalogReady, Package};
use super::catalog_archive::{
    CatalogArchivePlugin, DecodeArchive, DecodeArchiveOutcome, RegistryBytes,
};
use super::package_path::Sha256Digest;
use super::store::{PackageLayout, PackageStore};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CatalogPhase {
    Schedule,
    Fetch,
    Persist,
}

pub(super) struct CatalogRuntimePlugin;

impl Plugin for CatalogRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CatalogArchivePlugin)
            .add_message::<RefreshRequest>()
            .add_systems(Startup, spawn)
            .add_systems(PostUpdate, (wake, restart.after(vmux_job::JobSet::Cleanup)))
            .configure_sets(
                Update,
                (
                    CatalogPhase::Schedule,
                    CatalogPhase::Fetch,
                    CatalogPhase::Persist,
                )
                    .chain()
                    .after(ToolOperationSet::Observe)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(
                Update,
                (
                    (request, retire, start)
                        .chain()
                        .in_set(CatalogPhase::Schedule),
                    (cached, release, archive)
                        .chain()
                        .in_set(CatalogPhase::Fetch),
                    (decoded, written, publish)
                        .chain()
                        .in_set(CatalogPhase::Persist),
                ),
            );
    }
}

#[derive(Message)]
pub(super) struct RefreshRequest;

#[derive(Component)]
pub(super) struct Catalog {
    pub(super) revision: u64,
    pub(super) loading: bool,
    pub(super) ready: bool,
    requested: bool,
    refresh: bool,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            revision: 0,
            loading: false,
            ready: false,
            requested: true,
            refresh: false,
        }
    }
}

#[derive(Component)]
pub(super) struct Source {
    pub(super) cache: PathBuf,
    pub(super) profile: Option<Entity>,
    pub(super) authorization: Option<Authorization>,
}

#[derive(Component)]
struct Restart;
#[derive(Component)]
struct Reading;
#[derive(Component)]
struct Release;
#[derive(Component)]
struct Archive {
    sha256: Sha256Digest,
}
#[derive(Component)]
struct Decoding;
#[derive(Component)]
struct Writing;
#[derive(Component)]
struct Received(Option<Vec<u8>>);

fn spawn(existing: Query<Entity, With<Catalog>>, mut commands: Commands) {
    if !existing.is_empty() {
        return;
    }
    commands.spawn((
        Name::new("LSP catalog"),
        Catalog::default(),
        OperationBundle::named("lsp.catalog"),
        OperationRetained,
    ));
}

fn request(
    mut requests: PopulatedMessageReader<RefreshRequest>,
    mut catalogs: Query<&mut Catalog>,
) {
    requests.clear();
    for mut catalog in &mut catalogs {
        if !catalog.loading {
            catalog.requested = true;
            catalog.refresh = true;
        }
    }
}

fn restart(requests: Populated<Entity, With<Restart>>, mut commands: Commands) {
    for entity in &requests {
        commands.entity(entity).remove::<Restart>();
    }
}

fn wake(_changes: Populated<Entity, Changed<Catalog>>, If(wake): If<Res<vmux_ecs::JobWake>>) {
    wake.0.wake_by_ref();
}

fn retire(
    mut catalogs: Query<(
        Entity,
        &mut Catalog,
        &Source,
        &mut OperationState,
        Has<WorkerTaskRunning<DecodeArchiveOutcome>>,
    )>,
    profiles: Query<(Entity, &ProfileDirectories), With<ActiveProfile>>,
    native: Query<&OperationTarget>,
    mut commands: Commands,
) {
    let profile = profiles.single().ok();
    let cache = PackageLayout::from(&PackageStore::from(
        profile
            .map(|(_, paths)| paths.0.data.join("lsp"))
            .unwrap_or_else(|| Paths::from(()).data.join("lsp")),
    ))
    .catalog_path;
    for (entity, mut catalog, source, mut state, decoding) in &mut catalogs {
        if source.cache == cache && source.profile == profile.map(|(entity, _)| entity) {
            continue;
        }
        *state = OperationState::Canceled;
        if decoding || native.iter().any(|target| target.entity() == entity) {
            continue;
        }
        catalog.loading = false;
        catalog.ready = false;
        catalog.requested = true;
        commands
            .entity(entity)
            .remove::<(
                Source,
                Reading,
                Release,
                Archive,
                Decoding,
                DecodeArchive,
                DecodeArchiveOutcome,
                WorkerTaskFailed<DecodeArchiveOutcome>,
                Writing,
                Received,
            )>()
            .insert(Restart);
    }
}

fn start(
    mut catalogs: Query<
        (Entity, &mut Catalog),
        (
            Without<Restart>,
            Without<Reading>,
            Without<Release>,
            Without<Archive>,
            Without<Decoding>,
            Without<Writing>,
            Without<Received>,
        ),
    >,
    profiles: Query<(Entity, &ProfileDirectories), With<ActiveProfile>>,
    mut commands: Commands,
) {
    let profile = profiles.single().ok();
    let cache = PackageLayout::from(&PackageStore::from(
        profile
            .map(|(_, paths)| paths.0.data.join("lsp"))
            .unwrap_or_else(|| Paths::from(()).data.join("lsp")),
    ))
    .catalog_path;
    for (entity, mut catalog) in &mut catalogs {
        if !catalog.requested || catalog.loading {
            continue;
        }
        catalog.loading = true;
        catalog.requested = false;
        let authorization = Option::<Authorization>::try_from(EnvAuthorizationRequest {
            variable: "GITHUB_TOKEN",
            origin: "https://api.github.com",
        })
        .expect("GitHub API origin is valid");
        commands.entity(entity).insert((
            OperationState::Running,
            Source {
                cache: cache.clone(),
                profile: profile.map(|(entity, _)| entity),
                authorization: authorization.clone(),
            },
        ));
        if catalog.refresh {
            commands.entity(entity).insert((
                Release,
                Get {
                    url: "https://api.github.com/repos/mason-org/mason-registry/releases/latest"
                        .into(),
                    limit: 4 * 1024 * 1024,
                    authorization: authorization.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert((
                Reading,
                ReadFile {
                    path: cache.clone(),
                    limit: 32 * 1024 * 1024,
                },
            ));
        }
    }
}

#[derive(QueryFilter)]
struct OutcomeFilter<Out: Component> {
    _outcome: Or<(With<Out>, With<WorkerTaskFailed<Out>>)>,
}

fn cached(
    requests: Populated<
        ((Entity, &Source, &OperationState), Option<&ReadFileOutcome>),
        (With<Reading>, OutcomeFilter<ReadFileOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, source, state), outcome) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Reading, ReadFileOutcome, WorkerTaskFailed<ReadFileOutcome>)>();
        let bytes = match outcome {
            Some(ReadFileOutcome(Ok(bytes))) => bytes.0.as_ref(),
            _ => None,
        };
        if let Some(bytes) = bytes
            && str::from_utf8(bytes)
                .ok()
                .and_then(|text| {
                    Vec::<Package>::try_from(crate::catalog::PackageCatalog(text)).ok()
                })
                .is_some()
        {
            commands
                .entity(entity)
                .insert(Received(Some(bytes.clone())));
        } else {
            commands.entity(entity).insert((
                Release,
                Get {
                    url: "https://api.github.com/repos/mason-org/mason-registry/releases/latest"
                        .into(),
                    limit: 4 * 1024 * 1024,
                    authorization: source.authorization.clone(),
                },
            ));
        }
    }
}

fn release(
    requests: Populated<
        ((Entity, &OperationState), Option<&GetOutcome>),
        (With<Release>, OutcomeFilter<GetOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, state), outcome) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Release, GetOutcome, WorkerTaskFailed<GetOutcome>)>();
        let document = match outcome {
            Some(GetOutcome(Ok(bytes))) => match &bytes.0 {
                Some(bytes) => serde_json::from_slice::<Value>(bytes).ok(),
                None => None,
            },
            _ => None,
        };
        let mut parsed = None;
        if let Some(assets) = document
            .as_ref()
            .and_then(|document| document.get("assets"))
            .and_then(Value::as_array)
        {
            for asset in assets {
                if asset.get("name").and_then(Value::as_str) != Some("registry.json.zip") {
                    continue;
                }
                if let (Some(url), Some(size), Some(digest)) = (
                    asset.get("browser_download_url").and_then(Value::as_str),
                    asset.get("size").and_then(Value::as_u64),
                    asset.get("digest").and_then(Value::as_str),
                ) && size <= 32 * 1024 * 1024
                    && url::Url::parse(url).is_ok_and(|download| download.scheme() == "https")
                    && let Ok(sha256) = Sha256Digest::try_from(digest)
                {
                    parsed = Some((url.to_string(), sha256));
                }
                break;
            }
        }
        if let Some((url, sha256)) = parsed {
            commands.entity(entity).insert((
                Archive { sha256 },
                Get {
                    url,
                    limit: 32 * 1024 * 1024,
                    authorization: None,
                },
            ));
        } else {
            commands.entity(entity).insert(Received(None));
        }
    }
}

fn archive(
    requests: Populated<
        ((Entity, &Archive, &OperationState), Option<&GetOutcome>),
        (Without<Release>, OutcomeFilter<GetOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, archive, state), outcome) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Archive, GetOutcome, WorkerTaskFailed<GetOutcome>)>();
        let bytes = match outcome {
            Some(GetOutcome(Ok(bytes))) => bytes.0.as_ref(),
            _ => None,
        };
        if let Some(bytes) = bytes {
            commands.entity(entity).insert((
                Decoding,
                DecodeArchive {
                    bytes: bytes.clone(),
                    sha256: archive.sha256.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert(Received(None));
        }
    }
}

fn decoded(
    requests: Populated<
        (
            (Entity, &Source, &OperationState),
            Option<&DecodeArchiveOutcome>,
        ),
        (With<Decoding>, OutcomeFilter<DecodeArchiveOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, source, state), outcome) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Decoding,
            DecodeArchiveOutcome,
            WorkerTaskFailed<DecodeArchiveOutcome>,
        )>();
        let bytes = match outcome {
            Some(DecodeArchiveOutcome(Ok(RegistryBytes(bytes)))) => Some(bytes),
            _ => None,
        };
        if let Some(bytes) = bytes
            && str::from_utf8(bytes)
                .ok()
                .and_then(|text| {
                    Vec::<Package>::try_from(crate::catalog::PackageCatalog(text)).ok()
                })
                .is_some()
        {
            commands.entity(entity).insert((
                Received(Some(bytes.clone())),
                Writing,
                WriteFile {
                    path: source.cache.clone(),
                    bytes: bytes.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert(Received(None));
        }
    }
}

fn written(
    requests: Populated<
        ((Entity, &OperationState), Option<&WriteFileOutcome>),
        (With<Writing>, OutcomeFilter<WriteFileOutcome>),
    >,
    mut commands: Commands,
) {
    for ((entity, state), outcome) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        if !matches!(outcome, Some(WriteFileOutcome(Ok(())))) {
            tracing::warn!("LSP registry cache write failed");
        }
        commands.entity(entity).remove::<(
            Writing,
            WriteFileOutcome,
            WorkerTaskFailed<WriteFileOutcome>,
        )>();
    }
}

fn publish(
    mut catalogs: Populated<
        (Entity, &mut Catalog, &Received, &OperationState),
        (Without<Writing>, Without<Reading>),
    >,
    packages: Query<(Entity, &Package, &ChildOf)>,
    mut commands: Commands,
) {
    for (entity, mut catalog, received, state) in &mut catalogs {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(bytes) = &received.0 {
            let Ok(text) = str::from_utf8(bytes) else {
                continue;
            };
            let Ok(loaded) = Vec::<Package>::try_from(crate::catalog::PackageCatalog(text)) else {
                continue;
            };
            let mut existing = HashMap::new();
            for (package, value, parent) in &packages {
                if parent.parent() == entity {
                    existing.insert(value.name.clone(), package);
                }
            }
            for package in loaded {
                let name = Name::new(package.name.to_string());
                if let Some(entity) = existing.remove(&package.name) {
                    commands.entity(entity).insert((name, package));
                } else {
                    commands.spawn((name, package, ChildOf(entity)));
                }
            }
            for (_, old) in existing {
                commands.entity(old).despawn();
            }
        }
        catalog.revision = catalog.revision.wrapping_add(1);
        catalog.ready = true;
        catalog.loading = false;
        catalog.refresh = false;
        commands
            .entity(entity)
            .remove::<Received>()
            .insert((CatalogReady, OperationState::Succeeded));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::prelude::{App, Plugin};
    use bevy_ecs::prelude::{Add, Commands, Entity, Name, On, With};
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};
    use vmux_os::installer::http::ArtifactHttpPlugin;
    use vmux_profile::Profile;
    use vmux_tool::io::ObservationIoPlugin;

    struct OfflineFixturePlugin;

    impl Plugin for OfflineFixturePlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(ArtifactHttpPlugin)
                .add_observer(refuse_network);
        }
    }

    fn refuse_network(trigger: On<Add<Get>>, mut commands: Commands) {
        commands
            .entity(trigger.event_target())
            .remove::<Get>()
            .insert(GetOutcome(Err("fixture transport unavailable".into())));
    }

    struct Fixture {
        app: App,
        _directory: vmux_test::TempDir,
        cache: PathBuf,
        bytes: Vec<u8>,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = vmux_test::TempDir::new("vmux-ed-host-lsp-catalog-runtime").unwrap();
            let paths = Paths::from((Profile::from("test"), directory.path().join("data")));
            let cache = paths.data.join("lsp").join("registries/registry.json");
            let bytes = br#"[{"name":"server","description":"Cached server","source":{"id":"pkg:npm/server@1.2.3"}}]"#.to_vec();
            fs::create_dir_all(cache.parent().unwrap()).unwrap();
            fs::write(&cache, &bytes).unwrap();
            let mut app = App::new();
            app.add_plugins((
                vmux_job::JobsPlugin,
                ObservationIoPlugin,
                CatalogRuntimePlugin,
                OfflineFixturePlugin,
            ));
            app.world_mut().spawn((
                Name::new("Test"),
                ActiveProfile(Profile::from("test")),
                ProfileDirectories(paths),
            ));
            Self {
                app,
                _directory: directory,
                cache,
                bytes,
            }
        }

        fn ready(&mut self) -> Entity {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                self.app.update();
                let world = self.app.world_mut();
                if let Some((entity, _)) = world
                    .query::<(Entity, &Catalog)>()
                    .iter(world)
                    .find(|(_, catalog)| catalog.ready && !catalog.loading)
                {
                    return entity;
                }
                assert!(Instant::now() < deadline, "cached catalog did not publish");
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn an_offline_cache_publishes_canonical_package_entities() {
        let mut fixture = Fixture::new();
        let catalog = fixture.ready();
        let world = fixture.app.world_mut();
        let packages = world
            .query::<(&Package, &ChildOf)>()
            .iter(world)
            .collect::<Vec<_>>();
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].0.name.as_ref(), "server");
        assert_eq!(packages[0].0.source_id, "pkg:npm/server@1.2.3");
        assert_eq!(packages[0].1.parent(), catalog);
        assert_eq!(fs::read(&fixture.cache).unwrap(), fixture.bytes);
    }

    #[test]
    fn a_failed_refresh_preserves_the_cache_and_published_package_identity() {
        let mut fixture = Fixture::new();
        let catalog = fixture.ready();
        let world = fixture.app.world_mut();
        let before = world
            .query_filtered::<Entity, With<Package>>()
            .iter(world)
            .collect::<Vec<_>>();
        let revision = world.get::<Catalog>(catalog).unwrap().revision;
        fixture.app.world_mut().write_message(RefreshRequest);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            fixture.app.update();
            let value = fixture.app.world().get::<Catalog>(catalog).unwrap();
            if !value.loading && value.revision > revision {
                break;
            }
            assert!(Instant::now() < deadline, "failed refresh did not settle");
            thread::sleep(Duration::from_millis(1));
        }
        let world = fixture.app.world_mut();
        let after = world
            .query_filtered::<Entity, With<Package>>()
            .iter(world)
            .collect::<Vec<_>>();
        assert_eq!(after, before);
        assert_eq!(fs::read(&fixture.cache).unwrap(), fixture.bytes);
        assert!(world.get::<Catalog>(catalog).unwrap().ready);
    }
}
