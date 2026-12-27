use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::{App, PreStartup};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::Order;
use vmux_feature::cli::{CliArgumentManifest, CliCommandManifest};

pub use metadata::Executable;

mod discovery;
pub(crate) mod metadata;
mod projection;

pub(crate) struct WorkspacePlugin;

impl bevy_app::Plugin for WorkspacePlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<Input>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Workspace input"), Input::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<Admission>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Workspace admission"), Admission::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<Failure>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Workspace failure"), Failure::default()));
        }
        app.add_plugins((discovery::DiscoveryPlugin, projection::ProjectionPlugin))
            .configure_sets(PreStartup, (Step::Discover, Step::Project).chain());
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Discover,
    Project,
}

pub struct Host(Vec<OsString>);

impl Host {
    pub fn selected(arguments: Vec<OsString>) -> bool {
        Self::selected_with(arguments, &[])
    }

    pub fn selected_with(
        arguments: Vec<OsString>,
        extra: &[vmux_feature::manifest::FeatureManifest],
    ) -> bool {
        let host = Self(arguments);
        let mut app = App::new();
        app.world_mut()
            .spawn((Name::new("Workspace input"), Input(host.0)));
        app.insert_resource(Probe).add_plugins(WorkspacePlugin);
        app.world_mut()
            .spawn(crate::Feature::MANIFEST.manifest().clone());
        for manifest in extra {
            app.world_mut().spawn(manifest.clone());
        }
        app.update();
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<Admission>())
            .expect("workspace admission")
            .0
    }
}

#[derive(Component)]
pub(super) struct Input(pub(super) Vec<OsString>);

impl Default for Input {
    fn default() -> Self {
        Self(std::env::args_os().skip(1).collect())
    }
}

#[derive(Resource)]
pub(super) struct Probe;

#[derive(Component, Default)]
pub(super) struct Admission(pub(super) bool);

#[derive(Component, Default)]
pub(super) struct Failure(pub(super) Option<String>);

#[derive(Component)]
pub(super) struct Directory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Configured;

#[derive(Component)]
pub(super) struct GitBoundary;

#[derive(Component)]
pub(super) struct InspectionError(pub(super) String);

#[derive(Component)]
pub(super) struct Chosen;

#[derive(Component)]
pub struct Provider {
    pub root: PathBuf,
    pub package: String,
    pub binary: String,
    pub cargo: PathBuf,
}

#[derive(Component)]
pub(super) struct ManifestPath(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct RawFeature;

#[derive(Component)]
pub(super) struct DefaultCommand(pub(super) Option<String>);

#[derive(Component)]
pub(super) struct Command {
    pub(super) id: String,
    pub(super) about: Option<String>,
    pub(super) hidden: bool,
    pub(super) required: bool,
    pub(super) provider: Entity,
}

#[derive(Component)]
pub(super) struct Argument(pub(super) CliArgumentManifest);

#[derive(Component)]
pub(super) struct Validated;

#[derive(Component)]
pub struct Dispatch {
    pub provider: Entity,
    pub arguments: Vec<OsString>,
}

#[derive(SystemParam)]
pub(super) struct Catalog<'w, 's> {
    pub(super) children: Query<'w, 's, &'static Children>,
    pub(super) commands: Query<
        'w,
        's,
        (
            Entity,
            &'static Command,
            &'static Name,
            &'static Order,
            &'static ChildOf,
        ),
    >,
    pub(super) arguments: Query<'w, 's, (&'static Argument, &'static Order, &'static ChildOf)>,
}

impl Catalog<'_, '_> {
    pub(super) fn command(&self, entity: Entity) -> Option<CliCommandManifest> {
        let (_, command, name, _, _) = self.commands.get(entity).ok()?;
        let mut children = Vec::new();
        let mut declarations = Vec::new();
        if let Ok(owned) = self.children.get(entity) {
            for child in owned.iter() {
                if let Ok(command) = self.commands.get(child) {
                    children.push(command);
                }
                if let Ok(argument) = self.arguments.get(child) {
                    declarations.push(argument);
                }
            }
        }
        children.sort_by_key(|(_, _, _, order, _)| order.0);
        declarations.sort_by_key(|(_, order, _)| order.0);
        let mut arguments = Vec::new();
        for (argument, _, _) in declarations {
            arguments.push(argument.0.clone());
        }
        let mut commands = Vec::new();
        for (child, _, _, _, _) in children {
            if let Some(child_manifest) = self.command(child) {
                commands.push(child_manifest);
            }
        }
        Some(CliCommandManifest {
            id: command.id.clone(),
            name: name.as_str().into(),
            about: command.about.clone(),
            hidden: command.hidden,
            subcommand_required: command.required,
            tool: None,
            default_timeout_secs: None,
            command_fallback: false,
            arguments,
            commands,
        })
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::cli::CliInvocation;

    use super::*;

    #[test]
    fn routing_reads_canonical_argument_entities_instead_of_the_manifest_projection() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("Cargo.toml"), "[workspace]\nmembers = []\n[workspace.metadata.vmux.dx]\nproviders = [{name='tools',package='tools',binary='tools',manifest='cli.ron'}]\n").unwrap();
        std::fs::write(
            directory.path().join("cli.ron"),
            r#"(cli: Some((commands: [
                (id: "tools", name: "tools", commands: [
                    (id: "tools.echo", name: "echo", arguments: [
                        (id: "value", long: Some("original")),
                    ]),
                ]),
            ])))"#,
        )
        .unwrap();
        let mut app = App::new();
        app.world_mut().spawn((
            Name::new("Workspace input"),
            Input(vec![
                "tools".into(),
                "--root".into(),
                directory.path().as_os_str().into(),
            ]),
        ));
        app.add_plugins(WorkspacePlugin);
        app.update();
        {
            let mut arguments = app.world_mut().query::<&mut Argument>();
            for mut argument in arguments.iter_mut(app.world_mut()) {
                if argument.0.id == "value" {
                    argument.0.long = Some("changed".into());
                }
            }
        }
        let entity = app
            .world_mut()
            .spawn(CliInvocation {
                command: "tools.echo".into(),
                arguments: std::collections::BTreeMap::from([(
                    "value".into(),
                    vec!["payload".into()],
                )]),
            })
            .id();
        app.update();
        assert_eq!(
            app.world().get::<Dispatch>(entity).unwrap().arguments,
            vec![
                OsString::from("tools"),
                "echo".into(),
                "--changed".into(),
                "payload".into()
            ]
        );
    }

    #[test]
    fn provider_discovery_accepts_vmux_ron_with_implicit_some_and_rejects_duplicates() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(directory.path().join("dx")).unwrap();
        std::fs::write(
            directory.path().join("Cargo.toml"),
            "[workspace]\nmembers = []\n[workspace.metadata.vmux.dx]\nproviders = [{name='tools',package='tools',binary='tools',manifest='dx'}]\n",
        )
        .unwrap();
        std::fs::write(
            directory.path().join("dx/vmux.ron"),
            r#"(cli: (commands: [
                (id: "tools", name: "tools", commands: [
                    (id: "tools.echo", name: "echo", arguments: [
                        (id: "value", long: "value"),
                    ]),
                ]),
            ]))"#,
        )
        .unwrap();

        let mut app = App::new();
        app.world_mut().spawn((
            Name::new("Workspace input"),
            Input(vec![
                "tools".into(),
                "--root".into(),
                directory.path().as_os_str().into(),
            ]),
        ));
        app.add_plugins(WorkspacePlugin);
        app.update();
        assert_eq!(
            app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<Failure>())
                .expect("workspace failure")
                .0,
            None
        );

        std::fs::write(directory.path().join("dx/feature.ron"), "()").unwrap();
        let mut duplicate = App::new();
        duplicate.world_mut().spawn((
            Name::new("Workspace input"),
            Input(vec![
                "tools".into(),
                "--root".into(),
                directory.path().as_os_str().into(),
            ]),
        ));
        duplicate.add_plugins(WorkspacePlugin);
        duplicate.update();
        assert!(
            duplicate
                .world()
                .iter_entities()
                .find_map(|entity| entity.get::<Failure>())
                .expect("workspace failure")
                .0
                .as_deref()
                .is_some_and(|message| message.contains("duplicate crate manifests"))
        );
    }
}
