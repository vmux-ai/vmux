use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_app::Plugin;
use intent::IntentPlugin;
use projection::ProjectionPlugin;
use uuid::Uuid;
use vmux_ecs::Active;
use vmux_ecs::agent::AgentRequestAppExt;
use vmux_ecs::event::team::TeamProfileForm;
use vmux_ecs::profile::{ProfileId, SessionEnvironment};
use vmux_ecs::team::{Profile, Tester, User};
use vmux_layout::hosted_page::HostedUiPlugin;

mod intent;
mod projection;

#[vmux_page::page]
pub struct TeamPlugin;

impl Plugin for TeamPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(ui)]
        app.add_plugins(crate::ui::TeamPage::plugin());
        app.add_plugins((
            HostedUiPlugin::<Team>::new(Self::manifest()),
            ProjectionPlugin,
            IntentPlugin,
            crate::TeamToolPlugin,
            crate::cloud::AccountLinkPlugin,
        ))
        .add_agent_request::<AgentRenameProfile>()
        .add_systems(Startup, spawn_user_profile);
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ProfileSwitchRequested {
    pub profile_id: String,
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
            With<vmux_account::Root>,
            With<Active>,
            With<vmux_ecs::Ready>,
        ),
    >,
    accounts: Query<'w, 's, &'static ChildOf, With<vmux_account::Account>>,
    profiles: Query<
        'w,
        's,
        (
            &'static vmux_ecs::Uuid,
            &'static ProfileId,
            &'static Name,
            &'static vmux_account::Owner,
        ),
        With<vmux_account::Profile>,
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
            let parent = self.accounts.get(owner.0).ok()?;
            if parent.parent() == root {
                return Some((root, id.0.parse().ok()?));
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
            let parent = self.accounts.get(owner.0).ok()?;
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
    use vmux_ecs::page_open::{PageOpenId, PageOpenTask};
    use vmux_ecs::{PageMetadata, PageNavigation};
    use vmux_layout::stack::Stack;

    #[test]
    fn team_page_open_titles_webview_profiles() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(vmux_layout::hosted_page::HostedPagePlugin)
            .add_plugins(HostedUiPlugin::<Team>::new(TeamPlugin::manifest()));

        let navigation = PageOpenId::new();
        let stack = app
            .world_mut()
            .spawn((Stack::default(), PageNavigation::new(navigation)))
            .id();
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: TeamPlugin::url().to_string(),
            request_id: None,
        });
        app.update();

        let title = app
            .world_mut()
            .query_filtered::<&PageMetadata, With<Team>>()
            .single(app.world())
            .expect("team webview spawned")
            .title
            .clone();
        assert_eq!(title, "Team");
    }
}
