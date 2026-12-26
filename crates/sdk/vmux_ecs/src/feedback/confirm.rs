use std::collections::VecDeque;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[vmux_ecs::system_set]
pub struct ConfirmPromptSet;

pub struct ConfirmPromptPlugin;

impl Plugin for ConfirmPromptPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<ConfirmPromptState>>()
            .iter(app.world())
            .next()
            .is_some()
        {
            return;
        }
        app.world_mut()
            .spawn((Name::new("Confirm prompt"), ConfirmPromptState::default()));
        app.add_message::<OpenConfirmPrompt>()
            .add_message::<ResolveConfirmPrompt>()
            .add_message::<ConfirmPromptOpened>()
            .add_message::<ConfirmPromptResolved>()
            .add_systems(
                Update,
                (
                    open.run_if(on_message::<OpenConfirmPrompt>),
                    resolve.run_if(on_message::<ResolveConfirmPrompt>),
                )
                    .chain()
                    .in_set(ConfirmPromptSet),
            );
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmRequest {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub destructive: bool,
    pub correlation_key: String,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ConfirmPromptState {
    pub next_id: u64,
    pub active: Option<ConfirmRequest>,
    pub pending: VecDeque<ConfirmRequest>,
}

impl Default for ConfirmPromptState {
    fn default() -> Self {
        Self {
            next_id: 1,
            active: None,
            pending: VecDeque::new(),
        }
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenConfirmPrompt {
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub destructive: bool,
    pub correlation_key: String,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolveConfirmPrompt {
    pub id: u64,
    pub confirmed: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ConfirmPromptOpened {
    pub request: ConfirmRequest,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ConfirmPromptResolved {
    pub id: u64,
    pub correlation_key: String,
    pub confirmed: bool,
}

fn open(
    mut requests: MessageReader<OpenConfirmPrompt>,
    mut states: Query<&mut ConfirmPromptState>,
    mut opened: MessageWriter<ConfirmPromptOpened>,
) {
    let Some(mut state) = states.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        let id = state.next_id;
        state.next_id = state.next_id.saturating_add(1);
        let confirm = ConfirmRequest {
            id,
            title: request.title.clone(),
            body: request.body.clone(),
            confirm_label: request.confirm_label.clone(),
            cancel_label: request.cancel_label.clone(),
            destructive: request.destructive,
            correlation_key: request.correlation_key.clone(),
        };
        if state.active.is_none() {
            state.active = Some(confirm.clone());
            opened.write(ConfirmPromptOpened { request: confirm });
        } else {
            state.pending.push_back(confirm);
        }
    }
}

fn resolve(
    mut requests: MessageReader<ResolveConfirmPrompt>,
    mut states: Query<&mut ConfirmPromptState>,
    mut opened: MessageWriter<ConfirmPromptOpened>,
    mut resolved: MessageWriter<ConfirmPromptResolved>,
) {
    let Some(mut state) = states.iter_mut().next() else {
        return;
    };
    for request in requests.read() {
        let matches_active = state
            .active
            .as_ref()
            .is_some_and(|active| active.id == request.id);
        if matches_active {
            let Some(active) = state.active.take() else {
                continue;
            };
            resolved.write(ConfirmPromptResolved {
                id: active.id,
                correlation_key: active.correlation_key,
                confirmed: request.confirmed,
            });
            if let Some(next) = state.pending.pop_front() {
                state.active = Some(next.clone());
                opened.write(ConfirmPromptOpened { request: next });
            }
            continue;
        }
        if let Some(index) = state
            .pending
            .iter()
            .position(|queued| queued.id == request.id)
            && let Some(queued) = state.pending.remove(index)
        {
            resolved.write(ConfirmPromptResolved {
                id: queued.id,
                correlation_key: queued.correlation_key,
                confirmed: request.confirmed,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    #[test]
    fn queues_multiple_prompts_in_fifo_order_and_emits_resolution() {
        let mut app = App::new();
        app.add_plugins((ConfirmPromptPlugin, ConfirmPromptPlugin));

        app.world_mut().write_message(OpenConfirmPrompt {
            title: "Delete workspace".into(),
            body: "This removes local metadata.".into(),
            confirm_label: "Delete".into(),
            cancel_label: "Cancel".into(),
            destructive: true,
            correlation_key: "workspace:alpha".into(),
        });
        app.world_mut().write_message(OpenConfirmPrompt {
            title: "Clear cache".into(),
            body: "Cached builds will be purged.".into(),
            confirm_label: "Clear".into(),
            cancel_label: "Keep".into(),
            destructive: false,
            correlation_key: "cache:clear".into(),
        });
        app.update();

        let state = app
            .world_mut()
            .query::<&ConfirmPromptState>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(state.active.as_ref().map(|req| req.id), Some(1));
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].id, 2);

        app.world_mut().write_message(ResolveConfirmPrompt {
            id: 1,
            confirmed: true,
        });
        app.update();

        let state = app
            .world_mut()
            .query::<&ConfirmPromptState>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(state.active.as_ref().map(|req| req.id), Some(2));
        assert!(state.pending.is_empty());

        let resolved: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ConfirmPromptResolved>>()
            .drain()
            .collect();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].correlation_key, "workspace:alpha");
        assert!(resolved[0].confirmed);

        app.world_mut().write_message(ResolveConfirmPrompt {
            id: 2,
            confirmed: false,
        });
        app.update();

        assert!(
            app.world_mut()
                .query::<&ConfirmPromptState>()
                .single(app.world())
                .unwrap()
                .active
                .is_none()
        );
        let resolved: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ConfirmPromptResolved>>()
            .drain()
            .collect();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].correlation_key, "cache:clear");
        assert!(!resolved[0].confirmed);
    }
}
