use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::any_with_component;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest, ProcessId};
use vmux_ecs::{ProcessAnchor, ToolCallSet};
use vmux_tool::{CommandCall, ToolInputPlugin};

#[vmux_api::agent]
pub(super) struct AgentListKnowledge {
    pub folder: Option<String>,
    pub tag: Option<String>,
    pub limit: u16,
}

#[vmux_api::agent]
pub(super) struct AgentOutlineKnowledge {
    pub path: String,
}

#[vmux_api::agent]
pub(super) struct AgentWriteKnowledge {
    pub anchor: ProcessId,
    pub path: Option<String>,
    pub title: String,
    pub content: String,
}

#[vmux_api::agent]
pub(super) struct AgentPatchKnowledge {
    pub anchor: Option<ProcessId>,
    pub path: String,
    pub section: Option<String>,
    pub content: String,
    pub replace_section: bool,
}

#[vmux_api::agent]
pub(super) struct AgentSearchKnowledge {
    pub anchor: Option<ProcessId>,
    pub query: String,
    pub limit: u16,
}

#[vmux_api::agent]
pub(super) struct AgentReadKnowledge {
    pub anchor: Option<ProcessId>,
    pub path: String,
    pub section: Option<String>,
    pub line: u32,
    pub limit: u32,
}

pub struct KnowledgeToolPlugin;

impl Plugin for KnowledgeToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<ListKnowledge>::default(),
            ToolInputPlugin::<OutlineKnowledge>::default(),
            ToolInputPlugin::<SearchKnowledge>::default(),
            ToolInputPlugin::<ReadKnowledge>::default(),
            ToolInputPlugin::<WriteKnowledge>::default(),
            ToolInputPlugin::<PatchKnowledge>::default(),
        ))
        .add_systems(
            Update,
            (
                list.pipe(apply_invocations)
                    .run_if(any_with_component::<ListKnowledge>),
                outline
                    .pipe(apply_invocations)
                    .run_if(any_with_component::<OutlineKnowledge>),
                search
                    .pipe(apply_invocations)
                    .run_if(any_with_component::<SearchKnowledge>),
                read.pipe(apply_invocations)
                    .run_if(any_with_component::<ReadKnowledge>),
                write
                    .pipe(apply_invocations)
                    .run_if(any_with_component::<WriteKnowledge>),
                patch
                    .pipe(apply_invocations)
                    .run_if(any_with_component::<PatchKnowledge>),
            )
                .in_set(ToolCallSet::Dispatch),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListKnowledge {
    folder: Option<String>,
    tag: Option<String>,
    limit: Option<u64>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct OutlineKnowledge {
    path: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchKnowledge {
    query: String,
    limit: Option<u64>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadKnowledge {
    path: String,
    section: Option<String>,
    line: Option<u64>,
    limit: Option<u64>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteKnowledge {
    path: Option<String>,
    title: String,
    content: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchKnowledge {
    path: String,
    section: Option<String>,
    content: String,
    mode: Option<String>,
}

fn list(
    requests: Query<(Entity, &ListKnowledge), Added<ListKnowledge>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let limit = args.limit.unwrap_or(50);
        let command = if !(1..=200).contains(&limit) {
            Err("list_knowledge.limit must be between 1 and 200".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentListKnowledge {
                folder: args
                    .folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                tag: args
                    .tag
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                limit: limit as u16,
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn outline(
    requests: Query<(Entity, &OutlineKnowledge), Added<OutlineKnowledge>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let path = args.path.trim();
        let command = if path.is_empty() {
            Err("outline_knowledge.path is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentOutlineKnowledge {
                path: path.to_owned(),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn search(
    requests: Query<(Entity, Option<&ProcessAnchor>, &SearchKnowledge), Added<SearchKnowledge>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, anchor, args) in &requests {
        let query = args.query.trim();
        let limit = args.limit.unwrap_or(20);
        let command = if query.is_empty() {
            Err("search_knowledge.query is empty".to_string())
        } else if !(1..=100).contains(&limit) {
            Err("search_knowledge.limit must be between 1 and 100".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSearchKnowledge {
                anchor: anchor.map(|anchor| anchor.0),
                query: query.to_string(),
                limit: limit as u16,
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn read(
    requests: Query<(Entity, Option<&ProcessAnchor>, &ReadKnowledge), Added<ReadKnowledge>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, anchor, args) in &requests {
        let path = args.path.trim();
        let line = args.line.unwrap_or(1);
        let limit = args.limit.unwrap_or(200);
        let command = if path.is_empty() {
            Err("read_knowledge.path is empty".to_string())
        } else if line == 0 || line > u32::MAX as u64 {
            Err("read_knowledge.line must be at least 1".to_string())
        } else if !(1..=2_000).contains(&limit) {
            Err("read_knowledge.limit must be between 1 and 2000".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentReadKnowledge {
                anchor: anchor.map(|anchor| anchor.0),
                path: path.to_string(),
                section: args
                    .section
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                line: line as u32,
                limit: limit as u32,
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn write(
    requests: Query<
        (Entity, &Name, Option<&ProcessAnchor>, &WriteKnowledge),
        Added<WriteKnowledge>,
    >,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, name, anchor, args) in &requests {
        let command = anchor
            .map(|anchor| anchor.0)
            .ok_or_else(|| {
                format!(
                    "{} requires an agent anchor (not available to this client)",
                    name.as_str()
                )
            })
            .and_then(|anchor| {
                let path = args
                    .path
                    .as_deref()
                    .map(str::trim)
                    .filter(|path| !path.is_empty());
                let title = args.title.trim();
                if title.is_empty() {
                    return Err("write_knowledge.title is empty".to_string());
                }
                let content = args.content.trim();
                if content.is_empty() {
                    return Err("write_knowledge.content is empty".to_string());
                }
                AgentRequest::try_from(AgentPayload(&AgentWriteKnowledge {
                    anchor,
                    path: path.map(str::to_string),
                    title: title.to_string(),
                    content: content.to_string(),
                }))
            });
        outcomes.push((entity, command));
    }
    outcomes
}

fn patch(
    requests: Query<(Entity, Option<&ProcessAnchor>, &PatchKnowledge), Added<PatchKnowledge>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, anchor, args) in &requests {
        let path = args.path.trim();
        let content = args.content.trim();
        let replace_section = match args.mode.as_deref().map(str::trim) {
            None | Some("") | Some("append") => Ok(false),
            Some("replace_section") => Ok(true),
            Some(other) => Err(format!(
                "patch_knowledge.mode must be 'append' or 'replace_section', got '{other}'"
            )),
        };
        let command = replace_section.and_then(|replace_section| {
            if path.is_empty() {
                return Err("patch_knowledge.path is empty".to_string());
            }
            if content.is_empty() {
                return Err("patch_knowledge.content is empty".to_string());
            }
            AgentRequest::try_from(AgentPayload(&AgentPatchKnowledge {
                anchor: anchor.map(|anchor| anchor.0),
                path: path.to_owned(),
                section: args
                    .section
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                content: content.to_owned(),
                replace_section,
            }))
        });
        outcomes.push((entity, command));
    }
    outcomes
}

fn apply_invocations(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(CommandCall(command));
    }
}
