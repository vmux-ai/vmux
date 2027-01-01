use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use serde_json::json;
use vmux_command::{CommandInvocation, CommandMessagePlugin, CommandRuntimePlugin};
use vmux_manifest::manifest::ManifestPlugin;

struct Feature;

impl Feature {
    const SOURCE: &'static str = r#"(
        commands: [
            (id: "sample_unit", label: "Unit", group: "Test"),
            (id: "sample_args", label: "Args", group: "Test"),
            (id: "sample_step_left", label: "Left", group: "Test"),
            (id: "sample_step_right", label: "Right", group: "Test"),
            (id: "sample_move_up", label: "Up", group: "Test"),
            (id: "sample_move_down", label: "Down", group: "Test"),
        ]
    )"#;
}

#[vmux_command::command("sample_unit")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct UnitCommand;

#[vmux_command::command("sample_args")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct ArgsCommand {
    #[command(caller)]
    caller: Entity,
    count: u32,
    label: Option<String>,
    #[command(default = 7)]
    limit: u32,
    #[command(value = true)]
    fixed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[vmux_command::command(
    "sample_step_left" => Self(Direction::Left),
    "sample_step_right" => Self(Direction::Right),
)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct StepCommand(Direction);

#[vmux_command::command(
    direction = {
        "sample_move_up" => Direction::Up,
        "sample_move_down" => Direction::Down,
    }
)]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
struct MoveCommand {
    #[command(caller)]
    origin: Entity,
    direction: Direction,
    #[command(default = 1)]
    distance: u32,
}

#[test]
fn generated_command_decodes_unit_arguments_and_mappings_and_rejects_mismatches() {
    let caller = Entity::from_bits(42);
    let unit = CommandInvocation::from((caller, "sample_unit"));
    assert_eq!(UnitCommand::try_from(&unit), Ok(UnitCommand));
    assert_eq!(
        UnitCommand::try_from(&CommandInvocation::from((caller, "wrong_id"))),
        Err(())
    );

    let full_args = CommandInvocation {
        caller,
        id: "sample_args".into(),
        arguments: vmux_ecs::JsonArguments(json!({"count": 3, "label": "hi", "limit": 99})),
    };
    assert_eq!(
        ArgsCommand::try_from(&full_args),
        Ok(ArgsCommand {
            caller,
            count: 3,
            label: Some("hi".to_string()),
            limit: 99,
            fixed: true,
        })
    );

    let minimal_args = CommandInvocation {
        caller,
        id: "sample_args".into(),
        arguments: vmux_ecs::JsonArguments(json!({"count": 5})),
    };
    assert_eq!(
        ArgsCommand::try_from(&minimal_args),
        Ok(ArgsCommand {
            caller,
            count: 5,
            label: None,
            limit: 7,
            fixed: true,
        })
    );

    let missing_required = CommandInvocation::from((caller, "sample_args"));
    assert_eq!(ArgsCommand::try_from(&missing_required), Err(()));

    let wrong_id_args = CommandInvocation {
        caller,
        id: "other".into(),
        arguments: vmux_ecs::JsonArguments(json!({"count": 5})),
    };
    assert_eq!(ArgsCommand::try_from(&wrong_id_args), Err(()));

    assert_eq!(
        StepCommand::try_from(&CommandInvocation::from((caller, "sample_step_left"))),
        Ok(StepCommand(Direction::Left))
    );
    assert_eq!(
        StepCommand::try_from(&CommandInvocation::from((caller, "sample_step_right"))),
        Ok(StepCommand(Direction::Right))
    );
    assert_eq!(
        StepCommand::try_from(&CommandInvocation::from((caller, "sample_step_other"))),
        Err(())
    );

    let move_up = CommandInvocation {
        caller,
        id: "sample_move_up".into(),
        arguments: vmux_ecs::JsonArguments(json!({"distance": 4})),
    };
    assert_eq!(
        MoveCommand::try_from(&move_up),
        Ok(MoveCommand {
            origin: caller,
            direction: Direction::Up,
            distance: 4,
        })
    );
    let move_down = CommandInvocation::from((caller, "sample_move_down"));
    assert_eq!(
        MoveCommand::try_from(&move_down),
        Ok(MoveCommand {
            origin: caller,
            direction: Direction::Down,
            distance: 1,
        })
    );
    assert_eq!(
        MoveCommand::try_from(&CommandInvocation::from((caller, "sample_move_other"))),
        Err(())
    );
}

#[test]
fn runtime_binds_and_dispatches_generated_unit_required_arg_and_mapped_commands() {
    let mut app = App::new();
    app.add_plugins((
        vmux_manifest::RegistryPlugin,
        ManifestPlugin::<Feature>::from_source(Feature::SOURCE),
        CommandRuntimePlugin,
        CommandMessagePlugin {
            registrations: &[
                UnitCommand::COMMAND_MESSAGE,
                ArgsCommand::COMMAND_MESSAGE,
                StepCommand::COMMAND_MESSAGE,
                MoveCommand::COMMAND_MESSAGE,
            ],
        },
    ))
    .add_message::<UnitCommand>()
    .add_message::<ArgsCommand>()
    .add_message::<StepCommand>()
    .add_message::<MoveCommand>();
    app.finish();
    app.update();

    let caller = app.world_mut().spawn_empty().id();
    app.world_mut()
        .write_message(CommandInvocation::from((caller, "sample_unit")));
    app.world_mut().write_message(CommandInvocation {
        caller,
        id: "sample_args".into(),
        arguments: vmux_ecs::JsonArguments(json!({"count": 12})),
    });
    app.world_mut()
        .write_message(CommandInvocation::from((caller, "sample_step_right")));
    app.world_mut().write_message(CommandInvocation {
        caller,
        id: "sample_move_down".into(),
        arguments: vmux_ecs::JsonArguments(json!({"distance": 3})),
    });
    app.world_mut()
        .write_message(CommandInvocation::from((caller, "unknown_command")));
    app.update();

    let units: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<UnitCommand>>()
        .drain()
        .collect();
    assert_eq!(units, vec![UnitCommand]);

    let args: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<ArgsCommand>>()
        .drain()
        .collect();
    assert_eq!(
        args,
        vec![ArgsCommand {
            caller,
            count: 12,
            label: None,
            limit: 7,
            fixed: true,
        }]
    );

    let steps: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<StepCommand>>()
        .drain()
        .collect();
    assert_eq!(steps, vec![StepCommand(Direction::Right)]);

    let moves: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<MoveCommand>>()
        .drain()
        .collect();
    assert_eq!(
        moves,
        vec![MoveCommand {
            origin: caller,
            direction: Direction::Down,
            distance: 3,
        }]
    );
}
