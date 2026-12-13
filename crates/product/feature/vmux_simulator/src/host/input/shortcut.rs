use super::super::{
    ActiveSimulatorView, HardwareButtonRequest, SimulatorClipboardRequest, SimulatorFocusSet,
    SimulatorInputSet, SimulatorSoftwareKeyboardRequest,
};
use crate::event::{HardwareButton, SimulatorClipboardOperation};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_input::keyboard::KeyCode;
use vmux_api::input::KeyModifiers;
use vmux_ecs::Active;
use vmux_input::{
    ConsumesNativeKey, NativeKey, NativeKeyClaimSet, NativeKeyInput, NativeKeyInputSet,
    PassesNativeKey,
};

pub(super) struct SimulatorNativeKeyPlugin;

impl Plugin for SimulatorNativeKeyPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NativeKeyInput>()
            .add_systems(Startup, spawn_native_key_bindings)
            .add_systems(
                Update,
                (sync_native_key_bindings, ApplyDeferred)
                    .chain()
                    .after(SimulatorFocusSet)
                    .before(NativeKeyClaimSet)
                    .before(SimulatorInputSet),
            )
            .add_systems(
                Update,
                handle_native_key
                    .after(NativeKeyInputSet)
                    .before(SimulatorInputSet),
            );
    }
}

#[derive(Component)]
struct SimulatorNativeKey;

#[derive(Component)]
struct SimulatorHardwareKey(HardwareButton);

#[derive(Component)]
struct SimulatorClipboardKey(SimulatorClipboardOperation);

#[derive(Component)]
struct SimulatorSoftwareKeyboardKey;

type SimulatorNativeKeyBindings<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static SimulatorHardwareKey>,
        Option<&'static SimulatorClipboardKey>,
        Has<SimulatorSoftwareKeyboardKey>,
    ),
    With<Active>,
>;

fn spawn_native_key_bindings(mut commands: Commands) {
    let command = KeyModifiers {
        super_key: true,
        ..Default::default()
    };
    for (key, button) in [
        (KeyCode::KeyH, HardwareButton::Home),
        (KeyCode::KeyL, HardwareButton::Lock),
        (KeyCode::KeyS, HardwareButton::Siri),
    ] {
        commands.spawn((
            Name::new(format!("Simulator {button:?} key")),
            SimulatorNativeKey,
            SimulatorHardwareKey(button),
            NativeKey {
                key,
                modifiers: command,
            },
            ConsumesNativeKey,
        ));
    }
    for (key, operation) in [
        (KeyCode::KeyA, SimulatorClipboardOperation::SelectAll),
        (KeyCode::KeyC, SimulatorClipboardOperation::Copy),
        (KeyCode::KeyX, SimulatorClipboardOperation::Cut),
        (KeyCode::KeyV, SimulatorClipboardOperation::Paste),
    ] {
        commands.spawn((
            Name::new(format!("Simulator {operation:?} key")),
            SimulatorNativeKey,
            SimulatorClipboardKey(operation),
            NativeKey {
                key,
                modifiers: command,
            },
            ConsumesNativeKey,
        ));
    }
    commands.spawn((
        Name::new("Simulator software keyboard key"),
        SimulatorNativeKey,
        SimulatorSoftwareKeyboardKey,
        NativeKey {
            key: KeyCode::KeyK,
            modifiers: command,
        },
        ConsumesNativeKey,
    ));
    for key in [
        KeyCode::KeyZ,
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::Backspace,
        KeyCode::Delete,
    ] {
        for shift in [false, true] {
            commands.spawn((
                Name::new(format!("Simulator command {key:?} pass-through")),
                SimulatorNativeKey,
                NativeKey {
                    key,
                    modifiers: KeyModifiers { shift, ..command },
                },
                PassesNativeKey,
            ));
        }
    }
    for key in [
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
        KeyCode::Backspace,
        KeyCode::Delete,
    ] {
        for shift in [false, true] {
            commands.spawn((
                Name::new(format!("Simulator option {key:?} pass-through")),
                SimulatorNativeKey,
                NativeKey {
                    key,
                    modifiers: KeyModifiers {
                        shift,
                        alt: true,
                        ..Default::default()
                    },
                },
                PassesNativeKey,
            ));
        }
    }
}

fn sync_native_key_bindings(
    simulator: Query<(), With<ActiveSimulatorView>>,
    bindings: Query<(Entity, Has<Active>), With<SimulatorNativeKey>>,
    mut commands: Commands,
) {
    let enabled = !simulator.is_empty();
    for (entity, active) in &bindings {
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

fn handle_native_key(
    mut inputs: MessageReader<NativeKeyInput>,
    bindings: SimulatorNativeKeyBindings,
    mut buttons: MessageWriter<HardwareButtonRequest>,
    mut clipboard: MessageWriter<SimulatorClipboardRequest>,
    mut keyboard: MessageWriter<SimulatorSoftwareKeyboardRequest>,
) {
    for input in inputs.read() {
        let Some(claim) = input.claim else { continue };
        let Ok((button, operation, software_keyboard)) = bindings.get(claim) else {
            continue;
        };
        if let Some(button) = button {
            buttons.write(HardwareButtonRequest {
                view: None,
                button: button.0,
            });
        }
        if let Some(operation) = operation {
            clipboard.write(SimulatorClipboardRequest {
                view: None,
                operation: operation.0,
            });
        }
        if software_keyboard {
            keyboard.write(SimulatorSoftwareKeyboardRequest { view: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;

    struct NativeKeyHarness {
        app: App,
    }

    impl NativeKeyHarness {
        fn new() -> Self {
            let mut app = App::new();
            app.add_plugins(bevy_app::TaskPoolPlugin::default())
                .add_message::<HardwareButtonRequest>()
                .add_message::<SimulatorClipboardRequest>()
                .add_message::<SimulatorSoftwareKeyboardRequest>()
                .add_plugins(SimulatorNativeKeyPlugin);
            app.world_mut().spawn(ActiveSimulatorView);
            app.update();
            Self { app }
        }

        fn claim<T: Component>(&mut self, key: KeyCode) -> Entity {
            let mut query = self
                .app
                .world_mut()
                .query_filtered::<(Entity, &NativeKey), (With<T>, With<Active>)>();
            query
                .iter(self.app.world())
                .find_map(|(entity, binding)| (binding.key == key).then_some(entity))
                .expect("native key binding")
        }

        fn press(&mut self, claim: Entity, key: KeyCode) {
            self.app
                .world_mut()
                .resource_mut::<Messages<NativeKeyInput>>()
                .write(NativeKeyInput {
                    key: Some(key),
                    native_code: 0,
                    text: String::new(),
                    modifiers: KeyModifiers {
                        super_key: true,
                        ..Default::default()
                    },
                    repeat: false,
                    captured: false,
                    claim: Some(claim),
                    pressed_at_ms: 0,
                });
            self.app.update();
        }
    }

    #[test]
    fn native_hardware_key_is_dispatched_by_its_binding_entity() {
        let mut harness = NativeKeyHarness::new();
        let claim = harness.claim::<SimulatorHardwareKey>(KeyCode::KeyH);

        harness.press(claim, KeyCode::KeyH);

        let requests = harness
            .app
            .world_mut()
            .resource_mut::<Messages<HardwareButtonRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(
            requests,
            vec![HardwareButtonRequest {
                view: None,
                button: HardwareButton::Home,
            }]
        );
    }
}
