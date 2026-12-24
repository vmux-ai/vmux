use std::collections::BTreeSet;
use std::ffi::OsString;

use bevy_app::{App, AppExit, PreStartup, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult, CliSet};
use vmux_ecs::{Active, Order};
use vmux_feature::cli::CliManifest;
use vmux_feature::manifest::FeatureManifest;

use super::{
    Argument, Catalog, Command, DefaultCommand, Dispatch, Failure, Probe, Provider, RawFeature,
    Step, Validated,
};

pub(super) struct ProjectionPlugin;

impl bevy_app::Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreStartup,
            (materialize, validate, project, report)
                .chain()
                .in_set(Step::Project),
        )
        .add_systems(PreUpdate, route.after(CliSet::Parse));
    }
}

type Sources<'w, 's> =
    Query<'w, 's, (Entity, &'static FeatureManifest), (With<RawFeature>, With<Active>)>;

fn materialize(sources: Sources, mut failure: ResMut<Failure>, mut commands: Commands) {
    if failure.0.is_some() {
        return;
    }
    for (provider, raw) in &sources {
        let Some(cli) = &raw.cli else {
            failure.0 = Some("Workspace provider requires a CLI manifest".into());
            return;
        };
        commands
            .entity(provider)
            .insert(DefaultCommand(cli.default.clone()))
            .remove::<(RawFeature, FeatureManifest)>();
        let mut pending = Vec::new();
        for (order, command) in cli.commands.iter().cloned().enumerate() {
            pending.push((provider, order as u32, command));
        }
        let mut count = 0;
        while let Some((parent, order, command)) = pending.pop() {
            count += 1;
            if count > 128 || command.arguments.len() > 64 {
                failure.0 = Some("Workspace provider CLI manifest exceeds its bounds".into());
                return;
            }
            let entity = commands
                .spawn((
                    Name::new(command.name),
                    Order(order),
                    ChildOf(parent),
                    Command {
                        id: command.id,
                        about: command.about,
                        hidden: command.hidden,
                        required: command.subcommand_required,
                        provider,
                    },
                ))
                .id();
            for (order, argument) in command.arguments.into_iter().enumerate() {
                commands.spawn((Argument(argument), Order(order as u32), ChildOf(entity)));
            }
            for (order, child) in command.commands.into_iter().enumerate() {
                pending.push((entity, order as u32, child));
            }
        }
    }
}

type Validating<'w, 's> =
    Query<'w, 's, (Entity, &'static Name, &'static DefaultCommand), (With<Provider>, With<Active>)>;

fn validate(
    probe: Option<Res<Probe>>,
    providers: Validating,
    declarations: Query<(&Command, &Name, &ChildOf)>,
    features: Query<&FeatureManifest>,
    mut failure: ResMut<Failure>,
    mut commands: Commands,
) {
    if probe.is_some() || failure.0.is_some() {
        return;
    }
    let mut names = BTreeSet::new();
    let mut identifiers = Vec::new();
    for feature in &features {
        if let Some(cli) = &feature.cli {
            let mut pending = cli.commands.iter().collect::<Vec<_>>();
            for command in &cli.commands {
                names.insert(command.name.as_str());
            }
            while let Some(command) = pending.pop() {
                identifiers.push(command.id.as_str());
                pending.extend(command.commands.iter());
            }
        }
    }
    let mut namespaces = Vec::<String>::new();
    let mut ids = BTreeSet::new();
    for (provider, name, default) in &providers {
        let roots = declarations
            .iter()
            .filter(|(_, _, parent)| parent.parent() == provider)
            .collect::<Vec<_>>();
        if default.0.is_some() || roots.len() != 1 {
            failure.0 = Some("Workspace provider must export one command and no default".into());
            return;
        }
        let (root, root_name, _) = roots[0];
        if root_name != name || !names.insert(name.as_str()) {
            failure.0 = Some("Workspace provider command differs from its declared name or duplicates another command".into());
            return;
        }
        if root.id.is_empty() || root.id == "dx" || root.id.starts_with("dx.") {
            failure.0 = Some("Workspace provider cannot use the built-in DX namespace".into());
            return;
        }
        let prefix = format!("{}.", root.id);
        for other in &namespaces {
            if root.id == *other
                || root.id.starts_with(&format!("{other}."))
                || other.starts_with(&prefix)
            {
                failure.0 = Some("Workspace CLI namespaces overlap".into());
                return;
            }
        }
        if identifiers
            .iter()
            .any(|id| *id == root.id || id.starts_with(&prefix))
        {
            failure.0 = Some("Workspace CLI namespace overlaps a registered command".into());
            return;
        }
        for (command, name, _) in &declarations {
            if command.provider != provider {
                continue;
            }
            if name.as_str().is_empty()
                || command.id.is_empty()
                || !ids.insert(command.id.as_str())
                || command.id != root.id && !command.id.starts_with(&prefix)
            {
                failure.0 =
                    Some("Workspace provider command escapes or duplicates its namespace".into());
                return;
            }
        }
        namespaces.push(root.id.clone());
    }
    for (provider, _, _) in &providers {
        commands.entity(provider).insert(Validated);
    }
}

fn project(providers: Query<Entity, With<Validated>>, catalog: Catalog, mut commands: Commands) {
    for provider in &providers {
        let mut roots = Vec::new();
        if let Ok(children) = catalog.children.get(provider) {
            for child in children.iter() {
                if let Ok(command) = catalog.commands.get(child) {
                    roots.push(command);
                }
            }
        }
        roots.sort_by_key(|(_, _, _, order, _)| order.0);
        let mut feature = FeatureManifest::parse("()");
        let Ok(mut cli) = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str::<CliManifest>("(commands: [])")
        else {
            continue;
        };
        for (root, _, _, _, _) in roots {
            if let Some(command) = catalog.command(root) {
                cli.commands.push(command);
            }
        }
        feature.cli = Some(cli);
        commands.entity(provider).insert(feature);
    }
}

fn report(probe: Option<Res<Probe>>, failure: Res<Failure>, mut exits: MessageWriter<AppExit>) {
    if probe.is_some() {
        return;
    }
    if let Some(error) = &failure.0 {
        eprintln!("vmux: workspace CLI metadata: {error}");
        exits.write(AppExit::error());
    }
}

type Incoming<'w, 's> =
    Query<'w, 's, (Entity, &'static CliInvocation), (Without<Dispatch>, Without<CliResult>)>;

fn route(
    requests: Incoming,
    providers: Query<Entity, With<Validated>>,
    catalog: Catalog,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        let Some((selected, declaration, _, _, _)) =
            catalog.commands.iter().find(|(_, command, _, _, _)| {
                command.id == invocation.command && providers.contains(command.provider)
            })
        else {
            continue;
        };
        let provider = declaration.provider;
        let mut path = vec![selected];
        let mut current = selected;
        while let Ok((_, _, _, _, parent)) = catalog.commands.get(current) {
            if parent.parent() == provider {
                break;
            }
            current = parent.parent();
            path.push(current);
        }
        path.reverse();
        let mut arguments = Vec::new();
        let mut trailing = Vec::new();
        let mut known = BTreeSet::new();
        for command in path {
            let Ok((_, _, name, _, _)) = catalog.commands.get(command) else {
                continue;
            };
            arguments.push(OsString::from(name.as_str()));
            let mut declarations = Vec::new();
            if let Ok(children) = catalog.children.get(command) {
                for child in children.iter() {
                    if let Ok(argument) = catalog.arguments.get(child) {
                        declarations.push(argument);
                    }
                }
            }
            declarations.sort_by_key(|(argument, order, _)| {
                if argument.0.trailing {
                    (2, 0, order.0)
                } else if let Some(index) = argument.0.index {
                    (1, index as u32, order.0)
                } else {
                    (0, 0, order.0)
                }
            });
            for (argument, _, _) in declarations {
                let argument = &argument.0;
                known.insert(argument.id.as_str());
                let Some(values) = invocation.arguments.get(&argument.id) else {
                    continue;
                };
                if argument.trailing {
                    if !values.is_empty() {
                        trailing.extend(values.iter().cloned());
                    }
                    continue;
                }
                if argument.flag
                    && vmux_ecs::cli::CliArgValue::from((invocation, argument.id.as_str())).0
                        != Some("true")
                {
                    continue;
                }
                if let Some(long) = &argument.long {
                    arguments.push(format!("--{long}").into());
                } else if let Some(short) = argument.short {
                    arguments.push(format!("-{short}").into());
                }
                if !argument.flag {
                    arguments.extend(values.iter().cloned());
                }
            }
        }
        if !trailing.is_empty() {
            arguments.push("--".into());
            arguments.extend(trailing);
        }
        if invocation
            .arguments
            .keys()
            .any(|key| !known.contains(key.as_str()))
        {
            commands.entity(entity).insert(CliResult(Err(
                "Workspace provider argument is not declared".into(),
            )));
            continue;
        }
        commands.entity(entity).insert(Dispatch {
            provider,
            arguments,
        });
    }
}
