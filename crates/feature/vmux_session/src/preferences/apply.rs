use std::collections::HashSet;

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::prelude::*;
use vmux_api::protocol::AcpModeOption;
use vmux_api::session::ModelOptionEntry;
use vmux_ecs::{Description, Order};

use super::state::{
    Apply, Choice, Described, Drain, File, Kind, Loaded, OptionId, Queued, Ready, RememberMode,
    RememberModel, RememberModels, RememberModes, Root,
};
use super::write::Writes;
use crate::driver::preferences::Content;
use crate::{AgentId, Route};

pub(super) struct ApplyPlugin;

impl BevyPlugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(restore)
            .add_observer(drain)
            .add_observer(select_model)
            .add_observer(select_mode)
            .add_observer(replace_models)
            .add_observer(replace_modes);
    }
}

impl Writes<'_, '_> {
    fn option(
        &mut self,
        parent: Entity,
        index: usize,
        id: &str,
        name: &str,
        description: Option<&str>,
        retained: &mut HashSet<Entity>,
    ) -> bool {
        for (entity, owner, current_id, current_name, current_description, order, described) in
            &self.options
        {
            if owner.parent() != parent || current_id.0 != id || retained.contains(&entity) {
                continue;
            }
            retained.insert(entity);
            if current_name.as_str() == name
                && current_description.0 == description.unwrap_or("")
                && order.0 as usize == index
                && described == description.is_some()
            {
                return false;
            }
            let mut target = self.commands.entity(entity);
            target.insert((
                Name::new(name.to_string()),
                Description(description.unwrap_or("").to_string()),
                Order(index as u32),
            ));
            if description.is_some() {
                target.insert(Described);
            } else {
                target.remove::<Described>();
            }
            return true;
        }
        let mut target = self.commands.spawn((
            Choice,
            OptionId(id.to_string()),
            Name::new(name.to_string()),
            Description(description.unwrap_or("").to_string()),
            Order(index as u32),
            ChildOf(parent),
        ));
        if description.is_some() {
            target.insert(Described);
        }
        retained.insert(target.id());
        true
    }

    fn remove_options(&mut self, parent: Entity, retained: &HashSet<Entity>) -> bool {
        let mut changed = false;
        for (entity, owner, ..) in &self.options {
            if owner.parent() == parent && !retained.contains(&entity) {
                self.commands.entity(entity).despawn();
                changed = true;
            }
        }
        changed
    }

    fn model_options(&mut self, parent: Entity, models: &[ModelOptionEntry]) -> bool {
        let mut retained = HashSet::new();
        let mut changed = false;
        for (index, model) in models.iter().enumerate() {
            changed |= self.option(
                parent,
                index,
                &model.id,
                &model.name,
                Some(&model.description),
                &mut retained,
            );
        }
        changed | self.remove_options(parent, &retained)
    }

    fn mode_options(&mut self, parent: Entity, modes: &[AcpModeOption]) -> bool {
        let mut retained = HashSet::new();
        let mut changed = false;
        for (index, mode) in modes.iter().enumerate() {
            changed |= self.option(
                parent,
                index,
                &mode.id,
                &mode.name,
                mode.description.as_deref(),
                &mut retained,
            );
        }
        changed | self.remove_options(parent, &retained)
    }
}

fn drain(
    event: On<Drain>,
    files: Query<&ChildOf, (With<File>, With<Ready>)>,
    roots: Query<(), With<Root>>,
    mut pending: Query<(
        Entity,
        &ChildOf,
        &Order,
        &mut Queued,
        Option<&RememberModel>,
        Option<&RememberMode>,
        Option<&RememberModels>,
        Option<&RememberModes>,
    )>,
    mut commands: Commands,
) {
    let Ok(parent) = files.get(event.file) else {
        return;
    };
    if !roots.contains(parent.parent()) {
        return;
    }
    let mut ordered = Vec::new();
    for (entity, parent, order, queued, _, _, models, modes) in &pending {
        if parent.parent() == event.file && !queued.consumed {
            ordered.push((models.is_none() && modes.is_none(), order.0, entity));
        }
    }
    ordered.sort_unstable_by_key(|(choice, order, _)| (*choice, *order));
    for (_, _, entity) in ordered {
        let Ok((_, _, _, mut queued, model, mode, models, modes)) = pending.get_mut(entity) else {
            continue;
        };
        if queued.consumed {
            continue;
        }
        queued.consumed = true;
        if let Some(request) = model {
            commands.trigger(Apply {
                file: event.file,
                request: request.clone(),
            });
        }
        if let Some(request) = mode {
            commands.trigger(Apply {
                file: event.file,
                request: request.clone(),
            });
        }
        if let Some(request) = models {
            commands.trigger(Apply {
                file: event.file,
                request: request.clone(),
            });
        }
        if let Some(request) = modes {
            commands.trigger(Apply {
                file: event.file,
                request: request.clone(),
            });
        }
        commands.entity(entity).despawn();
    }
}

fn select_model(event: On<Apply<RememberModel>>, mut writes: Writes) {
    let file = event.file;
    if !writes.accepts(file, Kind::Models) {
        return;
    }
    let entity = writes.agent(file, &event.request.agent_id);
    if writes.has_options(entity) && !writes.contains(entity, &event.request.model_id) {
        return;
    }
    let changed = writes.update(entity, &event.request.model_id, None);
    writes.accept(file, changed);
}

fn select_mode(event: On<Apply<RememberMode>>, mut writes: Writes) {
    let file = event.file;
    if !writes.accepts(file, Kind::Modes) {
        return;
    }
    let entity = writes.agent(file, &event.request.agent_id);
    if writes.has_options(entity) && !writes.contains(entity, &event.request.mode_id) {
        return;
    }
    let changed = writes.update(entity, &event.request.mode_id, None);
    writes.accept(file, changed);
}

fn replace_models(event: On<Apply<RememberModels>>, mut writes: Writes) {
    if event.request.models.is_empty() {
        return;
    }
    let file = event.file;
    if !writes.accepts(file, Kind::Models) {
        return;
    }
    let entity = writes.agent(file, &event.request.agent_id);
    let previous = writes.selected(entity).to_string();
    let selected = if event
        .request
        .models
        .iter()
        .any(|model| model.id == previous)
    {
        previous.as_str()
    } else if event
        .request
        .models
        .iter()
        .any(|model| model.id == event.request.selected)
    {
        event.request.selected.as_str()
    } else {
        event.request.models[0].id.as_str()
    };
    let changed = writes.update(entity, selected, Some(&event.request.url))
        | writes.model_options(entity, &event.request.models);
    writes.accept(file, changed);
}

fn replace_modes(event: On<Apply<RememberModes>>, mut writes: Writes) {
    if event.request.modes.is_empty() {
        return;
    }
    let file = event.file;
    if !writes.accepts(file, Kind::Modes) {
        return;
    }
    let entity = writes.agent(file, &event.request.agent_id);
    let previous = writes.selected(entity).to_string();
    let selected = if event.request.modes.iter().any(|mode| mode.id == previous) {
        previous.as_str()
    } else if event
        .request
        .modes
        .iter()
        .any(|mode| mode.id == event.request.selected)
    {
        event.request.selected.as_str()
    } else {
        event.request.modes[0].id.as_str()
    };
    let changed = writes.update(entity, selected, Some(&event.request.url))
        | writes.mode_options(entity, &event.request.modes);
    writes.accept(file, changed);
}

fn restore(event: On<Loaded>, mut writes: Writes) {
    let kind = match &event.content {
        Content::Models(_) => Kind::Models,
        Content::Modes(_) => Kind::Modes,
        Content::Written => return,
    };
    if !writes.accepts(event.file, kind) {
        return;
    }
    match &event.content {
        Content::Models(records) => {
            for (agent, record) in records {
                let entity = writes.agent(event.file, agent);
                let url = if !record.url.is_empty() && Route::parse(&record.url).is_none() {
                    Route::manager_for_agent(&AgentId(agent.clone()))
                } else {
                    record.url.clone()
                };
                writes.update(entity, &record.selected, Some(&url));
                writes.model_options(entity, &record.models);
            }
        }
        Content::Modes(records) => {
            for (agent, record) in records {
                let entity = writes.agent(event.file, agent);
                let url = if !record.url.is_empty() && Route::parse(&record.url).is_none() {
                    String::new()
                } else {
                    record.url.clone()
                };
                writes.update(entity, &record.selected, Some(&url));
                writes.mode_options(entity, &record.modes);
            }
        }
        Content::Written => {}
    }
    writes.commands.entity(event.file).insert(Ready);
}
