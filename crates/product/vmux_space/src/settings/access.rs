use std::collections::HashSet;

use super::{SpaceConfig, SpaceKey, SpaceProject};

const KNOWN_PROJECT_LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub struct SpaceProjectRecord {
    pub space_id: String,
    pub project: SpaceProject,
}

impl SpaceProjectRecord {
    pub fn remember_into(mut self, config: &mut SpaceConfig) -> bool {
        if let Some(known) = config
            .projects
            .iter()
            .chain(config.spaces.values().flat_map(|s| &s.projects))
            .find(|p| {
                p.path == self.project.path
                    || p.as_ref() == self.project.path
                    || p.id == self.project.path
            })
        {
            self.project.id.clone_from(&known.id);
            self.project.label.clone_from(&known.label);
        }
        if self.project.id.is_empty() {
            self.project.id = uuid::Uuid::new_v4().to_string();
        }
        let known = match config
            .projects
            .iter()
            .position(|p| p.path == self.project.path)
        {
            Some(0) => false,
            Some(at) => {
                let existing = config.projects.remove(at);
                config.projects.insert(0, existing);
                true
            }
            None => {
                config.projects.insert(0, self.project.clone());
                let mut removable = 0;
                let referenced: HashSet<&str> = config
                    .spaces
                    .values()
                    .flat_map(|space| space.projects.iter().map(|p| p.path.as_str()))
                    .collect();
                config.projects.retain(|project| {
                    if project.label.is_some() || referenced.contains(project.path.as_str()) {
                        return true;
                    }
                    removable += 1;
                    removable <= KNOWN_PROJECT_LIMIT
                });
                true
            }
        };
        let key = SpaceKey(self.space_id.clone())
            .find_key(&config.spaces)
            .unwrap_or_else(|| self.space_id.clone());
        let overrides = config.spaces.entry(key).or_default();
        let in_use = self.project.as_ref().to_string();
        let mut folded = false;
        if self.project.checkout.is_some()
            && let Some(at) = overrides
                .projects
                .iter()
                .position(|held| held.path == in_use)
        {
            overrides.projects.remove(at);
            folded = true;
        }
        let listed = match overrides
            .projects
            .iter_mut()
            .find(|held| held.path == self.project.path)
        {
            Some(held) => {
                let moved = held.checkout != self.project.checkout;
                held.checkout = self.project.checkout.clone();
                held.id.clone_from(&self.project.id);
                held.label.clone_from(&self.project.label);
                moved
            }
            None => {
                overrides.projects.push(self.project);
                true
            }
        };
        let promoted = overrides.active_project.as_deref() != Some(in_use.as_str());
        if promoted {
            overrides.active_project = Some(in_use);
        }
        known || listed || promoted || folded
    }
}
