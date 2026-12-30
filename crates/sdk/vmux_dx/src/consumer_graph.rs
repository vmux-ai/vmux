use std::collections::HashSet;
use std::error::Error;
use std::path::Path;

use crate::Result;
use crate::project_config::{ConsumerGraphRule, DxProjectConfig};

pub struct Graph<'a>(&'a str);

impl<'a> TryFrom<(&Path, &str, &'a str)> for Graph<'a> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, profile, tree): (&Path, &str, &'a str)) -> Result<Self> {
        let config = DxProjectConfig::try_from(root)?;
        let Some(rule) = config.ci.consumer_graphs.get(profile) else {
            return Err(format!(
                "Missing [ci.consumer_graphs.{profile}] in {}/vmux.toml",
                root.display()
            )
            .into());
        };
        Self::try_from((tree, rule))
    }
}

impl<'a> TryFrom<(&'a str, &ConsumerGraphRule)> for Graph<'a> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((tree, rule): (&'a str, &ConsumerGraphRule)) -> Result<Self> {
        let graph = Self(tree);
        let mut packages = HashSet::new();
        for line in graph.0.lines() {
            if let Some(package) = line.split_whitespace().next() {
                packages.insert(package);
            }
        }
        for required in &rule.required {
            if !packages.contains(required.as_str()) {
                return Err(format!("The consumer must exercise SDK package {required}").into());
            }
        }
        for forbidden in &rule.forbidden {
            if packages.contains(forbidden.as_str()) {
                return Err(format!(
                    "Framework consumer links native application dependency {forbidden}"
                )
                .into());
            }
        }
        Ok(graph)
    }
}
