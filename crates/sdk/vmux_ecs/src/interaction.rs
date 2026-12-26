use std::fmt;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};

pub struct InteractionPlugin;

impl Plugin for InteractionPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<TextDraft>()
            .register_type::<FilterQuery>()
            .register_type::<ContextMenuAnchor>()
            .add_observer(apply_text_draft)
            .add_observer(clear_text_draft)
            .add_observer(apply_filter_query)
            .add_observer(open_context_menu)
            .add_observer(dismiss_context_menu);
    }
}

#[vmux_ecs::component(reflect = "vmux_ecs", default, hash)]
pub struct TextDraft(pub String);

impl From<String> for TextDraft {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for TextDraft {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl AsRef<str> for TextDraft {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TextDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[vmux_ecs::component(reflect = "vmux_ecs", default, hash)]
pub struct FilterQuery(pub String);

impl From<String> for FilterQuery {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for FilterQuery {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl AsRef<str> for FilterQuery {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FilterQuery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
#[component(storage = "SparseSet")]
pub struct ContextMenuAnchor {
    pub x: f64,
    pub y: f64,
    pub target: Option<Entity>,
}

impl From<(f64, f64)> for ContextMenuAnchor {
    fn from((x, y): (f64, f64)) -> Self {
        Self { x, y, target: None }
    }
}

impl From<(f64, f64, Entity)> for ContextMenuAnchor {
    fn from((x, y, target): (f64, f64, Entity)) -> Self {
        Self {
            x,
            y,
            target: Some(target),
        }
    }
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct SetTextDraftRequest {
    #[event_target]
    pub entity: Entity,
    pub text: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClearTextDraftRequest {
    #[event_target]
    pub entity: Entity,
}

#[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
pub struct SetFilterQueryRequest {
    #[event_target]
    pub entity: Entity,
    pub query: String,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq)]
pub struct OpenContextMenuRequest {
    #[event_target]
    pub entity: Entity,
    pub anchor: ContextMenuAnchor,
}

#[derive(EntityEvent, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DismissContextMenuRequest {
    #[event_target]
    pub entity: Entity,
}

fn apply_text_draft(
    trigger: On<SetTextDraftRequest>,
    entities: Query<()>,
    mut drafts: Query<&mut TextDraft>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !entities.contains(request.entity) {
        return;
    }
    if let Ok(mut draft) = drafts.get_mut(request.entity) {
        if draft.0 != request.text {
            draft.0.clone_from(&request.text);
        }
    } else {
        commands
            .entity(request.entity)
            .insert(TextDraft(request.text.clone()));
    }
}

fn clear_text_draft(
    trigger: On<ClearTextDraftRequest>,
    entities: Query<(), With<TextDraft>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    if entities.contains(entity) {
        commands.entity(entity).remove::<TextDraft>();
    }
}

fn apply_filter_query(
    trigger: On<SetFilterQueryRequest>,
    entities: Query<()>,
    mut queries: Query<&mut FilterQuery>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !entities.contains(request.entity) {
        return;
    }
    if let Ok(mut filter) = queries.get_mut(request.entity) {
        if filter.0 != request.query {
            filter.0.clone_from(&request.query);
        }
    } else {
        commands
            .entity(request.entity)
            .insert(FilterQuery(request.query.clone()));
    }
}

fn open_context_menu(
    trigger: On<OpenContextMenuRequest>,
    entities: Query<()>,
    mut commands: Commands,
) {
    let request = trigger.event();
    if !entities.contains(request.entity) {
        return;
    }
    if let Some(target) = request.anchor.target
        && !entities.contains(target)
    {
        return;
    }
    commands.entity(request.entity).insert(request.anchor);
}

fn dismiss_context_menu(
    trigger: On<DismissContextMenuRequest>,
    entities: Query<(), With<ContextMenuAnchor>>,
    mut commands: Commands,
) {
    let entity = trigger.event().entity;
    if entities.contains(entity) {
        commands.entity(entity).remove::<ContextMenuAnchor>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_draft_and_filter_query_update_and_clear_via_requests() {
        let mut app = App::new();
        app.add_plugins(InteractionPlugin);
        let entity = app.world_mut().spawn_empty().id();

        app.world_mut().trigger(SetTextDraftRequest {
            entity,
            text: "rename-me.rs".into(),
        });
        app.world_mut().trigger(SetFilterQueryRequest {
            entity,
            query: "status:open".into(),
        });
        app.world_mut().flush();

        assert_eq!(
            app.world().get::<TextDraft>(entity).map(AsRef::as_ref),
            Some("rename-me.rs")
        );
        assert_eq!(
            app.world().get::<FilterQuery>(entity).map(AsRef::as_ref),
            Some("status:open")
        );

        app.world_mut().trigger(SetTextDraftRequest {
            entity,
            text: "renamed.rs".into(),
        });
        app.world_mut().trigger(SetFilterQueryRequest {
            entity,
            query: String::new(),
        });
        app.world_mut().flush();

        assert_eq!(
            app.world()
                .get::<TextDraft>(entity)
                .map(ToString::to_string),
            Some("renamed.rs".to_string())
        );
        assert_eq!(
            app.world().get::<FilterQuery>(entity).map(AsRef::as_ref),
            Some("")
        );

        app.world_mut().trigger(ClearTextDraftRequest { entity });
        app.world_mut().flush();
        assert!(app.world().get::<TextDraft>(entity).is_none());
    }

    #[test]
    fn context_menu_anchor_opens_replaces_rejects_stale_targets_and_dismisses() {
        let mut app = App::new();
        app.add_plugins(InteractionPlugin);
        let host = app.world_mut().spawn_empty().id();
        let target = app.world_mut().spawn_empty().id();
        let stale = app.world_mut().spawn_empty().id();
        app.world_mut().despawn(stale);

        app.world_mut().trigger(OpenContextMenuRequest {
            entity: host,
            anchor: ContextMenuAnchor::from((120.0, 240.0, stale)),
        });
        app.world_mut().flush();
        assert!(app.world().get::<ContextMenuAnchor>(host).is_none());

        app.world_mut().trigger(OpenContextMenuRequest {
            entity: host,
            anchor: ContextMenuAnchor::from((120.0, 240.0, target)),
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<ContextMenuAnchor>(host),
            Some(&ContextMenuAnchor {
                x: 120.0,
                y: 240.0,
                target: Some(target),
            })
        );

        app.world_mut().trigger(OpenContextMenuRequest {
            entity: host,
            anchor: ContextMenuAnchor::from((32.5, 64.0)),
        });
        app.world_mut().flush();
        assert_eq!(
            app.world().get::<ContextMenuAnchor>(host),
            Some(&ContextMenuAnchor {
                x: 32.5,
                y: 64.0,
                target: None,
            })
        );

        app.world_mut()
            .trigger(DismissContextMenuRequest { entity: host });
        app.world_mut().flush();
        assert!(app.world().get::<ContextMenuAnchor>(host).is_none());
    }
}
