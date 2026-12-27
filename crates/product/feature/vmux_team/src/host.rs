use bevy_app::Plugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use intent::IntentPlugin;
use projection::ProjectionPlugin;
use uuid::Uuid;
use vmux_contract::ProfileId;
use vmux_contract::agent::AgentRequestRoutePlugin;
use vmux_contract::event::team::TeamProfileForm;
use vmux_contract::team::{Profile, Tester, User};
use vmux_ecs::Active;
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
    let mut identity = commands.spawn((Profile::user(), User, Name::new("Profile: User")));
    if SessionEnvironment::is_test() {
        identity.insert(Tester);
    }
}

#[derive(SystemParam)]
pub(super) struct AccountBinding<'w, 's> {
    roots: Query<
        'w,
        's,
        Entity,
        (
            With<vmux_contract::account::Root>,
            With<Active>,
            With<vmux_ecs::Ready>,
        ),
    >,
    accounts: Query<'w, 's, &'static ChildOf, With<vmux_contract::account::Account>>,
    profiles: Query<
        'w,
        's,
        (
            &'static vmux_ecs::Uuid,
            &'static ProfileId,
            &'static Name,
            &'static vmux_contract::account::Owner,
        ),
        With<vmux_contract::account::Profile>,
    >,
}

impl AccountBinding<'_, '_> {
    pub(super) fn root(&self) -> Option<Entity> {
        self.roots.single().ok()
    }

    pub(super) fn profile(&self, directory: &str) -> Option<(Entity, Uuid)> {
        let root = self.root()?;
        for (id, profile_id, _, owner) in &self.profiles {
            if profile_id.0 != directory {
                continue;
            }
            let Ok(parent) = self.accounts.get(owner.0) else {
                continue;
            };
            if parent.parent() == root
                && let Ok(uuid) = id.0.parse()
            {
                return Some((root, uuid));
            }
        }
        None
    }

    pub(super) fn label(&self, root: Entity, directory: &str) -> Option<&str> {
        if self.root()? != root {
            return None;
        }
        for (_, profile_id, name, owner) in &self.profiles {
            if profile_id.0 != directory {
                continue;
            }
            let Ok(parent) = self.accounts.get(owner.0) else {
                continue;
            };
            if parent.parent() == root {
                return Some(name.as_str());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_contract::layout::stack::Stack;
    use vmux_ecs::PageMetadata;
    use vmux_ecs::page::HostedPage;

    #[test]
    fn team_page_open_titles_webview_profiles() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::page::PagePlugin,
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
            vmux_ecs::page::HostsPage,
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
        let mut world = World::new();
        let root = world
            .spawn((vmux_contract::account::Root, Active, vmux_ecs::Ready))
            .id();
        let live_account = world
            .spawn((vmux_contract::account::Account, ChildOf(root)))
            .id();
        let orphan_parent = world.spawn_empty().id();
        let valid_uuid = Uuid::new_v4();

        world.spawn((
            vmux_contract::account::Profile,
            vmux_ecs::Uuid("not-a-uuid".into()),
            ProfileId("personal".into()),
            Name::new("Orphan"),
            vmux_contract::account::Owner(orphan_parent),
        ));
        world.spawn((
            vmux_contract::account::Profile,
            vmux_ecs::Uuid("invalid-uuid".into()),
            ProfileId("personal".into()),
            Name::new("BadUuid"),
            vmux_contract::account::Owner(live_account),
        ));
        world.spawn((
            vmux_contract::account::Profile,
            vmux_ecs::Uuid(valid_uuid.to_string()),
            ProfileId("personal".into()),
            Name::new("LiveProfile"),
            vmux_contract::account::Owner(live_account),
        ));

        let mut state = bevy_ecs::system::SystemState::<AccountBinding>::new(&mut world);
        let binding = state.get(&world).unwrap();
        assert_eq!(binding.profile("personal"), Some((root, valid_uuid)));
        assert!(binding.label(root, "personal").is_some());
    }
}
