use std::path::{Path, PathBuf};
use std::process::Command;

use bevy::prelude::*;

use super::super::*;
use crate::tab::{Tab, TabWorktree};

#[derive(Resource)]
pub(super) struct ObservationInput {
    pub(super) tab: Entity,
    pub(super) path: PathBuf,
}

#[derive(Resource, Default)]
pub(super) struct CapturedStartupDir(pub(super) Option<String>);

pub(super) fn emit_observation(
    input: Res<ObservationInput>,
    mut observations: MessageWriter<TabDirectoryObserved>,
) {
    observations.write(TabDirectoryObserved {
        tab: input.tab,
        path: input.path.clone(),
        kind: TabDirectoryObservationKind::Read,
    });
}

pub(super) fn capture_startup_dir(
    input: Res<ObservationInput>,
    tabs: Query<&Tab>,
    mut captured: ResMut<CapturedStartupDir>,
) {
    captured.0 = tabs.get(input.tab).unwrap().startup_dir.clone();
}

pub(super) fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

pub(super) fn init_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    git(p, &["init", "-q", "-b", "main"]);
    git(p, &["config", "user.email", "t@example.com"]);
    git(p, &["config", "user.name", "Test"]);
    git(p, &["config", "commit.gpgsign", "false"]);
    std::fs::write(p.join("seed.txt"), "seed\n").unwrap();
    git(p, &["add", "seed.txt"]);
    git(p, &["commit", "-qm", "init"]);
    dir
}

pub(super) struct CheckoutFixture {
    app: App,
    directory: PathBuf,
    managed: PathBuf,
    target: Entity,
    revision: u64,
    operation: Option<Entity>,
    failures: bevy::ecs::message::MessageCursor<CheckoutFailed>,
}

impl CheckoutFixture {
    pub(super) fn new(directory: &Path, managed: &Path) -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, CheckoutPlugin));
        let target = app.world_mut().spawn(Tab::default()).id();
        Self {
            app,
            directory: directory.to_path_buf(),
            managed: managed.to_path_buf(),
            target,
            revision: 0,
            operation: None,
            failures: Default::default(),
        }
    }

    fn operation(&mut self) -> Entity {
        self.revision += 1;
        self.app
            .world_mut()
            .entity_mut(self.target)
            .insert(CheckoutTargetRevision(self.revision));
        let operation = self
            .app
            .world_mut()
            .spawn((
                Name::new("Fixture checkout request"),
                vmux_ecs::Operation::bundle("fixture.checkout").unwrap(),
                vmux_ecs::OperationTarget::new(self.target),
                vmux_ecs::OperationTargetRevision(self.revision),
            ))
            .id();
        self.operation = Some(operation);
        operation
    }

    pub(super) fn create(&mut self, hint: &str) -> Result<TabWorktreeActivation, String> {
        let operation = self.operation();
        self.app.world_mut().write_message(CreateCheckout {
            operation,
            directory: self.directory.clone(),
            managed_root: self.managed.clone(),
            slug_hint: hint.into(),
        });
        self.resolve()
    }

    pub(super) fn branch(&mut self, branch: &str) -> Result<TabWorktreeActivation, String> {
        let operation = self.operation();
        self.app.world_mut().write_message(CreateBranchCheckout {
            operation,
            directory: self.directory.clone(),
            managed_root: self.managed.clone(),
            branch: branch.into(),
        });
        self.resolve()
    }

    pub(super) fn restore(
        &mut self,
        tab: &Tab,
        metadata: &TabWorktree,
    ) -> Result<TabWorktreeActivation, String> {
        let operation = self.operation();
        let checkout = if metadata.checkout_dir.is_empty() {
            tab.startup_dir.clone().unwrap_or_default()
        } else {
            metadata.checkout_dir.clone()
        };
        self.app.world_mut().write_message(RestoreCheckout {
            operation,
            directory: self.directory.clone(),
            managed_root: self.managed.clone(),
            checkout: checkout.into(),
            branch: metadata.branch.clone(),
            base_ref: metadata.base_ref.clone(),
        });
        self.resolve()
    }

    fn resolve(&mut self) -> Result<TabWorktreeActivation, String> {
        let operation = self.operation.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let activation = loop {
            self.app.update();
            for failure in self
                .failures
                .read(self.app.world().resource::<Messages<CheckoutFailed>>())
            {
                if failure.operation == operation {
                    return Err(failure.error.clone());
                }
            }
            if let Some(prepared) = self.app.world().get::<PreparedCheckout>(operation) {
                break prepared.activation.clone();
            }
            assert!(
                std::time::Instant::now() < deadline,
                "checkout fixture did not resolve"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        self.app
            .world_mut()
            .entity_mut(self.target)
            .insert(activation.metadata.clone());
        self.app.world_mut().write_message(CommitCheckout {
            operation,
            target: self.target,
            revision: self.revision,
        });
        while self.app.world().get::<vmux_ecs::OperationState>(operation)
            != Some(&vmux_ecs::OperationState::Succeeded)
        {
            self.app.update();
            for failure in self
                .failures
                .read(self.app.world().resource::<Messages<CheckoutFailed>>())
            {
                if failure.operation == operation {
                    return Err(failure.error.clone());
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "checkout fixture did not commit"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(activation)
    }
}

pub(super) fn observe(app: &mut App, tab: Entity, path: &Path) {
    observe_with_kind(app, tab, path, TabDirectoryObservationKind::Read);
}

pub(super) fn observe_edit(app: &mut App, tab: Entity, path: &Path) {
    observe_with_kind(app, tab, path, TabDirectoryObservationKind::Edit);
}

fn observe_with_kind(app: &mut App, tab: Entity, path: &Path, kind: TabDirectoryObservationKind) {
    app.world_mut()
        .resource_mut::<Messages<TabDirectoryObserved>>()
        .write(TabDirectoryObserved {
            tab,
            path: path.to_path_buf(),
            kind,
        });
    app.update();
}
