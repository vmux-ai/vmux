use crate::{
    ConsumesNativeKey, ExitFullscreenShortcut, HideWindowsShortcut, KeyboardContext,
    KeyboardContextSet, NativeKey, NativeKeyClaimSet, NativeKeyInput, NativeKeyInputSet,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use bevy_window::prelude::*;
use vmux_api::input::KeyModifiers;
use vmux_ecs::{Active, WindowFullscreen, WindowFullscreenSet};
use vmux_manifest::command::{DirectCommand, HasChordPrefix, KeyCombo, Keymap};

pub(super) struct KeyboardGesturesPlugin;

impl Plugin for KeyboardGesturesPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ExitFullscreenShortcut>()
            .add_message::<HideWindowsShortcut>()
            .add_systems(Startup, spawn_application_key_bindings)
            .add_systems(
                Update,
                (sync_application_key_bindings, ApplyDeferred)
                    .chain()
                    .in_set(NativeKeyClaimSet)
                    .after(KeyboardContextSet)
                    .after(WindowFullscreenSet),
            )
            .add_systems(Update, publish_shortcuts.after(NativeKeyInputSet));
    }
}

#[derive(Component)]
struct ExitFullscreenKey;

#[derive(Component)]
struct HideWindowsKey;

#[derive(Component, Default)]
struct HideWindowsGesture {
    started_at_ms: Option<i64>,
    triggered: bool,
}

const HIDE_WINDOWS_DOUBLE_TAP_MS: i64 = 450;
const HIDE_WINDOWS_HOLD_MS: i64 = 900;

fn spawn_application_key_bindings(mut commands: Commands) {
    commands.spawn((
        Name::new("Hide windows key"),
        HideWindowsKey,
        HideWindowsGesture::default(),
        NativeKey {
            key: KeyCode::KeyQ,
            modifiers: KeyModifiers {
                super_key: true,
                ..Default::default()
            },
        },
        ConsumesNativeKey,
        Active,
    ));
    for shift in [false, true] {
        commands.spawn((
            Name::new("Exit fullscreen key"),
            ExitFullscreenKey,
            NativeKey {
                key: KeyCode::Escape,
                modifiers: KeyModifiers {
                    shift,
                    ..Default::default()
                },
            },
            ConsumesNativeKey,
        ));
    }
}

fn sync_application_key_bindings(
    context: Query<&KeyboardContext>,
    fullscreen: Query<&WindowFullscreen, (With<Window>, With<Active>)>,
    keymaps: Query<&Keymap>,
    bindings: Populated<
        (
            Entity,
            &NativeKey,
            Has<Active>,
            Has<HideWindowsKey>,
            Has<ExitFullscreenKey>,
        ),
        Or<(With<HideWindowsKey>, With<ExitFullscreenKey>)>,
    >,
    mut commands: Commands,
) {
    let page_owns_escape = context
        .single()
        .ok()
        .is_some_and(|context| context.page_owns_escape);
    let fullscreen_active = fullscreen
        .single()
        .ok()
        .is_some_and(|fullscreen| fullscreen.0);
    for (entity, native_key, active, is_hide, is_exit_fullscreen) in &bindings {
        let combo = KeyCombo::from(native_key);
        let overridden = keymaps.iter().any(|map| {
            DirectCommand::from((map, &combo)).0.is_some() || HasChordPrefix::from((map, &combo)).0
        });
        let enabled = if is_hide {
            !overridden
        } else if is_exit_fullscreen {
            fullscreen_active && !page_owns_escape && !overridden
        } else {
            false
        };
        if active == enabled {
            continue;
        }
        if enabled {
            commands.entity(entity).insert(Active);
        } else {
            commands.entity(entity).remove::<Active>();
        }
    }
}

fn publish_shortcuts(
    mut inputs: PopulatedMessageReader<NativeKeyInput>,
    mut bindings: Query<(Has<ExitFullscreenKey>, Option<&mut HideWindowsGesture>), With<Active>>,
    mut exit_fullscreen: MessageWriter<ExitFullscreenShortcut>,
    mut hide_windows: MessageWriter<HideWindowsShortcut>,
) {
    for input in inputs.read() {
        let Some(claim) = input.claim else {
            continue;
        };
        let Ok((exits, gesture)) = bindings.get_mut(claim) else {
            continue;
        };
        if exits {
            exit_fullscreen.write(ExitFullscreenShortcut);
        }
        if let Some(mut gesture) = gesture {
            let triggered = if input.repeat {
                gesture.started_at_ms.is_some_and(|started_at_ms| {
                    !gesture.triggered
                        && input.pressed_at_ms.saturating_sub(started_at_ms) >= HIDE_WINDOWS_HOLD_MS
                }) && {
                    gesture.triggered = true;
                    true
                }
            } else {
                let double_tap = !gesture.triggered
                    && gesture.started_at_ms.is_some_and(|started_at_ms| {
                        (0..=HIDE_WINDOWS_DOUBLE_TAP_MS)
                            .contains(&input.pressed_at_ms.saturating_sub(started_at_ms))
                    });
                if double_tap {
                    gesture.triggered = true;
                    true
                } else {
                    gesture.started_at_ms = Some(input.pressed_at_ms);
                    gesture.triggered = false;
                    false
                }
            };
            if triggered {
                hide_windows.write(HideWindowsShortcut);
            }
        }
    }
}
