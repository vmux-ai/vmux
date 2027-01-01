use std::error::Error;
use std::fmt;
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use bevy_ecs::schedule::ApplyDeferred;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use vmux_api::protocol::{AgentCommandTool, AgentRequest};
use vmux_ecs::{HostShell, JsonArguments, RegistrationOrder, ToolCallSet};
use vmux_manifest::manifest::{FeatureManifest, Tool, ToolAvailability, ToolDisclosure};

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
        .add_systems(Startup, ApplyDeferred.in_set(ToolStartupRegistryFlushSet))
        .add_systems(Startup, register.in_set(ToolStartupManifestSet))
        .add_systems(Startup, ApplyDeferred.in_set(ToolStartupManifestFlushSet))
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
                DispatchFlush.in_set(ToolCallSet::Flush),
            ),
        )
        .add_systems(Update, (catalogs, invocations).in_set(ToolResolveSet))
        .add_systems(Update, ApplyDeferred.in_set(ToolResolveFlush))
        .add_systems(Update, parse.in_set(ToolRequestSet))
        .add_systems(Update, ApplyDeferred.in_set(ToolRequestFlush))
        .add_systems(Update, ApplyDeferred.in_set(DispatchFlush));
    }
}

#[derive(Clone, Copy)]
pub struct InputRegistration {
    pub(crate) name: &'static str,
    pub(crate) parse: fn(Entity, &Name, &JsonArguments, &mut Commands),
}

impl<T: Input> From<PhantomData<fn() -> T>> for InputRegistration {
    fn from(_: PhantomData<fn() -> T>) -> Self {
        Self {
            name: T::NAME,
            parse: |request, name, arguments, commands| match serde_json::from_value::<T>(
                arguments.0.clone(),
            )
            .map_err(|error| format!("{}: invalid arguments: {error}", name.as_str()))
            {
                Ok(arguments) => {
                    commands.entity(request).insert(arguments);
                }
                Err(message) => {
                    commands.entity(request).insert(ToolDispatchError(message));
                }
            },
        }
    }
}

pub trait Input: Component + DeserializeOwned {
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
            let group = String::from(&entry);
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
    calls: Query<(Entity, &Name, &JsonArguments, &ToolTarget), Added<Call>>,
    tools: Query<&Name, With<RegisteredTool>>,
    inputs: Query<&crate::input::RegisteredToolInput>,
    mut commands: Commands,
) {
    for (request, name, arguments, target) in &calls {
        let Ok(tool_name) = tools.get(Entity::from(*target)) else {
            commands.entity(request).insert(ToolDispatchError(format!(
                "tool {} has no registered input parser",
                name.as_str()
            )));
            continue;
        };
        let Some(binding) = inputs
            .iter()
            .find(|input| input.0.name == tool_name.as_str())
        else {
            commands.entity(request).insert(ToolDispatchError(format!(
                "tool {} has no registered input parser",
                name.as_str()
            )));
            continue;
        };
        (binding.0.parse)(request, name, arguments, &mut commands);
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
pub struct DispatchFlush;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Definition {
    pub name: String,
    pub description: String,
    pub input_schema: JsonSchema,
    #[serde(skip)]
    pub disclosure: ToolDisclosure,
    #[serde(skip)]
    pub group: String,
}

#[derive(QueryData)]
struct RegisteredToolData {
    entity: Entity,
    name: &'static Name,
    aliases: &'static ToolAliases,
    description: &'static ToolDescription,
    input_schema: &'static ToolInputSchema,
    access: &'static ToolAccess,
    disclosure: &'static ToolDisclosurePolicy,
    group: &'static ToolGroup,
    order: &'static RegistrationOrder,
    shell_aware: Option<&'static ShellAware>,
}

#[derive(Component, Clone, Copy)]
pub struct CatalogQuery;

#[derive(Component, Clone, Debug)]
pub struct Catalog(pub Vec<Definition>);

#[derive(Component, Clone, Copy)]
pub struct Invocation;

#[derive(Component, Clone, Copy)]
pub struct CommandFallback;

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
        Added<CatalogQuery>,
    >,
    tools: Query<RegisteredToolData, With<RegisteredTool>>,
    mut commands: Commands,
) {
    for (request_entity, shell, acp_session, acp_terminals) in &requests {
        let mut definitions = Vec::new();
        for tool in &tools {
            let allowed = match tool.access.0 {
                ToolAvailability::Always => true,
                ToolAvailability::OutsideAcpSession => !acp_session,
                ToolAvailability::WithoutAcpTerminals => !acp_terminals,
            };
            if !allowed {
                continue;
            }
            let mut description = tool.description.0.clone();
            if tool.shell_aware.is_some() {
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
                tool.order.0,
                Definition {
                    name: tool.name.as_str().to_string(),
                    description,
                    input_schema: JsonSchema::try_from(tool.input_schema.0.clone())
                        .expect("registered tool input schema is valid"),
                    disclosure: tool.disclosure.0,
                    group: tool.group.0.clone(),
                },
            ));
        }
        definitions.sort_by_key(|(order, _)| *order);
        let definitions = definitions
            .into_iter()
            .map(|(_, definition)| definition)
            .collect();
        commands.entity(request_entity).insert(Catalog(definitions));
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
            Has<CommandFallback>,
        ),
        Added<Invocation>,
    >,
    tools: Query<RegisteredToolData, With<RegisteredTool>>,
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
        for tool in &tools {
            if tool.name.as_str() != normalized
                && !tool.aliases.0.iter().any(|alias| alias == normalized)
            {
                continue;
            }
            let allowed = match tool.access.0 {
                ToolAvailability::Always => true,
                ToolAvailability::OutsideAcpSession => !acp_session,
                ToolAvailability::WithoutAcpTerminals => !acp_terminals,
            };
            if !allowed {
                commands
                    .entity(request_entity)
                    .insert(ToolDispatchError(format!(
                        "tool {normalized} is unavailable for ACP sessions"
                    )));
                matched = Some(());
                break;
            }
            commands.entity(request_entity).insert((
                Name::new(tool.name.as_str().to_string()),
                Call,
                ToolTarget::new(tool.entity),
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
                Call,
                UnclaimedToolInvocation,
            ));
        } else {
            commands
                .entity(request_entity)
                .insert(ToolDispatchError(format!("unknown tool: {normalized}")));
        }
    }
}

impl From<&Tool> for Definition {
    fn from(tool: &Tool) -> Self {
        Self {
            name: tool.name.clone(),
            description: tool.description.clone(),
            input_schema: tool.input_schema.clone(),
            disclosure: tool.disclosure,
            group: String::from(tool),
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

impl Error for ToolRegistryError {}

impl TryFrom<(Self, Vec<AgentCommandTool>)> for Catalog {
    type Error = ToolRegistryError;

    fn try_from(
        (mut catalog, commands): (Self, Vec<AgentCommandTool>),
    ) -> Result<Self, Self::Error> {
        for command in commands {
            let input_schema = Value::try_from(&command.input_schema)
                .map_err(|error| ToolRegistryError::InvalidCommandInputSchema(error.to_string()))?;
            let input_schema = JsonSchema::try_from(input_schema)
                .map_err(|error| ToolRegistryError::InvalidCommandInputSchema(error.to_string()))?;
            let trimmed = command.name.trim();
            let candidate = trimmed.split('_').next().unwrap_or(trimmed);
            let group = if candidate.is_empty() {
                "general".to_string()
            } else {
                candidate.to_string()
            };
            catalog.0.push(Definition {
                name: command.name,
                description: command.description,
                input_schema,
                disclosure: ToolDisclosure::Lazy,
                group,
            });
        }
        catalog.0.sort_by(|left, right| left.name.cmp(&right.name));
        for pair in catalog.0.windows(2) {
            if pair[0].name == pair[1].name {
                return Err(ToolRegistryError::DuplicateToolName(pair[0].name.clone()));
            }
        }
        Ok(catalog)
    }
}

#[derive(Component, Clone, Debug)]
pub struct CommandCall(pub Result<AgentRequest, String>);

#[derive(Component, Clone, Debug)]
pub struct QueryCall(pub Result<AgentRequest, String>);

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

#[derive(Component, Default)]
struct NextToolOrder(u32);

#[derive(Clone, Copy, Component)]
pub struct Call;

#[derive(QueryFilter)]
pub struct AddedTool<T: Component> {
    _call: With<Call>,
    _added: Added<T>,
}

type ToolTarget = vmux_ecs::EntityTarget<RegisteredTool>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tools_from_feature_manifest() {
        let manifest = FeatureManifest::try_from(
            r#"(
                tools: [(
                        name: "test",
                        description: "Test",
                        input_schema: (type: Object),
                    )],
                name: "Tools fixture",
            )"#,
        )
        .unwrap();

        assert_eq!(manifest.tools[0].name, "test");
    }
}
