use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use vmux_api::protocol::{
    AgentFileSearch, AgentFileTouched, AgentPayload, FileTouchKind, ProcessId,
};
use vmux_contract::agent::{AgentRequestDispatchSet, AgentRequestReady};
use vmux_contract::event::{
    ExplorerSearchFile, ExplorerSearchMatch, FILE_PAGE_URL, FileViewMode, FileViewModeRequest,
    GlobalSearchRequest,
};
use vmux_contract::layout::pane::{OpenBesideRequest, Pane};
use vmux_contract::layout::stack::{ActivatePane, ActiveStack, ProfileId, Stack};
use vmux_contract::layout::tab::Tab;
use vmux_contract::session::{LiveViewPolicy, Session, SessionId};
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_ecs::{
    DomainSet, EntityTarget, LayoutSet, PageMetadata, PageOpenRequest, PageOpenTarget,
    PipelinePlugin, ProcessAnchor, ProcessPresentationRequest,
};
use vmux_git::DiffSource;
use vmux_git::worktree::{TabDirectoryObservationKind, TabDirectoryObserved};
use vmux_path::FileUrlLocation;
use vmux_transport::ServiceMessageSet;

use crate::AgentSettings;
use crate::host::event::{AcpTerminalCreated, CommandOrigin};

pub(super) struct FollowPlugin;

impl Plugin for FollowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<ActivatePane>()
            .add_message::<PageOpenRequest>()
            .add_message::<OpenBesideRequest>()
            .add_message::<TabDirectoryObserved>()
            .add_message::<GlobalSearchRequest>()
            .add_message::<ResolvedFileTouch>()
            .add_message::<PendingFilePreview>()
            .add_message::<FileTouchCandidate>()
            .add_message::<PlannedFilePreview>()
            .add_message::<AcpTerminalCreated>()
            .configure_sets(
                Update,
                (FollowPhase::Resolve, FollowPhase::Plan, FollowPhase::Apply)
                    .chain()
                    .before(LayoutSet::TabDirectoryRebind)
                    .in_set(DomainSet::Command)
                    .after(ServiceMessageSet)
                    .after(super::command::CommandSet::Commands)
                    .after(AgentRequestDispatchSet),
            )
            .add_systems(Update, present_process.after(ServiceMessageSet))
            .add_systems(
                Update,
                (resolve_file_touch, queue_file_preview)
                    .chain()
                    .in_set(FollowPhase::Resolve),
            )
            .add_systems(
                Update,
                (resolve_file_panes, plan_file_touch)
                    .chain()
                    .in_set(FollowPhase::Plan),
            )
            .add_systems(
                Update,
                (apply_file_touch, file_search)
                    .chain()
                    .in_set(FollowPhase::Apply),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FollowPhase {
    Resolve,
    Plan,
    Apply,
}

#[derive(Message, Clone)]
struct ResolvedFileTouch {
    anchor: ProcessId,
    agent_pane: Entity,
    url: String,
    user_origin: bool,
    kind: FileTouchKind,
}

#[derive(Message, Clone)]
struct PendingFilePreview {
    profile_key: String,
    agent_pane: Entity,
    url: String,
    user_origin: bool,
    kind: FileTouchKind,
}

#[derive(Message, Clone)]
struct FileTouchCandidate {
    panes: Vec<Entity>,
    existing_pane: Option<Entity>,
    open_as_tabs: bool,
    profile_key: String,
    agent_pane: Entity,
    url: String,
    user_origin: bool,
}

#[derive(Message, Clone)]
struct PlannedFilePreview {
    profile_key: String,
    agent_pane: Entity,
    url: String,
    target_stack: Option<Entity>,
    navigate_target: bool,
    activate_pane: Option<Entity>,
    focus_beside: bool,
}

fn resolve_file_touch(
    mut reader: PopulatedMessageReader<AgentRequestReady>,
    agent_terms: Query<(&ProcessId, &ChildOf)>,
    nodes: Query<(Option<&ChildOf>, Has<Tab>)>,
    mut observations: MessageWriter<TabDirectoryObserved>,
    mut resolved: MessageWriter<ResolvedFileTouch>,
) {
    for request in reader.read() {
        let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentFileTouched>>::try_from(&request.request)
        else {
            continue;
        };
        let anchor = command.anchor;
        let path = &command.path;
        let kind = command.kind;
        if let CommandOrigin::Agent {
            anchor: Some(origin_anchor),
            ..
        } = &request.origin
            && *origin_anchor != anchor
        {
            continue;
        }
        if kind == FileTouchKind::Read
            && Path::new(path).file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
        {
            continue;
        }
        let Some(agent_pane) = agent_terms
            .iter()
            .find(|(pid, _)| **pid == anchor)
            .and_then(|(_, term_co)| nodes.get(term_co.get()).ok())
            .and_then(|(parent, _)| parent.map(Relationship::get))
        else {
            continue;
        };
        let mut current = agent_pane;
        let mut tab = None;
        while let Ok((parent, is_tab)) = nodes.get(current) {
            if is_tab {
                tab = Some(current);
                break;
            }
            let Some(parent) = parent else {
                break;
            };
            current = parent.get();
        }
        if let Some(tab) = tab {
            let obs_kind = match kind {
                FileTouchKind::Read => TabDirectoryObservationKind::Read,
                FileTouchKind::Edit => TabDirectoryObservationKind::Edit,
            };
            observations.write(TabDirectoryObserved {
                tab,
                path: PathBuf::from(path),
                kind: obs_kind,
            });
        }
        resolved.write(ResolvedFileTouch {
            anchor,
            agent_pane,
            url: String::from(FileUrlLocation(
                Path::new(path),
                command.line,
                command.col,
                command.end_col,
            )),
            user_origin: matches!(request.origin, CommandOrigin::User),
            kind,
        });
    }
}

fn queue_file_preview(
    mut reader: PopulatedMessageReader<ResolvedFileTouch>,
    agent_terms: Query<(&ProcessId, &ChildOf)>,
    session_targets: Query<&EntityTarget<Session>>,
    session_anchors: Query<(&ProcessAnchor, &LiveViewPolicy, Option<&SessionId>), With<Session>>,
    live_views: Query<(&LiveViewPolicy, Option<&SessionId>)>,
    settings: Query<&AgentSettings>,
    mut previews: MessageWriter<PendingFilePreview>,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for touch in reader.read() {
        let anchor = touch.anchor;
        let matched = session_anchors
            .iter()
            .find(|(process_anchor, _, _)| process_anchor.0 == anchor)
            .map(|(_, policy, id)| (policy.editor, id))
            .or_else(|| {
                let (_, term_co) = agent_terms.iter().find(|(pid, _)| **pid == anchor)?;
                let target = session_targets.get(term_co.parent()).ok()?;
                let (policy, id) = live_views.get(Entity::from(*target)).ok()?;
                Some((policy.editor, id))
            });
        let allow_follow = matched
            .map(|(editor, _)| editor)
            .unwrap_or(settings.follow_files);
        if !allow_follow {
            continue;
        }
        let profile_key = matched
            .and_then(|(_, id)| id.map(|id| id.0.clone()))
            .unwrap_or_else(|| format!("{anchor:?}"));
        previews.write(PendingFilePreview {
            profile_key,
            agent_pane: touch.agent_pane,
            url: touch.url.clone(),
            user_origin: touch.user_origin,
            kind: touch.kind,
        });
    }
}

fn resolve_file_panes(
    mut reader: PopulatedMessageReader<PendingFilePreview>,
    nodes: Query<(
        Option<&ChildOf>,
        Option<&Children>,
        Has<Pane>,
        Has<Stack>,
        Has<Tab>,
    )>,
    file_pages: Query<(&ChildOf, &PageMetadata)>,
    manifests: Query<&PageManifest>,
    mut file_view_mode: Option<MessageWriter<FileViewModeRequest>>,
    mut candidates: MessageWriter<FileTouchCandidate>,
) {
    let mut grouped: HashMap<Entity, Vec<PendingFilePreview>> = HashMap::new();
    let mut request_diff_mode = false;
    for preview in reader.read() {
        request_diff_mode |= preview.kind == FileTouchKind::Edit;
        grouped
            .entry(preview.agent_pane)
            .or_default()
            .push(preview.clone());
    }
    if request_diff_mode && let Some(file_view_mode) = file_view_mode.as_mut() {
        file_view_mode.write(FileViewModeRequest(FileViewMode::Diff));
    }
    let ancestor_tab = |mut current: Entity| {
        while let Ok((parent, _, _, _, is_tab)) = nodes.get(current) {
            if is_tab {
                return Some(current);
            }
            current = parent?.get();
        }
        None
    };
    let parent_of = |e: Entity| nodes.get(e).ok().and_then(|n| n.0.map(Relationship::get));
    let is_file = |url: &str| PagePlacement::same_group(manifests.iter(), url, FILE_PAGE_URL);
    for (agent_pane, previews) in grouped {
        let mut deduped: Vec<PendingFilePreview> = Vec::new();
        if previews.iter().all(|p| p.kind == FileTouchKind::Read) {
            deduped.extend(previews.into_iter().last());
        } else {
            for preview in previews {
                match deduped
                    .iter_mut()
                    .find(|e| PagePlacement::reuses_urls(manifests.iter(), &preview.url, &e.url))
                {
                    Some(existing) => *existing = preview,
                    None => deduped.push(preview),
                }
            }
        }
        let mut panes = Vec::new();
        if let Some(agent_tab) = ancestor_tab(agent_pane) {
            let agent_parent = parent_of(agent_pane);
            for (page_child, meta) in &file_pages {
                let Some(pane) = is_file(&meta.url)
                    .then(|| parent_of(page_child.get()))
                    .flatten()
                else {
                    continue;
                };
                if pane == agent_pane
                    || ancestor_tab(pane) != Some(agent_tab)
                    || panes.contains(&pane)
                {
                    continue;
                }
                let Ok((_, Some(children), true, _, _)) = nodes.get(pane) else {
                    continue;
                };
                let mut stacks = children
                    .iter()
                    .filter(|s| nodes.get(*s).is_ok_and(|n| n.3))
                    .peekable();
                if stacks.peek().is_some()
                    && stacks.all(|s| {
                        file_pages
                            .iter()
                            .any(|(co, m)| co.get() == s && is_file(&m.url))
                    })
                {
                    panes.push(pane);
                }
            }
            panes.sort_by_key(|pane| parent_of(*pane) != agent_parent);
        }
        let existing_pane = panes.first().copied();
        let open_as_tabs = deduped.len() > 1;
        for preview in deduped {
            candidates.write(FileTouchCandidate {
                panes: panes.clone(),
                existing_pane,
                open_as_tabs,
                profile_key: preview.profile_key,
                agent_pane: preview.agent_pane,
                url: preview.url,
                user_origin: preview.user_origin,
            });
        }
    }
}

fn plan_file_touch(
    mut candidates: PopulatedMessageReader<FileTouchCandidate>,
    child_of: Query<&ChildOf>,
    file_pages: Query<(&ChildOf, &PageMetadata, Option<&DiffSource>)>,
    manifests: Query<&PageManifest>,
    mut planned: MessageWriter<PlannedFilePreview>,
) {
    let is_file = |url: &str| PagePlacement::same_group(manifests.iter(), url, FILE_PAGE_URL);
    for preview in candidates.read() {
        let mut target = None;
        if !preview.open_as_tabs {
            let mut fallback = None;
            'search: for pane in &preview.panes {
                for (page_co, meta, diff) in &file_pages {
                    let stack = page_co.get();
                    if !is_file(&meta.url)
                        || child_of.get(stack).ok().map(Relationship::get) != Some(*pane)
                    {
                        continue;
                    }
                    let dirty = diff.is_some_and(|source| source.dirty);
                    if PagePlacement::reuses_urls(manifests.iter(), &preview.url, &meta.url) {
                        target = Some((stack, *pane, !dirty && meta.url != preview.url));
                        break 'search;
                    }
                    if !dirty && fallback.is_none() {
                        fallback = Some((stack, *pane, true));
                    }
                }
            }
            target = target.or(fallback);
        }
        planned.write(PlannedFilePreview {
            profile_key: preview.profile_key.clone(),
            agent_pane: preview.agent_pane,
            url: preview.url.clone(),
            target_stack: target.map(|(stack, _, _)| stack),
            navigate_target: target.is_some_and(|(_, _, navigate)| navigate),
            activate_pane: target.map(|(_, pane, _)| pane).or(preview.existing_pane),
            focus_beside: preview.user_origin && preview.existing_pane.is_some(),
        });
    }
}

fn apply_file_touch(
    mut reader: PopulatedMessageReader<PlannedFilePreview>,
    mut activate: MessageWriter<ActivatePane>,
    mut page_open: MessageWriter<PageOpenRequest>,
    mut open_beside: MessageWriter<OpenBesideRequest>,
) {
    for preview in reader.read() {
        if let Some(stack) = preview.target_stack {
            if preview.navigate_target {
                page_open.write(PageOpenRequest {
                    target: PageOpenTarget::Stack(stack),
                    url: preview.url.clone(),
                    request_id: None,
                });
            }
        } else {
            open_beside.write(OpenBesideRequest {
                pane: preview.agent_pane,
                direction: None,
                url: preview.url.clone(),
                request_id: None,
                focus: preview.focus_beside,
            });
        }
        if let Some(pane) = preview.activate_pane {
            activate.write(ActivatePane {
                profile: ProfileId::from(preview.profile_key.clone()),
                active: ActiveStack {
                    tab: None,
                    pane: Some(pane),
                    stack: None,
                },
            });
        }
    }
}

fn file_search(
    mut reader: PopulatedMessageReader<AgentRequestReady>,
    mut writer: MessageWriter<GlobalSearchRequest>,
) {
    for request in reader.read() {
        let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentFileSearch>>::try_from(&request.request)
        else {
            continue;
        };
        let mut files: Vec<ExplorerSearchFile> = Vec::new();
        for result in &command.matches {
            let hit = ExplorerSearchMatch {
                line: result.line,
                col: result.col,
                end_col: result.end_col,
                preview: result.preview.clone(),
            };
            if let Some(file) = files.iter_mut().find(|file| file.path == result.path) {
                file.matches.push(hit);
            } else {
                files.push(ExplorerSearchFile {
                    path: result.path.clone(),
                    matches: vec![hit],
                    capped: false,
                });
            }
        }
        let Some(first) = files.first() else {
            continue;
        };
        writer.write(GlobalSearchRequest {
            target_path: PathBuf::from(&first.path),
            root: command.root.clone(),
            query: command.query.clone(),
            regex: false,
            case_sensitive: false,
            whole_word: false,
            files,
            capped: false,
        });
    }
}

fn present_process(
    mut reader: PopulatedMessageReader<AcpTerminalCreated>,
    sessions: Query<(Entity, &SessionId, Option<&LiveViewPolicy>), With<Session>>,
    mut commands: Commands,
) {
    for ev in reader.read() {
        if let Some((owner, _, Some(policy))) = sessions.iter().find(|(_, id, _)| id.0 == ev.sid)
            && policy.terminal
        {
            commands.trigger(ProcessPresentationRequest {
                owner,
                process_id: ev.process_id,
            });
        }
    }
}

#[cfg(test)]
mod tests;
