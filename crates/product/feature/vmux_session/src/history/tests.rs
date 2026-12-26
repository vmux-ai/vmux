use super::*;
use crate::{
    ConversationAppendReceived, ConversationEvent, EventIdentity, MessageContent, RunState,
    SnapshotReceived, Transcripts,
};
use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::{CreatedAt, Order};

use bevy_app::TaskPoolPlugin;
use bevy_asset::AssetPlugin;
use moonshine_save::prelude::Save;
use moonshine_save::prelude::{LoadWorld, SaveWorld, TriggerLoad, TriggerSave};
use vmux_contract::store::WorkspaceStoredPlugin;

struct Fixture {
    app: App,
    session: Entity,
}

impl Fixture {
    fn new(messages: Vec<Message>) -> Self {
        let mut app = App::new();
        app.add_plugins(HistoryPlugin);
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId::new("canonical"),
                ProviderKind("acp:example".into()),
                ProviderSessionId("provider".into()),
                RunState::Errored,
                crate::RunError("active writer".into()),
            ))
            .id();
        app.world_mut().write_message(SnapshotReceived {
            session: SessionId::new("canonical"),
            messages,
        });
        app.update();
        Self { app, session }
    }

    fn operation(&mut self, failed: bool) -> Entity {
        let session = self.session;
        let read = self
            .app
            .world_mut()
            .run_system_once(move |versions: Versions| versions.capture(session, failed))
            .unwrap()
            .unwrap();
        let operation = self.app.world_mut().spawn((ChildOf(session), read)).id();
        self.app
            .world_mut()
            .entity_mut(session)
            .insert(EntityTarget::<Read>::new(operation));
        operation
    }

    fn page(&mut self) -> (Entity, Page) {
        let mut window = self
            .app
            .world_mut()
            .get_mut::<Window>(self.session)
            .unwrap();
        let generation = window.generation;
        assert!(!window.loading && window.has_older);
        let before = window.before.unwrap();
        let request_id = window.request_id.checked_add(1).unwrap();
        window.request_id = request_id;
        window.loading = true;
        let page = Page {
            generation,
            request_id,
            before,
        };
        let operation = self.operation(false);
        self.app.world_mut().entity_mut(operation).insert(page);
        (operation, page)
    }

    fn finish_page(&mut self, page: Page) {
        let mut window = self
            .app
            .world_mut()
            .get_mut::<Window>(self.session)
            .unwrap();
        if (window.generation, window.request_id) == (page.generation, page.request_id) {
            window.loading = false;
        }
    }

    fn transcript(&mut self) -> crate::Transcript {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
            .unwrap()
    }

    fn receive(
        &mut self,
        operation: Entity,
        entries: Vec<(Option<String>, Message)>,
        tail: bool,
        error: Option<String>,
    ) -> Result<bool, String> {
        self.receive_file(operation, entries, tail, error, None)
    }

    fn receive_file(
        &mut self,
        operation: Entity,
        entries: Vec<(Option<String>, Message)>,
        tail: bool,
        error: Option<String>,
        file: Option<FileFacts>,
    ) -> Result<bool, String> {
        self.app.world_mut().write_message(Received {
            operation,
            entries,
            tail,
            error,
            updated_at: 42,
            file,
        });
        self.app.update();
        let completed = self
            .app
            .world_mut()
            .resource_mut::<Messages<Committed>>()
            .drain()
            .find(|event| event.operation == operation)
            .unwrap();
        completed.result
    }

    fn messages(&mut self) -> Vec<Message> {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |transcripts: Transcripts| transcripts.get(session).messages)
            .unwrap()
    }

    fn roundtrip(&mut self) {
        let directory = vmux_test::TestTempDir::new("vmux-session-history").unwrap();
        let path = directory.path().join("history.ron");
        self.app
            .add_plugins((
                TaskPoolPlugin::default(),
                AssetPlugin::default(),
                vmux_ecs::PrimitivesPlugin,
                WorkspaceStoredPlugin::<Session>::default(),
                WorkspaceStoredPlugin::<SessionId>::default(),
                WorkspaceStoredPlugin::<CreatedAt>::default(),
            ))
            .add_observer(moonshine_save::save::save_on_default_event);
        let registry = self
            .app
            .world()
            .resource::<bevy_ecs::reflect::AppTypeRegistry>()
            .read();
        let filter = vmux_contract::store::WorkspaceStored::filter(&registry)
            .allow::<Save>()
            .allow::<ChildOf>()
            .allow::<Children>()
            .allow::<Name>();
        drop(registry);
        let mut save = SaveWorld::default_into_file(path.clone());
        save.components = filter;
        self.app.world_mut().commands().trigger_save(save);
        self.app.update();
        assert!(path.exists());
        let mut restored = App::new();
        restored
            .add_plugins((
                TaskPoolPlugin::default(),
                AssetPlugin::default(),
                vmux_ecs::PrimitivesPlugin,
                HistoryPlugin,
                WorkspaceStoredPlugin::<Session>::default(),
                WorkspaceStoredPlugin::<SessionId>::default(),
                WorkspaceStoredPlugin::<CreatedAt>::default(),
            ))
            .add_observer(moonshine_save::load::load_on_default_event);
        restored.update();
        restored
            .world_mut()
            .commands()
            .trigger_load(LoadWorld::default_from_file(path));
        restored.update();
        self.session = restored
            .world_mut()
            .query_filtered::<Entity, With<Session>>()
            .single(restored.world())
            .unwrap();
        self.app = restored;
    }

    fn external(&mut self, id: &str, message: Message) -> Entity {
        let operation = self.operation(false);
        assert_eq!(
            self.receive(operation, vec![(Some(id.into()), message)], false, None),
            Ok(true)
        );
        let source = self
            .app
            .world()
            .get::<ProviderKind>(self.session)
            .unwrap()
            .clone();
        let provider = self
            .app
            .world()
            .get::<ProviderSessionId>(self.session)
            .unwrap()
            .clone();
        self.app.world_mut()
            .query_filtered::<(&ChildOf, &Name, &ProviderKind, &ProviderSessionId), With<crate::conversation::NativeAlias>>()
            .iter(self.app.world())
            .find(|(_, name, kind, key)| name.as_str() == id && **kind == source && **key == provider)
            .unwrap()
            .0.parent()
    }
}

mod pages;
mod reconciliation;
mod replay;
