use super::{AgentRenameProfile, ProfileFormState, ProfileSwitchRequested, TeamPlugin};
use bevy_app::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_api::protocol::AgentCommandResult;
use vmux_contract::OpenRequest;
use vmux_contract::account::{
    Account, CreateRequest, FailureKind, MutationCompleted, Owner, Profile as AccountProfile,
    RenameRequest, RetryRequest, Root,
};
use vmux_contract::agent::{
    AgentCommandResponse, AgentReply, AgentRequestMessage, AgentRequestRouteSet,
};
use vmux_contract::event::team::{
    TeamMemberFocusRequest, TeamOpenRequest, TeamProfileCreateRequest, TeamProfileError,
    TeamProfileForm, TeamProfileFormCloseRequest, TeamProfileFormInputRequest,
    TeamProfileFormOpenRequest, TeamProfileSwitchRequest, TeamProfileUpdateRequest,
    TeamProfilesRetryRequest,
};
use vmux_contract::layout::space::{CurrentSpace, SpaceHierarchy};
use vmux_contract::layout::stack::Stack;
use vmux_contract::session::Session;
use vmux_contract::team::Agent;
use vmux_contract::{ProfileId, ProfileLabel};
use vmux_ecs::{
    ActivateRequest, Active, DomainSet, EntityTarget, PageMetadata, PipelinePlugin, Ready, UiEvent,
    UiIpcEventPlugin, Uuid as Id,
};
use vmux_profile::{ActiveProfile, Profile as StoredProfile};

pub(super) struct IntentPlugin;

impl Plugin for IntentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProfileSwitchRequested>()
            .add_plugins((
                PipelinePlugin,
                UiIpcEventPlugin::<(
                    TeamOpenRequest,
                    TeamMemberFocusRequest,
                    TeamProfileCreateRequest,
                    TeamProfileSwitchRequest,
                    TeamProfileUpdateRequest,
                    TeamProfileFormOpenRequest,
                    TeamProfileFormInputRequest,
                    TeamProfileFormCloseRequest,
                    TeamProfilesRetryRequest,
                )>::default(),
            ))
            .add_observer(open_request)
            .add_observer(member_focus_request)
            .add_observer(profile_create_request)
            .add_observer(profile_switch_request)
            .add_observer(profile_update_request)
            .add_observer(open_form)
            .add_observer(edit_form)
            .add_observer(close_form)
            .add_observer(retry_profiles)
            .add_systems(
                Update,
                rename_from_agent
                    .pipe(apply_agent_renames)
                    .after(AgentRequestRouteSet),
            )
            .add_systems(
                Update,
                (
                    complete_profile,
                    complete_agent.pipe(apply_agent_completions),
                )
                    .in_set(DomainSet::Reconcile),
            );
    }
}

#[derive(Component)]
struct PendingProfile {
    root: Entity,
    id: Uuid,
    submitted: String,
}

#[derive(Component)]
struct PendingAgent {
    root: Entity,
    id: Uuid,
    reply: AgentReply,
}

fn open_request(
    _trigger: On<UiEvent<TeamOpenRequest>>,
    mut stack_requests: MessageWriter<OpenRequest>,
    current_space: Query<Entity, With<CurrentSpace>>,
    stacks: Query<(Entity, &PageMetadata), With<Stack>>,
    hierarchy: SpaceHierarchy,
    mut commands: Commands,
) {
    if let Some(space) = current_space.iter().next()
        && let Some(stack) = stacks.iter().find_map(|(stack, meta)| {
            (meta.url == TeamPlugin::url() && hierarchy.get(stack) == Some(space)).then_some(stack)
        })
    {
        commands.trigger(ActivateRequest { entity: stack });
        return;
    }

    stack_requests.write(OpenRequest {
        url: Some(TeamPlugin::url().to_string()),
        policy: vmux_contract::OpenPolicy::ReplaceStartup,
    });
}

fn member_focus_request(
    trigger: On<UiEvent<TeamMemberFocusRequest>>,
    agents: Query<Entity, With<Agent>>,
    stacks: Query<(Entity, &EntityTarget<Session>), With<Stack>>,
    spaces: SpaceHierarchy,
    current_spaces: Query<Entity, With<CurrentSpace>>,
    mut commands: Commands,
) {
    let Some(entity) = trigger
        .event()
        .payload
        .member_id
        .parse::<u64>()
        .ok()
        .and_then(Entity::try_from_bits)
    else {
        return;
    };
    if agents.get(entity).is_err() {
        return;
    }
    let current_space = current_spaces.iter().next();
    let target = stacks
        .iter()
        .filter(|(_, session_target)| Entity::from(**session_target) == entity)
        .max_by_key(|(stack, _)| current_space.is_some() && spaces.get(*stack) == current_space)
        .map(|(stack, _)| stack)
        .unwrap_or(entity);
    commands.trigger(ActivateRequest { entity: target });
}

fn profile_create_request(
    trigger: On<UiEvent<TeamProfileCreateRequest>>,
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    mut forms: Query<&mut ProfileFormState>,
    pending: Query<(), With<PendingProfile>>,
    mut requests: MessageWriter<CreateRequest>,
    mut commands: Commands,
) {
    let view = trigger.event_target();
    if pending.contains(view) || forms.get(view).is_ok_and(|form| form.0.pending) {
        return;
    }
    let Ok(root) = roots.single() else {
        if let Ok(mut form) = forms.get_mut(view) {
            form.0.error = Some(TeamProfileError::Unavailable);
        }
        return;
    };
    let id = Uuid::new_v4();
    let name = trigger.event().payload.name.trim().to_string();
    if let Ok(mut form) = forms.get_mut(view) {
        form.0.pending = true;
        form.0.error = None;
    }
    commands.entity(view).insert(PendingProfile {
        root,
        id,
        submitted: name.clone(),
    });
    requests.write(CreateRequest {
        root,
        operation_id: id,
        name,
    });
}

fn profile_switch_request(
    trigger: On<UiEvent<TeamProfileSwitchRequest>>,
    active: Query<&ActiveProfile>,
    profile_labels: Query<&ProfileId, With<ProfileLabel>>,
    mut profile_switches: MessageWriter<ProfileSwitchRequested>,
) {
    let profile_id = String::from(StoredProfile::from(&trigger.event().payload.profile_id));
    let Ok(active) = active.single() else {
        return;
    };
    if profile_id == active.0.id {
        return;
    }
    if profile_labels.iter().any(|id| id.0 == profile_id) {
        profile_switches.write(ProfileSwitchRequested { profile_id });
    }
}

fn profile_update_request(
    trigger: On<UiEvent<TeamProfileUpdateRequest>>,
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<(&Id, &ProfileId, &Owner), With<AccountProfile>>,
    mut forms: Query<&mut ProfileFormState>,
    pending: Query<(), With<PendingProfile>>,
    mut requests: MessageWriter<RenameRequest>,
    mut commands: Commands,
) {
    let view = trigger.event_target();
    if pending.contains(view) || forms.get(view).is_ok_and(|form| form.0.pending) {
        return;
    }
    let directory = &trigger.event().payload.profile_id;
    let resolved = roots.single().ok().and_then(|root| {
        profiles.iter().find_map(|(id, profile_id, owner)| {
            if &profile_id.0 != directory {
                return None;
            }
            let parent = accounts.get(owner.0).ok()?;
            (parent.parent() == root)
                .then(|| id.0.parse::<Uuid>().ok().map(|uuid| (root, uuid)))
                .flatten()
        })
    });
    let Some((root, profile_id)) = resolved else {
        if let Ok(mut form) = forms.get_mut(view) {
            form.0.error = Some(TeamProfileError::Unavailable);
        }
        return;
    };
    let id = Uuid::new_v4();
    let name = trigger.event().payload.name.trim().to_string();
    if let Ok(mut form) = forms.get_mut(view) {
        form.0.pending = true;
        form.0.error = None;
    }
    commands.entity(view).insert(PendingProfile {
        root,
        id,
        submitted: name.clone(),
    });
    requests.write(RenameRequest {
        root,
        operation_id: id,
        profile_id,
        name,
    });
}

fn open_form(trigger: On<UiEvent<TeamProfileFormOpenRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .insert(ProfileFormState(TeamProfileForm {
            profile_id: trigger.event().payload.profile_id.clone(),
            draft: trigger.event().payload.draft.clone(),
            pending: false,
            error: None,
        }))
        .remove::<PendingProfile>();
}

fn edit_form(
    trigger: On<UiEvent<TeamProfileFormInputRequest>>,
    mut forms: Query<&mut ProfileFormState>,
) {
    let Ok(mut form) = forms.get_mut(trigger.event_target()) else {
        return;
    };
    form.0.draft.clone_from(&trigger.event().payload.draft);
    form.0.error = None;
}

fn close_form(trigger: On<UiEvent<TeamProfileFormCloseRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .remove::<ProfileFormState>()
        .remove::<PendingProfile>();
}

fn retry_profiles(
    _trigger: On<UiEvent<TeamProfilesRetryRequest>>,
    roots: Query<Entity, (With<Root>, With<Active>)>,
    mut requests: MessageWriter<RetryRequest>,
) {
    if let Ok(root) = roots.single() {
        requests.write(RetryRequest(root));
    }
}

fn rename_from_agent(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentRenameProfile>>,
    active: Query<&ActiveProfile>,
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<(&Id, &ProfileId, &Owner), With<AccountProfile>>,
) -> Vec<Result<(PendingAgent, RenameRequest), AgentCommandResponse>> {
    let active = active.single().ok();
    let root = roots.single().ok();
    let mut outcomes = Vec::new();
    for request in requests.read() {
        let Some(active) = active else {
            outcomes.push(Err(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("Active profile is unavailable".into()),
            ))));
            continue;
        };
        let directory = active.0.id.as_str();
        let resolved = root.and_then(|root| {
            profiles.iter().find_map(|(id, profile_id, owner)| {
                if profile_id.0 != directory {
                    return None;
                }
                let parent = accounts.get(owner.0).ok()?;
                (parent.parent() == root)
                    .then(|| id.0.parse::<Uuid>().ok().map(|uuid| (root, uuid)))
                    .flatten()
            })
        });
        let Some((root, profile_id)) = resolved else {
            outcomes.push(Err(AgentCommandResponse::from((
                request.reply,
                AgentCommandResult::Error("Profiles are unavailable".into()),
            ))));
            continue;
        };
        let id = Uuid::new_v4();
        outcomes.push(Ok((
            PendingAgent {
                root,
                id,
                reply: request.reply,
            },
            RenameRequest {
                root,
                operation_id: id,
                profile_id,
                name: request.payload.name.clone(),
            },
        )));
    }
    outcomes
}

fn apply_agent_renames(
    In(outcomes): In<Vec<Result<(PendingAgent, RenameRequest), AgentCommandResponse>>>,
    mut renames: MessageWriter<RenameRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for outcome in outcomes {
        match outcome {
            Ok((pending, request)) => {
                let root = pending.root;
                commands.spawn((pending, ChildOf(root)));
                renames.write(request);
            }
            Err(response) => {
                responses.write(response);
            }
        }
    }
}

fn complete_profile(
    mut events: PopulatedMessageReader<MutationCompleted>,
    mut views: Populated<(Entity, &PendingProfile, Option<&mut ProfileFormState>)>,
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    mut switches: MessageWriter<ProfileSwitchRequested>,
    mut commands: Commands,
) {
    let active_root = roots.single().ok();
    for event in events.read() {
        for (entity, pending, form) in &mut views {
            if pending.id != event.operation_id || pending.root != event.root {
                continue;
            }
            commands.entity(entity).remove::<PendingProfile>();
            if let Some(mut form) = form {
                form.0.pending = false;
                match &event.result {
                    Ok(_) if form.0.draft.trim() == pending.submitted => {
                        commands.entity(entity).remove::<ProfileFormState>();
                    }
                    Ok(_) => {
                        form.0.error = None;
                    }
                    Err(failure) => {
                        form.0.error = Some(match failure.kind {
                            FailureKind::InvalidName => TeamProfileError::InvalidName,
                            FailureKind::Conflict => TeamProfileError::Conflict,
                            FailureKind::UnknownProfile | FailureKind::NotReady => {
                                TeamProfileError::Unavailable
                            }
                            _ => TeamProfileError::SaveFailed,
                        });
                    }
                }
            }
            if event.created
                && event.result.is_ok()
                && active_root == Some(event.root)
                && let Some(directory) = &event.directory_id
            {
                switches.write(ProfileSwitchRequested {
                    profile_id: directory.clone(),
                });
            }
        }
    }
}

fn complete_agent(
    mut events: PopulatedMessageReader<MutationCompleted>,
    agents: Populated<(Entity, &PendingAgent)>,
) -> Vec<(Entity, AgentCommandResponse)> {
    let mut outcomes = Vec::new();
    for event in events.read() {
        for (entity, pending) in &agents {
            if pending.id != event.operation_id || pending.root != event.root {
                continue;
            }
            let result = match &event.result {
                Ok(_) => AgentCommandResult::Ok,
                Err(error) => {
                    AgentCommandResult::Error(format!("Profile update failed: {error:?}"))
                }
            };
            outcomes.push((entity, AgentCommandResponse::from((pending.reply, result))));
        }
    }
    outcomes
}

fn apply_agent_completions(
    In(outcomes): In<Vec<(Entity, AgentCommandResponse)>>,
    mut responses: MessageWriter<AgentCommandResponse>,
    mut commands: Commands,
) {
    for (entity, response) in outcomes {
        responses.write(response);
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_contract::layout::space::Space;
    use vmux_ecs::LastActivatedAt;

    struct TeamStackFixture(Entity);

    impl TeamStackFixture {
        fn new(world: &mut World, space: Entity) -> Self {
            Self(
                world
                    .spawn((
                        Stack::default(),
                        PageMetadata {
                            url: TeamPlugin::url().to_string(),
                            ..Default::default()
                        },
                        ChildOf(space),
                    ))
                    .id(),
            )
        }
    }

    fn command_app() -> App {
        let mut app = App::new();
        app.add_message::<OpenRequest>().add_plugins(IntentPlugin);
        app
    }

    #[test]
    fn ignores_team_stack_in_other_space_and_opens_new_one() {
        let mut app = command_app();
        app.world_mut().spawn((Space, CurrentSpace));
        let other = app.world_mut().spawn(Space).id();
        let other_team = TeamStackFixture::new(app.world_mut(), other).0;
        let before = app.world().get::<LastActivatedAt>(other_team).copied();

        app.world_mut().trigger(UiEvent::<TeamOpenRequest> {
            page: Entity::PLACEHOLDER,
            payload: TeamOpenRequest,
        });
        app.world_mut().flush();

        assert_eq!(
            app.world().get::<LastActivatedAt>(other_team).copied(),
            before
        );
        assert_eq!(app.world().resource::<Messages<OpenRequest>>().len(), 1);
    }

    #[test]
    fn ignores_non_team_stack_in_active_space() {
        let mut app = command_app();
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        let other_stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                PageMetadata {
                    url: "https://example.com".to_string(),
                    ..Default::default()
                },
                ChildOf(space),
            ))
            .id();
        let before = app.world().get::<LastActivatedAt>(other_stack).copied();

        app.world_mut().trigger(UiEvent::<TeamOpenRequest> {
            page: Entity::PLACEHOLDER,
            payload: TeamOpenRequest,
        });
        app.world_mut().flush();

        assert_eq!(
            app.world().get::<LastActivatedAt>(other_stack).copied(),
            before
        );
        assert_eq!(app.world().resource::<Messages<OpenRequest>>().len(), 1);
    }

    #[test]
    fn invalid_member_ids_are_ignored() {
        let mut app = command_app();
        for invalid in ["not-a-number", ""] {
            app.world_mut().trigger(UiEvent::<TeamMemberFocusRequest> {
                page: Entity::PLACEHOLDER,
                payload: TeamMemberFocusRequest {
                    member_id: invalid.into(),
                },
            });
        }
        app.world_mut().flush();
    }

    #[test]
    fn agent_avatar_click_focuses_agent_stack() {
        let mut app = command_app();
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        let stack = app
            .world_mut()
            .spawn((
                Stack::default(),
                Agent {
                    sid: "s".to_string(),
                },
                ChildOf(space),
            ))
            .id();

        app.world_mut().trigger(UiEvent::<TeamMemberFocusRequest> {
            page: Entity::PLACEHOLDER,
            payload: TeamMemberFocusRequest {
                member_id: stack.to_bits().to_string(),
            },
        });
        app.world_mut().flush();

        assert!(app.world().get::<LastActivatedAt>(stack).is_some());
    }

    #[test]
    fn user_click_reuses_open_team_stack() {
        let mut app = command_app();
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        let team = TeamStackFixture::new(app.world_mut(), space).0;

        app.world_mut().trigger(UiEvent::<TeamOpenRequest> {
            page: Entity::PLACEHOLDER,
            payload: TeamOpenRequest,
        });
        app.world_mut().flush();

        assert!(app.world().get::<LastActivatedAt>(team).is_some());
        assert_eq!(app.world().resource::<Messages<OpenRequest>>().len(), 0);
    }
}
