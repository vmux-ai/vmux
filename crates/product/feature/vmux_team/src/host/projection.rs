use super::{AccountBinding, ProfileFormState, Team};
use crate::projection::TeamPresentation;
use bevy_app::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::avatar::AvatarSpec;
use vmux_api::protocol::{AgentCommandResult, AgentListTeam};
use vmux_api::space::SpacesUiState;
use vmux_ecs::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_ecs::event::team::{ProfileRow, TeamMemberRow, TeamUiState};
use vmux_ecs::notify::AgentDoneUnseen;
use vmux_ecs::profile::{ActiveProfile, ProfileId, ProfileLabel};
use vmux_ecs::team::TeamProjection as LayoutTeamProjection;
use vmux_ecs::team::{Agent, Profile, User};
use vmux_ecs::{
    Active, DomainSet, EntityTarget, PageMetadata, PipelinePlugin, UiPageReady, UiState,
    UiStatePlugin, UiStateWrite,
};
use vmux_layout::cef::LayoutCef;
use vmux_layout::profile::Profile as SpaceProfile;
use vmux_layout::space::{CurrentSpace, Space, SpaceHierarchy};
use vmux_layout::window::WindowHierarchy;
use vmux_session::{RunState, Session};

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, UiStatePlugin::<TeamUiState>::default()))
            .add_observer(replay)
            .add_systems(
                Update,
                (
                    sync_profiles
                        .run_if(any_with_component::<ActiveProfile>)
                        .run_if(any_with_component::<Space>),
                    sync_user_profile_name.run_if(any_with_component::<User>),
                    project.run_if(
                        any_with_component::<LayoutCef>
                            .or_else(any_with_component::<Team>)
                            .or_else(any_with_component::<UiState<SpacesUiState>>),
                    ),
                    publish.run_if(any_with_component::<TeamPresentation>),
                )
                    .chain()
                    .after(DomainSet::Reconcile),
            )
            .add_systems(
                Update,
                list.pipe(send_responses)
                    .after(AgentRequestRouteSet)
                    .run_if(on_message::<AgentRequestMessage<AgentListTeam>>),
            )
            .add_plugins(AgentRequestRoutePlugin::<AgentListTeam>::default());
    }
}

fn sync_user_profile_name(
    profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
    mut user: Query<&mut Profile, With<User>>,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let name = current.name.as_str();
    let Ok(mut profile) = user.single_mut() else {
        return;
    };
    if profile.name != name {
        *profile = Profile::user_named(name.to_string());
    }
}

#[derive(SystemParam)]
struct TeamProjector<'w, 's> {
    current_space: Query<'w, 's, Entity, With<CurrentSpace>>,
    active_spaces: Query<'w, 's, Entity, (With<Space>, With<Active>)>,
    user: Query<'w, 's, (Entity, &'static Profile), With<User>>,
    agents: Query<
        'w,
        's,
        (
            Entity,
            &'static Profile,
            &'static Agent,
            Option<&'static RunState>,
            Option<&'static AgentDoneUnseen>,
        ),
    >,
    child_of: Query<'w, 's, &'static ChildOf>,
    window_hierarchy: WindowHierarchy<'w, 's>,
    space_hierarchy: SpaceHierarchy<'w, 's>,
    metadata: Query<'w, 's, &'static PageMetadata>,
    children: Query<'w, 's, &'static Children>,
    session_views: Query<'w, 's, (Entity, &'static EntityTarget<Session>)>,
}

impl TeamProjector<'_, '_> {
    fn current(&self) -> Option<Entity> {
        self.current_space.iter().next()
    }

    fn target(&self, entity: Entity) -> Option<Entity> {
        self.space_hierarchy.get(entity).or_else(|| {
            let window = self.window_hierarchy.get(entity)?;
            self.active_spaces
                .iter()
                .find(|space| self.window_hierarchy.get(*space) == Some(window))
        })
    }

    fn page(&self, entity: Entity) -> (String, String, String) {
        let mut candidates = vec![entity];
        for (stack, target) in &self.session_views {
            if vmux_ecs::EntityTargetOps(*target).entity() != entity {
                continue;
            }
            candidates.push(stack);
            if let Ok(children) = self.children.get(stack) {
                candidates.extend(children.iter());
            }
        }
        if let Ok(children) = self.children.get(entity) {
            candidates.extend(children.iter());
        }
        if let Ok(parent) = self.child_of.get(entity) {
            let stack = parent.parent();
            candidates.push(stack);
            if let Ok(children) = self.children.get(stack) {
                candidates.extend(children.iter());
            }
        }
        let mut icon = String::new();
        let mut url = String::new();
        let mut title = String::new();
        for candidate in candidates {
            if let Ok(metadata) = self.metadata.get(candidate) {
                if icon.is_empty() && !metadata.icon.favicon_url().is_empty() {
                    icon = metadata.icon.favicon_url().to_string();
                }
                if url.is_empty() && !metadata.url.is_empty() {
                    url = metadata.url.clone();
                }
                if title.is_empty() && !metadata.title.is_empty() {
                    title = metadata.title.clone();
                }
            }
        }
        (icon, url, title)
    }

    fn belongs_to(&self, entity: Entity, space: Entity) -> bool {
        if self.space_hierarchy.get(entity) == Some(space) {
            return true;
        }
        self.session_views.iter().any(|(stack, target)| {
            vmux_ecs::EntityTargetOps(*target).entity() == entity
                && self.space_hierarchy.get(stack) == Some(space)
        })
    }

    fn members(&self, active_space: Option<Entity>) -> Vec<TeamMemberRow> {
        let mut members = Vec::new();
        if let Ok((entity, profile)) = self.user.single() {
            members.push(TeamMemberRow {
                id: entity.to_bits().to_string(),
                name: profile.name.clone(),
                initials: profile.avatar.initials.clone(),
                color: profile.avatar.color.clone(),
                is_user: true,
                ..Default::default()
            });
        }
        let Some(active_space) = active_space else {
            return members;
        };
        for (entity, profile, agent, run, done) in &self.agents {
            if !self.belongs_to(entity, active_space) {
                continue;
            }
            let (icon, url, title) = self.page(entity);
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
        members
    }
}

fn list(
    mut reader: MessageReader<AgentRequestMessage<AgentListTeam>>,
    projector: TeamProjector,
) -> Vec<AgentCommandResponse> {
    let mut responses = Vec::new();
    for request in reader.read() {
        let members = projector.members(projector.current());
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
    views: Query<Entity, Or<(With<LayoutCef>, With<Team>, With<UiState<SpacesUiState>>)>>,
    presentations: Query<&TeamPresentation>,
    forms: Query<&ProfileFormState>,
    profile_labels: Query<(&ProfileId, &Name, Has<Active>), With<ProfileLabel>>,
    projector: TeamProjector,
    cloud: crate::cloud::Projection,
    mut commands: Commands,
) {
    let mut profiles = Vec::new();
    for (id, name, is_active) in &profile_labels {
        profiles.push(ProfileRow {
            id: id.0.clone(),
            name: name.as_str().to_string(),
            color: AvatarSpec::color(&id.0),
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
    for entity in &views {
        let target_space = projector.target(entity);
        let mut state = TeamPresentation::from((
            projector.members(target_space.or_else(|| projector.current())),
            profiles.clone(),
        ))
        .0;
        state.profile_form = forms.get(entity).ok().map(|form| form.0.clone());
        state.account = cloud.state(state.active_profile.as_ref());
        let presentation = TeamPresentation(state);
        if presentations
            .get(entity)
            .is_ok_and(|current| current == &presentation)
        {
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
    binding: AccountBinding,
    mut space_profiles: Query<&mut SpaceProfile, With<Space>>,
) {
    let (Ok(active), Some(root)) = (active.single(), binding.root()) else {
        return;
    };
    let Some(name) = binding.label(root, active.0.id()) else {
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
    use bevy_ecs::system::RunSystemOnce;
    use uuid::Uuid;
    use vmux_ecs::profile::{Profile as StoredProfile, ProfileDirectories, ProfilePaths};

    #[test]
    fn done_unseen_sets_row_flag() {
        let mut app = App::new();
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        app.world_mut().spawn((
            Profile::registry("Claude", "claude-acp"),
            Agent { sid: String::new() },
            AgentDoneUnseen,
            ChildOf(space),
        ));
        let rows = app
            .world_mut()
            .run_system_once(|projector: TeamProjector| projector.members(projector.current()))
            .unwrap();
        assert!(rows.iter().any(|row| !row.is_user && row.is_done_unseen));
    }

    #[test]
    fn user_profile_name_does_not_follow_space_changes() {
        let mut app = App::new();
        app.add_systems(Update, sync_user_profile_name);
        app.world_mut().spawn((
            ActiveProfile(StoredProfile::current()),
            Name::new("Personal"),
            ProfileDirectories(ProfilePaths::current()),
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
        app.add_plugins((
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            ProjectionPlugin,
        ));
        let root = app
            .world_mut()
            .spawn((vmux_ecs::account::Root, Active, vmux_ecs::Ready))
            .id();
        let account = app
            .world_mut()
            .spawn((vmux_ecs::account::Account, ChildOf(root)))
            .id();
        app.world_mut()
            .spawn(ActiveProfile(StoredProfile::named("personal")));
        let canonical = app
            .world_mut()
            .spawn((
                vmux_ecs::account::Profile,
                vmux_ecs::Uuid(Uuid::new_v4().to_string()),
                ProfileId("personal".into()),
                Name::new("Restored"),
                vmux_ecs::account::Owner(account),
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
        app.add_plugins((
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            ProjectionPlugin,
        ));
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
        assert_eq!(
            presentation.0.agents[0].subtitle,
            vmux_api::team::TeamAgentSubtitle::Role
        );
    }

    #[test]
    fn acp_agent_appears_in_roster_with_registry_icon() {
        let mut app = App::new();
        let space = app.world_mut().spawn((Space, CurrentSpace)).id();
        app.world_mut().spawn((Profile::user(), User));
        app.world_mut().spawn((
            Profile::registry("Mistral Vibe", "mistral-vibe"),
            Agent {
                sid: "sid-1".to_string(),
            },
            PageMetadata {
                url: "vmux://sessions/mistral-vibe".to_string(),
                icon: vmux_api::PageIcon::favicon("https://cdn.example/vibe.svg"),
                ..Default::default()
            },
            ChildOf(space),
        ));

        let rows = app
            .world_mut()
            .run_system_once(|projector: TeamProjector| projector.members(projector.current()))
            .unwrap();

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
                    icon: vmux_api::PageIcon::favicon("https://cdn.example/codex.svg"),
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

        let rows = app
            .world_mut()
            .run_system_once(|projector: TeamProjector| projector.members(projector.current()))
            .unwrap();

        let agent = rows.iter().find(|row| !row.is_user).unwrap();
        assert_eq!(agent.name, "Codex");
        assert_eq!(agent.url, "vmux://sessions/session-1");
        assert_eq!(agent.title, "Task");
    }
}
