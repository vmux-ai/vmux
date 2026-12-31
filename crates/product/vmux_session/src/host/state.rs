use std::mem;

use super::conversation::{Agents, Conversation, ConversationTranscript, LiveTurn, Log, Snapshot};
use super::model::{Models, Picker};
use super::prompt::{AttachmentPreviews, Attachments, Browsed, Media};
use crate::state::{ChatUiState, ChatUiStatePatch};
use bevy_app::{App, Last, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
#[cfg(host)]
use vmux_api::UiState;
#[cfg(host)]
use vmux_api::mcp::McpServersUiState;
#[cfg(not(host))]
use vmux_api::page::{UiStateEmit, UiStateSnapshot};
pub use vmux_contract::session::remote::{
    ChatRuntime, PublishComposerEffect, RepublishChatUiState,
};
#[cfg(host)]
use vmux_ecs::{UiStatePlugin, UiStateWrite};

pub struct ChatUiStatePlugin;

impl Plugin for ChatUiStatePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(not(host))]
        app.add_message::<UiStateEmit>();
        #[cfg(host)]
        app.add_plugins(UiStatePlugin::<ChatUiState>::default())
            .add_observer(project_mcp);
        app.add_message::<PublishComposerEffect>()
            .add_message::<RepublishChatUiState>()
            .add_systems(Startup, spawn_runtime)
            .add_systems(Update, publish_composer_effects)
            .add_systems(Last, emit_ui);
    }
}

#[derive(Component, Default)]
pub struct ChatUiStateProjection {
    #[cfg(not(host))]
    state: ChatUiState,
    pub(super) patches: Vec<ChatUiStatePatch>,
}

fn spawn_runtime(mut commands: Commands) {
    commands.spawn((
        ChatRuntime,
        ChatUiStateProjection::default(),
        Models::default(),
        Picker::default(),
        Attachments::default(),
        super::prompt::ChatPromptFocusRevision::default(),
        AttachmentPreviews::default(),
        Browsed::default(),
        Media::default(),
        Conversation::default(),
        Log::default(),
        LiveTurn::default(),
        Agents::default(),
        Snapshot::default(),
        ConversationTranscript::default(),
    ));
}

fn publish_composer_effects(
    mut effects: PopulatedMessageReader<PublishComposerEffect>,
    If(mut projection): If<Single<&mut ChatUiStateProjection, With<ChatRuntime>>>,
) {
    for PublishComposerEffect(effect) in effects.read() {
        projection.patches.push(effect.clone().into());
    }
}

#[cfg(host)]
fn project_mcp(
    trigger: On<UiStateWrite<McpServersUiState>>,
    views: super::session::SessionViews,
    targets: Query<(), With<super::session::SessionView>>,
    selections: Query<&super::connectors::Connectors>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if !targets.contains(webview) {
        return;
    }
    let selected = views
        .session(webview)
        .and_then(|session| selections.get(session).ok())
        .map(|selection| selection.0.clone())
        .unwrap_or_default();
    let mut normalized =
        McpServersUiState::from_updates(None, vec![trigger.event().update.clone()]);
    normalized.selected = selected;
    commands.trigger(UiStateWrite::<ChatUiState>::from_event(
        webview,
        &normalized,
    ));
}

#[cfg(not(host))]
fn emit_ui(
    If(projection): If<Single<&mut ChatUiStateProjection, With<ChatRuntime>>>,
    mut emits: MessageWriter<UiStateEmit>,
) {
    let mut projection = projection.into_inner();
    if projection.patches.is_empty() {
        return;
    }
    let patches = mem::take(&mut projection.patches);
    for patch in patches {
        vmux_api::UiStateProjection::apply(&mut projection.state, patch);
    }
    let Ok(emit) = UiStateEmit::try_from(UiStateSnapshot(&projection.state)) else {
        return;
    };
    emits.write(emit);
}

#[cfg(host)]
fn emit_ui(
    If(mut projection): If<Single<&mut ChatUiStateProjection, With<ChatRuntime>>>,
    targets: Populated<Entity, With<super::session::SessionView>>,
    mut commands: Commands,
) {
    let patches = mem::take(&mut projection.patches);
    for target in &targets {
        for patch in &patches {
            commands.trigger(UiStateWrite::<ChatUiState>::from_event(target, patch));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{ChatSnapshot, ModelState};
    use rkyv::rancor;

    #[test]
    fn patches_build_a_retained_tree() {
        let event = <ChatUiState as vmux_api::UiState>::from_updates(
            None,
            vec![ChatSnapshot::default().into(), ModelState::default().into()],
        );
        let bytes = rkyv::to_bytes::<rancor::Error>(&event).unwrap();
        let decoded = rkyv::from_bytes::<ChatUiState, rancor::Error>(&bytes).unwrap();
        assert!(decoded.snapshot_ready);
        assert!(decoded.model_ready);
    }
}
