use std::fmt;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use serde::Serialize;
use serde_json::Value;
use vmux_api::protocol::{AgentCommandTool, AgentRequest};
use vmux_ecs::{HostShell, JsonArguments, RegistrationOrder, ToolCallSet};
use vmux_feature::manifest::{FeatureManifest, Tool, ToolAvailability, ToolDisclosure};

use vmux_api::JsonSchema;

pub struct ToolRegistryPlugin;

impl Plugin for ToolRegistryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Startup,
            (
                ToolStartupRegistrySet,
                ToolStartupRegistryFlushSet,
                ToolStartupManifestSet,
                ToolStartupManifestFlushSet,
            )
                .chain(),
        )
        .add_systems(Startup, spawn.in_set(ToolStartupRegistrySet))
        .add_systems(
            Startup,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolStartupRegistryFlushSet),
        )
        .add_systems(Startup, register.in_set(ToolStartupManifestSet))
        .add_systems(
            Startup,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolStartupManifestFlushSet),
        )
        .configure_sets(
            Update,
            (
                ToolCallSet::Resolve,
                ToolResolveFlush,
                ToolCallSet::Request,
                ToolRequestFlush,
                ToolCallSet::Dispatch,
                ToolCallSet::Flush,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                ToolResolveSet.in_set(ToolCallSet::Resolve),
                ToolRequestSet.in_set(ToolCallSet::Request),
                ToolDispatchSet.in_set(ToolCallSet::Dispatch),
                ToolDispatchFlush.in_set(ToolCallSet::Flush),
            ),
        )
        .add_systems(Update, (catalogs, invocations).in_set(ToolResolveSet))
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolResolveFlush),
        )
        .add_systems(Update, parse.in_set(ToolRequestSet))
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolRequestFlush),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolDispatchFlush),
        );
    }
}

#[derive(Clone, Copy)]
pub struct ToolInputRegistration {
    name: &'static str,
    parse: fn(Entity, &Name, &JsonArguments, &mut Commands),
}

impl ToolInputRegistration {
    pub const fn of<T: ToolInput>() -> Self {
        Self {
            name: T::NAME,
            parse: <T as ToolInputDispatch>::dispatch,
        }
    }
}

inventory::collect!(ToolInputRegistration);

trait ToolInputDispatch {
    fn dispatch(request: Entity, name: &Name, arguments: &JsonArguments, commands: &mut Commands);
}

impl<T: ToolInput> ToolInputDispatch for T {
    fn dispatch(request: Entity, name: &Name, arguments: &JsonArguments, commands: &mut Commands) {
        match serde_json::from_value::<T>(arguments.0.clone())
            .map_err(|error| format!("{}: invalid arguments: {error}", name.as_str()))
        {
            Ok(arguments) => {
                commands.entity(request).insert(arguments);
            }
            Err(message) => {
                commands
                    .entity(request)
                    .insert(ToolDispatchError::new(message));
            }
        }
    }
}

pub trait ToolInput: Component + serde::de::DeserializeOwned {
    const NAME: &'static str;
}

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Tool registry"), NextToolOrder::default()));
}

fn register(
    features: Query<&FeatureManifest>,
    mut commands: Commands,
    mut next_order: Single<&mut NextToolOrder>,
) {
    for feature in &features {
        for entry in feature.tools.iter().cloned() {
            let order = next_order.0;
            next_order.0 += 1;
            let group = entry.resolved_group();
            let mut entity = commands.spawn((
                RegisteredTool,
                Name::new(entry.name),
                ToolAliases(entry.aliases),
                ToolDescription(entry.description),
                ToolInputSchema(
                    serde_json::to_value(entry.input_schema)
                        .expect("tool manifest input schema serializes"),
                ),
                ToolAccess(entry.availability),
                ToolDisclosurePolicy(entry.disclosure),
                ToolGroup(group),
                RegistrationOrder(order),
            ));
            if entry.shell_aware {
                entity.insert(ShellAware);
            }
        }
    }
}

fn parse(
    calls: Query<(Entity, &Name, &JsonArguments, &ToolTarget), Added<ToolCall>>,
    tools: Query<&Name, With<RegisteredTool>>,
    mut commands: Commands,
) {
    for (request, name, arguments, target) in &calls {
        let Ok(tool_name) = tools.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
            commands
                .entity(request)
                .insert(ToolDispatchError::new(format!(
                    "tool {} has no registered input parser",
                    name.as_str()
                )));
            continue;
        };
        let Some(binding) = inventory::iter::<ToolInputRegistration>
            .into_iter()
            .find(|input| input.name == tool_name.as_str())
        else {
            commands
                .entity(request)
                .insert(ToolDispatchError::new(format!(
                    "tool {} has no registered input parser",
                    name.as_str()
                )));
            continue;
        };
        (binding.parse)(request, name, arguments, &mut commands);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct ToolResolveSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolResolveFlush;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolStartupRegistrySet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolStartupRegistryFlushSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolStartupManifestSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolStartupManifestFlushSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct ToolRequestSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolRequestFlush;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct ToolDispatchSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct ToolDispatchFlush;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: JsonSchema,
    #[serde(skip)]
    pub disclosure: ToolDisclosure,
    #[serde(skip)]
    pub group: String,
}

type RegisteredTools<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static ToolAliases,
        &'static ToolDescription,
        &'static ToolInputSchema,
        &'static ToolAccess,
        &'static ToolDisclosurePolicy,
        &'static ToolGroup,
        &'static RegistrationOrder,
        Option<&'static ShellAware>,
    ),
    With<RegisteredTool>,
>;

#[derive(Component, Clone, Copy)]
pub struct ToolCatalogRequest;

#[derive(Component, Clone, Debug)]
pub struct ToolCatalog(pub Vec<ToolDefinition>);

#[derive(Component, Clone, Copy)]
pub struct ToolInvocation;

#[derive(Component, Clone, Copy)]
pub struct ToolCommandFallback;

#[derive(Component, Clone, Copy)]
pub struct UnclaimedToolInvocation;

#[derive(Component, Clone, Copy)]
pub struct AcpSessionContext;

#[derive(Component, Clone, Copy)]
pub struct AcpTerminalContext;

fn catalogs(
    requests: Query<
        (
            Entity,
            Option<&HostShell>,
            Has<AcpSessionContext>,
            Has<AcpTerminalContext>,
        ),
        Added<ToolCatalogRequest>,
    >,
    tools: RegisteredTools,
    mut commands: Commands,
) {
    for (request_entity, shell, acp_session, acp_terminals) in &requests {
        let mut definitions = Vec::new();
        for (_, name, _, description, schema, access, disclosure, group, order, shell_aware) in
            &tools
        {
            if !access.0.allows(acp_session, acp_terminals) {
                continue;
            }
            let mut description = description.0.clone();
            if shell_aware.is_some() {
                let shell = shell.map_or("", |shell| shell.0.as_str());
                let base = shell
                    .rsplit('/')
                    .next()
                    .unwrap_or(shell)
                    .trim()
                    .to_ascii_lowercase();
                if !base.is_empty() {
                    let differences = match base.as_str() {
                        "nu" | "nushell" => concat!(
                            " Write nushell, not POSIX: redirect both streams with `out+err>` (`2>&1` is a parse error),",
                            " substitute with `(cmd)` not `$(cmd)`, set variables with `$env.NAME = \"value\"` not `export`,",
                            " and use `| ignore` rather than `> /dev/null` to discard output."
                        ),
                        "fish" => concat!(
                            " Write fish, not POSIX: redirect both streams with `&>`, set variables with `set -x NAME value`",
                            " not `export`, and note that `&&` and `||` are `; and` and `; or`."
                        ),
                        _ => "",
                    };
                    if differences.is_empty() {
                        description.push_str(&format!(" The shell is {base}."));
                    } else {
                        description.push_str(&format!(
                            " The shell is {base}.{differences} To run a POSIX script instead, invoke `bash -c \"...\"` as the command."
                        ));
                    }
                }
            }
            definitions.push((
                order.0,
                ToolDefinition {
                    name: name.as_str().to_string(),
                    description,
                    input_schema: JsonSchema::try_from(schema.0.clone())
                        .expect("registered tool input schema is valid"),
                    disclosure: disclosure.0,
                    group: group.0.clone(),
                },
            ));
        }
        definitions.sort_by_key(|(order, _)| *order);
        let definitions = definitions
            .into_iter()
            .map(|(_, definition)| definition)
            .collect();
        commands
            .entity(request_entity)
            .insert(ToolCatalog(definitions));
    }
}

fn invocations(
    invocations: Query<
        (
            Entity,
            &Name,
            &JsonArguments,
            Has<AcpSessionContext>,
            Has<AcpTerminalContext>,
            Has<ToolCommandFallback>,
        ),
        Added<ToolInvocation>,
    >,
    tools: RegisteredTools,
    mut commands: Commands,
) {
    for (request_entity, requested_name, _, acp_session, acp_terminals, command_fallback) in
        &invocations
    {
        let normalized = requested_name
            .as_str()
            .strip_prefix("vmux_")
            .unwrap_or(requested_name.as_str());
        let mut matched = None;
        for (tool_entity, name, aliases, _, _, access, _, _, _, _) in &tools {
            if name.as_str() != normalized && !aliases.0.iter().any(|alias| alias == normalized) {
                continue;
            }
            if !access.0.allows(acp_session, acp_terminals) {
                commands
                    .entity(request_entity)
                    .insert(ToolDispatchError::new(format!(
                        "tool {normalized} is unavailable for ACP sessions"
                    )));
                matched = Some(());
                break;
            }
            commands.entity(request_entity).insert((
                Name::new(name.as_str().to_string()),
                ToolCall,
                ToolTarget::new(tool_entity),
            ));
            matched = Some(());
            break;
        }
        if matched.is_some() {
            continue;
        }
        if command_fallback {
            commands.entity(request_entity).insert((
                Name::new(normalized.to_string()),
                ToolCall,
                UnclaimedToolInvocation,
            ));
        } else {
            commands
                .entity(request_entity)
                .insert(ToolDispatchError::new(format!(
                    "unknown tool: {normalized}"
                )));
        }
    }
}

impl From<&Tool> for ToolDefinition {
    fn from(tool: &Tool) -> Self {
        Self {
            name: tool.name.clone(),
            description: tool.description.clone(),
            input_schema: tool.input_schema.clone(),
            disclosure: tool.disclosure,
            group: tool.resolved_group(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolRegistryError {
    InvalidCommandInputSchema(String),
    DuplicateToolName(String),
}

impl fmt::Display for ToolRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCommandInputSchema(detail) => {
                write!(formatter, "invalid command input schema: {detail}")
            }
            Self::DuplicateToolName(name) => write!(formatter, "duplicate tool name: {name}"),
        }
    }
}

impl std::error::Error for ToolRegistryError {}

impl ToolDefinition {
    pub fn merge_commands(
        mut definitions: Vec<Self>,
        commands: Vec<AgentCommandTool>,
    ) -> Result<Vec<Self>, ToolRegistryError> {
        for command in commands {
            let input_schema = Value::try_from(&command.input_schema)
                .map_err(|error| ToolRegistryError::InvalidCommandInputSchema(error.to_string()))?;
            let input_schema = JsonSchema::try_from(input_schema)
                .map_err(|error| ToolRegistryError::InvalidCommandInputSchema(error.to_string()))?;
            let group = Tool::default_group(&command.name);
            definitions.push(Self {
                name: command.name,
                description: command.description,
                input_schema,
                disclosure: ToolDisclosure::Lazy,
                group,
            });
        }
        definitions.sort_by(|left, right| left.name.cmp(&right.name));
        for pair in definitions.windows(2) {
            if pair[0].name == pair[1].name {
                return Err(ToolRegistryError::DuplicateToolName(pair[0].name.clone()));
            }
        }
        Ok(definitions)
    }
}

#[derive(Component, Clone, Debug)]
pub struct ToolCommand(pub Result<AgentRequest, String>);

#[derive(Component, Clone, Debug)]
pub struct ToolQuery(pub Result<AgentRequest, String>);

#[derive(Component)]
struct RegisteredTool;

#[derive(Component)]
struct ToolAliases(pub(crate) Vec<String>);

#[derive(Component)]
struct ToolDescription(pub(crate) String);

#[derive(Component)]
struct ToolInputSchema(pub(crate) Value);

#[derive(Component)]
struct ToolAccess(pub(crate) ToolAvailability);

#[derive(Component, Clone, Copy)]
struct ToolDisclosurePolicy(ToolDisclosure);

#[derive(Component)]
struct ToolGroup(String);

#[derive(Component)]
struct ShellAware;

#[derive(Component, Clone, Debug)]
pub struct ToolDispatchError(pub String);

impl ToolDispatchError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[derive(Component, Default)]
struct NextToolOrder(u32);

#[derive(Clone, Copy, Component)]
pub struct ToolCall;

pub type AddedTool<T> = (With<ToolCall>, Added<T>);

type ToolTarget = vmux_ecs::EntityTarget<RegisteredTool>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tools_from_feature_manifest() {
        let manifest = FeatureManifest::parse(
            r#"(
                tools: [(
                        name: "test",
                        description: "Test",
                        input_schema: (type: Object),
                    )],
                name: "Tools fixture",
            )"#,
        );

        assert_eq!(manifest.tools[0].name, "test");
    }
}
