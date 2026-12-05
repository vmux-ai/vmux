use std::path::Path;

use crate::Result;
use crate::project_config::{DxProjectConfig, PublishTier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LicenseTier {
    Sdk,
    Product,
}

impl LicenseTier {
    pub const fn spdx(self) -> &'static str {
        match self {
            Self::Sdk => "MIT OR Apache-2.0",
            Self::Product => "GPL-3.0-or-later",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrateSpec {
    pub name: String,
    pub dir: String,
    pub tier: LicenseTier,
    pub in_sdk_closure: bool,
}

impl CrateSpec {
    pub fn load_catalog(root: &Path) -> Result<Vec<Self>> {
        let config = DxProjectConfig::load(root)?;
        if config.publish.crates.is_empty() {
            return Err(format!(
                "No [[publish.crates]] entries declared in {}/vmux.toml",
                root.display()
            )
            .into());
        }
        Ok(config
            .publish
            .crates
            .into_iter()
            .map(|entry| Self {
                name: entry.name,
                dir: entry.dir,
                tier: match entry.tier {
                    PublishTier::Sdk => LicenseTier::Sdk,
                    PublishTier::Product => LicenseTier::Product,
                },
                in_sdk_closure: entry.in_sdk_closure,
            })
            .collect())
    }
}
