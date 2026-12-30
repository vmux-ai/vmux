use super::{ProfileFormState, Team};
use crate::cloud::{AccountProjectionSet, ProjectedAccountState};
use crate::projection::TeamPresentation;
use bevy_app::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::avatar::AvatarSpec;
use vmux_api::protocol::{AgentCommandResult, AgentListTeam};
use vmux_api::space::SpacesUiState;
use vmux_contract::account::{Account, Owner, Profile as AccountProfile, Root};
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_contract::event::team::{ProfileRow, TeamMemberRow, TeamUiState};
use vmux_contract::layout::space::{CurrentSpace, Space, SpaceHierarchy, SpaceProfile};
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::window::WindowHierarchy;
use vmux_contract::notify::AgentDoneUnseen;
use vmux_contract::session::{RunState, Session};
use vmux_contract::team::TeamProjection as LayoutTeamProjection;
use vmux_contract::team::{Agent, Profile, User};
use vmux_contract::{ProfileId, ProfileLabel};
use vmux_ecs::{
    Active, DomainSet, EntityTarget, PageMetadata, PipelinePlugin, Ready, UiPageReady, UiState,
    UiStatePlugin, UiStateWrite,
};
use vmux_profile::ActiveProfile;

pub(super) struct ProjectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProjectionPhase {
    Prepare,
    Project,
}

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, UiStatePlugin::<TeamUiState>::default()))
            .add_observer(replay)
            .configure_sets(
                Update,
                (ProjectionPhase::Prepare, ProjectionPhase::Project)
                    .chain()
                    .after(DomainSet::Reconcile)
                    .after(AccountProjectionSet),
            )
            .add_systems(
                Update,
                (
                    sync_profiles
                        .run_if(any_with_component::<ActiveProfile>)
                        .run_if(any_with_component::<Space>),
                    sync_user_profile_name,
                    sync_space_members,
                )
                    .chain()
                    .in_set(ProjectionPhase::Prepare),
            )
            .add_systems(
                Update,
                (
                    project,
                    publish.run_if(any_with_component::<TeamPresentation>),
                )
                    .chain()
                    .in_set(ProjectionPhase::Project),
            )
            .add_systems(
                Update,
                list.pipe(send_responses).after(AgentRequestRouteSet),
            )
            .add_plugins(AgentRequestRoutePlugin::<AgentListTeam>::default());
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
struct SpaceTeamMembers(Vec<TeamMemberRow>);

fn sync_user_profile_name(
    If(current): If<Single<vmux_profile::ActiveProfileQuery>>,
    If(mut profile): If<Single<&mut Profile, With<User>>>,
) {
    let name = current.name.as_str();
    if profile.name != name {
        **profile = Profile::user_named(name.to_string());
    }
}

fn sync_space_members(
    spaces: Query<(Entity, Option<&SpaceTeamMembers>), With<Space>>,
    agents: Query<(
        Entity,
        &Profile,
        &Agent,
        Option<&RunState>,
        Option<&AgentDoneUnseen>,
    )>,
    session_views: Query<(Entity, &EntityTarget<Session>)>,
    space_hierarchy: SpaceHierarchy,
    entities: Query<(Option<&ChildOf>, Option<&Children>, Option<&PageMetadata>)>,
    mut commands: Commands,
) {
    for (space, current) in &spaces {
        let mut members = Vec::new();
        for (entity, profile, agent, run, done) in &agents {
            let belongs = space_hierarchy.get(entity) == Some(space)
                || session_views.iter().any(|(stack, target)| {
                    vmux_ecs::EntityTargetOps(*target).entity() == entity
                        && space_hierarchy.get(stack) == Some(space)
                });
            if !belongs {
                continue;
            }
            let mut candidates = vec![entity];
            for (stack, target) in &session_views {
                if vmux_ecs::EntityTargetOps(*target).entity() != entity {
                    continue;
                }
                candidates.push(stack);
                if let Ok((_, Some(children), _)) = entities.get(stack) {
                    candidates.extend(children.iter());
                }
            }
            if let Ok((parent, children, _)) = entities.get(entity) {
                if let Some(children) = children {
                    candidates.extend(children.iter());
                }
                if let Some(parent) = parent {
                    let stack = parent.parent();
                    candidates.push(stack);
                    if let Ok((_, Some(stack_children), _)) = entities.get(stack) {
                        candidates.extend(stack_children.iter());
                    }
                }
            }
            let mut icon = String::new();
            let mut url = String::new();
            let mut title = String::new();
            for candidate in candidates {
                if let Ok((_, _, Some(metadata))) = entities.get(candidate) {
                    if icon.is_empty() && !metadata.icon.as_ref().is_empty() {
                        icon = metadata.icon.as_ref().to_string();
                    }
                    if url.is_empty() && !metadata.url.is_empty() {
                        url = metadata.url.clone();
                    }
                    if title.is_empty() && !metadata.title.is_empty() {
                        title = metadata.title.clone();
                    }
                }
            }
            members.push(TeamMemberRow {
                id: entity.to_bits().to_string(),
                name: profile.name.clone(),
                initials: profile.avatar.initials.clone(),
                color: profile.avatar.color.clone(),
                icon,
                url,
                title,
                sid: agent.sid.clone(),
                is_user: false,
                is_running: matches!(run, Some(RunState::Streaming)),
                is_done_unseen: done.is_some(),
            });
        }
        let next = SpaceTeamMembers(members);
        if current != Some(&next) {
            commands.entity(space).insert(next);
        }
    }
}

fn list(
    mut reader: PopulatedMessageReader<AgentRequestMessage<AgentListTeam>>,
    current_space: Query<Entity, With<CurrentSpace>>,
    user: Query<(Entity, &Profile), With<User>>,
    agents: Query<(
        Entity,
        &Profile,
        &Agent,
        Option<&RunState>,
        Option<&AgentDoneUnseen>,
    )>,
    space_hierarchy: SpaceHierarchy,
    session_views: Query<(Entity, &EntityTarget<Session>)>,
    entities: Query<(Option<&ChildOf>, Option<&Children>, Option<&PageMetadata>)>,
) -> Vec<AgentCommandResponse> {
    let mut responses = Vec::new();
    let active_space = current_space.iter().next();
    for request in reader.read() {
        let mut members = Vec::new();
        if let Ok((entity, profile)) = user.single() {
            members.push(TeamMemberRow {
                id: entity.to_bits().to_string(),
                name: profile.name.clone(),
                initials: profile.avatar.initials.clone(),
                color: profile.avatar.color.clone(),
                is_user: true,
                ..Default::default()
            });
        }
        if let Some(active_space) = active_space {
            for (entity, profile, agent, run, done) in &agents {
                let belongs = space_hierarchy.get(entity) == Some(active_space)
                    || session_views.iter().any(|(stack, target)| {
                        vmux_ecs::EntityTargetOps(*target).entity() == entity
                            && space_hierarchy.get(stack) == Some(active_space)
                    });
                if !belongs {
                    continue;
                }
                let mut candidates = vec![entity];
                for (stack, target) in &session_views {
                    if vmux_ecs::EntityTargetOps(*target).entity() != entity {
                        continue;
                    }
                    candidates.push(stack);
                    if let Ok((_, Some(children), _)) = entities.get(stack) {
                        candidates.extend(children.iter());
                    }
                }
                if let Ok((parent, children, _)) = entities.get(entity) {
                    if let Some(children) = children {
                        candidates.extend(children.iter());
                    }
                    if let Some(parent) = parent {
                        let stack = parent.parent();
                        candidates.push(stack);
                        if let Ok((_, Some(stack_children), _)) = entities.get(stack) {
                            candidates.extend(stack_children.iter());
                        }
                    }
                }
                let mut icon = String::new();
                let mut url = String::new();
                let mut title = String::new();
                for candidate in candidates {
                    if let Ok((_, _, Some(metadata))) = entities.get(candidate) {
                        if icon.is_empty() && !metadata.icon.as_ref().is_empty() {
                            icon = metadata.icon.as_ref().to_string();
                        }
                        if url.is_empty() && !metadata.url.is_empty() {
                            url = metadata.url.clone();
                        }
                        if title.is_empty() && !metadata.title.is_empty() {
                            title = metadata.title.clone();
                        }
                    }
                }
                members.push(TeamMemberRow {
                    id: entity.to_bits().to_string(),
                    name: profile.name.clone(),
                    initials: profile.avatar.initials.clone(),
                    color: profile.avatar.color.clone(),
                    icon,
                    url,
                    title,
                    sid: agent.sid.clone(),
                    is_user: false,
                    is_running: matches!(run, Some(RunState::Streaming)),
                    is_done_unseen: done.is_some(),
                });
            }
        }
        let result = match serde_json::to_string(&members) {
            Ok(json) => AgentCommandResult::Text(json),
            Err(error) => AgentCommandResult::Error(format!("list_team: {error}")),
        };
        responses.push(request.reply.response(result));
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

fn project(
    views: Populated<
        (Entity, Option<&TeamPresentation>, Option<&ProfileFormState>),
        Or<(With<LayoutCef>, With<Team>, With<UiState<SpacesUiState>>)>,
    >,
    profile_labels: Query<(&ProfileId, &Name, Has<Active>), With<ProfileLabel>>,
    user: Query<(Entity, &Profile), With<User>>,
    spaces: Query<
        (
            Entity,
            Has<CurrentSpace>,
            Has<Active>,
            Option<&SpaceTeamMembers>,
        ),
        With<Space>,
    >,
    window_hierarchy: WindowHierarchy,
    space_hierarchy: SpaceHierarchy,
    accounts: Query<&ProjectedAccountState>,
    mut commands: Commands,
) {
    let mut profiles = Vec::new();
    for (id, name, is_active) in &profile_labels {
        let mut hash: u64 = 0xcbf29ce484222325;
        for byte in id.0.as_bytes() {
            hash ^= *byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        let color =
            AvatarSpec::PALETTE[(hash % AvatarSpec::PALETTE.len() as u64) as usize].to_string();
        profiles.push(ProfileRow {
            id: id.0.clone(),
            name: name.as_str().to_string(),
            color,
            is_active,
        });
    }
    profiles.sort_by(|left, right| {
        right
            .is_active
            .cmp(&left.is_active)
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.id.cmp(&right.id))
    });
    let current_space = spaces
        .iter()
        .find_map(|(space, is_current, ..)| is_current.then_some(space));
    let user_row = user.single().ok().map(|(entity, profile)| TeamMemberRow {
        id: entity.to_bits().to_string(),
        name: profile.name.clone(),
        initials: profile.avatar.initials.clone(),
        color: profile.avatar.color.clone(),
        is_user: true,
        ..Default::default()
    });
    let account_state = accounts.single().ok().map(|state| state.0.clone());
    for (entity, current, form) in &views {
        let target_space = space_hierarchy
            .get(entity)
            .or_else(|| {
                let window = window_hierarchy.get(entity)?;
                spaces.iter().find_map(|(space, _, is_active, _)| {
                    (is_active && window_hierarchy.get(space) == Some(window)).then_some(space)
                })
            })
            .or(current_space);
        let mut members = Vec::new();
        if let Some(row) = &user_row {
            members.push(row.clone());
        }
        if let Some(space) = target_space
            && let Ok((_, _, _, Some(space_members))) = spaces.get(space)
        {
            members.extend(space_members.0.iter().cloned());
        }
        let mut state = TeamPresentation::from((members, profiles.clone())).0;
        state.profile_form = form.map(|form| form.0.clone());
        state.account = account_state.clone();
        let presentation = TeamPresentation(state);
        if current == Some(&presentation) {
            continue;
        }
        commands.entity(entity).insert(presentation);
    }
}

fn publish(
    presentations: Query<(Entity, &TeamPresentation), Changed<TeamPresentation>>,
    team_views: Query<(), With<Team>>,
    spaces_views: Query<(), With<UiState<SpacesUiState>>>,
    layout_cefs: Query<(), With<LayoutCef>>,
    mut commands: Commands,
) {
    for (entity, presentation) in &presentations {
        if team_views.contains(entity) {
            commands.trigger(UiStateWrite::<TeamUiState>::from_event(
                entity,
                &presentation.0,
            ));
        }
        if spaces_views.contains(entity) {
            commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
                entity,
                &presentation.0,
            ));
        }
        if layout_cefs.contains(entity) {
            commands
                .entity(entity)
                .insert(LayoutTeamProjection(presentation.0.clone()));
        }
    }
}

fn replay(
    trigger: On<UiPageReady>,
    presentations: Query<&TeamPresentation>,
    team_views: Query<(), With<Team>>,
    spaces_views: Query<(), With<UiState<SpacesUiState>>>,
    layout_cefs: Query<(), With<LayoutCef>>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok(presentation) = presentations.get(entity) else {
        return;
    };
    if team_views.contains(entity) {
        commands.trigger(UiStateWrite::<TeamUiState>::from_event(
            entity,
            &presentation.0,
        ));
    }
    if spaces_views.contains(entity) {
        commands.trigger(UiStateWrite::<SpacesUiState>::from_event(
            entity,
            &presentation.0,
        ));
    }
    if layout_cefs.contains(entity) {
        commands
            .entity(entity)
            .insert(LayoutTeamProjection(presentation.0.clone()));
    }
}

fn sync_profiles(
    active: Query<&ActiveProfile>,
    roots: Query<Entity, (With<Root>, With<Active>, With<Ready>)>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<(&ProfileId, &Name, &Owner), With<AccountProfile>>,
    mut space_profiles: Query<&mut SpaceProfile, With<Space>>,
) {
    let (Ok(active), Ok(root)) = (active.single(), roots.single()) else {
        return;
    };
    let directory = active.0.id();
    let Some(name) = profiles.iter().find_map(|(profile_id, name, owner)| {
        if profile_id.0 != directory {
            return None;
        }
        let parent = accounts.get(owner.0).ok()?;
        (parent.parent() == root).then_some(name.as_str())
    }) else {
        return;
    };
    for mut profile in &mut space_profiles {
        if profile.name != name {
            profile.name = name.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    use vmux_api::team::TeamAgentSubtitle;
    use vmux_contract::agent::AgentRequestDispatchPlugin;
    use vmux_profile::{Paths, Profile as StoredProfile, ProfileDirectories};

    #[test]
    fn done_unseen_sets_row_flag() {
        let mut app = App::new();
        app.add_plugins((AgentRequestDispatchPlugin, ProjectionPlugin));
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        app.world_mut().spawn((
            Profile::registry("Claude", "claude-acp"),
            Agent { sid: String::new() },
            AgentDoneUnseen,
            ChildOf(space),
        ));
        let view = app.world_mut().spawn(Team).id();
        app.update();
        let rows = &app.world().get::<TeamPresentation>(view).unwrap().0.members;
        assert!(rows.iter().any(|row| !row.is_user && row.is_done_unseen));
    }

    #[test]
    fn user_profile_name_does_not_follow_space_changes() {
        let mut app = App::new();
        app.add_systems(Update, sync_user_profile_name);
        app.world_mut().spawn((
            ActiveProfile(StoredProfile::current()),
            Name::new("Personal"),
            ProfileDirectories(Paths::current()),
        ));
        let user = app
            .world_mut()
            .spawn((Profile::user_named("Old".to_string()), User))
            .id();
        app.world_mut().spawn((
            Space,
            CurrentSpace,
            SpaceProfile {
                name: String::new(),
            },
        ));

        app.update();

        assert_eq!(app.world().get::<Profile>(user).unwrap().name, "Personal");
    }

    #[test]
    fn space_profile_labels_follow_restored_and_refreshed_canonical_names() {
        let mut app = App::new();
        app.add_plugins((AgentRequestDispatchPlugin, ProjectionPlugin));
        let root = app.world_mut().spawn((Root, Active, Ready)).id();
        let account = app.world_mut().spawn((Account, ChildOf(root))).id();
        app.world_mut()
            .spawn(ActiveProfile(StoredProfile::named("personal")));
        let canonical = app
            .world_mut()
            .spawn((
                AccountProfile,
                vmux_ecs::Uuid(Uuid::new_v4().to_string()),
                ProfileId("personal".into()),
                Name::new("Restored"),
                Owner(account),
            ))
            .id();
        let space = app
            .world_mut()
            .spawn((
                Space,
                SpaceProfile {
                    name: "Legacy".into(),
                },
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<SpaceProfile>(space).unwrap().name,
            "Restored"
        );
        app.world_mut()
            .entity_mut(canonical)
            .insert(Name::new("Refreshed"));
        let later = app
            .world_mut()
            .spawn((
                Space,
                SpaceProfile {
                    name: "Legacy".into(),
                },
            ))
            .id();
        app.update();
        for entity in [space, later] {
            assert_eq!(
                app.world().get::<SpaceProfile>(entity).unwrap().name,
                "Refreshed"
            );
        }
    }

    #[test]
    fn team_view_owns_active_profile_and_agent_presentation() {
        let mut app = App::new();
        app.add_plugins((AgentRequestDispatchPlugin, ProjectionPlugin));
        let space = app.world_mut().spawn((Space, Active, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        app.world_mut().spawn((
            Profile::registry("Codex", "codex-acp"),
            Agent { sid: String::new() },
            ChildOf(space),
        ));
        app.world_mut().spawn((
            ProfileLabel,
            ProfileId("work".to_string()),
            Name::new("Work"),
            Active,
        ));
        let view = app.world_mut().spawn(Team).id();

        app.update();

        let presentation = app.world().get::<TeamPresentation>(view).unwrap();
        assert_eq!(
            presentation
                .0
                .active_profile
                .as_ref()
                .map(|row| row.id.as_str()),
            Some("work")
        );
        assert_eq!(presentation.0.agents.len(), 1);
        assert_eq!(presentation.0.agents[0].subtitle, TeamAgentSubtitle::Role);
    }

    #[test]
    fn acp_agent_appears_in_roster_with_registry_icon() {
        let mut app = App::new();
        app.add_plugins((AgentRequestDispatchPlugin, ProjectionPlugin));
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        app.world_mut().spawn((
            Profile::registry("Mistral Vibe", "mistral-vibe"),
            Agent {
                sid: "sid-1".to_string(),
            },
            PageMetadata {
                url: "vmux://sessions/mistral-vibe".to_string(),
                icon: vmux_api::PageIcon::from("https://cdn.example/vibe.svg"),
                ..Default::default()
            },
            ChildOf(space),
        ));
        let view = app.world_mut().spawn(Team).id();
        app.update();

        let rows = &app.world().get::<TeamPresentation>(view).unwrap().0.members;

        let agent = rows
            .iter()
            .find(|r| !r.is_user)
            .expect("acp agent in roster");
        assert_eq!(agent.name, "Mistral Vibe");
        assert_eq!(agent.icon, "https://cdn.example/vibe.svg");
        assert_eq!(agent.url, "vmux://sessions/mistral-vibe");
    }

    #[test]
    fn session_agent_appears_in_the_space_that_contains_its_view() {
        let mut app = App::new();
        app.add_plugins((AgentRequestDispatchPlugin, ProjectionPlugin));
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        let session = app
            .world_mut()
            .spawn((
                Session,
                Profile::registry("Codex", "codex-acp"),
                Agent {
                    sid: "session-1".into(),
                },
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                EntityTarget::<Session>::new(session),
                PageMetadata {
                    url: "vmux://sessions/session-1".into(),
                    icon: vmux_api::PageIcon::from("https://cdn.example/codex.svg"),
                    ..Default::default()
                },
                ChildOf(space),
            ))
            .id();
        app.world_mut().spawn((
            PageMetadata {
                url: "vmux://sessions/session-1".into(),
                title: "Task".into(),
                ..Default::default()
            },
            ChildOf(stack),
        ));
        let view = app.world_mut().spawn(Team).id();
        app.update();

        let rows = &app.world().get::<TeamPresentation>(view).unwrap().0.members;

        let agent = rows.iter().find(|row| !row.is_user).unwrap();
        assert_eq!(agent.name, "Codex");
        assert_eq!(agent.url, "vmux://sessions/session-1");
        assert_eq!(agent.title, "Task");
    }
}
