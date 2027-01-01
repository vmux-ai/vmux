use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Order};

use crate::debug::jobs::{HashFile, InspectPath, PathMetadata, ReadFile};
use crate::execution::Failure;
use crate::platform::Host;
use crate::product::ProductMetadata;
use crate::project_config::DxProjectConfig;
use crate::repository::Checkout;

use super::requests::{Run, RunPhase};
use super::state::{CommitSlot, Expected, File, ForInput, ForLibrary, PathSlot, StampSlot, Target};
use super::{DecideStage, Facts, Failed, IoRequest};

pub(super) struct ReadinessPlugin;

impl bevy_app::Plugin for ReadinessPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect, read, verify)
                .chain()
                .in_set(DecideStage::Readiness),
        );
    }
}

type StampRow = (PathBuf, String);

#[derive(Component, Clone)]
pub(super) struct ReadinessTarget {
    pub(super) executables: Vec<PathBuf>,
    pub(super) directories: Vec<PathBuf>,
    pub(super) launch: PathBuf,
    macos_bundle: bool,
}

impl TryFrom<(&Checkout, &crate::environment::Environment)> for ReadinessTarget {
    type Error = Failure;

    fn try_from(
        (checkout, environment): (&Checkout, &crate::environment::Environment),
    ) -> Result<Self, Failure> {
        let config = DxProjectConfig::try_from(&checkout.root)
            .map_err(|error| Failure::from(error.to_string()))?;
        let product = if bool::from(&config.targets) {
            Some(
                ProductMetadata::try_from((&environment, &checkout.root))
                    .map_err(|error| Failure::from(error.to_string()))?,
            )
        } else {
            None
        };
        Self::try_from((checkout, &config, product.as_ref()))
    }
}

impl TryFrom<(&Checkout, &DxProjectConfig, Option<&ProductMetadata>)> for ReadinessTarget {
    type Error = Failure;

    fn try_from(
        (checkout, config, product): (&Checkout, &DxProjectConfig, Option<&ProductMetadata>),
    ) -> Result<Self, Failure> {
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let desktop_bin = <(&str, &str)>::from(config).1;
        let mut executables = Vec::new();
        let mut directories = vec![debug.clone()];
        if let Some(desktop) = config.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                executables.push(debug.join(&helper.bin));
            }
            if let Some(service) = &desktop.service_daemon {
                executables.push(debug.join(&service.bin));
            }
        }
        executables.push(debug.join(desktop_bin));
        let launch = if bool::from(&config.targets) {
            let host_name = product
                .map(|p| &p["VMUX_HOST_NAME"])
                .unwrap_or(config.project.name.as_str());
            let bundle = debug.join(format!("{host_name} Dev.app"));
            let contents = bundle.join("Contents");
            let macos = contents.join("MacOS");
            executables.push(macos.join(desktop_bin));
            if let Some(desktop) = config.targets.desktop.as_ref() {
                for helper in &desktop.helpers {
                    if helper.entitlements.is_some() {
                        executables.push(macos.join(&helper.bin));
                    }
                }
            }
            directories.extend([bundle.clone(), contents, macos]);
            bundle
        } else {
            debug.join(desktop_bin)
        };
        let mut unique = BTreeSet::new();
        for path in executables.iter().chain(directories.iter()) {
            let clean = path.is_absolute()
                && path.to_str().is_some()
                && !path
                    .components()
                    .any(|part| matches!(part, Component::CurDir | Component::ParentDir));
            if !clean {
                return Err(Failure::from("Invalid readiness path"));
            }
        }
        for path in &executables {
            let Some(path_str) = path.to_str() else {
                return Err(Failure::from("Invalid readiness path"));
            };
            if !unique.insert(path_str) {
                return Err(Failure::from("Duplicate expected readiness path"));
            }
        }
        Ok(Self {
            executables,
            directories,
            launch,
            macos_bundle: bool::from(&config.targets),
        })
    }
}

struct ParsedStamp {
    recorded_head: Option<String>,
    rows: Vec<StampRow>,
}

impl TryFrom<(&ReadinessTarget, &str, &Path)> for ParsedStamp {
    type Error = Failure;

    fn try_from(
        (target, stamp, checkout_root): (&ReadinessTarget, &str, &Path),
    ) -> Result<Self, Self::Error> {
        let mut lines = stamp.lines().peekable();
        if lines.next() != checkout_root.to_str() {
            return Err(Failure::from("Artifact belongs to another checkout"));
        }
        let recorded_head = lines
            .peek()
            .and_then(|line| line.strip_prefix("head="))
            .map(str::to_owned);
        if recorded_head.is_some() {
            lines.next();
        }
        let mut remaining = BTreeMap::new();
        for path in &target.executables {
            let Some(path_str) = path.to_str() else {
                return Err(Failure::from("Invalid readiness path"));
            };
            remaining.insert(path_str, path.as_path());
        }
        let expected: BTreeSet<&str> = remaining.keys().copied().collect();
        let mut rows = Vec::with_capacity(target.executables.len());
        for line in lines {
            let Some((checksum, raw_path)) = line.split_once("  ") else {
                return Err(Failure::from("Invalid readiness stamp"));
            };
            let hex = checksum.len() == 64
                && checksum
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !hex {
                return Err(Failure::from("Invalid readiness stamp"));
            }
            let Some(path) = remaining.remove(raw_path) else {
                let message = if expected.contains(raw_path) {
                    "Duplicate readiness stamp entry"
                } else {
                    "Development artifact is incomplete or has changed; run vmux build"
                };
                return Err(Failure::from(message));
            };
            rows.push((path.to_owned(), checksum.to_owned()));
        }
        if !remaining.is_empty() {
            return Err(Failure::from("Incomplete readiness stamp"));
        }
        Ok(Self {
            recorded_head,
            rows,
        })
    }
}

#[derive(Component)]
struct ExpectedDirectory(PathBuf);

#[derive(Component)]
struct StaleArtifact;

fn inspect(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase, mut sequence) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
            row.sequence,
        );
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }
        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "dev" {
            continue;
        }
        if facts.pending(entity) || !facts.live(entity) {
            continue;
        }
        let previous_phase = *phase;
        let config = match DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        if bool::from(&config.targets)
            && let Err(error) = ProductMetadata::try_from((&settings.0, &checkout.root))
        {
            commands
                .entity(entity)
                .insert(Failed(Failure::from(error.to_string())));
            continue;
        }
        match facts.get::<_, PathSlot>(entity) {
            Some(PathMetadata(None)) => *phase = RunPhase::Missing,
            Some(PathMetadata(Some(metadata))) if !metadata.is_file() => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Debug input must be a regular file")));
                continue;
            }
            Some(PathMetadata(Some(_))) => {
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    ReadFile(
                        crate::repository::CheckoutDirectory::from((checkout, "debug"))
                            .0
                            .join(".vmux-dev-ready"),
                    ),
                    StampSlot,
                )));
                *phase = RunPhase::ReadStamp;
            }
            None => continue,
        }
        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn read(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for mut row in &mut requests {
        if !matches!(*row.phase, RunPhase::ReadStamp)
            || row.request.platform != "desktop"
            || row.request.profile != "dev"
            || facts.pending(row.entity)
            || !facts.live(row.entity)
        {
            continue;
        }
        let previous_phase = *row.phase;
        let mut previous = None;
        let Some(stamp) = facts.text::<StampSlot>(row.entity) else {
            continue;
        };
        let target = match ReadinessTarget::try_from((row.checkout, &row.settings.0)) {
            Ok(target) => target,
            Err(error) => {
                commands.entity(row.entity).insert(Failed(error));
                continue;
            }
        };
        let ParsedStamp {
            recorded_head,
            rows,
        } = match ParsedStamp::try_from((&target, stamp.as_str(), row.checkout.root.as_path())) {
            Ok(parsed) => parsed,
            Err(error) => {
                commands.entity(row.entity).insert(Failed(error));
                continue;
            }
        };
        let current_head = facts.command_output::<CommitSlot>(row.entity);
        if current_head.is_some() && recorded_head != current_head {
            commands.entity(row.entity).insert(StaleArtifact);
        }
        for (order, directory) in target.directories.iter().enumerate() {
            let source = commands
                .spawn((
                    ExpectedDirectory(directory.clone()),
                    Order(order as u32),
                    ChildOf(row.entity),
                ))
                .id();
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *row.sequence,
                        row.entity,
                        previous,
                        InspectPath(directory.clone()),
                        ForLibrary(source),
                    )))
                    .id(),
            );
        }
        for (order, (path, checksum)) in rows.into_iter().enumerate() {
            let source = commands
                .spawn((
                    File(path.clone()),
                    Expected(checksum),
                    Order(order as u32),
                    ChildOf(row.entity),
                ))
                .id();
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *row.sequence,
                        row.entity,
                        previous,
                        InspectPath(path.clone()),
                        ForLibrary(source),
                    )))
                    .id(),
            );
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *row.sequence,
                        row.entity,
                        previous,
                        HashFile(path),
                        ForInput(source),
                    )))
                    .id(),
            );
        }
        commands.entity(row.entity).insert(target);
        *row.phase = RunPhase::Inputs;
        if *row.phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn verify(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    targets: Query<&ReadinessTarget>,
    directories: Query<(Entity, &ExpectedDirectory, &ChildOf)>,
    files: Query<(Entity, &File, &Expected, &ChildOf)>,
    stale: Query<(), With<StaleArtifact>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, mut phase) = (row.entity, row.request, row.phase);
        if !matches!(*phase, RunPhase::Inputs)
            || request.platform != "desktop"
            || request.profile != "dev"
            || facts.pending(entity)
            || !facts.live(entity)
        {
            continue;
        }
        let previous_phase = *phase;
        let Ok(target) = targets.get(entity) else {
            commands
                .entity(entity)
                .insert(Failed(Failure::from("Incomplete readiness stamp")));
            continue;
        };
        let mut remaining_dirs: BTreeSet<&Path> =
            target.directories.iter().map(PathBuf::as_path).collect();
        let mut failure = None;
        for (source, directory, parent) in &directories {
            if parent.parent() != entity {
                continue;
            }
            if !remaining_dirs.remove(directory.0.as_path())
                || !matches!(
                    facts.related::<PathMetadata, ForLibrary>(entity, source),
                    Some(PathMetadata(Some(metadata))) if metadata.is_dir()
                )
            {
                failure = Some("Development artifact is incomplete or has changed; run vmux build");
                break;
            }
        }
        if failure.is_none() && !remaining_dirs.is_empty() {
            failure = Some("Incomplete readiness stamp");
        }
        let mut remaining_files: BTreeSet<&Path> =
            target.executables.iter().map(PathBuf::as_path).collect();
        if failure.is_none() {
            for (source, file, expected, parent) in &files {
                if parent.parent() != entity {
                    continue;
                }
                if !remaining_files.remove(file.0.as_path()) {
                    failure = Some("Duplicate readiness stamp entry");
                    break;
                }
                match facts.related::<PathMetadata, ForLibrary>(entity, source) {
                    Some(PathMetadata(Some(metadata))) if !metadata.is_file() => {
                        failure = Some("Debug input must be a regular file");
                        break;
                    }
                    Some(PathMetadata(Some(metadata)))
                        if crate::platform::ExecutableFile::from(metadata).0 => {}
                    _ => {
                        failure = Some(
                            "Development artifact is incomplete or has changed; run vmux build",
                        );
                        break;
                    }
                }
                if facts.digest(entity, source).as_deref() != Some(expected.0.as_str()) {
                    failure =
                        Some("Development artifact is incomplete or has changed; run vmux build");
                    break;
                }
            }
        }
        if failure.is_none() && !remaining_files.is_empty() {
            failure = Some("Incomplete readiness stamp");
        }
        if let Some(message) = failure {
            commands
                .entity(entity)
                .insert(Failed(Failure::from(message)));
            continue;
        }
        if stale.contains(entity) {
            *phase = RunPhase::Missing;
            wake.0.wake_by_ref();
            continue;
        }
        commands
            .entity(entity)
            .insert(Target(target.launch.clone()));
        *phase = if Host::IS_MACOS && target.macos_bundle {
            RunPhase::Verify
        } else {
            RunPhase::Execute
        };
        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}
