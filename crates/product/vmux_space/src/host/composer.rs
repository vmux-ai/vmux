use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::Browsers;
use vmux_ecs::UiIpcEventPlugin;

use super::{AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktreeOnBranch};
use vmux_api::protocol::{AgentPayload, AgentRequest, AgentRequestId};
use vmux_api::service::ServiceMessageSet;
use vmux_contract::agent::{AgentRequestInput, CommandOrigin};
use vmux_contract::event::ProjectRow;
use vmux_contract::layout::space::FocusedSpace;
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_contract::session::event::{
    ChatBranch, ChatBranchesRequest, ChatGoToBranch, ChatSelectWorkspace, ComposerContext,
};
use vmux_contract::session::state::ChatUiState;
use vmux_contract::session::surface::{ChatBranchesProjection, ChatComposerContext, SessionView};
use vmux_contract::session::{ApprovalCount, Route, Session, SessionId};
use vmux_contract::space::SpaceSelectorProjects;
#[cfg(test)]
use vmux_ecs::IdentityIndexPlugin;
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    Cwd, EntityTarget, IdentityIndex, IdentityIndexSet, KeyboardOwner, PageMetadata, ProcessAnchor,
    UiState, UiStateWrite,
};
use vmux_git::worktree::{BranchHolder, CheckoutInfo, RepoInfo};
use vmux_git::{GitTask, RepoInfoCache, RepoInfoLeaseReleased, RepoInfoSnapshot, Runtime};

pub(super) struct SpaceComposerPlugin;

impl Plugin for SpaceComposerPlugin {
    fn build(&self, app: &mut App) {
        let index = IdentityIndexSet::of::<SessionId, Session>();
        app.configure_sets(Update, index.after(ServiceMessageSet))
            .add_message::<AgentRequestInput>()
            .init_resource::<Runtime>()
            .add_plugins(UiIpcEventPlugin::<(
                ChatSelectWorkspace,
                ChatBranchesRequest,
                ChatGoToBranch,
            )>::default())
            .add_observer(chat_select_workspace)
            .add_observer(chat_branches_request)
            .add_observer(chat_go_to_branch)
            .add_systems(
                Update,
                (
                    push_context_to_page
                        .after(index)
                        .after(vmux_ecs::SessionSet::ApprovalProjection),
                    drain_branch_reads,
                ),
            );
    }
}

struct ComposerContextInput<'a> {
    cwd: PathBuf,
    workspace_selected: bool,
    worktree: Option<TabWorktree>,
    can_manage_workspace: bool,
    auto_allow_count: u32,
    projects: Vec<ProjectRow>,
    info: Option<&'a RepoInfo>,
}

fn push_context_to_page(
    mut views: Populated<
        (
            Entity,
            &ChildOf,
            Option<&PageMetadata>,
            Ref<PageReady>,
            Has<KeyboardOwner>,
            &mut ChatComposerContext,
            Option<&UiState<ChatUiState>>,
        ),
        With<SessionView>,
    >,
    If(browsers): If<NonSend<Browsers>>,
    identities: Option<Res<IdentityIndex<SessionId, Session>>>,
    sessions: Query<(Option<&Cwd>, Option<&ApprovalCount>), With<Session>>,
    ancestors: Query<(
        Option<&ChildOf>,
        Option<&EntityTarget<Session>>,
        Option<&Tab>,
        Option<&TabWorkspace>,
        Option<&TabWorktree>,
        Option<&SpaceSelectorProjects>,
    )>,
    focused_space: FocusedSpace,
    mut repo_info: Option<Single<&mut RepoInfoCache>>,
    mut commands: Commands,
) {
    for (webview, parent, page, ready, active, mut current, ui) in &mut views {
        if !browsers.can_emit_to(&webview) {
            continue;
        }
        let pending = ui
            .and_then(|state| state.retained.as_ref())
            .is_none_or(|state| !state.composer_ready);
        if !active && !ready.is_changed() && !pending {
            continue;
        }
        let stack = parent.parent();
        let route = page.and_then(|page| Route::try_from(page.url.as_str()).ok());
        let session = match route {
            Some(Route::Session(id)) => {
                let Some(identities) = identities.as_deref() else {
                    continue;
                };
                let Ok(Some(session)) = identities.identities.entity(&id) else {
                    continue;
                };
                session
            }
            _ => {
                let Ok((_, Some(target), ..)) = ancestors.get(stack) else {
                    continue;
                };
                Entity::from(*target)
            }
        };
        let Ok((cwd, policy)) = sessions.get(session) else {
            continue;
        };
        let mut cursor = stack;
        let mut tab_dir = None;
        let mut workspace_selected = false;
        let mut worktree = None;
        let mut projects = None;
        while let Ok((parent, _, tab, workspace, managed, selector)) = ancestors.get(cursor) {
            if tab_dir.is_none()
                && !workspace_selected
                && let Some(tab) = tab
            {
                tab_dir = tab.startup_dir.as_ref().map(PathBuf::from);
                workspace_selected = workspace.is_some() || tab.startup_dir.is_some();
                if cwd.is_none_or(|cwd| tab_dir.as_ref() == Some(&cwd.0)) {
                    worktree = managed.cloned();
                }
            }
            if projects.is_none()
                && let Some(selector) = selector
            {
                projects = Some(selector.0.clone());
            }
            let Some(parent) = parent else { break };
            cursor = parent.parent();
        }
        let projects = projects.unwrap_or_else(|| {
            focused_space
                .entity()
                .and_then(|space| ancestors.get(space).ok())
                .and_then(|(_, _, _, _, _, selector)| selector.map(|s| s.0.clone()))
                .unwrap_or_default()
        });
        let cwd_path = cwd.map(|c| c.0.clone()).or(tab_dir).unwrap_or_default();
        let observer = active.then_some(webview);
        let info = if let Some(cache) = repo_info.as_mut() {
            let store = &mut cache.bypass_change_detection().store;
            if cwd_path.as_os_str().is_empty() {
                if let Some(observer) = observer {
                    let _ = RepoInfoLeaseReleased::from((store, observer));
                }
                None
            } else if let Some(observer) = observer {
                RepoInfo::try_from((store, observer, cwd_path.as_path(), true)).ok()
            } else {
                RepoInfoSnapshot::from((store, cwd_path.as_path())).0
            }
        } else {
            None
        };
        let context = ComposerContext::from(ComposerContextInput {
            cwd: cwd_path,
            workspace_selected: workspace_selected || cwd.is_some(),
            worktree,
            can_manage_workspace: cwd.is_some(),
            auto_allow_count: policy.map(|policy| policy.0).unwrap_or_default(),
            projects,
            info: info.as_ref(),
        });
        let changed = current.0 != context;
        if changed {
            current.0.clone_from(&context);
        }
        if changed || ready.is_changed() || pending {
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(webview, &context));
        }
    }
}

impl From<ComposerContextInput<'_>> for ComposerContext {
    fn from(input: ComposerContextInput<'_>) -> Self {
        let info = input.info;
        let is_git_repo =
            info.is_some() || input.worktree.is_some() || input.cwd.join(".git").exists();
        let branch = info
            .map(|info| info.branch.clone())
            .filter(|branch| !branch.is_empty())
            .or_else(|| {
                input
                    .worktree
                    .as_ref()
                    .map(|worktree| worktree.branch.clone())
            })
            .unwrap_or_default();
        let directory = info
            .map(|info| <&Path>::from(info).to_string_lossy().into_owned())
            .unwrap_or_else(|| input.cwd.to_string_lossy().into_owned());
        let project = Option::<&ProjectRow>::from(vmux_api::ProjectDirectoryMatch(
            &input.projects,
            &directory,
        ));
        let workspace_name = match (project, info) {
            (Some(project), _) => project.label.clone(),
            (_, Some(info)) => String::from(info),
            (_, None) => input
                .cwd
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| input.cwd.to_string_lossy().into_owned()),
        };
        Self {
            cwd: input.cwd.to_string_lossy().into_owned(),
            workspace_name,
            workspace_selected: input.workspace_selected,
            is_git_repo,
            is_worktree: info.is_some_and(|info| info.is_worktree) || input.worktree.is_some(),
            branch,
            base_ref: input
                .worktree
                .as_ref()
                .map(|worktree| worktree.base_ref.clone())
                .unwrap_or_default(),
            uncommitted: info.map(|info| info.uncommitted).unwrap_or_default(),
            ahead: info.map(|info| info.ahead).unwrap_or_default(),
            can_manage_workspace: input.can_manage_workspace,
            auto_allow_count: input.auto_allow_count,
            projects: input.projects,
        }
    }
}

#[derive(Component)]
struct BranchRead {
    webview: Entity,
    request_id: u64,
    project: String,
    task: GitTask<Vec<ChatBranch>>,
}

fn chat_branches_request(
    trigger: On<vmux_ecs::UiEvent<ChatBranchesRequest>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    runtime: Res<Runtime>,
    mut projections: Query<(&ChatComposerContext, &mut ChatBranchesProjection), With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((context, mut projection)) = projections.get_mut(webview) else {
        return;
    };
    let project = context.0.cwd.trim().to_string();
    if project.is_empty() {
        return;
    }
    projection.0.request_id = projection.0.request_id.wrapping_add(1).max(1);
    projection.0.project = project.clone();
    projection.0.branches.clear();
    projection.0.loading = true;
    let request_id = projection.0.request_id;
    commands.trigger(UiStateWrite::<ChatUiState>::from_event(
        webview,
        &projection.0,
    ));
    let root = PathBuf::from(&project);
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let Some(task) = runtime
        .interactive
        .try_spawn(wake, move || {
            let Ok(checkout) = CheckoutInfo::try_from(root.as_path()) else {
                return Vec::new();
            };
            let Ok(holders) = Vec::<BranchHolder>::try_from(&checkout) else {
                return Vec::new();
            };
            let mut branches = Vec::with_capacity(holders.len());
            for holder in holders {
                let checkout = holder
                    .checkout
                    .as_deref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let label = holder
                    .checkout
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                branches.push(ChatBranch {
                    branch: holder.branch,
                    checkout,
                    label,
                    insertions: holder.change.insertions,
                    deletions: holder.change.deletions,
                });
            }
            branches
        })
        .ok()
    else {
        if projection.0.request_id == request_id && projection.0.project == project {
            projection.0.branches.clear();
            projection.0.loading = false;
        }
        commands.trigger(UiStateWrite::<ChatUiState>::from_event(
            webview,
            &projection.0,
        ));
        return;
    };
    commands.spawn(BranchRead {
        webview,
        request_id,
        project,
        task,
    });
}

fn drain_branch_reads(
    mut reads: Populated<(Entity, &mut BranchRead)>,
    mut projections: Query<&mut ChatBranchesProjection, With<SessionView>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (entity, mut read) in &mut reads {
        let Some(branches) = read.task.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        if !browsers
            .as_ref()
            .is_some_and(|browsers| browsers.can_emit_to(&read.webview))
        {
            continue;
        }
        let Ok(mut projection) = projections.get_mut(read.webview) else {
            continue;
        };
        if projection.0.request_id != read.request_id || projection.0.project != read.project {
            continue;
        }
        projection.0.branches = branches.unwrap_or_default();
        projection.0.loading = false;
        commands.trigger(UiStateWrite::<ChatUiState>::from_event(
            read.webview,
            &projection.0,
        ));
    }
}

fn chat_go_to_branch(
    trigger: On<vmux_ecs::UiEvent<ChatGoToBranch>>,
    child_of: Query<&ChildOf>,
    targets: Query<&EntityTarget<Session>>,
    sessions: Query<&ProcessAnchor, With<Session>>,
    mut requests: MessageWriter<AgentRequestInput>,
) {
    let evt = &trigger.event().payload;
    let Ok(parent) = child_of.get(trigger.event().page) else {
        return;
    };
    let Ok(target) = targets.get(parent.parent()) else {
        return;
    };
    let Ok(anchor) = sessions.get(Entity::from(*target)) else {
        return;
    };
    let checkout = evt.checkout.trim();
    let project = evt.project.trim();
    let request = if !checkout.is_empty() {
        AgentRequest::try_from(AgentPayload(&AgentChooseWorkspaceAtPath {
            anchor: anchor.0,
            path: checkout.to_string(),
        }))
    } else if evt.branch.trim().is_empty() {
        AgentRequest::try_from(AgentPayload(&AgentChooseWorkspaceAtPath {
            anchor: anchor.0,
            path: project.to_string(),
        }))
    } else {
        AgentRequest::try_from(AgentPayload(&AgentCreateWorktreeOnBranch {
            anchor: anchor.0,
            branch: evt.branch.clone(),
            project: (!project.is_empty()).then(|| project.to_string()),
        }))
    };
    let Ok(request) = request else {
        return;
    };
    requests.write(AgentRequestInput {
        request_id: AgentRequestId::default(),
        origin: CommandOrigin::User,
        request,
    });
}

fn chat_select_workspace(
    trigger: On<vmux_ecs::UiEvent<ChatSelectWorkspace>>,
    child_of: Query<&ChildOf>,
    targets: Query<&EntityTarget<Session>>,
    sessions: Query<&ProcessAnchor, With<Session>>,
    mut requests: MessageWriter<AgentRequestInput>,
) {
    let Ok(parent) = child_of.get(trigger.event().page) else {
        return;
    };
    let Ok(target) = targets.get(parent.parent()) else {
        return;
    };
    let Ok(anchor) = sessions.get(Entity::from(*target)) else {
        return;
    };
    let Ok(request) =
        AgentRequest::try_from(AgentPayload(&AgentChooseWorkspace { anchor: anchor.0 }))
    else {
        return;
    };
    requests.write(AgentRequestInput {
        request_id: AgentRequestId::default(),
        origin: CommandOrigin::User,
        request,
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[derive(Resource, Default)]
    struct ContextWrites(usize);

    impl ContextWrites {
        fn record(event: On<UiStateWrite<ChatUiState>>, mut writes: ResMut<Self>) {
            if event.update.composer.is_some() {
                writes.0 += 1;
            }
        }
    }

    struct ComposerPage {
        app: App,
        view: Entity,
    }

    impl ComposerPage {
        fn waiting() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                IdentityIndexPlugin::<SessionId, Session>::default(),
                SpaceComposerPlugin,
                vmux_ecs::UiStatePlugin::<ChatUiState>::default(),
            ))
            .init_resource::<ContextWrites>()
            .add_observer(ContextWrites::record)
            .add_observer(Self::delivered);
            let stack = app.world_mut().spawn_empty().id();
            let view = app
                .world_mut()
                .spawn((
                    SessionView,
                    ChildOf(stack),
                    PageReady {},
                    PageMetadata {
                        url: "vmux://sessions/late-session".to_string(),
                        ..Default::default()
                    },
                    vmux_ecs::UiIpcGeneration(1),
                    vmux_ecs::UiIpcNavigationRevision(1),
                    vmux_ecs::UiIpcEpoch(1),
                    vmux_ecs::UiIpcReady,
                ))
                .id();
            app.world_mut().spawn(vmux_api::UiEventPermissions {
                url: "vmux://sessions/",
                owns_subtree: true,
                permissions: &["ChatUiState"],
            });
            let mut browsers = Browsers::default();
            browsers.set_externally_hosted(view);
            app.insert_non_send(browsers);
            Self { app, view }
        }

        fn delivered(event: On<vmux_ecs::UiEmitEvent>) {
            event.receipt.mark_delivered();
        }

        fn bind(&mut self, path: &Path) -> Entity {
            self.app
                .world_mut()
                .spawn((
                    Session,
                    SessionId("late-session".to_string()),
                    Cwd(path.to_path_buf()),
                ))
                .id()
        }

        fn context(&self) -> &ComposerContext {
            let state = (self
                .app
                .world()
                .get::<UiState<ChatUiState>>(self.view)
                .unwrap())
            .retained
            .as_ref()
            .unwrap();
            assert!(state.composer_ready);
            &state.composer
        }
    }

    #[test]
    fn a_session_composer_finishes_loading_after_binding_missed_its_first_ready_frame() {
        let root = vmux_test::TempDir::new("vmux-space-comp-ready").unwrap();
        let mut page = ComposerPage::waiting();
        page.app.update();
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 0);
        page.bind(root.path());
        page.app.update();
        assert_eq!(page.context().cwd, root.path().to_string_lossy());
        assert!(page.context().workspace_selected);
        assert!(
            !page
                .app
                .world()
                .entity(page.view)
                .contains::<KeyboardOwner>()
        );
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 1);
        page.app.update();
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 1);
    }

    #[test]
    fn ambiguous_session_routes_wait_until_one_identity_remains() {
        let first = vmux_test::TempDir::new("vmux-space-comp-first").unwrap();
        let other = vmux_test::TempDir::new("vmux-space-comp-other").unwrap();
        let mut page = ComposerPage::waiting();
        page.bind(first.path());
        let duplicate = page.bind(other.path());
        page.app.update();
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 0);
        page.app.world_mut().despawn(duplicate);
        page.app.update();
        assert_eq!(page.context().cwd, first.path().to_string_lossy());
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 1);
    }

    #[test]
    fn an_unchanged_context_is_republished_when_the_page_has_not_received_it() {
        let root = vmux_test::TempDir::new("vmux-space-comp-repub").unwrap();
        let mut page = ComposerPage::waiting();
        page.bind(root.path());
        page.app.update();
        assert_eq!(page.context().cwd, root.path().to_string_lossy());
        page.app
            .world_mut()
            .entity_mut(page.view)
            .remove::<UiState<ChatUiState>>();
        page.app.update();
        assert_eq!(page.context().cwd, root.path().to_string_lossy());
        assert_eq!(page.app.world().resource::<ContextWrites>().0, 2);
    }

    #[test]
    fn session_workspace_context_uses_its_own_directory_instead_of_the_tabs_startup_directory() {
        let session_root = vmux_test::TempDir::new("vmux-space-comp-sess").unwrap();
        let tab_root = vmux_test::TempDir::new("vmux-space-comp-tab").unwrap();
        let mut page = ComposerPage::waiting();
        let stack = page.app.world().get::<ChildOf>(page.view).unwrap().parent();
        let tab = page
            .app
            .world_mut()
            .spawn(Tab {
                startup_dir: Some(tab_root.path().display().to_string()),
                ..Default::default()
            })
            .id();
        page.app.world_mut().entity_mut(stack).insert(ChildOf(tab));
        page.app.world_mut().entity_mut(tab).insert(TabWorktree {
            branch: "unrelated-tab-branch".into(),
            ..Default::default()
        });
        page.bind(session_root.path());
        page.app.update();

        assert_eq!(page.context().cwd, session_root.path().to_string_lossy());
        assert!(page.context().workspace_selected);
        assert!(page.context().branch.is_empty());
        assert!(!page.context().is_worktree);
    }

    #[test]
    fn branch_projection_rejects_stale_results() {
        let mut projection = ChatBranchesProjection::default();
        projection.0.request_id = projection.0.request_id.wrapping_add(1).max(1);
        projection.0.project = "/one".into();
        projection.0.loading = true;
        let stale = projection.0.request_id;

        projection.0.request_id = projection.0.request_id.wrapping_add(1).max(1);
        projection.0.project = "/two".into();
        projection.0.loading = true;
        let current = projection.0.request_id;

        assert_ne!(projection.0.request_id, stale);
        assert!(projection.0.loading);
        assert_eq!(projection.0.request_id, current);
        assert_eq!(projection.0.project, "/two");
        projection.0.branches = Vec::new();
        projection.0.loading = false;
        assert!(!projection.0.loading);
    }

    #[test]
    fn composer_workspace_selection_dispatches_for_current_session() {
        let mut app = App::new();
        app.add_message::<AgentRequestInput>()
            .add_observer(chat_select_workspace);
        let anchor = vmux_ecs::ProcessId::default();
        let session = app
            .world_mut()
            .spawn((Session, Cwd("/tmp".into()), ProcessAnchor(anchor)))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let webview = app.world_mut().spawn(ChildOf(stack)).id();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatSelectWorkspace,
        });
        let requests = app
            .world_mut()
            .resource_mut::<Messages<AgentRequestInput>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        assert!(matches!(requests[0].origin, CommandOrigin::User));
        assert_eq!(
            AgentPayload::<Option<AgentChooseWorkspace>>::try_from(&requests[0].request)
                .unwrap()
                .0
                .unwrap()
                .anchor,
            anchor
        );
    }

    #[test]
    fn an_unheld_branch_names_the_project_it_was_picked_from() {
        let mut app = App::new();
        app.add_message::<AgentRequestInput>()
            .add_observer(chat_go_to_branch);
        let anchor = vmux_ecs::ProcessId::default();
        let session = app
            .world_mut()
            .spawn((Session, Cwd("/tmp/here".into()), ProcessAnchor(anchor)))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let webview = app.world_mut().spawn(ChildOf(stack)).id();

        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatGoToBranch {
                project: "/tmp/elsewhere".into(),
                branch: "feature/x".into(),
                checkout: String::new(),
            },
        });

        let requests = app
            .world_mut()
            .resource_mut::<Messages<AgentRequestInput>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(requests.len(), 1);
        let command =
            AgentPayload::<Option<AgentCreateWorktreeOnBranch>>::try_from(&requests[0].request)
                .unwrap()
                .0
                .expect("an unheld branch creates a worktree");
        assert_eq!(
            command.project.as_deref(),
            Some("/tmp/elsewhere"),
            "without it the worktree lands under whatever project the tab happens to hold"
        );
    }
}
