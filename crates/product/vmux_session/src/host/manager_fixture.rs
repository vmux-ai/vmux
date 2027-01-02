#![cfg(test)]

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_profile::{ActiveProfile, Paths, Profile, ProfileDirectories};
use vmux_test::{RecordedUiState, TempDir, TestCorePlugins, UiStateRecorderPlugin};

use crate::provider::{
    ArchiveObservedAt, Capability, ConversationTitle, Entry, Generation, LastPrompt, Origin, Source,
};
use crate::state::ManagerUiState;

pub(crate) struct ManagerFixture {
    pub app: App,
    pub view: Entity,
    pub directory: TempDir,
}

impl Default for ManagerFixture {
    fn default() -> Self {
        let directory = match TempDir::new("vmux-session-manager") {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create manager fixture temp dir: {error}"),
        };
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TestCorePlugins,
            AgentRequestDispatchPlugin,
            vmux_manifest::RegistryPlugin,
            crate::SessionHostPlugin,
            super::catalog::CatalogPlugin,
            UiStateRecorderPlugin::<ManagerUiState>::default(),
        ));
        let profile = Profile::from("manager-fixture");
        let paths = Paths::from((profile.clone(), directory.path().to_path_buf()));
        app.world_mut().spawn((
            ActiveProfile(profile),
            Name::new("Fixture profile"),
            ProfileDirectories(paths),
        ));
        app.update();
        let view = app
            .world_mut()
            .spawn(super::catalog::SessionManagerView)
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
        let Some(recorded) = self
            .app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<RecordedUiState<ManagerUiState>>())
        else {
            panic!("recorded manager state");
        };
        let updates: Vec<_> = recorded
            .writes
            .iter()
            .filter(|(target, _)| *target == self.view)
            .map(|(_, update)| update.clone())
            .collect();
        if updates.is_empty() {
            ManagerUiState::default()
        } else {
            <ManagerUiState as vmux_api::UiState>::from_updates(None, updates)
        }
    }

    pub fn update(&mut self) -> ManagerUiState {
        self.app.update();
        self.state()
    }
}
