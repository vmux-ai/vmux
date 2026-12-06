use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Result;

pub(super) struct Package {
    pub(super) name: String,
    pub(super) directory: PathBuf,
    pub(super) dependencies: BTreeSet<String>,
}

impl Package {
    pub(super) fn previous(manifest: &Path, source: &str, workspace: &toml::Value) -> Result<Self> {
        let document: toml::Value = toml::from_str(source)?;
        let name = document
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing historical CI package name")?;
        let mut dependencies = BTreeSet::new();
        Self::dependencies(&document, workspace, &mut dependencies)?;
        if let Some(targets) = document.get("target").and_then(toml::Value::as_table) {
            for target in targets.values() {
                Self::dependencies(target, workspace, &mut dependencies)?;
            }
        }
        Ok(Self {
            name: name.to_owned(),
            directory: manifest
                .parent()
                .ok_or("Missing historical CI package directory")?
                .to_owned(),
            dependencies,
        })
    }

    fn dependencies(
        document: &toml::Value,
        workspace: &toml::Value,
        names: &mut BTreeSet<String>,
    ) -> Result<()> {
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let Some(dependencies) = document.get(kind).and_then(toml::Value::as_table) else {
                continue;
            };
            for (alias, value) in dependencies {
                let value = if value.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                    workspace
                        .get("workspace")
                        .and_then(|workspace| workspace.get("dependencies"))
                        .and_then(|dependencies| dependencies.get(alias))
                        .ok_or("Missing inherited historical CI dependency")?
                } else {
                    value
                };
                names.insert(
                    value
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(alias)
                        .to_owned(),
                );
            }
        }
        Ok(())
    }
}
