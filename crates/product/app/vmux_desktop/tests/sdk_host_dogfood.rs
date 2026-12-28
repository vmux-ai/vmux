use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use vmux_desktop::{
    DESKTOP_APP_ID, DesktopSdkHostPlugin, ExternalUrlOpened, INSPECT_OVERLAY_HOTKEY_ID,
};
use vmux_flag::{
    CONTEXT_APP_VERSION, CONTEXT_BUILD_PROFILE, FlagChanged, FlagContext, FlagDefinition, FlagKey,
    FlagKind, FlagPlugin, FlagSource, FlagState, FlagValue, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
use vmux_inspect::{InspectOverlayPlugin, InspectOverlayState, InspectSnapshot};
use vmux_os::acl::{
    AclDecision, AclEvaluated, AclPlugin, CapabilityGrant, CapabilityId, CheckFsReadAccess,
    CheckIpcAccess, DenialReason, FsScope, IpcScope, OriginPattern, RegisterCapabilityRequest,
    RevokeCapabilityRequest, SubjectContext, WindowPattern,
};
use vmux_os::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartPlugin,
    AutostartState, AutostartStatus, DisableAutostartRequest, EnableAutostartRequest,
    QueryAutostartRequest,
};
use vmux_os::crash::{
    BreadcrumbRing, CrashConfig, CrashConsent, CrashPlugin, CrashReport, CrashReportPersisted,
    CrashReportsDiscovered, PendingCrashReports, PurgeCrashReportsRequest, RecordBreadcrumbRequest,
    ScanCrashReportsRequest, WriteCrashReportRequest,
};
use vmux_os::notify::{
    ActiveNotification, DismissNotificationRequest, NotificationBackend, NotificationDelivered,
    NotificationDismissed, NotificationDryRunLog, NotificationId, NotificationUrgency,
    NotifyPlugin, ShowNotificationRequest,
};
use vmux_os::power::{
    MockPowerBackend, PowerPlugin, PowerSource, PowerState, PowerStateUpdated,
    RefreshPowerStateRequest, SleepAssertionGuard, SleepBlockKind, SleepBlocker, SystemDidWake,
    SystemWillSleep,
};
use vmux_os::shell::{
    DeepLinkIngress, OpenExternalUrlRequest, ShellBackend, ShellDryRunLog, ShellOperationCompleted,
    ShellOperationId, ShellOutcome, ShellPlugin,
};
use vmux_os::update::{
    CheckUpdateRequest, UpdateArtifact, UpdateArtifactVerified, UpdateAvailable, UpdateChannel,
    UpdateConfig, UpdateManifest, UpdateManifestReceived, UpdatePhase, UpdatePlugin, UpdateState,
    UpdateTarget, VerifyStagedArtifactRequest,
};
use vmux_window::dialog::{
    DialogBackend, DialogId, DialogPlugin, DialogTestBackend, FileDialogCompleted,
    FileDialogOutcome, OpenFileDialogRequest,
};
use vmux_window::display::{
    DisplayBackend, DisplayBounds, DisplayId, DisplayName, DisplayPlugin, DisplayRefreshRate,
    DisplayScaleFactor, DisplaySnapshot, DisplayWorkArea, RefreshDisplaysRequest,
};
use vmux_window::hotkey::{
    HotkeyBackend, HotkeyChord, HotkeyId, HotkeyPlugin, HotkeyTriggered, InjectHotkeyPress,
    RegisterHotkeyRequest,
};
use vmux_window::tray::{
    CreateTrayRequest, InjectTrayIconClick, InjectTrayMenuClick, RemoveTrayRequest, TrayBackend,
    TrayIcon, TrayIconClicked, TrayId, TrayMenuItemClicked, TrayMenuItemId, TrayMenuItemKind,
    TrayPlugin, TrayRecordedAction, TrayRecordedActions, UpdateTrayRequest,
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
        .insert_resource(MockPowerBackend {
            snapshot: PowerState {
                source: PowerSource::Ac,
                battery_percent: Some(92),
                charging: true,
                low_power_mode: false,
            },
            ..Default::default()
        })
        .insert_resource(AutostartBackend {
            kind: AutostartBackendKind::Memory,
            ..Default::default()
        })
        .insert_resource(NotificationBackend::DryRun)
        .insert_resource(TrayBackend::Headless)
        .add_plugins((
            vmux_test::TestCorePlugins,
            vmux_job::JobsPlugin,
            FlagPlugin,
            DesktopSdkHostPlugin,
        ));
    app
}

#[test]
fn desktop_sdk_host_installs_all_wave_a_plugins_and_processes_round_trips() {
    let mut app = build_dogfood_app();
    let temp = vmux_test::TestTempDir::new("vmux-desktop-dogfood").expect("tempdir");
    let state_path = temp.path().join("window-state.json");
    app.world_mut()
        .query::<&mut WindowStateStore>()
        .single_mut(app.world_mut())
        .expect("single WindowStateStore")
        .path = state_path.clone();

    app.update();

    assert!(app.is_plugin_added::<DialogPlugin>());
    assert!(app.is_plugin_added::<DisplayPlugin>());
    assert!(app.is_plugin_added::<HotkeyPlugin>());
    assert!(app.is_plugin_added::<ShellPlugin>());
    assert!(app.is_plugin_added::<FlagPlugin>());
    assert!(app.is_plugin_added::<InspectOverlayPlugin>());
    assert!(app.is_plugin_added::<WindowStatePlugin>());
    assert!(app.is_plugin_added::<WindowFileDropPlugin>());

    let flag_context = app
        .world_mut()
        .query::<&FlagContext>()
        .single(app.world())
        .unwrap()
        .clone();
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
        .query::<&mut WindowStateStore>()
        .single_mut(app.world_mut())
        .expect("single WindowStateStore")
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
        app.world_mut()
            .query::<&WindowStateStore>()
            .single(app.world())
            .expect("single WindowStateStore")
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
    assert!(
        !app.world_mut()
            .query::<&InspectOverlayState>()
            .single(app.world())
            .unwrap()
            .open
    );

    app.world_mut().write_message(InjectHotkeyPress { chord });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<HotkeyTriggered>>()
            .iter_current_update_messages()
            .any(|event| event.id.0 == INSPECT_OVERLAY_HOTKEY_ID)
    );
    assert!(
        app.world_mut()
            .query::<&InspectOverlayState>()
            .single(app.world())
            .unwrap()
            .open
    );
    assert!(
        app.world_mut()
            .query::<&InspectSnapshot>()
            .single(app.world())
            .unwrap()
            .revision
            >= 1
    );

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
    assert_eq!(
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<ShellDryRunLog>())
            .expect("shell dry-run log")
            .entries
            .len(),
        1
    );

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

const TEST_MINISIGN_PUBLIC_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const TEST_MINISIGN_SIGNATURE: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";
const TEST_SHA256_HEX: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

#[test]
fn desktop_sdk_host_installs_all_wave_b_plugins_and_processes_round_trips() {
    let mut app = build_dogfood_app();
    let temp = vmux_test::TestTempDir::new("vmux-desktop-dogfood").expect("tempdir");
    let crash_dir = temp.path().join("crash-reports");

    app.update();

    assert!(app.is_plugin_added::<PowerPlugin>());
    assert!(app.is_plugin_added::<AclPlugin>());
    assert!(app.is_plugin_added::<CrashPlugin>());
    assert!(app.is_plugin_added::<AutostartPlugin>());
    assert!(app.is_plugin_added::<UpdatePlugin>());
    assert!(app.is_plugin_added::<NotifyPlugin>());
    assert!(app.is_plugin_added::<TrayPlugin>());

    assert_eq!(
        app.world().resource::<PowerState>(),
        &PowerState {
            source: PowerSource::Ac,
            battery_percent: Some(92),
            charging: true,
            low_power_mode: false,
        }
    );
    app.world_mut().resource_mut::<MockPowerBackend>().snapshot = PowerState {
        source: PowerSource::Battery,
        battery_percent: Some(48),
        charging: false,
        low_power_mode: true,
    };
    app.world_mut()
        .resource_mut::<MockPowerBackend>()
        .pending_will_sleep = 1;
    app.world_mut()
        .resource_mut::<MockPowerBackend>()
        .pending_did_wake = 1;
    app.world_mut().write_message(RefreshPowerStateRequest);
    let blocker = app
        .world_mut()
        .spawn(SleepBlocker {
            reason: "agent build".to_string(),
            kind: SleepBlockKind::PreventAppSuspension,
        })
        .id();
    app.update();
    assert_eq!(
        app.world().resource::<PowerState>().source,
        PowerSource::Battery
    );
    assert!(
        app.world()
            .resource::<Messages<PowerStateUpdated>>()
            .iter_current_update_messages()
            .any(|event| event.current.low_power_mode)
    );
    assert_eq!(
        app.world()
            .resource::<Messages<SystemWillSleep>>()
            .iter_current_update_messages()
            .count(),
        1
    );
    assert_eq!(
        app.world()
            .resource::<Messages<SystemDidWake>>()
            .iter_current_update_messages()
            .count(),
        1
    );
    assert!(app.world().get::<SleepAssertionGuard>(blocker).is_some());
    assert_eq!(app.world().resource::<MockPowerBackend>().acquired.len(), 1);
    app.world_mut().entity_mut(blocker).despawn();
    app.update();
    assert_eq!(
        app.world()
            .resource::<MockPowerBackend>()
            .released
            .as_slice(),
        &[1]
    );

    let grant_id = CapabilityId::from("desktop.wave_b.main");
    app.world_mut().write_message(RegisterCapabilityRequest {
        grant: CapabilityGrant {
            id: grant_id.clone(),
            windows: vec![WindowPattern::Exact("main".to_string())],
            origins: vec![OriginPattern::Exact("app://desktop".to_string())],
            ipc: IpcScope {
                allow_events: vec!["workspace.open".to_string()],
                deny_events: Vec::new(),
            },
            fs: FsScope {
                allow_roots: vec![PathBuf::from("/workspace")],
                deny_roots: Vec::new(),
                read: true,
                write: false,
            },
            ..Default::default()
        },
    });
    app.update();
    let subject = SubjectContext {
        window: "main".to_string(),
        origin: "app://desktop".to_string(),
    };
    app.world_mut().write_message(CheckIpcAccess {
        correlation_id: 101,
        subject: subject.clone(),
        event_id: "workspace.open".to_string(),
    });
    app.world_mut().write_message(CheckFsReadAccess {
        correlation_id: 102,
        subject: subject.clone(),
        path: PathBuf::from("/etc/passwd"),
    });
    app.update();
    let acl_events: Vec<AclEvaluated> = app
        .world()
        .resource::<Messages<AclEvaluated>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert!(acl_events.iter().any(|event| {
        event.correlation_id == 101
            && event.decision
                == AclDecision::Allowed {
                    matched_grant: grant_id.clone(),
                }
    }));
    assert!(acl_events.iter().any(|event| {
        event.correlation_id == 102
            && event.decision
                == AclDecision::Denied {
                    reason: DenialReason::NoMatchingGrant,
                }
    }));
    app.world_mut()
        .write_message(RevokeCapabilityRequest { id: grant_id });
    app.update();
    app.world_mut().write_message(CheckIpcAccess {
        correlation_id: 103,
        subject,
        event_id: "workspace.open".to_string(),
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<AclEvaluated>>()
            .iter_current_update_messages()
            .any(|event| {
                event.correlation_id == 103
                    && event.decision
                        == AclDecision::Denied {
                            reason: DenialReason::NoMatchingGrant,
                        }
            })
    );

    {
        let world = app.world_mut();
        let mut crash = world.query::<&mut CrashConfig>().single_mut(world).unwrap();
        assert_eq!(crash.app_version, env!("CARGO_PKG_VERSION"));
        assert!(!crash.app_name.is_empty());
        crash.report_dir = crash_dir.clone();
        crash.consent = CrashConsent::LocalOnly;
    }
    app.world_mut().write_message(RecordBreadcrumbRequest {
        category: "desktop".to_string(),
        message: "opened workspace".to_string(),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&BreadcrumbRing>()
            .single(app.world())
            .unwrap()
            .entries
            .len(),
        1
    );
    app.world_mut().write_message(WriteCrashReportRequest {
        report: CrashReport {
            report_id: String::new(),
            app_name: String::new(),
            app_version: String::new(),
            os: String::new(),
            arch: String::new(),
            message: "simulated dogfood fault".to_string(),
            location: Some("sdk_host_dogfood.rs:1:1".to_string()),
            backtrace: None,
            breadcrumbs: Vec::new(),
            timestamp_unix_secs: 0,
        },
    });
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "CrashReportPersisted",
        |app| {
            app.world()
                .resource::<Messages<CrashReportPersisted>>()
                .iter_current_update_messages()
                .any(|event| event.path.is_file())
        },
    );
    app.world_mut().write_message(ScanCrashReportsRequest);
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "CrashReportsDiscovered",
        |app| {
            app.world()
                .resource::<Messages<CrashReportsDiscovered>>()
                .iter_current_update_messages()
                .any(|event| event.count == 1)
        },
    );
    assert_eq!(
        app.world_mut()
            .query::<&PendingCrashReports>()
            .single(app.world())
            .unwrap()
            .reports
            .len(),
        1
    );
    app.world_mut().write_message(PurgeCrashReportsRequest);
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "PendingCrashReports purged",
        |app| {
            app.world_mut()
                .query::<&PendingCrashReports>()
                .single(app.world())
                .unwrap()
                .reports
                .is_empty()
        },
    );

    {
        let mut autostart = app
            .world_mut()
            .query::<&mut AutostartConfig>()
            .single_mut(app.world_mut())
            .expect("single AutostartConfig");
        assert_eq!(autostart.app_id, DESKTOP_APP_ID);
        assert!(!autostart.display_name.is_empty());
        autostart.executable = PathBuf::from("/Applications/Vmux.app/Contents/MacOS/vmux_desktop");
    }
    app.world_mut().write_message(EnableAutostartRequest);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&AutostartStatus>()
            .single(app.world())
            .expect("single AutostartStatus")
            .state,
        AutostartState::Enabled
    );
    assert!(
        app.world()
            .resource::<Messages<AutostartChanged>>()
            .iter_current_update_messages()
            .any(|event| event.state == AutostartState::Enabled && event.error.is_none())
    );
    app.world_mut().write_message(QueryAutostartRequest);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&AutostartStatus>()
            .single(app.world())
            .expect("single AutostartStatus")
            .state,
        AutostartState::Enabled
    );
    app.world_mut().write_message(DisableAutostartRequest);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&AutostartStatus>()
            .single(app.world())
            .expect("single AutostartStatus")
            .state,
        AutostartState::Disabled
    );

    {
        let mut update = app
            .world_mut()
            .query::<&mut UpdateConfig>()
            .single_mut(app.world_mut())
            .expect("single UpdateConfig");
        assert_eq!(update.current_version, env!("CARGO_PKG_VERSION"));
        update.current_version = "0.0.35".to_string();
        update.channel = UpdateChannel::Stable;
        update.target = UpdateTarget {
            os: "macos".to_string(),
            arch: "aarch64".to_string(),
        };
        update.public_key = TEST_MINISIGN_PUBLIC_KEY.to_string();
        update.endpoint_url = "https://updates.vmux.ai/manifest.json".to_string();
    }
    app.world_mut().write_message(CheckUpdateRequest);
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&UpdateState>()
            .single(app.world())
            .expect("single UpdateState")
            .phase,
        UpdatePhase::Checking
    );
    let mut artifacts = BTreeMap::new();
    artifacts.insert(
        "macos-aarch64".to_string(),
        UpdateArtifact {
            url: "https://cdn.vmux.ai/vmux-0.1.0-macos-aarch64.dmg".to_string(),
            sha256: TEST_SHA256_HEX.to_string(),
            signature: TEST_MINISIGN_SIGNATURE.to_string(),
            size_bytes: 4,
        },
    );
    app.world_mut().write_message(UpdateManifestReceived {
        manifest: UpdateManifest {
            version: "0.1.0".to_string(),
            channel: UpdateChannel::Stable,
            notes: "Wave B update verification".to_string(),
            published_at: "2026-12-23T00:00:00Z".to_string(),
            artifacts,
        },
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&UpdateState>()
            .single(app.world())
            .expect("single UpdateState")
            .phase,
        UpdatePhase::Available
    );
    assert!(
        app.world()
            .resource::<Messages<UpdateAvailable>>()
            .iter_current_update_messages()
            .any(|event| event.update.version == "0.1.0")
    );
    app.world_mut().write_message(VerifyStagedArtifactRequest {
        payload: b"test".to_vec(),
        expected_sha256: TEST_SHA256_HEX.to_string(),
        signature: TEST_MINISIGN_SIGNATURE.to_string(),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&UpdateState>()
            .single(app.world())
            .expect("single UpdateState")
            .phase,
        UpdatePhase::Verified
    );
    assert!(
        app.world()
            .resource::<Messages<UpdateArtifactVerified>>()
            .iter_current_update_messages()
            .any(|event| event.version == "0.1.0" && event.sha256 == TEST_SHA256_HEX)
    );

    let notification_id = NotificationId(42);
    app.world_mut().write_message(ShowNotificationRequest {
        id: notification_id,
        title: "Agent finished".to_string(),
        body: "Wave B validation complete".to_string(),
        subtitle: Some("Vmux".to_string()),
        urgency: NotificationUrgency::Normal,
        silent: true,
    });
    pump_until(
        &mut app,
        Duration::from_secs(5),
        "NotificationDelivered",
        |app| {
            app.world()
                .resource::<Messages<NotificationDelivered>>()
                .iter_current_update_messages()
                .any(|event| event.id == notification_id)
        },
    );
    assert_eq!(
        app.world()
            .iter_entities()
            .find_map(|entity| entity.get::<NotificationDryRunLog>())
            .expect("notification dry-run log")
            .dispatched
            .len(),
        1
    );
    assert_eq!(
        app.world_mut()
            .query::<&ActiveNotification>()
            .iter(app.world())
            .count(),
        1
    );
    app.world_mut().write_message(DismissNotificationRequest {
        id: notification_id,
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<NotificationDismissed>>()
            .iter_current_update_messages()
            .any(|event| event.id == notification_id)
    );
    assert_eq!(
        app.world_mut()
            .query::<&ActiveNotification>()
            .iter(app.world())
            .count(),
        0
    );

    let tray_id = TrayId("desktop.main".to_string());
    let menu_item_id = TrayMenuItemId("open-workspace".to_string());
    app.world_mut().write_message(CreateTrayRequest {
        id: tray_id.clone(),
        tooltip: "Vmux".to_string(),
        title: Some("Vmux".to_string()),
        icon_name: Some("vmux-status".to_string()),
        menu: vec![TrayMenuItemKind::Action {
            id: menu_item_id.clone(),
            label: "Open Workspace".to_string(),
            enabled: true,
        }],
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&TrayIcon>()
            .iter(app.world())
            .count(),
        1
    );
    app.world_mut().write_message(UpdateTrayRequest {
        id: tray_id.clone(),
        tooltip: Some("Vmux Ready".to_string()),
        title: None,
        visible: Some(true),
        menu: None,
    });
    app.world_mut().write_message(InjectTrayIconClick {
        id: tray_id.clone(),
    });
    app.world_mut().write_message(InjectTrayMenuClick {
        tray_id: tray_id.clone(),
        item_id: menu_item_id.clone(),
    });
    app.update();
    assert!(
        app.world()
            .resource::<Messages<TrayIconClicked>>()
            .iter_current_update_messages()
            .any(|event| event.id == tray_id)
    );
    assert!(
        app.world()
            .resource::<Messages<TrayMenuItemClicked>>()
            .iter_current_update_messages()
            .any(|event| event.tray_id == tray_id && event.item_id == menu_item_id)
    );
    app.world_mut().write_message(RemoveTrayRequest {
        id: tray_id.clone(),
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&TrayIcon>()
            .iter(app.world())
            .count(),
        0
    );
    let recorded_tray = &app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<TrayRecordedActions>())
        .expect("tray recorded actions")
        .actions;
    assert!(
        recorded_tray.iter().any(
            |action| matches!(action, TrayRecordedAction::Create { id, .. } if id == &tray_id)
        )
    );
    assert!(
        recorded_tray.iter().any(
            |action| matches!(action, TrayRecordedAction::Update { id, .. } if id == &tray_id)
        )
    );
    assert!(
        recorded_tray
            .iter()
            .any(|action| matches!(action, TrayRecordedAction::Remove { id } if id == &tray_id))
    );
}
