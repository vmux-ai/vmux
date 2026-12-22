use bevy_app::{App, PreStartup};
use bevy_ecs::prelude::*;
use vmux_ecs::{Active, Order};
use vmux_feature::manifest::{FeatureManifest, ManifestLocation};

use super::{
    Admission, Chosen, Configured, Directory, Failure, GitBoundary, Input, InspectionError,
    ManifestPath, Probe, Provider, RawFeature, Step,
};
use crate::workspace::metadata::MetadataFile;

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreStartup,
            (seed, inspect, choose, admit, resolve)
                .chain()
                .in_set(Step::Discover),
        );
    }
}

fn seed(input: Res<Input>, mut failure: ResMut<Failure>, mut commands: Commands) {
    let mut root = match std::env::current_dir() {
        Ok(root) => root,
        Err(error) => {
            failure.0 = Some(error.to_string());
            return;
        }
    };
    let mut arguments = input.0.iter();
    while let Some(argument) = arguments.next() {
        if argument == "--" {
            break;
        }
        if argument == "--root" {
            let Some(path) = arguments.next() else {
                failure.0 = Some("--root requires a path".into());
                return;
            };
            root = path.into();
        } else if let Some(path) = argument
            .to_str()
            .and_then(|value| value.strip_prefix("--root="))
        {
            root = path.into();
        }
    }
    let mut root = match root.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            failure.0 = Some(error.to_string());
            return;
        }
    };
    let mut order = 0;
    loop {
        commands.spawn((Directory(root.clone()), Order(order)));
        if !root.pop() {
            break;
        }
        order += 1;
    }
}

fn inspect(directories: Query<(Entity, &Directory, &Order)>, mut commands: Commands) {
    let mut ordered = directories.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(_, _, order)| order.0);
    for (entity, directory, _) in ordered {
        let boundary = directory.0.join(".git").exists();
        if boundary {
            commands.entity(entity).insert(GitBoundary);
        }
        let cargo = directory.0.join("Cargo.toml");
        if cargo.is_file() {
            match MetadataFile(cargo).cargo() {
                Ok(Some(declaration)) => {
                    commands.entity(entity).insert(Configured);
                    if declaration.providers.len() > 16 {
                        commands.entity(entity).insert(InspectionError(
                            "Workspace declares too many CLI providers".into(),
                        ));
                        break;
                    }
                    for (index, definition) in declaration.providers.into_iter().enumerate() {
                        commands.spawn((
                            Name::new(definition.name),
                            Order(index as u32),
                            ChildOf(entity),
                            Provider {
                                root: directory.0.clone(),
                                package: definition.package,
                                binary: definition.binary,
                                cargo: definition.cargo.unwrap_or_else(|| "Cargo.toml".into()),
                            },
                            ManifestPath(definition.manifest),
                        ));
                    }
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(InspectionError(error.to_string()));
                    break;
                }
            }
        }
        if boundary {
            break;
        }
    }
}

type Directories<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Order,
        Option<&'static Configured>,
        Option<&'static GitBoundary>,
        Option<&'static InspectionError>,
    ),
>;

fn choose(
    directories: Directories,
    providers: Query<(Entity, &ChildOf), With<Provider>>,
    mut failure: ResMut<Failure>,
    mut commands: Commands,
) {
    if failure.0.is_some() {
        return;
    }
    let mut ordered = directories.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|(_, order, _, _, _)| order.0);
    for (entity, _, configured, boundary, error) in ordered {
        if let Some(error) = error {
            failure.0 = Some(error.0.clone());
            return;
        }
        if configured.is_some() {
            commands.entity(entity).insert(Chosen);
            for (provider, parent) in &providers {
                if parent.parent() == entity {
                    commands.entity(provider).insert(Active);
                }
            }
            return;
        }
        if boundary.is_some() {
            return;
        }
    }
}

fn admit(
    input: Res<Input>,
    providers: Query<&Name, (With<Provider>, With<Active>)>,
    features: Query<&FeatureManifest>,
    mut admission: ResMut<Admission>,
) {
    let Some(name) = input.0.first() else {
        return;
    };
    for candidate in &providers {
        if std::ffi::OsStr::new(candidate.as_str()) == name {
            admission.0 = true;
            return;
        }
    }
    for feature in &features {
        if let Some(cli) = &feature.cli {
            for candidate in &cli.commands {
                if std::ffi::OsStr::new(&candidate.name) == name {
                    admission.0 = true;
                    return;
                }
            }
        }
    }
}

fn resolve(
    probe: Option<Res<Probe>>,
    mut providers: Query<(Entity, &mut Provider, &ManifestPath), With<Active>>,
    mut failure: ResMut<Failure>,
    mut commands: Commands,
) {
    if probe.is_some() || failure.0.is_some() {
        return;
    }
    for (entity, mut provider, manifest) in &mut providers {
        for value in [&provider.package, &provider.binary] {
            if value.is_empty()
                || value.len() > 128
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                failure.0 =
                    Some("Workspace provider package and binary must be Cargo names".into());
                return;
            }
        }
        let cargo = match provider.root.join(&provider.cargo).canonicalize() {
            Ok(path) => path,
            Err(error) => {
                failure.0 = Some(error.to_string());
                return;
            }
        };
        if !cargo.starts_with(&provider.root) || !cargo.is_file() {
            failure.0 = Some("Workspace provider Cargo manifest escapes its workspace".into());
            return;
        }
        let path = match provider.root.join(&manifest.0).canonicalize() {
            Ok(path) => path,
            Err(error) => {
                failure.0 = Some(error.to_string());
                return;
            }
        };
        let path = if path.is_dir() {
            match ManifestLocation::try_from(path.as_path()) {
                Ok(ManifestLocation(Some(discovered))) => discovered,
                Ok(ManifestLocation(None)) => {
                    failure.0 = Some("Workspace provider directory has no crate manifest".into());
                    return;
                }
                Err(error) => {
                    failure.0 = Some(error);
                    return;
                }
            }
        } else {
            path
        };
        if !path.starts_with(&provider.root) || !path.is_file() {
            failure.0 = Some("Workspace provider manifest escapes its workspace".into());
            return;
        }
        if matches!(
            path.file_name().and_then(|name| name.to_str()),
            Some("vmux.ron" | "feature.ron")
        ) && let Some(parent) = path.parent()
            && parent.join("vmux.ron").is_file()
            && parent.join("feature.ron").is_file()
        {
            failure.0 = Some(format!(
                "duplicate manifests in {}: vmux.ron and feature.ron",
                parent.display()
            ));
            return;
        }
        let feature = match MetadataFile(path).feature() {
            Ok(feature) => feature,
            Err(error) => {
                failure.0 = Some(error.to_string());
                return;
            }
        };
        provider.cargo = cargo;
        commands
            .entity(entity)
            .insert((RawFeature, feature))
            .remove::<ManifestPath>();
    }
}
