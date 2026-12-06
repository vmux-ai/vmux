use std::collections::HashSet;
use std::path::Path;

use crate::Result;
use crate::project_config::{ConsumerGraphRule, DxProjectConfig};

pub(crate) struct Graph<'a>(&'a str);

impl<'a> Graph<'a> {
    pub(crate) fn check_named(root: &Path, profile: &str, tree: &'a str) -> Result<()> {
        let config = DxProjectConfig::load(root)?;
        let Some(rule) = config.ci.consumer_graphs.get(profile) else {
            return Err(format!(
                "Missing [ci.consumer_graphs.{profile}] in {}/vmux.toml",
                root.display()
            )
            .into());
        };
        Self::check_rule(tree, rule)
    }

    pub(crate) fn check_rule(tree: &'a str, rule: &ConsumerGraphRule) -> Result<()> {
        Self(tree).packages(&rule.required, &rule.forbidden)
    }

    fn packages(&self, required: &[String], forbidden: &[String]) -> Result<()> {
        let mut packages = HashSet::new();
        for line in self.0.lines() {
            if let Some(package) = line.split_whitespace().next() {
                packages.insert(package);
            }
        }
        for required in required {
            if !packages.contains(required.as_str()) {
                return Err(format!("The consumer must exercise SDK package {required}").into());
            }
        }
        for forbidden in forbidden {
            if packages.contains(forbidden.as_str()) {
                return Err(format!(
                    "Framework consumer links native application dependency {forbidden}"
                )
                .into());
            }
        }
        Ok(())
    }
}
