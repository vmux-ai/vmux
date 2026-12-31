use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::AcpModeOption;
use vmux_contract::session::event::{ModeState, ModelOptionEntry, ModelState};
use vmux_contract::session::remote::{ChatModeStateChanged, ChatModelStateChanged};
use vmux_contract::session::surface::{SessionView, SessionViews};
use vmux_contract::session::{AgentId, Session};
use vmux_ecs::{EntityTarget, UiPageReady};

use crate::host::runtime::{
    AcpSessionConfigState, InitialAcpSessionConfig, PendingAcpSessionConfig,
};

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(sync_page_model_state)
            .add_observer(project_model_state)
            .add_observer(project_mode_state)
            .add_systems(Update, (push_state_to_page, remove_state));
    }
}

#[derive(EntityEvent)]
struct ProjectSessionConfig {
    #[event_target]
    session: Entity,
    webview: Option<Entity>,
}

fn push_state_to_page(
    sessions: Populated<Entity, (With<Session>, Changed<AcpSessionConfigState>)>,
    mut commands: Commands,
) {
    for session in &sessions {
        commands.trigger(ProjectSessionConfig {
            session,
            webview: None,
        });
    }
}

fn remove_state(mut removed: RemovedComponents<AcpSessionConfigState>, mut commands: Commands) {
    for session in removed.read() {
        commands.trigger(ProjectSessionConfig {
            session,
            webview: None,
        });
    }
}

fn sync_page_model_state(trigger: On<UiPageReady>, targets: SessionViews, mut commands: Commands) {
    let webview = trigger.event().page;
    let Some(session) = targets.session(webview) else {
        return;
    };
    commands.trigger(ProjectSessionConfig {
        session,
        webview: Some(webview),
    });
}

fn project_model_state(
    trigger: On<ProjectSessionConfig>,
    sessions: Query<(&AgentId, Option<&AcpSessionConfigState>), With<Session>>,
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    initial: Query<(&ChildOf, &InitialAcpSessionConfig)>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    chat_views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok((agent_id, configs)) = sessions.get(session) else {
        return;
    };
    let mut model = ModelState {
        agent_key: agent_id.0.clone(),
        ..Default::default()
    };
    if let Some(configs) = configs {
        if let Some(cfg) = configs
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some("model"))
        {
            let value = pending
                .iter()
                .find(|(p, entry)| p.parent() == session && entry.config_id == cfg.config_id)
                .map(|(_, entry)| entry.value.as_str())
                .unwrap_or(&cfg.current_value);
            let name = cfg
                .values
                .iter()
                .find(|option| option.value == value)
                .map(|option| option.name.as_str())
                .unwrap_or(value);
            let default_value = initial
                .iter()
                .find(|(p, entry)| p.parent() == session && entry.config_id == cfg.config_id)
                .map(|(_, entry)| entry.value.as_str())
                .unwrap_or(&cfg.current_value);
            model.current_model_id = value.to_string();
            model.current_model_name = name.to_string();
            model.default_model_id = default_value.to_string();
            model.models = cfg
                .values
                .iter()
                .map(|o| ModelOptionEntry {
                    id: o.value.clone(),
                    name: o.name.clone(),
                    description: o.description.clone().unwrap_or_default(),
                })
                .collect();
        }
        if let Some(cfg) = configs
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some("thought_level"))
        {
            model.effort_current = pending
                .iter()
                .find(|(p, entry)| p.parent() == session && entry.config_id == cfg.config_id)
                .map(|(_, entry)| entry.value.as_str())
                .unwrap_or(&cfg.current_value)
                .to_string();
            model.effort_default = initial
                .iter()
                .find(|(p, entry)| p.parent() == session && entry.config_id == cfg.config_id)
                .map(|(_, entry)| entry.value.as_str())
                .unwrap_or(&cfg.current_value)
                .to_string();
            model.effort_levels = cfg.values.iter().map(|o| o.value.clone()).collect();
        }
    }
    if let Some(webview) = trigger.event().webview {
        commands.trigger(ChatModelStateChanged {
            webview,
            state: model,
        });
        return;
    }
    for (target, children) in &stacks {
        if Entity::from(*target) != session {
            continue;
        }
        for webview in children
            .iter()
            .filter(|entity| chat_views.contains(*entity))
        {
            commands.trigger(ChatModelStateChanged {
                webview,
                state: model.clone(),
            });
        }
    }
}

fn project_mode_state(
    trigger: On<ProjectSessionConfig>,
    sessions: Query<Option<&AcpSessionConfigState>, With<Session>>,
    pending: Query<(&ChildOf, &PendingAcpSessionConfig)>,
    stacks: Query<(&EntityTarget<Session>, &Children)>,
    chat_views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok(configs) = sessions.get(session) else {
        return;
    };
    let mode = match configs.and_then(|configs| {
        configs
            .configs
            .iter()
            .find(|config| config.category.as_deref() == Some("mode"))
    }) {
        Some(cfg) => ModeState {
            current_mode_id: pending
                .iter()
                .find(|(p, entry)| p.parent() == session && entry.config_id == cfg.config_id)
                .map(|(_, entry)| entry.value.as_str())
                .unwrap_or(&cfg.current_value)
                .to_string(),
            modes: cfg
                .values
                .iter()
                .map(|o| AcpModeOption {
                    id: o.value.clone(),
                    name: o.name.clone(),
                    description: o.description.clone(),
                })
                .collect(),
        },
        None => ModeState::default(),
    };
    if let Some(webview) = trigger.event().webview {
        commands.trigger(ChatModeStateChanged {
            webview,
            state: mode,
        });
        return;
    }
    for (target, children) in &stacks {
        if Entity::from(*target) != session {
            continue;
        }
        for webview in children
            .iter()
            .filter(|entity| chat_views.contains(*entity))
        {
            commands.trigger(ChatModeStateChanged {
                webview,
                state: mode.clone(),
            });
        }
    }
}
