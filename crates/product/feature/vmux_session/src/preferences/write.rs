use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use moonshine_save::prelude::Save;
use vmux_ecs::{Description, Order, Revision};

use super::state::{
    Choice, Described, File, Kind, OptionId, Preference, Root, Selection, SourceUrl,
};
use crate::AgentId;

#[derive(SystemParam)]
pub(super) struct Writes<'w, 's> {
    roots: Query<'w, 's, (), With<Root>>,
    files: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static Kind,
            &'static mut File,
            &'static mut Revision,
        ),
    >,
    entries: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static AgentId,
            &'static mut Selection,
            &'static mut SourceUrl,
        ),
        With<Preference>,
    >,
    pub(super) options: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static OptionId,
            &'static Name,
            &'static Description,
            &'static Order,
            Has<Described>,
        ),
        With<Choice>,
    >,
    pub(super) commands: Commands<'w, 's>,
}

impl Writes<'_, '_> {
    pub(super) fn accepts(&self, file: Entity, kind: Kind) -> bool {
        self.files
            .get(file)
            .is_ok_and(|(_, parent, candidate, _, revision)| {
                *candidate == kind
                    && self.roots.contains(parent.parent())
                    && revision.next().is_some()
            })
    }

    pub(super) fn agent(&mut self, file: Entity, id: &str) -> Entity {
        for (entity, parent, agent, _, _) in &self.entries {
            if parent.parent() == file && agent.0 == id {
                return entity;
            }
        }
        self.commands
            .spawn((
                Preference,
                AgentId(id.to_string()),
                Selection::default(),
                SourceUrl::default(),
                Name::new(id.to_string()),
                ChildOf(file),
            ))
            .remove::<Save>()
            .id()
    }

    pub(super) fn selected(&self, entity: Entity) -> &str {
        self.entries
            .get(entity)
            .map_or("", |(_, _, _, selected, _)| selected.0.as_str())
    }

    pub(super) fn contains(&self, entity: Entity, id: &str) -> bool {
        self.options
            .iter()
            .any(|(_, parent, option, ..)| parent.parent() == entity && option.0 == id)
    }

    pub(super) fn has_options(&self, entity: Entity) -> bool {
        self.options
            .iter()
            .any(|(_, parent, ..)| parent.parent() == entity)
    }

    pub(super) fn update(&mut self, entity: Entity, selected: &str, url: Option<&str>) -> bool {
        let Ok((_, _, _, mut current, mut source)) = self.entries.get_mut(entity) else {
            self.commands.entity(entity).insert((
                Selection(selected.to_string()),
                SourceUrl(url.unwrap_or("").to_string()),
            ));
            return true;
        };
        let mut changed = false;
        if current.0 != selected {
            current.0 = selected.to_string();
            changed = true;
        }
        if let Some(url) = url
            && source.0 != url
        {
            source.0 = url.to_string();
            changed = true;
        }
        changed
    }

    pub(super) fn accept(&mut self, file: Entity, changed: bool) {
        if let Ok((_, _, _, mut state, mut revision)) = self.files.get_mut(file) {
            state.retry_allowed = true;
            if changed && let Some(next) = revision.next() {
                *revision = next;
            }
        }
    }
}
