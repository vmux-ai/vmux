use std::collections::BTreeSet;
use std::error::Error;
use std::path::{Path, PathBuf};

use crate::Result;

pub(super) struct Package {
    pub(super) name: String,
    pub(super) directory: PathBuf,
    pub(super) dependencies: BTreeSet<String>,
}

impl TryFrom<(&Path, &str, &toml::Value)> for Package {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((manifest, source, workspace): (&Path, &str, &toml::Value)) -> Result<Self> {
        let document: toml::Value = toml::from_str(source)?;
        let name = document
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml::Value::as_str)
            .ok_or("Missing historical CI package name")?;
        let mut dependencies = BTreeSet::new();
        let mut sections = vec![&document];
        if let Some(targets) = document.get("target").and_then(toml::Value::as_table) {
            sections.extend(targets.values());
        }
        for section in sections {
            for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
                let Some(entries) = section.get(kind).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (alias, value) in entries {
                    let value =
                        if value.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                            workspace
                                .get("workspace")
                                .and_then(|workspace| workspace.get("dependencies"))
                                .and_then(|entries| entries.get(alias))
                                .ok_or("Missing inherited historical CI dependency")?
                        } else {
                            value
                        };
                    dependencies.insert(
                        value
                            .get("package")
                            .and_then(toml::Value::as_str)
                            .unwrap_or(alias)
                            .to_owned(),
                    );
                }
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
}
