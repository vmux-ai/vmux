use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{CreatedAt, OperationState};

use crate::platform::{DxPlatform, Host};
use crate::steps::StorageCleanStep;
use crate::tui_render::{
    CleanPrompt, NoticeStyle, PromptDecided, PromptFrame, PromptSelection, RenderedFrame,
    TerminalMode,
};
use crate::{Predecessor, Step, Tail};

use super::{
    CleanConfirming, CleanPreviewed, FlushSet, Hud, LiveOutput, PromptActive, TerminalControl,
    TuiSet,
};

pub(super) struct PromptPlugin;

impl bevy_app::Plugin for PromptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (open, cancel).chain().in_set(TuiSet::Prompt))
            .add_systems(Update, finish.in_set(FlushSet::Prompt));
    }
}

fn open(
    mut previews: MessageReader<CleanPreviewed>,
    mode: Res<TerminalMode>,
    existing: Query<(), With<CleanConfirming>>,
    mut hud: ResMut<Hud>,
    mut output: LiveOutput,
    mut commands: Commands,
) {
    for preview in previews.read() {
        if !mode.interactive || preview.reclaimable_count == 0 || existing.contains(preview.root) {
            continue;
        }
        hud.live_session_active = false;
        hud.expanded = false;
        output.stop_ticker();
        output.clear_transient();
        let prompt = commands
            .spawn((
                CleanPrompt {
                    reclaimable_count: preview.reclaimable_count,
                    free_bytes: preview.free_bytes,
                    cache_bytes: preview.cache_bytes,
                    targets: preview.targets.clone(),
                },
                PromptSelection(true),
                PromptFrame(0),
                RenderedFrame::default(),
                ChildOf(preview.root),
            ))
            .id();
        commands
            .entity(preview.root)
            .insert((CleanConfirming, PromptActive(prompt)));
    }
}

fn cancel(
    active: Query<(Entity, &PromptActive), With<CleanConfirming>>,
    mut session: TerminalControl,
    mut commands: Commands,
) {
    if Host::signal_pending().is_none() {
        return;
    }
    for (root, handle) in &active {
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(root)
            .remove::<(CleanConfirming, PromptActive)>();
    }
}

fn finish(
    mut decisions: MessageReader<PromptDecided>,
    mut roots: Query<(&mut Tail, &PromptActive), With<CleanConfirming>>,
    mut output: LiveOutput,
    mut session: TerminalControl,
    mode: Res<TerminalMode>,
    mut commands: Commands,
) {
    for decision in decisions.read() {
        let Ok((mut tail, handle)) = roots.get_mut(decision.root) else {
            continue;
        };
        session.deactivate();
        commands.entity(handle.0).despawn();
        commands
            .entity(decision.root)
            .remove::<(CleanConfirming, PromptActive)>();
        if decision.confirmed {
            let mut step = commands.spawn((
                Step,
                Name::new("Clean build cache"),
                StorageCleanStep {
                    apply: true,
                    allowed_targets: Some(decision.targets.clone()),
                },
                OperationState::Pending,
                CreatedAt::now(),
                ChildOf(decision.root),
                crate::Attempt(1),
            ));
            if let Some(previous) = tail.0 {
                step.insert(Predecessor(previous));
            }
            tail.0 = Some(step.id());
        } else if mode.interactive {
            let line = crate::tui_render::ProgressRenderer(*mode)
                .notice_line(NoticeStyle::Detail, "Kept preview only; no caches deleted.");
            output.write_block(&line);
        }
    }
}
