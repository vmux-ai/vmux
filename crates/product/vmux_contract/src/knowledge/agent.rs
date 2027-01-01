use std::fmt::Write as _;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_knowledge::outline::{HeadingSpan, NoteOutline, NotePatcher, SectionRangeFn};
use vmux_knowledge::{
    LinkSyntax, LiveIndex, Lookup, Note, NoteIndex, PatchedVaultNote, ResolvedNoteEntity,
    SearchHit, SearchMatch, SearchMatcher, UserVault, Vault, WrittenVaultNote,
};

use super::tool::{
    AgentListKnowledge, AgentOutlineKnowledge, AgentPatchKnowledge, AgentReadKnowledge,
    AgentSearchKnowledge, AgentWriteKnowledge,
};
use crate::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use crate::layout::pane::OpenBesideRequest;
use crate::layout::stack::FocusedStack;

pub struct KnowledgeAgentPlugin;

impl Plugin for KnowledgeAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AgentRequestRoutePlugin::<AgentListKnowledge>::default(),
            AgentRequestRoutePlugin::<AgentOutlineKnowledge>::default(),
            AgentRequestRoutePlugin::<AgentSearchKnowledge>::default(),
            AgentRequestRoutePlugin::<AgentReadKnowledge>::default(),
            AgentRequestRoutePlugin::<AgentWriteKnowledge>::default(),
            AgentRequestRoutePlugin::<AgentPatchKnowledge>::default(),
        ))
        .add_systems(
            Update,
            (
                list.pipe(send_responses),
                outline.pipe(send_responses),
                search.pipe(send_responses),
                read.pipe(send_responses),
                write.pipe(send_responses),
                patch.pipe(send_responses),
            )
                .after(AgentRequestRouteSet),
        );
    }
}

fn list(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentListKnowledge>>,
    indexes: Query<(Entity, &NoteIndex), With<LiveIndex>>,
    notes: Query<(&Note, &Name, &ChildOf)>,
) -> Vec<AgentCommandResponse> {
    let index = indexes.single().ok();
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let result = match index {
            Some((owner, index)) if index.loaded => {
                let root = index.root.as_path();
                let folder_filter = command
                    .folder
                    .as_deref()
                    .map(|value| value.trim().trim_matches('/').to_ascii_lowercase());
                let tag_filter = command
                    .tag
                    .as_deref()
                    .map(|value| value.trim().trim_start_matches('#').to_ascii_lowercase());
                let mut rows = Vec::new();
                for (note, name, parent) in &notes {
                    if parent.parent() != owner {
                        continue;
                    }
                    let rel = note
                        .path
                        .strip_prefix(root)
                        .unwrap_or(&note.path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    if let Some(folder) = &folder_filter
                        && !rel.to_ascii_lowercase().starts_with(&format!("{folder}/"))
                    {
                        continue;
                    }
                    let (tags, summary) = <(Vec<String>, String)>::from(NoteOutline(&note.text));
                    if let Some(wanted) = &tag_filter
                        && !tags.iter().any(|tag| tag.eq_ignore_ascii_case(wanted))
                    {
                        continue;
                    }
                    let mut row = format!("{rel} | {}", name.as_str());
                    if !tags.is_empty() {
                        let _ = write!(row, " [{}]", tags.join(", "));
                    }
                    let _ = write!(row, " ({}L)", note.text.lines().count());
                    if !summary.is_empty() {
                        let _ = write!(row, " — {summary}");
                    }
                    rows.push((rel, row));
                }
                rows.sort_by(|left, right| left.0.cmp(&right.0));
                rows.truncate(usize::from(command.limit));
                if rows.is_empty() {
                    AgentCommandResult::Text("No Knowledge notes matched.".to_string())
                } else {
                    let body: Vec<_> = rows.into_iter().map(|(_, line)| line).collect();
                    AgentCommandResult::Text(body.join("\n"))
                }
            }
            Some(_) => AgentCommandResult::Error(
                "Knowledge index is still loading; retry shortly.".to_string(),
            ),
            None => AgentCommandResult::Error(
                "Knowledge is unavailable in this vmux session.".to_string(),
            ),
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn outline(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentOutlineKnowledge>>,
    indexes: Query<(&NoteIndex, Option<&Lookup>), With<LiveIndex>>,
    notes: Query<(&Note, &Name)>,
) -> Vec<AgentCommandResponse> {
    let index = indexes.single().ok();
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let result = match index {
            Some((index, lookup)) if index.loaded => {
                let source_path = index.root.join("index.md");
                let found = lookup
                    .and_then(|lookup| {
                        ResolvedNoteEntity::from((
                            index,
                            lookup,
                            source_path.as_path(),
                            LinkSyntax::Wiki,
                            command.path.as_str(),
                        ))
                        .0
                    })
                    .and_then(|entity| notes.get(entity).ok());
                match found {
                    Some((note, name)) => {
                        let source = note
                            .path
                            .strip_prefix(&index.root)
                            .unwrap_or(&note.path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        let (tags, summary) =
                            <(Vec<String>, String)>::from(NoteOutline(&note.text));
                        let headings = Vec::<HeadingSpan>::from(NoteOutline(&note.text));
                        let mut out = vec![
                            format!("Source: {source}"),
                            format!("Title: {}", name.as_str()),
                            format!("Lines: {}", note.text.lines().count()),
                        ];
                        if !tags.is_empty() {
                            out.push(format!("Tags: {}", tags.join(", ")));
                        }
                        if !summary.is_empty() {
                            out.push(format!("Summary: {summary}"));
                        }
                        if headings.is_empty() {
                            out.push("Sections: (none)".to_string());
                        } else {
                            out.push("Sections:".to_string());
                            for span in headings {
                                let indent = "  ".repeat(usize::from(span.level.saturating_sub(1)));
                                out.push(format!(
                                    "{indent}- {} (L{}-L{})",
                                    span.title, span.line_start, span.line_end
                                ));
                            }
                        }
                        AgentCommandResult::Text(out.join("\n"))
                    }
                    None => AgentCommandResult::Error(format!(
                        "Knowledge note not found: {}",
                        command.path.trim()
                    )),
                }
            }
            Some(_) => AgentCommandResult::Error(
                "Knowledge index is still loading; retry shortly.".to_string(),
            ),
            None => AgentCommandResult::Error(
                "Knowledge is unavailable in this vmux session.".to_string(),
            ),
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn search(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSearchKnowledge>>,
    indexes: Query<(Entity, &NoteIndex), With<LiveIndex>>,
    notes: Query<(&Note, &Name, &ChildOf)>,
) -> Vec<AgentCommandResponse> {
    let index = indexes.single().ok();
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let result = match index {
            Some((owner, index)) if index.loaded => {
                let query = command.query.trim().to_lowercase();
                let mut matches = Vec::new();
                if !query.is_empty() {
                    let terms = query.split_whitespace().collect::<Vec<_>>();
                    let matcher = SearchMatcher {
                        query: &query,
                        terms: &terms,
                    };
                    for (note, name, parent) in &notes {
                        if parent.parent() == owner
                            && let Some(hit) =
                                Option::<SearchHit>::from(SearchMatch(matcher, note, name))
                        {
                            matches.push(hit);
                        }
                    }
                    matches.sort_by(|left, right| {
                        right
                            .score
                            .cmp(&left.score)
                            .then_with(|| {
                                left.title.to_lowercase().cmp(&right.title.to_lowercase())
                            })
                            .then_with(|| left.path.cmp(&right.path))
                    });
                    matches.truncate(usize::from(command.limit));
                }
                if matches.is_empty() {
                    AgentCommandResult::Text(format!(
                        "No Knowledge matches for: {}",
                        command.query.trim()
                    ))
                } else {
                    let root = index.root.as_path();
                    let mut rows = Vec::new();
                    for item in matches {
                        let path = item
                            .path
                            .strip_prefix(root)
                            .unwrap_or(&item.path)
                            .to_string_lossy()
                            .replace('\\', "/");
                        rows.push(format!(
                            "{}:{}: {} — {}",
                            path,
                            item.line + 1,
                            item.title,
                            item.preview
                        ));
                    }
                    AgentCommandResult::Text(rows.join("\n"))
                }
            }
            Some(_) => AgentCommandResult::Error(
                "Knowledge index is still loading; retry shortly.".to_string(),
            ),
            None => AgentCommandResult::Error(
                "Knowledge is unavailable in this vmux session.".to_string(),
            ),
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn read(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentReadKnowledge>>,
    indexes: Query<(&NoteIndex, Option<&Lookup>), With<LiveIndex>>,
    notes: Query<(&Note, &Name)>,
) -> Vec<AgentCommandResponse> {
    let index = indexes.single().ok();
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let result = match index {
            Some((index, lookup)) if index.loaded => {
                let source_path = index.root.join("index.md");
                let found = lookup
                    .and_then(|lookup| {
                        ResolvedNoteEntity::from((
                            index,
                            lookup,
                            source_path.as_path(),
                            LinkSyntax::Wiki,
                            command.path.as_str(),
                        ))
                        .0
                    })
                    .and_then(|entity| notes.get(entity).ok());
                match found {
                    Some((note, name)) => {
                        let lines = note.text.lines().collect::<Vec<_>>();
                        let range = if let Some(section) = &command.section {
                            SectionRangeFn::from(NotePatcher(&note.text))(section.as_str())
                                .map(|(start, end)| (start.saturating_sub(1), end.min(lines.len())))
                                .ok_or_else(|| {
                                    format!(
                                        "Knowledge section '{}' not found in {}",
                                        section,
                                        command.path.trim()
                                    )
                                })
                        } else {
                            let start = command.line.saturating_sub(1) as usize;
                            if lines.is_empty() && start == 0 {
                                Ok((0, 0))
                            } else if start >= lines.len() {
                                Err(format!(
                                    "Knowledge line {} exceeds note length {}",
                                    command.line,
                                    lines.len()
                                ))
                            } else {
                                let end = start
                                    .saturating_add(command.limit as usize)
                                    .min(lines.len());
                                Ok((start, end))
                            }
                        };
                        match range {
                            Ok((start, end)) => {
                                let source = note
                                    .path
                                    .strip_prefix(&index.root)
                                    .unwrap_or(&note.path)
                                    .to_string_lossy()
                                    .replace('\\', "/");
                                let body = lines[start..end]
                                    .iter()
                                    .enumerate()
                                    .map(|(offset, value)| {
                                        format!("{} | {}", start + offset + 1, value)
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                AgentCommandResult::Text(format!(
                                    "Source: {source}\nTitle: {}\nLines {}-{}\n\n{body}",
                                    name.as_str(),
                                    start + 1,
                                    end,
                                ))
                            }
                            Err(error) => AgentCommandResult::Error(error),
                        }
                    }
                    None => AgentCommandResult::Error(format!(
                        "Knowledge note not found: {}",
                        command.path.trim()
                    )),
                }
            }
            Some(_) => AgentCommandResult::Error(
                "Knowledge index is still loading; retry shortly.".to_string(),
            ),
            None => AgentCommandResult::Error(
                "Knowledge is unavailable in this vmux session.".to_string(),
            ),
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn write(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentWriteKnowledge>>,
    agents: Query<(&ProcessId, &ChildOf)>,
    child_of: Query<&ChildOf>,
    active_pane: FocusedStack,
    mut open: MessageWriter<OpenBesideRequest>,
) -> Vec<AgentCommandResponse> {
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let target_pane = agents
            .iter()
            .find(|(id, _)| **id == command.anchor)
            .and_then(|(_, stack)| child_of.get(stack.parent()).ok().map(ChildOf::parent))
            .or_else(|| active_pane.local().pane);
        let result = match target_pane {
            None => AgentCommandResult::Error("agent pane not found".to_string()),
            Some(pane) => match WrittenVaultNote::try_from((
                Vault::from(UserVault).root.as_path(),
                command.path.as_deref(),
                command.title.as_str(),
                command.content.as_str(),
            )) {
                Ok(WrittenVaultNote(path)) => {
                    open.write(OpenBesideRequest {
                        pane,
                        direction: None,
                        url: String::from(vmux_path::FileUrlLocation(&path, None, None, None)),
                        request_id: None,
                        focus: false,
                    });
                    AgentCommandResult::Text(format!("Knowledge saved: {}", path.display()))
                }
                Err(error) => AgentCommandResult::Error(error),
            },
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn patch(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentPatchKnowledge>>,
    agents: Query<(&ProcessId, &ChildOf)>,
    child_of: Query<&ChildOf>,
    active_pane: FocusedStack,
    mut open: MessageWriter<OpenBesideRequest>,
) -> Vec<AgentCommandResponse> {
    let mut responses = Vec::new();
    for request in requests.read() {
        let command = &request.payload;
        let target_pane = command
            .anchor
            .and_then(|anchor| {
                agents
                    .iter()
                    .find(|(id, _)| **id == anchor)
                    .and_then(|(_, stack)| child_of.get(stack.parent()).ok().map(ChildOf::parent))
            })
            .or_else(|| active_pane.local().pane);
        let result = match PatchedVaultNote::try_from((
            Vault::from(UserVault).root.as_path(),
            command.path.as_str(),
            command.section.as_deref(),
            command.content.as_str(),
            command.replace_section,
        )) {
            Ok(PatchedVaultNote(path)) => {
                if let Some(pane) = target_pane {
                    open.write(OpenBesideRequest {
                        pane,
                        direction: None,
                        url: String::from(vmux_path::FileUrlLocation(&path, None, None, None)),
                        request_id: None,
                        focus: false,
                    });
                }
                AgentCommandResult::Text(format!("Knowledge patched: {}", path.display()))
            }
            Err(error) => AgentCommandResult::Error(error),
        };
        responses.push(AgentCommandResponse::from((request.reply, result)));
    }
    responses
}

fn send_responses(
    In(outcomes): In<Vec<AgentCommandResponse>>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for response in outcomes {
        responses.write(response);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentReply, AgentRequestDispatchPlugin, CommandOrigin};
    use vmux_api::protocol::AgentRequestId;
    use vmux_knowledge::{
        KnowledgeGraphPlugin, LiveIndex, MaterializeSnapshot, NoteIndex, RawNote, RawSnapshot,
    };

    #[test]
    fn read_knowledge_handles_empty_note_without_panicking() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let mut app = App::new();
        app.add_plugins((
            AgentRequestDispatchPlugin,
            KnowledgeGraphPlugin,
            KnowledgeAgentPlugin,
        ))
        .add_message::<OpenBesideRequest>();
        let owner = app
            .world_mut()
            .spawn((NoteIndex::default(), LiveIndex))
            .id();
        app.world_mut().flush();
        app.world_mut().trigger(MaterializeSnapshot {
            entity: owner,
            snapshot: RawSnapshot {
                root: root.clone(),
                files: vec![RawNote {
                    path: root.join("empty.md"),
                    text: String::new(),
                }],
            },
        });
        app.world_mut().flush();

        app.world_mut()
            .write_message(AgentRequestMessage::<AgentReadKnowledge> {
                reply: AgentReply {
                    request_id: AgentRequestId([1; 16]),
                },
                origin: CommandOrigin::User,
                payload: AgentReadKnowledge {
                    anchor: None,
                    path: "empty.md".to_string(),
                    section: None,
                    line: 2,
                    limit: 10,
                },
            });
        app.world_mut()
            .write_message(AgentRequestMessage::<AgentReadKnowledge> {
                reply: AgentReply {
                    request_id: AgentRequestId([2; 16]),
                },
                origin: CommandOrigin::User,
                payload: AgentReadKnowledge {
                    anchor: None,
                    path: "empty.md".to_string(),
                    section: None,
                    line: 1,
                    limit: 10,
                },
            });
        app.update();

        let responses: Vec<AgentCommandResponse> = app
            .world_mut()
            .resource_mut::<Messages<AgentCommandResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 2);
        assert!(matches!(
            &responses[0].result,
            AgentCommandResult::Error(message) if message.contains("exceeds note length 0")
        ));
        assert!(matches!(
            &responses[1].result,
            AgentCommandResult::Text(body) if body.contains("Source: empty.md")
        ));
    }
}
