use std::error::Error;
use std::path::Path;

use crate::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LicenseTier {
    Sdk,
    Product,
}

impl AsRef<str> for LicenseTier {
    fn as_ref(&self) -> &str {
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

impl TryFrom<(&toml::Value, &Path)> for CrateSpec {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((entry, manifest_path): (&toml::Value, &Path)) -> Result<Self> {
        let Some(table) = entry.as_table() else {
            return Err(format!(
                "Invalid [[publish.crates]] entry in {}",
                manifest_path.display()
            )
            .into());
        };
        let name = table
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let dir = table
            .get("dir")
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let tier = match table.get("tier").and_then(toml::Value::as_str) {
            None | Some("sdk") => LicenseTier::Sdk,
            Some("product") => LicenseTier::Product,
            Some(other) => {
                return Err(format!(
                    "Unknown publish tier {other:?} in {}",
                    manifest_path.display()
                )
                .into());
            }
        };
        let in_sdk_closure = table
            .get("in_sdk_closure")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            name,
            dir,
            tier,
            in_sdk_closure,
        })
    }
}
