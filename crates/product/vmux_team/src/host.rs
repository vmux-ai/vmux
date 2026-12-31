use bevy_app::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use intent::IntentPlugin;
use projection::ProjectionPlugin;
use vmux_contract::agent::AgentRequestRoutePlugin;
use vmux_contract::event::team::TeamProfileForm;
use vmux_contract::team::{Profile, Tester, User};
use vmux_ecs::input::CommandCaller;
use vmux_ecs::page::HostedUiPlugin;
pub use vmux_profile::ProfileSwitchRequested;
use vmux_profile::SessionEnvironment;

mod intent;
mod projection;

#[vmux_page::page]
pub struct TeamPlugin;

impl Plugin for TeamPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::TeamPage::plugin());
        app.add_plugins((
            HostedUiPlugin::<Team>::new(Self::manifest()),
            ProjectionPlugin,
            IntentPlugin,
            crate::TeamToolPlugin,
            crate::cloud::AccountLinkPlugin,
            AgentRequestRoutePlugin::<AgentRenameProfile>::default(),
        ))
        .add_systems(Startup, spawn_user_profile);
    }
}

#[vmux_api::agent]
pub struct AgentRenameProfile {
    pub name: String,
}

#[derive(Component, Default)]
pub(crate) struct Team;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(super) struct ProfileFormState(pub(super) TeamProfileForm);

fn spawn_user_profile(mut commands: Commands) {
    let mut identity = commands.spawn((
        Profile::default(),
        User,
        CommandCaller,
        Name::new("Profile: User"),
    ));
    if SessionEnvironment::from(()).test {
        identity.insert(Tester);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;
    use vmux_contract::ProfileId;
    use vmux_contract::account::{
        Account, MutationCompleted, Owner, Profile as AccountProfile, RenameRequest, Root,
    };
    use vmux_contract::agent::AgentRequestDispatchPlugin;
    use vmux_contract::event::team::TeamProfileUpdateRequest;
    use vmux_contract::layout::space::{Space, SpaceProfile};
    use vmux_contract::layout::stack::Stack;
    use vmux_ecs::page::{HostedPage, HostsPage, PagePlugin};
    use vmux_ecs::{Active, PageMetadata, Ready, UiEvent};
    use vmux_profile::{ActiveProfile, Profile as StoredProfile};

    #[test]
    fn team_page_open_titles_webview_profiles() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            PagePlugin,
        ))
        .add_plugins(HostedUiPlugin::<Team>::new(TeamPlugin::manifest()));

        let hosted = app
            .world_mut()
            .query::<&HostedPage>()
            .iter(app.world())
            .find(|page| page.url == TeamPlugin::url())
            .expect("team hosted page registered");
        assert_eq!(hosted.title, "Team");

        let stack = app.world_mut().spawn(Stack::default()).id();
        app.world_mut().spawn((
            HostsPage,
            PageMetadata {
                url: TeamPlugin::url().to_string(),
                title: "Team".to_string(),
                ..Default::default()
            },
            ChildOf(stack),
        ));
        app.update();

        let title = app
            .world_mut()
            .query_filtered::<&PageMetadata, With<Team>>()
            .single(app.world())
            .expect("team webview tagged")
            .title
            .clone();
        assert_eq!(title, "Team");
    }

    #[test]
    fn account_binding_skips_orphaned_profile_entities_and_resolves_live_profile() {
        let mut app = App::new();
        app.add_message::<RenameRequest>()
            .add_message::<MutationCompleted>()
            .add_plugins((
                AgentRequestDispatchPlugin,
                AgentRequestRoutePlugin::<AgentRenameProfile>::default(),
                IntentPlugin,
                ProjectionPlugin,
            ));
        let root = app.world_mut().spawn((Root, Active, Ready)).id();
        let live_account = app.world_mut().spawn((Account, ChildOf(root))).id();
        let orphan_parent = app.world_mut().spawn_empty().id();
        let valid_uuid = Uuid::new_v4();

        app.world_mut().spawn((
            AccountProfile,
            vmux_ecs::Uuid("not-a-uuid".into()),
            ProfileId("personal".into()),
            Name::new("Orphan"),
            Owner(orphan_parent),
        ));
        app.world_mut().spawn((
            AccountProfile,
            vmux_ecs::Uuid("invalid-uuid".into()),
            ProfileId("personal".into()),
            Name::new("BadUuid"),
            Owner(live_account),
        ));
        app.world_mut().spawn((
            AccountProfile,
            vmux_ecs::Uuid(valid_uuid.to_string()),
            ProfileId("personal".into()),
            Name::new("LiveProfile"),
            Owner(live_account),
        ));
        app.world_mut()
            .spawn(ActiveProfile(StoredProfile::named("personal")));
        let space = app
            .world_mut()
            .spawn((
                Space,
                SpaceProfile {
                    name: String::new(),
                },
            ))
            .id();
        let view = app.world_mut().spawn(Team).id();
        app.update();

        assert!(
            !app.world()
                .get::<SpaceProfile>(space)
                .unwrap()
                .name
                .is_empty()
        );

        app.world_mut().trigger(UiEvent {
            page: view,
            payload: TeamProfileUpdateRequest {
                profile_id: "personal".into(),
                name: "Renamed".into(),
            },
        });
        app.world_mut().flush();
        let messages: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<RenameRequest>>()
            .drain()
            .collect();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].root, root);
        assert_eq!(messages[0].profile_id, valid_uuid);
    }
}
