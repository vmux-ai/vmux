use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::UiStateWrite;
use vmux_ecs::profile::{ActiveProfile, Profile, ProfileDirectories, ProfilePaths};

use crate::provider::{
    ArchiveObservedAt, Capability, ConversationTitle, Entry, Generation, LastPrompt, Origin, Source,
};
use crate::state::ManagerUiState;

pub(crate) struct ManagerFixture {
    pub app: App,
    pub view: Entity,
    pub directory: tempfile::TempDir,
}

impl Default for ManagerFixture {
    fn default() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_ecs::agent::AgentRequestDispatchPlugin,
            vmux_feature::RegistryPlugin,
            vmux_ecs::OperationPlugin,
            crate::SessionHostPlugin,
            ManagerFixturePlugin,
        ));
        let profile = Profile::named("manager-fixture");
        let paths = ProfilePaths::at(profile.clone(), directory.path().to_path_buf());
        app.world_mut().spawn((
            ActiveProfile(profile),
            Name::new("Fixture profile"),
            ProfileDirectories(paths),
        ));
        app.update();
        let view = app
            .world_mut()
            .spawn((
                super::catalog::SessionManagerView,
                CapturedProjection::default(),
            ))
            .id();
        app.world_mut().flush();
        Self {
            app,
            view,
            directory,
        }
    }
}

impl ManagerFixture {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn session(&mut self, id: &str, name: &str, activated: i64) -> Entity {
        self.app
            .world_mut()
            .spawn((
                crate::Session,
                crate::SessionId(id.into()),
                Name::new(name.to_string()),
                vmux_ecs::Description::default(),
                vmux_ecs::Cwd(self.directory.path().to_path_buf()),
                crate::Stage(crate::StageId("in_progress".into())),
                vmux_ecs::CreatedAt(1),
                vmux_ecs::LastActivatedAt(activated),
                crate::StageChangedAt(activated),
                crate::RunState::Idle,
            ))
            .id()
    }

    pub fn provider(&mut self, id: &str, name: &str) -> Entity {
        let source = self
            .app
            .world_mut()
            .spawn((
                Source,
                Origin::Native,
                Capability::Supported,
                Generation(0),
                crate::AgentId("codex".into()),
                Name::new("Codex"),
            ))
            .id();
        self.app
            .world_mut()
            .spawn((
                Entry,
                ChildOf(source),
                crate::ProviderKind("acp:codex".into()),
                crate::ProviderSessionId(id.into()),
                crate::AgentId("codex".into()),
                Name::new(name.to_string()),
                vmux_ecs::Description::default(),
                vmux_ecs::Cwd(self.directory.path().to_path_buf()),
                vmux_ecs::CreatedAt(1),
                crate::SourceUpdatedAt(vmux_ecs::UnixMillis::now().0),
                ArchiveObservedAt(0),
                ConversationTitle::default(),
                LastPrompt::default(),
            ))
            .id()
    }

    pub fn input<T: vmux_api::BinEvent + Send + Sync>(&mut self, payload: T) {
        self.app.world_mut().trigger(vmux_ecs::UiEvent {
            page: self.view,
            payload,
        });
        self.app.world_mut().flush();
    }

    pub fn state(&self) -> ManagerUiState {
        self.app
            .world()
            .get::<CapturedProjection>(self.view)
            .unwrap()
            .0
            .clone()
    }

    pub fn update(&mut self) -> ManagerUiState {
        self.app.update();
        self.state()
    }
}

struct ManagerFixturePlugin;

impl Plugin for ManagerFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(super::catalog::CatalogPlugin)
            .add_observer(capture);
    }
}

#[derive(Component, Default)]
struct CapturedProjection(ManagerUiState);

fn capture(event: On<UiStateWrite<ManagerUiState>>, mut views: Query<&mut CapturedProjection>) {
    if let Ok(mut view) = views.get_mut(event.webview) {
        view.0 = event.update.clone();
    }
}
