use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use vmux_ecs::{OperationBundle, OperationState, OperationTarget, OperationTargetRevision};
use vmux_test::{TestCorePlugins, TestDriver, TestTempDir};

use super::super::*;
use crate::worktree::{TabWorktree, TabWorktreeActivation};

pub(super) struct CheckoutFixture {
    pub(super) app: App,
    pub(super) repository: TestTempDir,
    pub(super) storage: TestTempDir,
    pub(super) operation: Entity,
}

impl CheckoutFixture {
    fn checkout_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            TestCorePlugins,
            vmux_job::JobsPlugin,
            CheckoutPlugin,
        ));
        app
    }

    pub(super) fn new() -> Self {
        let repository = TestTempDir::new("vmux-layout-checkout-repo").unwrap();
        let storage = TestTempDir::new("vmux-layout-checkout-store").unwrap();
        repository.write_file("seed.txt", "seed\n").unwrap();
        for args in [
            vec!["init", "--quiet", "-b", "main"],
            vec!["add", "seed.txt"],
            vec![
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "--quiet",
                "--message",
                "seed",
            ],
        ] {
            let status = Command::new("git")
                .current_dir(repository.path())
                .args(args)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .status()
                .unwrap();
            assert!(status.success());
        }
        let hook = repository.path().join(".git/hooks/post-checkout");
        fs::write(
            &hook,
            "#!/bin/sh\n\
             common=$(git rev-parse --path-format=absolute --git-common-dir) || exit 1\n\
             touch \"$common/vmux-checkout-started\" || exit 1\n\
             attempts=1000\n\
             while [ ! -f \"$common/vmux-checkout-release\" ]; do\n\
             [ \"$attempts\" -gt 0 ] || exit 1\n\
             attempts=$((attempts - 1))\n\
             sleep 0.01\n\
             done\n",
        )
        .unwrap();
        fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
        let mut app = Self::checkout_app();
        let target = app.world_mut().spawn_empty().id();
        let operation = app
            .world_mut()
            .spawn((
                Name::new("Checkout request"),
                vmux_ecs::Active,
                OperationBundle::try_new("checkout-test").unwrap(),
                OperationTarget::new(target),
                OperationTargetRevision(1),
            ))
            .id();
        app.world_mut().write_message(CreateCheckout {
            operation,
            directory: repository.path().to_path_buf(),
            managed_root: storage.path().to_path_buf(),
            slug_hint: "work".into(),
        });
        Self {
            app,
            repository,
            storage,
            operation,
        }
    }

    pub(super) fn wait_for_creation(&mut self) {
        let marker = self.repository.join(".git/vmux-checkout-started");
        let operation = self.operation;
        TestDriver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                if let Some(failure) = world.get::<Failure>(operation) {
                    panic!("checkout failed: {}", failure.0);
                }
                marker.exists()
            })
            .expect("Git checkout hook did not start");
    }

    pub(super) fn finish_creation(&mut self) -> TabWorktreeActivation {
        self.release_creation();
        let operation = self.operation;
        TestDriver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                if let Some(failure) = world.get::<Failure>(operation) {
                    panic!("checkout failed: {}", failure.0);
                }
                world.get::<PreparedCheckout>(operation).is_some()
            })
            .expect("checkout was not prepared");
        self.app
            .world()
            .get::<PreparedCheckout>(operation)
            .unwrap()
            .activation
            .clone()
    }

    pub(super) fn release_creation(&self) {
        fs::write(
            self.repository.path().join(".git/vmux-checkout-release"),
            [],
        )
        .unwrap();
    }

    pub(super) fn git(&self, directory: &Path, arguments: &[&str]) -> Output {
        Command::new("git")
            .current_dir(directory)
            .args(arguments)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap()
    }

    pub(super) fn checkout_path(&self) -> PathBuf {
        let output = self.git(
            self.repository.path(),
            &["worktree", "list", "--porcelain", "-z"],
        );
        assert!(output.status.success());
        let root = self.repository.path().canonicalize().unwrap();
        for field in String::from_utf8(output.stdout).unwrap().split('\0') {
            if let Some(path) = field.strip_prefix("worktree ") {
                let path = PathBuf::from(path);
                if path != root {
                    return path;
                }
            }
        }
        panic!("Git did not register the created worktree");
    }

    pub(super) fn cancel(&mut self) {
        self.app.world_mut().write_message(CancelCheckout {
            operation: self.operation,
        });
    }

    pub(super) fn complete(&mut self) -> OperationState {
        let operation = self.operation;
        TestDriver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                matches!(
                    world.get::<OperationState>(operation),
                    Some(
                        OperationState::Succeeded
                            | OperationState::Failed
                            | OperationState::Canceled
                    )
                )
            })
            .expect("checkout did not finish");
        self.app
            .world()
            .get::<OperationState>(operation)
            .unwrap()
            .clone()
    }

    pub(super) fn wait_for_custody(&mut self) -> PathBuf {
        let operation = self.operation;
        TestDriver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<custody::Moved>(operation).is_some()
            })
            .expect("checkout custody move did not complete");
        self.app
            .world()
            .get::<custody::Custody>(operation)
            .unwrap()
            .path
            .clone()
    }

    pub(super) fn wait_for_phase(&mut self, expected: Phase) {
        let operation = self.operation;
        TestDriver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                world.get::<Progress>(operation).unwrap().0 == expected
            })
            .expect("checkout did not reach the expected cleanup phase");
    }

    pub(super) fn select(&mut self, branch: &str) -> Entity {
        let target = self
            .app
            .world()
            .get::<OperationTarget>(self.operation)
            .unwrap()
            .entity();
        self.app
            .world_mut()
            .entity_mut(target)
            .insert(CheckoutTargetRevision(2));
        let operation = self
            .app
            .world_mut()
            .spawn((
                Name::new("Checkout selection"),
                vmux_ecs::Active,
                OperationBundle::try_new("checkout-select-test").unwrap(),
                OperationTarget::new(target),
                OperationTargetRevision(2),
            ))
            .id();
        self.app.world_mut().write_message(SelectBranchCheckout {
            operation,
            directory: self.repository.path().to_path_buf(),
            managed_root: self.storage.path().to_path_buf(),
            branch: branch.into(),
        });
        self.operation = operation;
        operation
    }

    pub(super) fn commit(&mut self, activation: &TabWorktreeActivation) {
        let target = self
            .app
            .world()
            .get::<OperationTarget>(self.operation)
            .unwrap()
            .entity();
        let revision = self
            .app
            .world()
            .get::<OperationTargetRevision>(self.operation)
            .unwrap()
            .0;
        self.app.world_mut().entity_mut(target).insert((
            CheckoutTargetRevision(revision),
            activation.metadata.clone(),
        ));
        self.app.world_mut().write_message(CommitCheckout {
            operation: self.operation,
            target,
            revision,
        });
        assert_eq!(self.complete(), OperationState::Succeeded);
    }

    pub(super) fn restore(&mut self, metadata: &TabWorktree) {
        let target = self
            .app
            .world()
            .get::<OperationTarget>(self.operation)
            .unwrap()
            .entity();
        self.app
            .world_mut()
            .entity_mut(target)
            .insert((CheckoutTargetRevision(3), metadata.clone()));
        let operation = self
            .app
            .world_mut()
            .spawn((
                Name::new("Persisted checkout restore"),
                vmux_ecs::Active,
                OperationBundle::try_new("checkout-restore-test").unwrap(),
                OperationTarget::new(target),
                OperationTargetRevision(3),
            ))
            .id();
        self.app.world_mut().write_message(RestoreCheckout {
            operation,
            directory: self.repository.path().to_path_buf(),
            managed_root: self.storage.path().to_path_buf(),
            checkout: metadata.checkout_dir.clone().into(),
            branch: metadata.branch.clone(),
            base_ref: metadata.base_ref.clone(),
        });
        self.operation = operation;
    }

    pub(super) fn restart_and_recover(&mut self) {
        self.app = Self::checkout_app();
        let operation = self
            .app
            .world_mut()
            .spawn((
                Name::new("Checkout journal recovery"),
                OperationBundle::try_new("checkout-recovery-test").unwrap(),
            ))
            .id();
        self.app.world_mut().write_message(RecoverCheckouts {
            operation,
            managed_root: self.storage.path().to_path_buf(),
        });
        self.operation = operation;
        assert_eq!(self.complete(), OperationState::Succeeded);
    }
}

impl Drop for CheckoutFixture {
    fn drop(&mut self) {
        let _ = fs::write(
            self.repository.path().join(".git/vmux-checkout-release"),
            [],
        );
    }
}
