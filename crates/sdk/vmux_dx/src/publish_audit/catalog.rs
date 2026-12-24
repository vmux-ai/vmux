use std::path::Path;

use crate::Result;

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
        let manifest_path = root.join("vmux.toml");
        let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &manifest_path,
            16 * 1024 * 1024,
        )
        .map_err(|error| format!("Cannot read {}: {error}", manifest_path.display()))?;
        let parsed: toml::Value = toml::from_str(&source).map_err(|error| {
            format!(
                "Invalid project manifest {}: {error}",
                manifest_path.display()
            )
        })?;
        let entries = parsed
            .get("publish")
            .and_then(|value| value.get("crates"))
            .and_then(toml::Value::as_array)
            .filter(|items| !items.is_empty())
            .ok_or_else(|| {
                format!(
                    "No [[publish.crates]] entries declared in {}/vmux.toml",
                    root.display()
                )
            })?;
        let mut catalog = Vec::with_capacity(entries.len());
        for entry in entries {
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
            catalog.push(Self {
                name,
                dir,
                tier,
                in_sdk_closure,
            });
        }
        Ok(catalog)
    }
}
