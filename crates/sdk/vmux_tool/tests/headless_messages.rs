use std::fmt::Debug;

use bevy_app::{App, Update};
use bevy_ecs::prelude::{
    IntoScheduleConfigs, Local, Message, MessageReader, MessageWriter, ResMut, Resource,
};
use rkyv::api::high::{HighDeserializer, HighSerializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor::Error as RkyvError;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use serde::{Serialize, de::DeserializeOwned};
use vmux_api::UiEvent;
use vmux_tool::state::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, LinkRequest,
    McpDraftUpdateRequest, McpRegisterRequest, OpenRequest, Provider, SelectionKey,
    ToolsConfirmExtensionRequest, ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest,
    ToolsSelectRequest, ToolsViewModeRequest, UninstallRequest, UnlinkRequest, UpdateRequest,
};

#[derive(Resource)]
struct Received<M>(Vec<M>);

fn emit_once<M: Message + Clone>(payload: M) -> impl FnMut(MessageWriter<M>, Local<bool>) {
    move |mut writer: MessageWriter<M>, mut sent: Local<bool>| {
        if !*sent {
            *sent = true;
            writer.write(payload.clone());
        }
    }
}

fn collect<M: Message + Clone>(mut reader: MessageReader<M>, mut received: ResMut<Received<M>>) {
    for message in reader.read() {
        received.0.push(message.clone());
    }
}

#[cfg(feature = "host")]
fn assert_headless_message_round_trip<M>(payload: M)
where
    M: Message + Clone + PartialEq + Debug,
{
    let mut app = App::new();
    app.add_plugins((vmux_job::JobsPlugin, vmux_tool::ToolRuntimePlugin))
        .insert_resource(Received::<M>(Vec::new()))
        .add_systems(Update, (emit_once(payload.clone()), collect::<M>).chain());
    app.update();
    assert_eq!(app.world().resource::<Received<M>>().0, vec![payload]);
}

#[cfg(not(feature = "host"))]
fn assert_headless_message_round_trip<M>(payload: M)
where
    M: Message + Clone + PartialEq + Debug,
{
    let mut app = App::new();
    app.add_message::<M>()
        .insert_resource(Received::<M>(Vec::new()))
        .add_systems(Update, (emit_once(payload.clone()), collect::<M>).chain());
    app.update();
    assert_eq!(app.world().resource::<Received<M>>().0, vec![payload]);
}

fn assert_wire_contract<M>(
    value: &M,
    expected_id: &str,
    expected_name: &str,
    expected_perm: &str,
    expected_version: u16,
) where
    M: UiEvent
        + PartialEq
        + Debug
        + Serialize
        + DeserializeOwned
        + rkyv::Archive
        + for<'a> rkyv::Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, RkyvError>>,
    M::Archived: rkyv::Deserialize<M, HighDeserializer<RkyvError>>
        + for<'a> CheckBytes<HighValidator<'a, RkyvError>>,
{
    assert_eq!(M::ID, expected_id);
    assert_eq!(M::id(), expected_id);
    assert_eq!(M::NAME, expected_name);
    assert_eq!(M::PERMISSION, expected_perm);
    assert_eq!(M::VERSION, expected_version);
    let bytes = rkyv::to_bytes::<RkyvError>(value).expect("serialize tool message with rkyv");
    let decoded =
        rkyv::from_bytes::<M, RkyvError>(&bytes).expect("deserialize tool message with rkyv");
    assert_eq!(&decoded, value);
    let json = serde_json::to_string(value).expect("serialize tool message with serde_json");
    let decoded_json =
        serde_json::from_str::<M>(&json).expect("deserialize tool message with serde_json");
    assert_eq!(&decoded_json, value);
}

#[test]
fn tool_requests_deliver_headlessly_via_message_writer_without_ui_runtime() {
    assert_headless_message_round_trip(ToolsRefreshRequest { refresh: true });
    assert_headless_message_round_trip(OpenRequest {
        path: "/tmp/Brewfile".into(),
    });
    assert_headless_message_round_trip(ToolsNavigateRequest {
        url: "tools/homebrew".into(),
    });
    assert_headless_message_round_trip(ToolsFilterRequest {
        query: "ripgrep".into(),
    });
    assert_headless_message_round_trip(ToolsViewModeRequest { grid: true });
    assert_headless_message_round_trip(ToolsSelectRequest {
        selection: Some(SelectionKey {
            provider: Provider::new("npm"),
            id: "typescript".into(),
        }),
    });
    assert_headless_message_round_trip(ToolsConfirmExtensionRequest {
        id: Some("ext-1".into()),
    });
    assert_headless_message_round_trip(InstallRequest {
        provider: Provider::new("npm"),
        id: "typescript".into(),
    });
    assert_headless_message_round_trip(UpdateRequest {
        provider: Provider::new("npm"),
        id: "typescript".into(),
    });
    assert_headless_message_round_trip(UninstallRequest {
        provider: Provider::new("npm"),
        id: "typescript".into(),
    });
    assert_headless_message_round_trip(ForgetRequest {
        provider: Provider::new("mcp"),
        id: "linear".into(),
    });
    assert_headless_message_round_trip(AdoptRequest {
        provider: Provider::new("dotfiles"),
        id: "zsh".into(),
        value: "/Users/test/.zshrc".into(),
    });
    assert_headless_message_round_trip(LinkRequest {
        provider: Provider::new("dotfiles"),
        id: "zsh".into(),
    });
    assert_headless_message_round_trip(UnlinkRequest {
        provider: Provider::new("dotfiles"),
        id: "zsh".into(),
    });
    assert_headless_message_round_trip(ApplyRequest {
        provider: Provider::new("homebrew-formula"),
    });
    assert_headless_message_round_trip(ImportRequest {
        provider: Provider::new("npm"),
        value: "/tmp/package.json".into(),
    });
    assert_headless_message_round_trip(McpDraftUpdateRequest {
        id: Some("linear".into()),
        transport: Some("http".into()),
        target: Some("https://mcp.linear.app/mcp".into()),
        args: Some(String::new()),
        bearer_token_env_var: Some("LINEAR_TOKEN".into()),
        oauth: Some(true),
    });
    assert_headless_message_round_trip(McpRegisterRequest {
        id: "linear".into(),
        transport: "http".into(),
        target: "https://mcp.linear.app/mcp".into(),
        args: String::new(),
        bearer_token_env_var: "LINEAR_TOKEN".into(),
        oauth: true,
    });
}

#[test]
fn tool_requests_preserve_ui_event_wire_ids_versions_permissions_and_codecs() {
    assert_wire_contract(
        &ToolsRefreshRequest { refresh: true },
        "tools_refresh@1",
        "tools_refresh",
        "ToolsRefreshRequest",
        1,
    );
    assert_wire_contract(
        &OpenRequest {
            path: "/tmp/Brewfile".into(),
        },
        "tool_open@1",
        "tool_open",
        "ToolOpenRequest",
        1,
    );
    assert_wire_contract(
        &ToolsNavigateRequest {
            url: "tools/npm".into(),
        },
        "tools_navigate@1",
        "tools_navigate",
        "ToolsNavigateRequest",
        1,
    );
    assert_wire_contract(
        &ToolsFilterRequest {
            query: "ripgrep".into(),
        },
        "tools_filter@1",
        "tools_filter",
        "ToolsFilterRequest",
        1,
    );
    assert_wire_contract(
        &ToolsViewModeRequest { grid: true },
        "tools_view_mode@1",
        "tools_view_mode",
        "ToolsViewModeRequest",
        1,
    );
    assert_wire_contract(
        &ToolsSelectRequest {
            selection: Some(SelectionKey {
                provider: Provider::new("npm"),
                id: "typescript".into(),
            }),
        },
        "tools_select@1",
        "tools_select",
        "ToolsSelectRequest",
        1,
    );
    assert_wire_contract(
        &ToolsConfirmExtensionRequest {
            id: Some("ext-1".into()),
        },
        "tools_confirm_extension@1",
        "tools_confirm_extension",
        "ToolsConfirmExtensionRequest",
        1,
    );
    assert_wire_contract(
        &InstallRequest {
            provider: Provider::new("npm"),
            id: "typescript".into(),
        },
        "tool_install@1",
        "tool_install",
        "ToolInstallRequest",
        1,
    );
    assert_wire_contract(
        &UpdateRequest {
            provider: Provider::new("npm"),
            id: "typescript".into(),
        },
        "tool_update@1",
        "tool_update",
        "ToolUpdateRequest",
        1,
    );
    assert_wire_contract(
        &UninstallRequest {
            provider: Provider::new("npm"),
            id: "typescript".into(),
        },
        "tool_uninstall@1",
        "tool_uninstall",
        "ToolUninstallRequest",
        1,
    );
    assert_wire_contract(
        &ForgetRequest {
            provider: Provider::new("mcp"),
            id: "linear".into(),
        },
        "tool_forget@1",
        "tool_forget",
        "ToolForgetRequest",
        1,
    );
    assert_wire_contract(
        &AdoptRequest {
            provider: Provider::new("dotfiles"),
            id: "zsh".into(),
            value: "/Users/test/.zshrc".into(),
        },
        "tool_adopt@1",
        "tool_adopt",
        "ToolAdoptRequest",
        1,
    );
    assert_wire_contract(
        &LinkRequest {
            provider: Provider::new("dotfiles"),
            id: "zsh".into(),
        },
        "tool_link@1",
        "tool_link",
        "ToolLinkRequest",
        1,
    );
    assert_wire_contract(
        &UnlinkRequest {
            provider: Provider::new("dotfiles"),
            id: "zsh".into(),
        },
        "tool_unlink@1",
        "tool_unlink",
        "ToolUnlinkRequest",
        1,
    );
    assert_wire_contract(
        &ApplyRequest {
            provider: Provider::new("homebrew-formula"),
        },
        "tool_apply@2",
        "tool_apply",
        "ToolApplyRequest",
        2,
    );
    assert_wire_contract(
        &ImportRequest {
            provider: Provider::new("npm"),
            value: "/tmp/package.json".into(),
        },
        "tool_import@1",
        "tool_import",
        "ToolImportRequest",
        1,
    );
    assert_wire_contract(
        &McpDraftUpdateRequest {
            id: Some("linear".into()),
            transport: Some("http".into()),
            target: Some("https://mcp.linear.app/mcp".into()),
            args: Some(String::new()),
            bearer_token_env_var: Some("LINEAR_TOKEN".into()),
            oauth: Some(true),
        },
        "mcp_draft_update@2",
        "mcp_draft_update",
        "McpDraftUpdateRequest",
        2,
    );
    assert_wire_contract(
        &McpRegisterRequest {
            id: "linear".into(),
            transport: "http".into(),
            target: "https://mcp.linear.app/mcp".into(),
            args: String::new(),
            bearer_token_env_var: "LINEAR_TOKEN".into(),
            oauth: true,
        },
        "mcp_register@2",
        "mcp_register",
        "McpRegisterRequest",
        2,
    );
}
