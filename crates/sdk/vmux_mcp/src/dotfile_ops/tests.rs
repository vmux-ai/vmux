use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::OperationBundle;

use super::*;
use crate::dotfiles::PlanDotfilePackage;
use vmux_tool::{OperationFinished, Store, ToolStoreTarget};

mod adoption;
mod recovery;

pub(super) struct Fixture {
    pub(super) app: App,
    pub(super) directory: tempfile::TempDir,
    pub(super) store: Store,
    pub(super) source: Entity,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config");
        let home = directory.path().join("home");
        fs::create_dir_all(&home).unwrap();
        let store = Store::from((config, home));
        <()>::try_from(vmux_tool::ManifestWrite(
            &store.paths,
            &vmux_tool::ToolsManifest::default(),
        ))
        .unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_manifest::RegistryPlugin,
            vmux_job::JobsPlugin,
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
        let root = self
            .store
            .paths
            .config_dir
            .join("tools/dotfiles")
            .join(name);
        fs::create_dir_all(root.join(".config")).unwrap();
        fs::write(root.join(".zshrc"), b"shell").unwrap();
        fs::write(root.join(".config/editor"), b"editor").unwrap();
        root
    }

    pub(super) fn plan(&mut self, name: &str) -> Entity {
        self.app
            .world_mut()
            .spawn((
                OperationBundle::try_new("test.dotfile.plan").unwrap(),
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
                    || self.app.world().get::<OperationFinished>(request).is_some())
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "dotfile observation did not drain"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
}
