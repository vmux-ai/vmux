#![cfg(feature = "host")]

use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use dioxus::core::VirtualDom;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentRequestId, ClientMessage};
use vmux_api::{BinEvent, UiEventPermissions, UiState as UiStateContract, UiStateFrame};
use vmux_ecs::page::PageReady;
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{
    JsonArguments, PageMetadata, UiEmitEvent, UiEvent, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcReady,
};
use vmux_flag::{
    FlagChanged, FlagDefinition, FlagEnvOverrides, FlagKey, FlagKind, FlagLocalOverrides,
    FlagPlugin, FlagSource, FlagState, FlagValue, Flags, RegisterFlagRequest,
};
use vmux_setting::event::{
    ClearFlagOverrideUiEvent, SetFlagOverrideUiEvent, SettingsFlagsFilterUiEvent,
};
use vmux_setting::state::{FlagRowSnapshot, FlagRowSource, FlagRowValue, SettingsFlagsUiState};
use vmux_setting::{SettingToolPlugin, Settings, SettingsFlagsPlugin, SettingsPlugin};
use vmux_tool::{ToolInvocation, ToolQuery, ToolQueryRequest, ToolRegistryPlugin};
use vmux_ui::hooks::EventListenerError;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

#[derive(Resource, Default)]
struct EmittedFlagsUi(Vec<SettingsFlagsUiState>);

fn record_flags_ui_state(trigger: On<UiEmitEvent>, mut emitted: ResMut<EmittedFlagsUi>) {
    if trigger.event().id != SettingsFlagsUiState::id() {
        return;
    }
    let frame = rkyv::from_bytes::<
        UiStateFrame<SettingsFlagsUiState, <SettingsFlagsUiState as UiStateContract>::Update>,
        rkyv::rancor::Error,
    >(trigger.event().payload.bytes())
    .unwrap();
    let state = match frame {
        UiStateFrame::Snapshot(state) => state,
        UiStateFrame::Updates(updates) => {
            SettingsFlagsUiState::from_updates(emitted.0.last().cloned(), updates)
        }
    };
    emitted.0.push(state);
    trigger.event().receipt.mark_delivered();
}

#[derive(Default)]
struct TestPageHost {
    listeners: RefCell<Vec<(String, BytesListener)>>,
}

impl PageHost for TestPageHost {
    fn send(&self, _id: &str, _bytes: &[u8]) -> Result<(), EventListenerError> {
        Ok(())
    }

    fn listen(&self, id: &str, listener: BytesListener) -> Result<(), EventListenerError> {
        self.listeners.borrow_mut().push((id.to_string(), listener));
        Ok(())
    }
}

impl TestPageHost {
    fn publish_flags(&self, state: SettingsFlagsUiState) {
        let frame = UiStateFrame::<SettingsFlagsUiState, SettingsFlagsUiState>::Snapshot(state);
        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&frame).unwrap();
        let mut delivered = false;
        for (source, listener) in self.listeners.borrow_mut().iter_mut() {
            if source == SettingsFlagsUiState::id() {
                listener(&bytes);
                delivered = true;
            }
        }
        assert!(
            delivered,
            "settings page must subscribe to SettingsFlagsUiState"
        );
    }

    fn settle(dom: &mut VirtualDom) {
        for _ in 0..8 {
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
    }

    fn render_html(state: SettingsFlagsUiState) -> String {
        let host = Rc::new(Self::default());
        let mut dom = VirtualDom::new(vmux_setting::ui::Page);
        dom.provide_root_context(HostBinding(host.clone()));
        dom.rebuild_to_vec();
        Self::settle(&mut dom);
        host.publish_flags(state);
        Self::settle(&mut dom);
        dioxus_ssr::render(&dom)
    }
}

fn spawn_ready_settings_page(app: &mut App) -> Entity {
    app.world_mut().spawn(UiEventPermissions {
        url: "vmux://settings/",
        owns_subtree: false,
        permissions: &[SettingsFlagsUiState::PERMISSION],
    });
    app.world_mut()
        .spawn((
            Settings,
            PageReady,
            PageMetadata {
                url: "vmux://settings/".to_string(),
                ..Default::default()
            },
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            UiIpcReady,
        ))
        .id()
}

fn register_flag(
    app: &mut App,
    key: &str,
    default: FlagValue,
    owner: &str,
    description: &str,
    requires: Vec<String>,
) {
    app.world_mut().write_message(RegisterFlagRequest {
        definition: FlagDefinition {
            key: FlagKey::from(key),
            kind: FlagKind::Release,
            default,
            owner: owner.to_string(),
            description: description.to_string(),
            requires,
        },
    });
}

fn invoke_mcp_tool(
    app: &mut App,
    tool_name: &str,
    args: Value,
    id_byte: u8,
) -> Result<Value, Value> {
    let invocation = app
        .world_mut()
        .spawn((
            ToolInvocation,
            Name::new(tool_name.to_string()),
            JsonArguments(args),
        ))
        .id();
    app.update();
    let agent_request = app
        .world()
        .get::<ToolQuery>(invocation)
        .expect("ToolQuery inserted by FlagToolPlugin")
        .0
        .clone()
        .expect("valid AgentRequest");
    let request_id = AgentRequestId([id_byte; 16]);
    app.world_mut().write_message(ToolQueryRequest {
        request_id,
        query: agent_request,
    });
    app.update();
    let mut reader = app.world_mut().resource_mut::<Messages<ServiceRequest>>();
    let reply = reader
        .drain()
        .find_map(|ServiceRequest(msg)| match msg {
            ClientMessage::AgentQueryResult(result) if result.request_id == request_id => {
                Some(result)
            }
            _ => None,
        })
        .expect("AgentQueryResult emitted");
    let parsed: Value = serde_json::from_str(&reply.content).expect("JSON payload");
    if reply.is_error {
        Err(parsed)
    } else {
        Ok(parsed)
    }
}

#[test]
fn settings_flags_panel_toggles_and_resets_live() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        FlagPlugin,
        SettingsFlagsPlugin,
    ))
    .init_resource::<EmittedFlagsUi>()
    .add_observer(record_flags_ui_state);

    let page = spawn_ready_settings_page(&mut app);
    register_flag(
        &mut app,
        "labs.alpha",
        FlagValue::Bool(false),
        "runtime",
        "Enable experimental alpha pipeline",
        Vec::new(),
    );
    register_flag(
        &mut app,
        "labs.batch_size",
        FlagValue::Int(16),
        "runtime",
        "Batch size for background jobs",
        Vec::new(),
    );
    register_flag(
        &mut app,
        "labs.channel",
        FlagValue::String("stable".to_string()),
        "release",
        "Experimental channel tag",
        Vec::new(),
    );
    app.update();

    let initial = app
        .world()
        .resource::<EmittedFlagsUi>()
        .0
        .last()
        .unwrap()
        .clone();
    assert_eq!(initial.total_count, 3);
    assert_eq!(initial.rows.len(), 3);
    assert_eq!(initial.rows[0].key, "labs.alpha");
    assert_eq!(initial.rows[0].value, FlagRowValue::Bool(false));
    assert_eq!(initial.rows[0].source, FlagRowSource::Default);
    assert!(!initial.rows[0].locked_by_env);

    let initial_html = TestPageHost::render_html(initial);
    assert!(initial_html.contains("labs.alpha"));
    assert!(initial_html.contains("Enable experimental alpha pipeline"));
    assert!(
        initial_html.contains("Owner: \u{2068}runtime\u{2069}") || initial_html.contains("runtime")
    );
    assert!(initial_html.contains("Default"));
    assert!(!initial_html.contains(">Reset<"));

    app.world_mut().trigger(UiEvent {
        page,
        payload: SetFlagOverrideUiEvent {
            key: "labs.alpha".to_string(),
            value: FlagRowValue::Bool(true),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: SetFlagOverrideUiEvent {
            key: "labs.batch_size".to_string(),
            value: FlagRowValue::Int(64),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: SetFlagOverrideUiEvent {
            key: "labs.channel".to_string(),
            value: FlagRowValue::String("canary".to_string()),
        },
    });
    app.update();

    let changes: Vec<FlagChanged> = app
        .world_mut()
        .resource_mut::<Messages<FlagChanged>>()
        .drain()
        .collect();
    assert_eq!(changes.len(), 3);
    assert!(changes.iter().any(|change| {
        change.key.0 == "labs.alpha"
            && change.previous == FlagValue::Bool(false)
            && change.current == FlagValue::Bool(true)
            && change.source == FlagSource::Local
    }));

    let overridden = app
        .world()
        .resource::<EmittedFlagsUi>()
        .0
        .last()
        .unwrap()
        .clone();
    let alpha = overridden
        .rows
        .iter()
        .find(|r| r.key == "labs.alpha")
        .unwrap();
    assert_eq!(alpha.value, FlagRowValue::Bool(true));
    assert_eq!(alpha.source, FlagRowSource::Local);
    let batch = overridden
        .rows
        .iter()
        .find(|r| r.key == "labs.batch_size")
        .unwrap();
    assert_eq!(batch.value, FlagRowValue::Int(64));
    assert_eq!(batch.source, FlagRowSource::Local);
    let channel = overridden
        .rows
        .iter()
        .find(|r| r.key == "labs.channel")
        .unwrap();
    assert_eq!(channel.value, FlagRowValue::String("canary".to_string()));
    assert_eq!(channel.source, FlagRowSource::Local);

    let overridden_html = TestPageHost::render_html(overridden);
    assert!(overridden_html.contains("Local"));
    assert!(overridden_html.contains("Reset"));
    assert!(overridden_html.contains("value=\"64\""));
    assert!(overridden_html.contains("value=\"canary\""));

    app.world_mut().trigger(UiEvent {
        page,
        payload: SettingsFlagsFilterUiEvent {
            query: "channel".to_string(),
        },
    });
    app.update();
    let filtered = app
        .world()
        .resource::<EmittedFlagsUi>()
        .0
        .last()
        .unwrap()
        .clone();
    assert_eq!(filtered.total_count, 3);
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.rows[0].key, "labs.channel");

    app.world_mut().trigger(UiEvent {
        page,
        payload: SettingsFlagsFilterUiEvent {
            query: String::new(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: ClearFlagOverrideUiEvent {
            key: "labs.alpha".to_string(),
        },
    });
    app.update();

    let reset_state = app
        .world()
        .resource::<EmittedFlagsUi>()
        .0
        .last()
        .unwrap()
        .clone();
    let alpha_after = reset_state
        .rows
        .iter()
        .find(|r| r.key == "labs.alpha")
        .unwrap();
    assert_eq!(alpha_after.value, FlagRowValue::Bool(false));
    assert_eq!(alpha_after.source, FlagRowSource::Default);
    assert!(
        !app.world()
            .resource::<FlagLocalOverrides>()
            .0
            .contains_key("labs.alpha")
    );
}

#[test]
fn env_override_locks_ui_and_beats_local_override() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        FlagPlugin,
        SettingsFlagsPlugin,
    ))
    .init_resource::<EmittedFlagsUi>()
    .add_observer(record_flags_ui_state);

    let page = spawn_ready_settings_page(&mut app);
    app.world_mut()
        .resource_mut::<FlagEnvOverrides>()
        .0
        .insert("labs.env_locked".to_string(), FlagValue::Bool(true));
    register_flag(
        &mut app,
        "labs.env_locked",
        FlagValue::Bool(false),
        "security",
        "Controlled by VMUX_FLAG",
        Vec::new(),
    );
    app.update();

    let snapshot = app
        .world()
        .resource::<EmittedFlagsUi>()
        .0
        .last()
        .unwrap()
        .clone();
    assert_eq!(snapshot.rows.len(), 1);
    let row = &snapshot.rows[0];
    assert_eq!(row.key, "labs.env_locked");
    assert_eq!(row.value, FlagRowValue::Bool(true));
    assert_eq!(row.source, FlagRowSource::Env);
    assert!(row.locked_by_env);

    let html = TestPageHost::render_html(snapshot);
    assert!(html.contains("data-flag-locked=\"true\""), "{html}");
    assert!(html.contains("data-disabled=true"), "{html}");
    assert!(html.contains("disabled=true"), "{html}");
    assert!(
        html.contains("Locked by VMUX_FLAG environment variable"),
        "{html}"
    );
    assert!(!html.contains(">Reset<"), "{html}");

    app.world_mut().trigger(UiEvent {
        page,
        payload: SetFlagOverrideUiEvent {
            key: "labs.env_locked".to_string(),
            value: FlagRowValue::Bool(false),
        },
    });
    app.world_mut().trigger(UiEvent {
        page,
        payload: ClearFlagOverrideUiEvent {
            key: "labs.env_locked".to_string(),
        },
    });
    app.update();

    assert!(
        !app.world()
            .resource::<FlagLocalOverrides>()
            .0
            .contains_key("labs.env_locked")
    );

    app.world_mut()
        .resource_mut::<FlagLocalOverrides>()
        .0
        .insert("labs.env_locked".to_string(), FlagValue::Bool(false));
    app.update();

    let mut state_query = app.world_mut().query::<(&FlagDefinition, &FlagState)>();
    let (_, evaluated) = state_query
        .iter(app.world())
        .find(|(def, _)| def.key.0 == "labs.env_locked")
        .unwrap();
    assert_eq!(evaluated.value, FlagValue::Bool(true));
    assert_eq!(evaluated.source, FlagSource::Env);
    assert!(evaluated.enabled);
}

#[test]
fn mcp_flags_tools_list_and_override_reactively() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        FlagPlugin,
        ToolRegistryPlugin,
        SettingToolPlugin,
        SettingsFlagsPlugin,
    ))
    .init_resource::<EmittedFlagsUi>()
    .add_observer(record_flags_ui_state);

    let _page = spawn_ready_settings_page(&mut app);
    app.world_mut()
        .resource_mut::<FlagEnvOverrides>()
        .0
        .insert("labs.locked".to_string(), FlagValue::Bool(true));
    register_flag(
        &mut app,
        "labs.parent",
        FlagValue::Bool(true),
        "core",
        "Parent prerequisite",
        Vec::new(),
    );
    register_flag(
        &mut app,
        "labs.child",
        FlagValue::Bool(false),
        "core",
        "Child feature gated by parent",
        vec!["labs.parent".to_string()],
    );
    register_flag(
        &mut app,
        "labs.locked",
        FlagValue::Bool(false),
        "security",
        "Env locked flag",
        Vec::new(),
    );
    app.update();

    let listed = invoke_mcp_tool(&mut app, "flags_list", json!({}), 1).expect("flags_list ok");
    let rows: Vec<FlagRowSnapshot> =
        serde_json::from_value(listed["flags"].clone()).expect("deserialize rows");
    assert_eq!(rows.len(), 3);
    let child = rows.iter().find(|r| r.key == "labs.child").unwrap();
    assert_eq!(child.value, FlagRowValue::Bool(false));
    assert_eq!(child.default, FlagRowValue::Bool(false));
    assert_eq!(child.source, FlagRowSource::Default);
    assert_eq!(child.owner, "core");
    assert_eq!(child.requires, vec!["labs.parent".to_string()]);
    assert!(!child.locked_by_env);
    let locked = rows.iter().find(|r| r.key == "labs.locked").unwrap();
    assert_eq!(locked.value, FlagRowValue::Bool(true));
    assert_eq!(locked.source, FlagRowSource::Env);
    assert!(locked.locked_by_env);

    let set_ok = invoke_mcp_tool(
        &mut app,
        "flags_set",
        json!({ "key": "labs.child", "value": true }),
        2,
    )
    .expect("flags_set ok");
    let updated: FlagRowSnapshot = serde_json::from_value(set_ok).unwrap();
    assert_eq!(updated.key, "labs.child");
    assert_eq!(updated.value, FlagRowValue::Bool(true));
    assert_eq!(updated.source, FlagRowSource::Local);

    let mut flag_enabled = false;
    app.world_mut()
        .run_system_once(|flags: Flags| flags.enabled("labs.child"))
        .map(|enabled| flag_enabled = enabled)
        .unwrap();
    assert!(flag_enabled);

    let ui_after_set = app.world().resource::<EmittedFlagsUi>().0.last().unwrap();
    let ui_child = ui_after_set
        .rows
        .iter()
        .find(|r| r.key == "labs.child")
        .unwrap();
    assert_eq!(ui_child.value, FlagRowValue::Bool(true));
    assert_eq!(ui_child.source, FlagRowSource::Local);

    let unknown_err = invoke_mcp_tool(
        &mut app,
        "flags_set",
        json!({ "key": "labs.does_not_exist", "value": true }),
        3,
    )
    .expect_err("unknown key must fail");
    assert_eq!(unknown_err["code"], "unknown_flag");

    let type_err = invoke_mcp_tool(
        &mut app,
        "flags_set",
        json!({ "key": "labs.child", "value": "not-a-bool" }),
        4,
    )
    .expect_err("type mismatch must fail");
    assert_eq!(type_err["code"], "type_mismatch");

    let env_set_err = invoke_mcp_tool(
        &mut app,
        "flags_set",
        json!({ "key": "labs.locked", "value": false }),
        5,
    )
    .expect_err("env-locked set must fail");
    assert_eq!(env_set_err["code"], "env_locked");

    let env_reset_err =
        invoke_mcp_tool(&mut app, "flags_reset", json!({ "key": "labs.locked" }), 6)
            .expect_err("env-locked reset must fail");
    assert_eq!(env_reset_err["code"], "env_locked");

    let unknown_reset_err =
        invoke_mcp_tool(&mut app, "flags_reset", json!({ "key": "labs.missing" }), 7)
            .expect_err("unknown reset must fail");
    assert_eq!(unknown_reset_err["code"], "unknown_flag");

    let reset_ok = invoke_mcp_tool(&mut app, "flags_reset", json!({ "key": "labs.child" }), 8)
        .expect("flags_reset ok");
    let reset_row: FlagRowSnapshot = serde_json::from_value(reset_ok).unwrap();
    assert_eq!(reset_row.key, "labs.child");
    assert_eq!(reset_row.value, FlagRowValue::Bool(false));
    assert_eq!(reset_row.source, FlagRowSource::Default);

    let ui_after_reset = app.world().resource::<EmittedFlagsUi>().0.last().unwrap();
    let ui_child_reset = ui_after_reset
        .rows
        .iter()
        .find(|r| r.key == "labs.child")
        .unwrap();
    assert_eq!(ui_child_reset.value, FlagRowValue::Bool(false));
    assert_eq!(ui_child_reset.source, FlagRowSource::Default);
}

#[test]
fn settings_plugin_composes_cleanly_with_flag_plugin() {
    let mut app = App::new();
    app.add_message::<bevy_app::AppExit>()
        .add_message::<bevy_window::WindowThemeChanged>()
        .add_message::<vmux_ecs::PageOpenRequest>()
        .add_message::<vmux_ecs::watch::FileWatchEvent>()
        .add_message::<vmux_ecs::agent::AgentRequestReady>()
        .add_message::<vmux_ecs::agent::AgentCommandResponse>()
        .add_plugins((
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            FlagPlugin,
            SettingsPlugin,
        ));
    app.update();
    assert!(app.is_plugin_added::<SettingsFlagsPlugin>());
    assert!(app.is_plugin_added::<vmux_setting::FlagToolPlugin>());
}
