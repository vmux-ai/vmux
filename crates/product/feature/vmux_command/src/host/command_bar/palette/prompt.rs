use super::{OpenVersion, PaletteContext, PaletteDraftInput, PaletteSnapshot};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Changed, Commands};
use vmux_api::chat::{PromptHistory, PromptHistoryRequest};
use vmux_api::command_bar::{CommandBarUiState, CommandBarUiStatePatch};
use vmux_ecs::UiStateWrite;
use vmux_ecs::launcher::{HostsLauncher, RendersLauncherPanel};

pub(super) struct PalettePromptPlugin;

impl Plugin for PalettePromptPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(receive_history)
            .add_systems(
                PreUpdate,
                attach.run_if(
                    any_with_component::<RendersLauncherPanel>
                        .or_else(any_with_component::<HostsLauncher>),
                ),
            )
            .add_systems(
                PostUpdate,
                (update, request_history)
                    .chain()
                    .before(super::PaletteProjection)
                    .run_if(any_with_component::<PalettePrompt>),
            );
    }
}

#[derive(Component, Default)]
pub(super) struct PalettePrompt {
    open: OpenVersion,
    desired: Option<PromptContext>,
    loaded: Option<PromptContext>,
    inflight: Option<PromptFlight>,
}

#[derive(Clone, PartialEq, Eq)]
struct PromptContext {
    agent: String,
    cwd: String,
}

#[derive(Clone, PartialEq, Eq)]
struct PromptFlight {
    open_generation: u64,
    context: PromptContext,
}

type NewPromptPages<'w, 's> = Query<
    'w,
    's,
    Entity,
    (
        Or<(With<RendersLauncherPanel>, With<HostsLauncher>)>,
        Without<PalettePrompt>,
    ),
>;

fn attach(pages: NewPromptPages, mut commands: Commands) {
    for page in &pages {
        commands.entity(page).insert(PalettePrompt::default());
    }
}

type PalettePromptUpdates<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PaletteContext,
        &'static mut PalettePrompt,
        &'static mut PaletteSnapshot,
        Option<&'static mut PaletteDraftInput>,
    ),
    Changed<PaletteContext>,
>;

fn update(mut palettes: PalettePromptUpdates) {
    for (_, context, mut prompt, mut snapshot, mut input) in &mut palettes {
        let Some(opened) = prompt.open.accept(context.open_id) else {
            continue;
        };
        if opened {
            prompt.desired = None;
            prompt.loaded = None;
            prompt.inflight = None;
            snapshot.open_id = context.open_id;
            snapshot.prompt_history.clear();
            if let Some(input) = input.as_deref_mut() {
                input.history_cursor = None;
                input.history_scratch.clear();
            }
        }
        let desired =
            (!context.agent.is_empty() && !context.cwd.is_empty()).then(|| PromptContext {
                agent: context.agent.clone(),
                cwd: context.cwd.clone(),
            });
        if prompt.desired != desired {
            prompt.desired = desired;
            prompt.loaded = None;
            prompt.inflight = None;
            snapshot.prompt_history.clear();
            if let Some(input) = input.as_deref_mut() {
                input.history_cursor = None;
                input.history_scratch.clear();
            }
        }
    }
}

fn receive_history(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(&mut PalettePrompt, &mut PaletteSnapshot)>,
) {
    let Some(response) = <CommandBarUiStatePatch as vmux_api::UiStatePatch<PromptHistory>>::payload(
        &trigger.event().update,
    ) else {
        return;
    };
    let Ok((mut prompt, mut snapshot)) = palettes.get_mut(trigger.event().webview) else {
        return;
    };
    let Some(flight) = prompt.inflight.take() else {
        return;
    };
    if flight.open_generation == prompt.open.generation()
        && prompt.desired.as_ref() == Some(&flight.context)
    {
        snapshot.prompt_history.clone_from(&response.prompts);
        prompt.loaded = Some(flight.context);
    }
}

fn request_history(mut palettes: Query<(Entity, &mut PalettePrompt)>, mut commands: Commands) {
    for (target, mut prompt) in &mut palettes {
        if prompt.inflight.is_some() || prompt.desired == prompt.loaded {
            continue;
        }
        let Some(context) = prompt.desired.clone() else {
            continue;
        };
        prompt.inflight = Some(PromptFlight {
            open_generation: prompt.open.generation(),
            context: context.clone(),
        });
        commands.trigger(vmux_ecs::UiEvent {
            page: target,
            payload: PromptHistoryRequest {
                agent: context.agent,
                cwd: context.cwd,
            },
        });
    }
}
