use bevy_ecs::prelude::*;
#[cfg(host)]
use vmux_api::chat::SlashCommand;
#[cfg(host)]
use vmux_api::mcp::McpServersRequest;
#[cfg(host)]
use vmux_api::prompt_media::{InlineMediaQuery, InlineMediaReplacement};

#[cfg(host)]
use super::session::SessionView;
#[cfg(host)]
use crate::event::{
    ChatComposerDraft, ChatComposerEffect, ChatDraftChanged, ChatPickFiles, ChatResumeQueryRequest,
    ChatSlashCommandRequest,
};
#[cfg(host)]
use crate::selector::SelectorMode;
#[cfg(host)]
use bevy_app::{App, Plugin};
#[cfg(host)]
use vmux_ui::prompt_recall::{PromptHistoryDirection, PromptRecall, PromptRecallOutcome};

#[derive(Component, Default)]
pub(super) struct ComposerState {
    pub(super) revision: u64,
    pub(super) draft: String,
    pub(super) history_cursor: Option<usize>,
    pub(super) history_scratch: String,
}

#[cfg(host)]
#[derive(EntityEvent)]
pub(super) struct ComposerApply {
    #[event_target]
    pub(super) target: Entity,
    pub(super) draft: String,
    pub(super) focus: bool,
    pub(super) notify: bool,
}

#[cfg(host)]
#[derive(EntityEvent)]
pub(super) struct ComposerDismissSelector {
    #[event_target]
    pub(super) target: Entity,
}

#[cfg(host)]
#[derive(EntityEvent)]
pub(super) struct ComposerRecallHistory {
    #[event_target]
    pub(super) target: Entity,
    pub(super) history: Vec<String>,
    pub(super) direction: PromptHistoryDirection,
}

#[derive(Component, Default)]
pub(super) struct ComposerSelectors {
    media_query: Option<String>,
    resume_active: bool,
    resume_query: String,
    mcp_open: bool,
}

#[derive(EntityEvent)]
pub(super) struct ComposerChanged {
    #[event_target]
    pub(super) target: Entity,
}

#[cfg(host)]
pub struct ChatComposerPlugin;

#[cfg(host)]
impl Plugin for ChatComposerPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, ComposerState>()
            .register_required_components::<SessionView, ComposerSelectors>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                ChatDraftChanged,
                ChatSlashCommandRequest,
            )>::default())
            .add_observer(draft_changed)
            .add_observer(slash_command)
            .add_observer(apply)
            .add_observer(dismiss_selector)
            .add_observer(recall_history)
            .add_observer(project_queries);
    }
}

#[cfg(host)]
fn apply(
    trigger: On<ComposerApply>,
    mut composers: Query<&mut ComposerState>,
    mut commands: Commands,
) {
    let webview = trigger.target;
    let Ok(mut composer) = composers.get_mut(webview) else {
        return;
    };
    composer.history_cursor = None;
    composer.history_scratch.clear();
    composer.draft.clone_from(&trigger.draft);
    composer.revision = composer.revision.wrapping_add(1).max(1);
    let effect = ChatComposerEffect {
        revision: composer.revision,
        draft: composer.draft.clone(),
        focus: trigger.focus,
    };
    commands
        .trigger(vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &effect));
    if trigger.notify {
        commands.trigger(ComposerChanged { target: webview });
    }
}

#[cfg(host)]
fn dismiss_selector(
    trigger: On<ComposerDismissSelector>,
    composers: Query<&ComposerState>,
    mut commands: Commands,
) {
    let webview = trigger.target;
    let Ok(composer) = composers.get(webview) else {
        return;
    };
    let draft = if let Ok(query) = InlineMediaQuery::try_from(composer.draft.as_str()) {
        String::from(InlineMediaReplacement(query, &composer.draft, ""))
    } else if SelectorMode::from(composer.draft.as_str()) != SelectorMode::None {
        String::new()
    } else {
        return;
    };
    commands.trigger(ComposerApply {
        target: webview,
        draft,
        focus: true,
        notify: true,
    });
}

#[cfg(host)]
fn recall_history(
    trigger: On<ComposerRecallHistory>,
    mut composers: Query<&mut ComposerState>,
    mut commands: Commands,
) {
    let webview = trigger.target;
    let Ok(mut composer) = composers.get_mut(webview) else {
        return;
    };
    let outcome = PromptRecallOutcome::from(PromptRecall {
        direction: trigger.direction,
        history: &trigger.history,
        cursor: composer.history_cursor,
        scratch: &composer.history_scratch,
        current: &composer.draft,
    });
    composer.history_cursor = outcome.cursor;
    composer.history_scratch = outcome.scratch;
    composer.draft = outcome.draft;
    composer.revision = composer.revision.wrapping_add(1).max(1);
    let effect = ChatComposerEffect {
        revision: composer.revision,
        draft: composer.draft.clone(),
        focus: true,
    };
    commands
        .trigger(vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &effect));
    commands.trigger(ComposerChanged { target: webview });
}

#[cfg(host)]
fn draft_changed(
    trigger: On<vmux_ecs::UiEvent<ChatDraftChanged>>,
    mut composers: Query<&mut ComposerState, With<SessionView>>,
    targets: super::session::SessionViews,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(mut composer) = composers.get_mut(webview) else {
        return;
    };
    composer.history_cursor = None;
    composer.history_scratch.clear();
    composer.draft.clone_from(&trigger.event().payload.text);
    if let Some(session) = targets.session(webview) {
        commands.entity(session).remove::<vmux_ecs::TextDraft>();
    }
    commands.trigger(ComposerChanged { target: webview });
}

#[cfg(host)]
fn slash_command(
    trigger: On<vmux_ecs::UiEvent<ChatSlashCommandRequest>>,
    views: Query<(), With<SessionView>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let command = trigger.event().payload.command;
    if !views.contains(webview) {
        return;
    }
    let draft = match command {
        SlashCommand::Resume => "/resume ",
        SlashCommand::Mcp => "/connectors ",
        SlashCommand::Model => "/model ",
        SlashCommand::Upload => "",
    };
    commands.trigger(ComposerApply {
        target: webview,
        draft: draft.to_string(),
        focus: true,
        notify: true,
    });
    match command {
        SlashCommand::Upload => commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatPickFiles,
        }),
        SlashCommand::Resume | SlashCommand::Mcp | SlashCommand::Model => {}
    }
}

#[cfg(host)]
fn project_queries(
    trigger: On<ComposerChanged>,
    mut composers: Query<(&ComposerState, &mut ComposerSelectors)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((composer, mut selectors)) = composers.get_mut(webview) else {
        return;
    };
    commands.trigger(
        vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
            webview,
            &ChatComposerDraft {
                text: composer.draft.clone(),
            },
        ),
    );
    let media_query = InlineMediaQuery::try_from(composer.draft.as_str())
        .ok()
        .map(|query| query.query.to_string());
    if selectors.media_query != media_query {
        selectors.media_query.clone_from(&media_query);
        commands.trigger(super::media::ChatMediaQuery {
            webview,
            query: media_query,
        });
    }
    let (resume_active, resume_query) = match SelectorMode::from(composer.draft.as_str()) {
        SelectorMode::Resume(query) => (true, query.to_string()),
        SelectorMode::Commands(query)
            if !query.is_empty() && "resume".starts_with(&query.to_lowercase()) =>
        {
            (true, String::new())
        }
        _ => (false, String::new()),
    };
    if selectors.resume_active != resume_active || selectors.resume_query != resume_query {
        selectors.resume_active = resume_active;
        selectors.resume_query.clone_from(&resume_query);
        commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: ChatResumeQueryRequest {
                active: resume_active,
                query: resume_query,
            },
        });
    }
    let mcp_open = matches!(
        SelectorMode::from(composer.draft.as_str()),
        SelectorMode::Mcp(_)
    );
    if !selectors.mcp_open && mcp_open {
        commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: McpServersRequest,
        });
    }
    selectors.mcp_open = mcp_open;
}

#[cfg(all(test, host))]
mod tests {
    use super::*;

    #[derive(Resource, Default)]
    struct RecordedEffects(Vec<ChatComposerEffect>);

    fn record_effect(
        trigger: On<vmux_ecs::UiStateWrite<crate::state::ChatUiState>>,
        mut effects: ResMut<RecordedEffects>,
    ) {
        if let Some(effect) = &trigger.event().update.composer_effect {
            effects.0.push(effect.clone());
        }
    }

    #[test]
    fn effects_are_revisioned() {
        let mut app = App::new();
        app.add_plugins(ChatComposerPlugin)
            .init_resource::<RecordedEffects>()
            .add_observer(record_effect);
        let page = app.world_mut().spawn(SessionView).id();
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: ChatSlashCommandRequest {
                command: SlashCommand::Resume,
            },
        });
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page,
            payload: ChatSlashCommandRequest {
                command: SlashCommand::Upload,
            },
        });
        app.world_mut().flush();
        let effects = &app.world().resource::<RecordedEffects>().0;
        assert_eq!(effects[0].revision, 1);
        assert_eq!(effects[0].draft, "/resume ");
        assert_eq!(effects[1].revision, 2);
        assert!(effects[1].draft.is_empty());
        assert!(effects[1].focus);
    }

    #[test]
    fn selector_projection_is_entity_state() {
        let mut app = App::new();
        app.add_observer(project_queries);
        let composer = app
            .world_mut()
            .spawn((ComposerState::default(), ComposerSelectors::default()))
            .id();

        app.world_mut()
            .get_mut::<ComposerState>(composer)
            .unwrap()
            .draft = "/res".into();
        app.world_mut()
            .trigger(ComposerChanged { target: composer });
        let selectors = app.world().get::<ComposerSelectors>(composer).unwrap();
        assert!(selectors.resume_active);
        assert!(selectors.resume_query.is_empty());

        app.world_mut()
            .get_mut::<ComposerState>(composer)
            .unwrap()
            .draft = "show @src".into();
        app.world_mut()
            .trigger(ComposerChanged { target: composer });
        let selectors = app.world().get::<ComposerSelectors>(composer).unwrap();
        assert_eq!(selectors.media_query.as_deref(), Some("src"));
        assert!(!selectors.resume_active);

        app.world_mut()
            .get_mut::<ComposerState>(composer)
            .unwrap()
            .draft = "@".into();
        app.world_mut()
            .trigger(ComposerChanged { target: composer });
        assert_eq!(
            app.world()
                .get::<ComposerSelectors>(composer)
                .unwrap()
                .media_query
                .as_deref(),
            Some("")
        );

        app.world_mut()
            .get_mut::<ComposerState>(composer)
            .unwrap()
            .draft = "/mcp ".into();
        app.world_mut()
            .trigger(ComposerChanged { target: composer });
        assert!(
            app.world()
                .get::<ComposerSelectors>(composer)
                .unwrap()
                .mcp_open
        );
    }

    #[test]
    fn prompt_history_is_owned_by_the_composer() {
        let mut app = App::new();
        app.add_plugins(ChatComposerPlugin)
            .init_resource::<RecordedEffects>()
            .add_observer(record_effect);
        let page = app
            .world_mut()
            .spawn((
                SessionView,
                ComposerState {
                    draft: "unfinished".into(),
                    ..Default::default()
                },
            ))
            .id();
        let history = vec!["first".to_string(), "second".to_string()];

        for direction in [
            PromptHistoryDirection::Older,
            PromptHistoryDirection::Older,
            PromptHistoryDirection::Newer,
            PromptHistoryDirection::Newer,
        ] {
            app.world_mut().trigger(ComposerRecallHistory {
                target: page,
                history: history.clone(),
                direction,
            });
            app.world_mut().flush();
        }
        let effects = &app.world().resource::<RecordedEffects>().0;
        assert_eq!(effects[0].draft, "second");
        assert_eq!(effects[1].draft, "first");
        assert_eq!(effects[2].draft, "second");
        assert_eq!(effects[3].draft, "unfinished");
    }

    #[test]
    fn selector_dismissal_is_owned_by_the_composer() {
        let mut app = App::new();
        app.add_plugins(ChatComposerPlugin)
            .init_resource::<RecordedEffects>()
            .add_observer(record_effect);
        let page = app
            .world_mut()
            .spawn((
                SessionView,
                ComposerState {
                    draft: "open @src".into(),
                    ..Default::default()
                },
            ))
            .id();

        app.world_mut()
            .trigger(ComposerDismissSelector { target: page });
        app.world_mut().flush();
        app.world_mut()
            .get_mut::<ComposerState>(page)
            .unwrap()
            .draft = "/model sonnet".into();
        app.world_mut()
            .trigger(ComposerDismissSelector { target: page });
        app.world_mut().flush();

        let effects = &app.world().resource::<RecordedEffects>().0;
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[0].draft, "open ");
        assert!(effects[1].draft.is_empty());
    }
}
