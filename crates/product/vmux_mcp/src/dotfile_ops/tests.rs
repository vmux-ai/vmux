use std::path::PathBuf;
use std::time::{Duration, Instant};

use vmux_ecs::Operation;

use super::*;
use crate::dotfiles::PlanDotfilePackage;
use vmux_tool::{ToolOperationFinished, ToolStore, ToolStoreTarget};

mod adoption;
mod recovery;

pub(super) struct Fixture {
    pub(super) app: App,
    pub(super) directory: tempfile::TempDir,
    pub(super) store: ToolStore,
    pub(super) source: Entity,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config");
        let home = directory.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let store = ToolStore::new(config, home);
        vmux_tool::ToolsManifestOps(&vmux_tool::ToolsManifest::default())
            .write_to(&vmux_tool::ToolStoreOps(&store).manifest_path())
            .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy::app::TaskPoolPlugin::default(),
            crate::cli_tools::ToolCliPlugin,
        ));
        let source = app.world_mut().spawn(store.clone()).id();
        Self {
            app,
            directory,
            store,
            source,
        }
    }

    pub(super) fn package(&self, name: &str) -> PathBuf {
        let root = vmux_tool::ToolStoreOps(&self.store)
            .dotfiles_dir()
            .join(name);
        std::fs::create_dir_all(root.join(".config")).unwrap();
        std::fs::write(root.join(".zshrc"), b"shell").unwrap();
        std::fs::write(root.join(".config/editor"), b"editor").unwrap();
        root
    }

    pub(super) fn plan(&mut self, name: &str) -> Entity {
        self.app
            .world_mut()
            .spawn((
                Operation::bundle("test.dotfile.plan").unwrap(),
                ToolStoreTarget::new(self.source),
                PlanDotfilePackage::new(name),
            ))
            .id()
    }

    pub(super) fn finish(&mut self, request: Entity) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let pending = self
                .app
                .world_mut()
                .query::<&Work>()
                .iter(self.app.world())
                .any(|work| work.requester == request);
            if !pending
                && (self.app.world().get_entity(request).is_err()
                    || self
                        .app
                        .world()
                        .get::<ToolOperationFinished>(request)
                        .is_some())
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "dotfile observation did not drain"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
