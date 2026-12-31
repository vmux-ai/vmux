use std::collections::HashSet;

use super::{SpaceConfig, SpaceKey, SpaceProject};

const KNOWN_PROJECT_LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub struct SpaceProjectRecord {
    pub space_id: String,
    pub project: SpaceProject,
}

impl From<SpaceProjectRecord> for Box<dyn FnOnce(&mut SpaceConfig) -> bool> {
    fn from(mut record: SpaceProjectRecord) -> Self {
        Box::new(move |config: &mut SpaceConfig| {
            if let Some(known) = config
                .projects
                .iter()
                .chain(config.spaces.values().flat_map(|s| &s.projects))
                .find(|p| {
                    p.path == record.project.path
                        || p.as_ref() == record.project.path
                        || p.id == record.project.path
                })
            {
                record.project.id.clone_from(&known.id);
                record.project.label.clone_from(&known.label);
            }
            if record.project.id.is_empty() {
                record.project.id = uuid::Uuid::new_v4().to_string();
            }
            let known = match config
                .projects
                .iter()
                .position(|p| p.path == record.project.path)
            {
                Some(0) => false,
                Some(at) => {
                    let existing = config.projects.remove(at);
                    config.projects.insert(0, existing);
                    true
                }
                None => {
                    config.projects.insert(0, record.project.clone());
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
            let key = SpaceKey::try_from((&SpaceKey(record.space_id.clone()), &config.spaces))
                .map(|key| key.0)
                .unwrap_or_else(|()| record.space_id.clone());
            let overrides = config.spaces.entry(key).or_default();
            let in_use = record.project.as_ref().to_string();
            let mut folded = false;
            if record.project.checkout.is_some()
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
                .find(|held| held.path == record.project.path)
            {
                Some(held) => {
                    let moved = held.checkout != record.project.checkout;
                    held.checkout = record.project.checkout.clone();
                    held.id.clone_from(&record.project.id);
                    held.label.clone_from(&record.project.label);
                    moved
                }
                None => {
                    overrides.projects.push(record.project);
                    true
                }
            };
            let promoted = overrides.active_project.as_deref() != Some(in_use.as_str());
            if promoted {
                overrides.active_project = Some(in_use);
            }
            known || listed || promoted || folded
        })
    }
}
