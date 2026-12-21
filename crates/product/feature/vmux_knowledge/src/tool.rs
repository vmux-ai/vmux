use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::protocol::{AgentPayload, AgentRequest};
use vmux_ecs::ProcessAnchor;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{ToolCommand, ToolDispatchSet};

use crate::host::{
    AgentListKnowledge, AgentOutlineKnowledge, AgentPatchKnowledge, AgentReadKnowledge,
    AgentSearchKnowledge, AgentWriteKnowledge,
};

pub struct KnowledgeToolPlugin;

impl Plugin for KnowledgeToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_systems(
                Update,
                (list, outline, search, read, write, patch).in_set(ToolDispatchSet),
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

fn list(mut commands: Commands, requests: Query<(Entity, &ListKnowledge), Added<ListKnowledge>>) {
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn outline(
    mut commands: Commands,
    requests: Query<(Entity, &OutlineKnowledge), Added<OutlineKnowledge>>,
) {
    for (entity, args) in &requests {
        let path = args.path.trim();
        let command = if path.is_empty() {
            Err("outline_knowledge.path is empty".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentOutlineKnowledge {
                path: path.to_owned(),
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn search(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &SearchKnowledge), Added<SearchKnowledge>>,
) {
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn read(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &ReadKnowledge), Added<ReadKnowledge>>,
) {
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn write(
    mut commands: Commands,
    requests: Query<
        (Entity, &Name, Option<&ProcessAnchor>, &WriteKnowledge),
        Added<WriteKnowledge>,
    >,
) {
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn patch(
    mut commands: Commands,
    requests: Query<(Entity, Option<&ProcessAnchor>, &PatchKnowledge), Added<PatchKnowledge>>,
) {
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
        commands.entity(entity).insert(ToolCommand(command));
    }
}
