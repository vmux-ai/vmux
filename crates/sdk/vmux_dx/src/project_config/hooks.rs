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

pub struct PackagingHookOutcomeMut<'a>(pub &'a mut PackagingHookOutcome);

impl PackagingHookOutcomeMut<'_> {
    pub fn record_error(&mut self, message: impl Into<String>) {
        self.0.errors.push(message.into());
    }
}

pub struct PackagingHookOutcomeOps<'a>(pub &'a PackagingHookOutcome);

impl PackagingHookOutcomeOps<'_> {
    pub fn is_ok(&self) -> bool {
        self.0.errors.is_empty()
    }
}
