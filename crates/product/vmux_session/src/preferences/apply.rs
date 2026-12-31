use std::collections::HashSet;

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::prelude::*;
use vmux_api::session::AgentManagerRoute;
use vmux_ecs::{Description, Order, Revision};
use vmux_store::Save;

use super::codec::Content;
use super::state::{
    Apply, Choice, Described, Drain, File, Kind, Loaded, OptionId, Preference, Queued, Ready,
    RememberMode, RememberModel, RememberModels, RememberModes, Root, Selection, SourceUrl,
};
use crate::{AgentId, Route};

pub(super) struct ApplyPlugin;

impl BevyPlugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(restore)
            .add_observer(drain)
            .add_observer(select_model)
            .add_observer(select_mode)
            .add_observer(replace_models)
            .add_observer(replace_modes)
            .add_observer(write_selection)
            .add_observer(write_options)
            .add_observer(sync_options);
    }
}

#[derive(Event)]
struct ApplySelection {
    file: Entity,
    kind: Kind,
    agent_id: String,
    selected: String,
}

#[derive(Event)]
struct ApplyOptions {
    file: Entity,
    kind: Kind,
    agent_id: String,
    preferred: String,
    url: String,
    options: Vec<(String, String, Option<String>)>,
    keep_previous: bool,
    accept: bool,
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

fn select_model(event: On<Apply<RememberModel>>, mut commands: Commands) {
    commands.trigger(ApplySelection {
        file: event.file,
        kind: Kind::Models,
        agent_id: event.request.agent_id.clone(),
        selected: event.request.model_id.clone(),
    });
}

fn select_mode(event: On<Apply<RememberMode>>, mut commands: Commands) {
    commands.trigger(ApplySelection {
        file: event.file,
        kind: Kind::Modes,
        agent_id: event.request.agent_id.clone(),
        selected: event.request.mode_id.clone(),
    });
}

fn write_selection(
    event: On<ApplySelection>,
    roots: Query<(), With<Root>>,
    mut files: Query<(&ChildOf, &Kind, &mut File, &mut Revision)>,
    mut entries: Query<(Entity, &ChildOf, &AgentId, &mut Selection), With<Preference>>,
    options: Query<(&ChildOf, &OptionId), With<Choice>>,
    mut commands: Commands,
) {
    let Ok((parent, candidate, mut state, mut revision)) = files.get_mut(event.file) else {
        return;
    };
    if *candidate != event.kind
        || !roots.contains(parent.parent())
        || revision.0.checked_add(1).is_none()
    {
        return;
    }
    let entity = entries
        .iter()
        .find(|(_, parent, agent, _)| parent.parent() == event.file && agent.0 == event.agent_id)
        .map(|(entity, ..)| entity)
        .unwrap_or_else(|| {
            commands
                .spawn((
                    Preference,
                    AgentId(event.agent_id.clone()),
                    Selection::default(),
                    SourceUrl::default(),
                    Name::new(event.agent_id.clone()),
                    ChildOf(event.file),
                ))
                .remove::<Save>()
                .id()
        });
    let has_options = options.iter().any(|(parent, _)| parent.parent() == entity);
    if has_options
        && !options
            .iter()
            .any(|(parent, option)| parent.parent() == entity && option.0 == event.selected)
    {
        return;
    }
    let changed = match entries.get_mut(entity) {
        Ok((_, _, _, mut current)) => {
            if current.0 != event.selected {
                current.0.clone_from(&event.selected);
                true
            } else {
                false
            }
        }
        Err(_) => {
            commands
                .entity(entity)
                .insert((Selection(event.selected.clone()), SourceUrl::default()));
            true
        }
    };
    state.retry_allowed = true;
    if changed && let Some(next) = revision.0.checked_add(1).map(Revision) {
        *revision = next;
    }
}

fn replace_models(event: On<Apply<RememberModels>>, mut commands: Commands) {
    if event.request.models.is_empty() {
        return;
    }
    let options = event
        .request
        .models
        .iter()
        .map(|model| {
            (
                model.id.clone(),
                model.name.clone(),
                Some(model.description.clone()),
            )
        })
        .collect();
    commands.trigger(ApplyOptions {
        file: event.file,
        kind: Kind::Models,
        agent_id: event.request.agent_id.clone(),
        preferred: event.request.selected.clone(),
        url: event.request.url.clone(),
        options,
        keep_previous: true,
        accept: true,
    });
}

fn replace_modes(event: On<Apply<RememberModes>>, mut commands: Commands) {
    if event.request.modes.is_empty() {
        return;
    }
    let options = event
        .request
        .modes
        .iter()
        .map(|mode| (mode.id.clone(), mode.name.clone(), mode.description.clone()))
        .collect();
    commands.trigger(ApplyOptions {
        file: event.file,
        kind: Kind::Modes,
        agent_id: event.request.agent_id.clone(),
        preferred: event.request.selected.clone(),
        url: event.request.url.clone(),
        options,
        keep_previous: true,
        accept: true,
    });
}

fn restore(
    event: On<Loaded>,
    roots: Query<(), With<Root>>,
    files: Query<(&ChildOf, &Kind, &Revision), With<File>>,
    mut commands: Commands,
) {
    let kind = match &event.content {
        Content::Models(_) => Kind::Models,
        Content::Modes(_) => Kind::Modes,
        Content::Written => return,
    };
    if !files.get(event.file).is_ok_and(|(parent, candidate, rev)| {
        *candidate == kind && roots.contains(parent.parent()) && rev.0.checked_add(1).is_some()
    }) {
        return;
    }
    match &event.content {
        Content::Models(records) => {
            for (agent, record) in records {
                let url = if !record.url.is_empty()
                    && Route::try_from(record.url.as_str()).ok().is_none()
                {
                    String::from(AgentManagerRoute {
                        scheme: "vmux",
                        agent,
                    })
                } else {
                    record.url.clone()
                };
                commands.trigger(ApplyOptions {
                    file: event.file,
                    kind: Kind::Models,
                    agent_id: agent.clone(),
                    preferred: record.selected.clone(),
                    url,
                    options: record
                        .models
                        .iter()
                        .map(|m| (m.id.clone(), m.name.clone(), Some(m.description.clone())))
                        .collect(),
                    keep_previous: false,
                    accept: false,
                });
            }
        }
        Content::Modes(records) => {
            for (agent, record) in records {
                let url = if !record.url.is_empty()
                    && Route::try_from(record.url.as_str()).ok().is_none()
                {
                    String::new()
                } else {
                    record.url.clone()
                };
                commands.trigger(ApplyOptions {
                    file: event.file,
                    kind: Kind::Modes,
                    agent_id: agent.clone(),
                    preferred: record.selected.clone(),
                    url,
                    options: record
                        .modes
                        .iter()
                        .map(|m| (m.id.clone(), m.name.clone(), m.description.clone()))
                        .collect(),
                    keep_previous: false,
                    accept: false,
                });
            }
        }
        Content::Written => {}
    }
    commands.entity(event.file).insert(Ready);
}

#[derive(EntityEvent)]
struct SyncOptions {
    #[event_target]
    entry: Entity,
    file: Entity,
    options: Vec<(String, String, Option<String>)>,
    entry_changed: bool,
    accept: bool,
}

fn write_options(
    event: On<ApplyOptions>,
    roots: Query<(), With<Root>>,
    files: Query<(&ChildOf, &Kind, &Revision), With<File>>,
    mut entries: Query<
        (Entity, &ChildOf, &AgentId, &mut Selection, &mut SourceUrl),
        With<Preference>,
    >,
    mut commands: Commands,
) {
    let Ok((parent, candidate, revision)) = files.get(event.file) else {
        return;
    };
    if *candidate != event.kind
        || !roots.contains(parent.parent())
        || revision.0.checked_add(1).is_none()
    {
        return;
    }
    let entity = entries
        .iter()
        .find(|(_, parent, agent, ..)| parent.parent() == event.file && agent.0 == event.agent_id)
        .map(|(entity, ..)| entity)
        .unwrap_or_else(|| {
            commands
                .spawn((
                    Preference,
                    AgentId(event.agent_id.clone()),
                    Selection::default(),
                    SourceUrl::default(),
                    Name::new(event.agent_id.clone()),
                    ChildOf(event.file),
                ))
                .remove::<Save>()
                .id()
        });
    let previous = entries
        .get(entity)
        .map_or("", |(_, _, _, selected, _)| selected.0.as_str())
        .to_string();
    let selected = if event.keep_previous {
        if event.options.iter().any(|option| option.0 == previous) {
            previous.as_str()
        } else if event
            .options
            .iter()
            .any(|option| option.0 == event.preferred)
        {
            event.preferred.as_str()
        } else {
            event.options.first().map_or("", |option| option.0.as_str())
        }
    } else {
        event.preferred.as_str()
    };
    let entry_changed = match entries.get_mut(entity) {
        Ok((_, _, _, mut current, mut source)) => {
            let mut updated = false;
            if current.0 != selected {
                current.0 = selected.to_string();
                updated = true;
            }
            if source.0 != event.url {
                source.0.clone_from(&event.url);
                updated = true;
            }
            updated
        }
        Err(_) => {
            commands.entity(entity).insert((
                Selection(selected.to_string()),
                SourceUrl(event.url.clone()),
            ));
            true
        }
    };
    commands.trigger(SyncOptions {
        entry: entity,
        file: event.file,
        options: event.options.clone(),
        entry_changed,
        accept: event.accept,
    });
}

fn sync_options(
    event: On<SyncOptions>,
    mut files: Query<(&mut File, &mut Revision)>,
    options: Query<
        (
            Entity,
            &ChildOf,
            &OptionId,
            &Name,
            &Description,
            &Order,
            Has<Described>,
        ),
        With<Choice>,
    >,
    mut commands: Commands,
) {
    let entity = event.entry;
    let mut changed = event.entry_changed;
    let mut retained = HashSet::new();
    for (index, (id, name, description)) in event.options.iter().enumerate() {
        let mut matched = false;
        for (opt, owner, cid, cname, cdesc, order, described) in &options {
            if owner.parent() != entity || cid.0 != *id || retained.contains(&opt) {
                continue;
            }
            retained.insert(opt);
            matched = true;
            if cname.as_str() != name
                || cdesc.0 != description.as_deref().unwrap_or("")
                || order.0 as usize != index
                || described != description.is_some()
            {
                let mut target = commands.entity(opt);
                target.insert((
                    Name::new(name.clone()),
                    Description(description.clone().unwrap_or_default()),
                    Order(index as u32),
                ));
                if description.is_some() {
                    target.insert(Described);
                } else {
                    target.remove::<Described>();
                }
                changed = true;
            }
            break;
        }
        if !matched {
            let mut target = commands.spawn((
                Choice,
                OptionId(id.clone()),
                Name::new(name.clone()),
                Description(description.clone().unwrap_or_default()),
                Order(index as u32),
                ChildOf(entity),
            ));
            if description.is_some() {
                target.insert(Described);
            }
            retained.insert(target.id());
            changed = true;
        }
    }
    for (opt, owner, ..) in &options {
        if owner.parent() == entity && !retained.contains(&opt) {
            commands.entity(opt).despawn();
            changed = true;
        }
    }
    if event.accept
        && let Ok((mut state, mut revision)) = files.get_mut(event.file)
    {
        state.retry_allowed = true;
        if changed && let Some(next) = revision.0.checked_add(1).map(Revision) {
            *revision = next;
        }
    }
}
