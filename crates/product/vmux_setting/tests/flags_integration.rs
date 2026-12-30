#![cfg(feature = "host")]

use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use dioxus::core::VirtualDom;
use rkyv::rancor::Error as RkyvError;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentRequestId, ClientMessage};
use vmux_api::{BinEvent, UiStateFrame};
use vmux_contract::agent::{AgentCommandResponse, AgentRequestReady};
use vmux_ecs::page::PageReady;
use vmux_ecs::watch::FileWatchEvent;
use vmux_ecs::{JsonArguments, UiEvent};
use vmux_flag::{
    EnvOverrides, FlagPlugin, Index, Key, Kind, LocalOverrides, RegisterFlagRequest, Source, Spec,
    State, Value as FlagValue, ValueChanged,
};
use vmux_setting::event::{
    ClearFlagOverrideUiEvent, SetFlagOverrideUiEvent, SettingsFlagsFilterUiEvent,
};
use vmux_setting::state::{FlagRowSnapshot, FlagRowSource, FlagRowValue, SettingsFlagsUiState};
use vmux_setting::ui::Page;
use vmux_setting::{SettingPlugin, SettingToolPlugin, Settings, SettingsFlagsPlugin};
use vmux_test::{Driver, PageHandle, TestCorePlugins};
use vmux_tool::{Invocation, QueryCall, QueryRequest, ToolRegistryPlugin};
use vmux_transport::ServiceRequest;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

#[derive(Default)]
struct TestPageHost {
    listeners: RefCell<Vec<(String, BytesListener)>>,
}

impl TestPageHost {
    fn binding(self: &Rc<Self>) -> HostBinding {
        let host = Rc::clone(self);
        HostBinding::new(PageHost {
            listen: Box::new(move |id, listener| {
                host.listeners.borrow_mut().push((id.to_string(), listener));
                Ok(())
            }),
            ..PageHost::default()
        })
    }
    fn publish_flags(&self, state: SettingsFlagsUiState) {
        let frame = UiStateFrame::<SettingsFlagsUiState, SettingsFlagsUiState>::Snapshot(state);
        let bytes = rkyv::to_bytes::<RkyvError>(&frame).unwrap();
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
            let mut context = Context::from_waker(Waker::noop());
            let _ = pin!(dom.wait_for_work()).poll(&mut context);
            dom.render_immediate_to_vec();
        }
    }

    fn render_html(state: SettingsFlagsUiState) -> String {
        let host = Rc::new(Self::default());
        let mut dom = VirtualDom::new(Page);
        dom.provide_root_context(host.binding());
        dom.rebuild_to_vec();
        Self::settle(&mut dom);
        host.publish_flags(state);
        Self::settle(&mut dom);
        dioxus_ssr::render(&dom)
    }
}

fn flags_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        TestCorePlugins,
        FlagPlugin,
        SettingsFlagsPlugin,
    ));
    let page = PageHandle::spawn(
        &mut app,
        "vmux://settings/",
        &[SettingsFlagsUiState::PERMISSION],
    )
    .0;
    app.world_mut()
        .entity_mut(page)
        .insert((Settings, PageReady));
    (app, page)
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
        definition: Spec {
            key: Key::from(key),
            kind: Kind::Release,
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
            Invocation,
            Name::new(tool_name.to_string()),
            JsonArguments(args),
        ))
        .id();
    app.update();
    let agent_request = app
        .world()
        .get::<QueryCall>(invocation)
        .expect("QueryCall inserted by FlagToolPlugin")
        .0
        .clone()
        .expect("valid AgentRequest");
    let request_id = AgentRequestId([id_byte; 16]);
    app.world_mut().write_message(QueryRequest {
        request_id,
        query: agent_request,
    });
    app.update();
    let reply = Driver(app)
        .drain_messages::<ServiceRequest>()
        .into_iter()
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
    let (mut app, page) = flags_app();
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

    let initial = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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

    let changes = Driver(&mut app).drain_messages::<ValueChanged>();
    assert_eq!(changes.len(), 3);
    assert!(changes.iter().any(|change| {
        change.key.0 == "labs.alpha"
            && change.previous == FlagValue::Bool(false)
            && change.current == FlagValue::Bool(true)
            && change.source == Source::Local
    }));

    let overridden = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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
    let filtered = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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

    let reset_state = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
    let alpha_after = reset_state
        .rows
        .iter()
        .find(|r| r.key == "labs.alpha")
        .unwrap();
    assert_eq!(alpha_after.value, FlagRowValue::Bool(false));
    assert_eq!(alpha_after.source, FlagRowSource::Default);
    assert!(
        !app.world_mut()
            .query::<&LocalOverrides>()
            .single(app.world())
            .unwrap()
            .0
            .contains_key("labs.alpha")
    );
}

#[test]
fn env_override_locks_ui_and_beats_local_override() {
    let (mut app, page) = flags_app();
    let world = app.world_mut();
    world
        .query::<&mut EnvOverrides>()
        .single_mut(world)
        .unwrap()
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

    let snapshot = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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
        !app.world_mut()
            .query::<&LocalOverrides>()
            .single(app.world())
            .unwrap()
            .0
            .contains_key("labs.env_locked")
    );

    let world = app.world_mut();
    world
        .query::<&mut LocalOverrides>()
        .single_mut(world)
        .unwrap()
        .0
        .insert("labs.env_locked".to_string(), FlagValue::Bool(false));
    app.update();

    let mut state_query = app.world_mut().query::<(&Spec, &State)>();
    let (_, evaluated) = state_query
        .iter(app.world())
        .find(|(def, _)| def.key.0 == "labs.env_locked")
        .unwrap();
    assert_eq!(evaluated.value, FlagValue::Bool(true));
    assert_eq!(evaluated.source, Source::Env);
    assert!(evaluated.enabled);
}

#[test]
fn mcp_flags_tools_list_and_override_reactively() {
    let (mut app, page) = flags_app();
    app.add_plugins((ToolRegistryPlugin, SettingToolPlugin));
    let world = app.world_mut();
    world
        .query::<&mut EnvOverrides>()
        .single_mut(world)
        .unwrap()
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
        .run_system_once(|index: Option<Res<Index>>, states: Query<&State>| {
            index
                .as_deref()
                .and_then(|index| index.0.get("labs.child").copied())
                .and_then(|entity| states.get(entity).ok())
                .is_some_and(|state| state.enabled)
        })
        .map(|enabled| flag_enabled = enabled)
        .unwrap();
    assert!(flag_enabled);

    let ui_after_set = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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

    let ui_after_reset = PageHandle(page)
        .last_state::<SettingsFlagsUiState>(&mut app)
        .unwrap();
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
        .add_message::<FileWatchEvent>()
        .add_message::<AgentRequestReady>()
        .add_message::<AgentCommandResponse>()
        .add_plugins((
            TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TestCorePlugins,
            vmux_manifest::RegistryPlugin,
            FlagPlugin,
            SettingPlugin,
        ));
    app.update();
    assert!(app.is_plugin_added::<SettingsFlagsPlugin>());
    assert!(app.is_plugin_added::<vmux_setting::FlagToolPlugin>());
}
