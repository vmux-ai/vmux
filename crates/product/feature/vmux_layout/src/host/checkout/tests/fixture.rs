use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use vmux_ecs::{
    OperationBundle, OperationPlugin, OperationState, OperationTarget, OperationTargetRevision,
};

use super::super::*;
use crate::tab::TabWorktree;
use crate::worktree::TabWorktreeActivation;

pub(super) struct CheckoutFixture {
    pub(super) app: App,
    pub(super) repository: tempfile::TempDir,
    pub(super) storage: tempfile::TempDir,
    pub(super) operation: Entity,
}

impl CheckoutFixture {
    pub(super) fn new() -> Self {
        let repository = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        std::fs::write(repository.path().join("seed.txt"), "seed\n").unwrap();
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
        std::fs::write(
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
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_ecs::time::TimePlugin,
            OperationPlugin,
            vmux_job::JobsPlugin,
            CheckoutPlugin,
        ));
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
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if self
                .repository
                .path()
                .join(".git/vmux-checkout-started")
                .exists()
            {
                return;
            }
            if let Some(failure) = self.app.world().get::<Failure>(self.operation) {
                panic!("checkout failed: {}", failure.0);
            }
            assert!(Instant::now() < deadline, "Git checkout hook did not start");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn finish_creation(&mut self) -> TabWorktreeActivation {
        self.release_creation();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if let Some(prepared) = self.app.world().get::<PreparedCheckout>(self.operation) {
                return prepared.activation.clone();
            }
            if let Some(failure) = self.app.world().get::<Failure>(self.operation) {
                panic!("checkout failed: {}", failure.0);
            }
            assert!(Instant::now() < deadline, "checkout was not prepared");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn release_creation(&self) {
        std::fs::write(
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
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let state = self
                .app
                .world()
                .get::<OperationState>(self.operation)
                .unwrap();
            if matches!(
                state,
                OperationState::Succeeded | OperationState::Failed | OperationState::Canceled
            ) {
                return state.clone();
            }
            assert!(
                Instant::now() < deadline,
                "checkout did not finish: {state:?}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn wait_for_custody(&mut self) -> PathBuf {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if self
                .app
                .world()
                .get::<custody::Moved>(self.operation)
                .is_some()
            {
                return self
                    .app
                    .world()
                    .get::<custody::Custody>(self.operation)
                    .unwrap()
                    .path
                    .clone();
            }
            assert!(
                Instant::now() < deadline,
                "checkout custody move did not complete"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn wait_for_phase(&mut self, expected: Phase) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let progress = self.app.world().get::<Progress>(self.operation).unwrap();
            if progress.0 == expected {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "checkout did not reach the expected cleanup phase"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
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
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_ecs::time::TimePlugin,
            OperationPlugin,
            vmux_job::JobsPlugin,
            CheckoutPlugin,
        ));
        self.app = app;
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
        let _ = std::fs::write(
            self.repository.path().join(".git/vmux-checkout-release"),
            [],
        );
    }
}
