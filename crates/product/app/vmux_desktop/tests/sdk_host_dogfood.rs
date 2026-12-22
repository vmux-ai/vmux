use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::ecs::message::Messages;
use bevy::prelude::*;
use vmux_desktop::{DesktopSdkHostPlugin, ExternalUrlOpened, INSPECT_OVERLAY_HOTKEY_ID};
use vmux_dialog::{
    DialogBackend, DialogId, DialogPlugin, DialogTestBackend, FileDialogCompleted,
    FileDialogOutcome, OpenFileDialogRequest,
};
use vmux_display::{
    DisplayBackend, DisplayBounds, DisplayId, DisplayName, DisplayPlugin, DisplayRefreshRate,
    DisplayScaleFactor, DisplaySnapshot, DisplayWorkArea, RefreshDisplaysRequest,
};
use vmux_flag::{
    CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, FlagChanged, FlagContext, FlagDefinition, FlagKey,
    FlagKind, FlagPlugin, FlagSource, FlagState, FlagValue, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
use vmux_hotkey::{
    HotkeyBackend, HotkeyChord, HotkeyId, HotkeyPlugin, HotkeyTriggered, InjectHotkeyPress,
    RegisterHotkeyRequest,
};
use vmux_inspect::{InspectOverlayPlugin, InspectOverlayState, InspectSnapshot};
use vmux_shell::{
    DeepLinkIngress, OpenExternalUrlRequest, ShellBackend, ShellDryRunLog, ShellOperationCompleted,
    ShellOperationId, ShellOutcome, ShellPlugin,
};
use vmux_window::{
    DisplayWorkArea as WindowDisplayWorkArea, FileDragDropped, FileDragHovered,
    FileDragOutCompleted, FileDragOutDispatched, FileDropPosition, LoadWindowStatesRequest,
    PendingFileDragOut, PersistedWindowGeometry, RecordWindowGeometryRequest,
    SaveWindowStatesRequest, StartFileDragOutRequest, WindowFileDropPlugin, WindowFileHoverState,
    WindowPersistenceKey, WindowStatePlugin, WindowStateStore, WindowStatesLoaded,
    WindowStatesSaved,
};

fn pump_until(
    app: &mut App,
    timeout: Duration,
    label: &str,
    mut predicate: impl FnMut(&mut App) -> bool,
) {
    let deadline = Instant::now() + timeout;
    loop {
        if predicate(app) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for async ECS operation to settle: {label}"
        );
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn build_dogfood_app() -> App {
    let mut app = App::new();
    app.insert_resource(DialogBackend::Test)
        .insert_resource(DisplayBackend::Scripted(vec![DisplaySnapshot {
            id: DisplayId("display-main".to_string()),
            name: DisplayName("Main Display".to_string()),
            bounds: DisplayBounds {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            work_area: DisplayWorkArea {
                x: 0,
                y: 40,
                width: 1920,
                height: 1040,
            },
            scale_factor: DisplayScaleFactor(2.0),
            refresh_rate: DisplayRefreshRate(Some(60.0)),
            is_primary: true,
        }]))
        .insert_resource(HotkeyBackend::Headless)
        .insert_resource(ShellBackend::DryRun)
        .add_plugins((
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::OperationPlugin,
            FlagPlugin,
            DesktopSdkHostPlugin,
        ));
    app
}

#[test]
fn desktop_sdk_host_installs_all_wave_a_plugins_and_processes_round_trips() {
    let mut app = build_dogfood_app();
    let temp = tempfile::tempdir().expect("tempdir");
    let state_path = temp.path().join("window-state.json");
    app.world_mut().resource_mut::<WindowStateStore>().path = state_path.clone();

    app.update();

    assert!(app.is_plugin_added::<DialogPlugin>());
    assert!(app.is_plugin_added::<DisplayPlugin>());
    assert!(app.is_plugin_added::<HotkeyPlugin>());
    assert!(app.is_plugin_added::<ShellPlugin>());
    assert!(app.is_plugin_added::<FlagPlugin>());
    assert!(app.is_plugin_added::<InspectOverlayPlugin>());
    assert!(app.is_plugin_added::<WindowStatePlugin>());
    assert!(app.is_plugin_added::<WindowFileDropPlugin>());

    let flag_context = app.world().resource::<FlagContext>();
    assert_eq!(
        flag_context.attributes.get(CONTEXT_APP_VERSION),
        Some(&env!("CARGO_PKG_VERSION").to_string())
    );
    assert_eq!(
        flag_context.attributes.get(CONTEXT_BUILD_PROFILE),
        Some(&vmux_profile::BUILD_PROFILE.to_string())
    );

    let bridged_area = app
        .world_mut()
        .query::<&WindowDisplayWorkArea>()
        .single(app.world())
        .copied()
        .expect("primary display work area is mirrored for window state clamping");
    assert_eq!(
        bridged_area,
        WindowDisplayWorkArea {
            x: 0,
            y: 40,
            width: 1920,
            height: 1040,
        }
    );

    app.world_mut()
        .resource_mut::<DialogTestBackend>()
        .open_responses
        .push_back(FileDialogOutcome {
            paths: vec![PathBuf::from("/tmp/selected.rs")],
            cancelled: false,
            error: None,
        });
    app.world_mut().write_message(OpenFileDialogRequest {
        id: DialogId(7),
        title: Some("Open Project File".to_string()),
        ..Default::default()
    });
    app.update();
    let dialog_events: Vec<FileDialogCompleted> = app
        .world()
        .resource::<Messages<FileDialogCompleted>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert!(
        dialog_events.iter().any(|event| event.id == DialogId(7)
            && event.paths == vec![PathBuf::from("/tmp/selected.rs")]),
        "expected FileDialogCompleted for DialogId(7), got {dialog_events:?}"
    );

    let updated_display = DisplaySnapshot {
        id: DisplayId("display-main".to_string()),
        name: DisplayName("Main Display".to_string()),
        bounds: DisplayBounds {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        },
        work_area: DisplayWorkArea {
            x: 0,
            y: 30,
            width: 1440,
            height: 870,
        },
        scale_factor: DisplayScaleFactor(2.0),
        refresh_rate: DisplayRefreshRate(Some(120.0)),
        is_primary: true,
    };
    *app.world_mut().resource_mut::<DisplayBackend>() =
        DisplayBackend::Scripted(vec![updated_display]);
    app.world_mut().write_message(RefreshDisplaysRequest);
    app.update();
    let updated_area = app
        .world_mut()
        .query::<&WindowDisplayWorkArea>()
        .single(app.world())
        .copied()
        .expect("updated primary work area");
    assert_eq!(updated_area.width, 1440);
    assert_eq!(updated_area.height, 870);

    let window_entity = app
        .world_mut()
        .spawn(WindowPersistenceKey("main".to_string()))
        .id();
    app.world_mut().write_message(RecordWindowGeometryRequest {
        key: "main".to_string(),
        geometry: PersistedWindowGeometry {
            x: 5000,
            y: -50,
            width: 1600,
            height: 1000,
            maximized: false,
            fullscreen: false,
            display_id: Some("display-main".to_string()),
        },
    });
    app.update();
    let clamped = app
        .world()
        .get::<PersistedWindowGeometry>(window_entity)
        .expect("recorded window geometry attached");
    assert_eq!(clamped.width, 1440);
    assert_eq!(clamped.height, 870);
    assert_eq!(clamped.y, 30);

    app.world_mut().write_message(SaveWindowStatesRequest);
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "WindowStatesSaved",
        |app| {
            app.world()
                .resource::<Messages<WindowStatesSaved>>()
                .iter_current_update_messages()
                .any(|event| event.count == 1)
        },
    );
    assert!(state_path.is_file());

    app.world_mut()
        .resource_mut::<WindowStateStore>()
        .entries
        .clear();
    app.world_mut().write_message(LoadWindowStatesRequest);
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "WindowStatesLoaded",
        |app| {
            app.world()
                .resource::<Messages<WindowStatesLoaded>>()
                .iter_current_update_messages()
                .any(|event| event.count == 1)
        },
    );
    assert!(
        app.world()
            .resource::<WindowStateStore>()
            .entries
            .contains_key("main")
    );

    let drop_path = PathBuf::from("/tmp/dropped.txt");
    app.world_mut().write_message(FileDragHovered {
        window: window_entity,
        paths: vec![drop_path.clone()],
        position: FileDropPosition { x: 120.0, y: 80.0 },
    });
    app.update();
    assert!(
        app.world()
            .get::<WindowFileHoverState>(window_entity)
            .is_some()
    );

    app.world_mut().write_message(FileDragDropped {
        window: window_entity,
        paths: vec![drop_path.clone()],
        position: FileDropPosition { x: 120.0, y: 80.0 },
    });
    app.update();
    assert!(
        app.world()
            .get::<WindowFileHoverState>(window_entity)
            .is_none()
    );

    app.world_mut().write_message(StartFileDragOutRequest {
        window: window_entity,
        paths: vec![drop_path],
    });
    app.update();
    assert!(
        app.world()
            .get::<PendingFileDragOut>(window_entity)
            .is_some()
    );
    assert!(
        app.world()
            .resource::<Messages<FileDragOutDispatched>>()
            .iter_current_update_messages()
            .any(|event| event.window == window_entity)
    );
    app.world_mut().write_message(FileDragOutCompleted {
        window: window_entity,
        accepted: true,
        error: None,
    });
    app.update();
    assert!(
        app.world()
            .get::<PendingFileDragOut>(window_entity)
            .is_none()
    );

    let chord = HotkeyChord::try_from("Ctrl+Shift+I").expect("valid chord");
    app.world_mut().write_message(RegisterHotkeyRequest {
        id: HotkeyId::from(INSPECT_OVERLAY_HOTKEY_ID),
        chord,
    });
    app.update();
    assert!(!app.world().resource::<InspectOverlayState>().open);

    app.world_mut().write_message(InjectHotkeyPress { chord });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<HotkeyTriggered>>()
            .iter_current_update_messages()
            .any(|event| event.id.0 == INSPECT_OVERLAY_HOTKEY_ID)
    );
    assert!(app.world().resource::<InspectOverlayState>().open);
    assert!(app.world().resource::<InspectSnapshot>().revision >= 1);

    app.world_mut().write_message(OpenExternalUrlRequest {
        id: ShellOperationId(99),
        url: "https://vmux.ai".to_string(),
    });
    app.world_mut().write_message(DeepLinkIngress {
        uri: "vmux://debug/".to_string(),
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<ExternalUrlOpened>>()
            .iter_current_update_messages()
            .any(|event| event.0 == "vmux://debug/")
    );
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "ShellOperationCompleted",
        |app| {
            app.world()
                .resource::<Messages<ShellOperationCompleted>>()
                .iter_current_update_messages()
                .any(|event| event.id == ShellOperationId(99) && event.outcome == ShellOutcome::Ok)
        },
    );
    assert_eq!(app.world().resource::<ShellDryRunLog>().entries.len(), 1);

    let key = FlagKey::from("desktop.wave_a.dogfood");
    app.world_mut().write_message(RegisterFlagRequest {
        definition: FlagDefinition {
            key: key.clone(),
            kind: FlagKind::Release,
            default: FlagValue::Bool(false),
            owner: "desktop".to_string(),
            description: "Wave A dogfooding verification flag".to_string(),
            requires: Vec::new(),
        },
    });
    app.update();
    app.world_mut().write_message(SetLocalFlagOverrideRequest {
        key: key.clone(),
        value: FlagValue::Bool(true),
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<FlagChanged>>()
            .iter_current_update_messages()
            .any(|event| {
                event.key == key
                    && event.current == FlagValue::Bool(true)
                    && event.source == FlagSource::Local
            })
    );
    let flag_state = app
        .world_mut()
        .query::<(&FlagDefinition, &FlagState)>()
        .iter(app.world())
        .find(|(def, _)| def.key == key)
        .map(|(_, state)| state.clone())
        .expect("registered flag state");
    assert!(flag_state.enabled);
    assert_eq!(flag_state.source, FlagSource::Local);
}
