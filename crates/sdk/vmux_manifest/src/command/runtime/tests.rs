use std::any::TypeId;
use std::sync::OnceLock;

use vmux_api::protocol::AgentCommandTool;
use vmux_api::{JsonSchema, JsonSchemaType};

use super::*;
use crate::command::{Binding, CommandBindingPlugin, CommandMcp, CommandMessagePlugin};
use crate::manifest::{self, FeatureManifestOwner};

struct Owner;
struct Foreign;

impl Owner {
    const MANIFEST: manifest::FeatureDeclaration<Self> = manifest::FeatureDeclaration::new(
        r#"(commands: [(id: "ownership.owner", label: "Owner", group: "Test")])"#,
        || {
            static CACHE: OnceLock<manifest::FeatureManifest> = OnceLock::new();
            &CACHE
        },
    );
}

impl Foreign {
    const MANIFEST: manifest::FeatureDeclaration<Self> = manifest::FeatureDeclaration::new(
        r#"(commands: [(id: "ownership.foreign", label: "Foreign", group: "Test")])"#,
        || {
            static CACHE: OnceLock<manifest::FeatureManifest> = OnceLock::new();
            &CACHE
        },
    );
}

#[derive(Component)]
struct BroadBinding;

impl TryFrom<&str> for BroadBinding {
    type Error = ();

    fn try_from(_id: &str) -> Result<Self, Self::Error> {
        Ok(Self)
    }
}

#[derive(Message)]
struct BroadMessage;

impl TryFrom<&CommandInvocation> for BroadMessage {
    type Error = ();

    fn try_from(_invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        Ok(Self)
    }
}

const BROAD_BINDING: CommandBindingRegistration = CommandBindingRegistration {
    type_id: TypeId::of::<BroadBinding>,
    feature: crate::CommandBindingRegistration {
        owner: FeatureId::of::<Owner>,
        source: Owner::MANIFEST.source,
        cache: Owner::MANIFEST.cache,
        selector: None,
    },
    attach: |entity, definition, commands| {
        if let Ok(bundle) = BroadBinding::try_from(definition.id.as_str()) {
            commands.entity(entity).insert(bundle);
        }
    },
};

const BROAD_MESSAGE: CommandMessageRegistration = CommandMessageRegistration {
    type_id: TypeId::of::<BroadMessage>,
    owner: FeatureId::of::<Owner>,
    ids: None,
    attach: |entity, definition, commands| {
        let invocation = CommandInvocation::new(Entity::PLACEHOLDER, &definition.id);
        if BroadMessage::try_from(&invocation).is_ok() {
            commands
                .entity(entity)
                .insert(CommandMessageBinding::<BroadMessage>::default());
        }
    },
};

#[test]
fn registered_commands_bind_only_inside_their_source_lifetime() {
    let mut app = CommandTestApp::empty();
    app.add_plugins((
        manifest::RegistryPlugin,
        manifest::ManifestPlugin::new(Owner::MANIFEST),
        manifest::ManifestPlugin::new(Foreign::MANIFEST),
        CommandBindingPlugin {
            registrations: &[BROAD_BINDING, BROAD_BINDING],
        },
        CommandMessagePlugin {
            registrations: &[BROAD_MESSAGE, BROAD_MESSAGE],
        },
    ))
    .add_message::<BroadMessage>();
    app.finish();
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&RegisteredCommandBinding>()
            .iter(app.world())
            .count(),
        1
    );
    assert_eq!(
        app.world_mut()
            .query::<&RegisteredCommandMessage>()
            .iter(app.world())
            .count(),
        1
    );
    let mut definitions = app.world_mut().query::<(Entity, &CommandDefinition)>();
    let mut owner = None;
    let mut foreign = None;
    for (entity, definition) in definitions.iter(app.world()) {
        match definition.id.as_str() {
            "ownership.owner" => owner = Some(entity),
            "ownership.foreign" => foreign = Some(entity),
            _ => {}
        }
    }
    let owner = owner.expect("owned command exists");
    let foreign = foreign.expect("foreign command exists");
    let owner_bound = app.world().get::<BroadBinding>(owner).is_some();
    let foreign_bound = app.world().get::<BroadBinding>(foreign).is_some();
    assert!(owner_bound);
    assert!(app.world().get::<CommandMessage>(owner).is_some());
    assert!(!foreign_bound);
    assert!(app.world().get::<CommandMessage>(foreign).is_none());
    app.world_mut()
        .write_message(CommandInvocation::new(owner, "ownership.owner"));
    app.world_mut()
        .write_message(CommandInvocation::new(foreign, "ownership.foreign"));
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<BroadMessage>>()
            .drain()
            .count(),
        1
    );
    let source = app
        .world_mut()
        .query_filtered::<Entity, With<FeatureManifestOwner<Owner>>>()
        .single(app.world())
        .unwrap();
    app.world_mut().despawn(source);
    app.update();
    assert!(app.world().get::<CommandDefinition>(owner).is_none());
    assert!(app.world().get::<CommandDefinition>(foreign).is_some());
}

#[test]
fn separate_apps_only_bind_their_own_registered_commands() {
    let mut bound_app = CommandTestApp::empty();
    bound_app
        .add_plugins((
            manifest::RegistryPlugin,
            manifest::ManifestPlugin::new(Owner::MANIFEST),
            CommandBindingPlugin {
                registrations: &[BROAD_BINDING],
            },
            CommandMessagePlugin {
                registrations: &[BROAD_MESSAGE],
            },
        ))
        .add_message::<BroadMessage>();
    bound_app.finish();
    bound_app.update();

    let mut plain_app = CommandTestApp::empty();
    plain_app
        .add_plugins((
            manifest::RegistryPlugin,
            manifest::ManifestPlugin::new(Owner::MANIFEST),
        ))
        .add_message::<BroadMessage>();
    plain_app.finish();
    plain_app.update();

    let bound_entity = bound_app
        .world_mut()
        .query_filtered::<Entity, With<CommandDefinition>>()
        .single(bound_app.world())
        .unwrap();
    assert!(
        bound_app
            .world()
            .get::<BroadBinding>(bound_entity)
            .is_some()
    );
    assert!(
        bound_app
            .world()
            .get::<CommandMessage>(bound_entity)
            .is_some()
    );

    let plain_entity = plain_app
        .world_mut()
        .query_filtered::<Entity, With<CommandDefinition>>()
        .single(plain_app.world())
        .unwrap();
    assert!(
        plain_app
            .world()
            .get::<BroadBinding>(plain_entity)
            .is_none()
    );
    assert!(
        plain_app
            .world()
            .get::<CommandMessage>(plain_entity)
            .is_none()
    );
}

#[derive(Message, Debug, PartialEq, Eq)]
struct TestCommandMessage(String);

impl TryFrom<&CommandInvocation> for TestCommandMessage {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        Ok(Self(invocation.id.clone()))
    }
}

struct CommandTestApp;

impl CommandTestApp {
    fn empty() -> App {
        let mut app = App::new();
        app.add_plugins(CommandRuntimePlugin);
        app
    }

    fn register(app: &mut App, definition: CommandDefinition) {
        app.add_message::<TestCommandMessage>();
        app.world_mut().spawn((
            definition,
            CommandMessageBinding::<TestCommandMessage>::default(),
        ));
    }

    fn test_toggle() -> App {
        let mut app = Self::empty();
        Self::register(
            &mut app,
            CommandDefinition::new("test_toggle", "Toggle", "Test").direct("Super+t"),
        );
        app
    }

    fn agent_commands() -> App {
        let mut app = Self::empty();
        Self::register(
            &mut app,
            CommandDefinition {
                mcp: Some(CommandMcp {
                    description: "Visible".to_string(),
                    input_schema: JsonSchema::from(JsonSchemaType::Object),
                    allow_agent: true,
                }),
                ..CommandDefinition::new("agent_visible", "Visible", "Agent")
            },
        );
        Self::register(
            &mut app,
            CommandDefinition {
                mcp: Some(CommandMcp {
                    description: "User only".to_string(),
                    input_schema: JsonSchema::from(JsonSchemaType::Object),
                    allow_agent: false,
                }),
                ..CommandDefinition::new("user_only", "Only", "User")
            },
        );
        app
    }
}

#[test]
fn registered_command_dispatches_to_its_typed_message() {
    let mut app = CommandTestApp::test_toggle();
    let caller = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write(CommandInvocation::new(caller, "test_toggle"));

    app.update();

    let requests = app
        .world_mut()
        .resource_mut::<Messages<TestCommandMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests, [TestCommandMessage("test_toggle".to_string())]);
}

#[test]
fn registered_command_contributes_metadata_and_shortcuts() {
    let mut app = CommandTestApp::test_toggle();
    app.update();
    let mut query = app.world_mut().query::<&CommandDefinition>();
    let definitions = query.iter(app.world()).cloned().collect::<Vec<_>>();
    let definition = definitions
        .iter()
        .find(|definition| definition.id == "test_toggle")
        .unwrap();

    assert_eq!(String::from(definition), "Test > Toggle");
    let bindings = Vec::<Binding>::from(definition);
    assert_eq!(bindings[0].shortcut.to_string(), "⌘T");
    assert_eq!(bindings[0].command, "test_toggle");
}

#[test]
fn alias_dispatches_with_the_canonical_id() {
    let mut app = CommandTestApp::empty();
    CommandTestApp::register(
        &mut app,
        CommandDefinition {
            aliases: vec!["legacy".to_string()],
            ..CommandDefinition::new("canonical", "Canonical", "Test")
        },
    );
    let caller = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write(CommandInvocation::new(caller, "legacy"));

    app.update();

    let requests = app
        .world_mut()
        .resource_mut::<Messages<TestCommandMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests, [TestCommandMessage("canonical".to_string())]);
}

#[test]
#[should_panic(expected = "duplicate command id: duplicate")]
fn duplicate_command_ids_are_rejected() {
    let mut app = CommandTestApp::empty();
    CommandTestApp::register(
        &mut app,
        CommandDefinition::new("duplicate", "First", "Test"),
    );
    CommandTestApp::register(
        &mut app,
        CommandDefinition::new("duplicate", "Second", "Test"),
    );
    app.update();
}

#[test]
#[should_panic(expected = "duplicate command id: duplicate")]
fn aliases_cannot_collide_with_command_ids() {
    let mut app = CommandTestApp::empty();
    CommandTestApp::register(
        &mut app,
        CommandDefinition::new("duplicate", "First", "Test"),
    );
    CommandTestApp::register(
        &mut app,
        CommandDefinition {
            aliases: vec!["duplicate".to_string()],
            ..CommandDefinition::new("alias_owner", "Alias", "Test")
        },
    );
    app.update();
}

#[test]
fn command_entities_expose_and_dispatch_the_registered_request_definition() {
    let mut app = CommandTestApp::agent_commands();
    app.update();

    let definitions = {
        let mut query = app.world_mut().query::<&CommandDefinition>();
        query.iter(app.world()).cloned().collect::<Vec<_>>()
    };
    let mut tools = definitions
        .iter()
        .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
        .collect::<Vec<_>>();
    tools.sort_by(|left, right| left.name.cmp(&right.name));
    assert_eq!(
        tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect::<Vec<_>>(),
        ["agent_visible", "user_only"],
    );

    let caller = app.world_mut().spawn_empty().id();
    let invocation = CommandInvocation::for_agent(
        definitions
            .iter()
            .find(|definition| definition.id == "agent_visible")
            .unwrap(),
        caller,
        serde_json::json!({}),
    )
    .unwrap();
    app.world_mut()
        .resource_mut::<Messages<CommandInvocation>>()
        .write(invocation);
    app.update();
    let requests = app
        .world_mut()
        .resource_mut::<Messages<TestCommandMessage>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests, [TestCommandMessage("agent_visible".to_string())]);
}

#[test]
fn command_entities_reject_unlisted_access_and_malformed_arguments() {
    let mut app = CommandTestApp::agent_commands();
    app.update();
    let caller = app.world_mut().spawn_empty().id();
    let definitions = {
        let mut query = app.world_mut().query::<&CommandDefinition>();
        query.iter(app.world()).cloned().collect::<Vec<_>>()
    };

    let denied = CommandInvocation::for_agent(
        definitions
            .iter()
            .find(|definition| definition.id == "user_only")
            .unwrap(),
        caller,
        serde_json::json!({}),
    )
    .unwrap_err();
    assert_eq!(
        denied.to_string(),
        "focus-changing app command is disabled for agents",
    );

    let malformed = CommandInvocation::for_agent(
        definitions
            .iter()
            .find(|definition| definition.id == "agent_visible")
            .unwrap(),
        caller,
        serde_json::json!({"unexpected": true}),
    )
    .unwrap_err();
    assert_eq!(
        malformed.to_string(),
        "agent_visible: invalid arguments: unknown argument unexpected",
    );
}
