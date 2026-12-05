use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;

use crate::Result;

use super::DxProjectConfig;

#[derive(Clone, Debug)]
pub struct PackagingContext {
    pub root: PathBuf,
    pub target_dir: PathBuf,
    pub profile: String,
    pub platform: String,
    pub config: DxProjectConfig,
}

pub trait DxPackagingHook: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    fn before_bundle(&self, _context: &PackagingContext) -> Result<()> {
        Ok(())
    }

    fn verify_bundle(&self, _context: &PackagingContext) -> Result<()> {
        Ok(())
    }
}

#[derive(Resource, Clone, Default)]
pub struct DxPackagingHooks {
    hooks: Vec<Arc<dyn DxPackagingHook>>,
}

impl DxPackagingHooks {
    pub fn register<H: DxPackagingHook>(&mut self, hook: H) {
        self.hooks.push(Arc::new(hook));
    }

    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    pub fn len(&self) -> usize {
        self.hooks.len()
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.hooks.iter().map(|hook| hook.name()).collect()
    }

    pub fn run_before_bundle(&self, context: &PackagingContext) -> Result<()> {
        for hook in &self.hooks {
            hook.before_bundle(context)?;
        }
        Ok(())
    }

    pub fn run_verify_bundle(&self, context: &PackagingContext) -> Result<()> {
        for hook in &self.hooks {
            hook.verify_bundle(context)?;
        }
        Ok(())
    }
}
