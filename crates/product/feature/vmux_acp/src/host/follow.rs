use std::path::{Path, PathBuf};
use vmux_ecs::agent::AgentRequestReady;

use bevy::prelude::*;
use vmux_api::protocol::{AgentFileSearch, AgentFileTouched, FileTouchKind, ProcessId};
use vmux_command::WriteCommandRequests;
use vmux_ecs::event::{
    ExplorerSearchFile, ExplorerSearchMatch, FileViewMode, FileViewModeRequest, GlobalSearchRequest,
};
use vmux_ecs::service::ServiceMessageSet;
use vmux_ecs::{
    EntityTarget, PageOpenRequest, PageOpenTarget, ProcessAnchor, ProcessPresentationRequest,
};
use vmux_layout::OpenBesideRequest;
use vmux_layout::active_pane::ActivatePane;
use vmux_layout::worktree::{
    TabDirectoryObservationKind, TabDirectoryObserved, TabDirectoryRebindSet,
};
use vmux_path::FileUrl;
use vmux_session::{LiveViewPolicy, Session, SessionId};
use vmux_setting::AppSettings;

use super::follow_layout::AgentFileLayout;
use crate::host::event::{AcpTerminalCreated, CommandOrigin};

pub(super) struct FollowPlugin;

impl Plugin for FollowPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::agent::AgentRequestDispatchPlugin>() {
            app.add_plugins(vmux_ecs::agent::AgentRequestDispatchPlugin);
        }
        app.add_message::<ActivatePane>()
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
                        .before(TabDirectoryRebindSet),
                    file_search,
                )
                    .chain()
                    .in_set(WriteCommandRequests)
                    .after(ServiceMessageSet)
                    .after(super::command::CommandSet::Commands)
                    .after(vmux_ecs::agent::AgentRequestDispatchSet),
            );
    }
}

#[derive(bevy::ecs::system::SystemParam)]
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
    request_id: [u8; 16],
    user_origin: bool,
    kind: FileTouchKind,
}

#[derive(bevy::ecs::system::SystemParam)]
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
    mut reader: MessageReader<AgentRequestReady>,
    mut resolve: AgentFileResolve,
    live_view: SessionLiveView,
    settings: Res<AppSettings>,
    mut previews: MessageWriter<PendingFilePreview>,
) {
    for request in reader.read() {
        let Ok(Some(command)) = request.request.decode::<AgentFileTouched>() else {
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
        let allow_follow = live_view
            .editor(*anchor)
            .unwrap_or(settings.agent.follow_files);
        if !allow_follow {
            continue;
        }
        previews.write(PendingFilePreview {
            anchor: *anchor,
            profile_key: live_view.profile_key(*anchor),
            agent_pane,
            url: FileUrl::from_path(Path::new(path), *line, *col, *end_col),
            request_id: request.request_id.0,
            user_origin: !request.origin.is_agent(),
            kind: *kind,
        });
    }
}

fn file_touch(
    mut reader: MessageReader<PendingFilePreview>,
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
                    request_id: preview.request_id,
                    focus: preview.user_origin && existing.is_some(),
                });
            }
            if let Some(pane) = target
                .map(|target| target.pane)
                .or(existing.map(|(_, pane)| pane))
            {
                resolve.activate.write(ActivatePane {
                    profile: vmux_layout::active_pane::ProfileId::agent(profile_key),
                    active: vmux_layout::active_pane::ActiveStack {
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
    mut reader: MessageReader<AgentRequestReady>,
    mut writer: MessageWriter<GlobalSearchRequest>,
) {
    for request in reader.read() {
        let Ok(Some(command)) = request.request.decode::<AgentFileSearch>() else {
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
    mut reader: MessageReader<AcpTerminalCreated>,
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
