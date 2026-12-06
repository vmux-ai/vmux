use std::path::PathBuf;

use bevy_ecs::prelude::*;

use super::DxProjectConfig;

#[derive(Clone, Debug)]
pub struct PackagingContext {
    pub root: PathBuf,
    pub target_dir: PathBuf,
    pub profile: String,
    pub platform: String,
    pub config: DxProjectConfig,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct BeforeBundleHook {
    pub entity: Entity,
    pub context: PackagingContext,
}

#[derive(EntityEvent, Clone, Debug)]
pub struct VerifyBundleHook {
    pub entity: Entity,
    pub context: PackagingContext,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct PackagingHookOutcome {
    pub errors: Vec<String>,
}

impl PackagingHookOutcome {
    pub fn record_error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}
