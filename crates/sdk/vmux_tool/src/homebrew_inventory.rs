use std::collections::BTreeSet;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationState};
use vmux_job::WorkerTaskFailed;

use crate::io::{Execute, ExecuteOutcome};
use crate::observation::{
    Accepted, Finished, Observation, ObserveProviderRequest, ObservedPackage, ObservedTool,
};
use crate::state::Status;
use crate::{ProviderId, ToolTaskSet};

pub(crate) struct HomebrewInventoryPlugin;

impl Plugin for HomebrewInventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(observe).add_systems(
            Update,
            (list, outdated, publish).chain().in_set(ToolTaskSet::Start),
        );
    }
}

#[derive(Component)]
struct Listing;

#[derive(Component)]
struct Refresh;

#[derive(Component)]
struct Listed(String);

#[derive(Component)]
struct Outdated;

#[derive(Component)]
struct OutdatedNames(String);

#[derive(Component)]
struct Ready;

fn observe(
    trigger: On<ObserveProviderRequest>,
    providers: Query<&ProviderId>,
    observations: Query<&OperationState, With<Observation>>,
    mut commands: Commands,
) {
    let request = trigger.event();
    let Ok(provider) = providers.get(request.entity) else {
        return;
    };
    if !matches!(provider.0.0.as_str(), "homebrew-formula" | "homebrew-cask")
        || observations.get(request.observation).ok() != Some(&OperationState::Running)
    {
        return;
    }
    let kind = if provider.0.0 == "homebrew-cask" {
        "--cask"
    } else {
        "--formula"
    };
    let mut entity = commands.entity(request.observation);
    entity.insert((
        Accepted,
        Listing,
        Execute {
            program: "brew".into(),
            arguments: vec!["list".into(), kind.into(), "--versions".into()],
            environment: Vec::new(),
            timeout: Duration::from_secs(60),
        },
    ));
    if request.refresh_catalogs {
        entity.insert(Refresh);
    }
}

fn list(
    requests: Query<
        (
            Entity,
            Option<&ExecuteOutcome>,
            Option<&WorkerTaskFailed<ExecuteOutcome>>,
            &OperationState,
            Has<Refresh>,
            &EntityTarget<ProviderId>,
        ),
        (
            With<Listing>,
            Or<(With<ExecuteOutcome>, With<WorkerTaskFailed<ExecuteOutcome>>)>,
        ),
    >,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state, refresh, target) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Listing, ExecuteOutcome, WorkerTaskFailed<ExecuteOutcome>)>();
        let output = match (outcome, failed) {
            (Some(ExecuteOutcome(Ok(output))), _) => output,
            (Some(ExecuteOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Finished {
                    error: Some(error.clone()),
                });
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert(Finished {
                    error: Some(failed.error.to_string()),
                });
                continue;
            }
            (None, None) => continue,
        };
        let listed = match output {
            Some(output) if output.0.status.success() => {
                String::from_utf8_lossy(&output.0.stdout).into_owned()
            }
            Some(output) => {
                let detail = String::from_utf8_lossy(&output.0.stderr).trim().to_string();
                let error = if detail.is_empty() {
                    format!("brew exited with {}", output.0.status)
                } else {
                    detail
                };
                commands
                    .entity(entity)
                    .insert(Finished { error: Some(error) });
                continue;
            }
            None => String::new(),
        };
        commands.entity(entity).insert(Listed(listed));
        if refresh && output.is_some() {
            let Ok(provider) = providers.get(Entity::from(*target)) else {
                continue;
            };
            let kind = if provider.0.0 == "homebrew-cask" {
                "--cask"
            } else {
                "--formula"
            };
            commands.entity(entity).insert((
                Outdated,
                Execute {
                    program: "brew".into(),
                    arguments: vec!["outdated".into(), kind.into()],
                    environment: Vec::new(),
                    timeout: Duration::from_secs(60),
                },
            ));
        } else {
            commands.entity(entity).insert(Ready);
        }
    }
}

fn outdated(
    requests: Query<
        (
            Entity,
            Option<&ExecuteOutcome>,
            Option<&WorkerTaskFailed<ExecuteOutcome>>,
            &OperationState,
        ),
        (
            With<Outdated>,
            Or<(With<ExecuteOutcome>, With<WorkerTaskFailed<ExecuteOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, _failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let names = match outcome {
            Some(ExecuteOutcome(Ok(Some(output)))) => {
                String::from_utf8_lossy(&output.0.stdout).into_owned()
            }
            _ => String::new(),
        };
        commands
            .entity(entity)
            .remove::<(Outdated, ExecuteOutcome, WorkerTaskFailed<ExecuteOutcome>)>()
            .insert((OutdatedNames(names), Ready));
    }
}

fn publish(
    requests: Query<
        (
            Entity,
            &Listed,
            Option<&OutdatedNames>,
            &OperationState,
            &EntityTarget<ProviderId>,
        ),
        (With<Ready>, Without<Finished>),
    >,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, listed, outdated, state, target) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let Ok(provider) = providers.get(Entity::from(*target)) else {
            continue;
        };
        let cask = provider.0.0 == "homebrew-cask";
        let mut outdated_names = BTreeSet::new();
        if let Some(outdated) = outdated {
            for line in outdated.0.lines() {
                if let Some(name) = line.split_whitespace().next() {
                    outdated_names.insert(name);
                }
            }
        }
        for line in listed.0.lines() {
            let mut fields = line.split_whitespace();
            let Some(name) = fields.next() else {
                continue;
            };
            let version = fields.collect::<Vec<_>>().join(" ");
            let status = if outdated_names.contains(name) {
                Status::Outdated
            } else {
                Status::Installed
            };
            let detail = if cask {
                "Homebrew cask"
            } else {
                "Homebrew formula"
            };
            commands.spawn((
                ObservedPackage {
                    tool: ObservedTool {
                        id: crate::observation::Id(name.into()),
                        name: Name::new(name.to_string()),
                        version: crate::observation::Version(
                            (!version.is_empty()).then_some(version),
                        ),
                        icon: crate::observation::Icon(None),
                        detail: crate::observation::Detail(detail.into()),
                        status: crate::observation::Status(status),
                        operations: crate::observation::Operations(Vec::new()),
                        item: crate::observation::Item,
                    },
                    removable: crate::observation::Removable(!cask || name != "vmux"),
                    package: crate::observation::Package,
                },
                ChildOf(entity),
            ));
        }
        commands
            .entity(entity)
            .remove::<(Listed, OutdatedNames, Ready, Refresh)>()
            .insert(Finished { error: None });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::mem;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ExitStatus, Output};
    use std::thread;
    use std::time::Instant;

    use bevy_app::prelude::{App, Plugin, Update};
    use bevy_ecs::prelude::{Commands, Entity, Query};

    use super::*;

    struct ProcessFixturePlugin;

    impl Plugin for ProcessFixturePlugin {
        fn build(&self, app: &mut App) {
            app.add_plugins(crate::io::ProcessIoPlugin).add_systems(
                Update,
                output
                    .after(ToolTaskSet::Start)
                    .before(vmux_job::JobSet::Submit),
            );
        }
    }

    fn output(requests: Query<(Entity, &Execute)>, mut commands: Commands) {
        for (entity, request) in &requests {
            if request.program != "brew" {
                continue;
            }
            let cask = request
                .arguments
                .iter()
                .any(|argument| argument == "--cask");
            let outdated = request
                .arguments
                .first()
                .is_some_and(|argument| argument == "outdated");
            let source = match (cask, outdated) {
                (true, false) => "vmux 1\npackage 1\n",
                (true, true) => "package\n",
                (false, false) => "ripgrep 14.1.1\nopenssl@3 3.5.0 3.5.1\n",
                (false, true) => "ripgrep\n",
            };
            commands
                .entity(entity)
                .remove::<Execute>()
                .insert(ExecuteOutcome(Ok(Some(crate::process::ProcessOutput(
                    Output {
                        status: ExitStatus::from_raw(0),
                        stdout: source.as_bytes().to_vec(),
                        stderr: Vec::new(),
                    },
                )))));
        }
    }

    #[test]
    fn brew_observations_keep_formula_cask_identity_and_protect_the_vmux_cask() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::Store::from((directory.path(), directory.path()));
        let mut original = crate::ToolsManifest::default();
        original = crate::ToolsManifest::from((
            mem::take(&mut original),
            "homebrew-cask",
            "missing-cask",
            true,
        ));
        <()>::try_from(crate::ManifestWrite(&store.paths, &original)).unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            crate::ToolRuntimePlugin,
            crate::homebrew::HomebrewToolPlugin,
            ProcessFixturePlugin,
        ));
        let registry = app
            .world_mut()
            .spawn((
                crate::tool_inventory::Registry::default(),
                crate::catalog::Catalog::default(),
                store.clone(),
                crate::ToolsManifest::default(),
                crate::tool_inventory::Sequence::default(),
            ))
            .id();
        for provider in ["homebrew-cask", "homebrew-formula"] {
            app.world_mut().spawn((
                ProviderId(crate::state::Provider::new(provider)),
                crate::observation::Handler,
                crate::observation::PackageProvider,
            ));
        }
        app.world_mut()
            .trigger(crate::tool_inventory::RefreshRequest {
                entity: registry,
                refresh_catalogs: true,
            });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app
            .world()
            .get::<crate::catalog::Catalog>(registry)
            .unwrap()
            .loaded
        {
            app.update();
            assert!(Instant::now() < deadline, "Brew observations did not drain");
            thread::sleep(Duration::from_millis(2));
        }
        let mut query = app
            .world_mut()
            .query_filtered::<crate::catalog::ItemData, With<crate::catalog::Item>>();
        let items: Vec<(u32, crate::state::Item)> = query
            .iter(app.world())
            .filter(|row| row.parent.parent() == registry)
            .map(|row| {
                (
                    row.order.0,
                    crate::state::Item::from((
                        row.provider,
                        row.id,
                        row.name,
                        row.version,
                        row.icon,
                        row.detail,
                        row.status,
                        row.operations,
                        row.managed,
                    )),
                )
            })
            .collect();
        let catalog = app
            .world()
            .get::<crate::catalog::Catalog>(registry)
            .unwrap();
        let snapshot = crate::state::ToolsSnapshot::from((catalog, items.as_slice()));
        assert_eq!(snapshot.installed, 4);
        assert_eq!(snapshot.updates, 2);
        let casks = snapshot
            .categories
            .iter()
            .find(|category| category.provider.0 == "homebrew-cask")
            .unwrap();
        let vmux = casks.items.iter().find(|item| item.id == "vmux").unwrap();
        assert!(
            !vmux
                .operations
                .contains(&crate::state::OperationKind::Uninstall)
        );
        assert_eq!(
            casks
                .items
                .iter()
                .find(|item| item.id == "missing-cask")
                .unwrap()
                .status,
            Status::Missing
        );
        let saved =
            crate::ToolsManifest::try_from(store.paths.config_dir.join("tools.ron").as_path())
                .unwrap();
        assert_eq!(saved.packages["homebrew-formula"], ["openssl@3", "ripgrep"]);
        let formulae = snapshot
            .categories
            .iter()
            .find(|category| category.provider.0 == "homebrew-formula")
            .unwrap();
        assert_eq!(
            formulae
                .items
                .iter()
                .find(|item| item.id == "openssl@3")
                .unwrap()
                .version
                .as_deref(),
            Some("3.5.0 3.5.1")
        );
        assert_eq!(
            saved.packages["homebrew-cask"],
            ["missing-cask", "package", "vmux"]
        );
        assert!(crate::Lease::try_from(&store.execution).is_ok());
    }
}
