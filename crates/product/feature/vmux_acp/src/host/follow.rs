use std::path::{Path, PathBuf};
use vmux_contract::agent::AgentRequestReady;

use crate::AgentSettings;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{
    AgentFileSearch, AgentFileTouched, AgentPayload, FileTouchKind, ProcessId,
};
use vmux_contract::event::{
    ExplorerSearchFile, ExplorerSearchMatch, FileViewMode, FileViewModeRequest, GlobalSearchRequest,
};
use vmux_contract::layout::pane::OpenBesideRequest;
use vmux_contract::layout::stack::ActivatePane;
use vmux_contract::session::{LiveViewPolicy, Session, SessionId};
use vmux_ecs::{
    DomainSet, EntityTarget, LayoutSet, PageOpenRequest, PageOpenTarget, PipelinePlugin,
    ProcessAnchor, ProcessPresentationRequest,
};
use vmux_git::worktree::{TabDirectoryObservationKind, TabDirectoryObserved};
use vmux_path::FileUrl;
use vmux_transport::ServiceMessageSet;

use super::follow_layout::AgentFileLayout;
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
            .add_message::<PendingFilePreview>()
            .add_message::<AcpTerminalCreated>()
            .add_systems(Update, present_process.after(ServiceMessageSet))
            .add_systems(
                Update,
                (
                    (collect_file_touch, file_touch)
                        .chain()
                        .before(LayoutSet::TabDirectoryRebind),
                    file_search,
                )
                    .chain()
                    .in_set(DomainSet::Command)
                    .after(ServiceMessageSet)
                    .after(super::command::CommandSet::Commands)
                    .after(vmux_contract::agent::AgentRequestDispatchSet),
            );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct AgentFileResolve<'w, 's> {
    activate: MessageWriter<'w, ActivatePane>,
    page_open: MessageWriter<'w, PageOpenRequest>,
    open_beside: MessageWriter<'w, OpenBesideRequest>,
    observations: MessageWriter<'w, TabDirectoryObserved>,
    layout: AgentFileLayout<'w, 's>,
}

#[derive(Message, Clone)]
struct PendingFilePreview {
    anchor: ProcessId,
    profile_key: String,
    agent_pane: Entity,
    url: String,
    user_origin: bool,
    kind: FileTouchKind,
}

#[derive(bevy_ecs::system::SystemParam)]
struct SessionLiveView<'w, 's> {
    agent_terms: Query<'w, 's, (&'static ProcessId, &'static ChildOf)>,
    session_targets: Query<'w, 's, &'static EntityTarget<Session>>,
    session_anchors: Query<
        'w,
        's,
        (
            &'static ProcessAnchor,
            &'static LiveViewPolicy,
            Option<&'static SessionId>,
        ),
        With<Session>,
    >,
    live_views: Query<'w, 's, (&'static LiveViewPolicy, Option<&'static SessionId>)>,
}

impl SessionLiveView<'_, '_> {
    fn editor(&self, anchor: ProcessId) -> Option<bool> {
        if let Some((_, policy, _)) = self
            .session_anchors
            .iter()
            .find(|(process_anchor, _, _)| process_anchor.0 == anchor)
        {
            return Some(policy.editor);
        }
        let (_, term_co) = self.agent_terms.iter().find(|(pid, _)| **pid == anchor)?;
        let target = self.session_targets.get(term_co.parent()).ok()?;
        self.live_views
            .get(vmux_ecs::EntityTargetOps(*target).entity())
            .ok()
            .map(|(policy, _)| policy.editor)
    }

    fn profile_key(&self, anchor: ProcessId) -> String {
        if let Some((_, _, Some(id))) = self
            .session_anchors
            .iter()
            .find(|(process_anchor, _, _)| process_anchor.0 == anchor)
        {
            return id.0.clone();
        }
        if let Some((_, term_co)) = self.agent_terms.iter().find(|(pid, _)| **pid == anchor)
            && let Ok(target) = self.session_targets.get(term_co.parent())
            && let Ok((_, Some(id))) = self
                .live_views
                .get(vmux_ecs::EntityTargetOps(*target).entity())
        {
            return id.0.clone();
        }
        format!("{anchor:?}")
    }
}

fn collect_file_touch(
    mut reader: PopulatedMessageReader<AgentRequestReady>,
    mut resolve: AgentFileResolve,
    live_view: SessionLiveView,
    settings: Query<&AgentSettings>,
    mut previews: MessageWriter<PendingFilePreview>,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    for request in reader.read() {
        let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentFileTouched>>::try_from(&request.request)
        else {
            continue;
        };
        let anchor = &command.anchor;
        let path = &command.path;
        let line = &command.line;
        let col = &command.col;
        let end_col = &command.end_col;
        let kind = &command.kind;
        if let CommandOrigin::Agent {
            anchor: Some(origin_anchor),
            ..
        } = &request.origin
            && origin_anchor != anchor
        {
            continue;
        }
        if *kind == FileTouchKind::Read
            && Path::new(path).file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
        {
            continue;
        }
        let Some(agent_pane) = resolve.layout.agent_pane(*anchor) else {
            continue;
        };
        if let Some(tab) = resolve.layout.ancestor_tab(agent_pane) {
            let kind = match kind {
                FileTouchKind::Read => TabDirectoryObservationKind::Read,
                FileTouchKind::Edit => TabDirectoryObservationKind::Edit,
            };
            resolve.observations.write(TabDirectoryObserved {
                tab,
                path: PathBuf::from(path),
                kind,
            });
        }
        let allow_follow = live_view.editor(*anchor).unwrap_or(settings.follow_files);
        if !allow_follow {
            continue;
        }
        previews.write(PendingFilePreview {
            anchor: *anchor,
            profile_key: live_view.profile_key(*anchor),
            agent_pane,
            url: FileUrl::from_path(Path::new(path), *line, *col, *end_col),
            user_origin: !request.origin.is_agent(),
            kind: *kind,
        });
    }
}

fn file_touch(
    mut reader: PopulatedMessageReader<PendingFilePreview>,
    mut resolve: AgentFileResolve,
    mut file_view_mode: Option<MessageWriter<FileViewModeRequest>>,
) {
    let mut previews: std::collections::HashMap<Entity, Vec<PendingFilePreview>> =
        std::collections::HashMap::new();
    let mut request_diff_mode = false;
    for preview in reader.read() {
        request_diff_mode |= preview.kind == FileTouchKind::Edit;
        previews
            .entry(preview.agent_pane)
            .or_default()
            .push(preview.clone());
    }
    if request_diff_mode && let Some(file_view_mode) = file_view_mode.as_mut() {
        file_view_mode.write(FileViewModeRequest(FileViewMode::Diff));
    }
    for previews in previews.into_values() {
        let all_reads = previews
            .iter()
            .all(|preview| preview.kind == FileTouchKind::Read);
        let deduped = if all_reads {
            previews.into_iter().last().into_iter().collect()
        } else {
            let mut deduped: Vec<PendingFilePreview> = Vec::new();
            for preview in previews {
                if let Some(existing) = deduped
                    .iter_mut()
                    .find(|existing| resolve.layout.reuses(&preview.url, &existing.url))
                {
                    *existing = preview;
                } else {
                    deduped.push(preview);
                }
            }
            deduped
        };
        let open_as_tabs = deduped.len() > 1;
        for preview in deduped {
            let _ = preview.anchor;
            let profile_key = preview.profile_key;
            let existing = resolve.layout.file_page_for(preview.agent_pane);
            let target = (!open_as_tabs)
                .then(|| {
                    resolve
                        .layout
                        .file_page_target(preview.agent_pane, &preview.url)
                })
                .flatten();
            if let Some(target) = target {
                if target.navigate {
                    resolve.page_open.write(PageOpenRequest {
                        target: PageOpenTarget::Stack(target.stack),
                        url: preview.url,
                        request_id: None,
                    });
                }
            } else {
                resolve.open_beside.write(OpenBesideRequest {
                    pane: preview.agent_pane,
                    direction: None,
                    url: preview.url,
                    request_id: None,
                    focus: preview.user_origin && existing.is_some(),
                });
            }
            if let Some(pane) = target
                .map(|target| target.pane)
                .or(existing.map(|(_, pane)| pane))
            {
                resolve.activate.write(ActivatePane {
                    profile: vmux_contract::layout::stack::ProfileId::from(profile_key),
                    active: vmux_contract::layout::stack::ActiveStack {
                        tab: None,
                        pane: Some(pane),
                        stack: None,
                    },
                });
            }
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
                continue;
            }
            files.push(ExplorerSearchFile {
                path: result.path.clone(),
                matches: vec![hit],
                capped: false,
            });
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
        let Some((session_entity, live_view)) = sessions
            .iter()
            .find(|(_, session_id, _)| session_id.0 == ev.sid)
            .map(|(entity, _, live_view)| (entity, live_view))
        else {
            continue;
        };
        if !live_view.is_some_and(|policy| policy.terminal) {
            continue;
        }
        commands.trigger(ProcessPresentationRequest {
            owner: session_entity,
            process_id: ev.process_id,
        });
    }
}

#[cfg(test)]
mod tests;
