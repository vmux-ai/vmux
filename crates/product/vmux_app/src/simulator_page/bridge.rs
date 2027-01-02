use bevy_app::{App, Plugin};
use vmux_ecs::{UiEventMessagePlugin, UiStateMapPlugin};
use vmux_simulator::{
    ClipboardOperation, ClipboardRequest, HardwareButtonRequest, InputKeyRequest,
    InputModifiedKeyRequest, InputTextRequest, Snapshot, SoftwareKeyboardRequest, TouchRequest,
};

use super::contract::{
    SimulatorClipboardCopyRequest, SimulatorClipboardCutRequest, SimulatorClipboardPasteRequest,
    SimulatorClipboardSelectAllRequest, SimulatorInputHardwareButtonRequest,
    SimulatorInputKeyRequest, SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest,
    SimulatorSoftwareKeyboard, SimulatorTouch, SimulatorUiState,
};

pub(super) struct SimulatorEventBridgePlugin;

impl Plugin for SimulatorEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStateMapPlugin::<Snapshot, SimulatorUiState>::default(),
            UiEventMessagePlugin::<SimulatorTouch, TouchRequest> {
                map: |target, p| TouchRequest {
                    target,
                    phase: p.phase,
                    x: p.x,
                    y: p.y,
                },
            },
            UiEventMessagePlugin::<SimulatorInputTextRequest, InputTextRequest> {
                map: |target, p| InputTextRequest {
                    target,
                    text: p.text.clone(),
                },
            },
            UiEventMessagePlugin::<SimulatorInputKeyRequest, InputKeyRequest> {
                map: |target, p| InputKeyRequest {
                    target,
                    code: p.code,
                },
            },
            UiEventMessagePlugin::<SimulatorInputModifiedKeyRequest, InputModifiedKeyRequest> {
                map: |target, p| InputModifiedKeyRequest {
                    target,
                    code: p.code,
                    modifiers: p.modifiers,
                },
            },
            UiEventMessagePlugin::<SimulatorInputHardwareButtonRequest, HardwareButtonRequest> {
                map: |target, p| HardwareButtonRequest {
                    view: Some(target),
                    button: p.button,
                },
            },
            UiEventMessagePlugin::<SimulatorClipboardCopyRequest, ClipboardRequest> {
                map: |target, _| ClipboardRequest {
                    view: Some(target),
                    operation: ClipboardOperation::Copy,
                },
            },
            UiEventMessagePlugin::<SimulatorClipboardCutRequest, ClipboardRequest> {
                map: |target, _| ClipboardRequest {
                    view: Some(target),
                    operation: ClipboardOperation::Cut,
                },
            },
            UiEventMessagePlugin::<SimulatorClipboardPasteRequest, ClipboardRequest> {
                map: |target, _| ClipboardRequest {
                    view: Some(target),
                    operation: ClipboardOperation::Paste,
                },
            },
            UiEventMessagePlugin::<SimulatorClipboardSelectAllRequest, ClipboardRequest> {
                map: |target, _| ClipboardRequest {
                    view: Some(target),
                    operation: ClipboardOperation::SelectAll,
                },
            },
            UiEventMessagePlugin::<SimulatorSoftwareKeyboard, SoftwareKeyboardRequest> {
                map: |target, _| SoftwareKeyboardRequest { view: Some(target) },
            },
        ));
    }
}
